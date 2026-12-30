//! Checking a parsed query against the library (docs/design/search-and-viewing.md, "The
//! line with validation"): which keys exist, which tags, collections, users and choices
//! its names resolve to, and how each value reads for its key's type. What comes out
//! names everything it matches by ID, for [`super::compile`].

use std::collections::HashMap;
use std::rc::Rc;

use hoard_api::{Choice, CollectionId, FieldType, MistakeReason, QueryMistake, TagId};
use hoard_query::{CompareOp, Expr, ExprKind, Parsed, Span, SyntaxErrorKind, Text};
use rusqlite::types::Value;
use rusqlite::{Connection, OptionalExtension, params};

use super::values::{self, Bounds, Num, Shape};
use crate::names::{fold, fold_value, is_mark};
use crate::{collections, fields, tags};

/// A query checked against the library.
#[derive(Clone, Debug, PartialEq)]
pub enum Checked {
    /// Every one matches.
    All(Vec<Checked>),
    /// Any one matches.
    Any(Vec<Checked>),
    Not(Box<Checked>),
    Leaf(Leaf),
}

/// One condition on an item.
#[derive(Clone, Debug, PartialEq)]
pub enum Leaf {
    /// Carries the tag or a tag beneath it: the tag's subtree.
    Tag(Subtree),
    /// Is in the collection or a collection beneath it: the collection's subtree.
    In(Subtree),
    /// Holds words starting with these: an FTS5 query.
    Words(String),
    Is(Is),
    /// The value of `of` passes `test`.
    Value {
        of: Of,
        test: Test,
    },
}

/// A tag or collection and every one beneath it, resolved during validation: its ID, and
/// the IDs of the subtree as a JSON array, which the statement binds once per tag or
/// collection however often the query names it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Subtree {
    pub id: i64,
    pub members: Rc<str>,
}

/// The words of `is:`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Is {
    Inbox,
    Sensitive,
    Untagged,
}

/// Where an item's value for a key is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Of {
    /// A column of `items`.
    Item(&'static str),
    /// A column of the default version of the item's first page.
    FirstVersion(&'static str),
    /// The size of that version's blob.
    Size,
    /// How many pages the item has.
    Pages,
    /// A custom field's value, in the column of `item_fields` its type uses.
    Field { id: i64, column: &'static str },
}

/// What a value must be.
#[derive(Clone, Debug, PartialEq)]
pub enum Test {
    /// There is none.
    Empty,
    /// It contains this text, both folded.
    Contains(String),
    Equals(Value),
    /// It lies within these bounds, each with whether it is included.
    Within {
        low: Option<(Num, bool)>,
        high: Option<(Num, bool)>,
    },
}

/// How an ordered key's values read.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Read {
    Integer,
    Number,
    Date,
    Size,
    Duration,
}

/// What a key is.
#[derive(Clone, Debug)]
pub(crate) enum Key {
    /// Text that contains the value, ignoring case.
    Text(Of),
    /// A value with an order.
    Ordered(Of, Read),
    /// The kind, one of its words.
    Kind,
    /// A user, by name.
    User(Of),
    YesNo(Of),
    Choice(Of, Vec<Choice>),
    Is,
    In,
    Words,
}

/// The built-in key or keyword `folded` is, folded by `names::fold`.
pub(crate) fn built_in(folded: &str) -> Option<Key> {
    Some(match folded {
        "title" => Key::Text(Of::Item("title")),
        "description" => Key::Text(Of::Item("description")),
        "artist" => Key::Text(Of::Item("artist")),
        "album" => Key::Text(Of::Item("album")),
        "source" => Key::Text(Of::Item("source")),
        "type" => Key::Text(Of::FirstVersion("media_type")),
        "rating" => Key::Ordered(Of::Item("rating"), Read::Integer),
        "date" => Key::Ordered(Of::Item("content_at"), Read::Date),
        "added" => Key::Ordered(Of::Item("added_at"), Read::Date),
        "changed" => Key::Ordered(Of::Item("changed_at"), Read::Date),
        "added_by" => Key::User(Of::Item("added_by")),
        "changed_by" => Key::User(Of::Item("changed_by")),
        "kind" => Key::Kind,
        "size" => Key::Ordered(Of::Size, Read::Size),
        "width" => Key::Ordered(Of::FirstVersion("width"), Read::Integer),
        "height" => Key::Ordered(Of::FirstVersion("height"), Read::Integer),
        "duration" => Key::Ordered(Of::FirstVersion("duration_ms"), Read::Duration),
        "pages" => Key::Ordered(Of::Pages, Read::Integer),
        "text" => Key::Words,
        "in" => Key::In,
        "is" => Key::Is,
        _ => return None,
    })
}

const KINDS: [&str; 4] = ["image", "animation", "video", "audio"];

/// Checks `parsed` against the library. Answers the checked query, `None` when it matches
/// everything, or every mistake in it (its syntax errors included) in order of position.
pub fn validate(
    connection: &Connection,
    parsed: &Parsed,
    utc_offset: i32,
) -> rusqlite::Result<Result<Option<Checked>, Vec<QueryMistake>>> {
    let mut validator = Validator {
        connection,
        utc_offset,
        fields: None,
        subtrees: HashMap::new(),
        mistakes: parsed
            .errors
            .iter()
            .map(|error| mistake(error.span, syntax_reason(error.kind), error.unfinished))
            .collect(),
    };
    let checked = match &parsed.root {
        Some(root) => validator.expr(root)?,
        None => None,
    };
    let mut mistakes = validator.mistakes;
    if mistakes.is_empty() {
        return Ok(Ok(checked));
    }
    // Stable: at one position, a syntax error comes before a mistake against the library.
    mistakes.sort_by_key(|mistake| mistake.start);
    Ok(Err(mistakes))
}

fn syntax_reason(kind: SyntaxErrorKind) -> MistakeReason {
    match kind {
        SyntaxErrorKind::UnterminatedString => MistakeReason::UnterminatedString,
        SyntaxErrorKind::MissingOperand => MistakeReason::MissingOperand,
        SyntaxErrorKind::MissingKey => MistakeReason::MissingKey,
        SyntaxErrorKind::MissingValue => MistakeReason::MissingValue,
        SyntaxErrorKind::UnclosedGroup => MistakeReason::UnclosedGroup,
        SyntaxErrorKind::UnexpectedCloseParen => MistakeReason::UnexpectedCloseParen,
        SyntaxErrorKind::TooDeep => MistakeReason::TooDeep,
    }
}

fn mistake(span: Span, reason: MistakeReason, unfinished: bool) -> QueryMistake {
    let offset = |at: usize| u32::try_from(at).unwrap_or(u32::MAX);
    QueryMistake {
        start: offset(span.start),
        end: offset(span.end),
        reason,
        unfinished,
    }
}

struct Validator<'c> {
    connection: &'c Connection,
    utc_offset: i32,
    /// Every custom field, read once when a key is not built in.
    fields: Option<Vec<hoard_api::Field>>,
    /// The subtrees read so far, by whether a collection's and its ID.
    subtrees: HashMap<(bool, i64), Subtree>,
    mistakes: Vec<QueryMistake>,
}

impl Validator<'_> {
    /// The node checked; `None` when it is absent: missing, a mistake, or an empty quoted
    /// tag (decision 0025), which an `and` or `or` around it then leaves out.
    fn expr(&mut self, expr: &Expr) -> rusqlite::Result<Option<Checked>> {
        Ok(match &expr.kind {
            ExprKind::And(children) => self.list(children, Checked::All)?,
            ExprKind::Or(children) => self.list(children, Checked::Any)?,
            ExprKind::Not(operand) => self.expr(operand)?.map(|c| Checked::Not(Box::new(c))),
            ExprKind::Tag(name) => self.tag(name)?,
            ExprKind::Field { key, op, value } => match (key, value) {
                (Some(key), Some(value)) => self.field(key, *op, value)?,
                // The parser reported what is missing.
                _ => None,
            },
            ExprKind::Missing => None,
        })
    }

    /// The children that are present, made one by `join`; one alone is itself, and none
    /// is absent.
    fn list(
        &mut self,
        children: &[Expr],
        join: fn(Vec<Checked>) -> Checked,
    ) -> rusqlite::Result<Option<Checked>> {
        let mut checked = Vec::new();
        for child in children {
            checked.extend(self.expr(child)?);
        }
        Ok(match checked.len() {
            0 => None,
            1 => checked.pop(),
            _ => Some(join(checked)),
        })
    }

    fn tag(&mut self, name: &Text) -> rusqlite::Result<Option<Checked>> {
        if name.quoted && name.text.is_empty() {
            return Ok(None);
        }
        Ok(match tags::resolve(self.connection, &name.text)? {
            Some(tag) => Some(Checked::Leaf(Leaf::Tag(self.subtree(false, tag.0)?))),
            None => {
                self.mistakes
                    .push(mistake(name.span, MistakeReason::NoSuchTag, false));
                None
            }
        })
    }

    fn field(
        &mut self,
        key: &Text,
        op: Option<CompareOp>,
        value: &Text,
    ) -> rusqlite::Result<Option<Checked>> {
        let span = Span::new(key.span.start, value.span.end);
        let read = match self.key(&key.text)? {
            Some(kind) => self.read(&kind, op, value)?,
            None => Err(MistakeReason::UnknownKey),
        };
        Ok(match read {
            Ok(checked) => Some(checked),
            Err(reason) => {
                self.mistakes.push(mistake(span, reason, false));
                None
            }
        })
    }

    fn key(&mut self, key: &str) -> rusqlite::Result<Option<Key>> {
        let folded = fold(key);
        if let Some(key) = built_in(&folded) {
            return Ok(Some(key));
        }
        if self.fields.is_none() {
            self.fields = Some(fields::list(self.connection)?);
        }
        let field = self
            .fields
            .iter()
            .flatten()
            .find(|field| fold(&field.key) == folded);
        Ok(field.and_then(custom))
    }

    /// The value as `key` reads it, with the comparison written before it.
    fn read(
        &mut self,
        key: &Key,
        op: Option<CompareOp>,
        value: &Text,
    ) -> rusqlite::Result<Result<Checked, MistakeReason>> {
        if value.quoted && value.text.is_empty() {
            let of = match key {
                Key::Words | Key::Is | Key::In => {
                    return Ok(Err(MistakeReason::EmptyNotAllowed));
                }
                _ if op.is_some() => return Ok(Err(MistakeReason::NotAValue)),
                // Every item has a value for these: none is never true.
                Key::Kind | Key::Ordered(Of::Item("added_at" | "changed_at") | Of::Pages, _) => {
                    return Ok(Err(MistakeReason::EmptyNotAllowed));
                }
                Key::Text(of)
                | Key::Ordered(of, _)
                | Key::User(of)
                | Key::YesNo(of)
                | Key::Choice(of, _) => *of,
            };
            return Ok(Ok(value_leaf(of, Test::Empty)));
        }
        let parts = match values::shape(&value.text, value.quoted) {
            Shape::List(_) if matches!(key, Key::Words) => {
                return Ok(Err(MistakeReason::ListNotAllowed));
            }
            Shape::List(parts) => parts,
            one => vec![one],
        };
        let ranged = parts.iter().any(|part| matches!(part, Shape::Range(..)));
        let ordered = matches!(key, Key::Ordered(..));
        if (op.is_some() && (parts.len() > 1 || ranged)) || (!ordered && (op.is_some() || ranged)) {
            return Ok(Err(MistakeReason::OperatorNotAllowed));
        }
        let mut checked = Vec::with_capacity(parts.len());
        for part in parts {
            match self.one(key, op, part)? {
                Ok(one) => checked.push(one),
                Err(reason) => return Ok(Err(reason)),
            }
        }
        Ok(Ok(if checked.len() == 1 {
            checked.remove(0)
        } else {
            Checked::Any(checked)
        }))
    }

    /// One value, or one range of an ordered key.
    fn one(
        &mut self,
        key: &Key,
        op: Option<CompareOp>,
        part: Shape<'_>,
    ) -> rusqlite::Result<Result<Checked, MistakeReason>> {
        use MistakeReason::{NoSuchChoice, NoSuchCollection, NoSuchUser, NotAValue};
        let text = match part {
            Shape::Range(low, high) => {
                let Key::Ordered(of, read) = key else {
                    return Ok(Err(MistakeReason::OperatorNotAllowed));
                };
                if low.is_none() && high.is_none() {
                    return Ok(Err(NotAValue));
                }
                let bound = |text: Option<&str>| match text {
                    Some(text) => self.bounds(*read, text).map(Some),
                    None => Some(None),
                };
                let (Some(low), Some(high)) = (bound(low), bound(high)) else {
                    return Ok(Err(NotAValue));
                };
                return Ok(Ok(value_leaf(
                    *of,
                    Test::Within {
                        low: low.map(|low| (low.low, true)),
                        high: high.map(|high| (high.high, high.high_included)),
                    },
                )));
            }
            Shape::One(text) => text,
            // A list's parts are never lists.
            Shape::List(_) => return Ok(Err(NotAValue)),
        };
        Ok(match key {
            Key::Text(of) => {
                let needle = fold_value(text);
                if needle.is_empty() {
                    Err(NotAValue)
                } else {
                    Ok(value_leaf(*of, Test::Contains(needle)))
                }
            }
            Key::Ordered(of, read) => match self.bounds(*read, text) {
                Some(bounds) => Ok(value_leaf(*of, compare(op, bounds))),
                None => Err(NotAValue),
            },
            Key::Kind => match KINDS.iter().find(|kind| kind.eq_ignore_ascii_case(text)) {
                Some(kind) => Ok(value_leaf(
                    Of::FirstVersion("kind"),
                    Test::Equals(Value::Text((*kind).to_owned())),
                )),
                None => Err(NotAValue),
            },
            Key::User(of) => {
                // `users.name` is COLLATE NOCASE: ASCII case is ignored.
                let user: Option<i64> = self
                    .connection
                    .query_row("SELECT id FROM users WHERE name = ?1", [text], |row| {
                        row.get(0)
                    })
                    .optional()?;
                match user {
                    Some(user) => Ok(value_leaf(*of, Test::Equals(Value::Integer(user)))),
                    None => Err(NoSuchUser),
                }
            }
            Key::YesNo(of) => {
                let yes = if text.eq_ignore_ascii_case("yes") {
                    Some(1)
                } else if text.eq_ignore_ascii_case("no") {
                    Some(0)
                } else {
                    None
                };
                match yes {
                    Some(yes) => Ok(value_leaf(*of, Test::Equals(Value::Integer(yes)))),
                    None => Err(NotAValue),
                }
            }
            Key::Choice(of, choices) => {
                let folded = fold(text);
                match choices.iter().find(|choice| fold(&choice.name) == folded) {
                    Some(choice) => Ok(value_leaf(*of, Test::Equals(Value::Integer(choice.id.0)))),
                    None => Err(NoSuchChoice),
                }
            }
            Key::Is => {
                let word = [
                    ("inbox", Is::Inbox),
                    ("sensitive", Is::Sensitive),
                    ("untagged", Is::Untagged),
                ]
                .into_iter()
                .find(|(word, _)| word.eq_ignore_ascii_case(text));
                match word {
                    Some((_, is)) => Ok(Checked::Leaf(Leaf::Is(is))),
                    None => Err(NotAValue),
                }
            }
            Key::In => match collection_at(self.connection, text)? {
                Some((id, false)) => Ok(Checked::Leaf(Leaf::In(self.subtree(true, id)?))),
                Some((_, true)) => Err(MistakeReason::SmartCollection),
                None => Err(NoSuchCollection),
            },
            Key::Words if text.chars().any(char::is_control) => {
                // FTS5 reads its query only up to a NUL; no word holds a control character.
                Err(NotAValue)
            }
            Key::Words => {
                // A word with no letter, digit or combining mark (as FTS5's tokenizer counts
                // them), "---" or "*", matches nothing it could tell from the words around it.
                if text
                    .split_whitespace()
                    .any(|word| !word.chars().any(|c| c.is_alphanumeric() || is_mark(c)))
                {
                    return Ok(Err(NotAValue));
                }
                let words: Vec<String> = text
                    .split_whitespace()
                    .map(|word| format!("\"{}\"*", word.replace('"', "\"\"")))
                    .collect();
                if words.is_empty() {
                    Err(MistakeReason::EmptyNotAllowed)
                } else {
                    // Side by side, the words must all match: FTS5's implicit AND, which
                    // also passes over a word with no letters or digits in it.
                    Ok(Checked::Leaf(Leaf::Words(words.join(" "))))
                }
            }
        })
    }

    /// The subtree of the tag, or of the collection when `collection`, read once.
    fn subtree(&mut self, collection: bool, id: i64) -> rusqlite::Result<Subtree> {
        if let Some(subtree) = self.subtrees.get(&(collection, id)) {
            return Ok(subtree.clone());
        }
        let members = if collection {
            collections::subtree(self.connection, CollectionId(id))?
        } else {
            tags::subtree(self.connection, TagId(id))?
        };
        let members: Vec<String> = members.iter().map(i64::to_string).collect();
        let subtree = Subtree {
            id,
            members: format!("[{}]", members.join(",")).into(),
        };
        self.subtrees.insert((collection, id), subtree.clone());
        Ok(subtree)
    }

    fn bounds(&self, read: Read, text: &str) -> Option<Bounds> {
        match read {
            Read::Integer => values::integer(text),
            Read::Number => values::number(text),
            Read::Date => values::date(text, self.utc_offset),
            Read::Size => values::size(text),
            Read::Duration => values::duration(text),
        }
    }
}

/// The key a custom field is: its value in the column of `item_fields` its type uses.
pub(crate) fn custom(field: &hoard_api::Field) -> Option<Key> {
    let at = |column| Of::Field {
        id: field.id.0,
        column,
    };
    match field.r#type {
        FieldType::Text | FieldType::Url => Some(Key::Text(at("text_value"))),
        FieldType::Number => Some(Key::Ordered(at("number_value"), Read::Number)),
        FieldType::Date => Some(Key::Ordered(at("integer_value"), Read::Date)),
        FieldType::Choice => Some(Key::Choice(at("choice_id"), field.choices.clone())),
        FieldType::YesNo => Some(Key::YesNo(at("integer_value"))),
        FieldType::Unknown => None,
    }
}

fn value_leaf(of: Of, test: Test) -> Checked {
    Checked::Leaf(Leaf::Value { of, test })
}

/// What `key:value`, or `key:` with an operator, asks of an ordered value.
fn compare(op: Option<CompareOp>, bounds: Bounds) -> Test {
    let Bounds {
        low,
        high,
        high_included,
    } = bounds;
    let (low, high) = match op {
        None => (Some((low, true)), Some((high, high_included))),
        Some(CompareOp::Gt) => (Some((high, !high_included)), None),
        Some(CompareOp::Ge) => (Some((low, true)), None),
        Some(CompareOp::Lt) => (None, Some((low, false))),
        Some(CompareOp::Le) => (None, Some((high, high_included))),
    };
    Test::Within { low, high }
}

/// The collection at `path`, names from the top level separated by `/` and compared as
/// names are, with whether it is smart.
pub(crate) fn collection_at(
    connection: &Connection,
    path: &str,
) -> rusqlite::Result<Option<(i64, bool)>> {
    let mut found: Option<(i64, bool)> = None;
    for name in path.split('/') {
        let parent = found.map_or(0, |(id, _)| id);
        found = connection
            .query_row(
                "SELECT id, smart FROM collections WHERE coalesce(parent_id, 0) = ?1 AND folded = ?2",
                params![parent, fold(name)],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()?;
        if found.is_none() {
            return Ok(None);
        }
    }
    Ok(found)
}
