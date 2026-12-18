//! The app's edits on their way: the count of commands not yet answered, and the wait
//! for it to reach zero that quitting makes (docs/design/gnome-screens.md, Saving).
//!
//! An edit runs to its end once it is begun, whether or not the page that made it is
//! still there, so the count belongs to the app and not to a page.

use std::cell::{Cell, RefCell};
use std::future::Future;
use std::rc::Rc;
use std::time::Duration;

use futures_channel::oneshot;
use futures_util::future::{Either, select};

/// Quitting waits this long at most for the edits on their way.
pub const QUIT_WAIT: Duration = Duration::from_secs(2);

/// How a wait ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Waited {
    /// No command was left.
    Idle,
    /// The limit came first.
    TimedOut,
}

/// The count of commands begun and not answered.
#[derive(Default)]
pub struct Pending {
    count: Cell<u32>,
    waiters: RefCell<Vec<oneshot::Sender<()>>>,
}

impl Pending {
    #[cfg(test)]
    pub fn count(&self) -> u32 {
        self.count.get()
    }

    /// A command begins; the guard ends it when dropped.
    pub fn begin(self: &Rc<Self>) -> Guard {
        self.count.set(self.count.get() + 1);
        Guard(self.clone())
    }

    fn end(&self) {
        let count = self.count.get().saturating_sub(1);
        self.count.set(count);
        if count == 0 {
            for waiter in self.waiters.borrow_mut().drain(..) {
                let _ = waiter.send(());
            }
        }
    }

    /// Waits until the count is zero, or until `limit` is done, whichever comes first.
    pub async fn wait_idle(&self, limit: impl Future<Output = ()>) -> Waited {
        if self.count.get() == 0 {
            return Waited::Idle;
        }
        let (send, receive) = oneshot::channel();
        self.waiters.borrow_mut().push(send);
        match select(Box::pin(receive), Box::pin(limit)).await {
            Either::Left(_) => Waited::Idle,
            Either::Right(_) => Waited::TimedOut,
        }
    }
}

/// One command on its way.
pub struct Guard(Rc<Pending>);

impl Drop for Guard {
    fn drop(&mut self) {
        self.0.end();
    }
}

thread_local! {
    static APP: Rc<Pending> = Rc::default();
}

/// The app's count, on the main thread.
pub fn app() -> Rc<Pending> {
    APP.with(Rc::clone)
}

#[cfg(test)]
mod tests {
    use super::*;
    use futures_util::FutureExt;

    #[test]
    fn with_nothing_on_its_way_the_wait_ends_at_once() {
        let pending = Rc::new(Pending::default());
        assert_eq!(
            pending.wait_idle(std::future::pending()).now_or_never(),
            Some(Waited::Idle)
        );
    }

    #[test]
    fn the_wait_ends_when_the_count_reaches_zero() {
        let pending = Rc::new(Pending::default());
        let first = pending.begin();
        let second = pending.begin();
        assert_eq!(pending.count(), 2);
        let mut wait = Box::pin(pending.wait_idle(std::future::pending()));
        assert_eq!((&mut wait).now_or_never(), None);
        drop(first);
        assert_eq!((&mut wait).now_or_never(), None);
        drop(second);
        assert_eq!(wait.now_or_never(), Some(Waited::Idle));
        assert_eq!(pending.count(), 0);
    }

    #[test]
    fn the_wait_ends_at_the_limit_when_the_count_does_not_reach_zero() {
        let pending = Rc::new(Pending::default());
        let _held = pending.begin();
        let (fire, limit) = oneshot::channel::<()>();
        let mut wait = Box::pin(pending.wait_idle(async {
            let _ = limit.await;
        }));
        assert_eq!((&mut wait).now_or_never(), None);
        fire.send(()).unwrap();
        assert_eq!(wait.now_or_never(), Some(Waited::TimedOut));
        assert_eq!(pending.count(), 1);
    }
}
