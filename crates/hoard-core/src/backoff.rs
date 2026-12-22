//! The wait between tries, shared by the event stream and the uploader.

use std::collections::hash_map::RandomState;
use std::hash::BuildHasher;
use std::time::Duration;

/// The shortest first wait: a wait of nothing would retry in a tight loop.
pub(crate) const SHORTEST_FIRST_WAIT: Duration = Duration::from_millis(10);
/// The longest wait there may be, so that doubling and jitter cannot overflow.
pub(crate) const LONGEST_WAIT: Duration = Duration::from_secs(3600);

/// Waits within ±20 % of the wait asked for.
pub(crate) struct Jitter {
    random: RandomState,
    count: u64,
}

impl Jitter {
    pub(crate) fn new() -> Jitter {
        Jitter {
            random: RandomState::new(),
            count: 0,
        }
    }

    pub(crate) fn apply(&mut self, wait: Duration) -> Duration {
        self.count += 1;
        let unit = self.random.hash_one(self.count) as f64 / u64::MAX as f64;
        wait.mul_f64(0.8 + 0.4 * unit)
    }
}
