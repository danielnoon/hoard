//! The way to a paired library: which of its addresses is used, and the device's token,
//! which goes to no other (docs/design/core.md, "A library's addresses").
//!
//! A [`Route`] is the only thing that hands out an address together with a token, and
//! only for the address that passed at the last choice. A choice is made when an address
//! is first needed and each time the one in use is doubted or the network changes; one is
//! made at a time, and all who need an address wait for it.

use std::fmt;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use hoard_api::ErrorCode;
use tokio::sync::watch;
use tokio::time::Instant;

use crate::addresses::{self, AddressGate, Choice, NotPassed};
use crate::api::{ClientError, DeviceToken};
use crate::http::{HttpClient, HttpHeader, HttpRequest};
use crate::runtime::{Core, Task};

/// An address that passed, and the choice it passed at.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Passed {
    pub address: String,
    /// The number of the choice, by which it is [doubted](Route::doubt).
    pub epoch: u64,
}

/// A choice at which no address passed.
#[derive(Debug, Clone)]
pub(crate) struct Failed {
    /// The number of the choice.
    pub epoch: u64,
    pub error: ClientError,
}

/// The library and the device a route is for.
pub(crate) struct Paired {
    /// `None` for a library kept from before there were IDs.
    pub library_id: Option<String>,
    pub device_id: i64,
    pub token: DeviceToken,
}

pub(crate) struct Route {
    core: Arc<Core>,
    http: Arc<dyn HttpClient>,
    gate: Option<Arc<dyn AddressGate>>,
    paired: Paired,
    /// Never held while anything but the route's own is called.
    state: Mutex<State>,
    /// How the last choice to end did: `None` when an address passed, or none has ended.
    /// Sent whenever one ends.
    ended: watch::Sender<Option<Failed>>,
    /// The address in use; `None` while there is none.
    chosen: watch::Sender<Option<Passed>>,
    /// Counts the changes of network.
    network: watch::Sender<u64>,
    /// Called when an address was chosen, before those who wait for it go on.
    on_chosen: Box<dyn Fn(&Route) + Send + Sync>,
}

struct State {
    /// What there is to choose from, the preferred first; at least one.
    addresses: Vec<String>,
    /// The address last chosen, or the one to name while none was.
    last: String,
    phase: Phase,
    /// The number of the last choice begun.
    epoch: u64,
    /// Counts the choices at which no address passed, and why none did at the last.
    failures: u64,
    failure: Option<ClientError>,
}

enum Phase {
    /// No choice was made yet, or none passed at the last.
    None,
    /// Dropping the task gives the choice up.
    Choosing {
        _task: Task,
    },
    Passed {
        passed: Passed,
        at: Instant,
    },
}

/// How long ago an address must have passed for a 401 the app got to put it in doubt. The
/// app may have sent the request without the token, while an address was being chosen, and
/// the library itself then answers so: heeding that would make choice after choice.
const SETTLED: Duration = Duration::from_secs(10);

impl Route {
    /// A route among `addresses`, at least one; `last` is the address to name until one
    /// is chosen. Nothing is asked until an address is needed.
    pub(crate) fn new(
        core: Arc<Core>,
        http: Arc<dyn HttpClient>,
        gate: Option<Arc<dyn AddressGate>>,
        paired: Paired,
        (addresses, last): (Vec<String>, String),
        on_chosen: impl Fn(&Route) + Send + Sync + 'static,
    ) -> Arc<Route> {
        Arc::new(Route {
            core,
            http,
            gate,
            paired,
            state: Mutex::new(State {
                addresses,
                last,
                phase: Phase::None,
                epoch: 0,
                failures: 0,
                failure: None,
            }),
            ended: watch::Sender::new(None),
            chosen: watch::Sender::new(None),
            network: watch::Sender::new(0),
            on_chosen: Box::new(on_chosen),
        })
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().expect("route lock")
    }

    pub(crate) fn token(&self) -> &DeviceToken {
        &self.paired.token
    }

    /// The addresses the next choice is among.
    pub(crate) fn set_addresses(&self, addresses: Vec<String>) {
        self.lock().addresses = addresses;
    }

    /// The address in use, or the one a choice gives: that under way, or one begun now.
    /// When no address passes, [`ClientError::NoAnswer`], or the refusal a device the
    /// library no longer knows gets.
    pub(crate) async fn current(self: &Arc<Self>) -> Result<Passed, ClientError> {
        let mut failures = None;
        loop {
            let mut ended = {
                let mut state = self.lock();
                match &state.phase {
                    Phase::Passed { passed, .. } => return Ok(passed.clone()),
                    Phase::Choosing { .. } => {}
                    Phase::None => match &state.failure {
                        // Of a choice this call waited for.
                        Some(failure) if failures.is_some_and(|seen| seen != state.failures) => {
                            return Err(failure.clone());
                        }
                        _ => self.begin(&mut state),
                    },
                }
                failures.get_or_insert(state.failures);
                // Under the lock, so that the end of the choice is not missed.
                self.ended.subscribe()
            };
            let _ = ended.changed().await;
        }
    }

    /// The address in use, if one is.
    pub(crate) fn peek(&self) -> Option<Passed> {
        match &self.lock().phase {
            Phase::Passed { passed, .. } => Some(passed.clone()),
            _ => None,
        }
    }

    /// Whether the address in use is still the one chosen at `epoch`.
    pub(crate) fn is_at(&self, epoch: u64) -> bool {
        self.peek().is_some_and(|passed| passed.epoch == epoch)
    }

    /// The address chosen at `epoch` is no longer trusted: another choice is begun. One
    /// that is not in use any more is ignored, so that however many requests fail at an
    /// address, they make one choice.
    pub(crate) fn doubt(self: &Arc<Self>, epoch: u64) {
        let mut state = self.lock();
        if matches!(&state.phase, Phase::Passed { passed, .. } if passed.epoch == epoch) {
            self.begin(&mut state);
        }
    }

    /// The app was answered 401 at `address`, by a request that may have had no token: it is
    /// doubted when it is the address in use and passed longer than [`SETTLED`] ago.
    pub(crate) fn doubt_if_settled(self: &Arc<Self>, address: &str) {
        let mut state = self.lock();
        if matches!(&state.phase, Phase::Passed { passed, at }
            if passed.address == address && at.elapsed() > SETTLED)
        {
            self.begin(&mut state);
        }
    }

    /// The device is on another network: the choice made is void, as is one under way,
    /// and another is begun, unless no address was ever needed.
    pub(crate) fn network_changed(self: &Arc<Self>) {
        {
            let mut state = self.lock();
            if state.epoch > 0 {
                self.begin(&mut state);
            }
        }
        // After the choice is begun: who tries again now waits for it.
        self.network.send_modify(|count| *count += 1);
    }

    /// Told of the address in use at each choice at which one passed, the same as before or
    /// another; and, as a choice begins, that none is, which it stays when none passes.
    pub(crate) fn watch(&self) -> watch::Receiver<Option<Passed>> {
        self.chosen.subscribe()
    }

    /// Told of each choice at which no address passed, until one does at a later choice.
    pub(crate) fn watch_failed(&self) -> watch::Receiver<Option<Failed>> {
        self.ended.subscribe()
    }

    /// Why no address passed at the last choice to end, when that was a later one than
    /// `epoch`.
    pub(crate) fn failed_since(&self, epoch: u64) -> Option<ClientError> {
        let ended = self.ended.borrow();
        let failed = ended.as_ref().filter(|failed| failed.epoch > epoch)?;
        Some(failed.error.clone())
    }

    /// Told at each change of network.
    pub(crate) fn watch_network(&self) -> watch::Receiver<u64> {
        self.network.subscribe()
    }

    /// `request`, whose URL is a path, for the address `passed`, with the token.
    pub(crate) fn address(&self, mut request: HttpRequest, passed: &Passed) -> HttpRequest {
        address(&mut request, &passed.address, Some(self.token()));
        request
    }

    /// `request`, whose URL is a path, for the platform to send: for the address in use,
    /// with the token, or while none is for the last one, without.
    pub(crate) fn address_media(&self, mut request: HttpRequest) -> HttpRequest {
        let state = self.lock();
        match &state.phase {
            Phase::Passed { passed, .. } => {
                address(&mut request, &passed.address, Some(self.token()));
            }
            _ => address(&mut request, &state.last, None),
        }
        request
    }

    /// The address in use, or the last that was.
    pub(crate) fn last(&self) -> String {
        self.lock().last.clone()
    }

    /// Begins a choice in place of whatever the route was at.
    fn begin(self: &Arc<Self>, state: &mut State) {
        state.epoch += 1;
        let (route, epoch, addresses) = (self.clone(), state.epoch, state.addresses.clone());
        let chooser = self.clone();
        // A task of its own, so that one that panics, in the platform's gate or its client,
        // ends the choice as failed.
        let choice = self
            .core
            .run(async move { chooser.choose(&addresses).await });
        let task = self.core.spawn(async move {
            let result = choice.await.unwrap_or_else(|failed| Err(failed.into()));
            route.end(epoch, result);
        });
        state.phase = Phase::Choosing { _task: task };
        // Under the lock, as is what `end` sends, so that they are told in their order.
        self.chosen
            .send_if_modified(|chosen| chosen.take().is_some());
    }

    async fn choose(&self, addresses: &[String]) -> Result<String, ClientError> {
        let Paired {
            library_id,
            device_id,
            token,
        } = &self.paired;
        let choice = addresses::choose(addresses, self.gate.as_deref(), |address| {
            addresses::prove(
                self.http.clone(),
                address,
                *device_id,
                token,
                library_id.as_deref(),
            )
        })
        .await;
        match choice {
            Choice {
                chosen: Some((address, ())),
                ..
            } => Ok(address),
            Choice {
                failures,
                held_back,
                ..
            } => Err(none_passed(failures, held_back)),
        }
    }

    /// Takes the end of the choice `epoch`, unless it was given up meanwhile.
    fn end(&self, epoch: u64, result: Result<String, ClientError>) {
        {
            let mut state = self.lock();
            if state.epoch != epoch {
                return;
            }
            // Both are sent under the lock, so that they are told in their order.
            match result {
                Ok(address) => {
                    let passed = Passed { address, epoch };
                    state.last.clone_from(&passed.address);
                    state.phase = Phase::Passed {
                        passed: passed.clone(),
                        at: Instant::now(),
                    };
                    self.chosen.send_replace(Some(passed));
                    // Who waits for the choice is woken below, after `on_chosen`.
                    self.ended.send_if_modified(|ended| {
                        *ended = None;
                        false
                    });
                }
                Err(error) => {
                    state.phase = Phase::None;
                    state.failures += 1;
                    state.failure = Some(error.clone());
                    self.ended.send_replace(Some(Failed { epoch, error }));
                    return;
                }
            }
        }
        (self.on_chosen)(self);
        self.ended.send_modify(|_| {});
    }
}

impl fmt::Debug for Route {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Route")
            .field("last", &self.last())
            .finish_non_exhaustive()
    }
}

/// Puts `base` before the path in the request's URL, and `token` in its headers.
pub(crate) fn address(request: &mut HttpRequest, base: &str, token: Option<&DeviceToken>) {
    request.url.insert_str(0, base);
    if let Some(token) = token {
        request.headers.push(HttpHeader::new(
            "authorization",
            format!("Bearer {}", token.as_str()),
        ));
    }
}

/// What it means that no address passed. That the library no longer knows the device is
/// concluded only when no address was held back and one gave the library's ID with a proof
/// that does not match; every other has answered, failed or run out of time by then.
fn none_passed(failures: Vec<(String, NotPassed)>, held_back: Vec<String>) -> ClientError {
    let removed = failures
        .iter()
        .any(|(_, why)| matches!(why, NotPassed::NotKnownHere));
    if removed && held_back.is_empty() {
        return ClientError::Refused {
            status: 401,
            code: ErrorCode::Unauthenticated,
            message: "the library no longer knows this device".to_owned(),
            mistakes: Vec::new(),
            collection: None,
            tag: None,
        };
    }
    let mut detail = failures
        .iter()
        .map(|(address, why)| match why {
            NotPassed::Failed(error) => format!("{address}: {error}"),
            _ => format!("{address}: not the library"),
        })
        .collect::<Vec<_>>();
    if !held_back.is_empty() {
        detail.push(format!("held back: {}", held_back.join(", ")));
    }
    ClientError::NoAnswer {
        detail: detail.join("; "),
        asked: failures.into_iter().map(|(address, _)| address).collect(),
        held_back,
    }
}

#[cfg(test)]
mod tests;
