//! What is selected in a grid: items, or everything less some items, with the ranges made
//! over tiles that are not loaded until their items are read (docs/design/core.md, "A
//! selection").
//!
//! Both kinds of selection keep one set of *named* items: those picked, or those taken out
//! of everything. Every call takes the next number of a sequence, and so does a range it
//! asks for. An answer writes only the items named last before its range, so the order in
//! which ranges answer does not matter. Positions here are those of the grid's items.
//!
//! In place of items a selection can hold collections, which [`collections`] keeps.

use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, OnceLock, Weak};

use hoard_api::{
    CollectionId, CollectionItemsQuery, Everything, GridIds, GridOrder, GridQuery, ItemId,
    Place as ApiPlace, SELECTION_IDS, SearchQuery, SearchWithin, Selection as ApiSelection, TagId,
    Within,
};

use super::Inner;
use super::data::{Data, PAGE, Step};
use super::records::{
    Run, SelectedSensitive, Selecting, SelectionSize, SelectionState, SelectionSummaryState, Tile,
};
use super::search::SearchRead;
use crate::api::{ApiClient, ClientError, GridPlace};
use crate::shell::Place;
use crate::states::StateError;

mod collections;

use collections::Collections;

/// The most IDs one request answers.
const RANGE_IDS: u64 = 10_000;

/// Positions, as ranges in order that do not touch.
type Runs = Vec<Range<u64>>;

/// Orders `runs`, which do not overlap, and joins those that touch.
fn joined(mut runs: Runs) -> Runs {
    runs.retain(|run| !run.is_empty());
    runs.sort_by_key(|run| run.start);
    let mut joined: Runs = Vec::with_capacity(runs.len());
    for run in runs {
        match joined.last_mut() {
            Some(last) if last.end == run.start => last.end = run.end,
            _ => joined.push(run),
        }
    }
    joined
}

fn without(runs: &[Range<u64>], taken: &[Range<u64>]) -> Runs {
    let mut left = Runs::new();
    for run in runs {
        let mut from = run.start;
        let first = taken.partition_point(|taken| taken.end <= run.start);
        for taken in taken[first..].iter().take_while(|t| t.start < run.end) {
            if from < taken.start {
                left.push(from..taken.start);
            }
            from = taken.end;
        }
        if from < run.end {
            left.push(from..run.end);
        }
    }
    left
}

fn contains(runs: &[Range<u64>], at: u64) -> bool {
    let next = runs.partition_point(|run| run.end <= at);
    runs.get(next).is_some_and(|run| run.start <= at)
}

/// Where the position is once those of `gone`, in order, are taken out of the run; `None`
/// for one of them.
fn closed_up(at: u64, gone: &[u64]) -> Option<u64> {
    match gone.binary_search(&at) {
        Ok(_) => None,
        Err(before) => Some(at - before as u64),
    }
}

/// The same, of each position in `runs`.
fn runs_closed_up(runs: &[Range<u64>], gone: &[u64]) -> Runs {
    let taken = joined(gone.iter().map(|at| *at..*at + 1).collect());
    let left = without(runs, &taken).into_iter();
    let moved = left.map(|run| {
        let before = gone.partition_point(|at| *at < run.start) as u64;
        run.start - before..run.end - before
    });
    joined(moved.collect())
}

fn length(runs: &[Range<u64>]) -> u64 {
    runs.iter().map(|run| run.end - run.start).sum()
}

/// What the grid's items were last read as: what a range of them is asked of.
#[derive(Debug, Clone)]
pub(super) struct AskedOf {
    /// `None` for the place's own items.
    pub search: Option<SearchRead>,
    pub sort: Option<String>,
    pub until: Option<i64>,
    /// A smart collection's query, by which the items were read.
    pub query: Option<String>,
}

/// What "everything" names: a grid as it was last read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct EverythingOf {
    /// `None` for the place's own items.
    search: Option<SearchRead>,
    /// A smart collection's query, by which its items were read.
    query: Option<String>,
    sort: Option<String>,
    until: i64,
}

/// The items of a range, once the library has said.
#[derive(Debug)]
struct Known {
    /// In the range's order; `None` where the result had moved, and it is given up.
    ids: Option<Vec<ItemId>>,
    set: HashSet<ItemId>,
}

/// A range whose items are read, as it was asked for.
#[derive(Debug)]
pub(super) struct RangeRead {
    seq: u64,
    /// Whether it adds its items to the named, or removes them.
    names: bool,
    pub of: AskedOf,
    /// The order its positions are of.
    order: u64,
    /// Those it was asked for, as they were at the call.
    positions: Range<u64>,
    /// The departed among them, in order, which the library has no more.
    departed: Vec<u64>,
    /// The library's offset of the first, and how many it is to answer.
    pub offset: u64,
    pub count: u64,
    /// The library's count of the grid's items at the call.
    total: u64,
    /// The items at its ends, where they were loaded.
    ends: (Option<ItemId>, Option<ItemId>),
    /// What it came to, for all who hold it.
    answer: OnceLock<Known>,
    /// How many reads of it failed.
    failures: AtomicU64,
    /// Held by whoever reads it, so that the others wait for that read.
    turn: Arc<tokio::sync::Mutex<()>>,
}

impl RangeRead {
    /// Whether `ids`, answered with the counts `totals`, are the items the person pointed
    /// at: they begin and end with the items at the ends, and where one was not loaded the
    /// library's count is the grid's.
    pub(super) fn stands(&self, ids: &[ItemId], totals: &[u64]) -> bool {
        let is = |end: Option<ItemId>, id: Option<&ItemId>| end.is_none() || end.as_ref() == id;
        let (first, last) = self.ends;
        ids.len() as u64 == self.count
            && is(first, ids.first())
            && is(last, ids.last())
            && ((first.is_some() && last.is_some()) || totals.iter().all(|t| *t == self.total))
    }

    /// Keeps what the range came to: its items, or `None` where it is given up.
    pub(super) fn tell(&self, ids: Option<Vec<ItemId>>) {
        let set = ids.iter().flatten().copied().collect();
        let _ = self.answer.set(Known { ids, set });
    }

    fn end(&self) -> Option<RangeEnd> {
        let known = self.answer.get()?;
        Some(known.ids.clone().map_or(RangeEnd::Lost, RangeEnd::Items))
    }

    fn failures(&self) -> u64 {
        self.failures.load(Ordering::SeqCst)
    }
}

/// How the read of a range ended.
#[derive(Debug, Clone)]
pub(super) enum RangeEnd {
    Items(Vec<ItemId>),
    /// The result moved: it is given up.
    Lost,
    Failed,
}

/// What reads the items of ranges: a grid's place and its library, without the grid.
#[derive(Clone)]
pub(super) struct RangeReader {
    pub client: ApiClient,
    pub place: Place,
    pub utc_offset: i32,
}

impl RangeReader {
    /// Reads the range, for as long as something holds it and not `stopped`. While someone
    /// else reads it this waits, and gives what that read came to; one stopped came to
    /// nothing, and is made here. The answer is kept, and a failure is not.
    pub(super) async fn read(
        &self,
        range: &Weak<RangeRead>,
        stopped: impl Fn() -> bool,
    ) -> RangeEnd {
        self.read_or_wait(range, stopped).await.0
    }

    /// As [`RangeReader::read`]; and whether the read was made here.
    async fn read_or_wait(
        &self,
        range: &Weak<RangeRead>,
        stopped: impl Fn() -> bool,
    ) -> (RangeEnd, bool) {
        let held = |read: Arc<RangeRead>| (read.turn.clone(), read.failures());
        let Some((turn, failures)) = range.upgrade().map(held) else {
            return (RangeEnd::Failed, false);
        };
        let _turn = turn.lock().await;
        match range.upgrade() {
            None => return (RangeEnd::Failed, false),
            Some(read) => {
                if let Some(end) = read.end() {
                    return (end, false);
                }
                if read.failures() != failures {
                    return (RangeEnd::Failed, false);
                }
            }
        }
        let end = self.read_now(range, stopped).await;
        // Of one that nothing holds any more nothing hears.
        let Some((read, end)) = range.upgrade().zip(end) else {
            return (RangeEnd::Failed, true);
        };
        match &end {
            RangeEnd::Items(ids) => read.tell(Some(ids.clone())),
            RangeEnd::Lost => read.tell(None),
            RangeEnd::Failed => drop(read.failures.fetch_add(1, Ordering::SeqCst)),
        }
        (end, true)
    }

    /// `None` when it was stopped, or nothing holds the range any more.
    async fn read_now(
        &self,
        range: &Weak<RangeRead>,
        stopped: impl Fn() -> bool,
    ) -> Option<RangeEnd> {
        let (mut ids, mut totals) = (Vec::new(), Vec::new());
        loop {
            if stopped() {
                return None;
            }
            let read = range.upgrade()?;
            let limit = (read.count - ids.len() as u64).min(RANGE_IDS);
            if limit == 0 {
                return Some(if read.stands(&ids, &totals) {
                    RangeEnd::Items(ids)
                } else {
                    RangeEnd::Lost
                });
            }
            let (of, offset) = (read.of.clone(), read.offset + ids.len() as u64);
            drop(read);
            match self.ids(of, offset as u32, limit as u32).await {
                Ok(answer) => {
                    if answer.ids.len() as u64 != limit {
                        return Some(RangeEnd::Lost);
                    }
                    ids.extend(answer.ids);
                    totals.push(answer.total);
                }
                Err(_) => return Some(RangeEnd::Failed),
            }
        }
    }

    async fn ids(&self, of: AskedOf, offset: u32, limit: u32) -> Result<GridIds, ClientError> {
        let client = &self.client;
        let (limit, utc_offset) = (Some(limit), self.utc_offset);
        let AskedOf {
            search,
            sort,
            until,
            query: _,
        } = of;
        if let Some(read) = search {
            let query = SearchQuery {
                q: read.q,
                scope: read.scope,
                utc_offset,
                sort,
                offset,
                limit,
                until,
                only: None,
            };
            return client.search_ids(query).await;
        }
        if let Place::Collection { id } = self.place {
            let query = CollectionItemsQuery {
                offset,
                limit,
                sort,
                until,
                utc_offset,
                only: None,
            };
            return client.collection_item_ids(CollectionId(id), query).await;
        }
        let query = GridQuery {
            offset,
            limit,
            sort,
            until,
            only: None,
        };
        match self.place {
            Place::Inbox => client.grid_ids(GridPlace::Inbox, query).await,
            Place::Trash => client.grid_ids(GridPlace::Trash, query).await,
            Place::Tag { id } => client.tag_item_ids(TagId(id), query).await,
            _ => client.grid_ids(GridPlace::All, query).await,
        }
    }

    /// The grid `of` names, as a request names it.
    fn within(&self, of: &EverythingOf) -> Within {
        let utc_offset = self.utc_offset;
        match (&of.search, self.place) {
            (Some(read), _) => Within::Search {
                search: SearchWithin {
                    q: read.q.clone(),
                    scope: read.scope,
                    utc_offset,
                },
            },
            (None, Place::Tag { id }) => Within::Tag { tag: TagId(id) },
            (None, Place::Collection { id }) => Within::Collection {
                collection: CollectionId(id),
                query: of.query.clone(),
                utc_offset,
            },
            (None, place) => Within::Place {
                place: match place {
                    Place::Inbox => ApiPlace::Inbox,
                    Place::Trash => ApiPlace::Trash,
                    _ => ApiPlace::All,
                },
            },
        }
    }

    /// Everything the grid held as it was read, less `except`, as a request names it.
    fn everything(&self, of: &EverythingOf, except: Vec<ItemId>) -> Everything {
        Everything {
            r#in: self.within(of),
            sort: of.sort.clone(),
            until: of.until,
            except,
        }
    }
}

/// What the last call that named an item said of it.
#[derive(Debug, Clone, Copy)]
struct Named {
    seq: u64,
    /// It is in the set. One that is not is kept only while an older range is still out.
    held: bool,
    /// Where its tile was when it was named, in the order `order`, moved since as
    /// [`Selection::close_up`] moves it. `None` for one that left the grid.
    at: Option<u64>,
    order: u64,
    /// `None` while no tile of it has been seen.
    sensitive: Option<bool>,
}

/// A range whose items are not known yet.
#[derive(Debug)]
struct Unread {
    read: Arc<RangeRead>,
    /// The positions it was asked for that no later call over loaded tiles covered, nor a
    /// later range that has answered.
    asked: Runs,
    /// Those that later ranges, by their numbers, cover and may be given up.
    covered: Vec<(u64, Runs)>,
    /// `asked` less all that is covered.
    runs: Runs,
    failed: bool,
    /// The positions taken out of the run since the call, a list for each time: an answer
    /// is laid at what they leave of the read's own.
    closed: Vec<Arc<[u64]>>,
}

impl Unread {
    fn follow(&mut self) {
        self.runs = (self.covered.iter()).fold(self.asked.clone(), |left, (_, covered)| {
            without(&left, covered)
        });
    }
}

/// A loaded tile a call names.
#[derive(Debug, Clone, Copy)]
pub(super) struct Picked {
    pub at: u64,
    pub id: ItemId,
    sensitive: bool,
}

/// What the state needs, counted again at each change.
#[derive(Debug, Default, Clone, Copy)]
struct Tally {
    /// The set's size, with the positions still being read.
    count: u64,
    /// Positions of items to come into the set.
    unread: u64,
    sensitive: u64,
    plain: u64,
    unknown: u64,
}

#[derive(Debug, Default)]
pub(super) struct Selection {
    everything: bool,
    named: HashMap<ItemId, Named>,
    /// In the order of the calls.
    unread: Vec<Unread>,
    /// The number of the last call.
    seq: u64,
    /// Counts the new orders: positions of an earlier one are other items'.
    order: u64,
    lost: bool,
    tally: Tally,
    /// Held in place of items: while there is anything here, nothing else is selected.
    collections: Collections,
}

impl Selection {
    fn is_empty(&self) -> bool {
        !self.everything
            && self.tally.count == 0
            && self.unread.is_empty()
            && self.collections.is_empty()
    }

    fn count(&self, total: u64) -> u64 {
        if self.everything {
            total.saturating_sub(self.tally.count)
        } else {
            self.tally.count
        }
    }

    /// The range of the present order that still covers the position.
    fn covering(&self, at: u64) -> Option<&Unread> {
        let mut unread = self.unread.iter();
        unread.find(|range| range.read.order == self.order && contains(&range.runs, at))
    }

    /// Whether the tile of the item `id` at `at` is in the set, as the last call said.
    fn names(&self, id: ItemId, at: u64) -> bool {
        let named = self.named.get(&id);
        match self.covering(at) {
            Some(range) if named.is_none_or(|named| named.seq < range.read.seq) => range.read.names,
            _ => named.is_some_and(|named| named.held),
        }
    }

    /// Takes positions of the present order from the ranges that covered them: for good, or
    /// for as long as the range `by` stands.
    fn cover(&mut self, runs: &[Range<u64>], by: Option<u64>) {
        for range in &mut self.unread {
            if range.read.order != self.order || runs.is_empty() {
                continue;
            }
            match by {
                Some(by) => range.covered.push((by, runs.to_vec())),
                None => range.asked = without(&range.asked, runs),
            }
            range.follow();
        }
    }

    /// The positions `gone`, in order, are taken out of the run, and those after them move
    /// up: so do all that are held of the present order. Returns whether that changed what
    /// is selected.
    fn close_up(&mut self, gone: &[u64]) -> bool {
        let order = self.order;
        for named in self.named.values_mut().filter(|named| named.order == order) {
            named.at = named.at.and_then(|at| closed_up(at, gone));
        }
        let closed: Arc<[u64]> = gone.into();
        for range in (self.unread.iter_mut()).filter(|range| range.read.order == order) {
            range.asked = runs_closed_up(&range.asked, gone);
            for (_, runs) in &mut range.covered {
                *runs = runs_closed_up(runs, gone);
            }
            range.closed.push(closed.clone());
            range.follow();
        }
        let before = self.tally.count;
        self.recount();
        self.tally.count != before
    }

    /// Whether a call can change anything: one that removes from the named items cannot
    /// while there is none, and no range that may bring one.
    fn can_change(&self, selected: bool) -> bool {
        selected != self.everything
            || self.named.values().any(|named| named.held)
            || self.unread.iter().any(|range| range.read.names)
    }

    /// Selects the tiles `picked` and the range `asked`, of the positions `runs` that are
    /// not loaded, or takes them out. Returns whether that changed what is selected.
    fn select(
        &mut self,
        picked: &[Picked],
        asked: Option<(RangeRead, Runs)>,
        selected: bool,
    ) -> bool {
        let held = selected != self.everything;
        let mut changed = picked
            .iter()
            .any(|tile| self.names(tile.id, tile.at) != held);
        self.seq += 1;
        for tile in picked {
            let named = Named {
                seq: self.seq,
                held,
                at: Some(tile.at),
                order: self.order,
                sensitive: Some(tile.sensitive),
            };
            self.named.insert(tile.id, named);
        }
        self.cover(
            &joined(picked.iter().map(|t| t.at..t.at + 1).collect()),
            None,
        );
        if let Some((mut read, runs)) = asked {
            let same = (self.unread.iter())
                .filter(|range| range.read.order == self.order && range.read.names == held);
            let left = same.fold(runs.clone(), |left, range| without(&left, &range.runs));
            changed |= !left.is_empty();
            (read.seq, read.names, read.order) = (self.seq, held, self.order);
            self.cover(&runs, Some(self.seq));
            self.unread.push(Unread {
                read: Arc::new(read),
                asked: runs.clone(),
                covered: Vec::new(),
                runs,
                failed: false,
                closed: Vec::new(),
            });
        }
        self.lost &= !changed;
        self.recount();
        changed
    }

    fn select_all(&mut self) -> bool {
        let changed = !self.everything || !self.named.is_empty() || !self.unread.is_empty();
        self.everything = true;
        self.named.clear();
        self.unread.clear();
        self.lost &= !changed;
        self.recount();
        changed
    }

    /// Holds no item any more, nor waits for one.
    fn drop_items(&mut self) {
        self.everything = false;
        self.named.clear();
        self.unread.clear();
        self.recount();
    }

    /// An item has left the grid by this device's doing: it leaves the set, and no range
    /// asked for before brings it back. `at` is where the grid holds it.
    fn leave(&mut self, id: ItemId, at: Option<u64>) -> bool {
        self.seq += 1;
        let named = Named {
            seq: self.seq,
            held: false,
            at: None,
            order: self.order,
            sensitive: None,
        };
        let was = (self.named.insert(id, named)).is_some_and(|named| named.held);
        let covered = at.is_some_and(|at| self.covering(at).is_some());
        if let Some(at) = at {
            let tile = at..at + 1;
            self.cover(&[tile], None);
        }
        self.recount();
        was || covered || (self.everything && at.is_some())
    }

    /// The read of a range ended. Returns whether that changed what is selected.
    fn answered(&mut self, read: &Arc<RangeRead>, end: RangeEnd) -> bool {
        let mut unread = self.unread.iter();
        let Some(at) = unread.position(|range| Arc::ptr_eq(&range.read, read)) else {
            return false;
        };
        if matches!(end, RangeEnd::Failed) {
            self.unread[at].failed = true;
            return false;
        }
        let range = self.unread.remove(at);
        let stands = matches!(end, RangeEnd::Items(_));
        for older in &mut self.unread {
            let (its, others) = (std::mem::take(&mut older.covered).into_iter())
                .partition::<Vec<_>, _>(|(by, _)| *by == read.seq);
            older.covered = others;
            for (_, runs) in its.iter().filter(|_| stands) {
                older.asked = without(&older.asked, runs);
            }
            older.follow();
        }
        let mut changed = !range.runs.is_empty();
        if let RangeEnd::Items(ids) = end {
            let departed = |at: &u64| read.departed.binary_search(at).is_ok();
            let positions = read.positions.clone().filter(|at| !departed(at));
            for (at, id) in positions.zip(ids) {
                let old = self.named.get(&id).copied();
                if old.is_some_and(|old| old.seq >= read.seq) {
                    continue;
                }
                changed |= old.is_some_and(|old| old.held) != read.names;
                let named = Named {
                    seq: read.seq,
                    held: read.names,
                    at: (range.closed.iter()).try_fold(at, |at, gone| closed_up(at, gone)),
                    order: read.order,
                    sensitive: old.and_then(|old| old.sensitive),
                };
                self.named.insert(id, named);
            }
        } else {
            self.lost |= changed;
        }
        self.recount();
        changed
    }

    /// Brings what is known of the named items up to date by the tiles read.
    fn saw(&mut self, tiles: impl Iterator<Item = (ItemId, bool)>) {
        let mut changed = false;
        for (id, sensitive) in tiles {
            if let Some(named) = self.named.get_mut(&id)
                && named.sensitive != Some(sensitive)
            {
                named.sensitive = Some(sensitive);
                changed = true;
            }
        }
        if changed {
            self.recount();
        }
    }

    /// Counts what the state shows, and forgets the items not in the set that no older
    /// range could bring back.
    fn recount(&mut self) {
        let oldest = self.unread.iter().map(|range| range.read.seq).min();
        self.named
            .retain(|_, named| named.held || oldest.is_some_and(|oldest| oldest < named.seq));
        let mut tally = Tally::default();
        for named in self.named.values().filter(|named| named.held) {
            match named.sensitive {
                Some(true) => tally.sensitive += 1,
                Some(false) => tally.plain += 1,
                None => tally.unknown += 1,
            }
            // One where a later range is still being read is counted, or not, with that.
            let later = |range: &Unread| {
                range.read.seq > named.seq
                    && range.read.order == named.order
                    && named.at.is_some_and(|at| contains(&range.runs, at))
            };
            tally.count += u64::from(!self.unread.iter().any(later));
        }
        let adding = self.unread.iter().filter(|range| range.read.names);
        tally.unread = adding.map(|range| length(&range.runs)).sum();
        tally.count += tally.unread;
        self.tally = tally;
    }

    fn size(&self, total: u64) -> SelectionSize {
        let most = SELECTION_IDS as u64;
        if self.tally.count > most {
            SelectionSize::TooMany
        } else if self.everything && total > most {
            SelectionSize::BeyondUndo
        } else {
            SelectionSize::Fits
        }
    }

    fn state(
        &self,
        (holds, total): (Selecting, u64),
        version: u64,
        summary: SelectionSummaryState,
    ) -> SelectionState {
        let Tally {
            unread,
            sensitive,
            plain,
            unknown,
            ..
        } = self.tally;
        SelectionState {
            holds,
            count: match holds {
                Selecting::Collections => self.collections.count(),
                _ => self.count(total),
            },
            everything: self.everything,
            reading: self.unread.iter().any(|range| !range.failed) || self.collections.is_reading(),
            range_lost: self.lost,
            size: self.size(total),
            sensitive: if self.everything || unread + unknown > 0 || (sensitive > 0 && plain > 0) {
                SelectedSensitive::SomeOrUnknown
            } else if sensitive > 0 {
                SelectedSensitive::All
            } else {
                SelectedSensitive::None
            },
            version,
            summary,
        }
    }
}

/// What a selection names, apart from the grid.
#[derive(Debug)]
pub(super) struct Names {
    count: u64,
    /// The items named one by one, or left out, are more than a request can name.
    too_many: bool,
    /// What everything is of; `None` for a selection of items.
    pub(super) everything: Option<EverythingOf>,
    /// The grid as it was last read, whose order a selection of items is filed in.
    shown: Option<EverythingOf>,
    named: HashMap<ItemId, Named>,
    /// The ranges that were out, whose items are known once they answer.
    unread: Vec<Arc<RangeRead>>,
}

impl Names {
    fn holds(&self, id: ItemId) -> bool {
        let named = self.named.get(&id).map(|named| (named.seq, named.held));
        let read = (self.unread.iter())
            .filter(|range| (range.answer.get()).is_some_and(|known| known.set.contains(&id)))
            .map(|range| (range.seq, range.names));
        let last = named.into_iter().chain(read).max_by_key(|(seq, _)| *seq);
        last.is_some_and(|(_, held)| held) != self.everything.is_some()
    }

    /// The items named one by one, or left out of everything, by what is known now.
    pub(super) fn listed(&self) -> Vec<ItemId> {
        let named = self.named.iter();
        let mut last: HashMap<ItemId, (u64, bool)> =
            (named.map(|(id, named)| (*id, (named.seq, named.held)))).collect();
        for range in &self.unread {
            for id in range.answer.get().into_iter().flat_map(|known| &known.set) {
                let said = last.entry(*id).or_insert((range.seq, range.names));
                if said.0 < range.seq {
                    *said = (range.seq, range.names);
                }
            }
        }
        let held = last.into_iter().filter(|(_, (_, held))| *held);
        held.map(|(id, _)| id).collect()
    }
}

/// What a selection named when it was taken. It does not change with the grid, and is acted
/// on in the library it was made in, though the grid is gone.
#[derive(uniffi::Object)]
pub struct Selected {
    names: Names,
    /// The library, and the device it is used as.
    library: (String, i64),
    reader: RangeReader,
    grid: Weak<Inner>,
}

#[uniffi::export]
impl Selected {
    pub fn count(&self) -> u64 {
        self.names.count
    }

    /// Whether it names this item, as far as is known: an app dims the tiles on screen.
    pub fn holds(&self, item: String) -> bool {
        item.parse().is_ok_and(|id| self.names.holds(id))
    }
}

impl Selected {
    pub(super) fn new(names: Names, grid: &Arc<Inner>, place: Place) -> Selected {
        Selected {
            names,
            library: (grid.library.clone(), grid.device),
            reader: grid.reader(place),
            grid: Arc::downgrade(grid),
        }
    }

    pub(crate) fn library(&self) -> ((String, i64), ApiClient) {
        (self.library.clone(), self.reader.client.clone())
    }

    /// The grid it was made in and its sort, as they were last read; `None` before the
    /// first read.
    pub(crate) fn order(&self) -> Option<GridOrder> {
        self.names.shown.as_ref().map(|of| GridOrder {
            r#in: self.reader.within(of),
            sort: of.sort.clone(),
        })
    }

    /// Whether it was made in a grid of `place` that showed no search.
    pub(super) fn made_in(&self, place: Place) -> bool {
        let searched = |of: &EverythingOf| of.search.is_some();
        self.reader.place == place && !self.names.shown.as_ref().is_some_and(searched)
    }

    pub(super) fn is_everything(&self) -> bool {
        self.names.everything.is_some()
    }

    /// Whether it names the item, as [`Selected::holds`] says.
    pub(super) fn names(&self, item: ItemId) -> bool {
        self.names.holds(item)
    }

    /// How many items it names; `None` while a range of it is not read.
    pub(super) fn known(&self) -> Option<usize> {
        let mut unread = self.names.unread.iter();
        (unread.all(|range| range.answer.get().is_some())).then(|| self.names.listed().len())
    }

    /// The items named one by one, as [`Selected::selection`] gives them.
    pub(super) async fn items(&self) -> Result<Vec<ItemId>, StateError> {
        match self.selection().await? {
            ApiSelection::Items(items) => Ok(items),
            ApiSelection::All(_) => Err(StateError::Failed {
                detail: "everything is selected".into(),
            }),
        }
    }

    /// Whether it is of more IDs than a request can name.
    pub(crate) fn too_many(&self) -> bool {
        self.names.too_many
    }

    /// The selection as a request names it, once every range of it is read. One whose read
    /// failed, before or while this waits for it, is read once more, here: a read that
    /// someone else makes meanwhile is not that one. If it fails too, the grid gives the
    /// range up and nothing is named.
    pub(crate) async fn selection(&self) -> Result<ApiSelection, StateError> {
        for range in &self.names.unread {
            let held = Arc::downgrade(range);
            let end = loop {
                let first = range.failures() == 0;
                let (end, here) = self.reader.read_or_wait(&held, || false).await;
                if !matches!(end, RangeEnd::Failed) || (here && !first) {
                    break end;
                }
            };
            let failed = matches!(end, RangeEnd::Failed);
            if let Some(grid) = self.grid.upgrade() {
                grid.range_settled(range, if failed { RangeEnd::Lost } else { end });
            }
            if failed {
                return Err(StateError::NoAnswer {
                    detail: "the items of a range of the selection could not be read".into(),
                });
            }
        }
        let listed = self.names.listed();
        if listed.len() > SELECTION_IDS {
            return Err(StateError::TooMany);
        }
        Ok(match &self.names.everything {
            Some(of) => ApiSelection::All(self.reader.everything(of, listed)),
            None => ApiSelection::Items(listed),
        })
    }
}

impl Data {
    /// Begins selecting, with nothing selected, unless a selection is.
    pub(super) fn begin_selecting(&mut self) {
        self.selection.get_or_insert_default();
    }

    /// Ends the selection. The ranges it alone waited for are not read.
    pub(super) fn end_selecting(&mut self) {
        let ended = self.selection.take();
        self.selection_version += u64::from(ended.is_some_and(|ended| !ended.is_empty()));
    }

    /// Selects the tiles from `first` to `last`, or takes them out.
    pub(super) fn select(&mut self, first: u64, last: u64, selected: bool) {
        if self.selecting() == Selecting::Collections {
            return;
        }
        self.begin_selecting();
        let (first, last) = (first.min(last), first.max(last));
        let Some((children, total)) = self.child_tiles().zip(self.items.total) else {
            return;
        };
        let span = first.saturating_sub(children)
            ..last.saturating_add(1).saturating_sub(children).min(total);
        let selection = self.selection.as_ref().expect("it was begun");
        if span.is_empty() || !selection.can_change(selected) {
            return;
        }
        let picked: Vec<Picked> = self.loaded_in(span.clone()).collect();
        let asked = self.range_over(span, &picked);
        let selection = self.selection.as_mut().expect("it was begun");
        let begun = asked.is_some();
        if selected {
            selection.collections = Collections::default();
        }
        if selection.select(&picked, asked, selected) {
            self.selection_version += 1;
            if !selected && self.end_if_none_left(0) {
                return;
            }
        }
        let selection = self.selection.as_ref().expect("it was begun");
        if begun && let Some(range) = selection.unread.last() {
            self.range_reads.push_back(Arc::downgrade(&range.read));
        }
    }

    /// Ends a selection of which a change has left nothing, and returns whether it has.
    /// `gone` of the items the grid still counts have left it.
    fn end_if_none_left(&mut self, gone: u64) -> bool {
        let left = (self.selection.as_ref())
            .zip(self.library_total())
            .map(|(selection, total)| selection.count(total.saturating_sub(gone)));
        if left == Some(0) {
            self.end_selecting();
        }
        left == Some(0)
    }

    /// What is to be read of the items at `span` that are not `picked`, with their
    /// positions; `None` where all are loaded, or none can be named yet.
    fn range_over(&self, span: Range<u64>, picked: &[Picked]) -> Option<(RangeRead, Runs)> {
        let of = self.asked_of.clone()?;
        let departed: Vec<u64> = (self.departed.range(span.clone()))
            .map(|(at, _)| *at)
            .collect();
        let known = departed.iter().chain(picked.iter().map(|tile| &tile.at));
        let known = joined(known.map(|at| *at..at + 1).collect());
        let runs = without(std::slice::from_ref(&span), &known);
        if runs.is_empty() {
            return None;
        }
        let there = |at: &u64| departed.binary_search(at).is_err();
        let (first, last) = (span.clone().find(there)?, span.clone().rev().find(there)?);
        let end = |at: u64| picked.iter().find(|tile| tile.at == at).map(|tile| tile.id);
        let read = RangeRead {
            seq: 0,
            names: false,
            of,
            order: 0,
            offset: self.library_offset(span.start),
            count: span.end - span.start - departed.len() as u64,
            total: self.library_total()?,
            ends: (end(first), end(last)),
            departed,
            positions: span,
            answer: OnceLock::new(),
            failures: AtomicU64::new(0),
            turn: Arc::default(),
        };
        Some((read, runs))
    }

    /// Selects the tile if it is not selected, and takes it out if it is, which ends the
    /// selection with the last one.
    pub(super) fn toggle(&mut self, position: u64) {
        let selected = self.selected_in(position, 1).is_empty();
        self.select(position, position, selected);
    }

    pub(super) fn select_all(&mut self) {
        let collections = self.selects_all_collections();
        if collections == Some(true) {
            self.select_children(0, u64::MAX, true);
            return;
        }
        self.begin_selecting();
        if collections.is_none() {
            return;
        }
        let selection = self.selection.as_mut().expect("it was begun");
        selection.collections = Collections::default();
        self.selection_version += u64::from(selection.select_all());
    }

    /// The selected positions of the one space of tiles among `count` from `first`.
    pub(super) fn selected_in(&self, first: u64, count: u64) -> Vec<Run> {
        let bounds = (self.selection.as_ref())
            .zip(self.child_tiles())
            .zip(self.items.total);
        let Some(((selection, children), total)) = bounds else {
            return Vec::new();
        };
        let end = first.saturating_add(count).saturating_sub(children);
        let window = first.saturating_sub(children)..end.min(total);
        if window.is_empty() {
            return Vec::new();
        }
        let loaded: Vec<Picked> = self.loaded_in(window.clone()).collect();
        let known = joined(loaded.iter().map(|tile| tile.at..tile.at + 1).collect());
        let mut named: Runs = (loaded.iter())
            .filter(|tile| selection.names(tile.id, tile.at))
            .map(|tile| tile.at..tile.at + 1)
            .collect();
        let adding = (selection.unread.iter())
            .filter(|range| range.read.names && range.read.order == selection.order);
        for range in adding {
            let within = range.runs.iter();
            let within = within.map(|r| r.start.max(window.start)..r.end.min(window.end));
            named.extend(without(&joined(within.collect()), &known));
        }
        let mut selected = joined(named);
        if selection.everything {
            selected = without(std::slice::from_ref(&window), &selected);
        }
        let departed = self.departed.range(window).map(|(at, _)| *at..at + 1);
        (without(&selected, &joined(departed.collect())).iter())
            .map(|run| Run {
                first: children + run.start,
                count: run.end - run.start,
            })
            .collect()
    }

    /// Whether everything is selected, less fewer items than there are.
    pub(super) fn selects_everything(&self) -> bool {
        let total = self.library_total().unwrap_or(0);
        (self.selection.as_ref()).is_some_and(|s| s.everything && s.count(total) > 0)
    }

    /// `None` with nothing selected, and for everything until the grid was read once.
    pub(super) fn selected(&self) -> Option<Names> {
        let selection = self.selection.as_ref()?;
        let count = selection.count(self.library_total().unwrap_or(0));
        let everything = if selection.everything {
            Some(self.everything_of.clone()?)
        } else {
            None
        };
        (count > 0).then(|| Names {
            count,
            too_many: selection.tally.count > SELECTION_IDS as u64,
            everything,
            shown: self.everything_of.clone(),
            named: selection.named.clone(),
            unread: (selection.unread.iter())
                .map(|range| range.read.clone())
                .collect(),
        })
    }

    /// Notes what "everything" names, once the first read of the items has answered, and in
    /// a collection the read of its kind and query too. Until then it is what it was.
    pub(super) fn note_everything(&mut self) {
        let unread = matches!(self.place(), Place::Collection { .. })
            && self.reading.is_none()
            && (self.info != Step::Done || self.state.collection_kind.is_none());
        if !self.items.learned || unread {
            return;
        }
        let Some(of) = &self.asked_of else {
            return;
        };
        self.everything_of = of.until.map(|until| EverythingOf {
            search: of.search.clone(),
            query: of.query.clone(),
            sort: of.sort.clone(),
            until,
        });
        if (self.selection.as_ref()).is_some_and(|selection| selection.everything) {
            // It names what the grid now holds.
            self.summary_stale();
        }
    }

    /// The items loaded at the positions `span`, in order, without the departed.
    pub(super) fn loaded_in(&self, span: Range<u64>) -> impl Iterator<Item = Picked> {
        let last = span.end.saturating_sub(1).max(span.start);
        let pages = (span.start / PAGE) as u32..=(last / PAGE) as u32;
        (self.items.pages.range(pages))
            .flat_map(|(page, loaded)| (u64::from(*page) * PAGE..).zip(&loaded.tiles))
            .filter(move |(at, _)| span.contains(at) && !self.departed.contains_key(at))
            .filter_map(|(at, tile)| {
                item_of(tile).map(|(id, sensitive)| Picked { at, id, sensitive })
            })
    }

    /// The next range to read, one at a time; one that no selection waits for any more is
    /// passed over.
    pub(super) fn next_range(&mut self) -> Option<Weak<RangeRead>> {
        if self.range_out {
            return None;
        }
        while let Some(range) = self.range_reads.pop_front() {
            if range.strong_count() > 0 {
                self.range_out = true;
                return Some(range);
            }
        }
        None
    }

    /// Takes the end of the read of `range`, whose place the next one takes.
    pub(super) fn range_read(&mut self, range: &Weak<RangeRead>, end: RangeEnd) {
        self.range_out = false;
        if let Some(read) = range.upgrade() {
            self.range_ended(&read, end);
        }
    }

    /// Takes how the read of a range ended, whoever made it, if the selection waits for it.
    pub(super) fn range_ended(&mut self, read: &Arc<RangeRead>, end: RangeEnd) {
        let Some(selection) = self.selection.as_mut() else {
            return;
        };
        if selection.answered(read, end) {
            self.selection_version += 1;
        }
        // Tiles loaded since the call tell what they are.
        let pages = self.items.pages.values();
        selection.saw(pages.flat_map(|loaded| &loaded.tiles).filter_map(item_of));
    }

    /// An item leaves the grid by a command of this device's, which ends the selection if
    /// nothing else is selected. `at` is where the grid holds it, and `counted` whether it
    /// still counts it.
    pub(super) fn leave_selection(&mut self, item: ItemId, at: Option<u64>, counted: bool) {
        if let Some(selection) = &mut self.selection
            && selection.leave(item, at)
        {
            self.selection_version += 1;
            self.end_if_none_left(u64::from(counted));
        }
    }

    /// The departed are to be taken out of the run, and the items after them move up.
    pub(super) fn close_up_selection(&mut self) {
        let gone: Vec<u64> = self.departed.keys().copied().collect();
        if let Some(selection) = &mut self.selection {
            self.selection_version += u64::from(selection.close_up(&gone));
        }
    }

    /// The tiles were cleared for a new order: no position names an item until its first
    /// read answers, and those of the ranges out are other items'.
    pub(super) fn forget_positions(&mut self) {
        self.asked_of = None;
        if let Some(selection) = &mut self.selection {
            selection.order += 1;
        }
    }

    /// Brings what the selection knows of `tiles` up to date.
    pub(super) fn selection_saw(&mut self, tiles: &[Tile]) {
        if let Some(selection) = &mut self.selection {
            selection.saw(tiles.iter().filter_map(item_of));
        }
    }

    pub(super) fn selection_state(&self) -> Option<SelectionState> {
        let total = self.library_total().unwrap_or(0);
        let version = self.selection_version;
        (self.selection.as_ref())
            .map(|s| s.state((self.selecting(), total), version, self.summary_state()))
    }

    /// Whether anything is selected, and no more than a request can name.
    pub(super) fn can_name_selection(&self) -> bool {
        let total = self.library_total().unwrap_or(0);
        (self.selection.as_ref()).is_some_and(|selection| {
            selection.count(total) > 0 && selection.size(total) != SelectionSize::TooMany
        })
    }

    /// Whether the items of a range are not known, its read being out or having failed.
    pub(super) fn has_unread_ranges(&self) -> bool {
        (self.selection.as_ref()).is_some_and(|selection| !selection.unread.is_empty())
    }

    /// Whether a range is still being read.
    pub(super) fn is_reading_ranges(&self) -> bool {
        let mut unread = self
            .selection
            .iter()
            .flat_map(|selection| &selection.unread);
        unread.any(|range| !range.failed)
    }

    /// Has the ranges whose read failed read again, held as asked meanwhile.
    pub(super) fn retry_ranges(&mut self) {
        let unread = (self.selection.iter_mut()).flat_map(|selection| &mut selection.unread);
        for range in unread.filter(|range| range.failed) {
            range.failed = false;
            self.range_reads.push_back(Arc::downgrade(&range.read));
        }
    }
}

/// The item of a tile, and whether it is sensitive.
pub(super) fn item_of(tile: &Tile) -> Option<(ItemId, bool)> {
    match tile {
        Tile::Item { item } => Some((item.id.parse().ok()?, item.sensitive)),
        _ => None,
    }
}

#[cfg(test)]
pub(super) mod tests;
