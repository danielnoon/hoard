//! Pairing this device with a library from a link (docs/design/auth.md, "Pairing").
//!
//! A link, `hoard://pair?to=<address>&to=<another>&code=<code>`, comes from a QR code or
//! pasted text. [`look`] shows what it would do and uses nothing up; [`pair`] uses the
//! code and gives the device token, which its caller keeps. Each asks every address of
//! the link who it is, and goes on at the one [`addresses::choose`] gives.

use std::sync::Arc;

use hoard_api::{CodeContents, Device, ServerInfo, UseCode, User};

use crate::addresses::{self, ASK_LIMIT, AddressGate, Choice};
use crate::api::{ApiClient, ClientError, DeviceToken};
use crate::http::{HttpClient, HttpError};

/// A parsed pairing link.
#[derive(Clone, PartialEq, Eq)]
pub struct PairingLink {
    addresses: Vec<String>,
    code: String,
}

impl PairingLink {
    /// The library's addresses, in the link's order: base URLs with no trailing `/`, at
    /// least one, at most [`addresses::MOST`] and no two the same.
    pub fn addresses(&self) -> &[String] {
        &self.addresses
    }

    /// The code, in lower case.
    pub fn code(&self) -> &str {
        &self.code
    }
}

impl std::fmt::Debug for PairingLink {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PairingLink")
            .field("addresses", &self.addresses)
            .field("code", &"…")
            .finish()
    }
}

/// Reads a link. One from a library that still names one address, in `at`, is
/// [`ClientError::OlderLink`]; anything else that is not a link is
/// [`ClientError::NotAPairingLink`]. A key it does not know is ignored.
pub fn parse(text: &str) -> Result<PairingLink, ClientError> {
    const PREFIX: &str = "hoard://pair?";
    let not_a_link = || ClientError::NotAPairingLink;
    let text = text.trim();
    let query = match text.get(..PREFIX.len()) {
        Some(head) if head.eq_ignore_ascii_case(PREFIX) => &text[PREFIX.len()..],
        _ => return Err(not_a_link()),
    };
    let pairs: Vec<(String, String)> =
        serde_urlencoded::from_str(query).map_err(|_| not_a_link())?;
    let values = |key: &'static str| {
        pairs
            .iter()
            .filter(move |(name, _)| name == key)
            .map(|(_, value)| value.as_str())
    };

    let mut codes = values("code");
    let code = match (codes.next(), codes.next()) {
        (Some(code), None) => code,
        _ => return Err(not_a_link()),
    };
    if code.len() != 32 || !code.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(not_a_link());
    }

    let mut addresses = Vec::new();
    for to in values("to") {
        let address = normalize(to).ok_or_else(not_a_link)?;
        if !addresses.contains(&address) {
            addresses.push(address);
        }
    }
    if addresses.is_empty() {
        return Err(match values("at").next() {
            Some(_) => ClientError::OlderLink,
            None => not_a_link(),
        });
    }
    addresses.truncate(addresses::MOST);
    Ok(PairingLink {
        addresses,
        code: code.to_ascii_lowercase(),
    })
}

/// What a text is, when it is a pairing link.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum LinkRead {
    /// The addresses the link names, as [`parse`] normalizes them, in its order.
    Addresses { addresses: Vec<String> },
    /// A link of a library too old to pair with, which needs updating.
    OlderLibrary,
}

/// What the text is as a pairing link, or `None` for text that is not one. How an app
/// tells a pairing link from other text, and learns where it points before any request.
#[uniffi::export]
pub fn pairing_link(text: String) -> Option<LinkRead> {
    match parse(&text) {
        Ok(link) => Some(LinkRead::Addresses {
            addresses: link.addresses,
        }),
        Err(ClientError::OlderLink) => Some(LinkRead::OlderLibrary),
        Err(_) => None,
    }
}

/// An `http://` or `https://` URL with a host and no query or fragment, its trailing
/// `/` removed and its scheme and authority (the host) in lower case, its path as is.
pub(crate) fn normalize(address: &str) -> Option<String> {
    if address.contains(['?', '#']) {
        return None;
    }
    let (scheme, rest) = address.split_once("://")?;
    let scheme = scheme.to_ascii_lowercase();
    if scheme != "http" && scheme != "https" {
        return None;
    }
    let rest = rest.trim_end_matches('/');
    let (authority, path) = match rest.find('/') {
        Some(slash) => rest.split_at(slash),
        None => (rest, ""),
    };
    if authority.is_empty() {
        return None;
    }
    Some(format!(
        "{scheme}://{}{path}",
        authority.to_ascii_lowercase()
    ))
}

/// The key under which a library's token is kept: `id` is the library's ID, or its
/// address for one kept from before libraries had IDs.
pub fn token_key(id: &str) -> String {
    format!("device-token {id}")
}

/// Why looking at a link or pairing from it failed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Unpaired {
    pub error: ClientError,
    /// The addresses that were asked, in the link's order.
    pub asked: Vec<String>,
    /// The addresses the platform held back, in the link's order.
    pub held_back: Vec<String>,
}

/// The address a link's library answered at, which is the one to use.
struct Reached {
    client: ApiClient,
    address: String,
    server: ServerInfo,
    held_back: Vec<String>,
}

impl Reached {
    /// A failure of what followed at the chosen address.
    fn unpaired(&self, link: &PairingLink, error: ClientError) -> Unpaired {
        Unpaired::new(link, error, self.held_back.clone())
    }
}

impl Unpaired {
    fn new(link: &PairingLink, error: ClientError, held_back: Vec<String>) -> Unpaired {
        Unpaired {
            error,
            asked: link
                .addresses
                .iter()
                .filter(|address| !held_back.contains(address))
                .cloned()
                .collect(),
            held_back,
        }
    }
}

/// Asks every address of the link who it is, and chooses one that speaks this client's
/// API and names its library.
#[allow(clippy::result_large_err, reason = "made once, as a pairing fails")]
async fn reach(
    http: Arc<dyn HttpClient>,
    gate: Option<&dyn AddressGate>,
    link: &PairingLink,
) -> Result<Reached, Unpaired> {
    let choice = addresses::choose(&link.addresses, gate, |address| {
        let client = ApiClient::anonymous(http.clone(), address).within(ASK_LIMIT);
        async move {
            let server = client.check_version().await?;
            if !is_library_id(&server.library_id) {
                return Err(ClientError::Protocol {
                    detail: "the library's ID is not 32 lowercase hex characters".to_owned(),
                });
            }
            Ok(server)
        }
    })
    .await;
    match choice {
        Choice {
            chosen: Some((address, server)),
            held_back,
            ..
        } => Ok(Reached {
            client: ApiClient::anonymous(http, address.clone()),
            address,
            server,
            held_back,
        }),
        Choice {
            failures,
            held_back,
            ..
        } => {
            let error = failure_of_all(failures, !held_back.is_empty());
            Err(Unpaired::new(link, error, held_back))
        }
    }
}

fn is_library_id(id: &str) -> bool {
    id.len() == 32
        && id
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// Which failure speaks for a link none of whose addresses passed: another API version,
/// since updating is what helps; else no answer, when an address that was held back might
/// have passed or when none answered; else what was wrong with the first answer. Each is
/// the first listed of its kind.
fn failure_of_all(failures: Vec<(String, ClientError)>, some_held_back: bool) -> ClientError {
    let first = |is: fn(&ClientError) -> bool| {
        failures
            .iter()
            .map(|(_, error)| error)
            .find(|error| is(error))
            .cloned()
    };
    let version = first(|error| {
        matches!(
            error,
            ClientError::ServerTooNew { .. } | ClientError::ServerTooOld { .. }
        )
    });
    if let Some(error) = version {
        return error;
    }
    if !some_held_back && let Some(error) = first(answered) {
        return error;
    }
    match first(|error| !answered(error)) {
        Some(ClientError::Http(
            error @ (HttpError::Connect { .. }
            | HttpError::Timeout { .. }
            | HttpError::ConnectionLost { .. }),
        )) => ClientError::Http(error),
        // A failure the platform did not classify is no answer either, and is told as one.
        Some(error) => no_connection(error.to_string()),
        None => no_connection("the platform held back an address".to_owned()),
    }
}

/// Whether the failure is of an answer: something came back from the address.
fn answered(error: &ClientError) -> bool {
    !matches!(
        error,
        ClientError::Http(
            HttpError::Connect { .. }
                | HttpError::Timeout { .. }
                | HttpError::Cancelled
                | HttpError::ConnectionLost { .. }
                | HttpError::Unexpected { .. }
        )
    )
}

fn no_connection(detail: String) -> ClientError {
    ClientError::Http(HttpError::Connect { detail })
}

/// What a link offers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Look {
    /// The address that was chosen, which answered.
    pub address: String,
    pub server: ServerInfo,
    pub code: CodeContents,
}

/// Chooses an address of the link's library, then reads what the code would do. Uses
/// nothing up: the code stays usable.
#[allow(clippy::result_large_err, reason = "made once, as a pairing fails")]
pub async fn look(
    http: Arc<dyn HttpClient>,
    gate: Option<&dyn AddressGate>,
    link: &PairingLink,
) -> Result<Look, Unpaired> {
    let reached = reach(http, gate, link).await?;
    let code = reached
        .client
        .read_code(&link.code)
        .await
        .map_err(|error| reached.unpaired(link, error))?;
    Ok(Look {
        address: reached.address,
        server: reached.server,
        code,
    })
}

/// A device paired with a library.
#[derive(Debug, Clone)]
pub struct Paired {
    /// The address the code was used at.
    pub address: String,
    pub library_id: String,
    /// The new device's token, for the caller to keep under [`token_key`].
    pub token: DeviceToken,
    pub user: User,
    pub device: Device,
    pub library_name: String,
}

/// Chooses an address of the link's library and uses the code there to make this device.
/// A use whose answer is lost is not tried at another address: the code may be used up.
///
/// A caller that then fails to keep the token leaves the device paired on the server: the
/// code cannot be used again, so the person revokes that device and asks for a new code.
#[allow(clippy::result_large_err, reason = "made once, as a pairing fails")]
pub async fn pair(
    http: Arc<dyn HttpClient>,
    gate: Option<&dyn AddressGate>,
    link: &PairingLink,
    device_name: String,
) -> Result<Paired, Unpaired> {
    let reached = reach(http, gate, link).await?;
    let paired = reached
        .client
        .use_code(UseCode {
            code: link.code.clone(),
            device_name,
        })
        .await
        // An address was reached, so whatever was held back is not why this failed, and an
        // app must not send the code again for it: the server may have used it already.
        .map_err(|error| Unpaired {
            held_back: Vec::new(),
            ..reached.unpaired(link, error)
        })?;
    Ok(Paired {
        address: reached.address,
        library_id: reached.server.library_id,
        token: DeviceToken::new(paired.token),
        user: paired.user,
        device: paired.device,
        library_name: paired.library_name,
    })
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;
    use std::time::Duration;

    use hoard_api::API_VERSION;

    use super::*;
    use crate::http::{HttpRequest, HttpResponse, HttpResponseHead, OpenResponse, StreamTimeouts};
    use crate::libraries::PairingError;
    use crate::listener::ListenerError;

    const CODE: &str = "0123456789abcdef0123456789abcdef";

    fn link(to: &[&str], code: &str) -> String {
        let to: String = to.iter().map(|to| format!("to={to}&")).collect();
        format!("hoard://pair?{to}code={code}")
    }

    fn addresses(text: &str) -> Vec<String> {
        match pairing_link(text.to_owned()) {
            Some(LinkRead::Addresses { addresses }) => addresses,
            other => panic!("{text}: {other:?}"),
        }
    }

    #[test]
    fn a_link_parses_with_its_addresses_in_order() {
        let parsed = parse(&format!(
            "  {}\n",
            link(
                &[
                    "http%3A%2F%2F100.64.0.1%3A4673",
                    "http%3A%2F%2F10.0.0.5%3A4673"
                ],
                CODE
            )
        ))
        .unwrap();
        assert_eq!(
            parsed.addresses(),
            ["http://100.64.0.1:4673", "http://10.0.0.5:4673"]
        );
        assert_eq!(parsed.code(), CODE);
    }

    #[test]
    fn the_code_is_lowered_and_a_trailing_slash_dropped() {
        let parsed = parse(&link(
            &["https%3A%2F%2Fhoard.example%2F"],
            &CODE.to_uppercase(),
        ))
        .unwrap();
        assert_eq!(parsed.addresses(), ["https://hoard.example"]);
        assert_eq!(parsed.code(), CODE);
    }

    #[test]
    fn case_in_the_scheme_and_host_is_ignored_and_the_path_kept() {
        let text = format!("HOARD://Pair?to=HTTP%3A%2F%2FMy-Host%3A4673%2FLib%2F&code={CODE}");
        assert_eq!(addresses(&text), ["http://my-host:4673/Lib"]);
    }

    #[test]
    fn a_repeated_address_counts_once_and_eight_are_used() {
        let host = |n: usize| format!("http%3A%2F%2Fh{n}");
        let mut to: Vec<String> = (0..10).map(host).collect();
        to.insert(1, "HTTP%3A%2F%2FH0%2F".to_owned());
        let to: Vec<&str> = to.iter().map(String::as_str).collect();
        let expected: Vec<String> = (0..8).map(|n| format!("http://h{n}")).collect();
        assert_eq!(addresses(&link(&to, CODE)), expected);
    }

    #[test]
    fn a_key_it_does_not_know_and_an_at_beside_a_to_are_ignored() {
        let text = format!("hoard://pair?v=2&at=http%3A%2F%2Fold&code={CODE}&to=http%3A%2F%2Fx");
        assert_eq!(addresses(&text), ["http://x"]);
    }

    #[test]
    fn a_link_with_at_and_no_to_is_an_older_librarys() {
        let text = format!("hoard://pair?at=http%3A%2F%2Fx&code={CODE}");
        assert_eq!(parse(&text), Err(ClientError::OlderLink));
        assert_eq!(pairing_link(text), Some(LinkRead::OlderLibrary));
        assert_eq!(
            PairingError::from(ClientError::OlderLink),
            PairingError::UpdateServer
        );
    }

    #[test]
    fn what_is_not_a_link_is_refused() {
        let to = "http%3A%2F%2Fx";
        for text in [
            "".to_owned(),
            "hello".to_owned(),
            format!("https://pair?to={to}&code={CODE}"),
            format!("hoard://join?to={to}&code={CODE}"),
            format!("hoard://pair?to={to}"),
            format!("hoard://pair?at={to}"),
            format!("hoard://pair?at={to}&code=0123"),
            format!("hoard://pair?code={CODE}"),
            format!("hoard://pair?to={to}&code={CODE}&code={CODE}"),
            link(&[to], "0123"),
            link(&[to], &"g".repeat(32)),
            link(&["ftp%3A%2F%2Fx"], CODE),
            link(&["localhost"], CODE),
            link(&["http%3A%2F%2F"], CODE),
            link(&["http%3A%2F%2F%2F"], CODE),
            link(&["http%3A%2F%2Fx%3Fa%3Db"], CODE),
            link(&["http%3A%2F%2Fx%23f"], CODE),
            // One bad address among good ones, past the eighth too.
            link(&[to, "ftp%3A%2F%2Fx"], CODE),
            link(&[&[to; 9][..], &["localhost"]].concat(), CODE),
            // Nor does an `at` save it.
            format!("hoard://pair?at={to}&to=&code={CODE}"),
        ] {
            assert_eq!(parse(&text), Err(ClientError::NotAPairingLink), "{text}");
            assert_eq!(pairing_link(text), None);
        }
    }

    #[test]
    fn debug_hides_the_code() {
        let shown = format!("{:?}", parse(&link(&["http%3A%2F%2Fx"], CODE)).unwrap());
        assert!(
            shown.contains("http://x") && !shown.contains(CODE),
            "{shown}"
        );
    }

    #[test]
    fn the_token_key_names_the_library() {
        assert_eq!(token_key("http://x:1"), "device-token http://x:1");
    }

    /// A status and a body, or no response.
    type Answer = Result<(u16, String), HttpError>;

    /// Answers `server-info` by host, as the test says, and a code's read as one that was
    /// used. A host with no answer never gives one. Notes the hosts asked and the limits.
    struct Hosts {
        answers: Vec<(&'static str, Answer)>,
        asked: Mutex<Vec<(String, Duration)>>,
    }

    impl Hosts {
        fn new(answers: impl IntoIterator<Item = (&'static str, Answer)>) -> Arc<Hosts> {
            Arc::new(Hosts {
                answers: answers.into_iter().collect(),
                asked: Mutex::default(),
            })
        }

        fn asked(&self) -> Vec<String> {
            let asked = self.asked.lock().unwrap();
            asked.iter().map(|(url, _)| url.clone()).collect()
        }
    }

    #[async_trait::async_trait]
    impl HttpClient for Hosts {
        async fn send(
            &self,
            request: HttpRequest,
            limit: Duration,
        ) -> Result<HttpResponse, HttpError> {
            self.asked
                .lock()
                .unwrap()
                .push((request.url.clone(), limit));
            let (host, path) = request.url["http://".len()..].split_once('/').unwrap();
            let lost = format!("{host}/{path}");
            if let Some((_, answer)) = self.answers.iter().find(|(name, _)| *name == lost) {
                answer.clone()?;
            }
            let (status, body) = if path == "api/server-info" {
                match self.answers.iter().find(|(name, _)| *name == host) {
                    Some((_, answer)) => answer.clone()?,
                    None => std::future::pending().await,
                }
            } else {
                (410, r#"{"code":"code_used","message":"used"}"#.to_owned())
            };
            Ok(HttpResponse {
                head: HttpResponseHead {
                    status,
                    headers: vec![],
                },
                body: body.into_bytes(),
            })
        }

        async fn open(&self, _: HttpRequest, _: StreamTimeouts) -> Result<OpenResponse, HttpError> {
            unreachable!("pairing opens no stream")
        }
    }

    /// Holds back the hosts it names.
    struct Holding(&'static [&'static str]);

    #[async_trait::async_trait]
    impl AddressGate for Holding {
        async fn may_ask(&self, address: String) -> Result<bool, ListenerError> {
            Ok(!self.0.contains(&&address["http://".len()..]))
        }
    }

    fn info(api_version: u32, library_id: &str) -> Answer {
        let info = ServerInfo {
            api_version,
            server_version: "9".into(),
            library_name: "lounge".into(),
            library_id: library_id.into(),
        };
        Ok((200, serde_json::to_string(&info).unwrap()))
    }

    fn refused() -> Answer {
        Err(HttpError::Connect {
            detail: "refused".into(),
        })
    }

    fn unclassified() -> Answer {
        Err(HttpError::Unexpected {
            detail: "odd".into(),
        })
    }

    fn not_hoard() -> Answer {
        Ok((200, "<html>".into()))
    }

    fn an_error() -> Answer {
        Ok((500, String::new()))
    }

    fn hosts_link(hosts: &[&str]) -> PairingLink {
        let to: Vec<String> = hosts.iter().map(|h| format!("http%3A%2F%2F{h}")).collect();
        let to: Vec<&str> = to.iter().map(String::as_str).collect();
        parse(&link(&to, CODE)).unwrap()
    }

    /// The failure of looking at a link to `a`, `b` and `c`, and of pairing from it, which
    /// must be the same.
    async fn fails_with(
        answers: &[(&'static str, Answer)],
        gate: &'static [&'static str],
    ) -> PairingError {
        let link = hosts_link(&["a", "b", "c"]);
        let http = Hosts::new(answers.to_vec());
        let gate = Holding(gate);
        let looked = look(http.clone(), Some(&gate), &link).await.unwrap_err();
        let paired = pair(http.clone(), Some(&gate), &link, "Phone".into())
            .await
            .unwrap_err();
        assert_eq!(looked, paired);
        let held: Vec<String> = gate.0.iter().map(|host| format!("http://{host}")).collect();
        assert!(
            !http
                .asked()
                .iter()
                .any(|url| held.iter().any(|address| url.starts_with(address))),
            "{:?}",
            http.asked()
        );
        looked.into()
    }

    #[tokio::test(start_paused = true)]
    async fn another_api_version_speaks_for_all_the_first_listed_such() {
        let (newer, older) = (
            info(API_VERSION + 1, &"ab".repeat(16)),
            info(API_VERSION - 1, &"ab".repeat(16)),
        );
        assert_eq!(
            fails_with(
                &[
                    ("a", not_hoard()),
                    ("b", newer.clone()),
                    ("c", older.clone())
                ],
                &[]
            )
            .await,
            PairingError::UpdateApp
        );
        assert_eq!(
            fails_with(&[("b", older), ("c", newer)], &["a"]).await,
            PairingError::UpdateServer
        );
    }

    #[tokio::test(start_paused = true)]
    async fn no_answer_names_what_was_asked_and_what_was_held_back() {
        let no_answer = |error: PairingError| match error {
            PairingError::NoAnswer {
                asked, held_back, ..
            } => (asked.join(" "), held_back.join(" ")),
            other => panic!("{other:?}"),
        };
        // None answered: refused, unclassified, and nothing in time.
        assert_eq!(
            no_answer(fails_with(&[("a", refused()), ("b", unclassified())], &[]).await),
            ("http://a http://b http://c".into(), String::new())
        );
        assert_eq!(
            no_answer(fails_with(&[("a", unclassified()), ("b", refused())], &[]).await),
            ("http://a http://b http://c".into(), String::new())
        );
        // One was held back, whatever the others answered.
        assert_eq!(
            no_answer(fails_with(&[("a", not_hoard()), ("c", an_error())], &["b"]).await),
            ("http://a http://c".into(), "http://b".into())
        );
        assert_eq!(
            no_answer(fails_with(&[], &["a", "b", "c"]).await),
            (String::new(), "http://a http://b http://c".into())
        );
    }

    #[tokio::test(start_paused = true)]
    async fn a_codes_use_whose_answer_was_lost_names_nothing_as_held_back() {
        let http = Hosts::new([
            ("b", info(API_VERSION, &"ab".repeat(16))),
            (
                "b/api/codes/use",
                Err(HttpError::ConnectionLost {
                    detail: "gone".into(),
                }),
            ),
        ]);
        let gate = Holding(&["a"]);
        let failed = pair(
            http.clone(),
            Some(&gate),
            &hosts_link(&["a", "b"]),
            "Phone".into(),
        )
        .await
        .unwrap_err();
        match PairingError::from(failed) {
            PairingError::NoAnswer {
                asked, held_back, ..
            } => assert_eq!((asked, held_back), (vec!["http://b".into()], vec![])),
            other => panic!("{other:?}"),
        }
    }

    #[tokio::test(start_paused = true)]
    async fn with_nothing_held_back_the_first_answers_own_failure_is_told() {
        assert!(matches!(
            fails_with(
                &[("a", refused()), ("b", not_hoard()), ("c", an_error())],
                &[]
            )
            .await,
            PairingError::Unreadable { .. }
        ));
        assert!(matches!(
            fails_with(&[("b", an_error()), ("c", not_hoard())], &[]).await,
            PairingError::Failed { .. }
        ));
    }

    #[tokio::test(start_paused = true)]
    async fn a_library_id_that_is_not_32_lowercase_hex_characters_is_unreadable() {
        for id in ["", "ab", &"AB".repeat(16), &"g".repeat(32), &"a".repeat(33)] {
            let answers = ["a", "b", "c"].map(|host| (host, info(API_VERSION, id)));
            assert!(
                matches!(
                    fails_with(&answers, &[]).await,
                    PairingError::Unreadable { .. }
                ),
                "{id}"
            );
        }
        // And another address of the link is used instead.
        let http = Hosts::new([
            ("a", info(API_VERSION, "ab")),
            ("b", info(API_VERSION, &"ab".repeat(16))),
        ]);
        let failed = look(http.clone(), None, &hosts_link(&["a", "b"]))
            .await
            .unwrap_err();
        assert_eq!(PairingError::from(failed), PairingError::Used);
        assert_eq!(http.asked().last().unwrap(), "http://b/api/codes/read");
    }

    #[tokio::test(start_paused = true)]
    async fn choosing_has_three_seconds_and_the_code_the_usual_limit() {
        let http = Hosts::new([("a", info(API_VERSION, &"ab".repeat(16)))]);
        look(http.clone(), None, &hosts_link(&["a"]))
            .await
            .unwrap_err();
        assert_eq!(
            *http.asked.lock().unwrap(),
            [
                ("http://a/api/server-info".to_owned(), ASK_LIMIT),
                (
                    "http://a/api/codes/read".to_owned(),
                    crate::api::REQUEST_TIMEOUT
                ),
            ]
        );
    }
}
