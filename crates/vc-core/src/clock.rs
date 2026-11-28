//! One monotonic clock per session, shared by audio, camera and drill events so they line up.

use std::time::{Duration, Instant};

/// Monotonic session clock. Time is measured in microseconds from the session start.
#[derive(Clone, Copy, Debug)]
pub struct SessionClock {
    origin: Instant,
}

impl SessionClock {
    /// Starts a clock at the current instant.
    pub fn start() -> Self {
        Self { origin: Instant::now() }
    }

    /// Microseconds since the session started.
    pub fn now_us(&self) -> u64 {
        self.us_at(Instant::now())
    }

    /// Microseconds from the session start to `instant` (0 if `instant` is earlier).
    pub fn us_at(&self, instant: Instant) -> u64 {
        u64::try_from(instant.saturating_duration_since(self.origin).as_micros()).unwrap_or(u64::MAX)
    }

    /// The instant that lies `us` microseconds after the session start.
    pub fn instant_at(&self, us: u64) -> Instant {
        self.origin + Duration::from_micros(us)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn monotonic_and_round_trips() {
        let c = SessionClock::start();
        let a = c.now_us();
        let b = c.now_us();
        assert!(b >= a);
        assert_eq!(c.us_at(c.instant_at(1_234_567)), 1_234_567);
    }

    #[test]
    fn earlier_instants_clamp_to_zero() {
        let before = Instant::now();
        std::thread::sleep(Duration::from_millis(1));
        let c = SessionClock::start();
        assert_eq!(c.us_at(before), 0);
    }
}
