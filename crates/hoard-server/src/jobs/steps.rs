//! The steps jobs run in tasks of their own ([`Context::step`](super::Context::step)),
//! counted so that a stop can wait for them, and cut off when it has waited long enough.

use std::sync::Arc;

use tokio::sync::watch;
use tokio::task::JoinHandle;

/// The steps of one runner's jobs. Every clone is the same count.
#[derive(Clone, Debug)]
pub(super) struct Steps {
    running: Arc<watch::Sender<usize>>,
    cut: Arc<watch::Sender<bool>>,
}

/// Counts a step as running until this is dropped.
struct Running(Arc<watch::Sender<usize>>);

impl Drop for Running {
    fn drop(&mut self) {
        self.0.send_modify(|running| *running -= 1);
    }
}

impl Steps {
    pub(super) fn new() -> Steps {
        Steps {
            running: Arc::new(watch::Sender::new(0)),
            cut: Arc::new(watch::Sender::new(false)),
        }
    }

    /// Runs `step` in a task of its own, counted from before this returns until the step
    /// has been dropped. The task answers `None` when the step was cut off.
    pub(super) fn spawn<F>(&self, step: F) -> JoinHandle<Option<F::Output>>
    where
        F: Future<Output: Send + 'static> + Send + 'static,
    {
        self.running.send_modify(|running| *running += 1);
        let running = Running(self.running.clone());
        let mut cut = self.cut.subscribe();
        // Kept by the task, so that waiting for the cut does not fail.
        let sender = self.cut.clone();
        tokio::spawn(async move {
            // Dropped last, after the step and all it holds.
            let _running = running;
            let _sender = sender;
            tokio::select! {
                biased;
                _ = cut.wait_for(|cut| *cut) => None,
                done = step => Some(done),
            }
        })
    }

    /// Drops every step at the await it is at, and any begun from now on.
    pub(super) fn cut(&self) {
        self.cut.send_replace(true);
    }

    /// Waits until no step is running.
    pub(super) async fn none_running(&self) {
        // The sender is held by this, so the wait does not fail.
        let _ = self.running.subscribe().wait_for(|n| *n == 0).await;
    }
}
