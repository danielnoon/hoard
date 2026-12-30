//! The core's own async runtime (docs/design/core.md, "Async functions and the runtime").
//!
//! Work spawned through [`Core::run`] runs on the core's threads, whoever polls the
//! future it returns: a Kotlin coroutine, the GTK main loop or a plain thread. Dropping
//! that future aborts the work, and a task that panics gives its caller a
//! [`TaskFailed`] instead of unwinding into it.

use std::any::Any;
use std::fmt;
use std::future::Future;
use std::pin::Pin;
use std::task::{Context, Poll};

use tokio::task::{JoinError, JoinHandle};

/// A task the core spawned did not finish: it panicked, or the core stopped under it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TaskFailed {
    /// The panic's message, or that the core stopped.
    pub detail: String,
}

impl fmt::Display for TaskFailed {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "a core task failed: {}", self.detail)
    }
}

impl std::error::Error for TaskFailed {}

impl From<JoinError> for TaskFailed {
    fn from(error: JoinError) -> Self {
        if error.is_panic() {
            TaskFailed {
                detail: panic_message(error.into_panic()),
            }
        } else {
            TaskFailed {
                detail: "the core stopped".to_owned(),
            }
        }
    }
}

fn panic_message(payload: Box<dyn Any + Send>) -> String {
    match payload.downcast::<&'static str>() {
        Ok(text) => (*text).to_owned(),
        Err(payload) => match payload.downcast::<String>() {
            Ok(text) => *text,
            Err(_) => "a core task panicked".to_owned(),
        },
    }
}

/// The core's runtime: a multi-thread tokio runtime on threads named `hoard-core`.
#[derive(Debug)]
pub struct Core {
    // An `Option` so that `Drop` can take it: dropping a runtime on a thread that is
    // inside one panics, and `shutdown_background` does not.
    runtime: Option<tokio::runtime::Runtime>,
    /// Instead of `runtime`, the test-only paused runtime of [`Core::paused`].
    #[cfg(test)]
    paused: Option<Paused>,
}

impl Core {
    pub fn new() -> std::io::Result<Core> {
        Core::built_by(tokio::runtime::Builder::new_multi_thread())
    }

    /// A core of one worker thread, for tests of what must not hold one up: whatever does
    /// leaves the core with none.
    #[cfg(test)]
    pub(crate) fn of_one_worker() -> Core {
        let mut builder = tokio::runtime::Builder::new_multi_thread();
        builder.worker_threads(1);
        Core::built_by(builder).expect("a runtime of one worker builds")
    }

    fn built_by(mut builder: tokio::runtime::Builder) -> std::io::Result<Core> {
        builder.enable_time().thread_name("hoard-core");
        // The desktop's reqwest client needs the I/O driver; the Android library has no
        // client of its own in Rust and links no sockets.
        #[cfg(feature = "reqwest")]
        builder.enable_io();
        let runtime = builder.build()?;
        Ok(Core {
            runtime: Some(runtime),
            #[cfg(test)]
            paused: None,
        })
    }

    /// A core on tokio's paused clock, for tests of code that waits, retries or
    /// expires (docs/design/tooling.md, "Tests and time"): a current-thread runtime,
    /// started paused, driven on a thread of its own so that `run`, `spawn` and
    /// `spawn_detached` work as on [`Core::new`]'s runtime.
    ///
    /// The clock auto-advances: once every task on the core is idle, it jumps to the
    /// next timer, so timers fire in their order and take no real time. A wait run
    /// through it, `core.run(tokio::time::sleep(d))`, ends only after every timer on
    /// the core due before `d` has fired and its task has gone idle again: the
    /// sentinel for "no further attempt".
    ///
    /// Not for a test that waits on a real socket (`ScriptedServer`,
    /// `ReqwestHttpClient`): while a task waits on I/O the core is idle, and the clock
    /// would jump past that client's timeouts.
    #[cfg(test)]
    pub(crate) fn paused() -> Core {
        let mut builder = tokio::runtime::Builder::new_current_thread();
        builder.enable_time().start_paused(true);
        #[cfg(feature = "reqwest")]
        builder.enable_io();
        let runtime = builder.build().expect("a paused runtime builds");
        let handle = runtime.handle().clone();
        let (stop, stopped) = tokio::sync::oneshot::channel::<()>();
        let driver = std::thread::Builder::new()
            .name("hoard-core-paused".to_owned())
            .spawn(move || {
                // Ends when the sender is dropped; `shutdown_background` then cuts off
                // whatever task is left without waiting for blocking work, as on
                // `Core::new`'s runtime.
                let _ = runtime.block_on(stopped);
                runtime.shutdown_background();
            })
            .expect("the paused core's thread starts");
        Core {
            runtime: None,
            paused: Some(Paused {
                handle,
                stop: Some(stop),
                driver: Some(driver),
            }),
        }
    }

    fn handle(&self) -> &tokio::runtime::Handle {
        #[cfg(test)]
        if let Some(paused) = &self.paused {
            return &paused.handle;
        }
        self.runtime
            .as_ref()
            .expect("the runtime is held until drop")
            .handle()
    }

    /// Spawns `work` on the core's runtime now, and returns the wait for it. Dropping
    /// the returned future aborts the task.
    pub fn run<T: Send + 'static>(
        &self,
        work: impl Future<Output = T> + Send + 'static,
    ) -> impl Future<Output = Result<T, TaskFailed>> + Send + 'static {
        AbortOnDrop(self.handle().spawn(work))
    }

    /// Spawns `work` on the core's runtime now. The task stops when the returned handle
    /// is dropped.
    pub fn spawn(&self, work: impl Future<Output = ()> + Send + 'static) -> Task {
        Task(self.handle().spawn(work))
    }

    /// Spawns `work` on the core's runtime and lets it run to its end, whatever becomes
    /// of the caller. The core stopping still ends it.
    pub fn spawn_detached(&self, work: impl Future<Output = ()> + Send + 'static) {
        drop(self.handle().spawn(work));
    }

    /// Runs `work` on the core's runtime and waits for it on the calling thread, which
    /// must not be inside a runtime. For Rust callers with no executor of their own,
    /// such as the developer client.
    pub fn block_on<T: Send + 'static>(
        &self,
        work: impl Future<Output = T> + Send + 'static,
    ) -> Result<T, TaskFailed> {
        self.handle().block_on(self.run(work))
    }
}

impl Drop for Core {
    fn drop(&mut self) {
        if let Some(runtime) = self.runtime.take() {
            runtime.shutdown_background();
        }
        #[cfg(test)]
        if let Some(mut paused) = self.paused.take() {
            drop(paused.stop.take());
            let driver = paused.driver.take().expect("the driver is held until drop");
            // A task on the core that drops the core's last handle must not wait for
            // its own thread.
            if driver.thread().id() != std::thread::current().id() {
                let _ = driver.join();
            }
        }
    }
}

/// The thread that drives [`Core::paused`]'s runtime, and the way to stop it.
#[cfg(test)]
#[derive(Debug)]
struct Paused {
    handle: tokio::runtime::Handle,
    stop: Option<tokio::sync::oneshot::Sender<()>>,
    driver: Option<std::thread::JoinHandle<()>>,
}

/// Runs `work`, which may wait for a disk, for the platform or for a lock held through
/// either, without holding up the core: on a worker of a multi-thread runtime the worker's
/// other tasks go on on another thread meanwhile. On any other thread, an app's say, it
/// just runs. It may be nested. Its callers are synchronous, and what they do together is
/// not cut short by their task's end, as it could be between two `spawn_blocking`s.
pub(crate) fn blocking<R>(work: impl FnOnce() -> R) -> R {
    use tokio::runtime::{Handle, RuntimeFlavor};
    match Handle::try_current().map(|runtime| runtime.runtime_flavor()) {
        Ok(RuntimeFlavor::MultiThread) => tokio::task::block_in_place(work),
        _ => work(),
    }
}

/// A task spawned by [`Core::spawn`]. Dropping it aborts the task, which drops whatever
/// the task holds at its next await.
#[derive(Debug)]
pub struct Task(JoinHandle<()>);

impl Drop for Task {
    fn drop(&mut self) {
        self.0.abort();
    }
}

/// A task's wait that aborts the task when dropped.
struct AbortOnDrop<T>(JoinHandle<T>);

impl<T> Future for AbortOnDrop<T> {
    type Output = Result<T, TaskFailed>;

    fn poll(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        Pin::new(&mut self.0)
            .poll(cx)
            .map(|joined| joined.map_err(TaskFailed::from))
    }
}

impl<T> Drop for AbortOnDrop<T> {
    fn drop(&mut self) {
        self.0.abort();
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::mpsc;
    use std::task::{Wake, Waker};
    use std::thread::{self, Thread};
    use std::time::Duration;

    use super::*;
    use crate::api::ClientError;
    use crate::http::testing::HANG;

    /// Polls a future on the calling thread, which runs no tokio runtime.
    fn wait_for<F: Future>(future: F) -> F::Output {
        struct Unpark(Thread);
        impl Wake for Unpark {
            fn wake(self: Arc<Self>) {
                self.0.unpark();
            }
        }
        let waker = Waker::from(Arc::new(Unpark(thread::current())));
        let mut context = Context::from_waker(&waker);
        let mut future = std::pin::pin!(future);
        loop {
            match future.as_mut().poll(&mut context) {
                Poll::Ready(output) => return output,
                Poll::Pending => thread::park(),
            }
        }
    }

    async fn boom() -> u8 {
        panic!("the work broke")
    }

    async fn boom_formatted(what: &'static str) -> u8 {
        panic!("{what} broke")
    }

    #[test]
    fn work_runs_and_returns_from_a_plain_thread() {
        let core = Core::new().unwrap();
        assert_eq!(wait_for(core.run(async { 7 })), Ok(7));
        assert_eq!(core.block_on(async { 8 }), Ok(8));
    }

    #[test]
    fn a_panic_is_the_tasks_failure_with_its_message_from_a_plain_thread() {
        let core = Core::new().unwrap();
        let failed = wait_for(core.run(boom())).unwrap_err();
        assert_eq!(failed.detail, "the work broke");
        let error = ClientError::from(failed);
        assert!(
            matches!(&error, ClientError::Internal { detail } if detail == "the work broke"),
            "{error:?}"
        );
        // The core goes on.
        assert_eq!(wait_for(core.run(async { 1 })), Ok(1));
    }

    #[test]
    fn a_formatted_panic_keeps_its_message() {
        let core = Core::new().unwrap();
        let failed = core
            .block_on(boom_formatted("the formatted work"))
            .unwrap_err();
        assert_eq!(failed.detail, "the formatted work broke");
    }

    #[tokio::test]
    async fn a_panic_is_the_tasks_failure_when_awaited_from_tokio() {
        let core = Core::new().unwrap();
        let failed = core.run(boom()).await.unwrap_err();
        assert_eq!(failed.detail, "the work broke");
        // Dropping the core inside a runtime does not panic.
        drop(core);
    }

    /// Watches a task: it says when it has started, and when the future it runs has
    /// been dropped.
    struct Watched {
        started: mpsc::Receiver<()>,
        dropped: mpsc::Receiver<()>,
    }

    /// Sends on `dropped` when the task's future drops it.
    struct OnDrop(mpsc::Sender<()>);

    impl Drop for OnDrop {
        fn drop(&mut self) {
            let _ = self.0.send(());
        }
    }

    /// Work that says it has started, then waits for ever: only an abort ends it.
    fn watched() -> (Watched, impl Future<Output = ()> + Send + 'static) {
        let (started_tx, started) = mpsc::channel();
        let (dropped_tx, dropped) = mpsc::channel();
        let work = async move {
            let _guard = OnDrop(dropped_tx);
            started_tx.send(()).unwrap();
            std::future::pending::<()>().await;
        };
        (Watched { started, dropped }, work)
    }

    impl Watched {
        /// Bounds that turn a hang into a failure.
        fn wait_started(&self) {
            self.started.recv_timeout(HANG).expect("the task starts");
        }

        fn wait_dropped(&self) {
            self.dropped
                .recv_timeout(HANG)
                .expect("the task's future is dropped");
        }
    }

    #[test]
    fn dropping_the_future_aborts_the_task() {
        let core = Core::new().unwrap();
        let (watched, work) = watched();
        let wait = core.run(work);
        watched.wait_started();
        drop(wait);
        watched.wait_dropped();
    }

    #[test]
    fn dropping_a_spawned_task_aborts_it() {
        let core = Core::new().unwrap();
        let (watched, work) = watched();
        let task = core.spawn(work);
        watched.wait_started();
        drop(task);
        watched.wait_dropped();
    }

    #[test]
    fn a_paused_core_runs_an_hours_sleep_at_once() {
        let core = Core::paused();
        let (slept, woke) = mpsc::channel();
        let task = core.spawn(async move {
            #[allow(clippy::disallowed_methods, reason = "a test of the paused core: the sleep is what the test checks, an hour's sleep that a paused core runs at once")]
            tokio::time::sleep(Duration::from_secs(3600)).await;
            slept.send(()).unwrap();
        });
        // A bound that turns a hang into a failure; the hour itself takes no time.
        woke.recv_timeout(HANG).expect("the hour passes at once");
        drop(task);
        assert_eq!(
            core.block_on(async {
                #[allow(clippy::disallowed_methods, reason = "a test of the paused core: the sleep is what the test checks, an hour's sleep that a paused core runs at once")]
                tokio::time::sleep(Duration::from_secs(3600)).await;
                7
            }),
            Ok(7)
        );
    }

    #[test]
    fn a_paused_core_dropped_on_its_own_thread_does_not_wait_for_itself() {
        let core = Arc::new(Core::paused());
        let (dropped_tx, dropped) = mpsc::channel();
        let (go_tx, go) = tokio::sync::oneshot::channel::<()>();
        let held = Arc::clone(&core);
        core.spawn_detached(async move {
            go.await.unwrap();
            drop(held);
            dropped_tx.send(()).unwrap();
        });
        // The task now holds the last handle, and drops it on the core's own thread.
        drop(core);
        go_tx.send(()).unwrap();
        // A bound that turns a hang into a failure.
        dropped
            .recv_timeout(HANG)
            .expect("dropping the core on its own thread returns");
    }

    #[tokio::test]
    async fn a_paused_core_dropped_inside_a_runtime_cuts_its_tasks_off() {
        let core = Core::paused();
        let wait = core.run(std::future::pending::<()>());
        drop(core);
        assert_eq!(wait.await.unwrap_err().detail, "the core stopped");
    }

    #[test]
    fn a_task_the_stopping_core_cuts_off_is_a_failure() {
        let core = Core::new().unwrap();
        let wait = core.run(std::future::pending::<()>());
        drop(core);
        let failed = wait_for(wait).unwrap_err();
        assert_eq!(failed.detail, "the core stopped");
    }
}
