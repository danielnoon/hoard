//! Properties that hold for every input: nothing panics, tokens tile the text, spans
//! nest, printing a tree reads back as the same tree, and what is expected at a cursor
//! agrees with what the parser accepts.

use hoard_query::{
    CompareOp, Expectation, Expr, ExprKind, Parsed, Span, SyntaxErrorKind, Text, TokenKind,
    expected_at, parse, to_text,
};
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
    prop_oneof![
        "[a-z_][a-z0-9_.>é-]{0,8}",
        prop::sample::select(vec!["or", "a\\", "<", ">=", "=", "É", "\u{feff}", "\0"])
            .prop_map(str::to_owned),
        any::<String>(),
    ]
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

#[track_caller]
fn check_round_trip(tree: &Expr) {
    let printed = to_text(tree);
    let parsed = parse(&printed);
    assert_eq!(parsed.errors, [], "errors in {printed:?}");
    let root = parsed.root.as_ref().expect("a tree");
    assert_eq!(shape(root), shape(tree), "shape of {printed:?}");
    assert_eq!(to_text(root), printed);
}

proptest! {
    #[test]
    fn printed_trees_read_back_as_the_same_tree(tree in complete_tree()) {
        check_round_trip(&tree);
    }
}

#[test]
fn printed_trees_at_the_nesting_limit_read_back() {
    let tag = || node(ExprKind::Tag(text("a".into())));
    let pair = |kind: fn(Vec<Expr>) -> ExprKind, inner: Expr| node(kind(vec![inner, tag()]));
    let not = |inner: Expr| node(ExprKind::Not(Box::new(inner)));

    // MAX_DEPTH negations.
    let mut tree = tag();
    for _ in 0..hoard_query::MAX_DEPTH {
        tree = not(tree);
    }
    check_round_trip(&tree);

    // Groups and negations alternating, each group printed in parentheses.
    let mut tree = tag();
    for i in 0..hoard_query::MAX_DEPTH / 2 {
        let kind = if i % 2 == 0 {
            ExprKind::Or
        } else {
            ExprKind::And
        };
        tree = not(pair(kind, tree));
    }
    check_round_trip(&tree);

    // A list inside one of its own kind, which needs its parentheses, to the limit.
    let mut tree = tag();
    for _ in 0..hoard_query::MAX_DEPTH {
        tree = pair(ExprKind::And, tree);
    }
    check_round_trip(&tree);
}

/// A sample of what each expectation stands for, complete in itself.
fn sample(expectation: &Expectation) -> &'static str {
    match expectation {
        Expectation::Tag => "t",
        Expectation::Key => "k:v",
        Expectation::Operator => ">=4",
        Expectation::Value { .. } => "4",
        Expectation::Or => "or t",
        Expectation::Not => "-t",
        Expectation::OpenGroup => "(t)",
        Expectation::CloseGroup => ")",
    }
}

/// Whether parsing `text` gives an error that starts at or after `at`.
fn error_from(text: &str, at: usize) -> bool {
    parse(text).errors.iter().any(|e| e.span.start >= at)
}

/// Whether `at` is between a backslash and the `"` or `\` it escapes: in a string, after
/// an odd number of backslashes and before one of the two.
fn inside_escape(text: &str, at: usize) -> bool {
    let in_a_string = parse(text).tokens.iter().any(|t| {
        matches!(t.kind, TokenKind::String { .. }) && t.span.start < at && at < t.span.end
    });
    let backslashes = text[..at].chars().rev().take_while(|&c| c == '\\').count();
    in_a_string && backslashes % 2 == 1 && text[at..].starts_with(['"', '\\'])
}

/// The invariants of `expected_at`, and its agreement with the parser:
///
/// - replacing what is being typed with a sample of anything in the set gives no error
///   at or after the start of what is being typed;
/// - between terms, appending `or t`, `)`, `-t` or `(t)` when it is not in the set does.
#[track_caller]
fn check_cursor(text: &str, cursor: usize) {
    let expected = expected_at(text, cursor);
    let editing = expected.editing;
    assert_span_in(editing, text);
    let boundary = (0..=cursor.min(text.len()))
        .rev()
        .find(|&i| text.is_char_boundary(i))
        .expect("0 is a boundary");
    // A cursor between a backslash and what it escapes is one byte less.
    let moved_back = boundary - usize::from(inside_escape(text, boundary));
    assert_eq!(
        editing.end, moved_back,
        "editing {editing:?} does not end at cursor {cursor} in {text:?}"
    );
    if let Some(token) = expected.token {
        assert_span_in(token, text);
        assert_eq!(token.start, editing.start, "token of {text:?} at {cursor}");
    }
    assert!(
        !expected.set.is_empty(),
        "nothing expected at {cursor} in {text:?}"
    );

    let before = &text[..editing.start];
    for expectation in &expected.set {
        let completed = format!("{before}{}", sample(expectation));
        assert!(
            !error_from(&completed, editing.start),
            "{expectation:?} is expected at {cursor} in {text:?}, but {completed:?} has an \
             error from {}: {:?}",
            editing.start,
            parse(&completed).errors
        );
    }

    let between_terms = editing.is_empty()
        && !expected
            .set
            .iter()
            .any(|e| matches!(e, Expectation::Value { .. }));
    if between_terms {
        // `TooDeep` is reported once, so a text already past the limit cannot show it
        // again.
        let past_limit = parse(before)
            .errors
            .iter()
            .any(|e| e.kind == SyntaxErrorKind::TooDeep);
        for expectation in [
            Expectation::Or,
            Expectation::CloseGroup,
            Expectation::Not,
            Expectation::OpenGroup,
        ] {
            let nests = matches!(expectation, Expectation::Not | Expectation::OpenGroup);
            if expected.set.contains(&expectation) || (nests && past_limit) {
                continue;
            }
            let completed = format!("{before}{}", sample(&expectation));
            assert!(
                error_from(&completed, editing.start),
                "{expectation:?} is not expected at {cursor} in {text:?}, but {completed:?} \
                 has no error from {}",
                editing.start
            );
        }
    }
}

#[track_caller]
fn check_every_cursor(text: &str) {
    for cursor in 0..=text.len() + 1 {
        check_cursor(text, cursor);
    }
}

#[test]
fn every_cursor_in_every_short_string_agrees_with_the_parser() {
    for text in all_strings(4) {
        check_every_cursor(&text);
    }
}

#[test]
fn cursors_near_the_nesting_limit_agree_with_the_parser() {
    let depth = hoard_query::MAX_DEPTH;
    for text in [
        "(".repeat(depth - 1),
        "(".repeat(depth),
        "(".repeat(depth + 1),
        "-".repeat(depth),
        format!("{}a ", "(".repeat(depth)),
        format!("{}a) ", "-(".repeat(depth / 2)),
        format!("{}-", "-(".repeat(depth / 2 - 1)),
        format!(
            "{}-(x (y) z) w{}",
            "(".repeat(depth - 1),
            ")".repeat(depth - 1)
        ),
    ] {
        check_parse(&text, &parse(&text));
        check_every_cursor(&text);
    }
}

proptest! {
    #[test]
    fn every_cursor_in_arbitrary_text_agrees_with_the_parser(text in any::<String>()) {
        check_every_cursor(&text);
    }

    #[test]
    fn every_cursor_in_grammar_text_agrees_with_the_parser(text in grammar_text()) {
        check_every_cursor(&text);
    }
}

/// Text a user might type next: completions of `text` (close an open quote, add a term
/// touching the end or after a space, close every group that may be open), and a few
/// short additions. An unfinished error goes away with one of them; a wrong one stays,
/// at the same place, whatever is typed.
fn typed_on(text: &str) -> Vec<String> {
    let parsed = parse(text);
    let in_string = matches!(
        parsed.tokens.last().map(|t| t.kind),
        Some(TokenKind::String { terminated: false })
    );
    let close_string = if in_string { "x\"" } else { "" };
    let close_groups = ")".repeat(text.matches('(').count());
    let mut more: Vec<String> = ["t", " t"]
        .iter()
        .map(|term| format!("{close_string}{term}{close_groups}"))
        .collect();
    more.extend(["t", ")", "x\"", "t)", " t", "\")", ":t"].map(str::to_owned));
    more
}

#[track_caller]
fn check_unfinished(text: &str) {
    let typed_on = typed_on(text);
    for error in parse(text).errors {
        let stays = |more: &String| {
            parse(&format!("{text}{more}"))
                .errors
                .iter()
                .any(|e| e.kind == error.kind && e.span == error.span)
        };
        if error.unfinished {
            assert!(
                !typed_on.iter().all(stays),
                "{error:?} in {text:?} is marked unfinished, but typing on never clears it"
            );
        } else {
            let cleared_by = typed_on.iter().find(|more| !stays(more));
            assert!(
                cleared_by.is_none(),
                "{error:?} in {text:?} is marked wrong, but typing {cleared_by:?} clears it"
            );
        }
    }
}

#[test]
fn unfinished_errors_clear_by_typing_on_and_wrong_ones_do_not() {
    for text in all_strings(4) {
        check_unfinished(&text);
    }
}

proptest! {
    #[test]
    fn unfinished_errors_in_grammar_text(text in grammar_text()) {
        check_unfinished(&text);
    }
}
