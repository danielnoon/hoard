//! The time the runner reads and sleeps to: the system's, or in tests one that only
//! moves when the test says so.

#[cfg(test)]
use std::sync::Arc;
use std::time::Duration;

#[cfg(test)]
use tokio::sync::watch;

use super::now_ms;

/// Where the runner reads the time, in milliseconds since the Unix epoch, and how it
/// waits for one. The stop deadline is not read from here: it is a time limit, on
/// [`std::time::Instant`].
#[derive(Clone, Debug)]
pub(crate) enum Clock {
    /// The wall clock, and tokio's timer.
    System,
    /// A clock that moves only by [`Clock::advance`].
    #[cfg(test)]
    Manual(Arc<watch::Sender<i64>>),
}

impl Clock {
    /// The time now.
    pub(crate) fn now(&self) -> i64 {
        match self {
            Clock::System => now_ms(),
            #[cfg(test)]
            Clock::Manual(now) => *now.borrow(),
        }
    }

    /// Returns once the time is `at` or later.
    pub(crate) async fn until(&self, at: i64) {
        match self {
            Clock::System => {
                let wait = u64::try_from(at.saturating_sub(now_ms())).unwrap_or(0);
                #[allow(
                    clippy::disallowed_methods,
                    reason = "the system clock waiting for a job's due time"
                )]
                tokio::time::sleep(Duration::from_millis(wait)).await;
            }
            #[cfg(test)]
            Clock::Manual(now) => {
                // The sender is held by this clock, so the wait does not fail.
                let _ = now.subscribe().wait_for(|now| *now >= at).await;
            }
        }
    }
}

#[cfg(test)]
impl Clock {
    /// A clock that stands still, an hour ahead of the system's: rows that [`enqueue`]
    /// (super::enqueue) dates with the system clock during a test are already due by it.
    pub(crate) fn manual() -> Clock {
        let hour = 60 * 60 * 1000;
        Clock::Manual(Arc::new(watch::Sender::new(now_ms() + hour)))
    }

    /// How many wait for a time on a manual clock.
    pub(crate) fn waiters(&self) -> usize {
        match self {
            Clock::Manual(now) => now.receiver_count(),
            Clock::System => panic!("the system clock's waiters are not counted"),
        }
    }

    /// Moves a manual clock forward, waking whoever waits for a time it reaches.
    pub(crate) fn advance(&self, by: Duration) {
        match self {
            Clock::Manual(now) => {
                let by = i64::try_from(by.as_millis()).expect("a short advance");
                now.send_modify(|now| *now += by);
            }
            Clock::System => panic!("the system clock is not advanced"),
        }
    }
}
