//! Users and their devices in the database (docs/design/auth.md). The queries run inside
//! `Database::read` and `Database::write`, as docs/design/server.md describes.

pub mod codes;
pub mod devices;
pub mod users;

use std::fmt;
use std::time::{SystemTime, UNIX_EPOCH};

use hoard_api::ErrorCode;

use crate::api::ApiFailure;

/// Why a change to users or devices was refused, or failed.
#[derive(Debug)]
pub enum Error {
    /// No such user, or no such device of that user.
    NotFound,
    /// Another user has the name, ignoring case.
    NameTaken,
    /// The change would remove or demote the owner, or revoke the local device.
    Permanent(&'static str),
    /// The change is not valid, as the message says.
    Invalid(String),
    /// The pairing code was used already.
    CodeUsed,
    /// The pairing code is past its time.
    CodeExpired,
    /// The operating system gave no random bytes for a token or a code.
    Random(getrandom::Error),
    Database(rusqlite::Error),
}

impl From<rusqlite::Error> for Error {
    fn from(error: rusqlite::Error) -> Self {
        Error::Database(error)
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::NotFound => f.write_str("no such user or device"),
            Error::NameTaken => f.write_str("another user has that name"),
            Error::Permanent(what) => f.write_str(what),
            Error::Invalid(why) => f.write_str(why),
            Error::CodeUsed => f.write_str("that code was used already"),
            Error::CodeExpired => f.write_str("that code has expired"),
            Error::Random(error) => write!(f, "no random bytes for a token: {error}"),
            Error::Database(error) => error.fmt(f),
        }
    }
}

impl std::error::Error for Error {}

impl From<Error> for ApiFailure {
    fn from(error: Error) -> Self {
        match error {
            Error::NotFound => ApiFailure::new(ErrorCode::NotFound, error.to_string()),
            Error::NameTaken => ApiFailure::new(ErrorCode::NameTaken, error.to_string()),
            Error::CodeUsed => ApiFailure::new(ErrorCode::CodeUsed, error.to_string()),
            Error::CodeExpired => ApiFailure::new(ErrorCode::CodeExpired, error.to_string()),
            Error::Permanent(_) => ApiFailure::new(ErrorCode::Permanent, error.to_string()),
            Error::Invalid(_) => ApiFailure::new(ErrorCode::InvalidRequest, error.to_string()),
            Error::Random(error) => {
                tracing::error!("the operating system gave no random bytes: {error}");
                ApiFailure::new(ErrorCode::Internal, "the server failed; its log says why")
            }
            Error::Database(error) => error.into(),
        }
    }
}

/// The longest name of a user or device, in characters.
pub const MAX_NAME_CHARS: usize = 64;

/// A user's or device's name as it is kept: trimmed, not empty, at most
/// [`MAX_NAME_CHARS`] characters, without control characters.
pub fn name(text: &str) -> Result<String, Error> {
    let name = text.trim();
    if name.is_empty() {
        return Err(Error::Invalid("a name cannot be empty".into()));
    }
    if name.chars().count() > MAX_NAME_CHARS {
        return Err(Error::Invalid(format!(
            "a name is at most {MAX_NAME_CHARS} characters"
        )));
    }
    if name.chars().any(char::is_control) {
        return Err(Error::Invalid(
            "a name cannot hold control characters".into(),
        ));
    }
    Ok(name.to_owned())
}

/// Now, in milliseconds since the Unix epoch, UTC.
pub fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| {
            i64::try_from(since.as_millis()).unwrap_or(i64::MAX)
        })
}

#[cfg(test)]
pub(crate) fn new_database() -> rusqlite::Connection {
    let mut connection = rusqlite::Connection::open_in_memory().unwrap();
    crate::db::migrations::migrate(&mut connection, crate::db::migrations::MIGRATIONS).unwrap();
    connection
        .pragma_update(None, "foreign_keys", true)
        .unwrap();
    crate::db::add_functions(&connection).unwrap();
    connection
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_is_trimmed() {
        assert_eq!(name("  Sam  ").unwrap(), "Sam");
    }

    #[test]
    fn a_name_that_is_empty_too_long_or_has_control_characters_is_invalid() {
        for bad in [
            "",
            "   ",
            "a\nb",
            "tab\there",
            &"x".repeat(MAX_NAME_CHARS + 1),
        ] {
            assert!(matches!(name(bad), Err(Error::Invalid(_))), "{bad:?}");
        }
        assert!(name(&"é".repeat(MAX_NAME_CHARS)).is_ok());
    }
}
