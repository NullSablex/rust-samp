//! Delayed and repeating work on the main thread.
//!
//! A retry in five seconds, a cache sweep every minute, a reply held back
//! until a rate limit allows it: work that must happen later, on the main
//! thread, without a thread sleeping for it.
//!
//! ```rust,no_run
//! use std::time::Duration;
//!
//! let sweep = samp::timer::every(Duration::from_secs(60), || {
//!     // ... drop expired entries ...
//! });
//! samp::timer::after(Duration::from_secs(5), || {
//!     // ... retry ...
//! });
//! samp::timer::cancel(sweep);
//! ```
//!
//! Timers fire from the tick, like [`mainthread`](crate::mainthread) jobs, so
//! the plugin needs `samp::plugin::enable_tick()`; their resolution is the
//! tick's (5 ms on SA-MP, the configured interval on open.mp). They can be
//! scheduled and cancelled from any thread, which is how a worker schedules
//! its own retry. A panicking timer is logged; a repeating one keeps running.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use crate::macros::sdk_warn;

/// Identifies a timer, for [`cancel`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct TimerId(u64);

enum Task {
    Once(Box<dyn FnOnce() + Send>),
    Every(Box<dyn FnMut() + Send>, Duration),
}

/// Timers by `(deadline, id)`: the first entry is the next to fire, and the
/// id keeps equal deadlines in scheduling order.
type Timers = BTreeMap<(Instant, TimerId), Task>;

static TIMERS: Mutex<Timers> = Mutex::new(BTreeMap::new());
static NEXT_ID: AtomicU64 = AtomicU64::new(1);

fn timers() -> MutexGuard<'static, Timers> {
    TIMERS.lock().unwrap_or_else(PoisonError::into_inner)
}

fn schedule(at: Instant, task: Task) -> TimerId {
    let id = TimerId(NEXT_ID.fetch_add(1, Ordering::Relaxed));
    timers().insert((at, id), task);
    id
}

/// Runs `job` once, `delay` from now.
pub fn after(delay: Duration, job: impl FnOnce() + Send + 'static) -> TimerId {
    schedule(Instant::now() + delay, Task::Once(Box::new(job)))
}

/// Runs `job` every `interval`, starting `interval` from now, until
/// [`cancel`]led. A zero interval is taken as one tick.
///
/// A tick that comes late runs the timer once, not once per missed
/// interval, and the next run is scheduled from then.
pub fn every(interval: Duration, job: impl FnMut() + Send + 'static) -> TimerId {
    schedule(
        Instant::now() + interval,
        Task::Every(Box::new(job), interval),
    )
}

/// Stops a timer. Returns whether it was still pending; cancelling one that
/// already fired (or a repeating one from inside its own run) is harmless.
pub fn cancel(id: TimerId) -> bool {
    let mut timers = timers();
    let key = timers.keys().find(|(_, key)| *key == id).copied();
    key.is_some_and(|key| timers.remove(&key).is_some())
}

/// Timers waiting to fire.
#[must_use]
pub fn pending() -> usize {
    timers().len()
}

/// Drops every pending timer. The SDK calls it at unload, while the code the
/// closures' destructors run is still mapped.
pub(crate) fn clear_all() {
    let dropped = std::mem::take(&mut *timers());
    drop(dropped);
}

/// Fires the timers due at `now`. Called by the SDK on each tick.
pub(crate) fn run_due(now: Instant) -> usize {
    let mut ran = 0;
    loop {
        // One at a time, with the lock released while it runs: a timer may
        // schedule or cancel others.
        let due = {
            let mut timers = timers();
            match timers.first_key_value() {
                Some((&(at, _), _)) if at <= now => timers.pop_first(),
                _ => None,
            }
        };
        let Some(((_, id), task)) = due else {
            return ran;
        };
        ran += 1;
        match task {
            Task::Once(job) => {
                if crate::panic_guard::catch(job).is_err() {
                    sdk_warn!("a timer panicked; it was dropped");
                }
            }
            Task::Every(mut job, interval) => {
                if crate::panic_guard::catch(&mut job).is_err() {
                    sdk_warn!("a repeating timer panicked; it keeps running");
                }
                // Scheduled from `now`, never in the past: the loop above
                // cannot pick it again in this run, even with a zero interval.
                let next = now + interval.max(Duration::from_nanos(1));
                timers().insert((next, id), Task::Every(job, interval));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use std::sync::atomic::AtomicUsize;

    use crate::test_support::exclusive;

    fn counter() -> (Arc<AtomicUsize>, impl Fn() + Send + Clone + 'static) {
        let count = Arc::new(AtomicUsize::new(0));
        let inc = {
            let count = Arc::clone(&count);
            move || {
                count.fetch_add(1, Ordering::Relaxed);
            }
        };
        (count, inc)
    }

    fn clear() {
        clear_all();
    }

    #[test]
    fn a_one_shot_fires_once_when_due() {
        let _g = exclusive();
        clear();
        let (count, inc) = counter();
        let start = Instant::now();
        after(Duration::from_millis(10), inc);

        assert_eq!(run_due(start), 0, "not yet");
        assert_eq!(run_due(start + Duration::from_millis(20)), 1);
        assert_eq!(run_due(start + Duration::from_secs(1)), 0);
        assert_eq!(count.load(Ordering::Relaxed), 1);
    }

    #[test]
    fn a_repeating_timer_fires_once_per_run_until_cancelled() {
        let _g = exclusive();
        clear();
        let (count, inc) = counter();
        let start = Instant::now();
        let id = every(Duration::from_millis(10), inc);

        // A late tick: one run, not five.
        assert_eq!(run_due(start + Duration::from_millis(50)), 1);
        assert_eq!(run_due(start + Duration::from_millis(55)), 0);
        assert_eq!(run_due(start + Duration::from_millis(61)), 1);
        assert!(cancel(id));
        assert!(!cancel(id));
        assert_eq!(run_due(start + Duration::from_secs(1)), 0);
        assert_eq!(count.load(Ordering::Relaxed), 2);
    }

    #[test]
    fn timers_fire_in_deadline_order_and_survive_panics() {
        let _g = exclusive();
        clear();
        let order = Arc::new(Mutex::new(Vec::new()));
        let start = Instant::now();
        for (delay, tag) in [(30, 'c'), (10, 'a'), (20, 'b')] {
            let order = Arc::clone(&order);
            after(Duration::from_millis(delay), move || {
                order.lock().unwrap().push(tag);
            });
        }
        after(Duration::from_millis(15), || panic!("timer blew up"));

        assert_eq!(run_due(start + Duration::from_millis(40)), 4);
        assert_eq!(*order.lock().unwrap(), ['a', 'b', 'c']);
    }

    #[test]
    fn a_timer_can_schedule_another_from_inside() {
        let _g = exclusive();
        clear();
        let (count, inc) = counter();
        let start = Instant::now();
        after(Duration::ZERO, move || {
            after(Duration::ZERO, inc.clone());
        });
        // The inner one is due too, and runs in the same pass.
        assert_eq!(run_due(start + Duration::from_secs(1)), 2);
        assert_eq!(count.load(Ordering::Relaxed), 1);
        assert_eq!(pending(), 0);
    }
}
