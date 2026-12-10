//! Pairing this device with a library from a link (docs/design/auth.md, "Pairing").
//!
//! A link, `hoard://pair?at=<server's base URL>&code=<code>`, comes from a QR code or
//! pasted text. [`look`] shows what it would do and uses nothing up; [`pair`] uses the
//! code and keeps the device token in the platform's [`SecretStore`].

use std::sync::Arc;

use hoard_api::{CodeContents, Device, ServerInfo, UseCode, User};
use serde::Deserialize;

use crate::api::{ApiClient, ClientError, DeviceToken};
use crate::http::HttpClient;
use crate::secrets::SecretStore;

/// A parsed pairing link.
#[derive(Clone, PartialEq, Eq)]
pub struct PairingLink {
    at: String,
    code: String,
}

impl PairingLink {
    /// The server's base URL, with no trailing `/`.
    pub fn at(&self) -> &str {
        &self.at
    }

    /// The code, in lower case.
    pub fn code(&self) -> &str {
        &self.code
    }
}

impl std::fmt::Debug for PairingLink {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PairingLink")
            .field("at", &self.at)
            .field("code", &"…")
            .finish()
    }
}

/// Reads a link. Anything that is not one is [`ClientError::NotAPairingLink`].
pub fn parse(text: &str) -> Result<PairingLink, ClientError> {
    #[derive(Deserialize)]
    struct Query {
        at: String,
        code: String,
    }
    let not_a_link = || ClientError::NotAPairingLink;
    const PREFIX: &str = "hoard://pair?";
    let text = text.trim();
    let query = match text.get(..PREFIX.len()) {
        Some(head) if head.eq_ignore_ascii_case(PREFIX) => &text[PREFIX.len()..],
        _ => return Err(not_a_link()),
    };
    let Query { at, code } = serde_urlencoded::from_str(query).map_err(|_| not_a_link())?;
    if code.len() != 32 || !code.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(not_a_link());
    }
    Ok(PairingLink {
        at: normalize_at(&at).ok_or_else(not_a_link)?,
        code: code.to_ascii_lowercase(),
    })
}

/// The address a pairing link names, as [`parse`] normalizes it, or `None` for text that
/// is not a pairing link. How an app tells a pairing link from other text, and learns
/// where it points before any request.
#[uniffi::export]
pub fn pairing_link_address(text: String) -> Option<String> {
    parse(&text).ok().map(|link| link.at)
}

/// An `http://` or `https://` URL with a host and no query or fragment, its trailing
/// `/` removed and its scheme and authority (the host) in lower case, its path as is.
fn normalize_at(at: &str) -> Option<String> {
    if at.contains(['?', '#']) {
        return None;
    }
    let (scheme, rest) = at.split_once("://")?;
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

/// The key under which the token for the server at `base` is kept.
pub fn token_key(base: &str) -> String {
    format!("device-token {base}")
}

/// What a link offers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Look {
    pub server: ServerInfo,
    pub code: CodeContents,
}

/// Checks the server speaks this client's API, then reads what the code would do. Uses
/// nothing up: the code stays usable.
pub async fn look(http: Arc<dyn HttpClient>, link: &PairingLink) -> Result<Look, ClientError> {
    let client = ApiClient::anonymous(http, link.at.clone());
    let server = client.check_version().await?;
    let code = client.read_code(&link.code).await?;
    Ok(Look { server, code })
}

/// A device paired with a library.
#[derive(Debug, Clone)]
pub struct Paired {
    /// A client holding the new token.
    pub client: ApiClient,
    pub user: User,
    pub device: Device,
    pub library_name: String,
}

/// Checks the server's version, uses the code to make this device, and keeps its token
/// under [`token_key`] of the link's `at`.
///
/// A store that fails after the code was used is [`ClientError::SecretStore`], and the
/// device stays paired on the server: the code cannot be used again, so the person
/// revokes that device and asks for a new code.
pub async fn pair(
    http: Arc<dyn HttpClient>,
    secrets: &dyn SecretStore,
    link: &PairingLink,
    device_name: String,
) -> Result<Paired, ClientError> {
    let anonymous = ApiClient::anonymous(http.clone(), link.at.clone());
    anonymous.check_version().await?;
    let paired = anonymous
        .use_code(UseCode {
            code: link.code.clone(),
            device_name,
        })
        .await?;
    secrets.set(token_key(&link.at), paired.token.clone())?;
    Ok(Paired {
        client: ApiClient::with_token(http, link.at.clone(), DeviceToken::new(paired.token)),
        user: paired.user,
        device: paired.device,
        library_name: paired.library_name,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const CODE: &str = "0123456789abcdef0123456789abcdef";

    fn link(at: &str, code: &str) -> String {
        format!("hoard://pair?at={at}&code={code}")
    }

    #[test]
    fn a_link_parses() {
        let parsed = parse(&format!(
            "  {}\n",
            link("http%3A%2F%2F100.64.0.1%3A4673", CODE)
        ))
        .unwrap();
        assert_eq!(parsed.at(), "http://100.64.0.1:4673");
        assert_eq!(parsed.code(), CODE);
    }

    #[test]
    fn the_code_is_lowered_and_a_trailing_slash_dropped() {
        let parsed = parse(&link(
            "https%3A%2F%2Fhoard.example%2F",
            &CODE.to_uppercase(),
        ))
        .unwrap();
        assert_eq!(parsed.at(), "https://hoard.example");
        assert_eq!(parsed.code(), CODE);
    }

    #[test]
    fn case_in_the_scheme_and_host_is_ignored_and_the_path_kept() {
        let parsed = parse(&format!(
            "HOARD://Pair?at=HTTP%3A%2F%2FMy-Host%3A4673%2FLib%2F&code={CODE}"
        ))
        .unwrap();
        assert_eq!(parsed.at(), "http://my-host:4673/Lib");
    }

    #[test]
    fn what_is_not_a_link_is_refused() {
        let at = "http%3A%2F%2Fx";
        for text in [
            "".to_owned(),
            "hello".to_owned(),
            format!("https://pair?at={at}&code={CODE}"),
            format!("hoard://join?at={at}&code={CODE}"),
            format!("hoard://pair?at={at}"),
            format!("hoard://pair?code={CODE}"),
            link(at, "0123"),
            link(at, &"g".repeat(32)),
            link("ftp%3A%2F%2Fx", CODE),
            link("localhost", CODE),
            link("http%3A%2F%2F", CODE),
            link("http%3A%2F%2F%2F", CODE),
            link("http%3A%2F%2Fx%3Fa%3Db", CODE),
            link("http%3A%2F%2Fx%23f", CODE),
        ] {
            assert_eq!(parse(&text), Err(ClientError::NotAPairingLink), "{text}");
        }
    }

    #[test]
    fn a_links_address_is_normalized_and_other_text_has_none() {
        let text = format!("  \n{}  ", link("HTTP%3A%2F%2FMy-Host%3A4673%2F", CODE));
        assert_eq!(
            pairing_link_address(text),
            Some("http://my-host:4673".to_owned())
        );
        assert_eq!(pairing_link_address("hello".to_owned()), None);
        assert_eq!(pairing_link_address(String::new()), None);
        assert_eq!(pairing_link_address(link("http%3A%2F%2Fx", "0123")), None);
    }

    #[test]
    fn debug_hides_the_code() {
        let shown = format!("{:?}", parse(&link("http%3A%2F%2Fx", CODE)).unwrap());
        assert!(
            shown.contains("http://x") && !shown.contains(CODE),
            "{shown}"
        );
    }

    #[test]
    fn the_token_key_names_the_server() {
        assert_eq!(token_key("http://x:1"), "device-token http://x:1");
    }
}
