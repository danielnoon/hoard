//! The time left in a batch, from how fast bytes have gone over the wire lately.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

/// How far back the rate looks.
const WINDOW: Duration = Duration::from_secs(10);
/// How long sending is seen before a time is given.
const WARM_UP: Duration = Duration::from_secs(2);

/// Notes the bytes sent in total at instants, and estimates the seconds left. Only bytes
/// a PATCH carried are fed to it; what a failed, cancelled or restarted row does to the
/// bytes still to send is the caller's business, not the rate's.
#[derive(Debug, Default)]
pub(super) struct Estimator {
    first: Option<Instant>,
    samples: VecDeque<(Instant, u64)>,
}

impl Estimator {
    /// Starts over, for a new batch.
    pub(super) fn reset(&mut self) {
        *self = Estimator::default();
    }

    /// Notes that `total` bytes had gone at `at`. Instants do not go back.
    pub(super) fn record(&mut self, at: Instant, total: u64) {
        self.first.get_or_insert(at);
        self.samples.push_back((at, total));
        // Keep the newest sample older than the window, as the start of it.
        while self.samples.len() >= 2 && at.duration_since(self.samples[1].0) >= WINDOW {
            self.samples.pop_front();
        }
    }

    /// The seconds `remaining` bytes take at the rate of the ten seconds before `now`,
    /// rounded up; `None` before two seconds of sending were seen, and at a rate of zero,
    /// which is where a stall ends.
    pub(super) fn seconds_left(&self, now: Instant, remaining: u64) -> Option<u64> {
        let first = self.first?;
        if now.saturating_duration_since(first) < WARM_UP {
            return None;
        }
        let (_, latest) = *self.samples.back()?;
        let cutoff = now.checked_sub(WINDOW);
        // The last sample at or before the start of the window, else the first.
        let (start, base) = self
            .samples
            .iter()
            .rev()
            .find(|(at, _)| cutoff.is_some_and(|cutoff| *at <= cutoff))
            .copied()
            .unwrap_or(*self.samples.front()?);
        let start = cutoff.map_or(start, |cutoff| start.max(cutoff));
        let seconds = now.saturating_duration_since(start).as_secs_f64();
        let bytes = latest.saturating_sub(base);
        if seconds <= 0.0 || bytes == 0 {
            return None;
        }
        Some((remaining as f64 / (bytes as f64 / seconds)).ceil() as u64)
    }
}

/// How many bytes each progress report of one send carried. The first report is the
/// server's offset, where a resumed send starts: nothing was carried by it.
#[derive(Debug, Default)]
pub(super) struct Carried {
    last: Option<u64>,
}

impl Carried {
    pub(super) fn report(&mut self, sent: u64) -> u64 {
        let carried = self.last.map_or(0, |last| sent.saturating_sub(last));
        self.last = Some(sent);
        carried
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn secs(n: f64) -> Duration {
        Duration::from_secs_f64(n)
    }

    #[test]
    fn nothing_is_said_before_two_seconds_of_sending() {
        let t0 = Instant::now();
        let mut estimator = Estimator::default();
        assert_eq!(estimator.seconds_left(t0, 100), None);
        estimator.record(t0, 0);
        estimator.record(t0 + secs(1.9), 500);
        assert_eq!(estimator.seconds_left(t0 + secs(1.9), 100), None);
        estimator.record(t0 + secs(2.0), 500);
        assert_eq!(estimator.seconds_left(t0 + secs(2.0), 1000), Some(4));
    }

    #[test]
    fn the_remaining_bytes_over_the_rate_rounded_up() {
        let t0 = Instant::now();
        let mut estimator = Estimator::default();
        estimator.record(t0, 0);
        estimator.record(t0 + secs(2.0), 200);
        let now = t0 + secs(2.0);
        // 100 bytes a second.
        assert_eq!(estimator.seconds_left(now, 1000), Some(10));
        assert_eq!(estimator.seconds_left(now, 1001), Some(11));
        assert_eq!(estimator.seconds_left(now, 0), Some(0));
    }

    #[test]
    fn no_rate_gives_nothing() {
        let t0 = Instant::now();
        let mut estimator = Estimator::default();
        estimator.record(t0, 0);
        estimator.record(t0 + secs(3.0), 0);
        assert_eq!(estimator.seconds_left(t0 + secs(3.0), 100), None);
    }

    #[test]
    fn only_the_last_ten_seconds_count() {
        let t0 = Instant::now();
        let mut estimator = Estimator::default();
        estimator.record(t0, 0);
        // Fast at first, then slow.
        estimator.record(t0 + secs(1.0), 10_000);
        estimator.record(t0 + secs(12.0), 10_000);
        estimator.record(t0 + secs(22.0), 10_100);
        // The window holds 100 bytes in 10 s.
        assert_eq!(estimator.seconds_left(t0 + secs(22.0), 100), Some(10));
    }

    #[test]
    fn a_stall_ends_in_none() {
        let t0 = Instant::now();
        let mut estimator = Estimator::default();
        estimator.record(t0, 0);
        estimator.record(t0 + secs(5.0), 500);
        assert_eq!(estimator.seconds_left(t0 + secs(5.0), 500), Some(5));
        // Nothing more sent: the rate of the ten seconds before now falls, then is zero.
        assert_eq!(estimator.seconds_left(t0 + secs(10.0), 500), Some(10));
        assert_eq!(estimator.seconds_left(t0 + secs(15.0), 500), None);
        assert_eq!(estimator.seconds_left(t0 + secs(40.0), 500), None);
    }

    #[test]
    fn a_new_batch_starts_over() {
        let t0 = Instant::now();
        let mut estimator = Estimator::default();
        estimator.record(t0, 0);
        estimator.record(t0 + secs(5.0), 500);
        assert!(estimator.seconds_left(t0 + secs(5.0), 10).is_some());
        estimator.reset();
        assert_eq!(estimator.seconds_left(t0 + secs(5.0), 10), None);
    }

    #[test]
    fn a_resume_carries_nothing_for_the_bytes_the_server_had() {
        let mut carried = Carried::default();
        // The server had 500 already.
        assert_eq!(carried.report(500), 0);
        assert_eq!(carried.report(600), 100);
        assert_eq!(carried.report(650), 50);
        // A send again of the same row starts over.
        let mut carried = Carried::default();
        assert_eq!(carried.report(0), 0);
        assert_eq!(carried.report(64), 64);
        // A report that does not go up carries nothing.
        assert_eq!(carried.report(64), 0);
    }
}
