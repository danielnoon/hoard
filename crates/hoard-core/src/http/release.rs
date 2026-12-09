//! The signal a body's `release` raises, which a read waiting at that moment watches.

use tokio::sync::watch;

pub(crate) struct ReleaseSignal(watch::Sender<bool>);

impl ReleaseSignal {
    pub(crate) fn new() -> Self {
        ReleaseSignal(watch::Sender::new(false))
    }

    /// Raises the signal. True the first time.
    pub(crate) fn raise(&self) -> bool {
        !self.0.send_replace(true)
    }

    pub(crate) fn is_raised(&self) -> bool {
        *self.0.borrow()
    }

    /// Completes once the signal is raised, at once if it already was.
    pub(crate) fn raised(&self) -> impl Future<Output = ()> + Send + 'static {
        let mut receiver = self.0.subscribe();
        async move {
            // An error means the sender is gone, which only happens once the body is.
            let _ = receiver.wait_for(|raised| *raised).await;
        }
    }
}
