//! Where the content is and how it got there, with no GTK: the places, the path bar's
//! parts and the count above the grid, the history, and the sidebar's row that follows
//! (docs/design/gnome.md, Navigation; docs/design/gnome-screens.md, The row above the
//! grid).

use hoard_core::grid::{ChildKind, GridChild, GridFailure, GridStatus, PathStep};
use hoard_core::shell::Place;

use crate::strings;

/// The sidebar's row that a place belongs to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Top {
    All,
    Inbox,
    Tags,
    Trash,
    Collection(i64),
}

/// Where the content is. `name` and `path` are provisional until the grid's state gives
/// them: a folder tile gives the child's name and the current path with the current
/// place appended, the sidebar its row's name and an empty path.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Location {
    pub place: Place,
    pub name: Option<String>,
    pub path: Vec<PathStep>,
    /// `None` only for a collection restored at start, whose path is unread.
    pub top: Option<Top>,
}

impl Location {
    /// The Location of `place` with what is known of it: `name` and `path` as given,
    /// the top from them.
    pub fn new(place: Place, name: Option<String>, path: Vec<PathStep>) -> Location {
        let top = top_of(place, name.is_some(), &path);
        Location {
            place,
            name,
            path,
            top,
        }
    }

    /// Whether the place's own name, and with it its path, is still unread: a collection
    /// or tag restored at start, or opened from one.
    fn unread(&self) -> bool {
        matches!(self.place, Place::Collection { .. } | Place::Tag { .. }) && self.name.is_none()
    }
}

/// The location a folder tile `child` opens from `here`: under it, so with its path and
/// its name appended to the path. While `here` is unread its path is not known, so the
/// child's is not, nor its row if it is a collection.
pub fn child_location(here: &Location, child: &GridChild) -> Location {
    let place = child_place(child);
    let name = Some(child.name.clone());
    if here.unread() {
        let top = match place {
            Place::Tag { .. } => Some(Top::Tags),
            _ => None,
        };
        return Location {
            place,
            name,
            path: Vec::new(),
            top,
        };
    }
    let mut path = here.path.clone();
    if let (Place::Collection { id } | Place::Tag { id }, Some(parent)) = (here.place, &here.name) {
        path.push(PathStep {
            id,
            name: parent.clone(),
        });
    }
    Location::new(place, name, path)
}

/// The location of the place that holds `here`; none at a top level, or while unread.
pub fn up_location(here: &Location) -> Option<Location> {
    let target = parent(here.place, here.name.is_some(), &here.path)?;
    let (name, path) = match here.path.split_last() {
        Some((last, rest)) => (Some(last.name.clone()), rest.to_vec()),
        None => (None, Vec::new()),
    };
    Some(Location::new(target, name, path))
}

/// What a state does to a place restored from the last run, which waits to be found: it
/// is `Replace`d by All when the place is gone or not for this person, and `Done` once
/// the place is read, or fails in another way; a place not yet answered, or whose server
/// could not be reached, `Wait`s.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Restored {
    Wait,
    Replace,
    Done,
}

pub fn restored_by(status: &GridStatus) -> Restored {
    match status {
        GridStatus::Loading => Restored::Wait,
        GridStatus::Failed {
            reason: GridFailure::NoAnswer,
            ..
        } => Restored::Wait,
        GridStatus::Failed {
            reason: GridFailure::Gone | GridFailure::NotAllowed,
            ..
        } => Restored::Replace,
        GridStatus::Ready | GridStatus::Empty { .. } | GridStatus::Failed { .. } => Restored::Done,
    }
}

/// The sidebar's row of `place`; `read` is whether the place's info is read (a
/// collection's or tag's name is known), `path` its ancestors, nearest last.
pub fn top_of(place: Place, read: bool, path: &[PathStep]) -> Option<Top> {
    match place {
        Place::All => Some(Top::All),
        Place::Inbox => Some(Top::Inbox),
        Place::Tags | Place::Tag { .. } => Some(Top::Tags),
        Place::Collection { id } => {
            if !read {
                return None;
            }
            Some(Top::Collection(path.first().map_or(id, |step| step.id)))
        }
        Place::Trash => Some(Top::Trash),
        // Never shown by the GNOME app.
        Place::Collections => None,
    }
}

/// The place that holds `place`: a nested collection's or tag's nearest ancestor, a
/// top-level tag's is Tags; none for anything else, and none while unread.
pub fn parent(place: Place, read: bool, path: &[PathStep]) -> Option<Place> {
    if !read {
        return None;
    }
    match place {
        Place::Collection { .. } => path.last().map(|step| Place::Collection { id: step.id }),
        Place::Tag { .. } => Some(
            path.last()
                .map_or(Place::Tags, |step| Place::Tag { id: step.id }),
        ),
        _ => None,
    }
}

/// The place a folder tile opens.
pub fn child_place(child: &GridChild) -> Place {
    match child.kind {
        ChildKind::Tag => Place::Tag { id: child.id },
        ChildKind::Regular | ChildKind::Smart | ChildKind::Other => {
            Place::Collection { id: child.id }
        }
    }
}

/// One part of the path bar.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PathPart {
    pub place: Place,
    pub name: String,
    pub icon: &'static str,
    /// The ancestors of this part's place, to go there with.
    pub path: Vec<PathStep>,
}

const FOLDER: &str = "collection-symbolic";
const TAG: &str = "tag-symbolic";

/// The parts of the path bar for `place`, from the top-level place to it: empty for All
/// and the Inbox; "Tags" first for a tag and at the Tags top level.
pub fn path_parts(place: Place, name: Option<&str>, path: &[PathStep]) -> Vec<PathPart> {
    let tags = || PathPart {
        place: Place::Tags,
        name: strings::place_tags().to_owned(),
        icon: TAG,
        path: Vec::new(),
    };
    let steps = |icon: &'static str, step_place: fn(i64) -> Place| {
        path.iter().enumerate().map(move |(index, step)| PathPart {
            place: step_place(step.id),
            name: step.name.clone(),
            icon,
            path: path[..index].to_vec(),
        })
    };
    let current = |icon| PathPart {
        place,
        name: name.unwrap_or_default().to_owned(),
        icon,
        path: path.to_vec(),
    };
    match place {
        Place::Tags => vec![tags()],
        Place::Tag { .. } => {
            let mut parts = vec![tags()];
            parts.extend(steps(TAG, |id| Place::Tag { id }));
            parts.push(current(TAG));
            parts
        }
        Place::Collection { .. } => {
            let mut parts: Vec<_> = steps(FOLDER, |id| Place::Collection { id }).collect();
            parts.push(current(FOLDER));
            parts
        }
        Place::All | Place::Inbox | Place::Trash | Place::Collections => Vec::new(),
    }
}

/// How many of the leading parts fold into the "…" button so that the path fits `room`:
/// the parts `widths` wide, the button `ellipsis`, a separator `separator`. Never the last
/// two; when even that does not fit, as many as may.
pub fn fold(widths: &[i32], ellipsis: i32, separator: i32, room: i32) -> usize {
    let most = widths.len().saturating_sub(2);
    for folded in 0..=most {
        let rest = &widths[folded..];
        let mut total: i32 = rest.iter().sum::<i32>() + separator * (rest.len() as i32 - 1);
        if folded > 0 {
            total += ellipsis + separator;
        }
        if total <= room {
            return folded;
        }
    }
    most
}

/// Whether the count stands at the start of the row above the grid, in place of the path:
/// in the Trash, which has none.
pub fn count_leads(place: Place) -> bool {
    place == Place::Trash
}

/// Whether the path and the count both fit `room`, `spacing` apart.
pub fn fits(path: i32, count: i32, spacing: i32, room: i32) -> bool {
    path + spacing + count <= room
}

/// The count above the grid: "3 collections, 214 items" in a collection, "3 tags, 214
/// items" in a tag, "1240 tags" at the top level of Tags, "214 items" in the Trash. A part that is zero or not yet
/// known is left out; `narrow` gives the items alone (the tags, at the top level). None
/// where there is nothing to say.
pub fn count_text(
    place: Place,
    children: Option<u64>,
    items: Option<u64>,
    unseen: bool,
    narrow: bool,
) -> Option<String> {
    let children = children.filter(|count| *count > 0);
    let items = items.filter(|count| *count > 0);
    match place {
        // With what is hidden from the person said, however narrow.
        Place::Trash if unseen => Some(items.map_or_else(
            || strings::hidden_items().to_owned(),
            strings::count_items_and_hidden,
        )),
        Place::Trash => items.map(strings::count_items),
        Place::Tags => children.map(strings::count_tags),
        Place::Collection { .. } | Place::Tag { .. } => {
            let items = items.map(strings::count_items);
            let children = if narrow {
                None
            } else if matches!(place, Place::Tag { .. }) {
                children.map(strings::count_tags)
            } else {
                children.map(strings::count_collections)
            };
            match (children, items) {
                (Some(children), Some(items)) => Some(strings::count_both(&children, &items)),
                (children, items) => children.or(items),
            }
        }
        _ => None,
    }
}

/// The places visited, to go back and forward over. `E` is what a visit keeps to return
/// to.
#[derive(Debug)]
pub struct History<E> {
    back: Vec<E>,
    forward: Vec<E>,
}

impl<E> Default for History<E> {
    fn default() -> Self {
        History {
            back: Vec::new(),
            forward: Vec::new(),
        }
    }
}

impl<E> History<E> {
    /// The most places kept to go back to.
    pub const LIMIT: usize = 20;

    /// Goes somewhere new, leaving `leaving`: what could be gone forward to is lost.
    pub fn visit(&mut self, leaving: E) {
        self.forward.clear();
        self.push_back(leaving);
    }

    fn push_back(&mut self, entry: E) {
        self.back.push(entry);
        if self.back.len() > Self::LIMIT {
            self.back.remove(0);
        }
    }

    /// Goes back, leaving `current` to go forward to; `Err(current)` when there is no
    /// place to go back to.
    pub fn back(&mut self, current: E) -> Result<E, E> {
        match self.back.pop() {
            Some(entry) => {
                self.forward.push(current);
                Ok(entry)
            }
            None => Err(current),
        }
    }

    /// Goes forward again, leaving `current` to go back to; `Err(current)` when there is
    /// none.
    pub fn forward(&mut self, current: E) -> Result<E, E> {
        match self.forward.pop() {
            Some(entry) => {
                self.push_back(current);
                Ok(entry)
            }
            None => Err(current),
        }
    }

    /// The place went back to next, none with no history.
    pub fn newest_back(&self) -> Option<&E> {
        self.back.last()
    }

    /// Drops the places `keep` does not want, behind and ahead.
    pub fn retain(&mut self, keep: impl Fn(&E) -> bool) {
        self.back.retain(&keep);
        self.forward.retain(&keep);
    }

    pub fn can_back(&self) -> bool {
        !self.back.is_empty()
    }

    pub fn can_forward(&self) -> bool {
        !self.forward.is_empty()
    }
}

/// A place the content was at, to come back to: where it was, the grid's model that keeps
/// what it had read, and where the view was.
#[derive(Debug)]
pub struct Visit<G, K> {
    pub location: Location,
    pub grid: G,
    pub kept: K,
    /// The tile and the id of the item the viewer was on when the place was left through
    /// one of its chips: coming back opens the viewer on it again.
    pub viewing: Option<(u64, String)>,
}

/// Goes somewhere new, leaving `leaving`, which keeps `viewing` if the viewer was open.
pub fn record_visit<G, K>(
    history: &mut History<Visit<G, K>>,
    mut leaving: Visit<G, K>,
    viewing: Option<(u64, String)>,
) {
    leaving.viewing = viewing;
    history.visit(leaving);
}

/// How far from its old tile a viewer's item is looked for when the grid has changed.
pub const REOPEN_REACH: u64 = 100;

/// Where the viewer is opened again.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reopen {
    /// Over the grid, at this tile.
    At(u64),
    /// By itself, with no previous or next: the item is no longer near.
    ById,
}

/// Where to reopen the viewer on the item `id`, which was at `tile`: there if it still
/// is, else the nearest tile within [`REOPEN_REACH`] that holds it, else by its id.
/// `id_at` is the id of the item at a tile, none for a folder, a tile not loaded or past
/// the end.
pub fn reopen_at(tile: u64, id: &str, id_at: impl Fn(u64) -> Option<String>) -> Reopen {
    let holds = |at: u64| id_at(at).as_deref() == Some(id);
    for distance in 0..=REOPEN_REACH {
        if holds(tile + distance) {
            return Reopen::At(tile + distance);
        }
        if distance > 0 && tile >= distance && holds(tile - distance) {
            return Reopen::At(tile - distance);
        }
    }
    Reopen::ById
}

/// The first tile to keep as the last shown, for the shell: the grid's own, but while it
/// shows a search the position of the place the search started in (the newest back entry,
/// when it is the same place), else the top.
pub fn position_to_keep(
    searching: bool,
    shown: u64,
    newest_back: Option<(Place, u64)>,
    place: Place,
) -> u64 {
    if !searching {
        return shown;
    }
    match newest_back {
        Some((back, position)) if back == place => position,
        _ => 0,
    }
}

/// Whether a change of the sidebar's row that the person did not make (a collection
/// gone, or renamed) moves the content: only to another row. A rename keeps the content
/// where it is; so does a location whose top is not yet known.
pub fn follows_unprompted(location_top: Option<Top>, row: Top) -> bool {
    matches!(location_top, Some(top) if top != row)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_search_keeps_the_position_of_the_place_it_started_in() {
        let here = Place::Inbox;
        assert_eq!(position_to_keep(false, 7, Some((here, 3)), here), 7);
        assert_eq!(position_to_keep(true, 7, Some((here, 3)), here), 3);
        assert_eq!(position_to_keep(true, 7, Some((Place::All, 3)), here), 0);
        assert_eq!(position_to_keep(true, 7, None, here), 0);
    }

    fn child(id: i64, kind: ChildKind) -> GridChild {
        GridChild {
            id,
            name: format!("child {id}"),
            kind,
            item_count: None,
        }
    }

    #[test]
    fn a_child_opens_under_the_place_shown() {
        let here = Location::new(
            Place::Collection { id: 3 },
            Some("Hands".into()),
            vec![step(1, "Reference"), step(2, "Anatomy")],
        );
        let opened = child_location(&here, &child(4, ChildKind::Regular));
        assert_eq!(opened.place, Place::Collection { id: 4 });
        assert_eq!(opened.name.as_deref(), Some("child 4"));
        assert_eq!(
            opened.path,
            vec![step(1, "Reference"), step(2, "Anatomy"), step(3, "Hands")]
        );
        assert_eq!(opened.top, Some(Top::Collection(1)));
        // From a top-level tag, and from Tags.
        let tags = Location::new(Place::Tags, None, Vec::new());
        let opened = child_location(&tags, &child(7, ChildKind::Tag));
        assert_eq!(opened.path, Vec::new());
        assert_eq!(opened.top, Some(Top::Tags));
        // A collection that is a top level opens a child whose top is itself.
        let top = Location::new(
            Place::Collection { id: 1 },
            Some("Reference".into()),
            vec![],
        );
        let opened = child_location(&top, &child(2, ChildKind::Smart));
        assert_eq!(opened.path, vec![step(1, "Reference")]);
        assert_eq!(opened.top, Some(Top::Collection(1)));
    }

    #[test]
    fn a_child_of_a_place_not_yet_read_has_no_row_until_it_is() {
        // Restored at start: the place, but not its name or path.
        let here = Location::new(Place::Collection { id: 3 }, None, Vec::new());
        assert_eq!(here.top, None);
        let opened = child_location(&here, &child(4, ChildKind::Regular));
        assert_eq!(opened.path, Vec::new());
        assert_eq!(opened.top, None, "not itself: it is not a top");
        let opened = child_location(&here, &child(9, ChildKind::Tag));
        assert_eq!(opened.top, Some(Top::Tags));
    }

    #[test]
    fn up_is_the_location_of_the_parent() {
        let here = Location::new(
            Place::Collection { id: 3 },
            Some("Hands".into()),
            vec![step(1, "Reference"), step(2, "Anatomy")],
        );
        let up = up_location(&here).expect("a parent");
        assert_eq!(up.place, Place::Collection { id: 2 });
        assert_eq!(up.name.as_deref(), Some("Anatomy"));
        assert_eq!(up.path, vec![step(1, "Reference")]);
        assert_eq!(up.top, Some(Top::Collection(1)));
        // A top-level tag goes to Tags, which has no name.
        let tag = Location::new(Place::Tag { id: 5 }, Some("figure".into()), vec![]);
        let up = up_location(&tag).expect("Tags");
        assert_eq!((up.place, up.name), (Place::Tags, None));
        // None at a top level, or unread.
        let top = Location::new(
            Place::Collection { id: 1 },
            Some("Reference".into()),
            vec![],
        );
        assert_eq!(up_location(&top), None);
        assert_eq!(up_location(&Location::new(Place::All, None, vec![])), None);
        let unread = Location::new(Place::Collection { id: 3 }, None, vec![]);
        assert_eq!(up_location(&unread), None);
    }

    #[test]
    fn a_restored_place_waits_until_it_is_found_or_gone() {
        let failed = |reason| GridStatus::Failed {
            reason,
            can_retry: false,
        };
        assert_eq!(restored_by(&GridStatus::Loading), Restored::Wait);
        // Not reached yet: a later answer may still say it is gone.
        assert_eq!(restored_by(&failed(GridFailure::NoAnswer)), Restored::Wait);
        assert_eq!(restored_by(&failed(GridFailure::Gone)), Restored::Replace);
        assert_eq!(
            restored_by(&failed(GridFailure::NotAllowed)),
            Restored::Replace
        );
        assert_eq!(restored_by(&GridStatus::Ready), Restored::Done);
        assert_eq!(
            restored_by(&GridStatus::Empty {
                kind: hoard_core::grid::EmptyKind::Place
            }),
            Restored::Done
        );
        assert_eq!(
            restored_by(&failed(GridFailure::SavedQueryWrong)),
            Restored::Done
        );
    }

    fn step(id: i64, name: &str) -> PathStep {
        PathStep {
            id,
            name: name.to_owned(),
        }
    }

    fn collection(id: i64) -> Place {
        Place::Collection { id }
    }

    fn tag(id: i64) -> Place {
        Place::Tag { id }
    }

    #[test]
    fn each_place_belongs_to_a_sidebar_row() {
        assert_eq!(top_of(Place::All, false, &[]), Some(Top::All));
        assert_eq!(top_of(Place::Inbox, false, &[]), Some(Top::Inbox));
        assert_eq!(top_of(Place::Tags, false, &[]), Some(Top::Tags));
        // Any tag, read or not.
        assert_eq!(top_of(tag(5), false, &[]), Some(Top::Tags));
        assert_eq!(top_of(tag(5), true, &[step(2, "a")]), Some(Top::Tags));
        // A collection by the first of its path, or itself with none.
        assert_eq!(top_of(collection(9), true, &[]), Some(Top::Collection(9)));
        assert_eq!(
            top_of(collection(9), true, &[step(1, "a"), step(2, "b")]),
            Some(Top::Collection(1))
        );
        // Unread, the path is not known.
        assert_eq!(top_of(collection(9), false, &[]), None);
        assert_eq!(top_of(Place::Trash, false, &[]), Some(Top::Trash));
        assert_eq!(top_of(Place::Collections, true, &[]), None);
    }

    #[test]
    fn up_goes_to_the_place_that_holds_this_one() {
        let path = [step(1, "a"), step(2, "b")];
        assert_eq!(parent(collection(9), true, &path), Some(collection(2)));
        assert_eq!(parent(collection(9), true, &path[..1]), Some(collection(1)));
        assert_eq!(parent(collection(9), true, &[]), None);
        assert_eq!(parent(tag(9), true, &path), Some(tag(2)));
        assert_eq!(parent(tag(9), true, &[]), Some(Place::Tags));
        for place in [Place::All, Place::Inbox, Place::Tags] {
            assert_eq!(parent(place, true, &path), None);
        }
        // Unread, nothing is known.
        assert_eq!(parent(collection(9), false, &path), None);
        assert_eq!(parent(tag(9), false, &[]), None);
    }

    #[test]
    fn a_folder_tile_opens_a_tag_or_a_collection() {
        let child = |kind| GridChild {
            id: 4,
            name: "x".to_owned(),
            kind,
            item_count: None,
        };
        assert_eq!(child_place(&child(ChildKind::Tag)), tag(4));
        for kind in [ChildKind::Regular, ChildKind::Smart, ChildKind::Other] {
            assert_eq!(child_place(&child(kind)), collection(4));
        }
    }

    fn shown(parts: &[PathPart]) -> Vec<(&str, &str, usize)> {
        parts
            .iter()
            .map(|part| (part.name.as_str(), part.icon, part.path.len()))
            .collect()
    }

    #[test]
    fn the_path_bar_runs_from_the_top_level_place_to_this_one() {
        assert!(path_parts(Place::All, None, &[]).is_empty());
        assert!(path_parts(Place::Inbox, None, &[]).is_empty());
        let tags = path_parts(Place::Tags, None, &[]);
        assert_eq!(shown(&tags), [("Tags", "tag-symbolic", 0)]);
        assert_eq!(tags[0].place, Place::Tags);

        let top = path_parts(collection(3), Some("Reference"), &[]);
        assert_eq!(shown(&top), [("Reference", "collection-symbolic", 0)]);
        let path = [step(1, "Reference"), step(2, "Anatomy")];
        let nested = path_parts(collection(3), Some("Hands"), &path);
        assert_eq!(
            shown(&nested),
            [
                ("Reference", "collection-symbolic", 0),
                ("Anatomy", "collection-symbolic", 1),
                ("Hands", "collection-symbolic", 2)
            ]
        );
        let places: Vec<_> = nested.iter().map(|part| part.place).collect();
        assert_eq!(places, [collection(1), collection(2), collection(3)]);

        let figure = path_parts(tag(8), Some("pose"), &[step(7, "figure")]);
        assert_eq!(
            shown(&figure),
            [
                ("Tags", "tag-symbolic", 0),
                ("figure", "tag-symbolic", 0),
                ("pose", "tag-symbolic", 1)
            ]
        );
        let places: Vec<_> = figure.iter().map(|part| part.place).collect();
        assert_eq!(places, [Place::Tags, tag(7), tag(8)]);
        let bare = path_parts(tag(8), Some("sketch"), &[]);
        assert_eq!(bare.len(), 2);
    }

    #[test]
    fn leading_parts_fold_until_the_path_fits() {
        // Four parts of 50, 40 apart by 10 each; the button is 30.
        let widths = [50, 50, 50, 50];
        let fold = |room| fold(&widths, 30, 10, room);
        // All four: 200 + 30.
        assert_eq!(fold(230), 0);
        assert_eq!(fold(1000), 0);
        // One folded: 30 + 10 + 150 + 20.
        assert_eq!(fold(229), 1);
        assert_eq!(fold(210), 1);
        // Two folded, the most: 30 + 10 + 100 + 10.
        assert_eq!(fold(150), 2);
        // Less room than the last two and the button: the most still folds.
        assert_eq!(fold(10), 2);
        assert_eq!(fold(0), 2);
        // Two or fewer parts never fold.
        assert_eq!(super::fold(&[50, 50], 30, 10, 0), 0);
        assert_eq!(super::fold(&[50], 30, 10, 0), 0);
        assert_eq!(super::fold(&[], 30, 10, 0), 0);
    }

    #[test]
    fn the_count_shows_when_it_and_the_path_fit() {
        assert!(fits(100, 50, 12, 162));
        assert!(!fits(100, 50, 12, 161));
    }

    #[test]
    fn the_count_leads_the_row_in_the_trash_alone() {
        assert!(count_leads(Place::Trash));
        for place in [Place::All, Place::Tags, tag(1), collection(1)] {
            assert!(!count_leads(place), "{place:?}");
        }
    }

    #[test]
    fn visits_can_leave_the_history_from_both_ends() {
        let mut history = History::default();
        for place in [1, 9, 2, 9] {
            history.visit(place);
        }
        // Back twice: 9 and 2 are ahead.
        let current = history.back(3).unwrap();
        let current = history.back(current).unwrap();
        assert_eq!(current, 2);
        history.retain(|place| *place != 9 && *place != 3);
        assert!(!history.can_forward());
        assert_eq!(history.back(current), Ok(1));
        assert!(!history.can_back());
    }

    #[test]
    fn the_trashs_count_says_what_is_hidden_from_the_admin() {
        for narrow in [false, true] {
            let text = |items, unseen| count_text(Place::Trash, None, items, unseen, narrow);
            assert_eq!(text(Some(0), false), None);
            assert_eq!(text(Some(214), false).as_deref(), Some("214 items"));
            assert_eq!(text(Some(0), true).as_deref(), Some("Hidden items"));
            assert_eq!(
                text(Some(214), true).as_deref(),
                Some("214 items, and hidden items")
            );
            assert_eq!(
                text(Some(1), true).as_deref(),
                Some("1 item, and hidden items")
            );
        }
    }

    #[test]
    fn the_count_says_what_is_inside() {
        let text =
            |place, children, items, narrow| count_text(place, children, items, false, narrow);
        // The Trash has no child places, and the items at any width.
        for narrow in [false, true] {
            assert_eq!(
                text(Place::Trash, Some(0), Some(214), narrow).as_deref(),
                Some("214 items")
            );
            assert_eq!(text(Place::Trash, Some(0), Some(0), narrow), None);
        }
        assert_eq!(
            text(collection(1), Some(3), Some(214), false).as_deref(),
            Some("3 collections, 214 items")
        );
        assert_eq!(
            text(tag(1), Some(3), Some(214), false).as_deref(),
            Some("3 tags, 214 items")
        );
        assert_eq!(
            text(Place::Tags, Some(1240), None, false).as_deref(),
            Some("1240 tags")
        );
        // Ones, and zeroes and unknowns left out.
        assert_eq!(
            text(collection(1), Some(1), Some(1), false).as_deref(),
            Some("1 collection, 1 item")
        );
        assert_eq!(
            text(collection(1), Some(0), Some(5), false).as_deref(),
            Some("5 items")
        );
        assert_eq!(
            text(collection(1), Some(2), Some(0), false).as_deref(),
            Some("2 collections")
        );
        assert_eq!(text(collection(1), Some(0), Some(0), false), None);
        assert_eq!(text(collection(1), None, None, false), None);
        assert_eq!(
            text(collection(1), None, Some(4), false).as_deref(),
            Some("4 items")
        );
        // Narrow: the items alone, or at Tags the tags.
        assert_eq!(
            text(collection(1), Some(3), Some(214), true).as_deref(),
            Some("214 items")
        );
        assert_eq!(text(tag(1), Some(3), None, true), None);
        assert_eq!(
            text(Place::Tags, Some(1240), None, true).as_deref(),
            Some("1240 tags")
        );
        // No count for the places without a row.
        assert_eq!(text(Place::All, Some(1), Some(1), false), None);
        assert_eq!(text(Place::Inbox, Some(1), Some(1), false), None);
    }

    #[test]
    fn back_and_forward_walk_the_places_visited() {
        let mut history = History::default();
        assert!(!history.can_back() && !history.can_forward());
        assert_eq!(history.back("c"), Err("c"));
        assert_eq!(history.forward("c"), Err("c"));

        history.visit("a");
        history.visit("b");
        assert!(history.can_back() && !history.can_forward());
        // At "c": back twice, forward once.
        assert_eq!(history.back("c"), Ok("b"));
        assert_eq!(history.back("b"), Ok("a"));
        assert_eq!(history.back("a"), Err("a"));
        assert!(history.can_forward());
        assert_eq!(history.forward("a"), Ok("b"));
        assert!(history.can_back() && history.can_forward());
    }

    type Plain = Visit<(), ()>;

    fn plain(place: Place) -> Plain {
        Visit {
            location: Location::new(place, None, Vec::new()),
            grid: (),
            kept: (),
            viewing: None,
        }
    }

    #[test]
    fn a_visit_left_through_a_chip_gives_back_the_viewers_item_and_a_plain_one_none() {
        let mut history = History::default();
        record_visit(&mut history, plain(Place::All), None);
        record_visit(
            &mut history,
            plain(Place::Collection { id: 1 }),
            Some((41, "a".to_owned())),
        );
        let back = history.back(plain(Place::Tag { id: 2 })).unwrap();
        assert_eq!(back.location.place, Place::Collection { id: 1 });
        assert_eq!(back.viewing, Some((41, "a".to_owned())));
        // A plain back leaves the visit it was made with: no viewer.
        let back = history.back(plain(Place::Collection { id: 1 })).unwrap();
        assert_eq!((back.location.place, back.viewing), (Place::All, None));
    }

    #[test]
    fn the_viewer_reopens_where_its_item_is() {
        let ids = |held: &'static [(u64, &'static str)]| {
            move |at: u64| {
                held.iter()
                    .find(|(tile, _)| *tile == at)
                    .map(|(_, id)| (*id).to_owned())
            }
        };
        // Still there.
        assert_eq!(reopen_at(5, "a", ids(&[(5, "a")])), Reopen::At(5));
        // Moved by one either way.
        assert_eq!(reopen_at(5, "a", ids(&[(6, "a")])), Reopen::At(6));
        assert_eq!(reopen_at(5, "a", ids(&[(4, "a")])), Reopen::At(4));
        // The nearer of two is taken.
        assert_eq!(
            reopen_at(50, "a", ids(&[(53, "a"), (48, "a")])),
            Reopen::At(48)
        );
        // Near the start, nothing below it is tried.
        assert_eq!(reopen_at(0, "a", ids(&[(3, "a")])), Reopen::At(3));
        // At the edge of the reach, and past it.
        assert_eq!(reopen_at(200, "a", ids(&[(100, "a")])), Reopen::At(100));
        assert_eq!(reopen_at(200, "a", ids(&[(99, "a")])), Reopen::ById);
        // Gone.
        assert_eq!(reopen_at(5, "a", ids(&[(5, "b")])), Reopen::ById);
        assert_eq!(reopen_at(5, "a", ids(&[])), Reopen::ById);
    }

    #[test]
    fn going_somewhere_new_clears_forward() {
        let mut history = History::default();
        history.visit("a");
        assert_eq!(history.back("b"), Ok("a"));
        assert!(history.can_forward());
        history.visit("x");
        assert!(!history.can_forward());
        assert_eq!(history.forward("y"), Err("y"));
        assert_eq!(history.back("y"), Ok("x"));
    }

    #[test]
    fn the_limit_drops_the_oldest() {
        let mut history = History::default();
        for place in 0..History::<u32>::LIMIT as u32 + 5 {
            history.visit(place);
        }
        let mut current = 1000;
        let mut went = Vec::new();
        while let Ok(place) = history.back(current) {
            went.push(place);
            current = place;
        }
        assert_eq!(went.len(), History::<u32>::LIMIT);
        assert_eq!(went.first(), Some(&(History::<u32>::LIMIT as u32 + 4)));
        assert_eq!(went.last(), Some(&5));
        // Forward keeps to the limit too.
        for _ in 0..went.len() {
            history.forward(0).unwrap();
        }
        assert!(history.can_back());
    }

    #[test]
    fn an_unprompted_change_moves_the_content_only_to_another_row() {
        // A rename: the same row by id.
        assert!(!follows_unprompted(
            Some(Top::Collection(7)),
            Top::Collection(7)
        ));
        // A collection gone: All is another row.
        assert!(follows_unprompted(Some(Top::Collection(7)), Top::All));
        assert!(follows_unprompted(
            Some(Top::Collection(7)),
            Top::Collection(8)
        ));
        assert!(!follows_unprompted(Some(Top::Tags), Top::Tags));
        // A restored place whose row is not yet read stays.
        assert!(!follows_unprompted(None, Top::All));
    }
}
