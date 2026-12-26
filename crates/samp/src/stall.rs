//! Finds the work that stalls the server thread.
//!
//! The server runs every script, every native and every tick on one thread.
//! A native that waits - for a connection, a lock, a DNS answer - freezes the
//! whole server for as long as it waits, and nothing says so: players see lag,
//! the log sees nothing. This module makes the wait visible.
//!
//! - [`warn_slow_natives`] turns on a check on every `#[native]`: one that
//!   takes longer than the threshold is logged with its name and its time.
//!   Off by default; the cost when off is one atomic load per call.
//! - [`watch`] does the same for any piece of main-thread code - a tick, a
//!   callback, a blocking call the plugin knows is risky.
//!
//! ```rust,no_run
//! use std::time::Duration;
//! # struct Plugin;
//! # impl samp::prelude::SampPlugin for Plugin {
//! fn on_load(&mut self) {
//!     samp::stall::warn_slow_natives(Some(Duration::from_millis(50)));
//! }
//! # }
//! # fn connect() {}
//! // And around a call known to block:
//! samp::stall::watch("connect", Duration::from_millis(250), connect);
//! ```

use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use crate::macros::sdk_warn;

/// Threshold in microseconds; `0` is off.
static NATIVE_THRESHOLD_US: AtomicU64 = AtomicU64::new(0);

/// Logs every `#[native]` of this plugin that runs longer than `threshold`;
/// `None` turns the check off. Takes effect for the next call.
pub fn warn_slow_natives(threshold: Option<Duration>) {
    let micros = threshold.map_or(0, |t| {
        u64::try_from(t.as_micros()).unwrap_or(u64::MAX).max(1)
    });
    NATIVE_THRESHOLD_US.store(micros, Ordering::Release);
}

/// The threshold set by [`warn_slow_natives`], if any.
#[must_use]
pub fn slow_native_threshold() -> Option<Duration> {
    match NATIVE_THRESHOLD_US.load(Ordering::Acquire) {
        0 => None,
        micros => Some(Duration::from_micros(micros)),
    }
}

/// Runs `work` and logs it if it took longer than `limit`.
pub fn watch<R>(label: &str, limit: Duration, work: impl FnOnce() -> R) -> R {
    let start = Instant::now();
    let result = work();
    report(label, start.elapsed(), limit);
    result
}

fn report(label: &str, elapsed: Duration, limit: Duration) {
    if elapsed > limit {
        sdk_warn!(
            "`{label}` held the server thread for {} ms (limit {} ms); the server \
             did nothing else meanwhile",
            elapsed.as_millis(),
            limit.as_millis()
        );
    }
}

/// Measures one native call; emitted by `#[native]`.
#[doc(hidden)]
pub struct NativeTimer {
    started: Option<(&'static str, Instant, Duration)>,
}

impl NativeTimer {
    #[doc(hidden)]
    #[must_use]
    #[inline]
    pub fn start(name: &'static str) -> Self {
        Self {
            started: slow_native_threshold().map(|limit| (name, Instant::now(), limit)),
        }
    }
}

impl Drop for NativeTimer {
    fn drop(&mut self) {
        if let Some((name, start, limit)) = self.started {
            report(name, start.elapsed(), limit);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::exclusive;

    #[test]
    fn the_native_check_is_off_until_turned_on() {
        let _g = exclusive();
        warn_slow_natives(None);
        assert!(NativeTimer::start("Off").started.is_none());

        warn_slow_natives(Some(Duration::from_millis(5)));
        assert_eq!(slow_native_threshold(), Some(Duration::from_millis(5)));
        let timer = NativeTimer::start("On");
        assert!(matches!(timer.started, Some(("On", _, _))));
        drop(timer);

        // A threshold below a microsecond still counts as on.
        warn_slow_natives(Some(Duration::from_nanos(10)));
        assert_eq!(slow_native_threshold(), Some(Duration::from_micros(1)));
        warn_slow_natives(None);
        assert_eq!(slow_native_threshold(), None);
    }

    #[test]
    fn watch_returns_what_the_work_returns() {
        // Logs, and the logger reaches the global runtime.
        let _g = crate::test_support::exclusive();
        assert_eq!(watch("sum", Duration::from_secs(1), || 2 + 2), 4);
        assert_eq!(watch("slow", Duration::ZERO, || "logged"), "logged");
    }
}
