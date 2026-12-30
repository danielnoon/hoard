//! Custom fields: the typed fields an admin defines, the values items carry for them, and
//! the one operation that edits an item's fields, the built-in editable ones included
//! (docs/design/data-model.md, "Fields"). The queries run inside `Database::read` and
//! `Database::write`, as docs/design/server.md describes, and the edit of an item applies
//! the sensitive filter (docs/design/auth.md#sensitive-items).

use std::collections::{BTreeSet, HashMap, HashSet};
use std::fmt;
use std::ops::RangeInclusive;

use hoard_api::{
    BUILT_IN_KEYS, Choice, ChoiceId, EDITABLE_KEYS, ErrorCode, Field, FieldChange, FieldEdit,
    FieldId, FieldRestore, FieldType, FieldValue, FieldWas, Held, ItemField, ItemFieldsChange,
    ItemId, NewField, QUERY_KEYWORDS, SELECTION_IDS, SELECTION_WAS, SummaryField,
};
use rusqlite::types::Value;
use rusqlite::{Connection, OptionalExtension, Row, Transaction, params, params_from_iter};

use crate::api::ApiFailure;
use crate::items::grid::id_from;
use crate::items::selection::{Changed, Edited, OWN_VALUE, Resolved};
use crate::items::{self, Actor};
use crate::names::{Invalid as InvalidName, fold, valid_name};
use crate::search::compile::bind;

/// The longest key of a field, in characters.
pub const MAX_KEY_CHARS: usize = 64;

/// The longest absolute URL, in characters.
pub const MAX_URL_CHARS: usize = 2048;

/// The longest title, artist or album, in characters.
pub const MAX_LINE_CHARS: usize = 1000;

/// The longest description, source or value of a text field, in characters.
pub const MAX_TEXT_CHARS: usize = 10_000;

/// Why a change to fields was refused, or failed.
#[derive(Debug)]
pub enum Error {
    /// No such field.
    NotFound,
    /// No such item, or one the caller does not see.
    NoSuchItem,
    /// The change is not valid, as the message says.
    Invalid(String),
    /// Another field has the key or name, or the field has another choice of the name,
    /// ignoring case.
    NameTaken,
    /// The type cannot change, or the choice cannot be removed, while items use it.
    InUse,
    Database(rusqlite::Error),
}

impl From<InvalidName> for Error {
    fn from(invalid: InvalidName) -> Self {
        Error::Invalid(invalid.0)
    }
}

impl From<rusqlite::Error> for Error {
    fn from(error: rusqlite::Error) -> Self {
        Error::Database(error)
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::NotFound => f.write_str("no such field"),
            Error::NoSuchItem => f.write_str("no such item"),
            Error::Invalid(why) => f.write_str(why),
            Error::NameTaken => f.write_str("another field or choice has that key or name"),
            Error::InUse => {
                f.write_str("items have values for the field, or use the choice, as it is")
            }
            Error::Database(error) => error.fmt(f),
        }
    }
}

impl std::error::Error for Error {}

impl From<Error> for ApiFailure {
    fn from(error: Error) -> Self {
        match error {
            Error::NotFound | Error::NoSuchItem => {
                ApiFailure::new(ErrorCode::NotFound, error.to_string())
            }
            Error::Invalid(_) => ApiFailure::new(ErrorCode::InvalidRequest, error.to_string()),
            Error::NameTaken => ApiFailure::new(ErrorCode::NameTaken, error.to_string()),
            Error::InUse => ApiFailure::new(ErrorCode::InUse, error.to_string()),
            Error::Database(error) => error.into(),
        }
    }
}

/// A key as it is kept: one the query language can write, at most [`MAX_KEY_CHARS`]
/// characters, without control characters, and neither a built-in key, a query keyword nor
/// a sort word (`random`, `trashed`) once folded.
pub fn valid_key(text: &str) -> Result<String, Error> {
    let cleaned = crate::names::clean(text);
    let text = cleaned.as_str();
    if !hoard_query::is_valid_key(text) {
        return Err(Error::Invalid(
            "a key cannot be empty, start with `-`, or hold spaces, parentheses, quotes or colons"
                .into(),
        ));
    }
    if text.chars().count() > MAX_KEY_CHARS {
        return Err(Error::Invalid(format!(
            "a key is at most {MAX_KEY_CHARS} characters"
        )));
    }
    if text.chars().any(char::is_control) {
        return Err(Error::Invalid(
            "a key cannot hold control characters".into(),
        ));
    }
    let folded = fold(text);
    if BUILT_IN_KEYS.contains(&folded.as_str()) || QUERY_KEYWORDS.contains(&folded.as_str()) {
        return Err(Error::Invalid(format!(
            "`{text}` is a built-in key or a query keyword"
        )));
    }
    if SORT_WORDS.contains(&folded.as_str()) {
        return Err(Error::Invalid(format!("`{text}` is a sort word")));
    }
    Ok(text.to_owned())
}

/// Whole-word sorts a key would clash with: `random:<seed>` and `trashed:asc`.
const SORT_WORDS: &[&str] = &["random", "trashed"];

/// Whether `text` is an absolute URL by the rule of docs/design/data-model.md: a scheme (an
/// ASCII letter, then letters, digits, `+`, `-` or `.`), a `:`, and at least one more
/// character, with no whitespace or control characters, at most [`MAX_URL_CHARS`] long.
pub fn is_absolute_url(text: &str) -> bool {
    if text.chars().count() > MAX_URL_CHARS
        || text.chars().any(|c| c.is_whitespace() || c.is_control())
    {
        return false;
    }
    let Some((scheme, rest)) = text.split_once(':') else {
        return false;
    };
    let mut chars = scheme.chars();
    chars.next().is_some_and(|c| c.is_ascii_alphabetic())
        && chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'))
        && !rest.is_empty()
}

fn type_column(kind: FieldType) -> Result<&'static str, Error> {
    match kind {
        FieldType::Text => Ok("text"),
        FieldType::Number => Ok("number"),
        FieldType::Date => Ok("date"),
        FieldType::Url => Ok("url"),
        FieldType::Choice => Ok("choice"),
        FieldType::YesNo => Ok("yes_no"),
        FieldType::Unknown => Err(Error::Invalid("no such field type".into())),
    }
}

fn type_from_column(kind: &str) -> FieldType {
    match kind {
        "text" => FieldType::Text,
        "number" => FieldType::Number,
        "date" => FieldType::Date,
        "url" => FieldType::Url,
        "choice" => FieldType::Choice,
        "yes_no" => FieldType::YesNo,
        // The column's CHECK allows only the six above.
        _ => FieldType::Unknown,
    }
}

/// The fields whose rows `clause` (the text after `WHERE`, binding `?1`) selects, by name
/// folded, with their choices in order.
fn load(connection: &Connection, clause: &str, parameter: Value) -> rusqlite::Result<Vec<Field>> {
    let mut fields: Vec<Field> = connection
        .prepare(&format!(
            "SELECT id, key, name, type FROM fields WHERE {clause} ORDER BY name_folded"
        ))?
        .query_map([&parameter], |row| {
            Ok(Field {
                id: FieldId(row.get(0)?),
                key: row.get(1)?,
                name: row.get(2)?,
                r#type: type_from_column(&row.get::<_, String>(3)?),
                choices: Vec::new(),
            })
        })?
        .collect::<Result<_, _>>()?;
    let mut choices: HashMap<i64, Vec<Choice>> = HashMap::new();
    let mut statement = connection.prepare(&format!(
        "SELECT field_id, id, name FROM field_choices \
         WHERE field_id IN (SELECT id FROM fields WHERE {clause}) \
         ORDER BY field_id, position, id"
    ))?;
    for row in statement.query_map([&parameter], |row| {
        Ok((
            row.get::<_, i64>(0)?,
            Choice {
                id: ChoiceId(row.get(1)?),
                name: row.get(2)?,
            },
        ))
    })? {
        let (field, choice) = row?;
        choices.entry(field).or_default().push(choice);
    }
    for field in &mut fields {
        field.choices = choices.remove(&field.id.0).unwrap_or_default();
    }
    Ok(fields)
}

/// Every field, by name folded.
pub fn list(connection: &Connection) -> rusqlite::Result<Vec<Field>> {
    load(connection, "?1 = 1", Value::Integer(1))
}

/// The field with this ID.
pub fn find(connection: &Connection, id: FieldId) -> rusqlite::Result<Option<Field>> {
    Ok(load(connection, "id = ?1", Value::Integer(id.0))?
        .into_iter()
        .next())
}

/// The field with this key, compared by fold: for the edits of items, and for the search.
pub fn by_key(connection: &Connection, key: &str) -> rusqlite::Result<Option<Field>> {
    Ok(load(connection, "key_folded = ?1", Value::Text(fold(key)))?
        .into_iter()
        .next())
}

/// The fields with these keys, compared by fold, and only their choices, by the folded
/// key: for an edit of an item, which names a few of the library's fields.
fn by_keys(
    connection: &Connection,
    keys: &BTreeSet<String>,
) -> rusqlite::Result<HashMap<String, Field>> {
    let keys = serde_json::to_string(keys).expect("strings serialize");
    Ok(load(
        connection,
        "key_folded IN (SELECT value FROM json_each(?1))",
        Value::Text(keys),
    )?
    .into_iter()
    .map(|field| (fold(&field.key), field))
    .collect())
}

/// Refuses `folded` when a field other than `except` has it in `column`.
fn refuse_taken(
    connection: &Connection,
    column: &str,
    folded: &str,
    except: Option<FieldId>,
) -> Result<(), Error> {
    let holder: Option<i64> = connection
        .query_row(
            &format!("SELECT id FROM fields WHERE {column} = ?1"),
            [folded],
            |row| row.get(0),
        )
        .optional()?;
    match holder {
        Some(holder) if Some(holder) != except.map(|field| field.0) => Err(Error::NameTaken),
        _ => Ok(()),
    }
}

/// Refuses names that are the same ignoring case.
fn refuse_repeats<'a>(names: impl Iterator<Item = &'a str>) -> Result<(), Error> {
    let mut seen = HashSet::new();
    for name in names {
        if !seen.insert(fold(name)) {
            return Err(Error::NameTaken);
        }
    }
    Ok(())
}

/// Defines a field.
pub fn define(tx: &Transaction<'_>, new: &NewField, now: i64) -> Result<FieldId, Error> {
    let name = valid_name(&new.name)?;
    let key = valid_key(&new.key)?;
    let column = type_column(new.r#type)?;
    let choices = new
        .choices
        .iter()
        .map(|choice| valid_name(choice))
        .collect::<Result<Vec<_>, _>>()?;
    match (new.r#type, choices.is_empty()) {
        (FieldType::Choice, true) => {
            return Err(Error::Invalid(
                "a single-choice field needs at least one choice".into(),
            ));
        }
        (FieldType::Choice, false) => {}
        (_, true) => {}
        (_, false) => {
            return Err(Error::Invalid(
                "only a single-choice field has choices".into(),
            ));
        }
    }
    refuse_repeats(choices.iter().map(String::as_str))?;
    refuse_taken(tx, "name_folded", &fold(&name), None)?;
    refuse_taken(tx, "key_folded", &fold(&key), None)?;
    tx.execute(
        "INSERT INTO fields (key, key_folded, name, name_folded, type, created_at) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![key, fold(&key), name, fold(&name), column, now],
    )?;
    let id = FieldId(tx.last_insert_rowid());
    for (position, choice) in choices.iter().enumerate() {
        insert_choice(tx, id, choice, position as i64)?;
    }
    Ok(id)
}

fn insert_choice(
    tx: &Transaction<'_>,
    field: FieldId,
    name: &str,
    position: i64,
) -> rusqlite::Result<()> {
    tx.execute(
        "INSERT INTO field_choices (field_id, name, folded, position) VALUES (?1, ?2, ?3, ?4)",
        params![field.0, name, fold(name), position],
    )?;
    Ok(())
}

/// Whether any item has a value for the field.
fn has_values(connection: &Connection, field: FieldId) -> rusqlite::Result<bool> {
    connection.query_row(
        "SELECT EXISTS (SELECT 1 FROM item_fields WHERE field_id = ?1)",
        [field.0],
        |row| row.get(0),
    )
}

/// Changes a field: choices are removed, renamed, then added, then the name, the key and
/// the type change. The caller's transaction makes it all or none.
pub fn change(tx: &Transaction<'_>, id: FieldId, change: &FieldChange) -> Result<bool, Error> {
    let field = find(tx, id)?.ok_or(Error::NotFound)?;
    // Smart collections' queries follow a changed key and renamed choices.
    let renames = change.key.is_some() || !change.rename_choices.is_empty();
    let named = if renames {
        crate::search::names::named(tx)?
    } else {
        Vec::new()
    };

    // The field's choices as they will be, checked before anything is written.
    let mut choices = field.choices.clone();
    let mut removed = Vec::new();
    for choice in &change.remove_choices {
        if removed.contains(choice) {
            continue;
        }
        let at = choices
            .iter()
            .position(|have| have.id == *choice)
            .ok_or_else(|| Error::Invalid(format!("the field has no choice {}", choice.0)))?;
        choices.remove(at);
        removed.push(*choice);
    }
    let mut renamed = BTreeSet::new();
    for rename in &change.rename_choices {
        let name = valid_name(&rename.name)?;
        if !renamed.insert(rename.id) {
            return Err(Error::Invalid("a choice is renamed twice".into()));
        }
        choices
            .iter_mut()
            .find(|have| have.id == rename.id)
            .ok_or_else(|| Error::Invalid(format!("the field has no choice {}", rename.id.0)))?
            .name = name;
    }
    let added = change
        .add_choices
        .iter()
        .map(|choice| valid_name(choice))
        .collect::<Result<Vec<_>, _>>()?;
    refuse_repeats(
        choices
            .iter()
            .map(|choice| choice.name.as_str())
            .chain(added.iter().map(String::as_str)),
    )?;

    let new_type = match change.r#type {
        Some(kind) => {
            type_column(kind)?;
            kind
        }
        None => field.r#type,
    };
    if new_type != field.r#type && has_values(tx, id)? {
        return Err(Error::InUse);
    }
    if new_type != FieldType::Choice && !added.is_empty() {
        return Err(Error::Invalid(
            "only a single-choice field has choices".into(),
        ));
    }
    if new_type == FieldType::Choice && choices.len() + added.len() == 0 {
        return Err(Error::Invalid(
            "a single-choice field needs at least one choice".into(),
        ));
    }
    let name = change.name.as_deref().map(valid_name).transpose()?;
    let key = change.key.as_deref().map(valid_key).transpose()?;
    if let Some(name) = &name {
        refuse_taken(tx, "name_folded", &fold(name), Some(id))?;
    }
    if let Some(key) = &key {
        refuse_taken(tx, "key_folded", &fold(key), Some(id))?;
    }

    for choice in &removed {
        let used: bool = tx.query_row(
            "SELECT EXISTS (SELECT 1 FROM item_fields WHERE choice_id = ?1)",
            [choice.0],
            |row| row.get(0),
        )?;
        if used {
            return Err(Error::InUse);
        }
        tx.execute("DELETE FROM field_choices WHERE id = ?1", [choice.0])?;
    }
    // Two renames may swap names, which the unique fold would refuse one at a time: park
    // them on a fold no name has (names hold no control characters) first.
    for choice in &renamed {
        tx.execute(
            "UPDATE field_choices SET folded = ?2 WHERE id = ?1",
            params![choice.0, format!("\0{}", choice.0)],
        )?;
    }
    for choice in choices.iter().filter(|choice| renamed.contains(&choice.id)) {
        tx.execute(
            "UPDATE field_choices SET name = ?2, folded = ?3 WHERE id = ?1",
            params![choice.id.0, choice.name, fold(&choice.name)],
        )?;
    }
    let next: i64 = tx.query_row(
        "SELECT coalesce(max(position), -1) + 1 FROM field_choices WHERE field_id = ?1",
        [id.0],
        |row| row.get(0),
    )?;
    for (offset, choice) in added.iter().enumerate() {
        insert_choice(tx, id, choice, next + offset as i64)?;
    }
    if new_type != FieldType::Choice {
        tx.execute("DELETE FROM field_choices WHERE field_id = ?1", [id.0])?;
    }
    if let Some(name) = name {
        tx.execute(
            "UPDATE fields SET name = ?2, name_folded = ?3 WHERE id = ?1",
            params![id.0, name, fold(&name)],
        )?;
    }
    if let Some(key) = key {
        tx.execute(
            "UPDATE fields SET key = ?2, key_folded = ?3 WHERE id = ?1",
            params![id.0, key, fold(&key)],
        )?;
        crate::collections::rename_sort_key(tx, &fold(&field.key), &key)?;
    }
    if new_type != field.r#type {
        tx.execute(
            "UPDATE fields SET type = ?2 WHERE id = ?1",
            params![id.0, type_column(new_type)?],
        )?;
    }
    Ok(crate::search::names::follow(tx, named)?)
}

/// Deletes a field and every item's value for it. The values go first, so that the
/// restriction on a choice in use never meets the cascade from the field.
pub fn delete(tx: &Transaction<'_>, id: FieldId) -> Result<(), Error> {
    if find(tx, id)?.is_none() {
        return Err(Error::NotFound);
    }
    tx.execute("DELETE FROM item_fields WHERE field_id = ?1", [id.0])?;
    tx.execute("DELETE FROM fields WHERE id = ?1", [id.0])?;
    Ok(())
}

/// What an item holds for a custom field: the column of its type.
#[derive(Clone, Debug, PartialEq)]
enum Stored {
    Text(String),
    Number(f64),
    /// A date's milliseconds, or yes/no as 0 or 1.
    Integer(i64),
    Choice(i64),
}

/// The item's custom values, ordered by the field's name folded.
pub fn of_item(connection: &Connection, item: ItemId) -> rusqlite::Result<Vec<ItemField>> {
    connection
        .prepare_cached(
            "SELECT fields.key, fields.type, item_fields.text_value, item_fields.number_value, \
                    item_fields.integer_value, field_choices.name \
             FROM item_fields JOIN fields ON fields.id = item_fields.field_id \
             LEFT JOIN field_choices ON field_choices.id = item_fields.choice_id \
             WHERE item_fields.item_id = ?1 ORDER BY fields.name_folded",
        )?
        .query_map([item.as_bytes().as_slice()], |row| {
            let kind = type_from_column(&row.get::<_, String>(1)?);
            let value = match kind {
                FieldType::Number => FieldValue::Number(row.get(3)?),
                FieldType::Date => FieldValue::Integer(row.get(4)?),
                FieldType::YesNo => FieldValue::Bool(row.get::<_, i64>(4)? != 0),
                FieldType::Choice => FieldValue::Text(row.get(5)?),
                _ => FieldValue::Text(row.get(2)?),
            };
            Ok(ItemField {
                key: row.get(0)?,
                value,
            })
        })?
        .collect()
}

/// What a key names in an edit.
enum Target {
    /// An editable built-in field, by its key.
    BuiltIn(&'static str),
    Custom(Field),
}

fn resolve(named: &mut HashMap<String, Field>, key: &str) -> Result<Target, Error> {
    let folded = fold(key);
    if let Some(built_in) = BUILT_IN_KEYS.iter().find(|built_in| **built_in == folded) {
        return if EDITABLE_KEYS.contains(built_in) {
            Ok(Target::BuiltIn(built_in))
        } else {
            Err(Error::Invalid(format!("`{built_in}` cannot be edited")))
        };
    }
    named
        .remove(&folded)
        .map(Target::Custom)
        .ok_or_else(|| Error::Invalid(format!("no field has the key `{key}`")))
}

/// The dates there can be, in milliseconds since the Unix epoch: from
/// 0001-01-02T00:00:00.000Z to 9999-12-30T23:59:59.999Z, a day inside each end of the
/// years 1 to 9999 so that the day exists in every time zone (decision 0189).
pub(crate) const DATES: RangeInclusive<i64> = -62_135_510_400_000..=253_402_214_399_999;

/// What a date outside [`DATES`] is refused with.
const WANTS_A_DATE: &str = "a date from 0001-01-02 to 9999-12-30, in milliseconds";

fn wrong_type(key: &str, wants: &str) -> Error {
    Error::Invalid(format!("the value of `{key}` must be {wants}"))
}

/// Refuses a value of `key` of more than `max` characters.
fn bounded(key: &str, text: &str, max: usize) -> Result<(), Error> {
    if text.chars().count() > max {
        return Err(Error::Invalid(format!(
            "the value of `{key}` is at most {max} characters"
        )));
    }
    Ok(())
}

/// The value to put in the column of a built-in key; null clears.
fn built_in_value(key: &str, value: &FieldValue) -> Result<Value, Error> {
    match (key, value) {
        ("title" | "description" | "artist" | "album" | "source", FieldValue::Text(text)) => {
            if text.trim().is_empty() {
                return Ok(Value::Null);
            }
            let max = match key {
                "description" | "source" => MAX_TEXT_CHARS,
                _ => MAX_LINE_CHARS,
            };
            bounded(key, text, max)?;
            Ok(Value::Text(text.clone()))
        }
        ("title" | "description" | "artist" | "album" | "source", _) => {
            Err(wrong_type(key, "a string"))
        }
        ("rating", FieldValue::Integer(rating)) if (1..=5).contains(rating) => {
            Ok(Value::Integer(*rating))
        }
        ("rating", _) => Err(wrong_type(key, "an integer from 1 to 5")),
        ("date", FieldValue::Integer(at)) if DATES.contains(at) => Ok(Value::Integer(*at)),
        ("date", FieldValue::Integer(_)) => Err(wrong_type(key, WANTS_A_DATE)),
        ("date", _) => Err(wrong_type(key, "an integer of milliseconds")),
        _ => unreachable!("only editable built-in keys are resolved"),
    }
}

/// The column of `items` a built-in key edits.
fn built_in_column(key: &str) -> &'static str {
    match key {
        "source" => "source",
        "date" => "content_at",
        "title" => "title",
        "description" => "description",
        "artist" => "artist",
        "album" => "album",
        _ => "rating",
    }
}

/// The value to store for `value` in `field`; `None` is an empty value.
fn custom_value(
    connection: &Connection,
    field: &Field,
    value: &FieldValue,
) -> Result<Option<Stored>, Error> {
    let key = &field.key;
    match (field.r#type, value) {
        (FieldType::Text, FieldValue::Text(text)) => {
            if text.trim().is_empty() {
                return Ok(None);
            }
            bounded(key, text, MAX_TEXT_CHARS)?;
            Ok(Some(Stored::Text(text.clone())))
        }
        (FieldType::Text, _) => Err(wrong_type(key, "a string")),
        (FieldType::Url, FieldValue::Text(text)) if is_absolute_url(text) => {
            Ok(Some(Stored::Text(text.clone())))
        }
        (FieldType::Url, _) => Err(wrong_type(key, "an absolute URL")),
        // A number is stored as a decimal, which holds an integer exactly up to 2^53.
        (FieldType::Number, FieldValue::Integer(number)) if number.unsigned_abs() <= 1 << 53 => {
            Ok(Some(Stored::Number(*number as f64)))
        }
        (FieldType::Number, FieldValue::Number(number)) if number.is_finite() => {
            Ok(Some(Stored::Number(*number)))
        }
        (FieldType::Number, _) => Err(wrong_type(key, "a number")),
        (FieldType::Date, FieldValue::Integer(at)) if DATES.contains(at) => {
            Ok(Some(Stored::Integer(*at)))
        }
        (FieldType::Date, FieldValue::Integer(_)) => Err(wrong_type(key, WANTS_A_DATE)),
        (FieldType::Date, _) => Err(wrong_type(key, "an integer of milliseconds")),
        (FieldType::YesNo, FieldValue::Bool(yes)) => Ok(Some(Stored::Integer(i64::from(*yes)))),
        (FieldType::YesNo, _) => Err(wrong_type(key, "true or false")),
        (FieldType::Choice, FieldValue::Text(name)) => connection
            .query_row(
                "SELECT id FROM field_choices WHERE field_id = ?1 AND folded = ?2",
                params![field.id.0, fold(name)],
                |row| row.get(0),
            )
            .optional()?
            .map(|id| Some(Stored::Choice(id)))
            .ok_or_else(|| {
                Error::Invalid(format!("`{name}` is not one of the choices of `{key}`"))
            }),
        (FieldType::Choice, _) => Err(wrong_type(key, "the name of a choice")),
        (FieldType::Unknown, _) => Err(Error::Invalid("no such field type".into())),
    }
}

/// Sets a built-in field's column; answers whether it differed.
fn write_built_in(
    tx: &Transaction<'_>,
    item: ItemId,
    column: &str,
    value: Value,
) -> rusqlite::Result<bool> {
    let before: Value = tx.query_row(
        &format!("SELECT {column} FROM items WHERE id = ?1"),
        [item.as_bytes().as_slice()],
        |row| row.get(0),
    )?;
    if before == value {
        return Ok(false);
    }
    tx.execute(
        &format!("UPDATE items SET {column} = ?2 WHERE id = ?1"),
        params![item.as_bytes().as_slice(), value],
    )?;
    Ok(true)
}

/// Sets, or with `None` empties, an item's custom value; answers whether it differed.
fn write_custom(
    tx: &Transaction<'_>,
    item: ItemId,
    field: FieldId,
    value: Option<Stored>,
) -> rusqlite::Result<bool> {
    let key = item.as_bytes().as_slice();
    let before = tx
        .query_row(
            "SELECT text_value, number_value, integer_value, choice_id FROM item_fields \
             WHERE item_id = ?1 AND field_id = ?2",
            params![key, field.0],
            |row| {
                Ok(
                    match (
                        row.get::<_, Option<String>>(0)?,
                        row.get::<_, Option<f64>>(1)?,
                        row.get::<_, Option<i64>>(2)?,
                        row.get::<_, Option<i64>>(3)?,
                    ) {
                        (Some(text), ..) => Stored::Text(text),
                        (_, Some(number), ..) => Stored::Number(number),
                        (_, _, Some(integer), _) => Stored::Integer(integer),
                        (.., Some(choice)) => Stored::Choice(choice),
                        _ => unreachable!("the table's CHECK holds exactly one"),
                    },
                )
            },
        )
        .optional()?;
    if before == value {
        return Ok(false);
    }
    let Some(value) = value else {
        tx.execute(
            "DELETE FROM item_fields WHERE item_id = ?1 AND field_id = ?2",
            params![key, field.0],
        )?;
        return Ok(true);
    };
    let (mut text, mut number, mut integer, mut choice) = (None, None, None, None);
    match value {
        Stored::Text(value) => text = Some(value),
        Stored::Number(value) => number = Some(value),
        Stored::Integer(value) => integer = Some(value),
        Stored::Choice(value) => choice = Some(value),
    }
    tx.execute(
        "INSERT INTO item_fields (item_id, field_id, text_value, number_value, integer_value, \
                                  choice_id) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6) \
         ON CONFLICT (item_id, field_id) DO UPDATE SET text_value = excluded.text_value, \
             number_value = excluded.number_value, integer_value = excluded.integer_value, \
             choice_id = excluded.choice_id",
        params![key, field.0, text, number, integer, choice],
    )?;
    Ok(true)
}

/// Applies `clear`, then `set`, to the item's fields, built-in and custom; answers whether
/// anything changed. When it did, the item's changed date and changed by are set.
///
/// The item must be one `actor` sees, and a trashed one only when `may_triage`. The
/// caller's transaction makes it all or none.
pub fn change_item(
    tx: &Transaction<'_>,
    item: ItemId,
    change: &ItemFieldsChange,
    actor: Actor,
    may_triage: bool,
) -> Result<bool, Error> {
    items::state(tx, item, actor)?
        .filter(|state| state.trashed_at.is_none() || may_triage)
        .ok_or(Error::NoSuchItem)?;

    let edits = change.clear.iter().map(|key| (key, None)).chain(
        change
            .set
            .iter()
            .map(|field| (&field.key, Some(&field.value))),
    );
    let edits = edits.collect::<Vec<_>>();
    let mut seen = HashSet::new();
    for (key, _) in &edits {
        if !seen.insert(fold(key)) {
            return Err(Error::Invalid(format!("the key `{key}` is given twice")));
        }
    }
    // Only the fields the edit names are read.
    let custom = seen
        .into_iter()
        .filter(|folded| !BUILT_IN_KEYS.contains(&folded.as_str()))
        .collect::<BTreeSet<_>>();
    let mut named = by_keys(tx, &custom)?;
    let mut changed = false;
    for (key, value) in edits {
        changed |= match resolve(&mut named, key)? {
            Target::BuiltIn(built_in) => {
                let value = match value {
                    Some(value) => built_in_value(built_in, value)?,
                    None => Value::Null,
                };
                write_built_in(tx, item, built_in_column(built_in), value)?
            }
            Target::Custom(field) => {
                let value = value
                    .map(|value| custom_value(tx, &field, value))
                    .transpose()?
                    .flatten();
                write_custom(tx, item, field.id, value)?
            }
        };
    }
    if changed {
        tx.execute(
            "UPDATE items SET changed_at = ?2, changed_by = ?3 WHERE id = ?1",
            params![
                item.as_bytes().as_slice(),
                crate::accounts::now(),
                actor.user
            ],
        )?;
    }
    Ok(changed)
}

/// The built-in fields an edit over a selection takes, in the order a summary answers
/// them: those that are edited by hand but the title and the description
/// (docs/decisions/0123-title-and-description-are-not-edited-over-a-selection.md).
const OVER_SELECTION: [&str; 5] = ["rating", "artist", "album", "source", "date"];

/// The field `key` names in an edit over a selection.
fn over_selection(connection: &Connection, key: &str) -> Result<Target, Error> {
    let mut named = by_keys(connection, &BTreeSet::from([fold(key)]))?;
    match resolve(&mut named, key)? {
        Target::BuiltIn(built_in) if !OVER_SELECTION.contains(&built_in) => Err(Error::Invalid(
            format!("`{built_in}` is not edited over a selection"),
        )),
        target => Ok(target),
    }
}

/// The column of `item_fields` a type's values are in.
fn value_column(kind: FieldType) -> &'static str {
    match kind {
        FieldType::Number => "number_value",
        FieldType::Date | FieldType::YesNo => "integer_value",
        FieldType::Choice => "choice_id",
        _ => "text_value",
    }
}

impl Target {
    /// SQL of what the row of `items` holds for the field, null for no value.
    fn held(&self) -> String {
        match self {
            Target::BuiltIn(key) => format!("items.{}", built_in_column(key)),
            Target::Custom(field) => format!(
                "(SELECT {} FROM item_fields \
                 WHERE item_fields.item_id = items.id AND item_fields.field_id = {})",
                value_column(field.r#type),
                field.id.0
            ),
        }
    }

    /// `value` as it is stored, null for none, checked as an edit of one item checks it.
    fn stored(&self, connection: &Connection, value: Option<&FieldValue>) -> Result<Value, Error> {
        let Some(value) = value else {
            return Ok(Value::Null);
        };
        match self {
            Target::BuiltIn(key) => built_in_value(key, value),
            Target::Custom(field) => Ok(match custom_value(connection, field, value)? {
                None => Value::Null,
                Some(Stored::Text(text)) => Value::Text(text),
                Some(Stored::Number(number)) => Value::Real(number),
                Some(Stored::Integer(integer) | Stored::Choice(integer)) => Value::Integer(integer),
            }),
        }
    }

    /// [`Target::stored`] of a value that was held. An album may be longer than one given
    /// today: migration `0020-item-album` made some of custom text values.
    fn stored_again(
        &self,
        connection: &Connection,
        value: Option<&FieldValue>,
    ) -> Result<Value, Error> {
        match (self, value) {
            (Target::BuiltIn(key @ "album"), Some(FieldValue::Text(text)))
                if text.chars().count() > MAX_LINE_CHARS && !text.trim().is_empty() =>
            {
                bounded(key, text, MAX_TEXT_CHARS)?;
                Ok(Value::Text(text.clone()))
            }
            _ => self.stored(connection, value),
        }
    }

    /// A stored value as [`of_item`] answers it.
    fn shown(&self, stored: Value) -> Option<FieldValue> {
        match (self, stored) {
            (Target::Custom(field), Value::Integer(choice))
                if field.r#type == FieldType::Choice =>
            {
                // The foreign key holds every choice in use.
                let choice = field.choices.iter().find(|have| have.id.0 == choice)?;
                Some(FieldValue::Text(choice.name.clone()))
            }
            (Target::Custom(field), Value::Integer(yes)) if field.r#type == FieldType::YesNo => {
                Some(FieldValue::Bool(yes != 0))
            }
            (_, Value::Integer(integer)) => Some(FieldValue::Integer(integer)),
            (_, Value::Real(number)) => Some(FieldValue::Number(number)),
            (_, Value::Text(text)) => Some(FieldValue::Text(text)),
            (_, Value::Null | Value::Blob(_)) => None,
        }
    }
}

/// Sets the field, or clears it, on every item of the selection whose value is another.
/// Answers what that changed, and the values it replaced unless they cannot be sent back.
pub fn set_over(
    tx: &Transaction<'_>,
    selection: Resolved,
    edit: &FieldEdit,
    actor: Actor,
) -> Result<(Changed, Option<Vec<FieldWas>>), Error> {
    set_over_within(tx, selection, edit, actor, SELECTION_IDS, SELECTION_WAS)
}

/// [`set_over`], its answer naming at most `limit` items and its replaced values taking at
/// most `weight` bytes as JSON.
fn set_over_within(
    tx: &Transaction<'_>,
    selection: Resolved,
    edit: &FieldEdit,
    actor: Actor,
    limit: usize,
    weight: usize,
) -> Result<(Changed, Option<Vec<FieldWas>>), Error> {
    let target = over_selection(tx, &edit.key)?;
    let value = target.stored(tx, edit.value.as_ref())?;
    let edited = Edited::of(tx, selection, actor, limit, |parameters| {
        let value = bind(parameters, value.clone());
        format!("{} IS NOT {value}", target.held())
    })?;
    let was = if edited.count > limit {
        None
    } else {
        replaced(tx, &target, weight)?
    };
    let changed = write_over(tx, &target, edited, Some(value))?;
    Ok((changed, was))
}

/// Puts back the values a [`set_over`] answered, on every item named that `actor` sees and
/// that holds another, trashed ones only when `may_triage`.
pub fn restore_over(
    tx: &Transaction<'_>,
    restore: &FieldRestore,
    actor: Actor,
    may_triage: bool,
) -> Result<Changed, Error> {
    let mut items = HashSet::new();
    for item in restore.was.iter().flat_map(|was| &was.items) {
        if !items.insert(item) {
            return Err(Error::Invalid(format!("the item {item} is named twice")));
        }
        if items.len() > SELECTION_IDS {
            return Err(Error::Invalid(format!(
                "was names at most {SELECTION_IDS} items"
            )));
        }
    }
    let target = over_selection(tx, &restore.key)?;
    let named = restore
        .was
        .iter()
        .map(|was| {
            let value = target.stored_again(tx, was.value.as_ref())?;
            Ok((value, was.items.as_slice()))
        })
        .collect::<Result<Vec<_>, Error>>()?;
    let edited = Edited::named(tx, &named, actor, may_triage, &target.held())?;
    Ok(write_over(tx, &target, edited, None)?)
}

/// What the edited items hold for the field, one entry for each value; `None` when that
/// takes more than `weight` bytes as JSON.
fn replaced(
    tx: &Transaction<'_>,
    target: &Target,
    weight: usize,
) -> rusqlite::Result<Option<Vec<FieldWas>>> {
    // What an entry and an ID take beside the value and the ID itself, commas included.
    const ENTRY: usize = r#"{"value":,"items":[]},"#.len();
    const ID: usize = r#""00000000-0000-7000-8000-000000000000","#.len();
    let mut was: Vec<FieldWas> = Vec::new();
    // Where in `was` a value is, by its JSON.
    let mut entries: HashMap<String, usize> = HashMap::new();
    let mut taken = "[]".len();
    let mut statement = tx.prepare(&format!(
        "SELECT items.id, {} FROM temp.edited CROSS JOIN items ON items.id = edited.id",
        target.held()
    ))?;
    let mut rows = statement.query([])?;
    while let Some(row) = rows.next()? {
        let value = target.shown(row.get(1)?);
        let written = serde_json::to_string(&value).expect("a value is written as JSON");
        let next = was.len();
        taken += ID;
        let entry = *entries.entry(written).or_insert_with_key(|written| {
            taken += ENTRY + written.len();
            was.push(FieldWas {
                value,
                items: Vec::new(),
            });
            next
        });
        if taken > weight {
            return Ok(None);
        }
        was[entry].items.push(id_from(row, 0)?);
    }
    Ok(Some(was))
}

/// Writes the field of the edited items, `value` on every one or its own in
/// `edited.value` on each, and ends the edit.
fn write_over(
    tx: &Transaction<'_>,
    target: &Target,
    edited: Edited<'_>,
    value: Option<Value>,
) -> rusqlite::Result<Changed> {
    let new = |parameters: &mut Vec<Value>, own: &str| match value {
        Some(value) => bind(parameters, value),
        None => own.to_owned(),
    };
    let field = match target {
        Target::BuiltIn(key) => {
            let column = built_in_column(key);
            return edited
                .changed(|parameters| format!("{column} = {}, ", new(parameters, OWN_VALUE)));
        }
        Target::Custom(field) => field,
    };
    let mut parameters = vec![field.id.0.into()];
    let new = new(&mut parameters, "edited.value");
    let column = value_column(field.r#type);
    tx.execute(
        &format!(
            "DELETE FROM item_fields WHERE field_id = ?1 \
             AND item_id IN (SELECT id FROM temp.edited WHERE {new} IS NULL)"
        ),
        params_from_iter(&parameters),
    )?;
    // Replaced, not updated: an update has the full-text row written twice by its trigger
    // (migration `0020-item-album`), and a row that is replaced fires the insert's alone,
    // which writes it once, from every value the item has by then.
    tx.execute(
        &format!(
            "INSERT OR REPLACE INTO item_fields (item_id, field_id, {column}) \
             SELECT id, ?1, {new} FROM temp.edited WHERE {new} IS NOT NULL"
        ),
        params_from_iter(&parameters),
    )?;
    edited.changed(|_| String::new())
}

/// What [`built_in_summary`] reads of a selection's rows of `items`: for each built-in
/// field of a summary, how many hold a value, the least and the greatest.
pub(crate) fn built_in_spreads() -> String {
    OVER_SELECTION
        .map(|key| {
            let column = built_in_column(key);
            format!("count(items.{column}), min(items.{column}), max(items.{column})")
        })
        .join(", ")
}

/// The built-in fields of a summary of `count` items, from the columns of `row` from
/// `first` on, which are [`built_in_spreads`].
pub(crate) fn built_in_summary(
    row: &Row<'_>,
    first: usize,
    count: i64,
) -> rusqlite::Result<Vec<SummaryField>> {
    OVER_SELECTION
        .into_iter()
        .enumerate()
        .map(|(index, key)| {
            let spread = Spread::from(row, first + 3 * index)?;
            Ok(spread.summary(key, &Target::BuiltIn(key), count))
        })
        .collect()
}

/// The custom fields of a summary of the `count` items of `selected`, a `WITH` clause that
/// makes the table of that name, binding `parameters`; in the order of [`list`].
pub(crate) fn custom_summary(
    connection: &Connection,
    selected: &str,
    parameters: &[Value],
    count: i64,
) -> rusqlite::Result<Vec<SummaryField>> {
    // A row has one value column set, so the others do not hide it.
    let value = "coalesce(text_value, number_value, integer_value, choice_id)";
    let mut spreads: HashMap<i64, Spread> = connection
        .prepare(&format!(
            "{selected} SELECT field_id, count(*), min({value}), max({value}) \
             FROM selected CROSS JOIN item_fields ON item_fields.item_id = selected.id \
             GROUP BY field_id"
        ))?
        .query_map(params_from_iter(parameters), |row| {
            Ok((row.get(0)?, Spread::from(row, 1)?))
        })?
        .collect::<Result<_, _>>()?;
    Ok(list(connection)?
        .into_iter()
        .map(|field| {
            let spread = spreads.remove(&field.id.0).unwrap_or_default();
            let key = field.key.clone();
            spread.summary(&key, &Target::Custom(field), count)
        })
        .collect())
}

/// How the values of one field lie over the items of a selection.
struct Spread {
    /// How many items have a value.
    held: i64,
    least: Value,
    greatest: Value,
}

impl Default for Spread {
    fn default() -> Self {
        Spread {
            held: 0,
            least: Value::Null,
            greatest: Value::Null,
        }
    }
}

impl Spread {
    fn from(row: &Row<'_>, first: usize) -> rusqlite::Result<Spread> {
        Ok(Spread {
            held: row.get(first)?,
            least: row.get(first + 1)?,
            greatest: row.get(first + 2)?,
        })
    }

    fn summary(self, key: &str, target: &Target, count: i64) -> SummaryField {
        let (held, value) = if self.held == 0 {
            (Held::None, None)
        } else if self.held == count && self.least == self.greatest {
            (Held::Same, target.shown(self.least))
        } else {
            (Held::Mixed, None)
        };
        SummaryField {
            key: key.to_owned(),
            held,
            value,
        }
    }
}

#[cfg(test)]
mod tests {
    use hoard_api::{ChoiceRename, ItemFieldSet, Kind};

    use super::*;
    use crate::accounts::new_database;
    use crate::blobs::{self, BlobId};
    use crate::items::{NewItem, NewVersion};

    const SEES: Actor = Actor {
        user: 1,
        sees_sensitive: true,
    };

    fn field(connection: &mut Connection, key: &str, kind: FieldType, choices: &[&str]) -> FieldId {
        let tx = connection.transaction().unwrap();
        let id = define(
            &tx,
            &NewField {
                key: key.into(),
                name: key.to_uppercase(),
                r#type: kind,
                choices: choices.iter().map(|choice| (*choice).to_owned()).collect(),
            },
            1,
        )
        .unwrap();
        tx.commit().unwrap();
        id
    }

    fn item(connection: &mut Connection, seed: u8) -> ItemId {
        let tx = connection.transaction().unwrap();
        let id = items::create(
            &tx,
            &NewItem {
                pages: vec![NewVersion {
                    blob: blobs::Stored {
                        id: BlobId::of(&[seed]),
                        size: 1,
                    },
                    file_name: None,
                    media_type: None,
                    kind: Kind::Image,
                }],
                attachments: vec![],
            },
            1,
        )
        .unwrap();
        items::make_ready(&tx, id).unwrap();
        tx.commit().unwrap();
        id
    }

    fn set(
        connection: &mut Connection,
        item: ItemId,
        key: &str,
        value: FieldValue,
    ) -> Result<bool, Error> {
        edit(
            connection,
            item,
            &ItemFieldsChange {
                set: vec![ItemFieldSet {
                    key: key.into(),
                    value,
                }],
                clear: vec![],
            },
        )
    }

    fn edit(
        connection: &mut Connection,
        item: ItemId,
        change: &ItemFieldsChange,
    ) -> Result<bool, Error> {
        let tx = connection.transaction().unwrap();
        let changed = change_item(&tx, item, change, SEES, true)?;
        tx.commit().unwrap();
        Ok(changed)
    }

    fn patch(connection: &mut Connection, id: FieldId, change: &FieldChange) -> Result<(), Error> {
        let tx = connection.transaction().unwrap();
        self::change(&tx, id, change)?;
        tx.commit().unwrap();
        Ok(())
    }

    fn text(value: &str) -> FieldValue {
        FieldValue::Text(value.into())
    }

    #[test]
    fn a_date_outside_the_years_1_to_9999_is_refused_and_each_edge_is_taken() {
        // 0001-01-02T00:00:00.000Z and 9999-12-30T23:59:59.999Z.
        const FIRST: i64 = -62_135_510_400_000;
        const LAST: i64 = 253_402_214_399_999;
        let mut connection = new_database();
        let item = item(&mut connection, 1);
        field(&mut connection, "taken", FieldType::Date, &[]);
        for key in ["date", "taken"] {
            for at in [FIRST, LAST] {
                set(&mut connection, item, key, FieldValue::Integer(at)).unwrap();
                // The built-in date is a column of the item, checked below.
                if key != "date" {
                    assert_eq!(
                        values(&connection, item),
                        [(key.to_owned(), FieldValue::Integer(at))]
                    );
                }
            }
            for at in [FIRST - 1, LAST + 1, i64::MIN, i64::MAX] {
                let refused = set(&mut connection, item, key, FieldValue::Integer(at));
                assert!(
                    matches!(&refused, Err(Error::Invalid(why)) if why.ends_with(
                        "a date from 0001-01-02 to 9999-12-30, in milliseconds"
                    )),
                    "{key} {at}: {refused:?}"
                );
            }
        }
        let stored: i64 = connection
            .query_row("SELECT content_at FROM items", [], |row| row.get(0))
            .unwrap();
        assert_eq!(stored, LAST);
    }

    fn values(connection: &Connection, item: ItemId) -> Vec<(String, FieldValue)> {
        of_item(connection, item)
            .unwrap()
            .into_iter()
            .map(|field| (field.key, field.value))
            .collect()
    }

    #[test]
    fn a_key_is_one_the_query_language_writes_and_not_a_built_in_key_or_keyword() {
        assert_eq!(valid_key("Mood").unwrap(), "Mood");
        assert_eq!(valid_key("Poke\u{301}mon\u{200b}").unwrap(), "Pok\u{e9}mon");
        assert!(valid_key("\u{200b}").is_err());
        assert!(valid_key(&"k".repeat(MAX_KEY_CHARS)).is_ok());
        for bad in [
            "",
            "-x",
            "a b",
            "a(b",
            "a\"b",
            "a:b",
            "a\u{0}b",
            &"k".repeat(MAX_KEY_CHARS + 1),
            "title",
            "TITLE",
            "Added_By",
            "pages",
            "is",
            "In",
            "TEXT",
            "random",
            "Random",
            "trashed",
            "TRASHED",
        ] {
            assert!(
                matches!(valid_key(bad), Err(Error::Invalid(_))),
                "{bad:?} was accepted"
            );
        }
        for built_in in BUILT_IN_KEYS.iter().chain(QUERY_KEYWORDS) {
            assert!(valid_key(built_in).is_err(), "{built_in}");
        }
    }

    #[test]
    fn an_edit_reads_only_the_fields_it_names_with_their_choices() {
        let mut connection = new_database();
        field(
            &mut connection,
            "Mood",
            FieldType::Choice,
            &["Happy", "Sad"],
        );
        field(&mut connection, "Other", FieldType::Choice, &["x"]);
        field(&mut connection, "Weight", FieldType::Number, &[]);
        let named = by_keys(&connection, &BTreeSet::from(["mood".to_owned()])).unwrap();
        assert_eq!(named.keys().collect::<Vec<_>>(), ["mood"]);
        assert_eq!(named["mood"].choices.len(), 2);
        let none = by_keys(&connection, &BTreeSet::new()).unwrap();
        assert!(none.is_empty());

        let id = item(&mut connection, 1);
        let tx = connection.transaction().unwrap();
        let changed = change_item(
            &tx,
            id,
            &ItemFieldsChange {
                set: vec![
                    ItemFieldSet {
                        key: "MOOD".into(),
                        value: text("sad"),
                    },
                    ItemFieldSet {
                        key: "title".into(),
                        value: text("t"),
                    },
                ],
                clear: vec!["weight".into()],
            },
            SEES,
            true,
        )
        .unwrap();
        tx.commit().unwrap();
        assert!(changed);
        assert_eq!(values(&connection, id), [("Mood".to_owned(), text("Sad"))]);
    }

    #[test]
    fn an_edit_naming_an_unknown_key_is_refused_while_other_fields_exist() {
        let mut connection = new_database();
        field(&mut connection, "Mood", FieldType::Text, &[]);
        let id = item(&mut connection, 1);
        let tx = connection.transaction().unwrap();
        let result = change_item(
            &tx,
            id,
            &ItemFieldsChange {
                set: vec![
                    ItemFieldSet {
                        key: "mood".into(),
                        value: text("x"),
                    },
                    ItemFieldSet {
                        key: "ghost".into(),
                        value: text("y"),
                    },
                ],
                clear: vec![],
            },
            SEES,
            true,
        );
        assert!(matches!(result, Err(Error::Invalid(_))));
        drop(tx);
        assert_eq!(values(&connection, id), []);
    }

    #[test]
    fn an_absolute_url_has_a_scheme_a_colon_and_more_and_no_whitespace() {
        for good in [
            "https://example.com/a?b=c",
            "mailto:a@b",
            "x+y-z.1:q",
            "a:b",
        ] {
            assert!(is_absolute_url(good), "{good}");
        }
        for bad in [
            "",
            "example.com",
            "/a/b",
            "1a:b",
            ":b",
            "a:",
            "a b:c",
            "http://a b",
            "http://a\nb",
            "ht_tp://a",
            &format!("http://{}", "a".repeat(MAX_URL_CHARS)),
        ] {
            assert!(!is_absolute_url(bad), "{bad:?}");
        }
        assert!(is_absolute_url(&format!(
            "a:{}",
            "b".repeat(MAX_URL_CHARS - 2)
        )));
    }

    #[test]
    fn a_field_needs_a_key_and_a_name_no_other_field_has_and_choices_only_if_a_choice() {
        let mut db = new_database();
        field(&mut db, "mood", FieldType::Choice, &["Happy", "Sad"]);
        let tx = db.transaction().unwrap();
        let new = |key: &str, name: &str, kind, choices: &[&str]| NewField {
            key: key.into(),
            name: name.into(),
            r#type: kind,
            choices: choices.iter().map(|choice| (*choice).to_owned()).collect(),
        };
        assert!(matches!(
            define(&tx, &new("MOOD", "Other", FieldType::Text, &[]), 1),
            Err(Error::NameTaken)
        ));
        assert!(matches!(
            define(&tx, &new("other", " mood ", FieldType::Text, &[]), 1),
            Err(Error::NameTaken)
        ));
        for bad in [
            new("a", "A", FieldType::Choice, &[]),
            new("a", "A", FieldType::Choice, &["x", "X"]),
            new("a", "A", FieldType::Text, &["x"]),
            new("a", "A", FieldType::Unknown, &[]),
            new("a", " ", FieldType::Text, &[]),
            new("title", "A", FieldType::Text, &[]),
        ] {
            let result = define(&tx, &bad, 1);
            assert!(
                matches!(result, Err(Error::Invalid(_) | Error::NameTaken)),
                "{bad:?}: {result:?}"
            );
        }
        drop(tx);
        let mood = by_key(&db, "Mood").unwrap().unwrap();
        assert_eq!(mood.name, "MOOD");
        assert_eq!(
            mood.choices
                .iter()
                .map(|c| c.name.as_str())
                .collect::<Vec<_>>(),
            ["Happy", "Sad"]
        );
        assert_eq!(list(&db).unwrap(), vec![mood]);
    }

    #[test]
    fn each_type_takes_its_values_and_refuses_the_others() {
        let mut db = new_database();
        let x = item(&mut db, 1);
        field(&mut db, "t", FieldType::Text, &[]);
        field(&mut db, "n", FieldType::Number, &[]);
        field(&mut db, "d", FieldType::Date, &[]);
        field(&mut db, "u", FieldType::Url, &[]);
        field(&mut db, "c", FieldType::Choice, &["One", "Two"]);
        field(&mut db, "y", FieldType::YesNo, &[]);
        for (key, value) in [
            ("t", text("hello")),
            ("n", FieldValue::Number(2.5)),
            ("d", FieldValue::Integer(1_700_000_000_000)),
            ("u", text("https://example.com")),
            ("c", text("two")),
            ("y", FieldValue::Bool(true)),
        ] {
            assert!(set(&mut db, x, key, value).unwrap(), "{key}");
        }
        assert_eq!(
            values(&db, x),
            vec![
                ("c".to_owned(), text("Two")),
                ("d".to_owned(), FieldValue::Integer(1_700_000_000_000)),
                ("n".to_owned(), FieldValue::Number(2.5)),
                ("t".to_owned(), text("hello")),
                ("u".to_owned(), text("https://example.com")),
                ("y".to_owned(), FieldValue::Bool(true)),
            ]
        );
        // An integer is a number too.
        assert!(set(&mut db, x, "n", FieldValue::Integer(3)).unwrap());
        assert!(values(&db, x).contains(&("n".to_owned(), FieldValue::Number(3.0))));
        for (key, value) in [
            ("t", FieldValue::Integer(1)),
            ("t", FieldValue::Bool(true)),
            ("n", text("1")),
            ("n", FieldValue::Number(f64::NAN)),
            ("n", FieldValue::Number(f64::INFINITY)),
            ("d", FieldValue::Number(1.5)),
            ("d", text("2020")),
            ("u", text("not a url")),
            ("u", text("")),
            ("u", FieldValue::Integer(1)),
            ("c", text("Three")),
            ("c", FieldValue::Integer(1)),
            ("y", text("yes")),
            ("y", FieldValue::Integer(1)),
            ("nope", text("x")),
        ] {
            assert!(
                matches!(set(&mut db, x, key, value.clone()), Err(Error::Invalid(_))),
                "{key} {value:?}"
            );
        }
    }

    #[test]
    fn an_empty_text_clears_it_and_clearing_or_setting_the_same_changes_nothing() {
        let mut db = new_database();
        let x = item(&mut db, 1);
        field(&mut db, "t", FieldType::Text, &[]);
        assert!(!set(&mut db, x, "t", text("")).unwrap());
        assert!(set(&mut db, x, "t", text("a")).unwrap());
        assert!(!set(&mut db, x, "t", text("a")).unwrap());
        assert!(set(&mut db, x, "t", text("")).unwrap());
        assert!(values(&db, x).is_empty());
        let clear = ItemFieldsChange {
            set: vec![],
            clear: vec!["t".into(), "title".into()],
        };
        assert!(!edit(&mut db, x, &clear).unwrap());
    }

    #[test]
    fn a_key_given_twice_or_a_built_in_that_cannot_be_edited_is_invalid_and_changes_nothing() {
        let mut db = new_database();
        let x = item(&mut db, 1);
        field(&mut db, "t", FieldType::Text, &[]);
        for (set_keys, clear) in [
            (vec!["t", "T"], vec![]),
            (vec!["t"], vec!["t"]),
            (vec!["title", "Title"], vec![]),
            (vec!["t", "added"], vec![]),
            (vec!["t"], vec!["size"]),
            (vec!["t", "nope"], vec![]),
        ] {
            let change = ItemFieldsChange {
                set: set_keys
                    .iter()
                    .map(|key| ItemFieldSet {
                        key: (*key).into(),
                        value: text("v"),
                    })
                    .collect(),
                clear: clear.iter().map(|key| (*key).to_owned()).collect(),
            };
            let tx = db.transaction().unwrap();
            let result = change_item(&tx, x, &change, SEES, true);
            assert!(matches!(result, Err(Error::Invalid(_))), "{change:?}");
            // The caller's transaction is dropped: all or none.
            drop(tx);
            assert!(values(&db, x).is_empty());
        }
    }

    #[test]
    fn the_built_in_fields_are_set_and_cleared_in_the_items_columns() {
        let mut db = new_database();
        let x = item(&mut db, 1);
        let change = ItemFieldsChange {
            set: vec![
                ItemFieldSet {
                    key: "title".into(),
                    value: text("T"),
                },
                ItemFieldSet {
                    key: "description".into(),
                    value: text("D"),
                },
                ItemFieldSet {
                    key: "artist".into(),
                    value: text("A"),
                },
                ItemFieldSet {
                    key: "source".into(),
                    value: text("https://e.com"),
                },
                ItemFieldSet {
                    key: "rating".into(),
                    value: FieldValue::Integer(4),
                },
                ItemFieldSet {
                    key: "date".into(),
                    value: FieldValue::Integer(99),
                },
            ],
            clear: vec![],
        };
        assert!(edit(&mut db, x, &change).unwrap());
        let row = |db: &Connection| {
            db.query_row(
                "SELECT title, description, artist, source, rating, content_at FROM items \
                 WHERE id = ?1",
                [x.as_bytes().as_slice()],
                |row| {
                    Ok([
                        row.get::<_, Value>(0)?,
                        row.get(1)?,
                        row.get(2)?,
                        row.get(3)?,
                        row.get(4)?,
                        row.get(5)?,
                    ])
                },
            )
            .unwrap()
        };
        assert_eq!(
            row(&db),
            [
                Value::Text("T".into()),
                Value::Text("D".into()),
                Value::Text("A".into()),
                Value::Text("https://e.com".into()),
                Value::Integer(4),
                Value::Integer(99)
            ]
        );
        assert!(!edit(&mut db, x, &change).unwrap());
        for (key, value) in [
            ("rating", FieldValue::Integer(0)),
            ("rating", FieldValue::Integer(6)),
            ("rating", FieldValue::Number(3.0)),
            ("source", FieldValue::Integer(1)),
            ("title", FieldValue::Integer(1)),
            ("date", text("x")),
        ] {
            assert!(
                matches!(set(&mut db, x, key, value.clone()), Err(Error::Invalid(_))),
                "{key} {value:?}"
            );
        }
        // A source is any text, a web address or not.
        assert!(set(&mut db, x, "source", text("nope")).unwrap());
        assert_eq!(row(&db)[3], Value::Text("nope".into()));
        let clear = ItemFieldsChange {
            set: vec![],
            clear: ["title", "description", "artist", "source", "rating", "date"]
                .map(String::from)
                .to_vec(),
        };
        assert!(edit(&mut db, x, &clear).unwrap());
        assert_eq!(row(&db), [const { Value::Null }; 6]);
        // The empty string clears a title too.
        set(&mut db, x, "title", text("T")).unwrap();
        assert!(set(&mut db, x, "title", text("")).unwrap());
        assert_eq!(row(&db)[0], Value::Null);
        // So does a blank one, and a blank custom text value is no value.
        for key in ["title", "description", "artist"] {
            set(&mut db, x, key, text("T")).unwrap();
            assert!(set(&mut db, x, key, text(" \u{2003}\n")).unwrap(), "{key}");
        }
        assert_eq!(row(&db)[..3], [const { Value::Null }; 3]);
    }

    #[test]
    fn a_blank_custom_text_value_is_no_value() {
        let mut db = new_database();
        let x = item(&mut db, 1);
        field(&mut db, "note", FieldType::Text, &[]);
        set(&mut db, x, "note", text("a")).unwrap();
        assert!(set(&mut db, x, "note", text("  \u{a0}")).unwrap());
        assert_eq!(values(&db, x), vec![]);
        assert!(!set(&mut db, x, "note", text(" ")).unwrap());
    }

    #[test]
    fn renaming_a_choice_follows_and_removing_one_in_use_is_refused() {
        let mut db = new_database();
        let x = item(&mut db, 1);
        let mood = field(
            &mut db,
            "mood",
            FieldType::Choice,
            &["Happy", "Sad", "Calm"],
        );
        set(&mut db, x, "mood", text("sad")).unwrap();
        let choices = find(&db, mood).unwrap().unwrap().choices;
        let (happy, sad, calm) = (choices[0].id, choices[1].id, choices[2].id);
        patch(
            &mut db,
            mood,
            &FieldChange {
                rename_choices: vec![ChoiceRename {
                    id: sad,
                    name: "Blue".into(),
                }],
                ..FieldChange::default()
            },
        )
        .unwrap();
        assert_eq!(values(&db, x), vec![("mood".to_owned(), text("Blue"))]);
        // A swap of two names is one change.
        patch(
            &mut db,
            mood,
            &FieldChange {
                rename_choices: vec![
                    ChoiceRename {
                        id: happy,
                        name: "Calm".into(),
                    },
                    ChoiceRename {
                        id: calm,
                        name: "Happy".into(),
                    },
                ],
                ..FieldChange::default()
            },
        )
        .unwrap();
        let names = |db: &Connection| {
            find(db, mood)
                .unwrap()
                .unwrap()
                .choices
                .into_iter()
                .map(|c| c.name)
                .collect::<Vec<_>>()
        };
        assert_eq!(names(&db), ["Calm", "Blue", "Happy"]);
        // In use, so refused, and the rest of the change with it.
        let result = patch(
            &mut db,
            mood,
            &FieldChange {
                add_choices: vec!["New".into()],
                remove_choices: vec![calm, sad],
                ..FieldChange::default()
            },
        );
        assert!(matches!(result, Err(Error::InUse)), "{result:?}");
        assert_eq!(names(&db), ["Calm", "Blue", "Happy"]);
        // Cleared, a choice goes; others may be added after the rest.
        edit(
            &mut db,
            x,
            &ItemFieldsChange {
                set: vec![],
                clear: vec!["mood".into()],
            },
        )
        .unwrap();
        patch(
            &mut db,
            mood,
            &FieldChange {
                add_choices: vec!["New".into()],
                remove_choices: vec![sad, sad],
                ..FieldChange::default()
            },
        )
        .unwrap();
        assert_eq!(names(&db), ["Calm", "Happy", "New"]);
        for bad in [
            FieldChange {
                remove_choices: vec![sad],
                ..FieldChange::default()
            },
            FieldChange {
                rename_choices: vec![ChoiceRename {
                    id: sad,
                    name: "x".into(),
                }],
                ..FieldChange::default()
            },
            FieldChange {
                rename_choices: vec![
                    ChoiceRename {
                        id: calm,
                        name: "x".into(),
                    },
                    ChoiceRename {
                        id: calm,
                        name: "y".into(),
                    },
                ],
                ..FieldChange::default()
            },
            FieldChange {
                add_choices: vec!["happy".into()],
                ..FieldChange::default()
            },
            FieldChange {
                rename_choices: vec![ChoiceRename {
                    id: calm,
                    name: "CALM".into(),
                }],
                ..FieldChange::default()
            },
        ] {
            assert!(patch(&mut db, mood, &bad).is_err(), "{bad:?}");
        }
        assert_eq!(names(&db), ["Calm", "Happy", "New"]);
    }

    #[test]
    fn a_type_changes_only_while_no_item_has_a_value_and_leaving_choice_drops_its_choices() {
        let mut db = new_database();
        let x = item(&mut db, 1);
        let t = field(&mut db, "t", FieldType::Text, &[]);
        set(&mut db, x, "t", text("a")).unwrap();
        let to = |kind| FieldChange {
            r#type: Some(kind),
            ..FieldChange::default()
        };
        assert!(matches!(
            patch(&mut db, t, &to(FieldType::Number)),
            Err(Error::InUse)
        ));
        // The same type is no change.
        patch(&mut db, t, &to(FieldType::Text)).unwrap();
        set(&mut db, x, "t", text("")).unwrap();
        // To a choice needs a choice; the others are added in the same change.
        assert!(matches!(
            patch(&mut db, t, &to(FieldType::Choice)),
            Err(Error::Invalid(_))
        ));
        patch(
            &mut db,
            t,
            &FieldChange {
                r#type: Some(FieldType::Choice),
                add_choices: vec!["A".into()],
                ..FieldChange::default()
            },
        )
        .unwrap();
        assert!(set(&mut db, x, "t", text("a")).unwrap());
        assert!(matches!(
            patch(&mut db, t, &to(FieldType::Text)),
            Err(Error::InUse)
        ));
        set(&mut db, x, "t", text("")).unwrap_err();
        edit(
            &mut db,
            x,
            &ItemFieldsChange {
                set: vec![],
                clear: vec!["t".into()],
            },
        )
        .unwrap();
        patch(&mut db, t, &to(FieldType::YesNo)).unwrap();
        let t = find(&db, t).unwrap().unwrap();
        assert_eq!((t.r#type, t.choices), (FieldType::YesNo, vec![]));
        let leftover: i64 = db
            .query_row("SELECT count(*) FROM field_choices", [], |row| row.get(0))
            .unwrap();
        assert_eq!(leftover, 0);
        // Choices on a field that stays another type are refused.
        let result = patch(
            &mut db,
            t.id,
            &FieldChange {
                add_choices: vec!["x".into()],
                ..FieldChange::default()
            },
        );
        assert!(matches!(result, Err(Error::Invalid(_))));
    }

    #[test]
    fn a_name_and_key_change_at_any_time_and_are_unique_by_fold() {
        let mut db = new_database();
        let x = item(&mut db, 1);
        let a = field(&mut db, "a", FieldType::Text, &[]);
        field(&mut db, "b", FieldType::Text, &[]);
        set(&mut db, x, "a", text("v")).unwrap();
        patch(
            &mut db,
            a,
            &FieldChange {
                key: Some("Alpha".into()),
                name: Some("Alpha one".into()),
                ..FieldChange::default()
            },
        )
        .unwrap();
        assert_eq!(values(&db, x), vec![("Alpha".to_owned(), text("v"))]);
        assert!(by_key(&db, "a").unwrap().is_none());
        assert_eq!(by_key(&db, "ALPHA").unwrap().unwrap().id, a);
        // Its own key in another case is no clash.
        patch(
            &mut db,
            a,
            &FieldChange {
                key: Some("alpha".into()),
                ..FieldChange::default()
            },
        )
        .unwrap();
        for change in [
            FieldChange {
                key: Some("B".into()),
                ..FieldChange::default()
            },
            FieldChange {
                name: Some("b".into()),
                ..FieldChange::default()
            },
        ] {
            assert!(matches!(patch(&mut db, a, &change), Err(Error::NameTaken)));
        }
        assert!(matches!(
            patch(
                &mut db,
                a,
                &FieldChange {
                    key: Some("size".into()),
                    ..FieldChange::default()
                }
            ),
            Err(Error::Invalid(_))
        ));
        assert!(matches!(
            patch(&mut db, FieldId(99), &FieldChange::default()),
            Err(Error::NotFound)
        ));
    }

    #[test]
    fn deleting_a_field_deletes_its_values_even_when_its_choices_are_in_use() {
        let mut db = new_database();
        let (x, y) = (item(&mut db, 1), item(&mut db, 2));
        let mood = field(&mut db, "mood", FieldType::Choice, &["A", "B"]);
        let note = field(&mut db, "note", FieldType::Text, &[]);
        for item in [x, y] {
            set(&mut db, item, "mood", text("a")).unwrap();
            set(&mut db, item, "note", text("n")).unwrap();
        }
        let tx = db.transaction().unwrap();
        delete(&tx, mood).unwrap();
        tx.commit().unwrap();
        assert_eq!(values(&db, x), vec![("note".to_owned(), text("n"))]);
        assert!(find(&db, mood).unwrap().is_none());
        let choices: i64 = db
            .query_row("SELECT count(*) FROM field_choices", [], |r| r.get(0))
            .unwrap();
        assert_eq!(choices, 0);
        let tx = db.transaction().unwrap();
        delete(&tx, note).unwrap();
        assert!(matches!(delete(&tx, note), Err(Error::NotFound)));
        tx.commit().unwrap();
        assert!(values(&db, y).is_empty());
        // An ID is not given again.
        assert!(field(&mut db, "again", FieldType::Text, &[]).0 > note.0);
    }

    #[test]
    fn an_edit_that_changes_something_sets_changed_and_one_that_does_not_leaves_it() {
        let mut db = new_database();
        let x = item(&mut db, 1);
        field(&mut db, "t", FieldType::Text, &[]);
        db.execute("UPDATE items SET changed_at = 5, changed_by = NULL", [])
            .unwrap();
        assert!(!set(&mut db, x, "t", text("")).unwrap());
        let changed = |db: &Connection| -> (i64, Option<i64>) {
            db.query_row("SELECT changed_at, changed_by FROM items", [], |r| {
                Ok((r.get(0)?, r.get(1)?))
            })
            .unwrap()
        };
        assert_eq!(changed(&db), (5, None));
        assert!(set(&mut db, x, "t", text("a")).unwrap());
        let (at, by) = changed(&db);
        assert!(at > 5);
        assert_eq!(by, Some(1));
    }

    #[test]
    fn an_item_the_actor_does_not_see_or_may_not_reach_is_no_such_item() {
        let mut db = new_database();
        let x = item(&mut db, 1);
        let y = item(&mut db, 2);
        db.execute(
            "UPDATE items SET sensitive = 1 WHERE id = ?1",
            [x.as_bytes().as_slice()],
        )
        .unwrap();
        db.execute(
            "UPDATE items SET trashed_at = 3 WHERE id = ?1",
            [y.as_bytes().as_slice()],
        )
        .unwrap();
        let change = ItemFieldsChange::default();
        let blind = Actor {
            user: 1,
            sees_sensitive: false,
        };
        let tx = db.transaction().unwrap();
        assert!(matches!(
            change_item(&tx, x, &change, blind, true),
            Err(Error::NoSuchItem)
        ));
        assert!(matches!(
            change_item(&tx, y, &change, SEES, false),
            Err(Error::NoSuchItem)
        ));
        assert!(change_item(&tx, y, &change, SEES, true).is_ok());
        assert!(matches!(
            change_item(&tx, ItemId::new_v7(1, [0; 10]), &change, SEES, true),
            Err(Error::NoSuchItem)
        ));
    }

    #[test]
    fn a_change_cannot_leave_a_choice_field_with_no_choice() {
        let mut db = new_database();
        let mood = field(&mut db, "mood", FieldType::Choice, &["A", "B"]);
        let ids: Vec<ChoiceId> = find(&db, mood)
            .unwrap()
            .unwrap()
            .choices
            .iter()
            .map(|choice| choice.id)
            .collect();
        let result = patch(
            &mut db,
            mood,
            &FieldChange {
                remove_choices: ids.clone(),
                ..FieldChange::default()
            },
        );
        assert!(matches!(result, Err(Error::Invalid(_))), "{result:?}");
        assert_eq!(find(&db, mood).unwrap().unwrap().choices.len(), 2);
        // Replacing them in the same change is fine.
        patch(
            &mut db,
            mood,
            &FieldChange {
                remove_choices: ids,
                add_choices: vec!["C".into()],
                ..FieldChange::default()
            },
        )
        .unwrap();
    }

    #[test]
    fn a_number_fields_integer_beyond_two_to_the_53_is_refused() {
        let mut db = new_database();
        let x = item(&mut db, 1);
        field(&mut db, "n", FieldType::Number, &[]);
        let limit = 1_i64 << 53;
        assert!(set(&mut db, x, "n", FieldValue::Integer(limit)).unwrap());
        assert!(set(&mut db, x, "n", FieldValue::Integer(-limit)).unwrap());
        for bad in [limit + 1, -limit - 1, i64::MAX, i64::MIN] {
            assert!(
                matches!(
                    set(&mut db, x, "n", FieldValue::Integer(bad)),
                    Err(Error::Invalid(_))
                ),
                "{bad}"
            );
        }
    }

    /// Resolves every item, for an edit over them.
    fn everything(tx: &Transaction<'_>) -> Resolved {
        let ids = tx
            .prepare("SELECT id FROM items")
            .unwrap()
            .query_map([], |row| id_from(row, 0))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        items::selection::resolve(tx, &hoard_api::Selection::Items(ids), SEES, true).unwrap()
    }

    #[test]
    fn replaced_values_are_answered_up_to_a_number_of_items_and_a_weight() {
        let mut db = new_database();
        for (seed, album) in [(1, "\u{e9}\"\n"), (2, "b"), (3, "b")] {
            let id = item(&mut db, seed);
            set(&mut db, id, "album", text(album)).unwrap();
        }
        let clear = FieldEdit {
            key: "album".into(),
            value: None,
        };
        let edit = |limit, weight| {
            let tx = db.unchecked_transaction().unwrap();
            let (changed, was) =
                set_over_within(&tx, everything(&tx), &clear, SEES, limit, weight).unwrap();
            assert_eq!(changed.count, 3);
            assert_eq!(changed.ids.is_some(), limit >= 3);
            was
        };
        let whole = edit(3, usize::MAX).unwrap();
        assert_eq!(whole.len(), 2);
        // The weight counts a comma after each entry, and after each entry's last item.
        let written = serde_json::to_string(&whole).unwrap().len() + 3;
        assert_eq!(edit(3, written), Some(whole));
        assert_eq!(edit(3, written - 1), None);
        assert_eq!(edit(2, usize::MAX), None);
    }

    /// A row that is replaced fires no trigger of a deletion, so the insertion's must leave
    /// the full-text row right.
    #[test]
    fn the_full_text_follows_an_edit_over_a_selection() {
        let mut db = new_database();
        for (key, value) in [("t", "old"), ("u", "kept")] {
            field(&mut db, key, FieldType::Text, &[]);
            for seed in [1, 2] {
                let id = item(&mut db, seed);
                set(&mut db, id, key, text(value)).unwrap();
                set(&mut db, id, "artist", text(value)).unwrap();
            }
        }
        // Two items with `t` and two with `u`; one of the first gets both.
        let first = db
            .query_row(
                "SELECT item_id FROM item_fields WHERE field_id = 1",
                [],
                |row| id_from(row, 0),
            )
            .unwrap();
        set(&mut db, first, "u", text("kept")).unwrap();
        let tx = db.transaction().unwrap();
        let found = |word: &str| -> i64 {
            tx.query_row(
                "SELECT count(*) FROM item_text WHERE item_text MATCH ?1",
                [format!("fields:{word}")],
                |row| row.get(0),
            )
            .unwrap()
        };
        assert_eq!((found("old"), found("kept")), (2, 3));
        let edit = |value| FieldEdit {
            key: "t".into(),
            value,
        };
        let new = edit(Some(text("new")));
        let (_, was) = set_over(&tx, everything(&tx), &new, SEES).unwrap();
        assert_eq!((found("old"), found("new"), found("kept")), (0, 4, 3));
        let restore = FieldRestore {
            key: "t".into(),
            was: was.unwrap(),
        };
        restore_over(&tx, &restore, SEES, true).unwrap();
        assert_eq!((found("old"), found("new"), found("kept")), (2, 0, 3));
        set_over(&tx, everything(&tx), &edit(None), SEES).unwrap();
        assert_eq!((found("old"), found("kept")), (0, 3));
        tx.execute(
            "INSERT INTO item_text (item_text) VALUES ('integrity-check')",
            [],
        )
        .unwrap();
    }

    /// Migration `0020-item-album` made albums of custom text values, which may be longer
    /// than an album given today.
    #[test]
    fn an_album_longer_than_one_given_today_is_put_back() {
        let mut db = new_database();
        let id = item(&mut db, 1);
        let long = "a".repeat(MAX_TEXT_CHARS);
        db.execute("UPDATE items SET album = ?1", [&long]).unwrap();
        let tx = db.transaction().unwrap();
        let edit = |value| FieldEdit {
            key: "album".into(),
            value,
        };
        let (_, was) = set_over(&tx, everything(&tx), &edit(None), SEES).unwrap();
        let mut restore = FieldRestore {
            key: "album".into(),
            was: was.unwrap(),
        };
        assert_eq!(restore_over(&tx, &restore, SEES, true).unwrap().count, 1);
        let album: String = tx
            .query_row("SELECT album FROM items", [], |row| row.get(0))
            .unwrap();
        assert_eq!(album, long);
        assert!(matches!(
            set_over(&tx, everything(&tx), &edit(Some(text(&long))), SEES),
            Err(Error::Invalid(_))
        ));
        restore.was = vec![FieldWas {
            value: Some(text(&"a".repeat(MAX_TEXT_CHARS + 1))),
            items: vec![id],
        }];
        assert!(matches!(
            restore_over(&tx, &restore, SEES, true),
            Err(Error::Invalid(_))
        ));
    }
}
