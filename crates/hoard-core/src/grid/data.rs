//! A grid's cached state and the rules that decide what to read next: pure, so that
//! they are tested without a server (docs/design/core.md, "Bindings").

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque};
use std::sync::Weak;

use hoard_api::{ItemId, Place as ApiPlace, Sort};

use super::departed::{Departed, Out};
use super::placing::Placing;
use super::records::{
    EmptyKind, GridFailure, GridOrder, GridState, GridStatus, SearchAnswer, Tile,
    sortable as sortable_fields,
};
use super::search::SearchRead;
use super::selection::{AskedOf, EverythingOf, RangeRead, Selection};
use super::summary::Summary;
use crate::query::QueryState;
use crate::shell::{Place, ShellCollectionKind};

/// The positions one request covers.
pub(super) const PAGE: u64 = 100;
/// The most pages of items kept; past it the page farthest from what is shown goes.
pub(super) const MAX_ITEM_PAGES: usize = 40;
/// The most page reads in flight at once.
pub(super) const IN_FLIGHT: usize = 2;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum ListKind {
    Children,
    Items,
}

/// A read that is not of a page: of the place itself, or of the fields.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Step {
    Todo,
    InFlight,
    Done,
}

#[derive(Debug, Clone, PartialEq)]
pub(super) struct Loaded {
    pub tiles: Vec<Tile>,
    /// Read in this generation, and for children since the last change of items; a page
    /// that is not is shown until its new one answers.
    pub fresh: bool,
    /// Its tiles are at their positions of the run: read in this generation, or before
    /// one that kept the run under an open viewer. For children, read in this generation.
    pub placed: bool,
}

/// One of the two lists a place has: its children, then its items.
#[derive(Debug, Default)]
pub(super) struct List {
    /// The count the state shows: this generation's once its first read answered, an
    /// earlier one's until then.
    pub total: Option<u64>,
    /// This generation's snapshot, from its first read.
    pub until: Option<i64>,
    /// This generation's first read has answered.
    pub learned: bool,
    pub pages: BTreeMap<u32, Loaded>,
    pub in_flight: BTreeSet<u32>,
    /// Asked for and not answered, until the next `show`.
    pub failed: BTreeMap<u32, GridFailure>,
    /// A later read of this generation answered another count than the first: its tiles may
    /// not be where the first had them.
    pub shifted: bool,
}

impl List {
    pub(super) fn get(&self, position: u64) -> Option<&Tile> {
        self.pages
            .get(&((position / PAGE) as u32))?
            .tiles
            .get((position % PAGE) as usize)
    }

    pub(super) fn fresh(&self, page: u32) -> bool {
        self.pages.get(&page).is_some_and(|loaded| loaded.fresh)
    }
}

/// What one pass of reading starts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Job {
    Info,
    Fields,
    Page {
        list: ListKind,
        page: u32,
        until: Option<i64>,
        /// The range to ask the library for, which the departed are not in.
        offset: u32,
        limit: u32,
        /// `Data::departures` when it was asked for.
        departures: u64,
    },
}

/// What an answer says to forget of the order kept for the place.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Forget {
    /// The order the place refused, as its sort's text, if it is still the one kept.
    Order(String),
    /// The place is gone: whatever order it has.
    Any,
}

pub(super) struct Data {
    pub state: GridState,
    /// Counts the changes of `state`, from 1.
    pub version: u64,
    /// Counts the reads of the place from the start; an answer made for an older one is
    /// dropped.
    pub generation: u64,
    /// The tiles on screen, as the app said.
    pub shown: Option<(u64, u64)>,
    /// The tile each open viewer wants loaded, by the viewer: one tile at a position of
    /// the one space the tiles are. They add to what is shown and never replace it.
    pub viewing: BTreeMap<u64, u64>,
    /// The viewers open on the grid: while there is one, nothing moves.
    pub viewers: BTreeSet<u64>,
    /// Something a viewer follows changed that the state does not show.
    pub nudge: bool,
    /// The order asked for, sent with each read; `None` is the place's default.
    pub requested: Option<Sort>,
    /// `requested` was set by the app and no read of the place's items has answered in
    /// it: a refusal of it fails the grid.
    pub just_set: bool,
    pub has_children: bool,
    pub has_items: bool,
    pub children: List,
    pub items: List,
    pub info: Step,
    pub fields: Step,
    /// What is held of the place or the fields is not known to be as the library has
    /// it: a read of one failed, or a new generation kept them over a change to come.
    pub place_stale: bool,
    /// Why this generation's first read failed.
    pub failure: Option<GridFailure>,
    /// Pages of items to read again with the same snapshot.
    pub refresh: BTreeSet<u32>,
    /// Pages whose read was out when a change to them came: read again once it answers.
    pub refresh_again: BTreeSet<u32>,
    /// Pages of children whose read was out when a change of items came, whose counts it
    /// may not have: read again once it answers.
    pub children_again: BTreeSet<u32>,
    /// A reload of this device's own change is wanted once this generation's first
    /// reads have answered.
    pub reload_pending: bool,
    /// The grid has been Ready or Empty since its lists were last emptied: it has shown
    /// something.
    pub(super) answered: bool,
    /// How often the event stream has been heard to be `Connected`, and how often it had
    /// been when this generation, and the search's first read, began.
    pub(super) connects: u64,
    pub(super) connects_at_read: u64,
    pub(super) connects_at_search: u64,
    /// Reads of earlier generations not yet answered; they count toward the limit.
    pub orphans: usize,
    /// The search this generation's items are, while the grid shows one; `None` while it
    /// shows its place, which a search that is incomplete or wrong, or whose first read
    /// is out, leaves it doing.
    pub reading: Option<SearchRead>,
    /// Counts the searches set; an answer to an older one is dropped.
    pub search_seq: u64,
    /// The order of the search set, from `added:desc`; never kept.
    pub search_order: Option<Sort>,
    /// A smart collection's saved query, once its place was read.
    pub saved_query: Option<String>,
    /// `failure` is a search's: a new search or a leaving of it clears it.
    pub failure_is_search: bool,
    /// The search whose first read was last started, while its text is good.
    pub good_seq: Option<u64>,
    /// The search whose results are installed.
    pub installed_seq: Option<u64>,
    /// A search's first read is out.
    pub search_out: bool,
    /// The library refused the search's text with mistakes of its own.
    pub search_refused: bool,
    /// What notices that came while it was out ask of the generation it installs.
    pub after_install: AfterInstall,
    /// The items that left the grid under an open viewer, by their position among the
    /// items, which they keep.
    pub departed: BTreeMap<u64, Departed>,
    /// Counts the departures, the returns and the moves of the departed, and the times tiles
    /// were moved by hand or put back: a read of items asked for before the latest was asked
    /// for at the wrong offset.
    pub departures: u64,
    /// The reorders by hand not answered yet.
    pub placing: Placing,
    /// A change over a selection, or the end of a `purge` job, came while a viewer was open:
    /// the grid is read again once the last is closed.
    pub catch_up: bool,
    /// The library shows this device sensitive items, as far as is known.
    pub sees_sensitive: bool,
    /// This device's commands on items' states not yet answered.
    pub commands: HashMap<ItemId, Out>,
    /// The items with commands answered well that are in what the grid holds, or in the
    /// reads to come, and how many of each: their notices may come late.
    pub accounted: HashMap<ItemId, usize>,
    /// Pages of items not to ask for until a command is answered.
    pub held: BTreeSet<u32>,
    /// The loaded items a notice named under an open viewer, until their page has been
    /// read again: one its page then lacks has left.
    pub named: HashSet<ItemId>,
    /// Pages read again under an open viewer whose answer could not be told apart: they
    /// stay as they are, their items named, and are read once more at the next departure
    /// or return.
    pub unclear: BTreeSet<u32>,
    /// Pages whose tiles came with a total not expected, or while a command out could
    /// hide a change in it: their tiles may be off their places, and at the next departure
    /// or return are read over.
    pub misread: BTreeSet<u32>,
    /// Pages whose answer was not the expected one while others were to be read again,
    /// which may explain it: asked for once those are.
    pub put_off: BTreeSet<u32>,
    pub selection: Option<Selection>,
    /// Counts the changes of what is selected, of every selection the grid has had.
    pub selection_version: u64,
    /// What the tiles were last read as, kept through a reload until its first read
    /// answers; `None` while no position names an item.
    pub asked_of: Option<AskedOf>,
    /// What "everything" names: the place or the search shown, as its first read last
    /// answered, kept through a new order; `None` until then.
    pub everything_of: Option<EverythingOf>,
    /// The ranges of the selection to read, and whether one is being read.
    pub range_reads: VecDeque<Weak<RangeRead>>,
    pub range_out: bool,
    /// What the selected items have in common.
    pub summary: Summary,
}

/// What the notices that touched a search while its first read was out ask for.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(super) struct AfterInstall {
    /// This device's: read the installed search again once.
    pub reload: bool,
    /// Another's: the installed search may have changed.
    pub changed: bool,
}

impl Data {
    pub(super) fn new(place: Place, requested: Option<Sort>) -> Data {
        let state = GridState {
            place,
            name: None,
            path: Vec::new(),
            collection_kind: None,
            children_count: None,
            item_count: None,
            status: GridStatus::Loading,
            order: requested.clone().map(GridOrder::from),
            default_order: None,
            sortable: sortable_fields(&[]),
            own_order: false,
            trashed_order: place == Place::Trash,
            may_have_changed: false,
            refreshing: false,
            tiles_version: 0,
            searchable: place != Place::Trash,
            scoped_search: matches!(
                place,
                Place::Inbox | Place::Collection { .. } | Place::Tag { .. }
            ),
            search: None,
            selection: None,
            unseen: false,
        };
        let mut data = Data {
            state,
            version: 1,
            generation: 1,
            shown: None,
            viewing: BTreeMap::new(),
            viewers: BTreeSet::new(),
            nudge: false,
            requested,
            just_set: false,
            has_children: matches!(
                place,
                Place::Collections | Place::Tags | Place::Collection { .. } | Place::Tag { .. }
            ),
            has_items: !matches!(place, Place::Collections | Place::Tags),
            children: List::default(),
            items: List::default(),
            info: if matches!(place, Place::Collection { .. } | Place::Tag { .. }) {
                Step::Todo
            } else {
                Step::Done
            },
            fields: Step::Todo,
            place_stale: false,
            failure: None,
            refresh: BTreeSet::new(),
            refresh_again: BTreeSet::new(),
            children_again: BTreeSet::new(),
            reload_pending: false,
            answered: false,
            connects: 0,
            connects_at_read: 0,
            connects_at_search: 0,
            orphans: 0,
            reading: None,
            search_seq: 0,
            search_order: None,
            saved_query: None,
            failure_is_search: false,
            good_seq: None,
            installed_seq: None,
            search_out: false,
            search_refused: false,
            after_install: AfterInstall::default(),
            departed: BTreeMap::new(),
            departures: 0,
            placing: Placing::default(),
            catch_up: false,
            sees_sensitive: false,
            commands: HashMap::new(),
            accounted: HashMap::new(),
            held: BTreeSet::new(),
            named: HashSet::new(),
            unclear: BTreeSet::new(),
            misread: BTreeSet::new(),
            put_off: BTreeSet::new(),
            selection: None,
            selection_version: 0,
            asked_of: None,
            everything_of: None,
            range_reads: VecDeque::new(),
            range_out: false,
            summary: Summary::default(),
        };
        data.derive();
        data
    }

    pub(super) fn place(&self) -> Place {
        self.state.place
    }

    fn list(&self, kind: ListKind) -> &List {
        match kind {
            ListKind::Children => &self.children,
            ListKind::Items => &self.items,
        }
    }

    pub(super) fn list_mut(&mut self, kind: ListKind) -> &mut List {
        match kind {
            ListKind::Children => &mut self.children,
            ListKind::Items => &mut self.items,
        }
    }

    /// Starts reading the place over. Counts and the pages stay as they are, stale,
    /// unless `keep_tiles` is false, which clears the tiles.
    pub(super) fn begin_generation(&mut self, keep_tiles: bool) {
        self.keep_or_forget_departed(keep_tiles);
        self.give_up_children();
        self.placing.overtaken();
        self.generation += 1;
        self.reload_pending = false;
        self.connects_at_read = self.connects;
        self.orphans += self.children.in_flight.len() + self.items.in_flight.len();
        for list in [&mut self.children, &mut self.items] {
            list.learned = false;
            list.until = None;
            list.in_flight.clear();
            list.failed.clear();
            list.shifted = false;
            if keep_tiles {
                for loaded in list.pages.values_mut() {
                    loaded.fresh = false;
                }
            } else {
                list.pages.clear();
            }
        }
        if !keep_tiles {
            self.state.tiles_version += 1;
            self.forget_positions();
        }
        for loaded in self.children.pages.values_mut() {
            loaded.placed = false;
        }
        self.children_again.clear();
        self.refresh.clear();
        self.refresh_again.clear();
        if matches!(self.place(), Place::Collection { .. } | Place::Tag { .. }) {
            self.info = Step::Todo;
        }
        self.fields = Step::Todo;
        self.place_stale = false;
        self.failure = None;
        self.failure_is_search = false;
        self.state.may_have_changed = false;
        self.state.refreshing = false;
    }

    /// Begins a generation the app did not ask for, keeping a search's failure, which is
    /// not the place's to clear: the place is read once the failure goes, with the search
    /// ended or a new one's read begun.
    pub(super) fn begin_generation_keeping_failure(&mut self, keep_tiles: bool) {
        let failed_search = self
            .failure_is_search
            .then(|| self.failure.take())
            .flatten();
        self.begin_generation(keep_tiles);
        self.failure_is_search = failed_search.is_some();
        self.failure = failed_search;
    }

    /// The order the reads ask for: that of the search installed while the grid shows
    /// one, whatever order a newer search was set to start in.
    pub(super) fn read_sort(&self) -> Option<Sort> {
        if let Some(read) = &self.reading {
            Some(read.sort.clone())
        } else {
            self.requested.clone()
        }
    }

    /// The children's count, as tiles are placed by it: unknown while the place has
    /// children and their count is not.
    pub(super) fn child_tiles(&self) -> Option<u64> {
        if self.has_children {
            self.children.total
        } else {
            Some(0)
        }
    }

    /// The tile at `position`.
    pub(super) fn tile_at(&self, position: u64) -> Tile {
        let Some(children) = self.child_tiles() else {
            return Tile::Waiting;
        };
        let found = if position < children {
            self.children.get(position)
        } else {
            self.items.get(position - children)
        };
        found.cloned().unwrap_or(Tile::Waiting)
    }

    /// The tiles from `first`, at most `count`, fewer past the end.
    pub(super) fn tiles(&self, first: u64, count: u64) -> Vec<Tile> {
        let mut end = first.saturating_add(count);
        if let Some(total) = self.state.children_count.zip(self.state.item_count) {
            end = end.min(total.0 + total.1);
        }
        (first..end.max(first)).map(|p| self.tile_at(p)).collect()
    }

    /// The positions of `kind`'s list that the shown tiles cover, `None` while they
    /// cannot be told.
    fn span(&self, kind: ListKind) -> Option<(u64, u64)> {
        self.span_of(kind, self.shown?)
    }

    /// The tiles on screen and the one a viewer wants: where reads are wanted.
    fn foci(&self) -> Vec<(u64, u64)> {
        self.shown
            .into_iter()
            .chain(self.viewing.values().map(|tile| (*tile, 1)))
            .collect()
    }

    /// The positions of `kind`'s list that the tiles `focus` cover.
    fn span_of(&self, kind: ListKind, focus: (u64, u64)) -> Option<(u64, u64)> {
        let (first, count) = focus;
        let end = first.saturating_add(count);
        match kind {
            ListKind::Children => Some((first, end)),
            ListKind::Items => {
                let children = self.child_tiles()?;
                Some((first.saturating_sub(children), end.saturating_sub(children)))
            }
        }
    }

    /// Whether the list is read at all now.
    fn open(&self, kind: ListKind) -> bool {
        match kind {
            ListKind::Children => {
                self.has_children
                    && !(matches!(self.place(), Place::Collection { .. })
                        && self.info != Step::Done)
            }
            ListKind::Items => self.has_items,
        }
    }

    /// The pages of `kind` to read, the ones the shown tiles are in first, and after them
    /// those beside them and those of children the selection waits for.
    fn wanted(&self, kind: ListKind) -> (Vec<u32>, Vec<u32>) {
        let list = self.list(kind);
        if !self.open(kind) {
            return (vec![], vec![]);
        }
        let foci = self.foci();
        if !list.learned {
            // One read learns the count and the snapshot: the page the first tiles
            // wanted start in, else the first.
            let first = foci
                .first()
                .and_then(|focus| {
                    pages_wanted(self.span_of(kind, *focus), None, false)
                        .0
                        .first()
                        .copied()
                })
                .unwrap_or(0);
            return (vec![first], vec![]);
        }
        let (mut covering, mut near) = (Vec::new(), Vec::new());
        for focus in foci {
            let (c, n) = pages_wanted(self.span_of(kind, focus), list.total, true);
            covering.extend(c);
            near.extend(n);
        }
        covering.sort_unstable();
        covering.dedup();
        near.sort_unstable();
        near.dedup();
        near.retain(|page| !covering.contains(page));
        if kind == ListKind::Children {
            let of_selection = self.pages_of_selection().into_iter();
            let others = of_selection.filter(|page| !covering.contains(page));
            near.extend(others.collect::<Vec<u32>>());
        }
        (covering, near)
    }

    /// Decides what to read now and marks it started. Reads of the place and fields
    /// wait for no one; a page read stays within [`IN_FLIGHT`], and without a `show`
    /// waits for the others, so that the first `show` can say where to start.
    pub(super) fn plan(&mut self) -> Vec<Job> {
        let mut jobs = Vec::new();
        if self.failure.is_some() {
            return jobs;
        }
        if self.info == Step::Todo {
            self.info = Step::InFlight;
            jobs.push(Job::Info);
        }
        if self.fields == Step::Todo {
            self.fields = Step::InFlight;
            jobs.push(Job::Fields);
        }
        if self.foci().is_empty() && (self.info != Step::Done || self.fields != Step::Done) {
            return jobs;
        }
        let mut room = IN_FLIGHT.saturating_sub(
            self.children.in_flight.len() + self.items.in_flight.len() + self.orphans,
        );
        let (children_first, children_near) = self.wanted(ListKind::Children);
        let (items_first, items_near) = self.wanted(ListKind::Items);
        let watched = !self.viewers.is_empty();
        if self.to_reread().next().is_none() {
            // Now they are asked for: one not held as any page shown.
            let put_off = std::mem::take(&mut self.put_off);
            let held = put_off.into_iter().filter(|page| self.items.fresh(*page));
            self.refresh.extend(held.collect::<Vec<u32>>());
        }
        let refresh: Vec<u32> = if !self.items.learned {
            vec![]
        } else if watched {
            self.next_reread().into_iter().collect()
        } else {
            self.refresh.iter().copied().collect()
        };
        // Not to be read now as a page shown.
        let waiting: BTreeSet<u32> = (self.refresh.iter())
            .filter(|_| watched && self.items.learned)
            .chain(&self.put_off)
            .filter(|page| !refresh.contains(page))
            .chain(&self.held)
            .copied()
            .collect();
        let order = [
            (ListKind::Items, refresh),
            (ListKind::Children, children_first),
            (ListKind::Items, items_first),
            (ListKind::Children, children_near),
            (ListKind::Items, items_near),
        ];
        for (kind, pages) in order {
            for page in pages {
                if room == 0 {
                    return jobs;
                }
                let refreshing = kind == ListKind::Items && self.refresh.contains(&page);
                let list = self.list(kind);
                if list.in_flight.contains(&page)
                    || (!list.learned && !list.in_flight.is_empty())
                    || list.failed.contains_key(&page)
                    || self.placing.waits()
                    || (kind == ListKind::Items && waiting.contains(&page))
                    || (list.fresh(page) && !refreshing)
                {
                    continue;
                }
                let until = list.until;
                let (offset, limit) = match kind {
                    ListKind::Children => (page * PAGE as u32, PAGE as u32),
                    ListKind::Items => self.library_range(page),
                };
                self.list_mut(kind).in_flight.insert(page);
                room -= 1;
                jobs.push(Job::Page {
                    list: kind,
                    page,
                    until,
                    offset,
                    limit,
                    departures: self.departures,
                });
            }
        }
        jobs
    }

    /// Whether a list of this generation has yet to answer its first read, and nothing
    /// has failed.
    pub(super) fn learning(&self) -> bool {
        self.failure.is_none()
            && ((self.has_children && !self.children.learned)
                || (self.has_items && !self.items.learned))
    }

    /// Whether this generation has read what the state is made of.
    fn settled(&self) -> bool {
        self.info == Step::Done
            && self.fields == Step::Done
            && (!self.has_children || self.children.learned)
            && (!self.has_items || self.items.learned)
    }

    /// Brings the counts, status and offered orders of the state up to date with the
    /// rest.
    pub(super) fn derive(&mut self) {
        self.state.children_count = self.child_tiles();
        self.state.item_count = if self.has_items {
            self.items.total
        } else {
            Some(0)
        };
        self.state.own_order = self.place().is_collection()
            && self.state.collection_kind == Some(ShellCollectionKind::Regular)
            && self.state.search.is_none();
        if self.state.refreshing && (self.failure.is_some() || (self.settled() && !self.search_out))
        {
            self.state.refreshing = false;
        }
        self.derive_search();
        self.follow_collections();
        self.follow_summary();
        self.state.selection = self.selection_state();
        self.state.status = if let Some(reason) = &self.failure {
            GridStatus::Failed {
                can_retry: reason.can_retry(),
                reason: reason.clone(),
            }
        } else if self.settled() {
            self.answered = true;
            if self.state.children_count == Some(0) && self.state.item_count == Some(0) {
                GridStatus::Empty {
                    kind: if let Some(read) = &self.reading {
                        EmptyKind::NoMatches {
                            scoped: read.scoped,
                        }
                    } else if self.place() == Place::All {
                        EmptyKind::Library
                    } else {
                        EmptyKind::Place
                    },
                }
            } else {
                GridStatus::Ready
            }
        } else if matches!(
            self.state.status,
            GridStatus::Ready | GridStatus::Empty { .. }
        ) {
            self.state.status.clone()
        } else {
            GridStatus::Loading
        };
    }

    /// Brings the search's answer and whether its results are shown up to date.
    fn derive_search(&mut self) {
        let shown = self.reading.is_some();
        let answer = if self.failure_is_search {
            SearchAnswer::Failed
        } else if self.search_out {
            SearchAnswer::Reading
        } else if self.search_refused {
            SearchAnswer::Refused
        } else if self
            .state
            .search
            .as_ref()
            .is_some_and(|view| view.check.state != QueryState::Good)
        {
            SearchAnswer::Unread
        } else if self.installed_seq.is_some() && self.installed_seq == self.good_seq {
            SearchAnswer::Results
        } else {
            SearchAnswer::Reading
        };
        if let Some(view) = self.state.search.as_mut() {
            view.answer = answer;
            view.results_shown = shown;
        }
    }

    /// Keeps `tiles` as the page `page` of `kind`, fresh. Returns whether a tile changed.
    pub(super) fn store(&mut self, kind: ListKind, page: u32, tiles: Vec<Tile>) -> bool {
        self.selection_saw(&tiles);
        let list = self.list_mut(kind);
        let loaded = Loaded {
            tiles,
            fresh: true,
            placed: true,
        };
        let changed = list
            .pages
            .get(&page)
            .is_none_or(|old| old.tiles != loaded.tiles);
        list.pages.insert(page, loaded);
        changed
    }

    /// Items changed, and what the children count of them may have: their pages are read
    /// again as they are shown, those now shown at once.
    pub(super) fn recount_children(&mut self) {
        for loaded in self.children.pages.values_mut() {
            loaded.fresh = false;
        }
        self.children_again
            .extend(self.children.in_flight.iter().copied());
        self.placing.recounted();
    }

    /// Drops the pages of the earlier generation that are not where the shown tiles
    /// are, nor hold an item a command or a read is awaited for. Returns whether any was
    /// loaded.
    pub(super) fn drop_stale(&mut self, kind: ListKind) -> bool {
        let keep: BTreeSet<u32> = self
            .foci()
            .into_iter()
            .flat_map(|focus| {
                pages_wanted(self.span_of(kind, focus), self.list(kind).total, false).0
            })
            .chain((self.pages_awaited()).filter(|_| kind == ListKind::Items))
            .collect();
        let list = self.list_mut(kind);
        let before = list.pages.len();
        list.pages
            .retain(|page, loaded| loaded.fresh || keep.contains(page));
        list.pages.len() != before
    }

    /// Drops pages of items past [`MAX_ITEM_PAGES`], the farthest from the shown ones
    /// first, never one that a read would ask for again at the last `show` (the shown
    /// pages and those beside), nor one with an item a command or a read is awaited for.
    /// Returns whether any went.
    pub(super) fn evict(&mut self) -> bool {
        let span = self.span(ListKind::Items);
        let center = span.map_or(0, |(lo, _)| (lo / PAGE) as u32);
        let (covering, near) = self.wanted(ListKind::Items);
        let wanted: BTreeSet<u32> = covering
            .into_iter()
            .chain(near)
            .chain(self.pages_awaited())
            .collect();
        let mut dropped = false;
        while self.items.pages.len() > MAX_ITEM_PAGES {
            let others = self
                .items
                .pages
                .keys()
                .copied()
                .filter(|page| !wanted.contains(page));
            let Some(far) = farthest(others, center) else {
                break;
            };
            self.items.pages.remove(&far);
            dropped = true;
        }
        dropped
    }

    /// The pages of items, loaded this generation, that hold all of `items`; `None` if
    /// any is not in one.
    pub(super) fn pages_holding(&self, items: &[ItemId]) -> Option<BTreeSet<u32>> {
        if items.is_empty() {
            return None;
        }
        items
            .iter()
            .map(|item| Some((self.fresh_position_of(*item)? / PAGE) as u32))
            .collect()
    }
}

impl Place {
    fn is_collection(self) -> bool {
        matches!(self, Place::Collection { .. })
    }
}

/// The pages the positions `span` are in, ascending, and with `neighbours` the page
/// before them and the page after, bounded by `total` when known.
pub(super) fn pages_wanted(
    span: Option<(u64, u64)>,
    total: Option<u64>,
    neighbours: bool,
) -> (Vec<u32>, Vec<u32>) {
    let Some((lo, mut hi)) = span else {
        return (vec![], vec![]);
    };
    if let Some(total) = total {
        hi = hi.min(total);
    }
    if hi <= lo {
        return (vec![], vec![]);
    }
    let (first, last) = ((lo / PAGE) as u32, ((hi - 1) / PAGE) as u32);
    let covering: Vec<u32> = (first..=last).collect();
    let mut near = Vec::new();
    if neighbours {
        if first > 0 {
            near.push(first - 1);
        }
        if total.is_none_or(|total| (u64::from(last) + 1) * PAGE < total) {
            near.push(last + 1);
        }
    }
    (covering, near)
}

/// The page farthest from `center`; the later one of two as far.
pub(super) fn farthest(pages: impl Iterator<Item = u32>, center: u32) -> Option<u32> {
    pages.max_by_key(|page| (page.abs_diff(center), *page))
}

/// What an `items_changed` event asks of a grid.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Reaction {
    /// It does not touch the place.
    Ignore,
    /// This device made it: read the place again at once; with a viewer open, as
    /// another's.
    ReloadNow,
    /// Another's, and every item it names is loaded: read their pages again.
    RefreshLoaded,
    /// Another's: the place may have changed.
    MayHaveChanged,
}

/// The reaction of a grid of `place` to a change of `places` made by `device`, `mine`
/// being this grid's device and `all_loaded` whether every item named is loaded.
pub(super) fn react(
    place: Place,
    places: &[ApiPlace],
    device: Option<i64>,
    mine: i64,
    all_loaded: bool,
) -> Reaction {
    let touched = places.iter().any(|named| match place {
        Place::Inbox => *named == ApiPlace::Inbox,
        Place::Trash => *named == ApiPlace::Trash,
        _ => matches!(named, ApiPlace::All | ApiPlace::Unknown),
    });
    if !touched {
        Reaction::Ignore
    } else if device == Some(mine) {
        Reaction::ReloadNow
    } else if all_loaded {
        Reaction::RefreshLoaded
    } else {
        Reaction::MayHaveChanged
    }
}

/// A change notice that names no items.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Notice {
    Tags,
    Collections,
    Fields,
    Me,
}

impl Data {
    /// The reaction of this grid to `notice`, made by `device`, `mine` being this grid's
    /// device. The notice touches what the grid shows by what the notice names: tags
    /// touch the tag grids and any search or smart collection (whose query may name
    /// tags); collections touch the collection grids and any search; fields and the account touch every
    /// grid. A grid it touches answers as `react` does when not every item is loaded.
    /// While a viewer is open this device's `tags_changed`, which a tag made by typing
    /// sends, is left alone: a new tag changes no item but the one whose own notice says
    /// so.
    pub(super) fn react_to_notice(
        &self,
        notice: Notice,
        device: Option<i64>,
        mine: i64,
    ) -> Reaction {
        // A search whose first read is out is not what the grid shows yet: the place
        // reacts as itself, and `note_notice_during_search` notes the search's part.
        let searching = self.reading.is_some();
        let touched = match notice {
            Notice::Tags => {
                searching
                    || match self.place() {
                        Place::Tags | Place::Tag { .. } => true,
                        // A smart collection's query may name tags; one not read yet may be.
                        Place::Collection { .. } => {
                            self.state.collection_kind != Some(ShellCollectionKind::Regular)
                        }
                        _ => false,
                    }
            }
            Notice::Collections => {
                searching || matches!(self.place(), Place::Collections | Place::Collection { .. })
            }
            Notice::Fields | Notice::Me => true,
        };
        if !touched {
            Reaction::Ignore
        } else if device == Some(mine) {
            if notice == Notice::Tags && !self.viewers.is_empty() {
                Reaction::Ignore
            } else {
                Reaction::ReloadNow
            }
        } else {
            Reaction::MayHaveChanged
        }
    }
}

impl Data {
    /// A notice that came while a search's first read is out: what the generation the
    /// search installs is to do about it. A search is touched by every notice, as
    /// `react_to_notice` has it for one shown.
    pub(super) fn note_notice_during_search(
        &mut self,
        notice: Notice,
        device: Option<i64>,
        mine: i64,
    ) {
        if !self.search_out {
            return;
        }
        // While a viewer is open this device's new tag is left alone, as when shown.
        if device == Some(mine) && notice == Notice::Tags && !self.viewers.is_empty() {
            return;
        }
        if device == Some(mine) {
            self.after_install.reload = true;
        } else {
            self.after_install.changed = true;
        }
    }
}

/// The reaction of every grid to a `reset`: events were missed, so anything may have
/// changed.
pub(super) fn react_to_reset() -> Reaction {
    Reaction::MayHaveChanged
}

/// Whether `new` holds the same items, or children, as `old`, in the same order: what a
/// refreshed page must do for the tiles on screen to stay where they are.
pub(super) fn same_tiles(old: &[Tile], new: &[Tile]) -> bool {
    old.len() == new.len()
        && old.iter().zip(new).all(|pair| match pair {
            (Tile::Item { item: a }, Tile::Item { item: b }) => a.id == b.id,
            (Tile::Child { child: a }, Tile::Child { child: b }) => a.id == b.id,
            _ => false,
        })
}

#[cfg(test)]
mod tests;
