//! Editing the item a viewer shows: the core's check of a value, the one-change request
//! it becomes, and what an edit not yet answered shows in the details
//! (docs/design/core.md, "Editing an item"). The check, the request and the listing of
//! the fields are shared with the developer client.

use std::fmt;

use hoard_api::{
    BUILT_IN_KEYS, CollectionId, CollectionItemsChange, ErrorCode, Field, FieldEdit, FieldValue,
    ItemFieldSet, ItemFieldsChange, ItemTagsChange, SelectionChange, TagChoice, TagId,
};

use super::records::{Details, DetailsValue, FieldKind};
use crate::api::ClientError;
use crate::http::HttpError;
use crate::states::StateError;
use crate::upload_queue::TagToAdd;

/// The longest web address, in characters, as the server keeps it.
const MAX_URL_CHARS: usize = 2048;

/// Why an edit was not made.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Error)]
pub enum EditError {
    /// The core has no library to ask, as for `make_collection`.
    NoLibrary,
    /// The core's own check refused the value; nothing was sent.
    NotValid { problem: ValueProblem },
    /// A 403: the role may not edit items, or may not make the tag named.
    NotAllowed,
    /// A 404: the item is no more, or is not seen.
    Gone,
    /// A 400 though the check passed: a tag, a field or a choice that is no more. Over a
    /// selection, and of filing, a 404 too, of a tag or a collection that is no more.
    Refused { detail: String },
    /// A selection of more IDs than a request can name. Nothing was sent.
    TooMany,
    /// `result_changed`: "everything" in a smart collection whose query is another now.
    ResultChanged,
    /// May pass: no connection, a time limit, a lost connection, a 5xx.
    NoAnswer { detail: String },
    /// Anything else: an answer that cannot be read, a status not named above.
    Failed { detail: String },
}

/// What the core's check found wrong with a value.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum ValueProblem {
    /// A tag's name that is blank.
    Empty,
    /// A web address over 2048 characters. A tag's name too long is the library's to
    /// refuse: [`EditError::Refused`].
    TooLong,
    /// In a tag's name.
    ControlCharacter,
    NotAWebAddress,
    /// Not finite.
    NotANumber,
    /// A rating outside 1 to 5.
    OutOfRange,
    /// Not a value of the field's type, a choice the field does not have, or a key that
    /// is no field that can be edited.
    WrongType,
}

impl fmt::Display for EditError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            EditError::NoLibrary => write!(f, "there is no library"),
            EditError::NotValid { problem } => write!(f, "not a valid value: {problem:?}"),
            EditError::NotAllowed => write!(f, "not allowed"),
            EditError::Gone => write!(f, "the item is gone"),
            EditError::Refused { detail } => write!(f, "refused: {detail}"),
            EditError::TooMany => write!(f, "too many items are selected one by one"),
            EditError::ResultChanged => write!(f, "the collection's query is another now"),
            EditError::NoAnswer { detail } => write!(f, "no answer: {detail}"),
            EditError::Failed { detail } => write!(f, "failed: {detail}"),
        }
    }
}

impl std::error::Error for EditError {}

impl From<ClientError> for EditError {
    fn from(error: ClientError) -> Self {
        match &error {
            ClientError::Refused {
                code: ErrorCode::ResultChanged,
                ..
            } => EditError::ResultChanged,
            ClientError::Refused { status: 403, .. } => EditError::NotAllowed,
            ClientError::Refused { status: 404, .. } => EditError::Gone,
            ClientError::Refused { status: 400, .. } => EditError::Refused {
                detail: error.to_string(),
            },
            ClientError::Refused { status, .. } if *status >= 500 => EditError::NoAnswer {
                detail: error.to_string(),
            },
            ClientError::NoAnswer { .. }
            | ClientError::Http(
                HttpError::Connect { .. }
                | HttpError::Timeout { .. }
                | HttpError::ConnectionLost { .. },
            ) => EditError::NoAnswer {
                detail: error.to_string(),
            },
            _ => EditError::Failed {
                detail: error.to_string(),
            },
        }
    }
}

/// Why the selection could not be named, or its edit not sent.
impl From<StateError> for EditError {
    fn from(error: StateError) -> Self {
        match error {
            StateError::NoLibrary => EditError::NoLibrary,
            StateError::NotAllowed => EditError::NotAllowed,
            StateError::Gone => EditError::Gone,
            StateError::TooMany => EditError::TooMany,
            StateError::ResultChanged => EditError::ResultChanged,
            StateError::NoAnswer { detail } => EditError::NoAnswer { detail },
            StateError::Failed { detail } => EditError::Failed { detail },
            StateError::NotInTrash => EditError::Failed {
                detail: error.to_string(),
            },
        }
    }
}

impl EditError {
    /// Why an edit over a selection was not made: what is not found is no item, which would
    /// be passed over, but the tag or the collection it names.
    pub(crate) fn over_selection(error: ClientError) -> EditError {
        let detail = error.to_string();
        match EditError::from(error) {
            EditError::Gone => EditError::Refused { detail },
            error => error,
        }
    }
}

/// Checks a tag's name as the server does, but for its length, and answers it as it is
/// sent: trimmed. The server counts the length in NFC, so it alone judges it.
pub fn check_tag_name(text: &str) -> Result<String, ValueProblem> {
    let name = text.trim();
    if name.is_empty() {
        return Err(ValueProblem::Empty);
    }
    if name.chars().any(char::is_control) {
        return Err(ValueProblem::ControlCharacter);
    }
    Ok(name.to_owned())
}

/// The address `text` opens: itself, trimmed, when it is an `http` or `https` address,
/// and with `https://` before it when it is an address with its scheme left off; `None`
/// for any other text.
pub fn link_of(text: &str) -> Option<String> {
    let text = text.trim();
    let lower = text.to_ascii_lowercase();
    for scheme in ["http://", "https://"] {
        if lower.starts_with(scheme) {
            return (text.len() > scheme.len()).then(|| text.to_owned());
        }
    }
    schemeless(text).then(|| format!("https://{text}"))
}

/// Whether `text` is a web address with its scheme left off: no whitespace and no
/// `://`, and its start, up to the first `/`, `:`, `?` or `#`, a host's name (letters,
/// digits, hyphens and dots, with a dot in it and two letters or more after its last).
fn schemeless(text: &str) -> bool {
    if text.is_empty() || text.contains("://") || text.chars().any(char::is_whitespace) {
        return false;
    }
    let host = text.split(['/', ':', '?', '#']).next().unwrap_or_default();
    let Some((_, last)) = host.rsplit_once('.') else {
        return false;
    };
    host.chars()
        .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '.')
        && last.len() >= 2
        && last.chars().all(|c| c.is_ascii_alphabetic())
}

/// Whether `text` is an absolute URL by the server's rule (docs/design/data-model.md,
/// "Fields"): a scheme, a `:` and at least one more character, with no whitespace or
/// control character, at most 2048 characters (the length is checked apart).
fn is_absolute_url(text: &str) -> bool {
    if text.chars().any(|c| c.is_whitespace() || c.is_control()) {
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

/// The part of the details an edit changes.
#[derive(Debug, Clone, PartialEq)]
pub(super) enum Effect {
    Title(Option<String>),
    Description(Option<String>),
    /// A field by its key as the details list it.
    Field {
        key: String,
        value: Option<DetailsValue>,
    },
    RemoveTag(i64),
    /// Taken out of a collection.
    RemoveCollection(i64),
    /// A tag added, or a collection filed into, shows with the read after its answer.
    Nothing,
}

/// An edit's request: one change.
#[derive(Debug, Clone, PartialEq)]
pub(super) enum Change {
    Tags(ItemTagsChange),
    Fields(ItemFieldsChange),
    Collection(CollectionId, CollectionItemsChange),
}

/// A field's edit, checked: the request and what it shows.
pub(super) struct Checked {
    pub change: ItemFieldsChange,
    pub effect: Effect,
}

/// The request that sets `key` to `value`, or clears it with `None`, checked as the
/// server checks it against `fields`, the custom fields read: the body of
/// `PATCH /api/items/{id}/fields` with one change.
pub fn change_for(
    key: &str,
    value: Option<DetailsValue>,
    fields: &[Field],
) -> Result<ItemFieldsChange, ValueProblem> {
    checked(key, value, fields).map(|checked| checked.change)
}

/// The request that adds `tag`, its name checked.
pub fn add_tag_change(tag: &TagToAdd) -> Result<ItemTagsChange, ValueProblem> {
    Ok(ItemTagsChange {
        add: vec![tag_choice(tag)?],
        remove: vec![],
    })
}

fn tag_choice(tag: &TagToAdd) -> Result<TagChoice, ValueProblem> {
    Ok(match tag {
        TagToAdd::Existing { id } => TagChoice::Id(TagId(*id)),
        TagToAdd::New { name } => TagChoice::Name(check_tag_name(name)?),
    })
}

/// The request that removes the tag `tag`.
pub fn remove_tag_change(tag: i64) -> ItemTagsChange {
    ItemTagsChange {
        add: vec![],
        remove: vec![TagId(tag)],
    }
}

/// An edit of every item of a selection.
#[derive(Debug, Clone, PartialEq, uniffi::Enum)]
pub enum SelectionEdit {
    /// Gives the items a tag there is, or one by a name, which is made when there is none.
    AddTag {
        tag: TagToAdd,
    },
    RemoveTag {
        tag: i64,
    },
    /// Sets a field by its key: a built-in one a person sets (`rating`, `artist`, `album`,
    /// `source`, `date`) or a custom field.
    SetField {
        key: String,
        value: DetailsValue,
    },
    ClearField {
        key: String,
    },
}

impl SelectionEdit {
    /// Whether it is of a custom field, whose value is checked against those there are.
    pub(crate) fn is_custom(&self) -> bool {
        match self {
            SelectionEdit::AddTag { .. } | SelectionEdit::RemoveTag { .. } => false,
            SelectionEdit::SetField { key, .. } | SelectionEdit::ClearField { key } => {
                !BUILT_IN_KEYS.contains(&key.to_lowercase().as_str())
            }
        }
    }

    /// The request that makes the edit, but for its selection: its value is checked, against
    /// `fields`, the custom fields read, and sent as an edit of one item is.
    pub(crate) fn request(&self, fields: &[Field]) -> Result<SelectionChange, ValueProblem> {
        let mut request = SelectionChange::default();
        let (key, value) = match self {
            SelectionEdit::AddTag { tag } => {
                request.add_tag = Some(tag_choice(tag)?);
                return Ok(request);
            }
            SelectionEdit::RemoveTag { tag } => {
                request.remove_tag = Some(TagId(*tag));
                return Ok(request);
            }
            SelectionEdit::SetField { key, value } => (key, Some(value.clone())),
            SelectionEdit::ClearField { key } => (key, None),
        };
        let Checked { change, effect } = checked(key, value, fields)?;
        // The library takes neither the title nor the description of many.
        let Effect::Field { key, .. } = effect else {
            return Err(ValueProblem::WrongType);
        };
        let value = change.set.into_iter().next().map(|set| set.value);
        request.field = Some(FieldEdit { key, value });
        Ok(request)
    }
}

/// The kind of value `set_field` takes for `key`, checked against `fields`, the custom
/// fields read: `Text` for `title` and `description`; `None` for a key that is no field
/// that can be edited.
pub fn field_kind(key: &str, fields: &[Field]) -> Option<FieldKind> {
    editable(key, fields).map(|(_, kind, _)| match kind {
        Kind::Title | Kind::Description => FieldKind::Text,
        Kind::Field(kind) => kind,
    })
}

/// What a value of a field is, by its kind.
enum Kind {
    Title,
    Description,
    Field(FieldKind),
}

/// The key as the server spells it and the kind of the field, for a key that can be
/// edited; a custom field also gives its choices.
fn editable<'a>(key: &str, fields: &'a [Field]) -> Option<(String, Kind, Option<&'a Field>)> {
    let lower = key.to_lowercase();
    let built_in = match lower.as_str() {
        "title" => Some(Kind::Title),
        "description" => Some(Kind::Description),
        "artist" | "album" | "source" => Some(Kind::Field(FieldKind::Text)),
        "rating" => Some(Kind::Field(FieldKind::Rating)),
        "date" => Some(Kind::Field(FieldKind::Date)),
        _ => None,
    };
    if let Some(kind) = built_in {
        return Some((lower, kind, None));
    }
    if BUILT_IN_KEYS.contains(&lower.as_str()) {
        return None;
    }
    let field = fields.iter().find(|f| f.key.to_lowercase() == lower)?;
    let kind = FieldKind::of(field.r#type)?;
    Some((field.key.clone(), Kind::Field(kind), Some(field)))
}

pub(super) fn checked(
    key: &str,
    value: Option<DetailsValue>,
    fields: &[Field],
) -> Result<Checked, ValueProblem> {
    let (key, kind, field) = editable(key, fields).ok_or(ValueProblem::WrongType)?;
    let sent = match value {
        None => None,
        Some(value) => sent_value(&kind, field, value)?,
    };
    let (change, shown) = match sent {
        Some((sent, shown)) => (
            ItemFieldsChange {
                set: vec![ItemFieldSet {
                    key: key.clone(),
                    value: sent,
                }],
                clear: vec![],
            },
            Some(shown),
        ),
        None => (
            ItemFieldsChange {
                set: vec![],
                clear: vec![key.clone()],
            },
            None,
        ),
    };
    let text = |shown: Option<DetailsValue>| match shown {
        Some(DetailsValue::Text { value }) => Some(value),
        _ => None,
    };
    let effect = match kind {
        Kind::Title => Effect::Title(text(shown)),
        Kind::Description => Effect::Description(text(shown)),
        Kind::Field(_) => Effect::Field { key, value: shown },
    };
    Ok(Checked { change, effect })
}

/// What is sent for `value` and what the details show for it; `None` clears.
fn sent_value(
    kind: &Kind,
    field: Option<&Field>,
    value: DetailsValue,
) -> Result<Option<(FieldValue, DetailsValue)>, ValueProblem> {
    let text = |value: &str| {
        let trimmed = value.trim();
        (!trimmed.is_empty()).then(|| trimmed.to_owned())
    };
    let wanted = match kind {
        Kind::Title | Kind::Description => FieldKind::Text,
        Kind::Field(kind) => *kind,
    };
    Ok(match (wanted, value) {
        (FieldKind::Text, DetailsValue::Text { value }) => text(&value).map(|value| {
            (
                FieldValue::Text(value.clone()),
                DetailsValue::Text { value },
            )
        }),
        (FieldKind::Url, DetailsValue::Url { value }) => match text(&value) {
            None => None,
            Some(value) => {
                let value = if schemeless(&value) {
                    format!("https://{value}")
                } else {
                    value
                };
                if value.chars().count() > MAX_URL_CHARS {
                    return Err(ValueProblem::TooLong);
                }
                if !is_absolute_url(&value) {
                    return Err(ValueProblem::NotAWebAddress);
                }
                Some((FieldValue::Text(value.clone()), DetailsValue::Url { value }))
            }
        },
        (FieldKind::Number, DetailsValue::Number { value }) => {
            if !value.is_finite() {
                return Err(ValueProblem::NotANumber);
            }
            Some((FieldValue::Number(value), DetailsValue::Number { value }))
        }
        (FieldKind::Rating, DetailsValue::Rating { value }) => {
            if !(1..=5).contains(&value) {
                return Err(ValueProblem::OutOfRange);
            }
            Some((
                FieldValue::Integer(i64::from(value)),
                DetailsValue::Rating { value },
            ))
        }
        (FieldKind::Date, DetailsValue::Date { ms }) => {
            Some((FieldValue::Integer(ms), DetailsValue::Date { ms }))
        }
        (FieldKind::YesNo, DetailsValue::YesNo { value }) => {
            Some((FieldValue::Bool(value), DetailsValue::YesNo { value }))
        }
        (FieldKind::Choice, DetailsValue::Choice { name }) => {
            let wanted = name.to_lowercase();
            let choice = field
                .into_iter()
                .flat_map(|field| &field.choices)
                .find(|choice| choice.name.to_lowercase() == wanted)
                .ok_or(ValueProblem::WrongType)?;
            Some((
                FieldValue::Text(choice.name.clone()),
                DetailsValue::Choice {
                    name: choice.name.clone(),
                },
            ))
        }
        _ => return Err(ValueProblem::WrongType),
    })
}

/// Lays `effect` over `details`.
pub(super) fn apply(details: &mut Details, effect: &Effect) {
    match effect {
        Effect::Title(title) => details.title = title.clone(),
        Effect::Description(description) => details.description = description.clone(),
        Effect::Field { key, value } => {
            if let Some(field) = details
                .fields
                .iter_mut()
                .find(|field| field.key.eq_ignore_ascii_case(key))
            {
                field.value = value.clone();
                if field.key == "source" || field.kind == FieldKind::Url {
                    field.link = value.as_ref().and_then(super::records::link_of_value);
                }
            }
        }
        Effect::RemoveTag(id) => details.tags.retain(|tag| tag.id != *id),
        Effect::RemoveCollection(id) => {
            details
                .collections
                .retain(|collection| collection.id != *id);
        }
        Effect::Nothing => {}
    }
}
