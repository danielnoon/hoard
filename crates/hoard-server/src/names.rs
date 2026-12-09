//! Names of tags and collections: how one is checked, kept and compared
//! (docs/design/data-model.md, "Tags" and "Collections").

use std::fmt;

/// The longest name of a tag or collection, and alias, in characters.
pub const MAX_NAME_CHARS: usize = 128;

/// Why a name was refused, as the message says.
#[derive(Debug)]
pub struct Invalid(pub String);

impl fmt::Display for Invalid {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Invalid {}

/// A name as the namespace compares it: trimmed, then in uppercase and back to lowercase.
/// Lowercase alone applies the final-sigma rule, so "ΟΔΟΣ" and "οδοσ" would be two names;
/// through uppercase they are one, and "ß" and "ss" are one, as Unicode case folding has it.
pub fn fold(name: &str) -> String {
    name.trim().to_uppercase().to_lowercase()
}

/// A name as it is kept: trimmed, not empty, at most [`MAX_NAME_CHARS`] characters,
/// without control characters.
pub fn valid_name(text: &str) -> Result<String, Invalid> {
    let name = text.trim();
    if name.is_empty() {
        return Err(Invalid("a name cannot be empty".into()));
    }
    if name.chars().count() > MAX_NAME_CHARS {
        return Err(Invalid(format!(
            "a name is at most {MAX_NAME_CHARS} characters"
        )));
    }
    if name.chars().any(char::is_control) {
        return Err(Invalid("a name cannot hold control characters".into()));
    }
    Ok(name.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_is_folded_by_unicode_lowercase_and_trimmed() {
        assert_eq!(fold("  Élan "), "élan");
        assert_eq!(fold("ΟΔΟΣ"), fold("οδος"));
        assert_eq!(fold("οδος"), fold("οδοσ"));
        assert_eq!(fold("Straße"), fold("STRASSE"));
        assert_eq!(fold("ÉLAN"), fold("élan"));
        assert_eq!(valid_name("  Cats ").unwrap(), "Cats");
    }

    #[test]
    fn a_name_that_is_empty_too_long_or_has_control_characters_is_invalid() {
        for bad in ["", "  ", "a\nb", "t\tt", &"x".repeat(MAX_NAME_CHARS + 1)] {
            assert!(valid_name(bad).is_err(), "{bad:?}");
        }
        assert!(valid_name(&"é".repeat(MAX_NAME_CHARS)).is_ok());
    }
}
