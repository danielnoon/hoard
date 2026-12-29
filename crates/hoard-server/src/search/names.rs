//! What the smart collections' queries name, and keeping those names right across a
//! change (docs/design/server.md, "Collections"): [`named`] before the change reads what
//! each name finds, and [`follow`] after it rewrites the names that no longer find that.

use hoard_api::{CollectionId, Field, FieldId, FieldType, TagId};
use hoard_query::{Expr, ExprKind, Span, Text, TokenKind};
use rusqlite::{Connection, OptionalExtension, params};

use super::MAX_QUERY_BYTES;
use super::validate::{Key, built_in, collection_at};
use super::values::{self, Shape};
use crate::names::fold;
use crate::{collections, fields, tags};

/// A smart collection's query and what it names.
pub struct Named {
    collection: CollectionId,
    query: String,
    names: Vec<Name>,
}

/// One name in a query.
struct Name {
    /// The text as the query language reads it.
    text: String,
    /// Where it is written, quotes included.
    span: Span,
    quoted: bool,
    found: Found,
    /// The term it is in, when that term's value is a list.
    list: Option<List>,
}

/// A term whose value is a list: from its key to the end of its value, and the value.
#[derive(Clone, Copy, PartialEq, Eq)]
struct List {
    term: Span,
    value: Span,
}

/// What a name finds.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Found {
    Tag(TagId),
    /// A level path of `in:`.
    Collection(CollectionId),
    /// A custom field, by its key.
    Field(FieldId),
    /// A choice of a single-choice field.
    Choice(FieldId, i64),
}

/// Every smart collection's query with what its names find in the library as it is. A
/// name that finds nothing is not listed.
pub fn named(connection: &Connection) -> rusqlite::Result<Vec<Named>> {
    let queries = connection
        .prepare("SELECT id, query FROM collections WHERE smart = 1")?
        .query_map([], |row| Ok((CollectionId(row.get(0)?), row.get(1)?)))?
        .collect::<rusqlite::Result<Vec<(CollectionId, String)>>>()?;
    if queries.is_empty() {
        return Ok(Vec::new());
    }
    let fields = fields::list(connection)?;
    queries
        .into_iter()
        .map(|(collection, query)| {
            let names = names_in(connection, &fields, &query)?;
            Ok(Named {
                collection,
                query,
                names,
            })
        })
        .collect()
}

/// Rewrites, after a change, each name in `before` that no longer finds what it found,
/// with the thing's present name. A name whose thing is gone stays. Answers whether any
/// query changed.
pub fn follow(tx: &Connection, before: Vec<Named>) -> rusqlite::Result<bool> {
    if before.is_empty() {
        return Ok(false);
    }
    let fields = fields::list(tx)?;
    let mut changed = false;
    for named in before {
        let (query, expected) = rewrite(tx, &named)?;
        if query == named.query {
            continue;
        }
        // The rewritten text must find, in order, what the names found.
        let mut found = names_in(tx, &fields, &query)?
            .into_iter()
            .map(|name| name.found);
        let kept = expected
            .into_iter()
            .all(|expected| found.any(|found| found == expected));
        if !kept || query.len() > MAX_QUERY_BYTES || adds_errors(&named.query, &query) {
            tracing::warn!(
                "smart collection {}'s query is left as it was: rewritten, it would not \
                 find what it found, would not parse, or is over {MAX_QUERY_BYTES} bytes",
                named.collection.0
            );
            continue;
        }
        tx.execute(
            "UPDATE collections SET query = ?2 WHERE id = ?1",
            params![named.collection.0, query],
        )?;
        changed = true;
    }
    Ok(changed)
}

/// Whether `new` has a kind of syntax error that `old` does not, as parentheses around
/// alternatives can nest too deep.
fn adds_errors(old: &str, new: &str) -> bool {
    let old = hoard_query::parse(old).errors;
    hoard_query::parse(new)
        .errors
        .iter()
        .any(|new| !old.iter().any(|old| old.kind == new.kind))
}

/// The names in `query`, in the order they are written.
fn names_in(connection: &Connection, fields: &[Field], query: &str) -> rusqlite::Result<Vec<Name>> {
    let mut names = Vec::new();
    if let Some(root) = &hoard_query::parse(query).root {
        walk(connection, fields, root, &mut names)?;
    }
    Ok(names)
}

fn walk(
    connection: &Connection,
    fields: &[Field],
    expr: &Expr,
    names: &mut Vec<Name>,
) -> rusqlite::Result<()> {
    match &expr.kind {
        ExprKind::Tag(name) => {
            if let Some(tag) = tags::resolve(connection, &name.text)? {
                names.push(Name {
                    text: name.text.clone(),
                    span: name.span,
                    quoted: name.quoted,
                    found: Found::Tag(tag),
                    list: None,
                });
            }
        }
        ExprKind::Field {
            key: Some(key),
            value,
            ..
        } => term(connection, fields, key, value.as_ref(), names)?,
        _ => {
            for child in expr.children() {
                walk(connection, fields, child, names)?;
            }
        }
    }
    Ok(())
}

/// The names in `key:value`: a custom field's key, and a choice field's choices or the
/// paths of `in:`.
fn term(
    connection: &Connection,
    fields: &[Field],
    key: &Text,
    value: Option<&Text>,
    names: &mut Vec<Name>,
) -> rusqlite::Result<()> {
    let folded = fold(&key.text);
    let (field, is_in) = match built_in(&folded) {
        Some(built_in) => (None, matches!(built_in, Key::In)),
        None => (
            fields.iter().find(|field| fold(&field.key) == folded),
            false,
        ),
    };
    let choices = field.filter(|field| field.r#type == FieldType::Choice);
    // The value's parts, with where each is written.
    let mut parts: Vec<(&str, Span)> = Vec::new();
    let mut list = None;
    if let Some(value) = value {
        match values::shape(&value.text, value.quoted) {
            Shape::One(text) => parts.push((text, value.span)),
            Shape::List(shapes) => {
                list = Some(List {
                    term: Span::new(key.span.start, value.span.end),
                    value: value.span,
                });
                // An unquoted value is its text as written.
                let mut at = value.span.start;
                for (part, shape) in value.text.split(',').zip(shapes) {
                    if matches!(shape, Shape::One(_)) {
                        parts.push((part, Span::new(at, at + part.len())));
                    }
                    at += part.len() + 1;
                }
            }
            Shape::Range(..) => {}
        }
    }
    if let Some(field) = field {
        names.push(Name {
            text: key.text.clone(),
            span: key.span,
            quoted: false,
            found: Found::Field(field.id),
            list,
        });
    }
    let quoted = value.is_some_and(|value| value.quoted);
    for (text, span) in parts {
        let found = if is_in {
            collection_at(connection, text)?.map(|(id, _)| Found::Collection(CollectionId(id)))
        } else {
            choices.and_then(|field| choice(field, text))
        };
        if let Some(found) = found {
            names.push(Name {
                text: text.to_owned(),
                span,
                quoted,
                found,
                list,
            });
        }
    }
    Ok(())
}

/// The choice of `field` named `text`, as the validator compares it.
fn choice(field: &Field, text: &str) -> Option<Found> {
    let folded = fold(text);
    field
        .choices
        .iter()
        .find(|choice| fold(&choice.name) == folded)
        .map(|choice| Found::Choice(field.id, choice.id.0))
}

/// What the text of a name that found `was` finds now.
fn find_again(connection: &Connection, was: Found, text: &str) -> rusqlite::Result<Option<Found>> {
    Ok(match was {
        Found::Tag(_) => tags::resolve(connection, text)?.map(Found::Tag),
        Found::Collection(_) => {
            collection_at(connection, text)?.map(|(id, _)| Found::Collection(CollectionId(id)))
        }
        Found::Field(_) => fields::by_key(connection, text)?.map(|field| Found::Field(field.id)),
        Found::Choice(field, _) => {
            fields::find(connection, field)?.and_then(|field| choice(&field, text))
        }
    })
}

/// The present name of `found`; `None` when it is gone.
fn present(connection: &Connection, found: Found) -> rusqlite::Result<Option<String>> {
    Ok(match found {
        Found::Tag(tag) => connection
            .query_row(
                "SELECT name FROM tag_names WHERE tag_id = ?1 AND alias = 0",
                [tag.0],
                |row| row.get(0),
            )
            .optional()?,
        Found::Collection(id) => {
            let name: Option<String> = connection
                .query_row(
                    "SELECT name FROM collections WHERE id = ?1",
                    [id.0],
                    |row| row.get(0),
                )
                .optional()?;
            match name {
                Some(name) => {
                    let mut path: Vec<String> = collections::path_of(connection, id)?
                        .into_iter()
                        .map(|level| level.name)
                        .collect();
                    path.push(name);
                    Some(path.join("/"))
                }
                None => None,
            }
        }
        Found::Field(field) => fields::find(connection, field)?.map(|field| field.key),
        Found::Choice(field, id) => fields::find(connection, field)?.and_then(|field| {
            field
                .choices
                .into_iter()
                .find(|choice| choice.id.0 == id)
                .map(|choice| choice.name)
        }),
    })
}

/// A name of `named` after the change.
struct Now<'a> {
    name: &'a Name,
    /// What it is to be written as, when it no longer finds what it found.
    renamed: Option<String>,
    /// What the rewritten text must find here.
    finds: Option<Found>,
}

/// `named`'s query with the present names, and what that text must find, in order.
fn rewrite(connection: &Connection, named: &Named) -> rusqlite::Result<(String, Vec<Found>)> {
    let mut now = Vec::with_capacity(named.names.len());
    for name in &named.names {
        let again = find_again(connection, name.found, &name.text)?;
        let (renamed, finds) = if again == Some(name.found) {
            (None, again)
        } else {
            match present(connection, name.found)? {
                Some(present) => (Some(present), Some(name.found)),
                None => (None, again),
            }
        };
        now.push(Now {
            name,
            renamed,
            finds,
        });
    }
    let query = named.query.as_str();
    let tokens = hoard_query::lex(query);
    let mut edits: Vec<(Span, String)> = Vec::new();
    let mut expected = Vec::new();
    // A list's names are side by side, its key's first.
    for group in now.chunk_by(|a, b| a.name.list.is_some() && a.name.list == b.name.list) {
        let whole = group[0].name.list.filter(|_| {
            group.iter().any(|now| {
                !matches!(now.name.found, Found::Field(_))
                    && now.renamed.as_deref().is_some_and(needs_quotes)
            })
        });
        if let Some(list) = whole {
            edits.push((list.term, alternatives(query, list, group, &mut expected)));
            continue;
        }
        for now in group {
            expected.extend(now.finds);
            let Some(renamed) = &now.renamed else {
                continue;
            };
            let name = now.name;
            let quote = match name.found {
                Found::Field(_) => false,
                Found::Tag(_) => hoard_query::needs_quotes_as_tag(renamed),
                Found::Collection(_) | Found::Choice(..) => needs_quotes(renamed),
            };
            // Without its quotes it could run into what is written beside it.
            let quote = quote || (name.quoted && touches(&tokens, name.span));
            let text = if quote {
                quoted(renamed)
            } else {
                renamed.clone()
            };
            edits.push((name.span, text));
        }
    }
    let mut rewritten = query.to_owned();
    for (span, text) in edits.into_iter().rev() {
        rewritten.replace_range(span.start..span.end, &text);
    }
    Ok((rewritten, expected))
}

/// A list's term written as alternatives, `(key:a or key:"b c")`, for names a list
/// cannot hold.
fn alternatives(query: &str, list: List, group: &[Now<'_>], expected: &mut Vec<Found>) -> String {
    let at = |span: Span| group.iter().find(|now| now.name.span == span);
    // The key ends at its colon; what follows, up to the value, is any operator.
    let colon = list.term.start
        + query[list.term.start..list.value.start]
            .find(':')
            .unwrap_or(0);
    let key = at(Span::new(list.term.start, colon));
    let written = key
        .and_then(|now| now.renamed.as_deref())
        .unwrap_or(&query[list.term.start..colon]);
    let prefix = format!("{written}{}", &query[colon..list.value.start]);
    let mut start = list.value.start;
    let terms: Vec<String> = list
        .value
        .of(query)
        .split(',')
        .map(|part| {
            let now = at(Span::new(start, start + part.len()));
            start += part.len() + 1;
            expected.extend(key.and_then(|key| key.finds));
            expected.extend(now.and_then(|now| now.finds));
            // Alone after the colon, a part that stays may need quotes it did not in
            // the list; its `..` is a range, which quotes would take from it.
            let (text, quote) = match now.and_then(|now| now.renamed.as_deref()) {
                Some(renamed) => (renamed, needs_quotes(renamed)),
                None => (
                    part,
                    !part.is_empty() && hoard_query::needs_quotes_as_value(part),
                ),
            };
            if quote {
                format!("{prefix}{}", quoted(text))
            } else {
                format!("{prefix}{text}")
            }
        })
        .collect();
    format!("({})", terms.join(" or "))
}

/// Whether a value must be quoted to read back as itself: the printer's rules, and a
/// comma or `..`, which would make it a list or a range.
fn needs_quotes(value: &str) -> bool {
    hoard_query::needs_quotes_as_value(value) || value.contains(',') || value.contains("..")
}

fn quoted(text: &str) -> String {
    format!("\"{}\"", text.replace('\\', "\\\\").replace('"', "\\\""))
}

/// Whether the quoted token at `span` has a word right beside it, which it would join
/// without its quotes.
fn touches(tokens: &[hoard_query::Token], span: Span) -> bool {
    use TokenKind::{CloseParen, Key, OpenParen, Or, String, Value, Whitespace, Word};
    let before = tokens.iter().find(|token| token.span.end == span.start);
    let after = tokens.iter().find(|token| token.span.start == span.end);
    before.is_some_and(|token| matches!(token.kind, Word | Or | Key | Value))
        || after.is_some_and(|token| {
            !matches!(
                token.kind,
                Whitespace | OpenParen | CloseParen | String { .. }
            )
        })
}
