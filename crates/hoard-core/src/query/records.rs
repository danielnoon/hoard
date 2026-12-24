//! What the query editor gives a platform: records and errors of its own, with every
//! position in the text unit the app chose (docs/design/core.md, "Bindings").

use std::fmt;

use hoard_api::{MistakeReason, QueryMistake};
use hoard_query::{Span, SyntaxError, SyntaxErrorKind};

use crate::api::ClientError;
use crate::http::HttpError;
use crate::runtime::TaskFailed;

/// What a position in a query text counts: the app's string type decides.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum TextUnits {
    /// Bytes of UTF-8.
    Utf8,
    /// UTF-16 code units: Kotlin and Java strings.
    Utf16,
    /// Characters, as Unicode scalar values.
    Chars,
}

impl TextUnits {
    /// The units of `text[..byte]`. A `byte` inside a character counts up to its start.
    pub(crate) fn position_of(self, text: &str, byte: usize) -> u32 {
        let byte = floor_boundary(text, byte);
        let before = &text[..byte];
        let count = match self {
            TextUnits::Utf8 => before.len(),
            TextUnits::Utf16 => before.chars().map(char::len_utf16).sum(),
            TextUnits::Chars => before.chars().count(),
        };
        u32::try_from(count).unwrap_or(u32::MAX)
    }

    /// The byte offset of a position in `text`: the start of the character a position
    /// inside one (or inside a UTF-16 pair) falls in, and the end for one past the end.
    pub(super) fn byte_at(self, text: &str, position: u32) -> usize {
        let position = position as usize;
        let mut seen = 0;
        for (at, c) in text.char_indices() {
            let width = match self {
                TextUnits::Utf8 => c.len_utf8(),
                TextUnits::Utf16 => c.len_utf16(),
                TextUnits::Chars => 1,
            };
            if seen + width > position {
                return at;
            }
            seen += width;
        }
        text.len()
    }

    pub(crate) fn span(self, text: &str, span: Span) -> TextSpan {
        TextSpan {
            start: self.position_of(text, span.start),
            end: self.position_of(text, span.end),
        }
    }
}

fn floor_boundary(text: &str, byte: usize) -> usize {
    let mut byte = byte.min(text.len());
    while !text.is_char_boundary(byte) {
        byte -= 1;
    }
    byte
}

/// A run of a text, `start..end`, in the editor's [`TextUnits`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Record)]
pub struct TextSpan {
    pub start: u32,
    pub end: u32,
}

/// What a query's mistakes add up to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum QueryState {
    /// No mistake.
    Good,
    /// Only unfinished mistakes: typing on could clear them. An app waits.
    Incomplete,
    /// At least one mistake that typing on at the end cannot clear. An app marks it.
    Wrong,
}

/// A query text's mistakes, and what they add up to.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct QueryCheck {
    pub state: QueryState,
    pub mistakes: Vec<Mistake>,
}

impl QueryCheck {
    pub(super) fn of(mistakes: Vec<Mistake>) -> QueryCheck {
        let state = if mistakes.iter().any(|mistake| !mistake.unfinished) {
            QueryState::Wrong
        } else if !mistakes.is_empty() {
            QueryState::Incomplete
        } else {
            QueryState::Good
        };
        QueryCheck { state, mistakes }
    }
}

/// One mistake in a query and where it is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Record)]
pub struct Mistake {
    /// Empty where something missing was expected.
    pub span: TextSpan,
    pub reason: MistakeKind,
    /// The query is unfinished here rather than wrong.
    pub unfinished: bool,
}

impl Mistake {
    pub(super) fn syntax(units: TextUnits, text: &str, error: &SyntaxError) -> Mistake {
        Mistake {
            span: units.span(text, error.span),
            reason: error.kind.into(),
            unfinished: error.unfinished,
        }
    }

    pub(super) fn answered(units: TextUnits, text: &str, mistake: &QueryMistake) -> Mistake {
        let span = Span {
            start: (mistake.start as usize).min(text.len()),
            end: (mistake.end as usize).min(text.len()),
        };
        Mistake {
            span: units.span(text, span),
            reason: mistake.reason.into(),
            unfinished: mistake.unfinished,
        }
    }
}

/// Why part of a query is a mistake: the syntax's reasons, and the library's that a
/// search answers with.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum MistakeKind {
    UnterminatedString,
    MissingOperand,
    MissingKey,
    MissingValue,
    UnclosedGroup,
    UnexpectedCloseParen,
    TooDeep,
    UnknownKey,
    NoSuchTag,
    NoSuchCollection,
    SmartCollection,
    NoSuchUser,
    NoSuchChoice,
    NotAValue,
    OperatorNotAllowed,
    ListNotAllowed,
    EmptyNotAllowed,
    /// The query, with a smart collection's saved one, is over the server's 4096 bytes.
    TooLong,
    /// A reason this build does not know.
    Other,
}

impl From<SyntaxErrorKind> for MistakeKind {
    fn from(kind: SyntaxErrorKind) -> Self {
        match kind {
            SyntaxErrorKind::UnterminatedString => MistakeKind::UnterminatedString,
            SyntaxErrorKind::MissingOperand => MistakeKind::MissingOperand,
            SyntaxErrorKind::MissingKey => MistakeKind::MissingKey,
            SyntaxErrorKind::MissingValue => MistakeKind::MissingValue,
            SyntaxErrorKind::UnclosedGroup => MistakeKind::UnclosedGroup,
            SyntaxErrorKind::UnexpectedCloseParen => MistakeKind::UnexpectedCloseParen,
            SyntaxErrorKind::TooDeep => MistakeKind::TooDeep,
        }
    }
}

impl From<MistakeReason> for MistakeKind {
    fn from(reason: MistakeReason) -> Self {
        match reason {
            MistakeReason::UnterminatedString => MistakeKind::UnterminatedString,
            MistakeReason::MissingOperand => MistakeKind::MissingOperand,
            MistakeReason::MissingKey => MistakeKind::MissingKey,
            MistakeReason::MissingValue => MistakeKind::MissingValue,
            MistakeReason::UnclosedGroup => MistakeKind::UnclosedGroup,
            MistakeReason::UnexpectedCloseParen => MistakeKind::UnexpectedCloseParen,
            MistakeReason::TooDeep => MistakeKind::TooDeep,
            MistakeReason::UnknownKey => MistakeKind::UnknownKey,
            MistakeReason::NoSuchTag => MistakeKind::NoSuchTag,
            MistakeReason::NoSuchCollection => MistakeKind::NoSuchCollection,
            MistakeReason::SmartCollection => MistakeKind::SmartCollection,
            MistakeReason::NoSuchUser => MistakeKind::NoSuchUser,
            MistakeReason::NoSuchChoice => MistakeKind::NoSuchChoice,
            MistakeReason::NotAValue => MistakeKind::NotAValue,
            MistakeReason::OperatorNotAllowed => MistakeKind::OperatorNotAllowed,
            MistakeReason::ListNotAllowed => MistakeKind::ListNotAllowed,
            MistakeReason::EmptyNotAllowed => MistakeKind::EmptyNotAllowed,
            MistakeReason::Unknown => MistakeKind::Other,
        }
    }
}

/// A completion for the word at the cursor.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct Suggestion {
    /// What the row reads: a tag's name, or the alias when one matched, or a field's key.
    pub shown: String,
    /// The run of `shown` that matched what was typed, to draw bold.
    pub bold: TextSpan,
    /// The text to put in place of `replaces`.
    pub replacement: String,
    /// The part of the text the replacement takes the place of.
    pub replaces: TextSpan,
    pub kind: SuggestionKind,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum SuggestionKind {
    Tag {
        id: i64,
        /// The tag's own name, which `shown` is not when an alias matched.
        name: String,
        /// The name of the tag it is under; none at the root.
        parent: Option<String>,
        item_count: u64,
        /// `shown` is an alias.
        alias: bool,
    },
    Field {
        key: String,
        /// A custom field's name; none for a built-in key or a keyword.
        name: Option<String>,
    },
}

/// Why the editor could not answer.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Error)]
pub enum QueryEditingError {
    NoLibrary,
    NoAnswer { detail: String },
    Failed { detail: String },
}

impl fmt::Display for QueryEditingError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            QueryEditingError::NoLibrary => write!(f, "there is no library"),
            QueryEditingError::NoAnswer { detail } => write!(f, "no answer: {detail}"),
            QueryEditingError::Failed { detail } => write!(f, "failed: {detail}"),
        }
    }
}

impl std::error::Error for QueryEditingError {}

impl From<ClientError> for QueryEditingError {
    fn from(error: ClientError) -> Self {
        match error {
            error @ (ClientError::NoAnswer { .. }
            | ClientError::Http(
                HttpError::Connect { .. }
                | HttpError::Timeout { .. }
                | HttpError::ConnectionLost { .. },
            )) => QueryEditingError::NoAnswer {
                detail: error.to_string(),
            },
            other => QueryEditingError::Failed {
                detail: other.to_string(),
            },
        }
    }
}

impl From<TaskFailed> for QueryEditingError {
    fn from(failed: TaskFailed) -> Self {
        QueryEditingError::Failed {
            detail: failed.to_string(),
        }
    }
}
