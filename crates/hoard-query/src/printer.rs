//! Canonical text of a syntax tree, and the quoting rules it follows.

use crate::lexer::ends_word;
use crate::{Expr, ExprKind};

/// The canonical text of a tree: terms joined by one space, alternatives by ` or `,
/// negation as `-` touching its operand, parentheses only where leaving them out would
/// change the tree, and names and values quoted by [`needs_quotes_as_tag`] and
/// [`needs_quotes_as_value`].
///
/// Parsing the text gives the same tree, spans and quoting aside, for a tree that:
///
/// - has no [`ExprKind::Missing`] and no missing key or value;
/// - has only [valid](is_valid_key) keys;
/// - has at least two children in every `And` and `Or`, as the parser makes them;
/// - nests groups and negations no deeper than [`MAX_DEPTH`](crate::MAX_DEPTH), counting
///   a negation and each pair of parentheses the text needs.
///
/// For other trees the text is unspecified, and may read back differently.
pub fn to_text(expr: &Expr) -> String {
    let mut out = String::new();
    write(expr, &mut out);
    out
}

fn write(expr: &Expr, out: &mut String) {
    match &expr.kind {
        ExprKind::And(terms) => {
            for (i, term) in terms.iter().enumerate() {
                if i > 0 {
                    out.push(' ');
                }
                let group = matches!(term.kind, ExprKind::And(_) | ExprKind::Or(_));
                write_grouped(term, group, out);
            }
        }
        ExprKind::Or(alternatives) => {
            for (i, alternative) in alternatives.iter().enumerate() {
                if i > 0 {
                    out.push_str(" or ");
                }
                let group = matches!(alternative.kind, ExprKind::Or(_));
                write_grouped(alternative, group, out);
            }
        }
        ExprKind::Not(operand) => {
            out.push('-');
            let group = matches!(operand.kind, ExprKind::And(_) | ExprKind::Or(_));
            write_grouped(operand, group, out);
        }
        ExprKind::Tag(name) => {
            write_text(&name.text, needs_quotes_as_tag(&name.text), out);
        }
        ExprKind::Field { key, op, value } => {
            if let Some(key) = key {
                out.push_str(&key.text);
            }
            out.push(':');
            if let Some(op) = op {
                out.push_str(op.as_str());
            }
            if let Some(value) = value {
                write_text(&value.text, needs_quotes_as_value(&value.text), out);
            }
        }
        ExprKind::Missing => {}
    }
}

fn write_grouped(expr: &Expr, group: bool, out: &mut String) {
    if group {
        out.push('(');
    }
    write(expr, out);
    if group {
        out.push(')');
    }
}

fn write_text(text: &str, quoted: bool, out: &mut String) {
    if !quoted {
        out.push_str(text);
        return;
    }
    out.push('"');
    for c in text.chars() {
        if matches!(c, '"' | '\\') {
            out.push('\\');
        }
        out.push(c);
    }
    out.push('"');
}

/// Whether a tag's name must be quoted to be read back as that tag: when it is empty,
/// starts with `-`, is `or` in any case, or holds whitespace, `(`, `)`, `"` or `:`.
pub fn needs_quotes_as_tag(name: &str) -> bool {
    name.is_empty()
        || name.starts_with('-')
        || name.eq_ignore_ascii_case("or")
        || name.chars().any(|c| ends_word(c) || c == ':')
}

/// Whether a field's value must be quoted to be read back as that value: when it is
/// empty, starts with `>`, `<` or `=` (which could join an operator before it), or holds
/// whitespace, `(`, `)` or `"`.
pub fn needs_quotes_as_value(value: &str) -> bool {
    value.is_empty() || value.starts_with(['>', '<', '=']) || value.chars().any(ends_word)
}

/// Whether the language can write `key` as a field's key: it is not empty, does not
/// start with `-`, and holds no whitespace, `(`, `)`, `"` or `:`. Keys are never quoted.
pub fn is_valid_key(key: &str) -> bool {
    !key.is_empty() && !key.starts_with('-') && !key.chars().any(|c| ends_word(c) || c == ':')
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parse;

    /// The canonical text of what `text` parses to.
    #[track_caller]
    fn canonical(text: &str) -> String {
        let parsed = parse(text);
        assert_eq!(parsed.errors, [], "errors in {text:?}");
        parsed.root.as_ref().map_or(String::new(), to_text)
    }

    #[test]
    fn canonical_text_is_already_canonical() {
        for text in [
            "cat -dog (rating:>=4 or type:video) added:>2026-01",
            "a b or c",
            "a (b c)",
            "a or (b or c)",
            "(a or b) or c",
            "-(a b)",
            "-(a or b)",
            "--a",
            "\"red panda\"",
            "\"or\"",
            "\"OR\"",
            "\"-x\"",
            "\"a:b\"",
            "\"\"",
            r#""x\"y""#,
            r#""x\\ y""#,
            r"a\b",
            "title:\"red panda\"",
            "k:\">5\"",
            "k:\"=5\"",
            "k:\"\"",
            "k:-1",
            "source:https://a.b/c",
            "or:x",
            "rating:>=4 rating:<=5 rating:>1 rating:<9",
        ] {
            assert_eq!(canonical(text), text);
        }
    }

    #[test]
    fn canonical_text_drops_what_is_not_needed() {
        for (text, expected) in [
            ("(cat)", "cat"),
            ("((a b))", "a b"),
            ("(a b) or c", "a b or c"),
            ("a   b\t\nc", "a b c"),
            ("a OR b", "a or b"),
            ("- cat", "-cat"),
            ("-(cat)", "-cat"),
            ("\"cat\"", "cat"),
            ("title:\"x\"", "title:x"),
            ("a\"b\"c", "a b c"),
            (r#""a\b""#, r"a\b"),
        ] {
            assert_eq!(canonical(text), expected, "canonical text of {text:?}");
        }
    }

    #[test]
    fn tags_that_need_quotes() {
        for name in [
            "",
            "or",
            "OR",
            "-x",
            "a b",
            "a\u{3000}b",
            "(",
            ")",
            "a\"b",
            "a:b",
            ":",
        ] {
            assert!(needs_quotes_as_tag(name), "{name:?} needs quotes");
        }
        for name in ["cat", "sci-fi", "a-", r"a\b", "orange", ">5", "=", "é"] {
            assert!(!needs_quotes_as_tag(name), "{name:?} needs no quotes");
        }
    }

    #[test]
    fn values_that_need_quotes() {
        for value in ["", "a b", ">5", "<5", "=5", "(", ")", "\""] {
            assert!(needs_quotes_as_value(value), "{value:?} needs quotes");
        }
        for value in ["5", "-1", "or", "a:b", "https://a.b/c", "2026-01", "1>2"] {
            assert!(!needs_quotes_as_value(value), "{value:?} needs no quotes");
        }
    }

    #[test]
    fn valid_keys() {
        for key in ["rating", "or", "a>", "my_field", "é", "a-b"] {
            assert!(is_valid_key(key), "{key:?} is valid");
        }
        for key in ["", "-a", "a b", "a:b", "(", ")", "\"", "a\tb"] {
            assert!(!is_valid_key(key), "{key:?} is not valid");
        }
    }
}
