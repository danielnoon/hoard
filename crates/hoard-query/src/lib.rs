//! The Hoard query language: lexer, parser, syntax tree, canonical printer and the set
//! of things expected at a cursor.
//!
//! The grammar and its rules are described in `docs/design/search-and-viewing.md`. This
//! crate is syntax only: it knows no schema, no tag and no key. Validation against the
//! schema and running a query belong to the server.
//!
//! Every function accepts any text, half-typed included, and never panics. Spans and
//! cursors are byte offsets into the UTF-8 text.

mod cursor;
mod lexer;
mod parser;
mod printer;
mod tree;

pub use cursor::{Expectation, Expected, expected_at};
pub use lexer::{Token, TokenKind, lex};
pub use parser::{MAX_DEPTH, Parsed, SyntaxError, SyntaxErrorKind, parse};
pub use printer::{is_valid_key, needs_quotes_as_tag, needs_quotes_as_value, to_text};
pub use tree::{CompareOp, Expr, ExprKind, Text};

/// A range of bytes in the query text, `start..end`, with `start <= end`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Span {
    pub start: usize,
    pub end: usize,
}

impl Span {
    pub fn new(start: usize, end: usize) -> Self {
        debug_assert!(start <= end, "span {start}..{end} runs backwards");
        Span { start, end }
    }

    /// An empty span at `at`: where something missing was expected.
    pub fn empty(at: usize) -> Self {
        Span { start: at, end: at }
    }

    pub fn len(self) -> usize {
        self.end - self.start
    }

    pub fn is_empty(self) -> bool {
        self.start == self.end
    }

    /// The text this span covers.
    ///
    /// # Panics
    ///
    /// When the span is not inside `text` or does not fall on character boundaries. Spans
    /// this crate returns always do, for the text they were made from.
    pub fn of(self, text: &str) -> &str {
        &text[self.start..self.end]
    }
}
