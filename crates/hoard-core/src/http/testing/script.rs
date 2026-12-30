//! Scripts, and the state a scripted server shares with the in-memory client: the
//! routes, the log of what the server saw, and the gates a case opens.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, OnceLock, Weak};
use std::time::Duration;

use tokio::sync::Notify;
use tokio::time::Instant;

/// One thing the server does while answering a request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Step {
    /// Send the response head. Without a `content-length` header the body is chunked.
    Head {
        status: u16,
        headers: Vec<(String, String)>,
    },
    /// Send part of the body. Empty chunks are skipped.
    Chunk(Vec<u8>),
    /// Complete the body: the last chunk of a chunked body; nothing for a sized one.
    Finish,
    Wait(Duration),
    /// Record that the gate was reached, then wait until the case opens it.
    Gate(u32),
    /// Close the connection.
    Drop,
    /// Do nothing until the client goes away.
    Hang,
    /// A whole sized response: `gzip` with `content-encoding: gzip` when the request
    /// accepts gzip, `identity` otherwise.
    Encoded {
        identity: Vec<u8>,
        gzip: Vec<u8>,
    },
}

/// The steps that answer requests for one path (the target without its query).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Route {
    pub path: String,
    pub steps: Vec<Step>,
}

impl Route {
    pub fn new(path: impl Into<String>) -> Self {
        Route {
            path: path.into(),
            steps: Vec::new(),
        }
    }

    pub fn head(mut self, status: u16, headers: &[(&str, &str)]) -> Self {
        let headers = headers
            .iter()
            .map(|(n, v)| (n.to_string(), v.to_string()))
            .collect();
        self.steps.push(Step::Head { status, headers });
        self
    }

    /// A head with `content-length` set to `length`.
    pub fn sized(self, status: u16, length: usize) -> Self {
        let length = length.to_string();
        self.head(status, &[("content-length", &length)])
    }

    pub fn chunk(mut self, bytes: impl AsRef<[u8]>) -> Self {
        self.steps.push(Step::Chunk(bytes.as_ref().to_vec()));
        self
    }

    pub fn finish(mut self) -> Self {
        self.steps.push(Step::Finish);
        self
    }

    pub fn wait(mut self, duration: Duration) -> Self {
        self.steps.push(Step::Wait(duration));
        self
    }

    pub fn gate(mut self, gate: u32) -> Self {
        self.steps.push(Step::Gate(gate));
        self
    }

    pub fn drop_connection(mut self) -> Self {
        self.steps.push(Step::Drop);
        self
    }

    pub fn hang(mut self) -> Self {
        self.steps.push(Step::Hang);
        self
    }

    pub fn encoded(mut self, identity: &[u8], gzip: &[u8]) -> Self {
        self.steps.push(Step::Encoded {
            identity: identity.to_vec(),
            gzip: gzip.to_vec(),
        });
        self
    }
}

/// A request as the server received it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecordedRequest {
    pub method: String,
    /// The path and query, as sent.
    pub target: String,
    /// Names in lower case, in the order received.
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
    /// Which connection carried it. The in-memory client uses one per exchange.
    pub connection: u64,
}

impl RecordedRequest {
    pub fn path(&self) -> &str {
        self.target.split('?').next().unwrap_or("")
    }

    /// The values of every header with this name, in order. `name` is in lower case.
    pub fn header_values<'a>(&'a self, name: &'a str) -> impl Iterator<Item = &'a str> + 'a {
        self.headers
            .iter()
            .filter(move |(n, _)| n == name)
            .map(|(_, v)| v.as_str())
    }
}

#[derive(Default)]
pub(crate) struct Log {
    pub(crate) requests: Vec<RecordedRequest>,
    gates_reached: HashSet<u32>,
    gates_open: HashSet<u32>,
    /// Connections the client closed or abandoned, and when.
    closed: HashMap<u64, Instant>,
    next_connection: u64,
}

/// What a scripted server and the in-memory client share.
pub(crate) struct ServerState {
    routes: Vec<Route>,
    log: Mutex<Log>,
    changed: Notify,
}

impl ServerState {
    pub(crate) fn new(routes: Vec<Route>) -> Self {
        ServerState {
            routes,
            log: Mutex::new(Log::default()),
            changed: Notify::new(),
        }
    }

    /// The steps for a target; a path with no route answers 404.
    pub(crate) fn steps_for(&self, target: &str) -> Vec<Step> {
        let path = target.split('?').next().unwrap_or("");
        match self.routes.iter().find(|r| r.path == path) {
            Some(route) => route.steps.clone(),
            None => Route::new(path).sized(404, 0).finish().steps,
        }
    }

    fn change<T>(&self, f: impl FnOnce(&mut Log) -> T) -> T {
        let result = f(&mut self.log.lock().expect("log lock"));
        self.changed.notify_waiters();
        result
    }

    pub(crate) fn read<T>(&self, f: impl FnOnce(&Log) -> T) -> T {
        f(&self.log.lock().expect("log lock"))
    }

    pub(crate) fn new_connection(&self) -> u64 {
        self.change(|log| {
            log.next_connection += 1;
            log.next_connection
        })
    }

    pub(crate) fn record(&self, request: RecordedRequest) {
        self.change(|log| log.requests.push(request));
    }

    pub(crate) fn mark_closed(&self, connection: u64) {
        self.change(|log| {
            log.closed.entry(connection).or_insert_with(Instant::now);
        });
    }

    pub(crate) fn reach_gate(&self, gate: u32) {
        self.change(|log| log.gates_reached.insert(gate));
    }

    pub(crate) fn open_gate(&self, gate: u32) {
        self.change(|log| log.gates_open.insert(gate));
    }

    /// Waits, without limit, until the case opens the gate.
    pub(crate) async fn gate_opened(&self, gate: u32) {
        self.wait_for(|log| log.gates_open.contains(&gate).then_some(()))
            .await
    }

    /// Waits until `f` returns a value.
    pub(crate) async fn wait_for<T>(&self, f: impl Fn(&Log) -> Option<T>) -> T {
        loop {
            let notified = self.changed.notified();
            tokio::pin!(notified);
            notified.as_mut().enable();
            if let Some(value) = self.read(&f) {
                return value;
            }
            notified.await;
        }
    }

    /// Waits up to `within` until `f` returns a value; `what` names it in the failure.
    pub(crate) async fn wait_within<T>(
        &self,
        within: Duration,
        what: &str,
        f: impl Fn(&Log) -> Option<T>,
    ) -> Result<T, String> {
        tokio::time::timeout(within, self.wait_for(f))
            .await
            .map_err(|_| format!("{what} did not happen within {within:?}"))
    }

    pub(crate) fn gate_reached(log: &Log, gate: u32) -> bool {
        log.gates_reached.contains(&gate)
    }

    pub(crate) fn closed_at(log: &Log, connection: u64) -> Option<Instant> {
        log.closed.get(&connection).copied()
    }
}

/// Live scripted servers by port, so the in-memory client can play a server's scripts
/// for its URLs without opening a connection.
fn registry() -> &'static Mutex<HashMap<u16, Weak<ServerState>>> {
    static REGISTRY: OnceLock<Mutex<HashMap<u16, Weak<ServerState>>>> = OnceLock::new();
    REGISTRY.get_or_init(Default::default)
}

pub(crate) fn register(port: u16, state: &Arc<ServerState>) {
    let mut servers = registry().lock().expect("registry lock");
    servers.retain(|_, s| s.strong_count() > 0);
    servers.insert(port, Arc::downgrade(state));
}

/// Removes the entry at `port`, if it is `state`'s: a server dropped late has lost its
/// port, which another server may have taken and registered since.
pub(crate) fn unregister(port: u16, state: &Arc<ServerState>) {
    let mut servers = registry().lock().expect("registry lock");
    if servers
        .get(&port)
        .is_some_and(|server| Weak::ptr_eq(server, &Arc::downgrade(state)))
    {
        servers.remove(&port);
    }
}

pub(crate) fn lookup(port: u16) -> Option<Arc<ServerState>> {
    registry()
        .lock()
        .expect("registry lock")
        .get(&port)
        .and_then(Weak::upgrade)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_server_dropped_late_leaves_the_next_ones_registration() {
        // A port no test server is given: it takes privilege to bind.
        let port = 1;
        let first = Arc::new(ServerState::new(Vec::new()));
        let second = Arc::new(ServerState::new(Vec::new()));
        register(port, &first);
        register(port, &second);
        unregister(port, &first);
        assert!(lookup(port).is_some_and(|found| Arc::ptr_eq(&found, &second)));
        unregister(port, &second);
        assert!(lookup(port).is_none());
    }
}
