//! Throwaway, of the slice spike-windows-bindings: what the Windows app's own crate would
//! export beside `hoard-core`, in miniature, and a probe for cancelling.
#![cfg(windows)]

use std::fmt;
use std::future::poll_fn;
use std::sync::{Arc, Mutex};
use std::task::{Poll, Waker};
use std::time::Duration;

use hoard_core::http::{
    HttpClient, HttpError, HttpRequest, HttpResponse, LocalHttpClient, OpenResponse, Pipe,
    PipeServer, ReqwestHttpClient, ResponseBody, StreamTimeouts,
};
use hoard_core::libraries::{HoardCore, LibraryEntry, LibraryError};
use hoard_core::listener::{ListenerError, Listeners};
use hoard_core::runtime::{Core, TaskFailed};
use hoard_core::secrets::SecretStore;

uniffi::setup_scaffolding!();

/// The core for the bundled server on `pipe`: an object, a trait and an error of `hoard-core`.
#[uniffi::export]
pub fn open_bundled(
    pipe: String,
    store_dir: String,
    secrets: Arc<dyn SecretStore>,
) -> Result<Arc<HoardCore>, LibraryError> {
    HoardCore::new(
        Arc::new(ReqwestHttpClient::new()),
        secrets,
        store_dir,
        Some(Arc::new(local(pipe))),
        None,
    )
}

fn local(pipe: String) -> LocalHttpClient<Pipe> {
    LocalHttpClient::named_pipe(pipe, PipeServer::SameUser)
}

/// The core's client of the pipe, for C# to call.
#[uniffi::export]
pub fn pipe_client(pipe: String) -> Arc<dyn HttpClient> {
    Arc::new(OnRuntime {
        runtime: Arc::new(Core::new().expect("the client's runtime starts")),
        client: Arc::new(local(pipe)),
    })
}

/// The client polled on a runtime of its own: it needs tokio's, and C# polls a future on
/// whichever of its threads asks.
struct OnRuntime<T: ?Sized> {
    runtime: Arc<Core>,
    client: Arc<T>,
}

fn stopped(failed: TaskFailed) -> HttpError {
    HttpError::Unexpected {
        detail: failed.to_string(),
    }
}

#[async_trait::async_trait]
impl HttpClient for OnRuntime<LocalHttpClient<Pipe>> {
    async fn send(
        &self,
        request: HttpRequest,
        timeout: Duration,
    ) -> Result<HttpResponse, HttpError> {
        let client = self.client.clone();
        self.runtime
            .run(async move { client.send(request, timeout).await })
            .await
            .map_err(stopped)?
    }

    async fn open(
        &self,
        request: HttpRequest,
        timeouts: StreamTimeouts,
    ) -> Result<OpenResponse, HttpError> {
        let client = self.client.clone();
        let response = self
            .runtime
            .run(async move { client.open(request, timeouts).await })
            .await
            .map_err(stopped)??;
        Ok(OpenResponse {
            head: response.head,
            body: Arc::new(OnRuntime {
                runtime: self.runtime.clone(),
                client: response.body,
            }),
        })
    }
}

#[async_trait::async_trait]
impl ResponseBody for OnRuntime<dyn ResponseBody> {
    async fn next_chunk(&self) -> Result<Option<Vec<u8>>, HttpError> {
        let body = self.client.clone();
        self.runtime
            .run(async move { body.next_chunk().await })
            .await
            .map_err(stopped)?
    }

    fn release(&self) {
        self.client.release();
    }
}

/// What the supervisor says of the server.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum Phase {
    Starting,
    Running,
}

/// A record of this crate that holds one of `hoard-core`.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct WatchedState {
    pub phase: Phase,
    pub library: Option<LibraryEntry>,
}

/// An error of this crate.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Error)]
pub enum WatchedError {
    Already { phase: Phase },
}

impl fmt::Display for WatchedError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            WatchedError::Already { phase } => write!(f, "already {phase:?}"),
        }
    }
}

impl std::error::Error for WatchedError {}

/// A listener of this crate, whose error is `hoard-core`'s.
#[uniffi::export(foreign)]
pub trait WatchedListener: Send + Sync {
    fn on_change(&self, state: WatchedState) -> Result<(), ListenerError>;
}

/// The supervisor in miniature: an object of this crate, made with one of `hoard-core`.
#[derive(uniffi::Object)]
pub struct Watched {
    core: Arc<HoardCore>,
    /// The phase, and the count of its changes, from 1.
    phase: Mutex<(Phase, u64)>,
    listeners: Listeners<dyn WatchedListener>,
    /// Held through a round of calls: one at a time, as the core's one notifier makes them.
    telling: Mutex<()>,
}

#[uniffi::export]
impl Watched {
    #[uniffi::constructor]
    pub fn new(core: Arc<HoardCore>) -> Arc<Watched> {
        Arc::new(Watched {
            core,
            phase: Mutex::new((Phase::Starting, 1)),
            listeners: Listeners::default(),
            telling: Mutex::default(),
        })
    }

    pub fn state(&self) -> WatchedState {
        WatchedState {
            phase: self.phase.lock().expect("phase lock").0,
            library: self.core.state().libraries.into_iter().next(),
        }
    }

    pub fn watch(self: Arc<Self>, listener: Arc<dyn WatchedListener>) -> u64 {
        let id = self.listeners.add(listener);
        self.tell();
        id
    }

    pub fn unwatch(&self, id: u64) {
        self.listeners.remove(id);
    }

    pub fn enter(self: Arc<Self>, phase: Phase) -> Result<(), WatchedError> {
        {
            let mut held = self.phase.lock().expect("phase lock");
            if held.0 == phase {
                return Err(WatchedError::Already { phase });
            }
            *held = (phase, held.1 + 1);
        }
        self.tell();
        Ok(())
    }
}

impl Watched {
    /// Tells the listeners from a thread of Rust's, as the core does.
    fn tell(self: Arc<Self>) {
        std::thread::spawn(move || {
            let _one = self.telling.lock().expect("telling lock");
            let version = self.phase.lock().expect("phase lock").1;
            let state = self.state();
            self.listeners
                .notify(version, |listener| listener.on_change(state.clone()));
        });
    }
}

/// What became of [`Probe::hold`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum ProbeEnd {
    Released,
    Dropped,
}

#[derive(Default)]
struct ProbeState {
    released: bool,
    end: Option<ProbeEnd>,
    holding: Option<Waker>,
    asking: Option<Waker>,
}

/// Shows what becomes of a future C# gives up on.
#[derive(Default, uniffi::Object)]
pub struct Probe {
    state: Arc<Mutex<ProbeState>>,
}

#[uniffi::export]
impl Probe {
    #[uniffi::constructor]
    pub fn new() -> Arc<Probe> {
        Arc::default()
    }

    /// Waits until it is released or dropped.
    pub async fn hold(&self) {
        let _end = EndOnDrop(self.state.clone());
        poll_fn(|cx| {
            let mut state = self.state.lock().expect("probe lock");
            if state.released {
                return Poll::Ready(());
            }
            state.holding = Some(cx.waker().clone());
            Poll::Pending
        })
        .await;
    }

    pub fn release(&self) {
        let waker = {
            let mut state = self.state.lock().expect("probe lock");
            state.released = true;
            state.holding.take()
        };
        waker.into_iter().for_each(Waker::wake);
    }

    /// What became of `hold` so far.
    pub fn end(&self) -> Option<ProbeEnd> {
        self.state.lock().expect("probe lock").end
    }

    /// Waits for `hold` to end, and says how.
    pub async fn ended(&self) -> ProbeEnd {
        poll_fn(|cx| {
            let mut state = self.state.lock().expect("probe lock");
            match state.end {
                Some(end) => Poll::Ready(end),
                None => {
                    state.asking = Some(cx.waker().clone());
                    Poll::Pending
                }
            }
        })
        .await
    }
}

struct EndOnDrop(Arc<Mutex<ProbeState>>);

impl Drop for EndOnDrop {
    fn drop(&mut self) {
        let waker = {
            let mut state = self.0.lock().expect("probe lock");
            state.end = Some(if state.released {
                ProbeEnd::Released
            } else {
                ProbeEnd::Dropped
            });
            state.asking.take()
        };
        waker.into_iter().for_each(Waker::wake);
    }
}
