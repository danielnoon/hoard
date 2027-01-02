//! The core's HTTP client of the bundled server, and the wait for a server's first answer
//! (docs/design/windows.md, "Starting and watching the server").

use std::ffi::OsString;
use std::io;
use std::os::windows::io::OwnedHandle;
use std::path::{Path, PathBuf};
use std::sync::mpsc::Sender;
use std::sync::{Arc, PoisonError, RwLock};
use std::thread;
use std::time::Duration;

use hoard_core::api::ApiClient;
use hoard_core::http::{
    HttpClient, HttpError, HttpRequest, HttpResponse, LocalHttpClient, OpenResponse, PipeServer,
    StreamTimeouts,
};
use hoard_core::runtime::Core;

use crate::library::Message;

/// How often a server that starts is asked whether it answers.
const ASK_EVERY: Duration = Duration::from_millis(100);

/// Reaches the present server, whichever that is, and nothing while there is none.
#[derive(Default)]
pub struct BundledClient(RwLock<Option<Arc<dyn HttpClient>>>);

impl BundledClient {
    /// From now on requests go to `client`, or nowhere.
    pub fn set(&self, client: Option<Arc<dyn HttpClient>>) {
        *self.0.write().unwrap_or_else(PoisonError::into_inner) = client;
    }

    fn present(&self) -> Result<Arc<dyn HttpClient>, HttpError> {
        let client = self.0.read().unwrap_or_else(PoisonError::into_inner);
        client.clone().ok_or_else(|| HttpError::Connect {
            detail: "the library's server is not running".to_owned(),
        })
    }
}

#[async_trait::async_trait]
impl HttpClient for BundledClient {
    async fn send(
        &self,
        request: HttpRequest,
        timeout: Duration,
    ) -> Result<HttpResponse, HttpError> {
        self.present()?.send(request, timeout).await
    }

    async fn open(
        &self,
        request: HttpRequest,
        timeouts: StreamTimeouts,
    ) -> Result<OpenResponse, HttpError> {
        self.present()?.open(request, timeouts).await
    }
}

/// Asks the server of `generation`, whose process is `server`, on a thread of its own until
/// it answers or is `gone`, and sends [`Message::Answered`]. An error if there is no thread.
pub fn wait_for_answer(
    library: PathBuf,
    server: OwnedHandle,
    generation: u64,
    gone: impl Fn() -> bool + Send + 'static,
    messages: Sender<Message>,
) -> io::Result<()> {
    thread::Builder::new()
        .name("server-answer".to_owned())
        .spawn(move || {
            let runtime = match Core::new() {
                Ok(runtime) => runtime,
                Err(error) => {
                    let _ = messages.send(Message::CoreFailed {
                        generation,
                        problem: format!("could not start a runtime: {error}"),
                    });
                    return;
                }
            };
            while !gone() {
                if let Some(pipe) = ask(&runtime, &library, &server) {
                    let _ = messages.send(Message::Answered { generation, pipe });
                    return;
                }
                #[allow(
                    clippy::disallowed_methods,
                    reason = "the app's poll for the server process to answer, on its own thread"
                )]
                thread::sleep(ASK_EVERY);
            }
        })?;
    Ok(())
}

/// Asks once; the name of the library's pipe if it is `server`'s and was answered on.
fn ask(runtime: &Core, library: &Path, server: &OwnedHandle) -> Option<OsString> {
    // An error until the server has made the library's folder.
    let pipe = hoard_pipe::name(library).ok()?;
    let server = PipeServer::Process(server.try_clone().ok()?);
    let client = ApiClient::local(Arc::new(LocalHttpClient::named_pipe(&pipe, server)));
    let answer = runtime.block_on(async move { client.server_info().await });
    matches!(answer, Ok(Ok(_))).then_some(pipe)
}
