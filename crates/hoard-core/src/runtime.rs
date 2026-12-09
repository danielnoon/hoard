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
}

impl Core {
    pub fn new() -> std::io::Result<Core> {
        let mut builder = tokio::runtime::Builder::new_multi_thread();
        builder.enable_time().thread_name("hoard-core");
        // The desktop's reqwest client needs the I/O driver; the Android library has no
        // client of its own in Rust and links no sockets.
        #[cfg(feature = "reqwest")]
        builder.enable_io();
        let runtime = builder.build()?;
        Ok(Core {
            runtime: Some(runtime),
        })
    }

    fn runtime(&self) -> &tokio::runtime::Runtime {
        self.runtime
            .as_ref()
            .expect("the runtime is held until drop")
    }

    /// Spawns `work` on the core's runtime now, and returns the wait for it. Dropping
    /// the returned future aborts the task.
    pub fn run<T: Send + 'static>(
        &self,
        work: impl Future<Output = T> + Send + 'static,
    ) -> impl Future<Output = Result<T, TaskFailed>> + Send + 'static {
        AbortOnDrop(self.runtime().spawn(work))
    }

    /// Spawns `work` on the core's runtime now. The task stops when the returned handle
    /// is dropped.
    pub fn spawn(&self, work: impl Future<Output = ()> + Send + 'static) -> Task {
        Task(self.runtime().spawn(work))
    }

    /// Spawns `work` on the core's runtime and lets it run to its end, whatever becomes
    /// of the caller. The core stopping still ends it.
    pub fn spawn_detached(&self, work: impl Future<Output = ()> + Send + 'static) {
        drop(self.runtime().spawn(work));
    }

    /// Runs `work` on the core's runtime and waits for it on the calling thread, which
    /// must not be inside a runtime. For Rust callers with no executor of their own,
    /// such as the developer client.
    pub fn block_on<T: Send + 'static>(
        &self,
        work: impl Future<Output = T> + Send + 'static,
    ) -> Result<T, TaskFailed> {
        self.runtime().block_on(self.run(work))
    }
}

impl Drop for Core {
    fn drop(&mut self) {
        if let Some(runtime) = self.runtime.take() {
            runtime.shutdown_background();
        }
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
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::task::{Wake, Waker};
    use std::thread::{self, Thread};
    use std::time::Duration;

    use super::*;
    use crate::api::ClientError;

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

    #[test]
    fn dropping_the_future_aborts_the_task() {
        let core = Core::new().unwrap();
        let happened = Arc::new(AtomicBool::new(false));
        let flag = Arc::clone(&happened);
        let wait = core.run(async move {
            tokio::time::sleep(Duration::from_millis(300)).await;
            flag.store(true, Ordering::SeqCst);
        });
        thread::sleep(Duration::from_millis(50));
        drop(wait);
        thread::sleep(Duration::from_millis(600));
        assert!(!happened.load(Ordering::SeqCst), "the task ran on");
    }

    #[test]
    fn dropping_a_spawned_task_aborts_it() {
        let core = Core::new().unwrap();
        let happened = Arc::new(AtomicBool::new(false));
        let flag = Arc::clone(&happened);
        let task = core.spawn(async move {
            tokio::time::sleep(Duration::from_millis(300)).await;
            flag.store(true, Ordering::SeqCst);
        });
        thread::sleep(Duration::from_millis(50));
        drop(task);
        thread::sleep(Duration::from_millis(600));
        assert!(!happened.load(Ordering::SeqCst), "the task ran on");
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
