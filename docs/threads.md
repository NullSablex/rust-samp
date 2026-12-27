# Background Work and the Main Thread

Both SA-MP and Open Multiplayer are single-threaded. Natives, callbacks and
the tick all run on one thread, and the AMX VM must only ever be touched from
it. So a plugin that talks to the network or to a disk has two rules:

1. **Never block that thread.** A native that waits two seconds for an HTTP
   response freezes the server for every player for two seconds.
2. **Never touch the VM from another thread.** No `Amx`, no `exec_public!`, no
   cell reads — those are not synchronized and the server is not expecting a
   second caller.

The SDK covers both directions:

| | |
| --- | --- |
| `samp::worker` | The way out: bounded thread pools, and serial lanes per key. |
| `samp::mainthread` | The way back: a closure posted from any thread, run on the main thread. |
| `samp::timer` | Later, on the main thread: delayed and repeating jobs. |
| `samp::callback` | The Pawn callback a native was handed, carried to the reply. |
| `samp::stall` | Finds what holds the main thread too long. |

## The pattern

```rust
use samp::prelude::*;
use samp::{exec_public, native};

#[native(name = "MyPlugin_Fetch")]
fn fetch(&mut self, amx: &Amx, url: &AmxString) -> AmxResult<bool> {
    // An ident is just an address wrapper, so it crosses threads.
    // `&Amx` does not, which is why the reply looks it up again on arrival.
    let ident = amx.ident();
    let url = url.to_string();

    let queued = self.pool.submit(
        move || do_the_slow_request(&url),          // on a pool thread
        move |body| {                               // back on the main thread
            let Some(amx) = samp::amx::get(ident) else {
                return;                             // script unloaded meanwhile
            };
            let _ = exec_public!(amx, "OnFetchDone", &body => string);
        },
    );

    Ok(queued.is_ok())                              // returns immediately
}
```

The native returns at once; the Pawn side hears back through a callback, which
is the same shape every threaded SA-MP plugin uses.

`samp::amx::get` returning `None` is not an edge case to ignore: a script can be
unloaded while the work is in flight. Handling it here is what keeps the job
from reaching a dead VM.

## Worker pools

`samp::worker::Pool` is a fixed set of threads serving one bounded queue:

```rust
use samp::worker::Pool;

let pool = Pool::builder("mail")
    .threads(4)            // default: available parallelism, at most 4
    .queue_limit(1024)     // default 1024; a full queue refuses
    .stack_size(256 * 1024) // default 1 MiB per thread
    .build()?;
```

`submit(work, reply)` runs `work` on a pool thread and `reply` with its result
on the main thread; `execute(job)` runs a job with nothing to deliver. What a
hand-rolled pool usually gets wrong, and this one does not:

- **The queue is bounded.** A full queue refuses the job with
  `SubmitError::Full` instead of growing without limit or spawning another
  thread — each thread reserves its stack in a 32-bit address space. Tell the
  script right away when that happens, instead of never.
- **A panicking job is contained.** It is logged and counted
  (`Pool::panicked`); the thread lives on, and its reply does not run.
- **Threads end before the plugin is unloaded.** The server unmaps the plugin's
  code at unload, and a thread still running it crashes the process. Every pool
  registers itself, and the SDK shuts them all down right after `on_unload`,
  giving them `worker::UNLOAD_GRACE` (5 s) to finish.

`.ordered(true)` delivers replies in submission order, holding a fast reply
back until every earlier one is delivered. The jobs themselves still run side
by side; for jobs that must *run* one at a time, see the lanes below.

`pending()` counts jobs accepted and not finished, reply included — zero means
the pool has nothing left to say. `close()` stops a pool accepting work without
waiting for anything: the queued jobs still run and deliver, then the threads
end on their own. `shutdown(grace)` waits up to `grace` for the queue to drain,
then drops what is left; it blocks, so it belongs at unload, not in a native.

## Serial lanes

A database plugin wants statements on one connection to run in order, and
statements on different connections not to wait for each other. A
single-threaded pool per connection gets the order but costs a thread per
connection. `samp::worker::Lanes<K>` runs serial lanes over one pool:

```rust
use samp::worker::{Lanes, Pool};

let lanes = Lanes::new(Pool::builder("db").threads(8).build()?);

lanes.submit(conn_id, move || run(&sql), move |rows| deliver(rows))?;
// The connection is closed: queued statements still run, then the lane is forgotten.
lanes.close(&conn_id);
```

- Jobs with the same key run **one at a time, in submission order**; their
  replies reach the main thread in the same order.
- Jobs with different keys run in parallel on the pool's threads.
- A busy lane gives its thread back after every job, so one flooded key cannot
  starve the others.
- Each lane queues up to 1024 jobs (`Lanes::with_lane_limit` changes it); a full
  or closed lane refuses with `SubmitError`.
- `pending(&key)`, `pending_total()` and `lanes()` report the backlog.

## Callbacks captured in natives

Most background natives take a callback the script wants called with the
result: `MyPlugin_Query(query[], callback[], format[], {Float,_}:...)`.
`samp::callback::Callback` captures the name, the format and the variadic
arguments in the native, rides along with the work, and calls the public in
the script that made the call:

```rust
use samp::callback::Callback;

#[native(name = "MyPlugin_Query", raw)]
fn query(&mut self, amx: &Amx, mut args: samp::args::Args) -> AmxResult<bool> {
    let sql = args.next_arg::<AmxString>().ok_or(AmxError::Params)?.to_string();
    let mut callback = Callback::capture(amx, &mut args)?;
    let queued = self.pool.submit(
        move || run(&sql),
        move |rows: i32| {
            callback.prepend(samp::call::Arg::Int(rows)); // the result goes first
            let _ = callback.invoke();
        },
    );
    Ok(queued.is_ok())
}
```

- `invoke` returns `None` when there is nothing to call: an empty name (the
  Pawn way of saying "no callback"), or the script was unloaded meanwhile — a
  gamemode restart never delivers an old reply to the new script.
- Otherwise it returns what the call returned. An `Err` there is a runtime error
  inside the public (a stack overflow, an index out of bounds): the plugin is
  the caller, so the plugin is the one that should log it.
- `capture` is strict: a format letter other than `d`, `i`, `f`, `s`, or a
  missing argument, is `AmxError::Params`. `Callback::capture_lenient` skips the
  unknown letter and reads a missing argument as `0` or `""`, reporting both in
  `FormatIssues` — what plugins that predate this SDK did, and what their
  scripts rely on.

## Timers

`samp::timer` runs work later, on the main thread, without a thread sleeping
for it:

```rust
use std::time::Duration;

let sweep = samp::timer::every(Duration::from_secs(60), || {
    // ... drop expired entries ...
});
samp::timer::after(Duration::from_secs(5), || {
    // ... retry ...
});
samp::timer::cancel(sweep);
```

Timers fire from the tick, like posted jobs, so they need
`samp::plugin::enable_tick()`, and their resolution is the tick's. They can be
scheduled and cancelled from any thread — which is how a worker schedules its
own retry. A late tick runs a repeating timer once, not once per missed
interval. A panicking timer is logged and a repeating one keeps running.
Pending timers are dropped at unload.

## Reaching the plugin's state

The result of background work usually has to land somewhere in the plugin, and a
worker thread cannot put it there: the plugin lives on the main thread and is not
`Sync`. `post_with` hands the job `&mut T` at the moment it runs:

```rust
samp::mainthread::post_with::<MyPlugin>(move |plugin| {
    plugin.delivered += 1;
});
```

`T` is the type `initialize_plugin!` creates. Naming another logs a warning and
skips the job, rather than reinterpreting the plugin's bytes.

The usual shape is both: record the result, then tell the script. Those are two
steps for a reason — while the closure holds `&mut T`, a `public` that re-entered
one of this plugin's natives would take a second `&mut` to the same plugin.
`post_with_amx` splits them, running what the closure returns after the borrow
has ended:

```rust
samp::mainthread::post_with_amx::<MyPlugin, _>(ident, move |plugin| {
    plugin.delivered += 1;
    let total = plugin.delivered;

    // Runs next, with no borrow of the plugin alive.
    move |amx: &Amx| {
        let _ = exec_public!(amx, "OnMailSent", total);
    }
});
```

The job is dropped, quietly, if the script was unloaded before it ran.

If a native does run while a job holds the plugin, the SDK says so once in the
log — it cannot refuse, because the native still has to answer the script, but it
will not let the aliasing pass unmentioned.

Outside the queue, the same access is `samp::plugin::with_instance`:

```rust
let total = samp::plugin::with_instance::<MyPlugin, _>(|plugin| plugin.delivered);
```

It returns `None`, with a warning naming the reason, when the plugin cannot be
lent out: the wrong `T`, no plugin yet, a borrow already alive, or a call from
inside a native — where `&mut self` is already in scope and is what to use.

## Draining

Queued jobs run from the same place as `SampPlugin::on_tick`, so the plugin
needs the tick enabled:

```rust
initialize_plugin!(
    natives: [ /* ... */ ],
    {
        samp::plugin::enable_tick();   // required for the queue to drain
        MyPlugin::default()
    }
);
```

Without it nothing drains the queue and jobs accumulate; the SDK logs a warning
once the backlog reaches 10,000, which is far past a normal burst. A plugin that
does not want a tick can drive the queue itself with
`samp::mainthread::run_pending()` — from inside a native, for instance.

`samp::mainthread::pending()` reports the backlog, which is useful in a
diagnostics native.

### Spreading a burst over several ticks

A drain runs every queued job by default. The server is frozen meanwhile, so
ten thousand replies landing together become one long stall. A budget caps
the time one drain spends:

```rust
samp::mainthread::set_budget(Some(std::time::Duration::from_millis(2)));
```

The drain stops at the first job that ends past the budget and leaves the
rest, in order and ahead of anything posted since, for the next tick. A job is
never interrupted, and at least one runs per drain, so the queue always moves.

## Guarantees

- Jobs run **in the order they were posted**, one after another, on the main
  thread.
- A job posted while the queue is draining runs on the **next** tick. A job that
  re-posts itself therefore cannot spin inside a single tick.
- A **panic inside a job is caught and logged**, and the jobs after it still
  run. An unwind reaching the server's C++ frames would abort the process.
- The queue is process-wide and works in every mode: SA-MP `ProcessTick` and the
  Open Multiplayer timer both drain it.
- **`log::*` is safe from any thread.** The line reaches the server's log on the
  main thread, the way a job does — see
  [Logging](logging.md#logs-from-other-threads-reach-the-server-on-the-main-thread).
## Finding what stalls the server

Everything above exists to keep the main thread free, and it is still easy to
block it by accident — a connect that waits for a host that does not answer, a
lock held by a worker, a synchronous query. `samp::stall` makes the wait
visible:

```rust
fn on_load(&mut self) {
    samp::stall::warn_slow_natives(Some(std::time::Duration::from_millis(250)));
}
```

Every `#[native]` that holds the thread longer is logged by name, with its
time. It is off by default and costs one atomic load per call when off.
`samp::stall::watch(label, limit, || ...)` does the same for any block of
main-thread code. See [Diagnostics](diagnostics.md#slow-natives).

## What this is not

It is not an async runtime. There is no executor and no `await` — pools,
lanes, timers, and a queue that crosses the thread boundary. Pair them with
whatever you already use (a Tokio runtime living inside the plugin, say) and
use `post` only for the final hop back.

It is also not a way to share the plugin. `with_instance` lends it for the length
of one closure, on one thread; there is no handle to keep, and nothing to lock.
