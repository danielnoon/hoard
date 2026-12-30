//! The HTTP contract suite and what it runs on: scripts, a scripted server, and an
//! in-memory client. Exported through the bindings so a Kotlin test can run the suite
//! against its own client (docs/design/core.md, "The contract suite").

use std::fmt;
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use hoard_api::{Proof, ProveRequest};
use tokio::runtime::Runtime;
use tokio::sync::Semaphore;

use super::HttpClient;
use crate::addresses::proof;
use crate::api::DeviceToken;

mod cases;
mod gate;
#[cfg(feature = "local-pipe")]
mod local;
mod memory;
mod script;
mod server;

pub use gate::{At, GatedClient, RequestGate};
#[cfg(all(windows, feature = "local-pipe"))]
pub use local::local_over_pipe;
#[cfg(feature = "local-pipe")]
pub use local::{local_over_tcp, local_over_tcp_as_over_a_pipe};
pub use memory::MemoryHttpClient;
pub use script::{RecordedRequest, Route, Step};
pub use server::ScriptedServer;

/// How long a test waits for something before it calls the wait a hang
/// (docs/design/tooling.md, "Tests and time"). Nothing is measured against it: it is long
/// enough that a machine that stalls for seconds, as CI's do, does not reach it.
pub const HANG: Duration = Duration::from_secs(60);

/// Every case finishes within this, or fails: longer than any one wait in a case, so that
/// the wait's own message is the one seen.
const CASE_LIMIT: Duration = Duration::from_secs(150);

/// Why a contract case did not pass.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Error)]
pub enum HttpContractFailure {
    /// The client broke the contract, or the case could not run.
    Failed {
        detail: String,
    },
    UnknownCase {
        name: String,
    },
}

impl fmt::Display for HttpContractFailure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            HttpContractFailure::Failed { detail } => write!(f, "{detail}"),
            HttpContractFailure::UnknownCase { name } => write!(f, "no contract case {name:?}"),
        }
    }
}

impl std::error::Error for HttpContractFailure {}

/// The names of the HTTP contract's cases, in a stable order.
#[uniffi::export]
pub fn http_contract_cases() -> Vec<String> {
    cases::CASES.iter().map(|c| c.name.to_owned()).collect()
}

/// How a client under test says that it has begun to block in a read of a body, for one
/// that reads on a thread the case cannot see into: the case waits for it before it
/// releases, cancels or drops.
#[derive(uniffi::Object)]
pub struct ReadProbe {
    reads: Semaphore,
}

#[uniffi::export]
impl ReadProbe {
    #[allow(clippy::new_without_default)]
    #[uniffi::constructor]
    pub fn new() -> Arc<ReadProbe> {
        Arc::new(ReadProbe {
            reads: Semaphore::new(0),
        })
    }

    /// The client's test build calls this as it begins to block in a read.
    pub fn reading(&self) {
        self.reads.add_permits(1);
    }
}

impl ReadProbe {
    async fn wait(&self) {
        let read = self.reads.acquire().await;
        read.expect("the semaphore is never closed").forget();
    }
}

/// Runs one contract case against `client`; `probe` is the one the client reports to, if
/// it has one, and serves this case alone. The case runs on the testing module's own
/// runtime; the caller only waits for it, and cancelling the wait stops the case.
#[uniffi::export]
pub async fn run_http_contract_case(
    name: String,
    client: Arc<dyn HttpClient>,
    probe: Option<Arc<ReadProbe>>,
) -> Result<(), HttpContractFailure> {
    let case = cases::CASES
        .iter()
        .find(|c| c.name == name)
        .ok_or(HttpContractFailure::UnknownCase { name })?;
    // The timer is made inside the task: the caller's executor is not tokio's, and
    // `tokio::time::timeout` panics when made outside a runtime.
    let run = case.run;
    let task =
        runtime().spawn(async move { tokio::time::timeout(CASE_LIMIT, run(client, probe)).await });
    let _stop_if_cancelled = AbortOnDrop(task.abort_handle());
    match task.await {
        Ok(Ok(Ok(()))) => Ok(()),
        Ok(Ok(Err(detail))) => Err(HttpContractFailure::Failed { detail }),
        Ok(Err(_)) => Err(HttpContractFailure::Failed {
            detail: format!("the case did not finish within {CASE_LIMIT:?}"),
        }),
        Err(error) => Err(HttpContractFailure::Failed {
            detail: format!("the case panicked: {error}"),
        }),
    }
}

/// What a library with the ID `library_id` answers to the `POST /api/prove` with
/// `request_body`, when it knows the device whose token is `token`: 64 hex characters. For
/// a scripted server that stands in for a paired library, which gets no token until it has
/// answered this. With another token it is what a library that removed the device answers.
#[uniffi::export]
pub fn proof_answer(token: String, library_id: String, request_body: Vec<u8>) -> String {
    let request: ProveRequest =
        serde_json::from_slice(&request_body).expect("the body of a `prove` request");
    let challenge = blake3::Hash::from_hex(&request.challenge).expect("a challenge");
    let proof = proof(&DeviceToken::new(token), challenge.as_bytes())
        .expect("a token is 64 hex characters")
        .to_hex()
        .to_string();
    serde_json::to_string(&Proof { library_id, proof }).expect("an answer has a JSON form")
}

fn runtime() -> &'static Runtime {
    static RUNTIME: OnceLock<Runtime> = OnceLock::new();
    RUNTIME.get_or_init(|| {
        tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .thread_name("hoard-http-testing")
            .build()
            .expect("the HTTP testing runtime starts")
    })
}

struct AbortOnDrop(tokio::task::AbortHandle);

impl Drop for AbortOnDrop {
    fn drop(&mut self) {
        self.0.abort();
    }
}
