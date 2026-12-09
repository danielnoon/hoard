//! Properties that hold for every input: nothing panics, tokens tile the text, spans
//! nest, and printing a tree reads back as the same tree.

use hoard_query::{CompareOp, Expr, ExprKind, Parsed, Span, Text, TokenKind, parse, to_text};
use proptest::prelude::*;

/// Characters the grammar treats specially, plus word characters and one of two bytes.
const ALPHABET: [char; 14] = [
    'a', 'o', 'r', ' ', '(', ')', '"', '\\', '-', ':', '>', '<', '=', 'é',
];

/// Every string over `ALPHABET` of length `0..=max_len`.
fn all_strings(max_len: usize) -> impl Iterator<Item = String> {
    (0..=max_len).flat_map(|len| {
        let count = ALPHABET.len().pow(len as u32);
        (0..count).map(move |mut n| {
            let mut s = String::new();
            for _ in 0..len {
                s.push(ALPHABET[n % ALPHABET.len()]);
                n /= ALPHABET.len();
            }
            s
        })
    })
}

#[track_caller]
fn assert_span_in(span: Span, text: &str) {
    assert!(
        span.start <= span.end,
        "{span:?} runs backwards in {text:?}"
    );
    assert!(span.end <= text.len(), "{span:?} past the end of {text:?}");
    assert!(
        text.is_char_boundary(span.start) && text.is_char_boundary(span.end),
        "{span:?} splits a character in {text:?}"
    );
}

#[track_caller]
fn assert_inside(inner: Span, outer: Span, text: &str) {
    assert!(
        outer.start <= inner.start && inner.end <= outer.end,
        "{inner:?} is not inside {outer:?} in {text:?}"
    );
}

/// The invariants every parse holds.
#[track_caller]
fn check_parse(text: &str, parsed: &Parsed) {
    // Tokens tile the text.
    let mut at = 0;
    for token in &parsed.tokens {
        assert_span_in(token.span, text);
        assert_eq!(
            token.span.start, at,
            "tokens of {text:?} leave a gap or overlap"
        );
        assert!(!token.span.is_empty(), "an empty token in {text:?}");
        at = token.span.end;
    }
    assert_eq!(at, text.len(), "tokens of {text:?} stop short");

    // Errors lie inside the text, in order of position.
    for error in &parsed.errors {
        assert_span_in(error.span, text);
    }
    assert!(
        parsed.errors.is_sorted_by_key(|e| e.span.start),
        "errors of {text:?} out of order"
    );

    match &parsed.root {
        None => assert!(
            parsed
                .tokens
                .iter()
                .all(|t| matches!(t.kind, TokenKind::Whitespace | TokenKind::CloseParen)),
            "no tree for {text:?}"
        ),
        Some(root) => check_node(root, text, parsed),
    }
}

#[track_caller]
fn check_node(node: &Expr, text: &str, parsed: &Parsed) {
    assert_span_in(node.span, text);
    let check_text = |t: &Text| {
        assert_span_in(t.span, text);
        assert_inside(t.span, node.span, text);
    };
    match &node.kind {
        ExprKind::And(children) | ExprKind::Or(children) => {
            assert!(children.len() >= 2, "a one-child list in {text:?}");
        }
        ExprKind::Not(_) => {}
        ExprKind::Tag(name) => check_text(name),
        ExprKind::Field { key, value, .. } => {
            key.iter().chain(value).for_each(check_text);
        }
        ExprKind::Missing => {
            assert!(
                parsed.errors.iter().any(|e| {
                    e.kind == hoard_query::SyntaxErrorKind::MissingOperand
                        && e.span.is_empty()
                        && node.span.start <= e.span.start
                        && e.span.end <= node.span.end
                }),
                "a missing operand at {:?} with no error in {text:?}",
                node.span
            );
        }
    }
    let mut previous_end = node.span.start;
    for child in node.children() {
        assert_inside(child.span, node.span, text);
        assert!(
            previous_end <= child.span.start,
            "children of {:?} overlap or are out of order in {text:?}",
            node.span
        );
        previous_end = child.span.end;
        check_node(child, text, parsed);
    }
}

#[test]
fn every_short_string_parses_with_its_invariants() {
    for text in all_strings(5) {
        check_parse(&text, &parse(&text));
    }
}

/// Strings built from the pieces of the grammar, so that the interesting shapes come up
/// more often than in arbitrary text.
fn grammar_text() -> impl Strategy<Value = String> {
    let piece = prop_oneof![
        Just(" ".to_owned()),
        Just("(".to_owned()),
        Just(")".to_owned()),
        Just("\"".to_owned()),
        Just("\\".to_owned()),
        Just("-".to_owned()),
        Just(":".to_owned()),
        Just(">=".to_owned()),
        Just("<".to_owned()),
        Just("or".to_owned()),
        Just("OR".to_owned()),
        Just("rating".to_owned()),
        Just("é".to_owned()),
        Just("\u{3000}".to_owned()),
        "[a-z]{1,4}",
    ];
    prop::collection::vec(piece, 0..40).prop_map(|pieces| pieces.concat())
}

proptest! {
    #[test]
    fn arbitrary_text_parses_with_its_invariants(text in any::<String>()) {
        check_parse(&text, &parse(&text));
    }

    #[test]
    fn grammar_text_parses_with_its_invariants(text in grammar_text()) {
        check_parse(&text, &parse(&text));
    }
}

/// A tree's structure, without spans or how its texts were quoted.
#[derive(Debug, PartialEq)]
enum Shape {
    And(Vec<Shape>),
    Or(Vec<Shape>),
    Not(Box<Shape>),
    Tag(String),
    Field(Option<String>, Option<CompareOp>, Option<String>),
    Missing,
}

fn shape(expr: &Expr) -> Shape {
    let text = |t: &Option<Text>| t.as_ref().map(|t| t.text.clone());
    match &expr.kind {
        ExprKind::And(children) => Shape::And(children.iter().map(shape).collect()),
        ExprKind::Or(children) => Shape::Or(children.iter().map(shape).collect()),
        ExprKind::Not(operand) => Shape::Not(Box::new(shape(operand))),
        ExprKind::Tag(name) => Shape::Tag(name.text.clone()),
        ExprKind::Field { key, op, value } => Shape::Field(text(key), *op, text(value)),
        ExprKind::Missing => Shape::Missing,
    }
}

fn node(kind: ExprKind) -> Expr {
    Expr {
        span: Span::empty(0),
        kind,
    }
}

fn text(text: String) -> Text {
    Text {
        text,
        span: Span::empty(0),
        quoted: false,
    }
}

/// Names and values: plain words, the grammar's special cases, and anything at all.
fn name() -> impl Strategy<Value = String> {
    prop_oneof![
        "[a-z]{1,6}",
        prop::sample::select(vec![
            "", "or", "OR", "-x", "a b", "a:b", "(", ")", "\"", "\\", "\\\"", ">5", "=5", "<=",
            "-", "sci-fi", "é", "\u{3000}",
        ])
        .prop_map(str::to_owned),
        any::<String>(),
    ]
}

fn key() -> impl Strategy<Value = String> {
    prop_oneof!["[a-z_][a-z0-9_.>é-]{0,8}", Just("or".to_owned())]
        .prop_filter("a key the language can write", |k| {
            hoard_query::is_valid_key(k)
        })
}

fn op() -> impl Strategy<Value = Option<CompareOp>> {
    prop::sample::select(vec![
        None,
        Some(CompareOp::Gt),
        Some(CompareOp::Ge),
        Some(CompareOp::Lt),
        Some(CompareOp::Le),
    ])
}

/// Trees without missing parts.
fn complete_tree() -> impl Strategy<Value = Expr> {
    let leaf = prop_oneof![
        name().prop_map(|n| node(ExprKind::Tag(text(n)))),
        (key(), op(), name()).prop_map(|(k, op, v)| node(ExprKind::Field {
            key: Some(text(k)),
            op,
            value: Some(text(v)),
        })),
    ];
    leaf.prop_recursive(5, 48, 4, |inner| {
        prop_oneof![
            prop::collection::vec(inner.clone(), 2..5).prop_map(|c| node(ExprKind::And(c))),
            prop::collection::vec(inner.clone(), 2..5).prop_map(|c| node(ExprKind::Or(c))),
            inner.prop_map(|operand| node(ExprKind::Not(Box::new(operand)))),
        ]
    })
}

proptest! {
    #[test]
    fn printed_trees_read_back_as_the_same_tree(tree in complete_tree()) {
        let printed = to_text(&tree);
        let parsed = parse(&printed);
        prop_assert_eq!(&parsed.errors, &[], "errors in {:?}", printed);
        let root = parsed.root.as_ref().expect("a tree");
        prop_assert_eq!(shape(root), shape(&tree), "shape of {:?}", printed);
        prop_assert_eq!(to_text(root), printed);
    }
}
