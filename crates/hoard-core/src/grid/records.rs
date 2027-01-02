//! What the grid view-model gives a platform: records and errors of its own, converted
//! from `hoard-api` types (docs/design/core.md, "What lives in the core").

use std::fmt;

use hoard_api::{
    BUILT_IN_KEYS, CollectionKind, ErrorCode, Field, FieldType, FieldValue, ItemId, Kind, MoveTo,
    Sort,
};

use crate::api::{ApiClient, ClientError, ThumbnailSize};
use crate::http::{HttpError, HttpRequest};
use crate::query::QueryCheck;
use crate::runtime::TaskFailed;
use crate::shell::{Place, ShellCollectionKind};
use crate::viewer::{DetailsTag, DetailsValue, FieldKind};

/// How a grid is ordered.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum GridOrder {
    /// By a field's value, built-in or custom, its key as the library spells it.
    Field { key: String, descending: bool },
    /// Shuffled: the same order for the same seed.
    Random { seed: u32 },
    /// A regular collection's own order.
    Collection,
    /// When an item was trashed: only in the Trash.
    Trashed { descending: bool },
}

impl From<Sort> for GridOrder {
    fn from(sort: Sort) -> Self {
        match sort {
            Sort::Field { key, descending } => GridOrder::Field { key, descending },
            Sort::Random { seed } => GridOrder::Random { seed },
            Sort::Collection => GridOrder::Collection,
            Sort::Trashed { descending } => GridOrder::Trashed { descending },
        }
    }
}

impl From<GridOrder> for Sort {
    fn from(order: GridOrder) -> Self {
        match order {
            GridOrder::Field { key, descending } => Sort::Field { key, descending },
            GridOrder::Random { seed } => Sort::Random { seed },
            GridOrder::Collection => Sort::Collection,
            GridOrder::Trashed { descending } => Sort::Trashed { descending },
        }
    }
}

/// Where a step takes items in an order changed by hand.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum Step {
    /// Before the item that precedes the first of them.
    Earlier,
    /// After the item that follows the last of them.
    Later,
    ToStart,
    ToEnd,
}

impl From<Step> for MoveTo {
    fn from(step: Step) -> MoveTo {
        match step {
            Step::Earlier => MoveTo::Earlier,
            Step::Later => MoveTo::Later,
            Step::ToStart => MoveTo::Start,
            Step::ToEnd => MoveTo::End,
        }
    }
}

/// What a field's values are, for offering sorts and showing values.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum SortKind {
    Text,
    Number,
    Date,
    Url,
    Choice,
    YesNo,
    User,
    Kind,
    Size,
    Duration,
    /// A type this build does not know.
    Other,
}

/// A field a grid can be sorted by.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct SortField {
    /// As the library spells it.
    pub key: String,
    /// A custom field's name; `None` for a built-in key, which the app names.
    pub name: Option<String>,
    pub kind: SortKind,
}

/// The kind of values a built-in key has.
fn built_in_kind(key: &str) -> SortKind {
    match key {
        "title" | "description" | "artist" | "album" | "source" | "type" => SortKind::Text,
        "rating" | "width" | "height" | "pages" => SortKind::Number,
        "date" | "added" | "changed" => SortKind::Date,
        "added_by" | "changed_by" => SortKind::User,
        "kind" => SortKind::Kind,
        "size" => SortKind::Size,
        "duration" => SortKind::Duration,
        _ => SortKind::Other,
    }
}

/// Every built-in key, in the design's order, then the custom `fields` in the server's.
pub(super) fn sortable(fields: &[Field]) -> Vec<SortField> {
    let built_in = BUILT_IN_KEYS.iter().map(|key| SortField {
        key: (*key).to_owned(),
        name: None,
        kind: built_in_kind(key),
    });
    let custom = fields.iter().map(|field| SortField {
        key: field.key.clone(),
        name: Some(field.name.clone()),
        kind: match field.r#type {
            FieldType::Text => SortKind::Text,
            FieldType::Number => SortKind::Number,
            FieldType::Date => SortKind::Date,
            FieldType::Url => SortKind::Url,
            FieldType::Choice => SortKind::Choice,
            FieldType::YesNo => SortKind::YesNo,
            FieldType::Unknown => SortKind::Other,
        },
    });
    built_in.chain(custom).collect()
}

/// A step of a collection's or tag's path.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct PathStep {
    pub id: i64,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum GridStatus {
    /// Nothing is known yet.
    Loading,
    Ready,
    /// The place holds nothing.
    Empty {
        kind: EmptyKind,
    },
    Failed {
        reason: GridFailure,
        can_retry: bool,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum EmptyKind {
    /// All has nothing: the library is empty.
    Library,
    /// Any other place has nothing.
    Place,
    /// A search matches nothing; `scoped` when it was limited to the place.
    NoMatches { scoped: bool },
}

/// Why a place could not be read.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum GridFailure {
    /// The server could not be reached.
    NoAnswer,
    /// The place is no more (a 404).
    Gone,
    /// A 403.
    NotAllowed,
    /// A 401: the server no longer knows this device, or a machine that has its address on
    /// this network says so.
    DeviceRevoked,
    /// A smart collection's saved query is invalid.
    SavedQueryWrong,
    Refused {
        status: u16,
        detail: String,
    },
    Failed {
        detail: String,
    },
}

impl GridFailure {
    /// Whether the same read may work if asked again.
    pub(crate) fn can_retry(&self) -> bool {
        matches!(
            self,
            GridFailure::NoAnswer | GridFailure::DeviceRevoked | GridFailure::Failed { .. }
        )
    }
}

impl From<ClientError> for GridFailure {
    fn from(error: ClientError) -> Self {
        match error {
            ClientError::Refused {
                code: ErrorCode::InvalidQuery,
                ..
            } => GridFailure::SavedQueryWrong,
            ClientError::Refused { status: 404, .. } => GridFailure::Gone,
            ClientError::Refused { status: 403, .. } => GridFailure::NotAllowed,
            ClientError::Refused { status: 401, .. } => GridFailure::DeviceRevoked,
            ClientError::Refused { status, .. } => GridFailure::Refused {
                status,
                detail: error.to_string(),
            },
            ClientError::NoAnswer { .. }
            | ClientError::Http(
                HttpError::Connect { .. }
                | HttpError::Timeout { .. }
                | HttpError::ConnectionLost { .. },
            ) => GridFailure::NoAnswer,
            other => GridFailure::Failed {
                detail: other.to_string(),
            },
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum ChildKind {
    Regular,
    Smart,
    Tag,
    /// A kind this build does not know.
    Other,
}

impl From<CollectionKind> for ChildKind {
    fn from(kind: CollectionKind) -> Self {
        match ShellCollectionKind::from(kind) {
            ShellCollectionKind::Regular => ChildKind::Regular,
            ShellCollectionKind::Smart => ChildKind::Smart,
            ShellCollectionKind::Other => ChildKind::Other,
        }
    }
}

/// What an item is: one of the four kinds the library takes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum ItemKind {
    Image,
    Animation,
    Video,
    Audio,
    /// Only what a kind this build does not know becomes; a newer server sent it.
    Other,
}

impl From<Kind> for ItemKind {
    fn from(kind: Kind) -> Self {
        match kind {
            Kind::Image => ItemKind::Image,
            Kind::Animation => ItemKind::Animation,
            Kind::Video => ItemKind::Video,
            Kind::Audio => ItemKind::Audio,
            Kind::Unknown => ItemKind::Other,
        }
    }
}

/// A collection or tag inside the place.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct GridChild {
    pub id: i64,
    pub name: String,
    pub kind: ChildKind,
    pub item_count: Option<u64>,
}

/// The requests for an item's thumbnails, which the app's image loader sends.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct Thumbnails {
    /// 256 pixels.
    pub small: HttpRequest,
    /// 512 pixels.
    pub large: HttpRequest,
}

impl Thumbnails {
    /// Gives both the address now in use; whether that changed them.
    pub(crate) fn readdress(&mut self, client: &ApiClient) -> bool {
        let small = client.readdress(&mut self.small);
        client.readdress(&mut self.large) || small
    }

    /// Those of the item `id` whose file is `blob`.
    pub(crate) fn of(client: &ApiClient, id: ItemId, blob: &str) -> Thumbnails {
        Thumbnails {
            small: client.thumbnail_request(id, blob, ThumbnailSize::Small),
            large: client.thumbnail_request(id, blob, ThumbnailSize::Large),
        }
    }
}

/// An item's value for the grid's sort key.
#[derive(Debug, Clone, PartialEq, uniffi::Enum)]
pub enum SortValue {
    Text { value: String },
    Integer { value: i64 },
    Number { value: f64 },
    Yes { value: bool },
}

impl From<FieldValue> for SortValue {
    fn from(value: FieldValue) -> Self {
        match value {
            FieldValue::Bool(value) => SortValue::Yes { value },
            FieldValue::Integer(value) => SortValue::Integer { value },
            FieldValue::Number(value) => SortValue::Number { value },
            FieldValue::Text(value) => SortValue::Text { value },
        }
    }
}

/// An item as a grid shows it.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct GridItem {
    pub id: String,
    pub kind: ItemKind,
    /// The title, else the file name.
    pub title: Option<String>,
    pub duration_ms: Option<u64>,
    pub page_count: u32,
    /// Whether the item's file was converted on adding, with the file as it was added
    /// kept beside it.
    pub has_original: bool,
    /// Whether the item is sensitive. Only someone who sees sensitive items is ever given
    /// a sensitive one.
    pub sensitive: bool,
    /// `None` for an item with no page.
    pub thumbnail: Option<Thumbnails>,
    pub sort_value: Option<SortValue>,
}

impl GridItem {
    pub(super) fn from_api(item: hoard_api::GridItem, client: &ApiClient) -> GridItem {
        let thumbnail = item
            .file
            .as_deref()
            .map(|blob| Thumbnails::of(client, item.id, blob));
        GridItem {
            id: item.id.to_string(),
            kind: item.kind.into(),
            title: item.title.or(item.file_name),
            duration_ms: item.duration_ms,
            page_count: item.page_count,
            has_original: item.has_original,
            sensitive: item.sensitive,
            thumbnail,
            sort_value: item.sort_value.map(Into::into),
        }
    }
}

/// What the grid has at one position.
#[derive(Debug, Clone, PartialEq, uniffi::Enum)]
pub enum Tile {
    /// Not loaded yet.
    Waiting,
    Child {
        child: GridChild,
    },
    Item {
        item: GridItem,
    },
}

impl Tile {
    /// Gives an item's thumbnails the address now in use; whether that changed them.
    pub(super) fn readdress(&mut self, client: &ApiClient) -> bool {
        match self {
            Tile::Item {
                item:
                    GridItem {
                        thumbnail: Some(thumbnail),
                        ..
                    },
            } => thumbnail.readdress(client),
            _ => false,
        }
    }
}

/// What a grid shows of its place, apart from the tiles.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct GridState {
    pub place: Place,
    /// A collection's or tag's name; `None` elsewhere and until read.
    pub name: Option<String>,
    /// The ancestors from the top level, nearest last.
    pub path: Vec<PathStep>,
    /// A collection's kind, once read.
    pub collection_kind: Option<ShellCollectionKind>,
    /// `None` until known; `Some(0)` at once where the place has none.
    pub children_count: Option<u64>,
    pub item_count: Option<u64>,
    pub status: GridStatus,
    /// The order in force: the server's answer, else what was asked.
    pub order: Option<GridOrder>,
    pub default_order: Option<GridOrder>,
    pub sortable: Vec<SortField>,
    /// Whether `GridOrder::Collection` is offered: in a regular collection.
    pub own_order: bool,
    /// Whether `GridOrder::Trashed` is offered: in the Trash.
    pub trashed_order: bool,
    /// Something may have changed that the grid did not reload for; `reload()` clears it.
    pub may_have_changed: bool,
    /// A reload asked for by `reload()` is under way: true from that call until the reads
    /// it started have all answered, or one has failed. No other cause sets it.
    pub refreshing: bool,
    /// Rises whenever a loaded tile changes.
    pub tiles_version: u64,
    /// Whether the place can be searched: not the Trash.
    pub searchable: bool,
    /// Whether a search here may be limited to the place, with a switch to widen it: in
    /// the Inbox, a collection and a tag. Elsewhere a search is of the whole library.
    pub scoped_search: bool,
    /// The search last set; `None` while the grid shows its place.
    pub search: Option<SearchView>,
    /// `None` while nothing is being selected. `Some` with a count of 0 is the mode begun
    /// with nothing selected yet.
    pub selection: Option<SelectionState>,
    /// In the Trash, for someone who may empty it: it holds items hidden from them.
    pub unseen: bool,
}

/// What a grid's selection holds: one kind, never both.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum Selecting {
    Nothing,
    Items,
    Collections,
}

/// What is selected in a grid, apart from which tiles. `everything`, `size`, `sensitive` and
/// `summary` are of items: for collections they are false, `Fits`, `None` and `None`.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct SelectionState {
    /// What is selected, which `count` counts. `Nothing` while the count is 0.
    pub holds: Selecting,
    /// The collections picked; or the items picked; or, with `everything`, the grid's count
    /// less those taken out.
    pub count: u64,
    /// Everything in the result is selected, less what was taken out again.
    pub everything: bool,
    /// What is at the tiles of a range that were not loaded is still being read; or, of
    /// collections, the place's children are, which show whether each is still there: act on
    /// them once it is false.
    pub reading: bool,
    /// A range could not be read as the person made it, and was given up, or a collection
    /// selected was not found again. True until the next call that changes the selection.
    pub range_lost: bool,
    /// What acting on a selection of this size takes.
    pub size: SelectionSize,
    /// Whether the selected items are sensitive, as far as the grid knows.
    pub sensitive: SelectedSensitive,
    /// Rises with every change of what is selected: a list asks `selected_in` and
    /// `selected_children_in` again.
    pub version: u64,
    /// What the items have in common, while [`GridModel::summarise_selection`] keeps it.
    ///
    /// [`GridModel::summarise_selection`]: super::GridModel::summarise_selection
    pub summary: SelectionSummaryState,
}

/// How far the summary of a selection is.
#[derive(Debug, Clone, PartialEq, uniffi::Enum)]
pub enum SelectionSummaryState {
    /// Nobody asked, or nothing is selected, or more than a request can name.
    None,
    /// Being read for the first time, or again after the selection changed: what is in
    /// common is not known.
    Reading,
    Ready {
        summary: SelectionSummary,
    },
    /// It, the library's fields or a range of the selection could not be read.
    Failed {
        can_retry: bool,
    },
}

/// What the items of a selection have in common.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct SelectionSummary {
    /// Those the library has and shows this device.
    pub count: u64,
    /// The tags every selected item carries, by name.
    pub tags: Vec<DetailsTag>,
    /// A row for each field a person sets, in the order of one item's details, without the
    /// title and the description.
    pub fields: Vec<SummaryField>,
}

/// What the items of a selection hold in one field.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct SummaryField {
    pub key: String,
    /// `None` for a built-in field, which the app names, as in `DetailsField`.
    pub name: Option<String>,
    /// For a value every item shares: where it opens, as `DetailsField::link`.
    pub link: Option<String>,
    pub kind: FieldKind,
    /// A choice field's choices by name, in the field's order; empty otherwise.
    pub choices: Vec<String>,
    pub held: Held,
}

/// Whether the items of a selection hold one value in a field.
#[derive(Debug, Clone, PartialEq, uniffi::Enum)]
pub enum Held {
    /// No item has a value.
    None,
    Same {
        value: DetailsValue,
    },
    /// The items differ, one that has no value from one that has.
    Mixed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum SelectionSize {
    /// The library answers the items it changed, so the change can be undone.
    Fits,
    /// "Everything", of more items than a request can name: it can be changed, and cannot
    /// be undone. An app asks first.
    BeyondUndo,
    /// A set of more IDs than a request can name: it cannot be acted on.
    TooMany,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum SelectedSensitive {
    None,
    All,
    /// Some are and some are not, or the grid does not know every item.
    SomeOrUnknown,
}

/// Tiles next to each other: `count` of them from the position `first`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Record)]
pub struct Run {
    pub first: u64,
    pub count: u64,
}

/// A search to run: the query text and where to run it.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct GridSearch {
    pub text: String,
    /// The whole library rather than the place and everything beneath it. Ignored where
    /// the place has no scope switch.
    pub everywhere: bool,
}

/// The search a grid was set to.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct SearchView {
    pub text: String,
    /// As in force: true wherever the place has no scope switch.
    pub everywhere: bool,
    /// The mistakes of `text`, the last text set. While it is not `Good` the tiles are
    /// those of the last good result.
    pub check: QueryCheck,
    /// How far `text` has been answered.
    pub answer: SearchAnswer,
    /// Whether the tiles and counts are a search's results, this text's or an earlier
    /// one's on the same grid, rather than the place's.
    pub results_shown: bool,
}

/// How far the text of a search has been answered.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum SearchAnswer {
    /// The text is not good, so nothing is read: see `check`.
    Unread,
    /// Its first read is out.
    Reading,
    /// Its results are shown.
    Results,
    /// The library found mistakes in it: `check` holds them.
    Refused,
    /// Its first read failed: the status says why.
    Failed,
}

/// A search a library kept, to offer again.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct RecentSearch {
    pub text: String,
    /// The place it was made in.
    pub place: Place,
    /// Whether it was of the whole library, as in force.
    pub everywhere: bool,
}

/// Why a command on a grid failed.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Error)]
pub enum GridError {
    NoLibrary,
    /// The order is not one this place offers.
    OrderNotOffered,
    /// The place cannot be searched: the Trash.
    SearchNotOffered,
    Failed {
        detail: String,
    },
}

impl fmt::Display for GridError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            GridError::NoLibrary => write!(f, "there is no library"),
            GridError::OrderNotOffered => write!(f, "the place does not offer that order"),
            GridError::SearchNotOffered => write!(f, "the place cannot be searched"),
            GridError::Failed { detail } => write!(f, "failed: {detail}"),
        }
    }
}

impl std::error::Error for GridError {}

impl From<TaskFailed> for GridError {
    fn from(failed: TaskFailed) -> Self {
        GridError::Failed {
            detail: failed.to_string(),
        }
    }
}

#[cfg(test)]
mod tests {
    use hoard_api::FieldId;

    use super::*;

    #[test]
    fn every_built_in_key_is_listed_in_order_then_the_custom_fields() {
        let fields = [Field {
            id: FieldId(1),
            key: "mood".into(),
            name: "Mood".into(),
            r#type: FieldType::Choice,
            choices: vec![],
        }];
        let listed = sortable(&fields);
        let keys: Vec<_> = listed.iter().map(|f| f.key.as_str()).collect();
        let mut expected: Vec<_> = BUILT_IN_KEYS.to_vec();
        expected.push("mood");
        assert_eq!(keys, expected);
        assert!(listed.iter().all(|f| f.kind != SortKind::Other));
        assert_eq!(listed[0].name, None);
        let last = listed.last().unwrap();
        assert_eq!(
            (last.name.as_deref(), last.kind),
            (Some("Mood"), SortKind::Choice)
        );
        let kind_of = |key: &str| listed.iter().find(|f| f.key == key).unwrap().kind;
        assert_eq!(kind_of("added_by"), SortKind::User);
        assert_eq!(kind_of("pages"), SortKind::Number);
        assert_eq!(kind_of("size"), SortKind::Size);
    }

    #[test]
    fn an_order_goes_to_the_servers_sort_and_back() {
        for order in [
            GridOrder::Field {
                key: "title".into(),
                descending: false,
            },
            GridOrder::Random { seed: 7 },
            GridOrder::Collection,
            GridOrder::Trashed { descending: true },
        ] {
            let sort = Sort::from(order.clone());
            assert_eq!(
                GridOrder::from(sort.to_string().parse::<Sort>().unwrap()),
                order
            );
        }
    }

    #[test]
    fn a_failure_is_read_from_the_status_and_the_code() {
        let refused = |status, code| ClientError::Refused {
            status,
            code,
            message: String::new(),
            mistakes: vec![],
            collection: None,
            tag: None,
        };
        assert_eq!(
            GridFailure::from(refused(404, ErrorCode::NotFound)),
            GridFailure::Gone
        );
        assert_eq!(
            GridFailure::from(refused(400, ErrorCode::InvalidQuery)),
            GridFailure::SavedQueryWrong
        );
        assert_eq!(
            GridFailure::from(refused(401, ErrorCode::Unauthenticated)),
            GridFailure::DeviceRevoked
        );
        assert!(GridFailure::NoAnswer.can_retry());
        assert!(GridFailure::DeviceRevoked.can_retry());
        assert!(!GridFailure::Gone.can_retry());
    }
}
