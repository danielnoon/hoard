//! Editing a query: its mistakes as the text is typed, and completions for the word at
//! the cursor (docs/design/search-and-viewing.md, "Query language"; docs/design/core.md,
//! "Bindings").
//!
//! The editor checks syntax only; the library's mistakes come back with a search and are
//! converted by [`QueryEditor::check_answer`]. Every position that crosses the bindings,
//! in or out, is in the [`TextUnits`] the app named when it got the editor. The editor
//! reads the active library at each call, so it has no state to follow a switch with.

use std::sync::Arc;

use hoard_api::{Field, QueryMistake, TagSuggestion, TagSuggestionsQuery};
use hoard_query::{
    Expectation, Expected, Span, TokenKind, expected_at, lex, needs_quotes_as_tag, parse,
};

use crate::libraries::Shared;
use crate::runtime::Core;

mod records;

pub use records::{
    Mistake, MistakeKind, QueryCheck, QueryEditingError, QueryState, Suggestion, SuggestionKind,
    TextSpan, TextUnits,
};

/// The longest a tag's name is, in characters: a longer text matches no tag.
const MAX_NAME_CHARS: usize = 128;

/// The most tags the server answers at once.
const MOST_TAGS: u32 = 50;

/// Checks query texts and suggests completions, for one text unit.
#[derive(uniffi::Object)]
pub struct QueryEditor {
    core: Arc<Core>,
    shared: Arc<Shared>,
    units: TextUnits,
}

impl QueryEditor {
    pub(crate) fn new(core: Arc<Core>, shared: Arc<Shared>, units: TextUnits) -> Arc<QueryEditor> {
        Arc::new(QueryEditor {
            core,
            shared,
            units,
        })
    }

    /// The mistakes a search answered with (`invalid_query`, byte spans in `text`), in
    /// the form `check` gives. A reason this build does not know is `Other`.
    pub fn check_answer(&self, text: &str, mistakes: &[QueryMistake]) -> QueryCheck {
        check_answer(self.units, text, mistakes)
    }
}

pub(crate) fn check_answer(units: TextUnits, text: &str, mistakes: &[QueryMistake]) -> QueryCheck {
    QueryCheck::of(
        mistakes
            .iter()
            .map(|mistake| Mistake::answered(units, text, mistake))
            .collect(),
    )
}

pub(crate) fn check(units: TextUnits, text: &str) -> QueryCheck {
    QueryCheck::of(
        parse(text)
            .errors
            .iter()
            .map(|error| Mistake::syntax(units, text, error))
            .collect(),
    )
}

#[uniffi::export]
impl QueryEditor {
    /// The syntax mistakes of `text`: each with its span, reason and whether typing on
    /// could clear it. The state is `Wrong` when any mistake is not unfinished.
    pub fn check(&self, text: String) -> QueryCheck {
        check(self.units, &text)
    }

    /// Completions of the word at `cursor`: tags by name or alias, then the field keys
    /// (built-in, keywords, custom), at most `limit` in all. Nothing when nothing is
    /// typed, or when neither a tag nor a key may be typed there (a value, say). Inside
    /// quotes, tags only.
    pub async fn suggest(
        &self,
        text: String,
        cursor: u32,
        limit: u32,
    ) -> Result<Vec<Suggestion>, QueryEditingError> {
        let units = self.units;
        let shared = self.shared.clone();
        self.core
            .run(async move {
                let client = shared
                    .active()
                    .and_then(|active| active.client)
                    .ok_or(QueryEditingError::NoLibrary)?;
                let expected = expected_at(&text, units.byte_at(&text, cursor));
                // A word that a colon follows is a key, whatever the cursor is in.
                let before_colon = expected
                    .token
                    .is_some_and(|token| text[token.end..].starts_with(':'));
                let wants_tags = expected.set.contains(&Expectation::Tag) && !before_colon;
                let wants_keys = expected.set.contains(&Expectation::Key);
                if expected.typed.is_empty() || limit == 0 || !(wants_tags || wants_keys) {
                    return Ok(Vec::new());
                }
                // The fields are read while the tags are looked up.
                let fields = wants_keys.then(|| {
                    let client = client.clone();
                    tokio::spawn(async move { client.fields().await })
                });
                let mut found = Vec::new();
                // No tag has a name that long, and the server refuses the text.
                let too_long = expected.typed.trim().chars().count() > MAX_NAME_CHARS;
                if wants_tags && !too_long {
                    let tags = client
                        .tag_suggestions(TagSuggestionsQuery {
                            text: expected.typed.clone(),
                            limit: limit.clamp(1, MOST_TAGS),
                        })
                        .await?;
                    let quoted = text[expected.editing.start..].starts_with('"');
                    let replaces = replaced(&text, &expected);
                    for tag in tags {
                        let replacement = tag_text(&tag.name, quoted);
                        found.push(tag_suggestion(
                            units,
                            tag,
                            replacement,
                            units.span(&text, replaces),
                        ));
                    }
                }
                if let Some(fields) = fields {
                    let custom = fields.await.map_err(|error| QueryEditingError::Failed {
                        detail: error.to_string(),
                    })??;
                    let mut replaces = replaced(&text, &expected);
                    if before_colon {
                        // `key:` replaces the colon that is there.
                        replaces.end += 1;
                    }
                    let replaces = units.span(&text, replaces);
                    found.extend(key_suggestions(units, &expected.typed, custom, replaces));
                }
                found.truncate(limit as usize);
                Ok(found)
            })
            .await?
    }

    /// The tags `text` completes, for a field that takes a tag's name alone (Add With
    /// Options): each replaces the whole text with the plain name.
    pub async fn suggest_tags(
        &self,
        text: String,
        limit: u32,
    ) -> Result<Vec<Suggestion>, QueryEditingError> {
        let units = self.units;
        let shared = self.shared.clone();
        self.core
            .run(async move {
                let client = shared
                    .active()
                    .and_then(|active| active.client)
                    .ok_or(QueryEditingError::NoLibrary)?;
                if text.trim().is_empty()
                    || limit == 0
                    || text.trim().chars().count() > MAX_NAME_CHARS
                {
                    return Ok(Vec::new());
                }
                let tags = client
                    .tag_suggestions(TagSuggestionsQuery {
                        text: text.clone(),
                        limit: limit.clamp(1, MOST_TAGS),
                    })
                    .await?;
                let whole = units.span(&text, Span::new(0, text.len()));
                let mut found: Vec<Suggestion> = tags
                    .into_iter()
                    .map(|tag| {
                        let replacement = tag.name.clone();
                        tag_suggestion(units, tag, replacement, whole)
                    })
                    .collect();
                found.truncate(limit as usize);
                Ok(found)
            })
            .await?
    }
}

/// The part of the text a suggestion takes the place of: the whole word, else what was
/// typed of it. A quote with no closing one runs to the end of the text, so it is only
/// what was typed of it: from the opening quote to the cursor.
fn replaced(text: &str, expected: &Expected) -> Span {
    let unterminated = lex(text).iter().any(|token| {
        token.span.start == expected.editing.start
            && token.kind == TokenKind::String { terminated: false }
    });
    if unterminated {
        expected.editing
    } else {
        expected.token.unwrap_or(expected.editing)
    }
}

/// A tag's name as the query writes it: quoted when the language needs it, or when the
/// word being replaced was quoted.
fn tag_text(name: &str, quoted: bool) -> String {
    if !quoted && !needs_quotes_as_tag(name) {
        return name.to_owned();
    }
    let mut out = String::with_capacity(name.len() + 2);
    out.push('"');
    for c in name.chars() {
        if matches!(c, '"' | '\\') {
            out.push('\\');
        }
        out.push(c);
    }
    out.push('"');
    out
}

fn tag_suggestion(
    units: TextUnits,
    tag: TagSuggestion,
    replacement: String,
    replaces: TextSpan,
) -> Suggestion {
    let alias = tag.alias.is_some();
    let shown = tag.alias.unwrap_or_else(|| tag.name.clone());
    let bold = units.span(
        &shown,
        Span {
            start: tag.matched.start as usize,
            end: tag.matched.end as usize,
        },
    );
    Suggestion {
        shown,
        bold,
        replacement,
        replaces,
        kind: SuggestionKind::Tag {
            id: tag.id.0,
            name: tag.name,
            parent: tag.parent.map(|parent| parent.name),
            item_count: tag.item_count,
            alias,
        },
    }
}

/// A name as it is compared here: in uppercase and back to lowercase, as the server folds.
fn fold(text: &str) -> String {
    text.to_uppercase().to_lowercase()
}

/// The keys whose folded form starts with the folded `typed`: the built-in keys, then the
/// keywords, each in the order they are listed, then the custom fields' by key.
fn key_suggestions(
    units: TextUnits,
    typed: &str,
    mut custom: Vec<Field>,
    replaces: TextSpan,
) -> Vec<Suggestion> {
    let typed = fold(typed);
    custom.sort_by(|a, b| a.key.cmp(&b.key));
    let keys = hoard_api::BUILT_IN_KEYS
        .iter()
        .chain(hoard_api::QUERY_KEYWORDS)
        .map(|key| ((*key).to_owned(), None))
        .chain(
            custom
                .into_iter()
                .map(|field| (field.key, Some(field.name))),
        );
    keys.filter(|(key, _)| fold(key).starts_with(&typed))
        .map(|(key, name)| {
            // The shortest start of the key that folds to what was typed; the whole key
            // when folding changed its length.
            let end = key
                .char_indices()
                .map(|(at, c)| at + c.len_utf8())
                .find(|&end| fold(&key[..end]) == typed)
                .unwrap_or(key.len());
            Suggestion {
                bold: units.span(&key, Span::new(0, end)),
                replacement: format!("{key}:"),
                shown: key.clone(),
                replaces,
                kind: SuggestionKind::Field { key, name },
            }
        })
        .collect()
}

#[cfg(test)]
mod tests;
