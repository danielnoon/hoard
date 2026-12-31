//! What the viewer view-model gives a platform: records and errors of its own,
//! converted from `hoard-api` types (docs/design/core.md, "What lives in the core").

use std::fmt;

use hoard_api::{AttachmentRole, Field, FieldType, FieldValue, Item, TagId};

use super::edit::link_of;

use crate::api::ApiClient;
use crate::grid::{GridFailure, ItemKind, Thumbnails};
use crate::http::HttpRequest;
use crate::runtime::TaskFailed;

/// What the viewer shows of the current item, and where it is among the grid's items.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct ViewerState {
    /// Among the grid's items, from 0; `None` for one item shown by its id.
    pub position: Option<u64>,
    /// How many items the grid has, once known; `None` for one item.
    pub count: Option<u64>,
    /// The grid's tile to scroll to: the position after the grid's children. `None`
    /// for one item, and until the grid's children are counted.
    pub tile: Option<u64>,
    /// The tile the grid will hold for the item once its last viewer is dropped, the
    /// items this device took out of the grid gone: for one of those, the tile that takes
    /// its place, or the last. `None` where no item will be left, for one item, and until
    /// the counts are known.
    pub tile_after: Option<u64>,
    pub has_previous: bool,
    pub has_next: bool,
    /// What is known of the item, at once from the grid when there is one.
    pub item: Option<ViewerItem>,
    pub status: ViewerStatus,
    /// Read after the item's file; `None` until then.
    pub details: Option<Details>,
}

/// The item, as the viewer shows it.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct ViewerItem {
    pub id: String,
    pub kind: ItemKind,
    pub title: Option<String>,
    /// The grid's until the item is read, then its own, shown while the file loads; `None`
    /// before the read for one item shown by its id, and for an item with no page.
    pub thumbnail: Option<Thumbnails>,
    /// `None` until the item is read.
    pub file: Option<ViewerFile>,
    pub subtitles: Vec<ViewerAttachment>,
    pub cover: Option<ViewerAttachment>,
    /// The first page's original, the file as it was added beside the conversion that
    /// is its file, for Open Original in Another App. `None` when it has none, from a
    /// grid's tile, and until the item is read.
    pub original: Option<ViewerOriginal>,
    /// Whether the item is in the Inbox; `None` until it is read.
    pub in_inbox: Option<bool>,
    /// Whether the item is in the Trash; `None` until it is read.
    pub trashed: Option<bool>,
    /// Whether the item is sensitive; `None` until it is read.
    pub sensitive: Option<bool>,
}

impl ViewerItem {
    /// Gives every file the address now in use.
    pub(super) fn readdress(&mut self, client: &ApiClient) {
        if let Some(thumbnail) = &mut self.thumbnail {
            thumbnail.readdress(client);
        }
        let file = self.file.iter_mut().map(|file| &mut file.request);
        let original = self.original.iter_mut().map(|file| &mut file.request);
        let attached = self.subtitles.iter_mut().chain(&mut self.cover);
        for request in file
            .chain(original)
            .chain(attached.map(|file| &mut file.request))
        {
            client.readdress(request);
        }
    }
}

/// An item's original: the file as it was added, kept beside the conversion shown.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct ViewerOriginal {
    /// Where the platform loads it from.
    pub request: HttpRequest,
    pub file_name: Option<String>,
    pub media_type: Option<String>,
    /// What the type is called, such as `JPEG XL`; `None` when it cannot be told.
    pub type_name: Option<String>,
    /// In bytes.
    pub size: u64,
}

/// The item's file: the default version of its first page.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct ViewerFile {
    /// Where the platform loads it from; it adds a `Range` header for part of it.
    pub request: HttpRequest,
    pub file_name: Option<String>,
    pub media_type: Option<String>,
    /// What the type is called, such as `PNG`; `None` when it cannot be told.
    pub type_name: Option<String>,
    /// In bytes.
    pub size: u64,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub duration_ms: Option<u64>,
}

/// A file that goes with the item as a whole.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct ViewerAttachment {
    pub request: HttpRequest,
    pub file_name: Option<String>,
    pub media_type: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum ViewerStatus {
    /// The item is being read.
    Loading,
    Ready,
    Failed {
        reason: GridFailure,
        can_retry: bool,
    },
    /// The item is no more, or is not seen.
    Gone,
    /// The item is in the Trash, and the viewer's grid is not the Trash: `item` has no
    /// file and there are no details.
    Trashed,
}

/// What the details pane shows.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct Details {
    pub title: Option<String>,
    pub description: Option<String>,
    pub tags: Vec<DetailsTag>,
    pub collections: Vec<DetailsCollection>,
    /// Every field: the built-in ones a person sets, the custom ones, then `added` and
    /// `changed`.
    pub fields: Vec<DetailsField>,
    pub files: DetailsFiles,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct DetailsTag {
    pub id: i64,
    pub name: String,
    /// The ancestors from the root, nearest last.
    pub path: Vec<crate::grid::PathStep>,
}

impl DetailsTag {
    pub(crate) fn new(id: TagId, name: &str, path: &[hoard_api::TagRef]) -> DetailsTag {
        DetailsTag {
            id: id.0,
            name: name.to_owned(),
            path: path.iter().map(path_step_tag).collect(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct DetailsCollection {
    pub id: i64,
    pub name: String,
    /// The ancestors from the top level, nearest last.
    pub path: Vec<crate::grid::PathStep>,
}

#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct DetailsField {
    /// As the library spells it.
    pub key: String,
    /// A custom field's name; `None` for a built-in key, which the app names.
    pub name: Option<String>,
    pub kind: FieldKind,
    /// `None` when the item has no value for the field.
    pub value: Option<DetailsValue>,
    /// Whether `set_field` and `clear_field` take it.
    pub editable: bool,
    /// A choice field's choices by name, in the field's order; empty otherwise.
    pub choices: Vec<String>,
    /// The address the value opens, when it is a web address: for `source` and for a
    /// field of kind `Url`.
    pub link: Option<String>,
}

/// What kind of value a field holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum FieldKind {
    Text,
    Url,
    Number,
    Rating,
    Date,
    YesNo,
    Choice,
    /// When something happened and who did it: `added` and `changed`.
    Moment,
}

impl FieldKind {
    /// A custom field's kind; `None` for a type this build does not know.
    pub(super) fn of(r#type: FieldType) -> Option<FieldKind> {
        Some(match r#type {
            FieldType::Text => FieldKind::Text,
            FieldType::Url => FieldKind::Url,
            FieldType::Number => FieldKind::Number,
            FieldType::Date => FieldKind::Date,
            FieldType::YesNo => FieldKind::YesNo,
            FieldType::Choice => FieldKind::Choice,
            FieldType::Unknown => return None,
        })
    }
}

/// A field's value, typed by the field's type.
#[derive(Debug, Clone, PartialEq, uniffi::Enum)]
pub enum DetailsValue {
    Text {
        value: String,
    },
    Url {
        value: String,
    },
    Number {
        value: f64,
    },
    /// 1 to 5.
    Rating {
        value: u8,
    },
    /// Milliseconds since the Unix epoch, UTC.
    Date {
        ms: i64,
    },
    YesNo {
        value: bool,
    },
    Choice {
        name: String,
    },
    /// When something happened and who did it, `None` once that user is removed.
    Moment {
        ms: i64,
        by: Option<String>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct DetailsFiles {
    pub kind: ItemKind,
    pub type_name: Option<String>,
    pub size: u64,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub duration_ms: Option<u64>,
    pub pages: u32,
    /// Every page's, originals not counted.
    pub versions: u32,
    pub attachments: u32,
    /// The first page's original, when it has one.
    pub original: Option<DetailsOriginal>,
}

/// What the details pane shows of an item's original.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct DetailsOriginal {
    pub type_name: Option<String>,
    /// In bytes.
    pub size: u64,
}

/// Why a viewer could not be made.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Error)]
pub enum ViewerError {
    NoLibrary,
    /// The item's id is not one.
    NotAnItem,
    Failed {
        detail: String,
    },
}

impl fmt::Display for ViewerError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ViewerError::NoLibrary => write!(f, "there is no library"),
            ViewerError::NotAnItem => write!(f, "that is not an item's id"),
            ViewerError::Failed { detail } => write!(f, "failed: {detail}"),
        }
    }
}

impl std::error::Error for ViewerError {}

impl From<TaskFailed> for ViewerError {
    fn from(failed: TaskFailed) -> Self {
        ViewerError::Failed {
            detail: failed.to_string(),
        }
    }
}

/// What the media types the probe knows are called.
const TYPE_NAMES: &[(&str, &str)] = &[
    ("image/png", "PNG"),
    ("image/jpeg", "JPEG"),
    ("image/gif", "GIF"),
    ("image/webp", "WebP"),
    ("image/avif", "AVIF"),
    ("image/heic", "HEIC"),
    ("image/heif", "HEIF"),
    ("image/bmp", "BMP"),
    ("image/tiff", "TIFF"),
    ("image/svg+xml", "SVG"),
    ("image/apng", "APNG"),
    ("image/jxl", "JPEG XL"),
    ("image/heif-sequence", "HEIF"),
    ("image/vnd.microsoft.icon", "ICO"),
    ("video/mp4", "MP4"),
    ("video/webm", "WebM"),
    ("video/x-matroska", "Matroska"),
    ("video/quicktime", "QuickTime"),
    ("video/3gpp", "3GP"),
    ("video/3gpp2", "3GP"),
    ("video/mpeg", "MPEG"),
    ("video/ogg", "Ogg"),
    ("audio/mpeg", "MP3"),
    ("audio/mp3", "MP3"),
    ("audio/flac", "FLAC"),
    ("audio/x-flac", "FLAC"),
    ("audio/ogg", "Ogg"),
    ("audio/opus", "Opus"),
    ("audio/wav", "WAV"),
    ("audio/x-wav", "WAV"),
    ("audio/wave", "WAV"),
    ("audio/mp4", "M4A"),
    ("audio/aac", "AAC"),
    ("audio/webm", "WebM"),
    ("application/pdf", "PDF"),
    ("application/zip", "ZIP"),
    ("text/plain", "Text"),
];

/// What the convertible formats whose extension in capitals is not their name are
/// called, by extension, for a file whose media type is not known.
const EXTENSION_NAMES: &[(&str, &str)] = &[("jxl", "JPEG XL"), ("tif", "TIFF"), ("hif", "HEIF")];

/// What a file's type is called: from its media type if the table knows it, else from its
/// file name's extension, named if it is one of [`EXTENSION_NAMES`] and otherwise in
/// capitals, else nothing.
pub(super) fn type_name(media_type: Option<&str>, file_name: Option<&str>) -> Option<String> {
    if let Some(media_type) = media_type {
        let essence = media_type
            .split(';')
            .next()
            .unwrap_or_default()
            .trim()
            .to_ascii_lowercase();
        if let Some((_, name)) = TYPE_NAMES.iter().find(|(known, _)| *known == essence) {
            return Some((*name).to_owned());
        }
    }
    let name = file_name?;
    let (stem, extension) = name.rsplit_once('.')?;
    if stem.is_empty() || extension.is_empty() {
        return None;
    }
    let named = EXTENSION_NAMES
        .iter()
        .find(|(known, _)| known.eq_ignore_ascii_case(extension));
    Some(named.map_or_else(|| extension.to_uppercase(), |(_, name)| (*name).to_owned()))
}

fn attachment(
    client: &ApiClient,
    item: &Item,
    attachment: &hoard_api::Attachment,
) -> ViewerAttachment {
    ViewerAttachment {
        request: client.file_request(item.id, &attachment.blob),
        file_name: attachment.file_name.clone(),
        media_type: attachment.media_type.clone(),
    }
}

/// What a read of an item gives the viewer.
pub(super) struct Read {
    pub thumbnail: Option<Thumbnails>,
    pub file: Option<ViewerFile>,
    pub original: Option<ViewerOriginal>,
    pub subtitles: Vec<ViewerAttachment>,
    pub cover: Option<ViewerAttachment>,
    pub details: Details,
}

/// Whether `item` has a custom value for a key none of `fields` has.
pub(super) fn lacks_a_field(item: &Item, fields: &[Field]) -> bool {
    item.fields.iter().any(|value| {
        !fields
            .iter()
            .any(|f| f.key.eq_ignore_ascii_case(&value.key))
    })
}

/// The viewer's file, attachments and details from an item, `fields` being the custom
/// fields the library has and the user names of who added and last changed it.
pub(super) fn read(item: &Item, client: &ApiClient, fields: &[Field]) -> Read {
    let version = item.pages.first().and_then(|page| {
        page.versions
            .iter()
            .find(|version| version.is_default)
            .or_else(|| page.versions.first())
    });
    let file = version.map(|version| ViewerFile {
        request: client.file_request(item.id, &version.blob),
        file_name: version.file_name.clone(),
        media_type: version.media_type.clone(),
        type_name: type_name(version.media_type.as_deref(), version.file_name.as_deref()),
        size: version.size,
        width: version.width,
        height: version.height,
        duration_ms: version.duration_ms,
    });
    let thumbnail = version.map(|version| Thumbnails::of(client, item.id, &version.blob));
    let original = item
        .pages
        .first()
        .and_then(|page| page.versions.iter().find(|version| version.original))
        .map(|version| ViewerOriginal {
            request: client.file_request(item.id, &version.blob),
            file_name: version.file_name.clone(),
            media_type: version.media_type.clone(),
            type_name: type_name(version.media_type.as_deref(), version.file_name.as_deref()),
            size: version.size,
        });
    let with_role = |role: AttachmentRole| {
        item.attachments
            .iter()
            .filter(move |attachment| attachment.role == role)
    };
    let subtitles = with_role(AttachmentRole::Subtitles)
        .map(|a| attachment(client, item, a))
        .collect();
    let cover = with_role(AttachmentRole::Cover)
        .next()
        .map(|a| attachment(client, item, a));
    let details = Details {
        title: item.title.clone(),
        description: item.description.clone(),
        tags: item
            .tags
            .iter()
            .map(|tag| DetailsTag::new(tag.id, &tag.name, &tag.path))
            .collect(),
        collections: item
            .collections
            .iter()
            .map(|collection| DetailsCollection {
                id: collection.id.0,
                name: collection.name.clone(),
                path: collection.path.iter().map(path_step_collection).collect(),
            })
            .collect(),
        fields: details_fields(item, fields),
        files: DetailsFiles {
            kind: item.kind.into(),
            type_name: file.as_ref().and_then(|file| file.type_name.clone()),
            size: file.as_ref().map_or(0, |file| file.size),
            width: file.as_ref().and_then(|file| file.width),
            height: file.as_ref().and_then(|file| file.height),
            duration_ms: file.as_ref().and_then(|file| file.duration_ms),
            pages: item.pages.len() as u32,
            versions: item
                .pages
                .iter()
                .map(|page| page.versions.iter().filter(|v| !v.original).count() as u32)
                .sum(),
            attachments: item.attachments.len() as u32,
            original: original.as_ref().map(|original| DetailsOriginal {
                type_name: original.type_name.clone(),
                size: original.size,
            }),
        },
    };
    Read {
        thumbnail,
        file,
        original,
        subtitles,
        cover,
        details,
    }
}

fn path_step_tag(step: &hoard_api::TagRef) -> crate::grid::PathStep {
    crate::grid::PathStep {
        id: step.id.0,
        name: step.name.clone(),
    }
}

fn path_step_collection(step: &hoard_api::CollectionRef) -> crate::grid::PathStep {
    crate::grid::PathStep {
        id: step.id.0,
        name: step.name.clone(),
    }
}

/// Every field of `item` as the viewer lists it: `rating`, `artist`, `album`, `source`,
/// `date`, the custom fields in the order of `fields` (as `GET /api/fields` gives them), the
/// values of keys `fields` lacks, then `added` and `changed`. `fields` is empty when the
/// custom fields could not be read: each value is then typed from its JSON and cannot
/// be edited.
pub fn details_fields(item: &Item, fields: &[Field]) -> Vec<DetailsField> {
    let text = |value: &Option<String>| value.clone().map(FieldValue::Text);
    let mut out = settable_fields(fields, |key| match key {
        "rating" => item.rating.map(|value| FieldValue::Integer(value.into())),
        "artist" => text(&item.artist),
        "album" => text(&item.album),
        "source" => text(&item.source),
        "date" => item.content_at.map(FieldValue::Integer),
        custom => (item.fields.iter())
            .find(|value| value.key.eq_ignore_ascii_case(custom))
            .map(|value| value.value.clone()),
    });
    // A value of a field not known, because the fields could not be read, is typed by
    // its JSON.
    for value in &item.fields {
        if fields
            .iter()
            .any(|field| field.key.eq_ignore_ascii_case(&value.key))
        {
            continue;
        }
        let typed = untyped(&value.value);
        let kind = match typed {
            DetailsValue::Number { .. } => FieldKind::Number,
            DetailsValue::YesNo { .. } => FieldKind::YesNo,
            _ => FieldKind::Text,
        };
        out.push(DetailsField {
            key: value.key.clone(),
            name: None,
            kind,
            value: Some(typed),
            editable: false,
            choices: Vec::new(),
            link: None,
        });
    }
    for (key, ms, by) in [
        ("added", item.added_at, &item.added_by_name),
        ("changed", item.changed_at, &item.changed_by_name),
    ] {
        out.push(DetailsField {
            key: key.to_owned(),
            name: None,
            kind: FieldKind::Moment,
            value: Some(DetailsValue::Moment { ms, by: by.clone() }),
            editable: false,
            choices: Vec::new(),
            link: None,
        });
    }
    out
}

/// The fields a person sets, but for the title and the description, in the order of the
/// details: the built-in ones, then `fields`, the custom ones. `value` gives what is held
/// for a key. A field of a type this build does not know is left out.
pub(crate) fn settable_fields(
    fields: &[Field],
    value: impl Fn(&str) -> Option<FieldValue>,
) -> Vec<DetailsField> {
    let built_in = [
        ("rating", FieldKind::Rating),
        ("artist", FieldKind::Text),
        ("album", FieldKind::Text),
        ("source", FieldKind::Text),
        ("date", FieldKind::Date),
    ];
    let built_in = built_in.map(|(key, kind)| (key, kind, None));
    let custom = (fields.iter())
        .filter_map(|field| Some((&*field.key, FieldKind::of(field.r#type)?, Some(field))));
    (built_in.into_iter().chain(custom))
        .map(|(key, kind, field)| {
            let value = value(key).and_then(|value| typed(kind, &value));
            let opens = key == "source" || kind == FieldKind::Url;
            DetailsField {
                key: key.to_owned(),
                name: field.map(|field| field.name.clone()),
                kind,
                link: (value.as_ref().filter(|_| opens)).and_then(link_of_value),
                value,
                editable: true,
                choices: (field.iter().flat_map(|field| &field.choices))
                    .map(|choice| choice.name.clone())
                    .collect(),
            }
        })
        .collect()
}

/// The address a value opens: a text's or a web address's, by the rule of `link_of`.
pub(super) fn link_of_value(value: &DetailsValue) -> Option<String> {
    match value {
        DetailsValue::Text { value } | DetailsValue::Url { value } => link_of(value),
        _ => None,
    }
}

/// A value of a field not known, as its JSON says.
fn untyped(value: &FieldValue) -> DetailsValue {
    match value {
        FieldValue::Text(value) => DetailsValue::Text {
            value: value.clone(),
        },
        FieldValue::Number(value) => DetailsValue::Number { value: *value },
        FieldValue::Integer(value) => DetailsValue::Number {
            value: *value as f64,
        },
        FieldValue::Bool(value) => DetailsValue::YesNo { value: *value },
    }
}

/// A field's value as its kind says; `None` for a value that is not of it.
fn typed(kind: FieldKind, value: &FieldValue) -> Option<DetailsValue> {
    Some(match (kind, value) {
        (FieldKind::Text, FieldValue::Text(value)) => DetailsValue::Text {
            value: value.clone(),
        },
        (FieldKind::Url, FieldValue::Text(value)) => DetailsValue::Url {
            value: value.clone(),
        },
        (FieldKind::Number, FieldValue::Number(value)) => DetailsValue::Number { value: *value },
        (FieldKind::Number, FieldValue::Integer(value)) => DetailsValue::Number {
            value: *value as f64,
        },
        (FieldKind::Rating, FieldValue::Integer(value)) => DetailsValue::Rating {
            value: u8::try_from(*value).ok()?,
        },
        (FieldKind::Date, FieldValue::Integer(ms)) => DetailsValue::Date { ms: *ms },
        (FieldKind::YesNo, FieldValue::Bool(value)) => DetailsValue::YesNo { value: *value },
        (FieldKind::Choice, FieldValue::Text(name)) => DetailsValue::Choice { name: name.clone() },
        _ => return None,
    })
}
