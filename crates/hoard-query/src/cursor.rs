//! What may be typed at a cursor.

use crate::lexer::{Token, TokenKind, lex, string_content};
use crate::{MAX_DEPTH, Span};

/// Something that may be typed at a cursor.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Expectation {
    /// A tag's name.
    Tag,
    /// A field's key, to be followed by `:`.
    Key,
    /// A comparison: `>`, `>=`, `<` or `<=`.
    Operator,
    /// A value of the field whose key is written before the colon (empty when it is
    /// missing).
    Value { key: String },
    /// The keyword `or`.
    Or,
    /// `-`
    Not,
    /// `(`
    OpenGroup,
    /// `)`
    CloseGroup,
}

/// What [`expected_at`] returns.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Expected {
    /// What may be typed here, in the order of [`Expectation`]'s variants.
    pub set: Vec<Expectation>,
    /// The text of the thing being typed, from its start to the cursor, with escapes
    /// resolved inside quotes. Empty between terms. Inside an operator, the operator's
    /// part before the cursor.
    pub typed: String,
    /// The span of the thing being typed, from its start (its opening quote, if quoted)
    /// to the cursor, or to the backslash where the cursor is inside an escape. Empty
    /// between terms.
    pub editing: Span,
    /// The whole word, key, value or quoted text that starts where `editing` does, in
    /// the full text: what a suggestion replaces. Inside an operator, the operator and
    /// the value after it.
    pub token: Option<Span>,
}

/// What may be typed at `cursor` in `text`. It depends only on the text before the
/// cursor, except inside an operator or an escape. A cursor past the end, or inside a
/// character, is moved back to the nearest character boundary, and one between a
/// backslash and the `"` or `\` it escapes to before the backslash.
pub fn expected_at(text: &str, cursor: usize) -> Expected {
    let full = lex(text);
    let cursor = before_escape(text, &full, floor_char_boundary(text, cursor));
    if let Some(expected) = in_an_operator(text, &full, cursor) {
        return expected;
    }
    let before = &text[..cursor];
    let tokens = lex(before);
    let gap = Span::empty(cursor);

    let (set, editing, typed) = match tokens.last().map(|last| (last, last.kind)) {
        // Right after `key:`: an operator or the value.
        Some((_, TokenKind::Colon)) => {
            let key = key_before(&tokens, tokens.len() - 1, before);
            (
                vec![Expectation::Operator, Expectation::Value { key }],
                gap,
                String::new(),
            )
        }
        // Right after `key:>`: the value. The `>` stays as written.
        Some((_, TokenKind::Operator(_))) => {
            let key = key_before(&tokens, tokens.len() - 2, before);
            (vec![Expectation::Value { key }], gap, String::new())
        }
        Some((last, TokenKind::Value)) => {
            let key = value_key(&tokens, before);
            let typed = last.span.of(before).to_owned();
            (vec![Expectation::Value { key }], last.span, typed)
        }
        Some((last, TokenKind::String { terminated })) => {
            let typed = string_content(last.span.of(before), terminated);
            let in_value = tokens.len() >= 2
                && matches!(
                    tokens[tokens.len() - 2].kind,
                    TokenKind::Colon | TokenKind::Operator(_)
                );
            let set = if in_value {
                vec![Expectation::Value {
                    key: value_key(&tokens, before),
                }]
            } else {
                vec![Expectation::Tag]
            };
            (set, last.span, typed)
        }
        // A word being typed: a tag or a key, or `or` while it may still become one.
        Some((last, TokenKind::Word | TokenKind::Or)) => {
            let typed = last.span.of(before);
            let context = Context::of(&tokens[..tokens.len() - 1]);
            let mut set = vec![Expectation::Tag, Expectation::Key];
            if context.after_operand && is_prefix_of_or(typed) {
                set.push(Expectation::Or);
            }
            (set, last.span, typed.to_owned())
        }
        // Between terms.
        _ => {
            let context = Context::of(&tokens);
            let mut set = vec![Expectation::Tag, Expectation::Key];
            if context.after_operand {
                set.push(Expectation::Or);
            }
            if context.depth < MAX_DEPTH {
                set.push(Expectation::Not);
                set.push(Expectation::OpenGroup);
            }
            if context.after_operand && context.open_groups > 0 {
                set.push(Expectation::CloseGroup);
            }
            (set, gap, String::new())
        }
    };

    let token = full
        .into_iter()
        .find(|t| {
            t.span.start == editing.start
                && matches!(
                    t.kind,
                    TokenKind::Word
                        | TokenKind::Or
                        | TokenKind::Key
                        | TokenKind::Value
                        | TokenKind::String { .. }
                )
        })
        .map(|t| t.span);

    Expected {
        set,
        typed,
        editing,
        token,
    }
}

fn floor_char_boundary(text: &str, cursor: usize) -> usize {
    let mut cursor = cursor.min(text.len());
    while !text.is_char_boundary(cursor) {
        cursor -= 1;
    }
    cursor
}

/// The cursor moved to before the backslash where it is between a backslash and the
/// character it escapes.
fn before_escape(text: &str, tokens: &[Token], cursor: usize) -> usize {
    let Some(string) = tokens.iter().find(|t| {
        matches!(t.kind, TokenKind::String { .. }) && t.span.start < cursor && cursor < t.span.end
    }) else {
        return cursor;
    };
    // The escapes from the string's start, as `string_content` reads them.
    let bytes = text.as_bytes();
    let mut pos = string.span.start + 1;
    while pos < cursor {
        if bytes[pos] == b'\\' && matches!(bytes.get(pos + 1), Some(b'"' | b'\\')) {
            if pos + 1 == cursor {
                return pos;
            }
            pos += 1;
        }
        pos += 1;
    }
    cursor
}

/// What is expected where the cursor is strictly inside an operator: the operator, with
/// the value after it, is what is replaced.
fn in_an_operator(text: &str, tokens: &[Token], cursor: usize) -> Option<Expected> {
    let at = tokens.iter().position(|t| {
        matches!(t.kind, TokenKind::Operator(_)) && t.span.start < cursor && cursor < t.span.end
    })?;
    let operator = tokens[at].span;
    let end = tokens
        .get(at + 1)
        .filter(|next| matches!(next.kind, TokenKind::Value | TokenKind::String { .. }))
        .map_or(operator.end, |value| value.span.end);
    let editing = Span::new(operator.start, cursor);
    let key = key_before(tokens, at - 1, text);
    Some(Expected {
        set: vec![Expectation::Operator, Expectation::Value { key }],
        typed: editing.of(text).to_owned(),
        editing,
        token: Some(Span::new(operator.start, end)),
    })
}

/// The key written right before the colon at `tokens[colon]`, or empty.
fn key_before(tokens: &[Token], colon: usize, text: &str) -> String {
    match colon.checked_sub(1).map(|i| tokens[i]) {
        Some(key) if key.kind == TokenKind::Key => key.span.of(text).to_owned(),
        _ => String::new(),
    }
}

/// The key of the field whose value is the last token.
fn value_key(tokens: &[Token], text: &str) -> String {
    let before_value = tokens.len() - 2;
    let colon = if matches!(tokens[before_value].kind, TokenKind::Operator(_)) {
        before_value - 1
    } else {
        before_value
    };
    key_before(tokens, colon, text)
}

fn is_prefix_of_or(typed: &str) -> bool {
    "or".get(..typed.len())
        .is_some_and(|prefix| prefix.eq_ignore_ascii_case(typed))
}

/// What the text before a position says about it, read the way the parser reads it.
struct Context {
    /// A complete operand comes right before, so `or` may follow (and `)` in a group).
    after_operand: bool,
    /// Groups open here, those past the nesting limit included.
    open_groups: usize,
    /// How deep groups and negations nest here.
    depth: usize,
}

impl Context {
    fn of(tokens: &[Token]) -> Context {
        // For each open group, the negations pending when it opened.
        let mut groups: Vec<usize> = Vec::new();
        // Negations waiting for their operand.
        let mut pending = 0;
        let mut after_operand = false;
        for token in tokens {
            match token.kind {
                TokenKind::Whitespace => {}
                TokenKind::Minus => {
                    pending += 1;
                    after_operand = false;
                }
                TokenKind::OpenParen => {
                    groups.push(pending);
                    pending = 0;
                    after_operand = false;
                }
                TokenKind::CloseParen => {
                    if groups.pop().is_some() || pending > 0 {
                        // It closes a group, or ends the operand of a `-` as missing.
                        after_operand = true;
                    }
                    // Otherwise it is skipped as unexpected and changes nothing.
                    pending = 0;
                }
                TokenKind::Or => {
                    pending = 0;
                    after_operand = false;
                }
                TokenKind::Word
                | TokenKind::String { .. }
                | TokenKind::Key
                | TokenKind::Colon
                | TokenKind::Operator(_)
                | TokenKind::Value => {
                    pending = 0;
                    after_operand = true;
                }
            }
        }
        Context {
            after_operand,
            open_groups: groups.len(),
            depth: groups.iter().map(|negations| negations + 1).sum::<usize>() + pending,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::Expectation::*;
    use super::*;
    use crate::MAX_DEPTH;

    /// `expected_at` with the cursor where `|` is in `marked`.
    fn at(marked: &str) -> Expected {
        let cursor = marked.find('|').expect("a cursor");
        let text = marked.replacen('|', "", 1);
        expected_at(&text, cursor)
    }

    fn set(marked: &str) -> Vec<Expectation> {
        at(marked).set
    }

    fn value(key: &str) -> Expectation {
        Value { key: key.into() }
    }

    const OPERAND: [Expectation; 4] = [Tag, Key, Not, OpenGroup];
    const AFTER_OPERAND: [Expectation; 5] = [Tag, Key, Or, Not, OpenGroup];
    const IN_A_GROUP_AFTER_OPERAND: [Expectation; 6] = [Tag, Key, Or, Not, OpenGroup, CloseGroup];

    #[test]
    fn between_terms() {
        assert_eq!(set("|"), OPERAND);
        assert_eq!(set("   |"), OPERAND);
        assert_eq!(set("cat |"), AFTER_OPERAND);
        assert_eq!(set("cat or |"), OPERAND);
        assert_eq!(set("-|"), OPERAND);
        assert_eq!(set("- |"), OPERAND);
        assert_eq!(set("(|"), OPERAND);
        assert_eq!(set("(cat |"), IN_A_GROUP_AFTER_OPERAND);
        assert_eq!(set("(a)|"), AFTER_OPERAND);
        assert_eq!(set("((a) |"), IN_A_GROUP_AFTER_OPERAND);
        assert_eq!(set("\"a b\" |"), AFTER_OPERAND);
        assert_eq!(set("k:v |"), AFTER_OPERAND);
        // A field missing its value is still a term.
        assert_eq!(set("k: |"), AFTER_OPERAND);
        // A stray `)` is skipped; one after a `-` ends its operand.
        assert_eq!(set("a ) |"), AFTER_OPERAND);
        assert_eq!(set(") |"), OPERAND);
        assert_eq!(set("- ) |"), AFTER_OPERAND);

        let gap = at("cat |");
        assert_eq!(gap.typed, "");
        assert_eq!(gap.editing, Span::empty(4));
        assert_eq!(gap.token, None);
    }

    #[test]
    fn in_a_word() {
        let e = at("cat -d|og");
        assert_eq!(e.set, [Tag, Key]);
        assert_eq!(e.typed, "d");
        assert_eq!(e.editing, Span::new(5, 6));
        assert_eq!(e.token, Some(Span::new(5, 8)));

        assert_eq!(at("cat|").typed, "cat");
        assert_eq!(set("cat|"), [Tag, Key]);
        assert_eq!(at("rat|ing:4").token, Some(Span::new(0, 6)));
    }

    #[test]
    fn a_word_that_may_become_or() {
        assert_eq!(set("cat o|"), [Tag, Key, Or]);
        assert_eq!(set("cat or|"), [Tag, Key, Or]);
        assert_eq!(set("cat OR|"), [Tag, Key, Or]);
        assert_eq!(at("cat or|").typed, "or");
        assert_eq!(set("cat ora|"), [Tag, Key]);
        assert_eq!(set("\"a\"o|"), [Tag, Key, Or]);
        // Not without an operand before it.
        assert_eq!(set("o|"), [Tag, Key]);
        assert_eq!(set("-o|"), [Tag, Key]);
        assert_eq!(set("a or o|"), [Tag, Key]);
    }

    #[test]
    fn a_cursor_at_the_start_of_a_word_sees_the_word_as_its_token() {
        let e = at("cat |dog");
        assert_eq!(e.set, AFTER_OPERAND);
        assert_eq!(e.token, Some(Span::new(4, 7)));
    }

    #[test]
    fn after_a_key() {
        let e = at("rating:|");
        assert_eq!(e.set, [Operator, value("rating")]);
        assert_eq!(e.editing, Span::empty(7));
        assert_eq!(e.token, None);
        assert_eq!(at("rating:|4").token, Some(Span::new(7, 8)));
        assert_eq!(set(":|"), [Operator, value("")]);
        assert_eq!(set("a :|"), [Operator, value("")]);
    }

    #[test]
    fn after_an_operator() {
        let e = at("rating:>|");
        assert_eq!(e.set, [value("rating")]);
        assert_eq!(e.editing, Span::empty(8));
        assert_eq!(set("rating:>=|"), [value("rating")]);
        assert_eq!(set("rating:<|"), [value("rating")]);
    }

    #[test]
    fn in_a_value() {
        let e = at("rating:>=4|");
        assert_eq!(e.set, [value("rating")]);
        assert_eq!(e.typed, "4");
        assert_eq!(e.editing, Span::new(9, 10));
        let e = at("type:vi|deo x");
        assert_eq!(e.set, [value("type")]);
        assert_eq!(e.typed, "vi");
        assert_eq!(e.token, Some(Span::new(5, 10)));
    }

    #[test]
    fn inside_an_operator() {
        let e = at("rating:>|=4");
        assert_eq!(e.set, [Operator, value("rating")]);
        assert_eq!(e.typed, ">");
        assert_eq!(e.editing, Span::new(7, 8));
        assert_eq!(e.token, Some(Span::new(7, 10)));
        let e = at("rating:<|=");
        assert_eq!(e.set, [Operator, value("rating")]);
        assert_eq!(e.typed, "<");
        assert_eq!(e.editing, Span::new(7, 8));
        assert_eq!(e.token, Some(Span::new(7, 9)));
        // A quoted value belongs to what is replaced; what is apart from it does not.
        assert_eq!(at("k:>|=\"a b\" c").token, Some(Span::new(2, 9)));
        assert_eq!(at("k:>|= 4").token, Some(Span::new(2, 4)));
    }

    #[test]
    fn inside_an_escape() {
        let e = at(r#""a\|"b""#);
        assert_eq!(e.set, [Tag]);
        assert_eq!(e.typed, "a");
        assert_eq!(e.editing, Span::new(0, 2));
        assert_eq!(e.token, Some(Span::new(0, 6)));
        let e = at(r#""a\|"b"#);
        assert_eq!((e.typed.as_str(), e.editing), ("a", Span::new(0, 2)));
        assert_eq!(e.token, Some(Span::new(0, 5)));
        let e = at(r#"k:"a\|\b""#);
        assert_eq!(e.set, [value("k")]);
        assert_eq!((e.typed.as_str(), e.editing), ("a", Span::new(2, 4)));
        // After a whole pair, and a backslash that escapes nothing, nothing moves.
        let e = at(r#""a\\|"#);
        assert_eq!((e.typed.as_str(), e.editing), (r"a\", Span::new(0, 4)));
        let e = at(r#""a\|"#);
        assert_eq!((e.typed.as_str(), e.editing), (r"a\", Span::new(0, 3)));
        let e = at(r#""a\|b""#);
        assert_eq!((e.typed.as_str(), e.editing), (r"a\", Span::new(0, 3)));
        // The second of a pair starts no escape.
        let e = at(r#""\\|\""#);
        assert_eq!((e.typed.as_str(), e.editing), (r"\", Span::new(0, 3)));
    }

    #[test]
    fn in_a_quoted_value() {
        let e = at("title:\"red pa|");
        assert_eq!(e.set, [value("title")]);
        assert_eq!(e.typed, "red pa");
        assert_eq!(e.editing, Span::new(6, 13));
        assert_eq!(set("title:>\"x|"), [value("title")]);
    }

    #[test]
    fn in_a_quoted_tag() {
        let e = at("\"red pa|nda\" x");
        assert_eq!(e.set, [Tag]);
        assert_eq!(e.typed, "red pa");
        assert_eq!(e.editing, Span::new(0, 7));
        assert_eq!(e.token, Some(Span::new(0, 11)));

        assert_eq!(at(r#""a\"b|"#).typed, "a\"b");
        assert_eq!(at("\"|").typed, "");
        assert_eq!(set("\"|"), [Tag]);
        let e = at("\"red\"|");
        assert_eq!((e.set, e.typed.as_str()), (vec![Tag], "red"));
    }

    #[test]
    fn a_cursor_past_the_end_or_inside_a_character_moves_back() {
        assert_eq!(expected_at("cat", 99), at("cat|"));
        assert_eq!(expected_at("é", 1), at("|é"));
        assert_eq!(expected_at("aé", 2), at("a|é"));
    }

    #[test]
    fn no_new_nesting_at_the_limit() {
        let below = format!("{}|", "(".repeat(MAX_DEPTH - 1));
        assert_eq!(set(&below), OPERAND);
        let at_limit = format!("{}|", "(".repeat(MAX_DEPTH));
        assert_eq!(set(&at_limit), [Tag, Key]);
        let negations = format!("{}|", "-".repeat(MAX_DEPTH));
        assert_eq!(set(&negations), [Tag, Key]);
        let mixed = format!("{}- |", "-(".repeat(MAX_DEPTH / 2 - 1));
        assert_eq!(set(&mixed), OPERAND, "one below the limit");
        let mixed = format!("{}-- |", "-(".repeat(MAX_DEPTH / 2 - 1));
        assert_eq!(set(&mixed), [Tag, Key]);
        let closed = format!("{}a) |", "-(".repeat(MAX_DEPTH / 2));
        assert_eq!(set(&closed), IN_A_GROUP_AFTER_OPERAND);
    }
}
