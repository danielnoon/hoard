//! The parser: tokens to a tolerant syntax tree and a list of errors.

use crate::lexer::{Token, TokenKind, lex, string_content};
use crate::{Expr, ExprKind, Span, Text};

/// How deep groups and negations may nest, together.
pub const MAX_DEPTH: usize = 32;

/// What [`parse`] returns for any text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Parsed {
    /// The tokens, tiling the text.
    pub tokens: Vec<Token>,
    /// The tree. `None` when the text holds nothing but whitespace and unexpected `)`,
    /// which is the empty query: it matches everything.
    pub root: Option<Expr>,
    /// The syntax errors, in order of position.
    pub errors: Vec<SyntaxError>,
}

/// A syntax error and where it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct SyntaxError {
    pub kind: SyntaxErrorKind,
    pub span: Span,
    /// The query is unfinished here rather than wrong: typing on at the end of the text
    /// could clear this error. An app waits on an unfinished error and marks a wrong
    /// one. True for an unterminated string and an unclosed group; for a missing operand
    /// or value at the very end of the text (`cat or`, `k:`); and for a missing operand
    /// before an `or` that ends the text, which may still become a word (`or` alone).
    pub unfinished: bool,
}

/// The kinds of syntax error. Typed codes only: what the user is shown is in the
/// strings catalog.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SyntaxErrorKind {
    /// A `"` with no closing quote. Spans from the `"` to the end.
    UnterminatedString,
    /// No operand after `-`, on either side of `or`, or inside `()`. An empty span where
    /// the operand was expected.
    MissingOperand,
    /// `:value` with no key. An empty span at the colon.
    MissingKey,
    /// `key:` or `key:>` with no value. An empty span after the colon or operator.
    MissingValue,
    /// A `(` with no `)`. The span of the `(`.
    UnclosedGroup,
    /// A `)` with no `(`. The span of the `)`.
    UnexpectedCloseParen,
    /// Groups and negations nest deeper than [`MAX_DEPTH`]. Reported once, at the token
    /// that went over.
    TooDeep,
}

/// Parses any text into tokens, a tree and errors.
pub fn parse(text: &str) -> Parsed {
    let tokens = lex(text);
    let mut parser = Parser {
        text,
        tokens: &tokens,
        pos: 0,
        errors: Vec::new(),
        open_groups: 0,
        ignored_opens: 0,
        ignored_floor: 0,
        reported_too_deep: false,
    };
    let root = parser.parse_query();
    let mut errors = parser.errors;
    errors.sort_by_key(|e| e.span.start);
    Parsed {
        tokens,
        root,
        errors,
    }
}

/// A recursive-descent parser over the tokens:
///
/// ```text
/// query   = or?
/// or      = and ( "or" and )*
/// and     = unary+
/// unary   = "-" unary | primary
/// primary = "(" or ")" | field | tag
/// ```
///
/// It recurses at most [`MAX_DEPTH`] levels; deeper `(` and `-` are treated as absent.
struct Parser<'a> {
    text: &'a str,
    tokens: &'a [Token],
    pos: usize,
    errors: Vec<SyntaxError>,
    /// Groups open around the current position, not counting ignored ones.
    open_groups: usize,
    /// `(` past the nesting limit whose `)` has not been seen yet. Their `)` is consumed
    /// without an error.
    ignored_opens: usize,
    /// How many of `ignored_opens` were already open when the innermost real group
    /// opened. Only those above this mark are inside that group and may take a `)`;
    /// the group's own `)` closes it.
    ignored_floor: usize,
    reported_too_deep: bool,
}

impl Parser<'_> {
    /// The next token that is not whitespace, skipping the whitespace.
    fn peek(&mut self) -> Option<Token> {
        while let Some(token) = self.tokens.get(self.pos) {
            if token.kind != TokenKind::Whitespace {
                return Some(*token);
            }
            self.pos += 1;
        }
        None
    }

    /// The very next token, whitespace included.
    fn peek_adjacent(&self) -> Option<Token> {
        self.tokens.get(self.pos).copied()
    }

    fn error(&mut self, kind: SyntaxErrorKind, span: Span) {
        let unfinished = match kind {
            SyntaxErrorKind::UnterminatedString | SyntaxErrorKind::UnclosedGroup => true,
            SyntaxErrorKind::MissingValue => span.start == self.text.len(),
            // At the end, or at the start of an `or` that ends the text and may still
            // become a word (`or` → `orange`), which takes the error with it.
            SyntaxErrorKind::MissingOperand => {
                span.start == self.text.len()
                    || self.tokens.last().is_some_and(|last| {
                        last.kind == TokenKind::Or && last.span.start == span.start
                    })
            }
            SyntaxErrorKind::MissingKey
            | SyntaxErrorKind::UnexpectedCloseParen
            | SyntaxErrorKind::TooDeep => false,
        };
        self.errors.push(SyntaxError {
            kind,
            span,
            unfinished,
        });
    }

    /// An operand that is not there. It was expected where the next token starts, or at
    /// the end of the text.
    fn missing(&mut self) -> Expr {
        let at = self.peek().map_or(self.text.len(), |t| t.span.start);
        self.error(SyntaxErrorKind::MissingOperand, Span::empty(at));
        Expr {
            span: Span::empty(at),
            kind: ExprKind::Missing,
        }
    }

    fn too_deep(&mut self, span: Span) {
        if !self.reported_too_deep {
            self.reported_too_deep = true;
            self.error(SyntaxErrorKind::TooDeep, span);
        }
    }

    fn parse_query(&mut self) -> Option<Expr> {
        while let Some(token) = self.peek() {
            if token.kind != TokenKind::CloseParen {
                break;
            }
            self.error(SyntaxErrorKind::UnexpectedCloseParen, token.span);
            self.pos += 1;
        }
        self.peek()?;
        // At the top level `parse_and` consumes every `)`, so this reads to the end.
        Some(self.parse_or(0))
    }

    fn parse_or(&mut self, depth: usize) -> Expr {
        let mut alternatives = vec![self.parse_and(depth)];
        while let Some(token) = self.peek() {
            if token.kind != TokenKind::Or {
                break;
            }
            self.pos += 1;
            alternatives.push(self.parse_and(depth));
        }
        combine(alternatives, ExprKind::Or)
    }

    fn parse_and(&mut self, depth: usize) -> Expr {
        let mut terms = Vec::new();
        while let Some(token) = self.peek() {
            match token.kind {
                TokenKind::Or => break,
                TokenKind::CloseParen if self.ignored_opens > self.ignored_floor => {
                    self.ignored_opens -= 1;
                    self.pos += 1;
                }
                TokenKind::CloseParen if self.open_groups > 0 => break,
                TokenKind::CloseParen => {
                    self.error(SyntaxErrorKind::UnexpectedCloseParen, token.span);
                    self.pos += 1;
                }
                _ => terms.push(self.parse_unary(depth)),
            }
        }
        if terms.is_empty() {
            return self.missing();
        }
        combine(terms, ExprKind::And)
    }

    fn parse_unary(&mut self, depth: usize) -> Expr {
        if depth >= MAX_DEPTH {
            // Past the limit, `-` and `(` are treated as absent, in a loop rather than by
            // recursion.
            while let Some(token) = self.peek() {
                match token.kind {
                    TokenKind::Minus => {}
                    TokenKind::OpenParen => self.ignored_opens += 1,
                    _ => break,
                }
                self.too_deep(token.span);
                self.pos += 1;
            }
        }
        match self.peek() {
            Some(minus) if minus.kind == TokenKind::Minus => {
                self.pos += 1;
                let operand = self.parse_unary(depth + 1);
                Expr {
                    span: Span::new(minus.span.start, operand.span.end.max(minus.span.end)),
                    kind: ExprKind::Not(Box::new(operand)),
                }
            }
            _ => self.parse_primary(depth),
        }
    }

    fn parse_primary(&mut self, depth: usize) -> Expr {
        let Some(token) = self.peek() else {
            return self.missing();
        };
        match token.kind {
            TokenKind::OpenParen => self.parse_group(token, depth),
            TokenKind::Key | TokenKind::Colon => self.parse_field(),
            TokenKind::String { terminated } => {
                self.pos += 1;
                Expr {
                    span: token.span,
                    kind: ExprKind::Tag(self.string_text(token, terminated)),
                }
            }
            // The lexer gives `Operator` and `Value` only after a colon, which
            // `parse_field` consumes, so only `Word` arrives here; the others are read
            // as a tag rather than trusted to be unreachable.
            TokenKind::Word | TokenKind::Operator(_) | TokenKind::Value => {
                self.pos += 1;
                Expr {
                    span: token.span,
                    kind: ExprKind::Tag(self.raw_text(token)),
                }
            }
            // `parse_unary` takes every `-`, and `peek` skips whitespace; `or` and `)`
            // end an operand that is not there.
            TokenKind::Minus | TokenKind::Whitespace | TokenKind::Or | TokenKind::CloseParen => {
                self.missing()
            }
        }
    }

    fn parse_group(&mut self, open: Token, depth: usize) -> Expr {
        self.pos += 1;
        self.open_groups += 1;
        let outer_floor = std::mem::replace(&mut self.ignored_floor, self.ignored_opens);
        let mut inner = self.parse_or(depth + 1);
        self.ignored_floor = outer_floor;
        self.open_groups -= 1;
        let end = match self.peek() {
            Some(close) if close.kind == TokenKind::CloseParen => {
                self.pos += 1;
                close.span.end
            }
            _ => {
                self.error(SyntaxErrorKind::UnclosedGroup, open.span);
                inner.span.end.max(open.span.end)
            }
        };
        inner.span = Span::new(open.span.start, end);
        inner
    }

    /// `key:value`. The lexer gives `Key`? `Colon` `Operator`? (`Value` | `String`)?, with
    /// no whitespace between them.
    fn parse_field(&mut self) -> Expr {
        let mut key = None;
        let mut end = self.tokens[self.pos].span.end;
        let start = self.tokens[self.pos].span.start;
        if let Some(token) = self.peek_adjacent().filter(|t| t.kind == TokenKind::Key) {
            key = Some(self.raw_text(token));
            self.pos += 1;
        }
        if let Some(colon) = self.peek_adjacent().filter(|t| t.kind == TokenKind::Colon) {
            if key.is_none() {
                self.error(SyntaxErrorKind::MissingKey, Span::empty(colon.span.start));
            }
            end = colon.span.end;
            self.pos += 1;
        }
        let mut op = None;
        if let Some(token) = self.peek_adjacent()
            && let TokenKind::Operator(written) = token.kind
        {
            op = Some(written);
            end = token.span.end;
            self.pos += 1;
        }
        let value = match self.peek_adjacent().map(|token| (token, token.kind)) {
            Some((token, TokenKind::Value)) => {
                self.pos += 1;
                end = token.span.end;
                Some(self.raw_text(token))
            }
            Some((token, TokenKind::String { terminated })) => {
                self.pos += 1;
                end = token.span.end;
                Some(self.string_text(token, terminated))
            }
            _ => {
                self.error(SyntaxErrorKind::MissingValue, Span::empty(end));
                None
            }
        };
        Expr {
            span: Span::new(start, end),
            kind: ExprKind::Field { key, op, value },
        }
    }

    fn raw_text(&self, token: Token) -> Text {
        Text {
            text: token.span.of(self.text).to_owned(),
            span: token.span,
            quoted: false,
        }
    }

    fn string_text(&mut self, token: Token, terminated: bool) -> Text {
        if !terminated {
            self.error(SyntaxErrorKind::UnterminatedString, token.span);
        }
        Text {
            text: string_content(token.span.of(self.text), terminated),
            span: token.span,
            quoted: true,
        }
    }
}

/// One item as itself, several as an `And` or `Or` spanning them.
fn combine(mut items: Vec<Expr>, kind: fn(Vec<Expr>) -> ExprKind) -> Expr {
    if items.len() == 1 {
        return items.pop().expect("one item");
    }
    let span = Span::new(items[0].span.start, items[items.len() - 1].span.end);
    Expr {
        span,
        kind: kind(items),
    }
}

#[cfg(test)]
mod tests {
    use super::SyntaxErrorKind::*;
    use super::*;
    use crate::{ExprKind, Text};

    /// The tree in a compact notation: `(and a b)`, `(or a b)`, `(not a)`, a tag as its
    /// name (in quotes when it was quoted), a field as `key:opvalue` with `?` for a
    /// missing part, `?` for a missing operand.
    fn sexp(expr: &Expr) -> String {
        fn text(t: &Text) -> String {
            if t.quoted {
                format!("{:?}", t.text)
            } else {
                t.text.clone()
            }
        }
        let list = |head: &str, children: &[Expr]| {
            let children: Vec<String> = children.iter().map(sexp).collect();
            format!("({head} {})", children.join(" "))
        };
        match &expr.kind {
            ExprKind::And(children) => list("and", children),
            ExprKind::Or(children) => list("or", children),
            ExprKind::Not(operand) => format!("(not {})", sexp(operand)),
            ExprKind::Tag(t) => text(t),
            ExprKind::Field { key, op, value } => format!(
                "{}:{}{}",
                key.as_ref().map_or("?".into(), text),
                op.map_or("", |op| op.as_str()),
                value.as_ref().map_or("?".into(), text),
            ),
            ExprKind::Missing => "?".into(),
        }
    }

    fn tree(text: &str) -> String {
        parse(text).root.as_ref().map_or("".into(), sexp)
    }

    fn errors(text: &str) -> Vec<(SyntaxErrorKind, usize, usize)> {
        parse(text)
            .errors
            .into_iter()
            .map(|e| (e.kind, e.span.start, e.span.end))
            .collect()
    }

    /// Asserts the tree and that there are no errors.
    #[track_caller]
    fn ok(text: &str, expected: &str) {
        assert_eq!(tree(text), expected, "tree of {text:?}");
        assert_eq!(errors(text), [], "errors of {text:?}");
    }

    /// Asserts the tree and the errors.
    #[track_caller]
    fn bad(text: &str, expected: &str, expected_errors: &[(SyntaxErrorKind, usize, usize)]) {
        assert_eq!(tree(text), expected, "tree of {text:?}");
        assert_eq!(errors(text), expected_errors, "errors of {text:?}");
    }

    #[test]
    fn the_design_example() {
        ok(
            "cat -dog (rating:>=4 or type:video) added:>2026-01",
            "(and cat (not dog) (or rating:>=4 type:video) added:>2026-01)",
        );
    }

    #[test]
    fn empty_and_blank_text_is_the_empty_query() {
        ok("", "");
        ok("  \t ", "");
    }

    #[test]
    fn tags() {
        ok("cat", "cat");
        ok("\"red panda\"", "\"red panda\"");
        ok("\"or\"", "\"or\"");
        ok(r#""the \"best\" one""#, r#""the \"best\" one""#);
        ok("sci-fi", "sci-fi");
        ok(r"a\b", r"a\b");
    }

    #[test]
    fn an_empty_quoted_tag_is_not_an_error() {
        ok("\"\"", "\"\"");
        ok("a \"\"", "(and a \"\")");
    }

    #[test]
    fn whitespace_means_and() {
        ok("a b c", "(and a b c)");
        ok("a\"b\"c", "(and a \"b\" c)");
    }

    #[test]
    fn or_binds_looser_than_and() {
        ok("a or b", "(or a b)");
        ok("a b or c", "(or (and a b) c)");
        ok("a or b c", "(or a (and b c))");
        ok("a OR b Or c", "(or a b c)");
    }

    #[test]
    fn negation() {
        ok("-cat", "(not cat)");
        ok("- cat", "(not cat)");
        ok("--cat", "(not (not cat))");
        ok("-\"a b\"", "(not \"a b\")");
        ok("-(a or b)", "(not (or a b))");
        ok("-rating:>3", "(not rating:>3)");
        ok("a -b", "(and a (not b))");
    }

    #[test]
    fn parentheses_group_and_leave_no_node() {
        ok("(cat)", "cat");
        ok("((cat))", "cat");
        ok("(a or b) c", "(and (or a b) c)");
        ok("a (b c)", "(and a (and b c))");
        ok("(a or b) or c", "(or (or a b) c)");
    }

    #[test]
    fn fields() {
        ok("type:video", "type:video");
        ok("rating:>=4", "rating:>=4");
        ok("rating:>4", "rating:>4");
        ok("rating:<4", "rating:<4");
        ok("rating:<=4", "rating:<=4");
        ok("title:\"red panda\"", "title:\"red panda\"");
        ok("title:>\"x\"", "title:>\"x\"");
        ok("source:https://a.b/c", "source:https://a.b/c");
        ok("or:x", "or:x");
        ok("title:\"\"", "title:\"\"");
    }

    #[test]
    fn a_missing_operand() {
        bad("-", "(not ?)", &[(MissingOperand, 1, 1)]);
        bad("cat -", "(and cat (not ?))", &[(MissingOperand, 5, 5)]);
        bad("cat - ", "(and cat (not ?))", &[(MissingOperand, 6, 6)]);
        bad(
            "or",
            "(or ? ?)",
            &[(MissingOperand, 0, 0), (MissingOperand, 2, 2)],
        );
        bad("or cat", "(or ? cat)", &[(MissingOperand, 0, 0)]);
        bad("  or cat", "(or ? cat)", &[(MissingOperand, 2, 2)]);
        bad("cat or", "(or cat ?)", &[(MissingOperand, 6, 6)]);
        bad("cat or ", "(or cat ?)", &[(MissingOperand, 7, 7)]);
        bad("a or or b", "(or a ? b)", &[(MissingOperand, 5, 5)]);
        bad("()", "?", &[(MissingOperand, 1, 1)]);
        bad("( )", "?", &[(MissingOperand, 2, 2)]);
        bad("( or a)", "(or ? a)", &[(MissingOperand, 2, 2)]);
        bad("(a or)", "(or a ?)", &[(MissingOperand, 5, 5)]);
        bad("- or a", "(or (not ?) a)", &[(MissingOperand, 2, 2)]);
        bad("(-)", "(not ?)", &[(MissingOperand, 2, 2)]);
    }

    #[test]
    fn a_missing_key_or_value() {
        bad(":x", "?:x", &[(MissingKey, 0, 0)]);
        bad("a :x", "(and a ?:x)", &[(MissingKey, 2, 2)]);
        bad(":", "?:?", &[(MissingKey, 0, 0), (MissingValue, 1, 1)]);
        bad("k:", "k:?", &[(MissingValue, 2, 2)]);
        bad("k: v", "(and k:? v)", &[(MissingValue, 2, 2)]);
        bad("k:>", "k:>?", &[(MissingValue, 3, 3)]);
        bad("k:>=", "k:>=?", &[(MissingValue, 4, 4)]);
        bad("k:(a)", "(and k:? a)", &[(MissingValue, 2, 2)]);
    }

    #[test]
    fn an_unterminated_string() {
        bad("\"red pa", "\"red pa\"", &[(UnterminatedString, 0, 7)]);
        bad("a \"", "(and a \"\")", &[(UnterminatedString, 2, 3)]);
        bad("title:\"x", "title:\"x\"", &[(UnterminatedString, 6, 8)]);
        bad(r#""a\""#, r#""a\"""#, &[(UnterminatedString, 0, 4)]);
    }

    #[test]
    fn an_unclosed_group() {
        bad("(a", "a", &[(UnclosedGroup, 0, 1)]);
        bad("(a or b", "(or a b)", &[(UnclosedGroup, 0, 1)]);
        bad("((a) b", "(and a b)", &[(UnclosedGroup, 0, 1)]);
        bad("(", "?", &[(UnclosedGroup, 0, 1), (MissingOperand, 1, 1)]);
        bad(
            "x (y (z",
            "(and x (and y z))",
            &[(UnclosedGroup, 2, 3), (UnclosedGroup, 5, 6)],
        );
    }

    #[test]
    fn an_unexpected_close_paren_is_skipped() {
        bad(")", "", &[(UnexpectedCloseParen, 0, 1)]);
        bad(
            ") )",
            "",
            &[(UnexpectedCloseParen, 0, 1), (UnexpectedCloseParen, 2, 3)],
        );
        bad("a ) b", "(and a b)", &[(UnexpectedCloseParen, 2, 3)]);
        bad("a)", "a", &[(UnexpectedCloseParen, 1, 2)]);
        bad("(a))", "a", &[(UnexpectedCloseParen, 3, 4)]);
        bad(
            ") or a",
            "(or ? a)",
            &[(UnexpectedCloseParen, 0, 1), (MissingOperand, 2, 2)],
        );
        bad(
            "- ) a",
            "(and (not ?) a)",
            &[(MissingOperand, 2, 2), (UnexpectedCloseParen, 2, 3)],
        );
    }

    #[test]
    fn nesting_up_to_the_limit_is_fine() {
        let groups = format!("{}a{}", "(".repeat(MAX_DEPTH), ")".repeat(MAX_DEPTH));
        ok(&groups, "a");
        let negations = format!("{}a", "-".repeat(MAX_DEPTH));
        assert_eq!(errors(&negations), []);
        let mixed = format!(
            "{}a{}",
            "-(".repeat(MAX_DEPTH / 2),
            ")".repeat(MAX_DEPTH / 2)
        );
        assert_eq!(errors(&mixed), []);
    }

    #[test]
    fn nesting_past_the_limit_is_one_error() {
        let groups = format!(
            "{}a{}",
            "(".repeat(MAX_DEPTH + 1),
            ")".repeat(MAX_DEPTH + 1)
        );
        bad(&groups, "a", &[(TooDeep, MAX_DEPTH, MAX_DEPTH + 1)]);

        let negations = format!("{}a", "-".repeat(MAX_DEPTH + 3));
        assert_eq!(errors(&negations), [(TooDeep, MAX_DEPTH, MAX_DEPTH + 1)]);
        // The extra negations are absent: the tree holds exactly MAX_DEPTH of them.
        let mut depth = 0;
        let parsed = parse(&negations);
        let mut node = parsed.root.as_ref().unwrap();
        while let ExprKind::Not(operand) = &node.kind {
            depth += 1;
            node = operand;
        }
        assert_eq!(depth, MAX_DEPTH);

        let mixed = format!(
            "{}(a or b) c{}",
            "(".repeat(MAX_DEPTH),
            ")".repeat(MAX_DEPTH)
        );
        assert_eq!(
            errors(&mixed),
            [(TooDeep, MAX_DEPTH, MAX_DEPTH + 1)],
            "the extra group's `)` is consumed silently"
        );
    }

    fn unfinished(text: &str) -> Vec<(SyntaxErrorKind, bool)> {
        parse(text)
            .errors
            .into_iter()
            .map(|e| (e.kind, e.unfinished))
            .collect()
    }

    #[test]
    fn errors_that_typing_on_could_clear_are_unfinished() {
        assert_eq!(unfinished("\"red pa"), [(UnterminatedString, true)]);
        assert_eq!(unfinished("(a b"), [(UnclosedGroup, true)]);
        assert_eq!(unfinished("cat or"), [(MissingOperand, true)]);
        assert_eq!(unfinished("cat or "), [(MissingOperand, true)]);
        assert_eq!(unfinished("cat -"), [(MissingOperand, true)]);
        assert_eq!(unfinished("k:"), [(MissingValue, true)]);
        assert_eq!(unfinished("k:>="), [(MissingValue, true)]);
        // `or` that ends the text may still become `orange`.
        assert_eq!(
            unfinished("or"),
            [(MissingOperand, true), (MissingOperand, true)]
        );
        assert_eq!(
            unfinished("- or"),
            [(MissingOperand, true), (MissingOperand, true)]
        );
        assert_eq!(
            unfinished("("),
            [(UnclosedGroup, true), (MissingOperand, true)]
        );
    }

    #[test]
    fn errors_that_typing_on_cannot_clear_are_wrong() {
        assert_eq!(unfinished("or cat"), [(MissingOperand, false)]);
        assert_eq!(
            unfinished("or "),
            [(MissingOperand, false), (MissingOperand, true)]
        );
        assert_eq!(unfinished("(a or)"), [(MissingOperand, false)]);
        assert_eq!(unfinished("k: v"), [(MissingValue, false)]);
        assert_eq!(unfinished("k: "), [(MissingValue, false)]);
        assert_eq!(unfinished(":x"), [(MissingKey, false)]);
        assert_eq!(unfinished("a )"), [(UnexpectedCloseParen, false)]);
        let deep = "(".repeat(MAX_DEPTH + 1);
        assert!(unfinished(&deep).contains(&(TooDeep, false)));
        // A wrong error and an unfinished one in the same text.
        assert_eq!(
            unfinished("or (a"),
            [(MissingOperand, false), (UnclosedGroup, true)]
        );
    }

    #[test]
    fn an_ignored_group_does_not_take_the_close_paren_of_a_real_one() {
        // At depth 31, `-` reaches the limit, so the `(` after it is ignored. The real
        // group `(y)` opened inside it keeps its own `)`.
        let open = "(".repeat(MAX_DEPTH - 1);
        let close = ")".repeat(MAX_DEPTH - 1);
        let text = format!("{open}-(x (y) z) w{close}");
        let parsed = parse(&text);
        assert_eq!(
            parsed.root.as_ref().map(sexp).as_deref(),
            Some("(and (not x) y z w)")
        );
        assert_eq!(
            errors(&text),
            [(TooDeep, MAX_DEPTH, MAX_DEPTH + 1)],
            "only the nesting error"
        );
        let y = &parsed.root.as_ref().unwrap().children()[1];
        assert_eq!(y.span.of(&text), "(y)");
    }

    #[test]
    fn deep_input_does_not_overflow_the_stack() {
        for text in [
            "(".repeat(100_000),
            "-".repeat(100_000),
            "-(".repeat(50_000),
            format!("{}a{}", "(".repeat(100_000), ")".repeat(100_000)),
        ] {
            let parsed = parse(&text);
            assert!(
                parsed.errors.iter().any(|e| e.kind == TooDeep),
                "a too-deep error for {}…",
                &text[..10]
            );
            assert_eq!(
                parsed.errors.iter().filter(|e| e.kind == TooDeep).count(),
                1
            );
        }
    }

    #[test]
    fn node_spans_cover_their_parentheses() {
        let text = "a (b or c) -( d )";
        let root = parse(text).root.unwrap();
        let spans: Vec<&str> = root.children().iter().map(|c| c.span.of(text)).collect();
        assert_eq!(spans, ["a", "(b or c)", "-( d )"]);
        assert_eq!(root.children()[2].children()[0].span.of(text), "( d )");
        assert_eq!(root.span.of(text), text);
    }

    #[test]
    fn field_and_text_spans() {
        let text = "x title:>\"a b\"";
        let root = parse(text).root.unwrap();
        let field = &root.children()[1];
        assert_eq!(field.span.of(text), "title:>\"a b\"");
        let ExprKind::Field { key, value, .. } = &field.kind else {
            panic!("not a field: {field:?}");
        };
        assert_eq!(key.as_ref().unwrap().span.of(text), "title");
        assert_eq!(value.as_ref().unwrap().span.of(text), "\"a b\"");
    }

    #[test]
    fn missing_operands_have_empty_spans_where_expected() {
        let text = "a or ";
        let root = parse(text).root.unwrap();
        assert_eq!(root.children()[1].span, Span::empty(5));
        assert_eq!(root.span, Span::new(0, 5));
    }
}
