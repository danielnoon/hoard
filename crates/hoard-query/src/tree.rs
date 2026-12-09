//! The syntax tree.

use crate::Span;

/// A comparison written after `key:`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum CompareOp {
    /// `>`
    Gt,
    /// `>=`
    Ge,
    /// `<`
    Lt,
    /// `<=`
    Le,
}

impl CompareOp {
    /// The operator as it is written.
    pub fn as_str(self) -> &'static str {
        match self {
            CompareOp::Gt => ">",
            CompareOp::Ge => ">=",
            CompareOp::Lt => "<",
            CompareOp::Le => "<=",
        }
    }
}

/// A name or value as written.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Text {
    /// The text, with escapes resolved when it was quoted.
    pub text: String,
    /// The span of its token, quotes included.
    pub span: Span,
    /// Whether it was written in quotes.
    pub quoted: bool,
}

/// A node of the syntax tree.
///
/// A node's span covers the outermost parentheses around it, so a chip's text can be
/// replaced whole. Children's spans lie inside their parent's, in order, without
/// overlapping.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Expr {
    pub span: Span,
    pub kind: ExprKind,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ExprKind {
    /// Terms side by side: all must match. At least two children.
    And(Vec<Expr>),
    /// Alternatives joined by `or`: any may match. At least two children.
    Or(Vec<Expr>),
    /// `-term`: the term must not match.
    Not(Box<Expr>),
    /// A bare or quoted name: a tag, matched by name or alias.
    Tag(Text),
    /// `key:value`, `key:>=value` and so on. `None` where the text is missing.
    Field {
        key: Option<Text>,
        op: Option<CompareOp>,
        value: Option<Text>,
    },
    /// An operand that is not there. Its span is empty, where the operand was expected,
    /// unless parentheses surround it, whose span it then covers.
    Missing,
}

impl Expr {
    /// The node's children, in order.
    pub fn children(&self) -> &[Expr] {
        match &self.kind {
            ExprKind::And(children) | ExprKind::Or(children) => children,
            ExprKind::Not(operand) => std::slice::from_ref(operand),
            ExprKind::Tag(_) | ExprKind::Field { .. } | ExprKind::Missing => &[],
        }
    }
}
