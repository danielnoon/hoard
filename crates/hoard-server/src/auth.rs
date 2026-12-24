//! Who is asking and what they may do (docs/design/auth.md).
//!
//! Every request becomes a [`Principal`] at the boundary (`api::boundary`): over the
//! local socket, the library's owner on the local device; from anywhere else, the device
//! whose [`Token`] it carries. Operations check [`Capability`]s, which a [`Role`] bundles;
//! never roles themselves.

use std::fmt;
use std::sync::Arc;

use hoard_api::{Device, PROOF_LABEL, User};

pub use hoard_api::{Capability, Role};

/// The capabilities a role carries, as auth.md's table gives them.
pub fn capabilities(role: Role) -> &'static [Capability] {
    use Capability::*;
    match role {
        Role::Viewer => &[View, OwnAccount],
        Role::Editor => &[
            View,
            EditItems,
            CreateTagsAndCollections,
            ArrangeCollections,
            Triage,
            Reshape,
            OwnAccount,
        ],
        Role::Admin => &[
            View,
            EditItems,
            CreateTagsAndCollections,
            ArrangeCollections,
            Triage,
            Reshape,
            ManageTags,
            DefineFields,
            EmptyTrash,
            ExportImport,
            Administer,
            OwnAccount,
        ],
        // A role this build does not know carries nothing. The database allows only the
        // three above, so no principal has it.
        Role::Unknown => &[],
    }
}

/// Where a request came from, as the listener that accepted its connection says.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Peer {
    /// The local socket, which only the server's own user can open.
    Local,
    /// Anything else. It proves who it is with a device's token.
    Network,
}

/// Who is asking: a user, on one of their devices, both as they are in the database at
/// the time of the request.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Principal {
    pub user: User,
    pub device: Device,
}

impl Principal {
    /// Whether the user's role carries `capability`.
    pub fn can(&self, capability: Capability) -> bool {
        capabilities(self.user.role).contains(&capability)
    }

    /// Whether sensitive items are shown to this request: an admin granted the user the
    /// right, and the user turned them on for this device. Every response that could
    /// carry an item, its metadata, its bytes or its thumbnails applies this.
    pub fn sees_sensitive(&self) -> bool {
        self.user.sensitive_granted && self.device.shows_sensitive
    }
}

/// A device's secret: 32 random bytes, written as 64 lowercase hex characters and sent
/// as a bearer credential. The server keeps only its [`Token::hash`].
#[derive(Clone, PartialEq, Eq)]
pub struct Token([u8; Token::BYTES]);

impl Token {
    const BYTES: usize = 32;

    /// A new token from the operating system's random-number generator.
    pub fn generate() -> Result<Token, getrandom::Error> {
        let mut bytes = [0; Token::BYTES];
        getrandom::fill(&mut bytes)?;
        Ok(Token(bytes))
    }

    /// Reads a token's written form. Anything other than 64 hex characters is not a
    /// token.
    pub fn parse(text: &str) -> Option<Token> {
        decode_hex(text).map(Token)
    }

    /// What the database keeps: the token's BLAKE3 hash. A token is random and as long
    /// as the hash, so a fast hash is enough; it is not a password.
    pub fn hash(&self) -> [u8; 32] {
        *blake3::hash(&self.0).as_bytes()
    }
}

/// Reads exactly `N` bytes written as `2 * N` hex characters, either case.
fn decode_hex<const N: usize>(text: &str) -> Option<[u8; N]> {
    let text = text.as_bytes();
    if text.len() != N * 2 {
        return None;
    }
    let mut bytes = [0; N];
    let (pairs, _) = text.as_chunks::<2>();
    for (byte, [high, low]) in bytes.iter_mut().zip(pairs) {
        *byte = (hex_digit(*high)? << 4) | hex_digit(*low)?;
    }
    Some(bytes)
}

fn hex_digit(digit: u8) -> Option<u8> {
    match digit {
        b'0'..=b'9' => Some(digit - b'0'),
        b'a'..=b'f' => Some(digit - b'a' + 10),
        b'A'..=b'F' => Some(digit - b'A' + 10),
        _ => None,
    }
}

fn write_hex(bytes: &[u8], f: &mut fmt::Formatter<'_>) -> fmt::Result {
    bytes.iter().try_for_each(|byte| write!(f, "{byte:02x}"))
}

/// The written form, which is the secret itself: only for handing to the device.
impl fmt::Display for Token {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write_hex(&self.0, f)
    }
}

/// Never the secret, so that a token cannot reach a log by accident.
impl fmt::Debug for Token {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Token(..)")
    }
}

/// A pairing code's secret: 16 random bytes, written as 32 lowercase hex characters and
/// carried in a link. It is single-use and short-lived; the server keeps only its
/// [`Code::hash`].
#[derive(Clone, PartialEq, Eq)]
pub struct Code([u8; Code::BYTES]);

impl Code {
    const BYTES: usize = 16;

    /// A new code from the operating system's random-number generator.
    pub fn generate() -> Result<Code, getrandom::Error> {
        let mut bytes = [0; Code::BYTES];
        getrandom::fill(&mut bytes)?;
        Ok(Code(bytes))
    }

    /// Reads a code's written form. Anything other than 32 hex characters is not a code.
    pub fn parse(text: &str) -> Option<Code> {
        decode_hex(text).map(Code)
    }

    /// What the database keeps: the code's BLAKE3 hash. A code is random, so a fast hash
    /// is enough, and the database is searched by it, never compared byte by byte with
    /// the code.
    pub fn hash(&self) -> [u8; 32] {
        *blake3::hash(&self.0).as_bytes()
    }
}

/// The written form, which is the secret itself: only for the link.
impl fmt::Display for Code {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write_hex(&self.0, f)
    }
}

/// Never the secret, so that a code cannot reach a log by accident.
impl fmt::Debug for Code {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Code(..)")
    }
}

/// What a device asks a library to prove itself over: 32 random bytes, written as 64 hex
/// characters, which the device makes for one request.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Challenge([u8; 32]);

impl Challenge {
    /// Reads a challenge's written form. Anything other than 64 hex characters is not a
    /// challenge.
    pub fn parse(text: &str) -> Option<Challenge> {
        decode_hex(text).map(Challenge)
    }
}

/// The proof, as 64 lowercase hex characters, that whoever answers `challenge` holds
/// `key`, a device's [`Token::hash`]. [`PROOF_LABEL`] says what is hashed.
pub fn proof(key: &[u8; 32], challenge: &Challenge) -> String {
    blake3::Hasher::new_keyed(key)
        .update(PROOF_LABEL)
        .update(&challenge.0)
        .finalize()
        .to_hex()
        .to_string()
}

/// The keys that answer for devices the library does not know. Each is made from the
/// device's ID and a secret of this run of the server, so an answer is steady while the
/// server runs and matches for no one.
#[derive(Clone)]
pub struct StrangerKeys(Arc<[u8; 32]>);

impl StrangerKeys {
    /// A new secret from the operating system's random-number generator.
    pub fn generate() -> Result<StrangerKeys, getrandom::Error> {
        let mut secret = [0; 32];
        getrandom::fill(&mut secret)?;
        Ok(StrangerKeys(Arc::new(secret)))
    }

    /// The key that stands in for the token hash of `device`.
    pub fn key(&self, device: i64) -> [u8; 32] {
        *blake3::keyed_hash(&self.0, &device.to_le_bytes()).as_bytes()
    }
}

/// Never the secret, so that it cannot reach a log by accident.
impl fmt::Debug for StrangerKeys {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("StrangerKeys(..)")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn principal(role: Role, sensitive_granted: bool, shows_sensitive: bool) -> Principal {
        Principal {
            user: User {
                id: 2,
                name: "Sam".into(),
                role,
                sensitive_granted,
                owner: false,
                created_at: 0,
            },
            device: Device {
                id: 3,
                user_id: 2,
                name: "Phone".into(),
                local: false,
                shows_sensitive,
                created_at: 0,
                last_seen_at: None,
            },
        }
    }

    #[test]
    fn roles_carry_the_capabilities_of_the_design_table() {
        use Capability::*;
        let viewer = principal(Role::Viewer, false, false);
        assert!(viewer.can(View));
        assert!(viewer.can(OwnAccount));
        for capability in [
            EditItems,
            ArrangeCollections,
            Triage,
            Administer,
            EmptyTrash,
        ] {
            assert!(!viewer.can(capability), "{capability:?}");
        }
        let editor = principal(Role::Editor, false, false);
        for capability in [
            View,
            EditItems,
            CreateTagsAndCollections,
            ArrangeCollections,
            Triage,
            Reshape,
        ] {
            assert!(editor.can(capability), "{capability:?}");
        }
        for capability in [
            ManageTags,
            DefineFields,
            EmptyTrash,
            ExportImport,
            Administer,
        ] {
            assert!(!editor.can(capability), "{capability:?}");
        }
        let admin = principal(Role::Admin, false, false);
        for capability in [
            ManageTags,
            DefineFields,
            EmptyTrash,
            ExportImport,
            Administer,
        ] {
            assert!(admin.can(capability), "{capability:?}");
        }
    }

    #[test]
    fn each_role_carries_what_the_one_below_does() {
        for capability in capabilities(Role::Viewer) {
            assert!(capabilities(Role::Editor).contains(capability));
        }
        for capability in capabilities(Role::Editor) {
            assert!(capabilities(Role::Admin).contains(capability));
        }
    }

    #[test]
    fn no_role_carries_the_unknown_capability_and_an_unknown_role_carries_none() {
        for role in [Role::Viewer, Role::Editor, Role::Admin] {
            assert!(!capabilities(role).contains(&Capability::Unknown));
        }
        assert!(capabilities(Role::Unknown).is_empty());
    }

    #[test]
    fn sensitive_items_need_both_switches() {
        assert!(!principal(Role::Admin, false, false).sees_sensitive());
        assert!(!principal(Role::Admin, true, false).sees_sensitive());
        assert!(!principal(Role::Admin, false, true).sees_sensitive());
        assert!(principal(Role::Viewer, true, true).sees_sensitive());
    }

    #[test]
    fn a_token_is_64_hex_characters_and_reads_back() {
        let token = Token::generate().unwrap();
        let text = token.to_string();
        assert_eq!(text.len(), 64);
        assert!(
            text.bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
        );
        assert_eq!(Token::parse(&text), Some(token.clone()));
        assert_eq!(Token::parse(&text.to_uppercase()), Some(token));
    }

    #[test]
    fn tokens_differ() {
        assert_ne!(Token::generate().unwrap(), Token::generate().unwrap());
    }

    #[test]
    fn what_is_not_a_token_is_refused() {
        let good = "0123456789abcdef".repeat(4);
        assert!(Token::parse(&good).is_some());
        for bad in [
            "",
            &good[..63],
            &format!("{good}0"),
            &format!("{}g", &good[..63]),
            &format!(" {}", &good[..63]),
            &format!("{}é", &good[..62]),
        ] {
            assert_eq!(Token::parse(bad), None, "{bad:?}");
        }
    }

    /// Worked out apart from [`proof`]. A client's own computation is held to the same
    /// three values.
    #[test]
    fn a_proof_is_the_fixed_vector() {
        let token = Token::parse(&"00".repeat(32)).unwrap();
        let challenge = Challenge::parse(&"11".repeat(32)).unwrap();
        assert_eq!(
            proof(&token.hash(), &challenge),
            "68bed45737dd0b447e9a3d7ace895eabd45e8e539839c72b6d58203645948f79"
        );
    }

    #[test]
    fn a_challenge_is_64_hex_characters_in_either_case() {
        let good = "0123456789abcdef".repeat(4);
        let challenge = Challenge::parse(&good).unwrap();
        assert_eq!(Challenge::parse(&good.to_uppercase()), Some(challenge));
        for bad in ["", &good[..62], &format!("{good}00"), &"g".repeat(64)] {
            assert_eq!(Challenge::parse(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn a_strangers_key_is_its_ids_and_the_secrets() {
        let strangers = StrangerKeys::generate().unwrap();
        assert_eq!(strangers.key(7), strangers.clone().key(7));
        assert_ne!(strangers.key(7), strangers.key(8));
        assert_ne!(strangers.key(7), StrangerKeys::generate().unwrap().key(7));
    }

    #[test]
    fn debug_never_shows_the_strangers_secret() {
        let strangers = StrangerKeys::generate().unwrap();
        assert_eq!(format!("{strangers:?}"), "StrangerKeys(..)");
    }

    #[test]
    fn the_hash_is_blake3_of_the_bytes() {
        let token = Token::parse(&"00".repeat(32)).unwrap();
        assert_eq!(token.hash(), *blake3::hash(&[0; 32]).as_bytes());
        assert_ne!(token.hash(), Token::generate().unwrap().hash());
    }

    #[test]
    fn a_token_never_shows_itself_in_debug_output() {
        let token = Token::generate().unwrap();
        let debug = format!("{token:?}");
        assert!(!debug.contains(&token.to_string()[..8]), "{debug}");
    }

    #[test]
    fn a_code_is_32_lowercase_hex_characters_and_reads_back() {
        let code = Code::generate().unwrap();
        let text = code.to_string();
        assert_eq!(text.len(), 32);
        assert!(
            text.bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
        );
        assert_eq!(Code::parse(&text), Some(code));
        assert_ne!(Code::generate().unwrap(), Code::generate().unwrap());
    }

    #[test]
    fn what_is_not_a_code_is_refused() {
        let good = "0123456789abcdef".repeat(2);
        assert!(Code::parse(&good).is_some());
        for bad in [
            "",
            &good[..31],
            &format!("{good}0"),
            &format!("{}g", &good[..31]),
            &format!(" {}", &good[..31]),
            &format!("{}é", &good[..30]),
            &"0123456789abcdef".repeat(4),
        ] {
            assert_eq!(Code::parse(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn a_codes_hash_is_blake3_of_the_bytes_and_it_never_shows_itself_in_debug_output() {
        let code = Code::parse(&"00".repeat(16)).unwrap();
        assert_eq!(code.hash(), *blake3::hash(&[0; 16]).as_bytes());
        let code = Code::generate().unwrap();
        let debug = format!("{code:?}");
        assert!(!debug.contains(&code.to_string()[..8]), "{debug}");
    }
}
