//! Rate limiting for log lines that come in bursts.
//!
//! A refused job, a malformed packet, a full queue: the event that causes
//! one log line usually causes thousands when it happens under load, and the
//! console fills faster than anyone can read it. [`Throttle`] lets the first
//! one through, swallows the rest for a period, and reports how many it
//! swallowed with the next one it lets through:
//!
//! ```rust
//! use std::time::Duration;
//! use samp::throttle::Throttle;
//!
//! static REFUSED: Throttle = Throttle::new(Duration::from_secs(1));
//!
//! fn on_refused(why: &str) {
//!     if let Some(suppressed) = REFUSED.check() {
//!         if suppressed > 0 {
//!             log::warn!("job refused: {why} ({suppressed} more since the last report)");
//!         } else {
//!             log::warn!("job refused: {why}");
//!         }
//!     }
//! }
//! ```
//!
//! [`warn_throttled!`](crate::warn_throttled) and
//! [`error_throttled!`](crate::error_throttled) do exactly that in one line,
//! with a throttle of their own per call site.

use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

/// Lets one event through per period and counts the ones it holds back.
///
/// `const`-constructible, so it lives in a `static`; safe to share between
/// threads.
#[derive(Debug)]
pub struct Throttle {
    period: Duration,
    state: Mutex<State>,
}

#[derive(Debug)]
struct State {
    last: Option<Instant>,
    suppressed: u64,
}

impl Throttle {
    /// A throttle letting one event through every `period`.
    #[must_use]
    pub const fn new(period: Duration) -> Self {
        Self {
            period,
            state: Mutex::new(State {
                last: None,
                suppressed: 0,
            }),
        }
    }

    /// Records an event. `Some(n)` when it should be reported, `n` being the
    /// events held back since the last report; `None` when it is held back.
    pub fn check(&self) -> Option<u64> {
        self.check_at(Instant::now())
    }

    fn check_at(&self, now: Instant) -> Option<u64> {
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        let due = state
            .last
            .is_none_or(|last| now.saturating_duration_since(last) >= self.period);
        if due {
            state.last = Some(now);
            Some(std::mem::take(&mut state.suppressed))
        } else {
            state.suppressed += 1;
            None
        }
    }
}

#[doc(hidden)]
#[must_use]
pub fn suppressed_tail(suppressed: u64) -> String {
    if suppressed == 0 {
        String::new()
    } else {
        format!(" ({suppressed} more since the last report)")
    }
}

/// `log::warn!`, at most once a second from this call site; the line that
/// gets through says how many were held back.
///
/// ```rust
/// samp::warn_throttled!("query refused on connection {}: queue full", 1);
/// ```
#[macro_export]
macro_rules! warn_throttled {
    ($($arg:tt)+) => {{
        static THROTTLE: $crate::throttle::Throttle =
            $crate::throttle::Throttle::new(::std::time::Duration::from_secs(1));
        if let Some(suppressed) = THROTTLE.check() {
            $crate::log::warn!(
                "{}{}",
                format_args!($($arg)+),
                $crate::throttle::suppressed_tail(suppressed)
            );
        }
    }};
}

/// `log::error!`, at most once a second from this call site; see
/// [`warn_throttled!`](crate::warn_throttled).
#[macro_export]
macro_rules! error_throttled {
    ($($arg:tt)+) => {{
        static THROTTLE: $crate::throttle::Throttle =
            $crate::throttle::Throttle::new(::std::time::Duration::from_secs(1));
        if let Some(suppressed) = THROTTLE.check() {
            $crate::log::error!(
                "{}{}",
                format_args!($($arg)+),
                $crate::throttle::suppressed_tail(suppressed)
            );
        }
    }};
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_first_event_passes_and_the_burst_is_counted() {
        let throttle = Throttle::new(Duration::from_secs(1));
        let start = Instant::now();
        assert_eq!(throttle.check_at(start), Some(0));
        for i in 1..=5 {
            assert_eq!(
                throttle.check_at(start + Duration::from_millis(i * 100)),
                None
            );
        }
        assert_eq!(throttle.check_at(start + Duration::from_secs(1)), Some(5));
        assert_eq!(throttle.check_at(start + Duration::from_millis(1500)), None);
        assert_eq!(throttle.check_at(start + Duration::from_secs(3)), Some(1));
    }

    #[test]
    fn the_tail_names_the_count_only_when_there_is_one() {
        assert_eq!(suppressed_tail(0), "");
        assert_eq!(suppressed_tail(3), " (3 more since the last report)");
    }

    #[test]
    fn the_macros_expand() {
        // Logs, and the logger reaches the global runtime.
        let _g = crate::test_support::exclusive();
        for _ in 0..3 {
            crate::warn_throttled!("warn {}", 1);
            crate::error_throttled!("error");
        }
    }
}
