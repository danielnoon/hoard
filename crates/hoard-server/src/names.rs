//! Names of tags and collections: how one is checked, kept and compared
//! (docs/design/data-model.md, "Tags" and "Collections").

use std::borrow::Cow;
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

/// Whether `c` is an invisible character that names and values drop: the zero-width
/// space, the word joiner, the byte order mark, and the bidirectional embeddings,
/// overrides and isolates. The zero-width non-joiner and joiner are kept: some scripts
/// need them.
fn invisible(c: char) -> bool {
    matches!(c,
        '\u{200b}' | '\u{2060}' | '\u{feff}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
}

/// `text` in NFC, without its invisible characters: the form names are kept and compared in.
pub(crate) fn clean(text: &str) -> String {
    let composed = icu_normalizer::ComposingNormalizerBorrowed::new_nfc().normalize(text);
    if composed.chars().any(invisible) {
        // Removing one can leave marks next to a base that was not before.
        let stripped: String = composed.chars().filter(|&c| !invisible(c)).collect();
        icu_normalizer::ComposingNormalizerBorrowed::new_nfc()
            .normalize(&stripped)
            .into_owned()
    } else {
        composed.into_owned()
    }
}

/// Whether `c` is a combining mark (Unicode general category M).
pub(crate) fn is_mark(c: char) -> bool {
    use icu_properties::CodePointMapData;
    use icu_properties::props::{GeneralCategory, GeneralCategoryGroup};
    GeneralCategoryGroup::Mark.contains(CodePointMapData::<GeneralCategory>::new().get(c))
}

/// A folded text without its accents: in NFD, every combining mark dropped. What a text
/// sort orders by first and a tag suggestion compares. `hoard_base(text)` in SQL.
pub(crate) fn base(folded: &str) -> Cow<'_, str> {
    if folded.is_ascii() {
        return Cow::Borrowed(folded);
    }
    let decomposed = icu_normalizer::DecomposingNormalizerBorrowed::new_nfd().normalize(folded);
    Cow::Owned(decomposed.chars().filter(|&c| !is_mark(c)).collect())
}

/// A name as the namespace compares it: in NFC without invisible characters, trimmed,
/// then in uppercase and back to lowercase. Lowercase alone applies the final-sigma rule,
/// so "ΟΔΟΣ" and "οδοσ" would be two names; through uppercase they are one, and "ß" and
/// "ss" are one, as Unicode case folding has it.
pub fn fold(name: &str) -> String {
    clean(name).trim().to_uppercase().to_lowercase()
}

/// A search's text value as it is compared: [`fold`] without the trim, so that
/// `title:" cat"` keeps its space.
pub fn fold_value(value: &str) -> String {
    clean(value).to_uppercase().to_lowercase()
}

/// A name as it is kept: in NFC without invisible characters, trimmed, not empty, at
/// most [`MAX_NAME_CHARS`] characters, without control characters.
pub fn valid_name(text: &str) -> Result<String, Invalid> {
    let cleaned = clean(text);
    let name = cleaned.trim();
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
    fn names_fold_by_normal_form_and_without_invisible_characters() {
        assert_eq!(fold("Pok\u{e9}mon"), fold("Poke\u{301}mon"));
        assert_eq!(fold("Cats\u{200b}"), fold("Cats"));
        for c in [
            '\u{2060}', '\u{feff}', '\u{202a}', '\u{202e}', '\u{2066}', '\u{2069}',
        ] {
            assert_eq!(fold(&format!("a{c}b")), "ab", "{c:?}");
        }
        assert_ne!(fold("a\u{200c}b"), fold("ab"));
        assert_ne!(fold("a\u{200d}b"), fold("ab"));
        assert_eq!(valid_name("Poke\u{301}mon").unwrap(), "Pok\u{e9}mon");
        assert_eq!(valid_name("\u{200b}Cats\u{202e} ").unwrap(), "Cats");
        assert!(valid_name("\u{200b} \u{feff}").is_err());
    }

    #[test]
    fn a_value_folds_without_trimming() {
        assert_eq!(fold_value(" Cat "), " cat ");
        assert_eq!(fold_value(" Cat\u{200b}"), " cat");
    }

    #[test]
    fn a_name_that_is_empty_too_long_or_has_control_characters_is_invalid() {
        for bad in ["", "  ", "a\nb", "t\tt", &"x".repeat(MAX_NAME_CHARS + 1)] {
            assert!(valid_name(bad).is_err(), "{bad:?}");
        }
        assert!(valid_name(&"é".repeat(MAX_NAME_CHARS)).is_ok());
    }
}
