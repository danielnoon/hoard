//! The time left in a batch, from how fast its bytes have gone up lately.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

/// How far back the rate looks.
const WINDOW: Duration = Duration::from_secs(10);
/// How long sending is seen before a time is given.
const WARM_UP: Duration = Duration::from_secs(2);

/// Notes the bytes sent at instants and estimates the seconds left.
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

    /// Notes that `sent` bytes of the batch had gone at `at`. Instants do not go back.
    pub(super) fn record(&mut self, at: Instant, sent: u64) {
        self.first.get_or_insert(at);
        self.samples.push_back((at, sent));
        while self
            .samples
            .front()
            .is_some_and(|(old, _)| at.duration_since(*old) > WINDOW)
        {
            self.samples.pop_front();
        }
    }

    /// The seconds `remaining` bytes take at the rate of the last ten seconds, rounded up;
    /// `None` before two seconds of sending were seen, and at a rate of zero.
    pub(super) fn seconds_left(&self, remaining: u64) -> Option<u64> {
        let (last, latest) = *self.samples.back()?;
        if last.duration_since(self.first?) < WARM_UP {
            return None;
        }
        let (start, earliest) = *self.samples.front()?;
        let seconds = last.duration_since(start).as_secs_f64();
        let bytes = latest.saturating_sub(earliest);
        if seconds <= 0.0 || bytes == 0 {
            return None;
        }
        Some((remaining as f64 / (bytes as f64 / seconds)).ceil() as u64)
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
        assert_eq!(estimator.seconds_left(100), None);
        estimator.record(t0, 0);
        estimator.record(t0 + secs(1.9), 500);
        assert_eq!(estimator.seconds_left(100), None);
        estimator.record(t0 + secs(2.0), 500);
        assert_eq!(estimator.seconds_left(1000), Some(4));
    }

    #[test]
    fn the_remaining_bytes_over_the_rate_rounded_up() {
        let t0 = Instant::now();
        let mut estimator = Estimator::default();
        estimator.record(t0, 0);
        estimator.record(t0 + secs(2.0), 200);
        // 100 bytes a second.
        assert_eq!(estimator.seconds_left(1000), Some(10));
        assert_eq!(estimator.seconds_left(1001), Some(11));
        assert_eq!(estimator.seconds_left(0), Some(0));
    }

    #[test]
    fn no_rate_gives_nothing() {
        let t0 = Instant::now();
        let mut estimator = Estimator::default();
        estimator.record(t0, 0);
        estimator.record(t0 + secs(3.0), 0);
        assert_eq!(estimator.seconds_left(100), None);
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
        // The window holds the samples from 12 s on: 100 bytes in 10 s.
        assert_eq!(estimator.seconds_left(100), Some(10));
    }

    #[test]
    fn a_new_batch_starts_over() {
        let t0 = Instant::now();
        let mut estimator = Estimator::default();
        estimator.record(t0, 0);
        estimator.record(t0 + secs(5.0), 500);
        assert!(estimator.seconds_left(10).is_some());
        estimator.reset();
        assert_eq!(estimator.seconds_left(10), None);
    }
}
