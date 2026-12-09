//! Splits query text into tokens that tile it.

use crate::{CompareOp, Span};

/// What a token is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TokenKind {
    /// One or more whitespace characters.
    Whitespace,
    /// `(`
    OpenParen,
    /// `)`
    CloseParen,
    /// A `-` at the start of a word or standing alone: negation.
    Minus,
    /// The bare word `or`, in any case.
    Or,
    /// A word with no colon: a tag's name.
    Word,
    /// Text in double quotes. Unterminated when the input ends before the closing quote.
    String { terminated: bool },
    /// The part of a word before its first colon.
    Key,
    /// The first colon in a word.
    Colon,
    /// A comparison right after the colon.
    Operator(CompareOp),
    /// The rest of the word after the colon and any operator.
    Value,
}

/// A token and the bytes it covers. Tokens are never empty.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Token {
    pub kind: TokenKind,
    pub span: Span,
}

/// Whether `c` ends an unquoted word.
pub(crate) fn ends_word(c: char) -> bool {
    c.is_whitespace() || matches!(c, '(' | ')' | '"')
}

/// Splits `text` into tokens. The tokens tile the text: they are consecutive, non-empty,
/// and run from 0 to `text.len()`.
pub fn lex(text: &str) -> Vec<Token> {
    let mut tokens = Vec::new();
    let mut push = |kind, start, end| {
        tokens.push(Token {
            kind,
            span: Span::new(start, end),
        });
    };
    let mut pos = 0;
    while let Some(c) = text[pos..].chars().next() {
        let rest = &text[pos..];
        let end = match c {
            c if c.is_whitespace() => {
                let len = rest
                    .find(|c: char| !c.is_whitespace())
                    .unwrap_or(rest.len());
                push(TokenKind::Whitespace, pos, pos + len);
                pos + len
            }
            '(' => {
                push(TokenKind::OpenParen, pos, pos + 1);
                pos + 1
            }
            ')' => {
                push(TokenKind::CloseParen, pos, pos + 1);
                pos + 1
            }
            '-' => {
                push(TokenKind::Minus, pos, pos + 1);
                pos + 1
            }
            '"' => {
                let (len, terminated) = string_len(rest);
                push(TokenKind::String { terminated }, pos, pos + len);
                pos + len
            }
            _ => {
                let end = pos + rest.find(ends_word).unwrap_or(rest.len());
                lex_word(text, pos, end, &mut push);
                end
            }
        };
        pos = end;
    }
    tokens
}

/// The length of the string at the start of `rest`, which begins with `"`, and whether
/// it is terminated.
fn string_len(rest: &str) -> (usize, bool) {
    let mut chars = rest.char_indices().skip(1);
    while let Some((i, c)) = chars.next() {
        match c {
            '\\' => {
                chars.next();
            }
            '"' => return (i + 1, true),
            _ => {}
        }
    }
    (rest.len(), false)
}

/// Lexes the word `text[start..end]`, which does not begin with `-`.
fn lex_word(text: &str, start: usize, end: usize, push: &mut impl FnMut(TokenKind, usize, usize)) {
    let word = &text[start..end];
    let Some(colon) = word.find(':') else {
        let kind = if word.eq_ignore_ascii_case("or") {
            TokenKind::Or
        } else {
            TokenKind::Word
        };
        push(kind, start, end);
        return;
    };
    let colon = start + colon;
    if colon > start {
        push(TokenKind::Key, start, colon);
    }
    push(TokenKind::Colon, colon, colon + 1);
    let mut pos = colon + 1;
    let after = &text[pos..end];
    let op = [
        (">=", CompareOp::Ge),
        ("<=", CompareOp::Le),
        (">", CompareOp::Gt),
        ("<", CompareOp::Lt),
    ]
    .into_iter()
    .find(|(written, _)| after.starts_with(written));
    if let Some((written, op)) = op {
        push(TokenKind::Operator(op), pos, pos + written.len());
        pos += written.len();
    }
    if pos < end {
        push(TokenKind::Value, pos, end);
    }
}

/// The text inside a string token, with escapes resolved: `\"` is a quote, `\\` a
/// backslash, and a backslash before anything else stands for itself.
pub(crate) fn string_content(token_text: &str, terminated: bool) -> String {
    let inner = &token_text[1..];
    let inner = if terminated {
        &inner[..inner.len() - 1]
    } else {
        inner
    };
    let mut out = String::with_capacity(inner.len());
    let mut chars = inner.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some(escaped @ ('"' | '\\')) => out.push(escaped),
            Some(other) => {
                out.push('\\');
                out.push(other);
            }
            None => out.push('\\'),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::TokenKind::*;
    use super::*;

    fn kinds(text: &str) -> Vec<(TokenKind, &str)> {
        lex(text)
            .into_iter()
            .map(|t| (t.kind, t.span.of(text)))
            .collect()
    }

    #[test]
    fn empty_text_has_no_tokens() {
        assert_eq!(kinds(""), []);
    }

    #[test]
    fn words_whitespace_and_parentheses() {
        assert_eq!(
            kinds("cat  (dog)\t"),
            [
                (Word, "cat"),
                (Whitespace, "  "),
                (OpenParen, "("),
                (Word, "dog"),
                (CloseParen, ")"),
                (Whitespace, "\t"),
            ]
        );
    }

    #[test]
    fn unicode_whitespace_separates_words() {
        assert_eq!(
            kinds("a\u{3000}b"),
            [(Word, "a"), (Whitespace, "\u{3000}"), (Word, "b")]
        );
    }

    #[test]
    fn a_leading_or_lone_minus_is_negation() {
        assert_eq!(kinds("-cat"), [(Minus, "-"), (Word, "cat")]);
        assert_eq!(
            kinds("- cat"),
            [(Minus, "-"), (Whitespace, " "), (Word, "cat")]
        );
        assert_eq!(kinds("--cat"), [(Minus, "-"), (Minus, "-"), (Word, "cat")]);
        assert_eq!(kinds("-(a)")[0], (Minus, "-"));
        assert_eq!(kinds("-\"a\"")[0], (Minus, "-"));
    }

    #[test]
    fn a_minus_inside_a_word_belongs_to_it() {
        assert_eq!(kinds("sci-fi"), [(Word, "sci-fi")]);
        assert_eq!(kinds("a-"), [(Word, "a-")]);
        assert_eq!(kinds("2026-01"), [(Word, "2026-01")]);
    }

    #[test]
    fn or_is_a_keyword_in_any_case_only_as_a_bare_word() {
        for or in ["or", "OR", "Or", "oR"] {
            assert_eq!(kinds(or), [(Or, or)]);
        }
        assert_eq!(kinds("orange"), [(Word, "orange")]);
        assert_eq!(kinds("\"or\""), [(String { terminated: true }, "\"or\"")]);
        assert_eq!(kinds("or:x"), [(Key, "or"), (Colon, ":"), (Value, "x")]);
        assert_eq!(kinds("-or"), [(Minus, "-"), (Or, "or")]);
    }

    #[test]
    fn the_first_colon_splits_key_from_value() {
        assert_eq!(
            kinds("type:video"),
            [(Key, "type"), (Colon, ":"), (Value, "video")]
        );
        assert_eq!(
            kinds("source:https://a.b/c"),
            [(Key, "source"), (Colon, ":"), (Value, "https://a.b/c")]
        );
        assert_eq!(kinds("k:"), [(Key, "k"), (Colon, ":")]);
        assert_eq!(kinds(":x"), [(Colon, ":"), (Value, "x")]);
        assert_eq!(kinds(":"), [(Colon, ":")]);
        assert_eq!(
            kinds("rating:-1"),
            [(Key, "rating"), (Colon, ":"), (Value, "-1")]
        );
    }

    #[test]
    fn an_operator_follows_the_colon() {
        assert_eq!(
            kinds("rating:>=4"),
            [
                (Key, "rating"),
                (Colon, ":"),
                (Operator(CompareOp::Ge), ">="),
                (Value, "4"),
            ]
        );
        assert_eq!(kinds("a:>1")[2], (Operator(CompareOp::Gt), ">"));
        assert_eq!(kinds("a:<1")[2], (Operator(CompareOp::Lt), "<"));
        assert_eq!(kinds("a:<=1")[2], (Operator(CompareOp::Le), "<="));
        assert_eq!(
            kinds("a:>"),
            [(Key, "a"), (Colon, ":"), (Operator(CompareOp::Gt), ">")]
        );
        // Only one operator; what follows is the value.
        assert_eq!(kinds("a:>=>1")[3], (Value, ">1"));
        // An operator only right after the colon.
        assert_eq!(kinds("a:1>2")[2], (Value, "1>2"));
        assert_eq!(kinds("a:=1")[2], (Value, "=1"));
    }

    #[test]
    fn a_quoted_value_follows_the_colon_or_operator() {
        assert_eq!(
            kinds("title:\"red panda\""),
            [
                (Key, "title"),
                (Colon, ":"),
                (String { terminated: true }, "\"red panda\""),
            ]
        );
        assert_eq!(
            kinds("a:>\"x\""),
            [
                (Key, "a"),
                (Colon, ":"),
                (Operator(CompareOp::Gt), ">"),
                (String { terminated: true }, "\"x\""),
            ]
        );
    }

    #[test]
    fn strings_run_to_the_next_unescaped_quote() {
        assert_eq!(
            kinds("\"red panda\" cat"),
            [
                (String { terminated: true }, "\"red panda\""),
                (Whitespace, " "),
                (Word, "cat"),
            ]
        );
        assert_eq!(
            kinds(r#""a\"b" c"#),
            [
                (String { terminated: true }, r#""a\"b""#),
                (Whitespace, " "),
                (Word, "c"),
            ]
        );
        assert_eq!(
            kinds(r#""a\\" c"#),
            [
                (String { terminated: true }, r#""a\\""#),
                (Whitespace, " "),
                (Word, "c"),
            ]
        );
        assert_eq!(kinds("\"ab"), [(String { terminated: false }, "\"ab")]);
        assert_eq!(kinds("\""), [(String { terminated: false }, "\"")]);
        assert_eq!(
            kinds(r#""ab\"#),
            [(String { terminated: false }, r#""ab\"#)]
        );
        assert_eq!(
            kinds(r#""a\""#),
            [(String { terminated: false }, r#""a\""#)]
        );
    }

    #[test]
    fn quotes_and_parentheses_end_a_word() {
        assert_eq!(
            kinds("a\"b\"c"),
            [
                (Word, "a"),
                (String { terminated: true }, "\"b\""),
                (Word, "c"),
            ]
        );
        assert_eq!(
            kinds("saber_(fate)"),
            [
                (Word, "saber_"),
                (OpenParen, "("),
                (Word, "fate"),
                (CloseParen, ")"),
            ]
        );
    }

    #[test]
    fn a_backslash_outside_quotes_is_a_word_character() {
        assert_eq!(kinds(r"a\b"), [(Word, r"a\b")]);
        assert_eq!(kinds(r"\"), [(Word, r"\")]);
    }

    #[test]
    fn string_content_resolves_escapes() {
        assert_eq!(string_content(r#""a\"b""#, true), "a\"b");
        assert_eq!(string_content(r#""a\\b""#, true), r"a\b");
        assert_eq!(string_content(r#""a\nb""#, true), r"a\nb");
        assert_eq!(string_content("\"\"", true), "");
        assert_eq!(string_content("\"ab", false), "ab");
        assert_eq!(string_content(r#""ab\"#, false), r"ab\");
        assert_eq!(string_content(r#""a\""#, false), "a\"");
        assert_eq!(string_content("\"", false), "");
    }
}
