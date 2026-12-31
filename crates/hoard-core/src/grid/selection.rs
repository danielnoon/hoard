//! What is selected in a grid: items, or everything less some items, with the ranges made
//! over tiles that are not loaded until their items are read (docs/design/core.md, "A
//! selection").
//!
//! Both kinds of selection keep one set of *named* items: those picked, or those taken out
//! of everything. Every call takes the next number of a sequence, and so does a range it
//! asks for. An answer writes only the items named last before its range, so the order in
//! which ranges answer does not matter. Positions here are those of the grid's items.

use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::sync::{Arc, OnceLock, Weak};

use hoard_api::{ItemId, SELECTION_IDS};

use super::data::{Data, PAGE};
use super::records::{Run, SelectedSensitive, SelectionSize, SelectionState, Tile};
use super::search::SearchRead;

/// The most IDs one request answers.
pub(super) const RANGE_IDS: u64 = 10_000;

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
    /// Its items once read; none where it was given up.
    answer: OnceLock<HashSet<ItemId>>,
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

    /// Lets each [`Selected`] that waits for the range know its items.
    pub(super) fn tell(&self, ids: &[ItemId]) {
        let _ = self.answer.set(ids.iter().copied().collect());
    }
}

/// How the read of a range ended.
pub(super) enum RangeEnd {
    Items(Vec<ItemId>),
    /// The result moved: it is given up.
    Lost,
    Failed,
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
struct Picked {
    at: u64,
    id: ItemId,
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
}

impl Selection {
    fn is_empty(&self) -> bool {
        !self.everything && self.tally.count == 0 && self.unread.is_empty()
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

    fn state(&self, total: u64, version: u64) -> SelectionState {
        let Tally {
            count,
            unread,
            sensitive,
            plain,
            unknown,
        } = self.tally;
        let most = SELECTION_IDS as u64;
        SelectionState {
            count: self.count(total),
            everything: self.everything,
            reading: self.unread.iter().any(|range| !range.failed),
            range_lost: self.lost,
            size: if count > most {
                SelectionSize::TooMany
            } else if self.everything && total > most {
                SelectionSize::BeyondUndo
            } else {
                SelectionSize::Fits
            },
            sensitive: if self.everything || unread + unknown > 0 || (sensitive > 0 && plain > 0) {
                SelectedSensitive::SomeOrUnknown
            } else if sensitive > 0 {
                SelectedSensitive::All
            } else {
                SelectedSensitive::None
            },
            version,
        }
    }
}

/// What a selection named when it was taken. It does not change with the grid.
#[derive(Debug, uniffi::Object)]
pub struct Selected {
    count: u64,
    everything: bool,
    named: HashMap<ItemId, Named>,
    /// The ranges that were out, whose items are known once they answer.
    unread: Vec<Arc<RangeRead>>,
}

#[uniffi::export]
impl Selected {
    pub fn count(&self) -> u64 {
        self.count
    }

    /// Whether it names this item, as far as is known: an app dims the tiles on screen.
    pub fn holds(&self, item: String) -> bool {
        let Ok(id) = item.parse::<ItemId>() else {
            return false;
        };
        let named = self.named.get(&id).map(|named| (named.seq, named.held));
        let read = (self.unread.iter())
            .filter(|range| range.answer.get().is_some_and(|ids| ids.contains(&id)))
            .map(|range| (range.seq, range.names));
        let last = named.into_iter().chain(read).max_by_key(|(seq, _)| *seq);
        last.is_some_and(|(_, held)| held) != self.everything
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
        if selection.select(&picked, asked, selected) {
            self.selection_version += 1;
        }
        if begun && let Some(range) = selection.unread.last() {
            self.range_reads.push_back(Arc::downgrade(&range.read));
        }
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
        };
        Some((read, runs))
    }

    /// Selects the tile if it is not selected, and takes it out if it is.
    pub(super) fn toggle(&mut self, position: u64) {
        let selected = self.selected_in(position, 1).is_empty();
        self.select(position, position, selected);
    }

    pub(super) fn select_all(&mut self) {
        self.begin_selecting();
        let selection = self.selection.as_mut().expect("it was begun");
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

    pub(super) fn selected(&self) -> Option<Arc<Selected>> {
        let selection = self.selection.as_ref()?;
        let count = selection.count(self.library_total().unwrap_or(0));
        (count > 0).then(|| {
            Arc::new(Selected {
                count,
                everything: selection.everything,
                named: selection.named.clone(),
                unread: (selection.unread.iter())
                    .map(|range| range.read.clone())
                    .collect(),
            })
        })
    }

    /// The items loaded at the positions `span`, in order, without the departed.
    fn loaded_in(&self, span: Range<u64>) -> impl Iterator<Item = Picked> {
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
        let Some((read, selection)) = range.upgrade().zip(self.selection.as_mut()) else {
            return;
        };
        if selection.answered(&read, end) {
            self.selection_version += 1;
        }
        // Tiles loaded since the call tell what they are.
        let pages = self.items.pages.values();
        selection.saw(pages.flat_map(|loaded| &loaded.tiles).filter_map(item_of));
    }

    /// An item leaves the grid by a command of this device's.
    pub(super) fn leave_selection(&mut self, item: ItemId, at: Option<u64>) {
        if let Some(selection) = &mut self.selection {
            self.selection_version += u64::from(selection.leave(item, at));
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
        (self.selection.as_ref()).map(|selection| selection.state(total, self.selection_version))
    }
}

/// The item of a tile, and whether it is sensitive.
fn item_of(tile: &Tile) -> Option<(ItemId, bool)> {
    match tile {
        Tile::Item { item } => Some((item.id.parse().ok()?, item.sensitive)),
        _ => None,
    }
}

#[cfg(test)]
mod tests;
