//! The service's clock. Every stored time comes from here (never `now()` in
//! SQL): the system clock in service, a clock the caller moves when a
//! recorded night is replayed, so the stored times are the night's.

use chrono::{DateTime, Utc};
use std::sync::{Arc, Mutex};

pub trait Clock: Send + Sync {
    fn now(&self) -> DateTime<Utc>;
}

pub struct SystemClock;

impl Clock for SystemClock {
    fn now(&self) -> DateTime<Utc> {
        Utc::now()
    }
}

/// A clock set by its owner (the night replay); never runs backwards.
#[derive(Clone)]
pub struct ReplayClock(Arc<Mutex<DateTime<Utc>>>);

impl ReplayClock {
    pub fn new(start: DateTime<Utc>) -> Self {
        ReplayClock(Arc::new(Mutex::new(start)))
    }

    /// Move to `t` (no-op if `t` is earlier than the current time).
    pub fn advance_to(&self, t: DateTime<Utc>) {
        let mut now = self.0.lock().expect("clock lock");
        if t > *now {
            *now = t;
        }
    }
}

impl Clock for ReplayClock {
    fn now(&self) -> DateTime<Utc> {
        *self.0.lock().expect("clock lock")
    }
}

/// RFC 3339 with milliseconds and `Z`, the API's time format.
pub fn rfc3339(t: DateTime<Utc>) -> String {
    t.to_rfc3339_opts(chrono::SecondsFormat::Millis, true)
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    #[test]
    fn replay_clock_only_moves_forward_and_formats_utc() {
        let t0 = Utc.with_ymd_and_hms(2026, 11, 12, 2, 0, 0).unwrap();
        let c = ReplayClock::new(t0);
        c.advance_to(t0 + chrono::Duration::milliseconds(1500));
        c.advance_to(t0);
        assert_eq!(rfc3339(c.now()), "2026-11-12T02:00:01.500Z");
    }
}
