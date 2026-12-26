//! A bounded thread pool for plugin I/O, wired into the server's lifecycle.
//!
//! [`mainthread`](crate::mainthread) is the way back to the main thread; this
//! is the way out of it. A plugin that queries a database, sends mail or calls
//! an HTTP API hands the slow part to a [`Pool`] and gets the result back on
//! the main thread, where it may touch the VM:
//!
//! ```rust,no_run
//! use samp::worker::Pool;
//! # fn example(script: samp::amx::AmxIdent) -> std::io::Result<()> {
//! let pool = Pool::builder("mail").threads(4).queue_limit(1024).build()?;
//!
//! let queued = pool.submit(
//!     || 42, // ... the slow work, on a pool thread ...
//!     move |answer| {
//!         // Back on the main thread.
//!         if let Some(amx) = samp::amx::get(script) {
//!             let _ = amx.call_public("OnWorkDone", (answer,));
//!         }
//!     },
//! );
//! if queued.is_err() {
//!     // Full or shut down: tell the script now instead of never.
//! }
//! # Ok(())
//! # }
//! ```
//!
//! What a hand-rolled pool usually gets wrong, and this one does not:
//!
//! - **The queue is bounded.** A full queue refuses the job
//!   ([`SubmitError::Full`]) instead of growing without limit or spawning one
//!   more thread. Each thread reserves its stack in a 32-bit address space, so
//!   "one thread per request" runs out of memory under load.
//! - **A panicking job is contained.** It is logged and counted
//!   ([`Pool::panicked`]); the thread lives on, and an ordered pool still
//!   delivers the replies behind it.
//! - **Threads end before the plugin is unloaded.** The server unmaps the
//!   plugin's code at unload; a thread still running it crashes the process.
//!   Every pool registers itself, and the SDK shuts all of them down right after
//!   [`SampPlugin::on_unload`](crate::plugin::SampPlugin::on_unload). A plugin
//!   that wants a different grace period calls [`Pool::shutdown`] itself from
//!   there.
//!
//! Replies are delivered through [`mainthread::post`](crate::mainthread::post),
//! so they need the tick (`samp::plugin::enable_tick()`) like any posted job.

use std::collections::{BTreeMap, VecDeque};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError, Weak};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use crate::macros::sdk_warn;

type Job = Box<dyn FnOnce() + Send + 'static>;

/// Time the SDK gives the pools at unload before abandoning their threads.
pub const UNLOAD_GRACE: Duration = Duration::from_secs(5);

const DEFAULT_STACK_SIZE: usize = 1024 * 1024;
const DEFAULT_QUEUE_LIMIT: usize = 1024;
const MAX_DEFAULT_THREADS: usize = 4;

/// Why a job was not queued. The job is dropped without running.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SubmitError {
    /// The queue holds [`Builder::queue_limit`] jobs already.
    Full,
    /// The pool was shut down.
    Closed,
}

impl std::fmt::Display for SubmitError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Full => "the worker queue is full",
            Self::Closed => "the worker pool is shut down",
        })
    }
}

impl std::error::Error for SubmitError {}

/// What [`Pool::shutdown`] managed to do.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ShutdownReport {
    /// Jobs still queued when the grace period ran out, dropped unrun.
    pub discarded: usize,
    /// Threads still running a job when the grace period ran out. They are
    /// detached; if the plugin is being unloaded, they will crash the server
    /// when they next run plugin code.
    pub abandoned: usize,
}

impl ShutdownReport {
    /// Every queued job ran and every thread ended.
    #[must_use]
    pub fn is_clean(&self) -> bool {
        self.discarded == 0 && self.abandoned == 0
    }
}

/// Configures a [`Pool`]. Created by [`Pool::builder`].
#[derive(Debug, Clone)]
#[must_use]
pub struct Builder {
    name: String,
    threads: usize,
    stack_size: usize,
    queue_limit: usize,
    ordered: bool,
}

impl Builder {
    /// Number of threads. Defaults to the available parallelism, at most 4;
    /// `0` is taken as `1`.
    pub fn threads(mut self, threads: usize) -> Self {
        self.threads = threads.max(1);
        self
    }

    /// Stack reserved for each thread, in bytes. Defaults to 1 MiB, half of
    /// Rust's default, which matters when a 32-bit server has many plugins.
    pub fn stack_size(mut self, bytes: usize) -> Self {
        self.stack_size = bytes;
        self
    }

    /// Jobs waiting for a thread before [`Pool::submit`] refuses with
    /// [`SubmitError::Full`]. Defaults to 1024; `0` is taken as `1`. Jobs
    /// already running do not count.
    pub fn queue_limit(mut self, jobs: usize) -> Self {
        self.queue_limit = jobs.max(1);
        self
    }

    /// Delivers replies in the order the jobs were submitted, holding back a
    /// fast reply until every earlier one is delivered. Off by default: replies
    /// arrive as their jobs finish.
    ///
    /// A job that panics, or whose [`Pool::submit`] was refused, never holds
    /// the line.
    pub fn ordered(mut self, ordered: bool) -> Self {
        self.ordered = ordered;
        self
    }

    /// Starts the threads.
    ///
    /// # Errors
    ///
    /// The OS refused to create a thread. Threads already started are shut
    /// down before returning.
    pub fn build(self) -> std::io::Result<Pool> {
        let inner = Arc::new(Inner {
            name: self.name,
            queue_limit: self.queue_limit,
            ordered: self.ordered,
            state: Mutex::new(State::default()),
            work: Condvar::new(),
            threads: Mutex::new(Vec::with_capacity(self.threads)),
            pending: AtomicUsize::new(0),
            panicked: AtomicU64::new(0),
            reorder: Mutex::new(Reorder::default()),
        });

        for index in 0..self.threads {
            let worker = Arc::clone(&inner);
            let spawned = std::thread::Builder::new()
                .name(format!("{}-{index}", inner.name))
                .stack_size(self.stack_size)
                .spawn(move || worker.run());
            match spawned {
                Ok(handle) => lock(&inner.threads).push(handle),
                Err(error) => {
                    inner.shutdown(Duration::ZERO);
                    return Err(error);
                }
            }
        }

        registry().push(Arc::downgrade(&inner));
        Ok(Pool { inner })
    }
}

/// A fixed set of threads serving one bounded queue.
///
/// Cloning gives another handle to the same pool. Dropping handles does not
/// stop it: call [`Pool::shutdown`], or let the SDK do so at unload.
#[derive(Clone)]
pub struct Pool {
    inner: Arc<Inner>,
}

impl std::fmt::Debug for Pool {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Pool")
            .field("name", &self.inner.name)
            .field("queued", &self.queued())
            .field("pending", &self.pending())
            .finish_non_exhaustive()
    }
}

impl Pool {
    /// Starts configuring a pool. `name` prefixes its thread names, which
    /// shows up in debuggers and panic messages.
    pub fn builder(name: impl Into<String>) -> Builder {
        let threads = std::thread::available_parallelism()
            .map_or(1, std::num::NonZero::get)
            .min(MAX_DEFAULT_THREADS);
        Builder {
            name: name.into(),
            threads,
            stack_size: DEFAULT_STACK_SIZE,
            queue_limit: DEFAULT_QUEUE_LIMIT,
            ordered: false,
        }
    }

    /// Runs `work` on a pool thread, then `reply` with its result on the main
    /// thread.
    ///
    /// If `work` panics, the panic is logged and `reply` does not run.
    ///
    /// # Errors
    ///
    /// The queue is full or the pool is shut down; neither closure runs.
    pub fn submit<R, W, F>(&self, work: W, reply: F) -> Result<(), SubmitError>
    where
        R: Send + 'static,
        W: FnOnce() -> R + Send + 'static,
        F: FnOnce(R) + Send + 'static,
    {
        let inner = Arc::clone(&self.inner);
        self.inner.enqueue(move |seq| {
            let outcome = inner.guarded(work);
            let reply: Option<Job> = outcome.map(|value| Box::new(move || reply(value)) as Job);
            inner.deliver(seq, reply);
        })
    }

    /// Runs `job` on a pool thread, with nothing to deliver back.
    ///
    /// # Errors
    ///
    /// The queue is full or the pool is shut down; the job does not run.
    pub fn execute(&self, job: impl FnOnce() + Send + 'static) -> Result<(), SubmitError> {
        let inner = Arc::clone(&self.inner);
        self.inner.enqueue(move |seq| {
            let _ = inner.guarded(job);
            inner.deliver(seq, None);
        })
    }

    /// Jobs waiting for a thread.
    #[must_use]
    pub fn queued(&self) -> usize {
        lock(&self.inner.state).queue.len()
    }

    /// Jobs accepted and not finished: queued, running, or with a reply not yet
    /// run on the main thread. Zero means the pool has nothing left to say.
    #[must_use]
    pub fn pending(&self) -> usize {
        self.inner.pending.load(Ordering::Acquire)
    }

    /// Jobs that panicked since the pool started.
    #[must_use]
    pub fn panicked(&self) -> u64 {
        self.inner.panicked.load(Ordering::Acquire)
    }

    /// Whether [`Pool::shutdown`] was called.
    #[must_use]
    pub fn is_closed(&self) -> bool {
        lock(&self.inner.state).closed
    }

    /// Stops accepting jobs, lets the queued ones run for up to `grace`, then
    /// drops what is left and joins the threads.
    ///
    /// Replies of jobs that finish are still posted to the main thread; they
    /// run on the next drain if there is one. Calling it again does nothing
    /// and reports nothing.
    ///
    /// Must not be called from one of the pool's own threads.
    pub fn shutdown(&self, grace: Duration) -> ShutdownReport {
        self.inner.shutdown(grace)
    }
}

/// Shuts down every pool still running. The SDK calls it at unload with
/// [`UNLOAD_GRACE`]; plugins have no need to.
pub fn shutdown_all(grace: Duration) {
    let pools: Vec<Arc<Inner>> = std::mem::take(&mut *registry())
        .iter()
        .filter_map(Weak::upgrade)
        .collect();
    let deadline = Instant::now() + grace;
    for pool in pools {
        let report = pool.shutdown(deadline.saturating_duration_since(Instant::now()));
        if report.discarded > 0 {
            sdk_warn!(
                "worker pool `{}`: {} queued jobs dropped at unload",
                pool.name,
                report.discarded
            );
        }
        if report.abandoned > 0 {
            sdk_warn!(
                "worker pool `{}`: {} threads still busy at unload; the server may crash \
                 when they resume",
                pool.name,
                report.abandoned
            );
        }
    }
}

fn registry() -> MutexGuard<'static, Vec<Weak<Inner>>> {
    static POOLS: Mutex<Vec<Weak<Inner>>> = Mutex::new(Vec::new());
    let mut pools = lock(&POOLS);
    pools.retain(|pool| pool.strong_count() > 0);
    pools
}

/// A poisoned lock only means a holder panicked; every structure here stays
/// consistent between statements, so recovering is safe.
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

#[derive(Default)]
struct State {
    queue: VecDeque<Job>,
    next_seq: u64,
    closed: bool,
}

/// Replies of an ordered pool waiting for an earlier one.
#[derive(Default)]
struct Reorder {
    next: u64,
    /// `None` is a job with nothing to deliver, kept only to advance `next`.
    ready: BTreeMap<u64, Option<Job>>,
}

struct Inner {
    name: String,
    queue_limit: usize,
    ordered: bool,
    state: Mutex<State>,
    work: Condvar,
    threads: Mutex<Vec<JoinHandle<()>>>,
    pending: AtomicUsize,
    panicked: AtomicU64,
    reorder: Mutex<Reorder>,
}

impl Inner {
    /// Queues `job`, handing it the sequence number it was accepted under.
    fn enqueue(&self, job: impl FnOnce(u64) + Send + 'static) -> Result<(), SubmitError> {
        let mut state = lock(&self.state);
        if state.closed {
            return Err(SubmitError::Closed);
        }
        if state.queue.len() >= self.queue_limit {
            return Err(SubmitError::Full);
        }
        // Taken only once the job is accepted, so a refusal leaves no gap for
        // an ordered pool to wait on.
        let seq = state.next_seq;
        state.next_seq += 1;
        self.pending.fetch_add(1, Ordering::AcqRel);
        state.queue.push_back(Box::new(move || job(seq)));
        drop(state);
        self.work.notify_one();
        Ok(())
    }

    fn run(&self) {
        loop {
            let job = {
                let mut state = lock(&self.state);
                loop {
                    if let Some(job) = state.queue.pop_front() {
                        break job;
                    }
                    if state.closed {
                        return;
                    }
                    state = self
                        .work
                        .wait(state)
                        .unwrap_or_else(PoisonError::into_inner);
                }
            };
            job();
        }
    }

    fn guarded<R>(&self, work: impl FnOnce() -> R) -> Option<R> {
        match crate::panic_guard::catch(work) {
            Ok(value) => Some(value),
            Err(message) => {
                self.panicked.fetch_add(1, Ordering::AcqRel);
                sdk_warn!("worker pool `{}`: a job panicked: {}", self.name, message);
                None
            }
        }
    }

    /// Hands the reply of job `seq` to the main thread, or retires the job
    /// when there is none.
    fn deliver(self: &Arc<Self>, seq: u64, reply: Option<Job>) {
        if !self.ordered {
            self.post(reply);
            return;
        }
        let mut reorder = lock(&self.reorder);
        reorder.ready.insert(seq, reply);
        // Posted under the lock: the main-thread queue is FIFO, so the order
        // they are posted in is the order they run in.
        loop {
            let next = reorder.next;
            let Some(reply) = reorder.ready.remove(&next) else {
                break;
            };
            reorder.next += 1;
            self.post(reply);
        }
    }

    fn post(self: &Arc<Self>, reply: Option<Job>) {
        match reply {
            Some(reply) => {
                let inner = Arc::clone(self);
                crate::mainthread::post(move || {
                    // Retired even if the reply panics: `run_pending` catches
                    // the panic after this guard has run.
                    let _retire = Retire(&inner.pending);
                    reply();
                });
            }
            None => {
                self.pending.fetch_sub(1, Ordering::AcqRel);
            }
        }
    }

    fn shutdown(&self, grace: Duration) -> ShutdownReport {
        let deadline = Instant::now() + grace;
        {
            let mut state = lock(&self.state);
            if state.closed && lock(&self.threads).is_empty() {
                return ShutdownReport::default();
            }
            state.closed = true;
        }
        self.work.notify_all();

        let handles = std::mem::take(&mut *lock(&self.threads));
        // Threads exit once the queue is empty, so waiting for them is waiting
        // for the queue to drain.
        while handles.iter().any(|h| !h.is_finished()) && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(5));
        }

        // Out of time: drop what never started, so each thread exits after its
        // current job.
        let dropped: Vec<Job> = lock(&self.state).queue.drain(..).collect();
        let discarded = dropped.len();
        // Dropped outside the lock: a closure's captures may do anything on
        // drop. A dropped job never delivers, so an ordered pool would wait
        // for it forever — but nothing is delivered after shutdown anyway.
        drop(dropped);
        self.pending.fetch_sub(discarded, Ordering::AcqRel);

        let mut abandoned = 0;
        for handle in handles {
            if handle.is_finished() {
                let _ = handle.join();
            } else {
                abandoned += 1;
            }
        }
        ShutdownReport {
            discarded,
            abandoned,
        }
    }
}

struct Retire<'a>(&'a AtomicUsize);

impl Drop for Retire<'_> {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::AcqRel);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex as StdMutex;
    use std::sync::mpsc;

    use crate::test_support::exclusive;

    fn drain_until(pool: &Pool, idle: usize) {
        let deadline = Instant::now() + Duration::from_secs(5);
        while pool.pending() > idle {
            crate::mainthread::run_pending();
            assert!(Instant::now() < deadline, "the pool never went idle");
            std::thread::yield_now();
        }
    }

    #[test]
    fn a_reply_runs_on_the_draining_thread_with_the_result() {
        let _g = exclusive();
        crate::mainthread::run_pending();
        let pool = Pool::builder("t-reply").threads(2).build().unwrap();
        let main = std::thread::current().id();
        let seen = Arc::new(StdMutex::new(None));

        let out = Arc::clone(&seen);
        pool.submit(
            || 6 * 7,
            move |v| *out.lock().unwrap() = Some((v, std::thread::current().id())),
        )
        .unwrap();
        drain_until(&pool, 0);

        assert_eq!(*seen.lock().unwrap(), Some((42, main)));
        assert!(pool.shutdown(Duration::from_secs(1)).is_clean());
    }

    #[test]
    fn a_full_queue_refuses_and_a_closed_pool_refuses() {
        let _g = exclusive();
        let pool = Pool::builder("t-full")
            .threads(1)
            .queue_limit(1)
            .build()
            .unwrap();
        let (release, gate) = mpsc::channel::<()>();
        let (started_tx, started) = mpsc::channel::<()>();

        // Occupies the only thread, then one more fills the queue.
        pool.execute(move || {
            started_tx.send(()).unwrap();
            gate.recv().unwrap();
        })
        .unwrap();
        started.recv().unwrap();
        pool.execute(|| {}).unwrap();
        assert_eq!(pool.execute(|| {}), Err(SubmitError::Full));

        release.send(()).unwrap();
        assert!(pool.shutdown(Duration::from_secs(1)).is_clean());
        assert_eq!(pool.execute(|| {}), Err(SubmitError::Closed));
        assert_eq!(pool.pending(), 0);
    }

    #[test]
    fn a_panicking_job_is_counted_and_the_thread_survives() {
        let _g = exclusive();
        crate::mainthread::run_pending();
        let pool = Pool::builder("t-panic").threads(1).build().unwrap();
        let ran = Arc::new(AtomicUsize::new(0));

        pool.submit(|| -> i32 { panic!("boom") }, |_| unreachable!())
            .unwrap();
        let after = Arc::clone(&ran);
        pool.submit(
            || 1,
            move |v| {
                after.fetch_add(v, Ordering::Relaxed);
            },
        )
        .unwrap();
        drain_until(&pool, 0);

        assert_eq!(pool.panicked(), 1);
        assert_eq!(ran.load(Ordering::Relaxed), 1);
        pool.shutdown(Duration::from_secs(1));
    }

    #[test]
    fn an_ordered_pool_delivers_in_submission_order() {
        let _g = exclusive();
        crate::mainthread::run_pending();
        let pool = Pool::builder("t-order")
            .threads(4)
            .ordered(true)
            .build()
            .unwrap();
        let seen = Arc::new(StdMutex::new(Vec::new()));

        for i in 0..40u64 {
            let out = Arc::clone(&seen);
            pool.submit(
                move || {
                    // Earlier jobs finish later.
                    std::thread::sleep(Duration::from_micros((40 - i) * 100));
                    assert!(i != 7, "a panic must not hold the line");
                    i
                },
                move |v| out.lock().unwrap().push(v),
            )
            .unwrap();
        }
        drain_until(&pool, 0);

        let expected: Vec<u64> = (0..40).filter(|&i| i != 7).collect();
        assert_eq!(*seen.lock().unwrap(), expected);
        pool.shutdown(Duration::from_secs(1));
    }

    #[test]
    fn shutdown_runs_the_queue_within_grace_and_drops_the_rest_after() {
        let _g = exclusive();
        let pool = Pool::builder("t-grace").threads(1).build().unwrap();
        let ran = Arc::new(AtomicUsize::new(0));
        for _ in 0..3 {
            let ran = Arc::clone(&ran);
            pool.execute(move || {
                ran.fetch_add(1, Ordering::Relaxed);
            })
            .unwrap();
        }
        assert!(pool.shutdown(Duration::from_secs(2)).is_clean());
        assert_eq!(ran.load(Ordering::Relaxed), 3);

        let slow = Pool::builder("t-slow").threads(1).build().unwrap();
        let (release, gate) = mpsc::channel::<()>();
        slow.execute(move || {
            let _ = gate.recv();
        })
        .unwrap();
        slow.execute(|| unreachable!("dropped at shutdown"))
            .unwrap();
        // Let the first job start.
        while slow.queued() > 1 {
            std::thread::yield_now();
        }
        let report = slow.shutdown(Duration::from_millis(20));
        assert_eq!(report.discarded, 1);
        assert_eq!(report.abandoned, 1);
        release.send(()).unwrap();
    }

    #[test]
    fn shutdown_all_reaches_pools_nobody_holds() {
        let _g = exclusive();
        let ran = Arc::new(AtomicUsize::new(0));
        {
            let pool = Pool::builder("t-all").threads(1).build().unwrap();
            let ran = Arc::clone(&ran);
            pool.execute(move || {
                std::thread::sleep(Duration::from_millis(10));
                ran.fetch_add(1, Ordering::Relaxed);
            })
            .unwrap();
            // The handle goes away; the threads keep the pool alive.
        }
        shutdown_all(Duration::from_secs(2));
        assert_eq!(ran.load(Ordering::Relaxed), 1);
    }
}
