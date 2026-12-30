//! Choosing among a library's addresses (docs/design/auth.md, "Choosing an address").
//!
//! [`choose`] asks every address the same question at once and takes the earliest-listed
//! one that passed soon enough. What the question is, is its caller's: [`prove`] is a
//! paired library's ("Proving the library" there).

use std::future::{Future, poll_fn};
use std::pin::Pin;
use std::sync::Arc;
use std::task::Poll;
use std::time::Duration;

use hoard_api::{PROOF_LABEL, ProveRequest};
use tokio::time::{Instant, Sleep, sleep, timeout_at};

use crate::api::{ApiClient, ClientError, DeviceToken};
use crate::http::{HttpClient, HttpError};
use crate::listener::ListenerError;

/// How long an address has to pass.
pub(crate) const ASK_LIMIT: Duration = Duration::from_secs(3);

/// How long after the first address passed one listed before it is still preferred.
const PREFER_WITHIN: Duration = Duration::from_secs(1);

/// The most addresses of one library that are used.
pub const MOST: usize = 8;

/// The platform's say in which addresses may be asked anything now: Android holds back a
/// local one while the app lacks the permission to reach it.
#[uniffi::export(foreign)]
#[async_trait::async_trait]
pub trait AddressGate: Send + Sync {
    /// Whether a request may go to `address`. A failure, a Kotlin exception included, and
    /// no answer in time hold it back.
    async fn may_ask(&self, address: String) -> Result<bool, ListenerError>;
}

/// Whether the machine at `address` says who it is itself, by its certificate.
pub(crate) fn is_https(address: &str) -> bool {
    address.starts_with("https://")
}

/// The proof that whoever answers `challenge` holds the hash of `token`; `None` for a
/// text that is not a token.
pub(crate) fn proof(token: &DeviceToken, challenge: &[u8; 32]) -> Option<blake3::Hash> {
    let token = blake3::Hash::from_hex(token.as_str()).ok()?;
    let key = blake3::hash(token.as_bytes());
    let mut hasher = blake3::Hasher::new_keyed(key.as_bytes());
    Some(hasher.update(PROOF_LABEL).update(challenge).finalize())
}

/// Why an address of a paired library did not pass.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum NotPassed {
    /// It gave the library's own ID, with a proof that does not match: the library does
    /// not know this device, if it is the library.
    NotKnownHere,
    /// Another library's answer, or that of one this device keeps no ID for.
    NotThisLibrary,
    Failed(ClientError),
}

impl From<ClientError> for NotPassed {
    fn from(error: ClientError) -> Self {
        NotPassed::Failed(error)
    }
}

/// Asks `address` whether it is the library the device `device_id` is paired with: for
/// the proof over plain HTTP, and for the library's ID over HTTPS. The token is not sent.
/// `library_id` is `None` for a library kept from before there were IDs.
pub(crate) async fn prove(
    http: Arc<dyn HttpClient>,
    address: String,
    device_id: i64,
    token: &DeviceToken,
    library_id: Option<&str>,
) -> Result<(), NotPassed> {
    let https = is_https(&address);
    let client = ApiClient::anonymous(http, address).within(ASK_LIMIT);
    if https {
        let server = client.server_info().await?;
        return match library_id {
            Some(id) if id != server.library_id => Err(NotPassed::NotThisLibrary),
            _ => Ok(()),
        };
    }
    let mut challenge = [0; 32];
    getrandom::fill(&mut challenge).map_err(|error| ClientError::Internal {
        detail: format!("the operating system gave no random bytes: {error}"),
    })?;
    let answer = client
        .prove(ProveRequest {
            device: device_id,
            challenge: blake3::Hash::from_bytes(challenge).to_hex().to_string(),
        })
        .await?;
    // `Hash` compares in constant time.
    let matches = proof(token, &challenge)
        .zip(blake3::Hash::from_hex(&answer.proof).ok())
        .is_some_and(|(expected, given)| expected == given);
    if matches {
        Ok(())
    } else if library_id == Some(answer.library_id.as_str()) {
        Err(NotPassed::NotKnownHere)
    } else {
        Err(NotPassed::NotThisLibrary)
    }
}

/// What asking the addresses came to. Both lists are in the listed order; an address not
/// yet answered for when another was chosen is in neither.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Choice<T, E = ClientError> {
    /// The address chosen, and its answer.
    pub chosen: Option<(String, T)>,
    /// The addresses that were asked and did not pass, and why.
    pub failures: Vec<(String, E)>,
    /// The addresses the gate held back, which were asked nothing.
    pub held_back: Vec<String>,
}

enum Outcome<T, E> {
    Passed(T),
    Failed(E),
    HeldBack,
}

/// Asks every address at once, each with [`ASK_LIMIT`] from now for its gate and its
/// answer. The one chosen is the earliest-listed that passed by [`PREFER_WITHIN`] after
/// the first to pass, taken as soon as none listed before it can still pass. What is
/// unanswered then is dropped, which cancels its request.
pub(crate) async fn choose<T, E, F, Fut>(
    addresses: &[String],
    gate: Option<&dyn AddressGate>,
    ask: F,
) -> Choice<T, E>
where
    E: From<ClientError>,
    F: Fn(String) -> Fut,
    Fut: Future<Output = Result<T, E>>,
{
    let deadline = Instant::now() + ASK_LIMIT;
    let ask = &ask;
    let mut waiting: Vec<_> = addresses
        .iter()
        .map(|address| {
            Some(Box::pin(async move {
                if let Some(gate) = gate {
                    let may_ask = timeout_at(deadline, gate.may_ask(address.clone())).await;
                    if !matches!(may_ask, Ok(Ok(true))) {
                        return Outcome::HeldBack;
                    }
                }
                match timeout_at(deadline, ask(address.clone())).await {
                    Ok(Ok(answer)) => Outcome::Passed(answer),
                    Ok(Err(error)) => Outcome::Failed(error),
                    Err(_) => {
                        let error = ClientError::Http(HttpError::Timeout {
                            detail: format!("no answer in {} seconds", ASK_LIMIT.as_secs()),
                        });
                        Outcome::Failed(error.into())
                    }
                }
            }))
        })
        .collect();
    let mut outcomes: Vec<Option<Outcome<T, E>>> = addresses.iter().map(|_| None).collect();
    let mut preferring: Option<Pin<Box<Sleep>>> = None;

    let chosen = poll_fn(|cx| {
        for (asked, outcome) in waiting.iter_mut().zip(&mut outcomes) {
            if let Some(future) = asked
                && let Poll::Ready(answer) = future.as_mut().poll(cx)
            {
                *outcome = Some(answer);
                *asked = None;
            }
        }
        let passed = outcomes
            .iter()
            .position(|outcome| matches!(outcome, Some(Outcome::Passed(_))));
        let Some(passed) = passed else {
            return if waiting.iter().all(Option::is_none) {
                Poll::Ready(None)
            } else {
                Poll::Pending
            };
        };
        if waiting[..passed].iter().all(Option::is_none) {
            return Poll::Ready(Some(passed));
        }
        #[allow(
            clippy::disallowed_methods,
            reason = "the rule's own wait for an address listed earlier"
        )]
        let preferring = preferring.get_or_insert_with(|| Box::pin(sleep(PREFER_WITHIN)));
        preferring.as_mut().poll(cx).map(|()| Some(passed))
    })
    .await;

    let mut choice = Choice {
        chosen: None,
        failures: Vec::new(),
        held_back: Vec::new(),
    };
    for (index, (address, outcome)) in addresses.iter().zip(outcomes).enumerate() {
        match outcome {
            Some(Outcome::Passed(answer)) if chosen == Some(index) => {
                choice.chosen = Some((address.clone(), answer));
            }
            Some(Outcome::Failed(error)) => choice.failures.push((address.clone(), error)),
            Some(Outcome::HeldBack) => choice.held_back.push(address.clone()),
            Some(Outcome::Passed(_)) | None => {}
        }
    }
    choice
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use super::*;

    /// What an address does when asked: its answer after so many milliseconds. `None` is
    /// no answer at all.
    type Script = Option<(u64, Result<&'static str, ClientError>)>;

    fn refused() -> ClientError {
        ClientError::Http(HttpError::Connect {
            detail: "refused".into(),
        })
    }

    fn timed_out() -> ClientError {
        ClientError::Http(HttpError::Timeout {
            detail: "no answer in 3 seconds".into(),
        })
    }

    #[test]
    fn the_proof_is_the_designs_fixed_vector() {
        let token = DeviceToken::new("00".repeat(32));
        let expected = "68bed45737dd0b447e9a3d7ace895eabd45e8e539839c72b6d58203645948f79";
        assert_eq!(
            proof(&token, &[0x11; 32]).unwrap().to_hex().as_str(),
            expected
        );
        assert_eq!(proof(&DeviceToken::new("tok".into()), &[0x11; 32]), None);
    }

    fn names(count: usize) -> Vec<String> {
        ["a", "b", "c", "d"][..count]
            .iter()
            .map(|name| (*name).to_owned())
            .collect()
    }

    async fn after(millis: u64) {
        #[allow(
            clippy::disallowed_methods,
            reason = "a fake's answer, on the paused clock"
        )]
        sleep(Duration::from_millis(millis)).await;
    }

    /// Chooses among `a`, `b` and so on, which answer as `scripts` says. Gives the choice,
    /// the milliseconds it took, and what was asked and when.
    async fn run(
        scripts: &[Script],
        gate: Option<&dyn AddressGate>,
    ) -> (Choice<&'static str>, u64, Vec<(String, u64)>) {
        let start = Instant::now();
        let millis = || u64::try_from(start.elapsed().as_millis()).unwrap();
        let addresses = names(scripts.len());
        let asked = Mutex::new(Vec::new());
        let choice = choose(&addresses, gate, |address| {
            asked.lock().unwrap().push((address.clone(), millis()));
            let script = scripts[addresses.iter().position(|a| *a == address).unwrap()].clone();
            async move {
                match script {
                    Some((wait, answer)) => {
                        after(wait).await;
                        answer
                    }
                    None => std::future::pending().await,
                }
            }
        })
        .await;
        let took = millis();
        (choice, took, asked.into_inner().unwrap())
    }

    fn chosen(choice: &Choice<&'static str>) -> Option<String> {
        choice.chosen.as_ref().map(|(address, _)| address.clone())
    }

    #[tokio::test(start_paused = true)]
    async fn every_address_is_asked_at_once() {
        let (choice, took, asked) = run(&[None, None, Some((5, Ok("c")))], None).await;
        assert_eq!(
            asked,
            [("a".into(), 0), ("b".into(), 0), ("c".into(), 0)] as [(String, u64); 3]
        );
        assert_eq!(choice.chosen, Some(("c".into(), "c")));
        assert_eq!(took, 1005);
    }

    #[tokio::test(start_paused = true)]
    async fn the_earliest_listed_within_a_second_of_the_first_is_chosen() {
        // `b` passes in time; `a`, listed before it, has the rest of the second.
        let scripts = [
            Some((1400, Ok("a"))),
            Some((900, Ok("b"))),
            Some((500, Ok("c"))),
        ];
        let (choice, took, _) = run(&scripts, None).await;
        assert_eq!((chosen(&choice), took), (Some("a".into()), 1400));

        // The second runs from the first pass, not from the latest.
        let scripts = [
            Some((1600, Ok("a"))),
            Some((900, Ok("b"))),
            Some((500, Ok("c"))),
        ];
        let (choice, took, _) = run(&scripts, None).await;
        assert_eq!((chosen(&choice), took), (Some("b".into()), 1500));
    }

    #[tokio::test(start_paused = true)]
    async fn the_first_listed_is_chosen_as_soon_as_it_passes() {
        let (choice, took, _) = run(&[Some((20, Ok("a"))), None], None).await;
        assert_eq!((chosen(&choice), took), (Some("a".into()), 20));
    }

    #[tokio::test(start_paused = true)]
    async fn one_with_every_earlier_one_failed_is_chosen_at_once() {
        // Failed before it passed, and failed while it was waiting.
        for failed_at in [10, 300] {
            let scripts = [
                Some((failed_at, Err(refused()))),
                Some((100, Ok("b"))),
                None,
            ];
            let (choice, took, _) = run(&scripts, None).await;
            assert_eq!(
                (chosen(&choice), took),
                (Some("b".into()), failed_at.max(100))
            );
            assert_eq!(choice.failures, [("a".into(), refused())]);
        }
    }

    #[tokio::test(start_paused = true)]
    async fn an_address_has_three_seconds_and_none_passed_is_known_by_then() {
        let scripts = [
            None,
            Some((3001, Ok("b"))),
            Some((40, Err(refused()))),
            Some((3500, Err(refused()))),
        ];
        let (choice, took, _) = run(&scripts, None).await;
        assert_eq!(took, 3000);
        assert_eq!(
            choice,
            Choice {
                chosen: None,
                failures: vec![
                    ("a".into(), timed_out()),
                    ("b".into(), timed_out()),
                    ("c".into(), refused()),
                    ("d".into(), timed_out()),
                ],
                held_back: vec![],
            }
        );
        // One that passes late in the three seconds waits for no more than them.
        let (choice, took, _) = run(&[None, Some((2900, Ok("b")))], None).await;
        assert_eq!((chosen(&choice), took), (Some("b".into()), 3000));
    }

    /// Lets `a` through after a while, holds `b` back, fails for `c`, and never answers
    /// for `d`.
    struct Gate;

    #[async_trait::async_trait]
    impl AddressGate for Gate {
        async fn may_ask(&self, address: String) -> Result<bool, ListenerError> {
            match address.as_str() {
                "a" => {
                    after(2000).await;
                    Ok(true)
                }
                "b" => Ok(false),
                "c" => Err(ListenerError::Failed {
                    detail: "IllegalStateException".into(),
                }),
                _ => std::future::pending().await,
            }
        }
    }

    #[tokio::test(start_paused = true)]
    async fn an_address_held_back_is_asked_nothing_and_named() {
        let passes = || Some((0, Ok("yes")));
        let scripts = [Some((10, Err(refused()))), passes(), passes(), passes()];
        let (choice, took, asked) = run(&scripts, Some(&Gate)).await;
        assert_eq!(asked, [("a".to_owned(), 2000)]);
        assert_eq!(took, 3000);
        assert_eq!(
            choice,
            Choice {
                chosen: None,
                failures: vec![("a".into(), refused())],
                held_back: vec!["b".into(), "c".into(), "d".into()],
            }
        );
    }

    #[tokio::test(start_paused = true)]
    async fn the_gates_time_counts_in_the_three_seconds() {
        let (choice, took, _) = run(&[Some((1500, Ok("a")))], Some(&Gate)).await;
        assert_eq!(took, 3000);
        assert_eq!(choice.failures, [("a".into(), timed_out())]);
    }

    /// Notes when it is dropped, as a request in flight is cancelled.
    struct Dropped<'a>(&'a Mutex<Vec<String>>, String);

    impl Drop for Dropped<'_> {
        fn drop(&mut self) {
            self.0.lock().unwrap().push(self.1.clone());
        }
    }

    #[tokio::test(start_paused = true)]
    async fn what_is_unanswered_when_one_is_chosen_is_dropped() {
        let dropped = Mutex::new(Vec::new());
        let choice = choose(&names(2), None, |address| {
            let request = Dropped(&dropped, address.clone());
            async move {
                let _request = request;
                if address != "a" {
                    std::future::pending::<()>().await;
                }
                Ok::<_, ClientError>(())
            }
        })
        .await;
        assert_eq!(choice.chosen, Some(("a".into(), ())));
        assert_eq!(*dropped.lock().unwrap(), ["a", "b"]);
    }
}
