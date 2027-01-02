//! The items that left a grid while a viewer goes through it, by this device's commands
//! or found gone from a page read again (docs/design/core.md, "An item's state", "A grid
//! under an open viewer").
//!
//! The *run* is the grid's items as the viewer goes through them, by position: a departed
//! item keeps its position in it, and the count stays. The *library's offset* of a run
//! position is that position less the departed before it, which is where the library, that
//! holds the departed no more, has the item.

use std::collections::{BTreeMap, HashSet};

use hoard_api::{ItemId, Place as ApiPlace, SearchScope};

use super::Answer;
use super::data::{Data, ListKind, Loaded, PAGE, Reaction, react, same_tiles};
use super::records::{GridFailure, Tile};
use crate::api::ApiClient;
use crate::shell::Place;
use crate::states::{Change, SelectionChanged, StateError};

/// What the items a grid shows have in common, as a change of state can end it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Holds {
    /// All, a tag, a collection and a search: the items not in the Trash.
    NotTrashed,
    /// The Inbox, and a search in its scope.
    Inbox,
    Trash,
}

impl Holds {
    /// Whether `change` takes an item out, for a device that `sees` sensitive items or not.
    fn loses_by(self, change: Change, sees: bool) -> bool {
        if change == Change::MarkSensitive {
            return !sees;
        }
        match self {
            Holds::NotTrashed => change == Change::MoveToTrash,
            Holds::Inbox => matches!(change, Change::MoveToTrash | Change::MarkTriaged),
            Holds::Trash => matches!(change, Change::Restore | Change::DeleteForGood),
        }
    }

    /// Whether `change` can bring an item in.
    fn gains_by(self, change: Change, sees: bool) -> bool {
        if change == Change::MarkNotSensitive {
            return !sees;
        }
        match self {
            Holds::NotTrashed => change == Change::Restore,
            Holds::Inbox => matches!(change, Change::Restore | Change::ReturnToInbox),
            Holds::Trash => change == Change::MoveToTrash,
        }
    }
}

/// What this device's commands made of a departed item.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
struct ItemState {
    trashed: bool,
    triaged: bool,
    sensitive: bool,
    deleted: bool,
}

impl ItemState {
    fn after(mut self, change: Change) -> ItemState {
        match change {
            Change::MoveToTrash => self.trashed = true,
            Change::Restore => self.trashed = false,
            Change::MarkTriaged => self.triaged = true,
            Change::ReturnToInbox => self.triaged = false,
            Change::MarkSensitive => self.sensitive = true,
            Change::MarkNotSensitive => self.sensitive = false,
            Change::DeleteForGood => self.deleted = true,
        }
        self
    }

    /// Whether a grid of `holds` has the item, read now by a device that `sees` sensitive
    /// items or not.
    fn belongs(self, holds: Holds, sees: bool) -> bool {
        !self.deleted
            && (sees || !self.sensitive)
            && match holds {
                Holds::NotTrashed => !self.trashed,
                Holds::Inbox => !self.trashed && !self.triaged,
                Holds::Trash => self.trashed,
            }
    }
}

/// An item that left the library's list and keeps its place in the run.
#[derive(Debug)]
pub(super) struct Departed {
    item: ItemId,
    tile: Tile,
    state: ItemState,
    /// Its last command got no answer, and the library may have made the change: the
    /// next notice of it is not the grid's own to leave alone.
    uncertain: bool,
    /// It was found gone from its page, and which change took it out is not known, nor so
    /// which one brings it back: only its page tells.
    found: bool,
    /// It departed in an earlier generation, whose successor's first read may have counted
    /// it besides.
    carried: bool,
}

impl Departed {
    #[cfg(test)]
    pub(super) fn item(&self) -> ItemId {
        self.item
    }
}

/// The tiles without those at the positions `gone`, in order, the rest closed up.
pub(super) fn closed_up(pages: BTreeMap<u32, Loaded>, gone: &[u64]) -> BTreeMap<u32, Loaded> {
    let mut closed: BTreeMap<u32, Loaded> = BTreeMap::new();
    for (page, loaded) in pages {
        for (position, tile) in (u64::from(page) * PAGE..).zip(loaded.tiles) {
            let Err(before) = gone.binary_search(&position) else {
                continue;
            };
            let offset = position - before as u64;
            let moved = closed
                .entry((offset / PAGE) as u32)
                .or_insert_with(|| Loaded {
                    tiles: Vec::new(),
                    fresh: false,
                    placed: false,
                });
            moved.tiles.resize((offset % PAGE) as usize, Tile::Waiting);
            moved.tiles.push(tile);
        }
    }
    closed
}

/// This device's commands on one item, not yet answered.
#[derive(Debug, Default)]
pub(super) struct Out {
    changes: Vec<Change>,
    /// A notice of the item was left alone, for the answer to account for.
    left_alone: bool,
    /// The grid held the item in another run, when a command was taken or a generation
    /// began: while it is not loaded, whether the present reads count it is not known,
    /// nor its position.
    stray: bool,
}

impl Data {
    /// Gives every thumbnail held the address now in use.
    pub(super) fn readdress(&mut self, client: &ApiClient) {
        let pages = self.items.pages.values_mut();
        let tiles = pages.flat_map(|loaded| &mut loaded.tiles).chain(
            self.departed
                .values_mut()
                .map(|departed| &mut departed.tile),
        );
        let tiles = tiles.chain(self.placing.kept_tiles());
        let mut changed = false;
        for tile in tiles {
            changed |= tile.readdress(client);
        }
        if changed {
            self.state.tiles_version += 1;
        }
    }

    fn holds(&self) -> Holds {
        match (&self.reading, self.place()) {
            (Some(read), _) if read.scope == SearchScope::Inbox => Holds::Inbox,
            (Some(_), _) => Holds::NotTrashed,
            (None, Place::Inbox) => Holds::Inbox,
            (None, Place::Trash) => Holds::Trash,
            _ => Holds::NotTrashed,
        }
    }

    /// Whether `change` takes an item out of the grid.
    fn loses_by(&self, change: Change) -> bool {
        self.holds().loses_by(change, self.sees_sensitive)
    }

    /// Whether `change` can bring an item into the grid.
    fn gains_by(&self, change: Change) -> bool {
        self.holds().gains_by(change, self.sees_sensitive)
    }

    /// The position in the run of an item loaded.
    pub(super) fn position_of(&self, item: ItemId) -> Option<u64> {
        self.position_in(item, |loaded| loaded.placed)
    }

    /// The same, of an item loaded in this generation.
    pub(super) fn fresh_position_of(&self, item: ItemId) -> Option<u64> {
        self.position_in(item, |loaded| loaded.fresh)
    }

    /// The position of an item in the pages that are `of` a kind.
    fn position_in(&self, item: ItemId, of: impl Fn(&Loaded) -> bool) -> Option<u64> {
        let id = item.to_string();
        self.items.pages.iter().find_map(|(page, loaded)| {
            let at = loaded
                .tiles
                .iter()
                .position(|tile| matches!(tile, Tile::Item { item } if item.id == id));
            at.filter(|_| of(loaded))
                .map(|at| u64::from(*page) * PAGE + at as u64)
        })
    }

    fn departed_at(&self, item: ItemId) -> Option<u64> {
        self.departed
            .iter()
            .find_map(|(position, departed)| (departed.item == item).then_some(*position))
    }

    /// The library's offset of the run's `position`.
    pub(super) fn library_offset(&self, position: u64) -> u64 {
        position - self.departed.range(..position).count() as u64
    }

    /// The count the library has of the run's items.
    pub(super) fn library_total(&self) -> Option<u64> {
        let total = self.items.total?;
        Some(total.saturating_sub(self.departed.len() as u64))
    }

    /// The offset and limit that read the items of `page` which have not departed. The
    /// limit is 1 where all have: the answer still tells the total.
    pub(super) fn library_range(&self, page: u32) -> (u32, u32) {
        let first = u64::from(page) * PAGE;
        let departed = self.departed.range(first..first + PAGE).count() as u64;
        (
            self.library_offset(first) as u32,
            (PAGE - departed).max(1) as u32,
        )
    }

    /// The tiles of `page`: the departed at their positions, the `answered` ones in order
    /// around them. `Waiting` fills what an answer too short leaves before a departed
    /// item.
    pub(super) fn lay(&self, page: u32, answered: Vec<Tile>) -> Vec<Tile> {
        let first = u64::from(page) * PAGE;
        let positions = first..first + PAGE;
        let last = self.departed.range(positions.clone()).next_back();
        let last = last.map(|(position, _)| *position);
        let mut answered = answered.into_iter();
        positions
            .map_while(|position| match self.departed.get(&position) {
                Some(departed) => Some(departed.tile.clone()),
                None => answered
                    .next()
                    .or_else(|| (last > Some(position)).then_some(Tile::Waiting)),
            })
            .collect()
    }

    /// Whether a command out may take an item out of the library's list, and whether one
    /// may bring one back.
    fn commands_out(&self) -> (bool, bool) {
        let (mut leaving, mut returning) = (false, false);
        for (item, out) in &self.commands {
            if let Some(at) = self.departed_at(*item) {
                let departed = &self.departed[&at];
                let mut state = departed.state;
                returning |= departed.found
                    || out.changes.iter().any(|change| {
                        state = state.after(*change);
                        self.comes_back(state)
                    });
            } else if self.items.learned || self.position_of(*item).is_some() {
                leaving |= self.leaving(*item);
                returning |= self.strays_by(*item, |change| self.gains_by(change));
            }
        }
        (leaving, returning)
    }

    /// Whether a departed item, whose page is to be read again, may be back.
    fn return_awaited(&self) -> bool {
        let mut named = self.named.iter();
        named.any(|item| self.departed_at(*item).is_some())
    }

    /// Whether an answer of `total` items may hold a change of this device's that is not
    /// answered yet, so that its items would be laid off their places: the total is not
    /// the one expected while a command is out that takes an item out or brings one back,
    /// or both kinds are out, or one leaving while a return is awaited, whose changes can
    /// hide each other in the total. No total is
    /// expected of a generation's first read: one of either kind is enough.
    pub(super) fn in_doubt(&self, total: u64) -> bool {
        let (leaving, returning) = self.commands_out();
        if self.items.learned && self.library_total() == Some(total) {
            leaving && (returning || self.return_awaited())
        } else {
            leaving || returning
        }
    }

    /// Whether a departed item this device took out, now in `state`, is back where it was.
    /// Never in the Trash's grid once it has its snapshot: an item trashed again is newer.
    fn comes_back(&self, state: ItemState) -> bool {
        let holds = self.holds();
        state.belongs(holds, self.sees_sensitive) && (holds != Holds::Trash || !self.items.learned)
    }

    /// Corrects the departed by an answer that another device's change made differ from
    /// what is kept: an item the library has again is departed no more, and one past the
    /// end moves up to it. Returns whether any changed, which the answer was not asked
    /// for with.
    pub(super) fn regroup(&mut self, answer: &Answer) -> bool {
        let expected = self.library_total();
        let has = |departed: &Departed| {
            let id = departed.item.to_string();
            let is = |tile: &Tile| matches!(tile, Tile::Item { item } if item.id == id);
            answer.tiles.iter().any(is)
        };
        let back: Vec<u64> = (self.departed.iter())
            .filter_map(|(at, departed)| has(departed).then_some(*at))
            .collect();
        let mut twice = 0;
        for at in &back {
            // One with a command out came back by it, after the first read.
            let counted = |back: &Departed| back.carried && !self.commands.contains_key(&back.item);
            twice += u64::from(self.departed.remove(at).is_some_and(|back| counted(&back)));
        }
        if let Some(first) = back.first() {
            // The pages from there on may have been read at the wrong offset.
            for (_, loaded) in self.items.pages.range_mut((first / PAGE) as u32..) {
                loaded.fresh = false;
            }
            // Where the first read counted them twice, the run is that much shorter.
            if self.items.learned && expected == Some(answer.total) {
                self.items.total = self.items.total.map(|total| total - twice);
            }
        }
        let mut moved = false;
        if !self.items.learned {
            let mut end = answer.total + self.departed.len() as u64;
            for (at, departed) in std::mem::take(&mut self.departed).into_iter().rev() {
                end = at.min(end - 1);
                moved |= end != at;
                self.departed.insert(end, departed);
            }
        }
        let changed = moved || !back.is_empty();
        if changed {
            self.count_departure();
        }
        changed
    }

    /// Whether a command out would take the item out, which is loaded or may be counted.
    fn leaving(&self, item: ItemId) -> bool {
        self.commands.get(&item).is_some_and(|out| {
            out.changes.iter().any(|change| self.loses_by(*change))
                && (out.stray || self.position_of(item).is_some())
        })
    }

    /// Whether the item is a stray, not loaded, with a command out that is `of` a kind.
    fn strays_by(&self, item: ItemId, of: impl Fn(Change) -> bool) -> bool {
        self.commands
            .get(&item)
            .is_some_and(|out| out.stray && out.changes.iter().any(|change| of(*change)))
            && self.position_of(item).is_none()
    }

    /// The tile the grid will hold for the item at `position` once its last viewer is
    /// dropped; for a departed one the tile that takes its place, or the last. `None`
    /// until the counts are known, and when no item will be left.
    pub(super) fn tile_after(&self, position: u64) -> Option<u64> {
        let last = self.library_total()?.checked_sub(1)?;
        Some(self.state.children_count? + self.library_offset(position).min(last))
    }

    /// A command on `item` was taken, and is not sent yet.
    pub(super) fn command_taken(&mut self, item: ItemId, change: Change) {
        let held = self.departed_at(item).is_some() || self.position_in(item, |_| true).is_some();
        let stray = held && self.departed_at(item).is_none() && self.position_of(item).is_none();
        if !held {
            self.accounted.remove(&item);
        }
        let out = self.commands.entry(item).or_default();
        out.changes.push(change);
        out.stray |= stray;
    }

    /// A command on `item` was answered.
    pub(super) fn command_answered(
        &mut self,
        item: ItemId,
        change: Change,
        result: &Result<(), StateError>,
    ) {
        self.held.clear();
        let (mut left_alone, mut stray) = (false, false);
        if let Some(out) = self.commands.get_mut(&item) {
            left_alone = std::mem::take(&mut out.left_alone);
            stray = out.stray;
            if let Some(at) = out.changes.iter().position(|taken| *taken == change) {
                out.changes.remove(at);
            }
            if out.changes.is_empty() {
                self.commands.remove(&item);
            }
        }
        let (loses, gains) = (self.loses_by(change), self.gains_by(change));
        let well = result.is_ok();
        let watched = !self.viewers.is_empty();
        let position = self.position_of(item);
        let departed = self.departed_at(item);
        if well && loses {
            // One that departed has left the grid's count already.
            let counted = position.is_some() && departed.is_none();
            self.leave_selection(item, position.or(departed), counted);
        }
        if well {
            // One left alone was this command's, or an earlier one's, whose place this takes.
            if !left_alone && (stray || position.is_some() || departed.is_some()) {
                *self.accounted.entry(item).or_default() += 1;
            }
        } else if matches!(result, Err(StateError::NoAnswer { .. })) {
            self.accounted.remove(&item);
        }
        if let Some(at) = departed
            && let Some(departed) = self.departed.get_mut(&at)
        {
            departed.uncertain =
                matches!(result, Err(StateError::NoAnswer { .. })) || (departed.uncertain && !well);
        }
        if well && self.search_out {
            // The search's first read may be from before the change.
            self.after_install.reload = true;
        }
        if well && let Some(at) = departed {
            let departed = self.departed.get_mut(&at).expect("it departed");
            departed.state = departed.state.after(change);
            if self.items.learned
                && matches!(
                    change,
                    Change::Restore | Change::ReturnToInbox | Change::MarkNotSensitive
                )
            {
                // The generation's first read was not taken with this command out: it has
                // not counted what the command brings back.
                departed.carried = false;
            }
            let (state, found) = (departed.state, departed.found);
            let page = (at / PAGE) as u32;
            if found {
                self.meet(&[item]);
            } else if self.comes_back(state) {
                self.departed.remove(&at);
                self.count_departure();
                // Read again, to find an item that did not come back, or not where it was.
                // A page not read in this generation yet is read anyway.
                self.named.insert(item);
                if self.items.fresh(page) {
                    self.ask_refresh([page]);
                }
            }
        } else if let Some(at) = position
            && loses
            && (well || (!watched && *result == Err(StateError::Gone)))
        {
            if watched {
                let departed = Departed {
                    item,
                    tile: self.items.get(at).cloned().unwrap_or(Tile::Waiting),
                    state: ItemState {
                        trashed: self.holds() == Holds::Trash,
                        ..ItemState::default()
                    }
                    .after(change),
                    uncertain: false,
                    found: false,
                    carried: false,
                };
                self.departed.insert(at, departed);
                self.count_departure();
            } else {
                self.apply(Reaction::ReloadNow, None);
            }
        } else if well && position.is_none() && (self.learning() || (stray && (loses || gains))) {
            // This generation's reads may be from before the change. The reload waits
            // for the first of them.
            self.reload_pending = true;
        } else if left_alone && !(position.is_none() && (well || self.take_accounted(item))) {
            if watched {
                self.meet(&[item]);
            } else {
                self.apply(Reaction::ReloadNow, None);
            }
        }
    }

    /// A change over a selection was answered. With no viewer open the grid reloads, as at
    /// the answer to one item's command, if it holds an item the change takes out, or cannot
    /// tell. Under one the change is met at its notice as another device's, and the grid
    /// catches up once the viewer is closed. A change of too many items to name has a notice
    /// that names none: the departed it may have brought back are looked for at the answer.
    pub(super) fn selection_answered(
        &mut self,
        change: Change,
        result: &Result<SelectionChanged, StateError>,
    ) {
        self.held.clear();
        let Ok(changed) = result else {
            return;
        };
        if changed.count == 0 {
            return;
        }
        if self.search_out {
            // The search's first read may be from before the change.
            self.after_install.reload = true;
        }
        let named = |item: &ItemId| changed.names(item);
        if !self.viewers.is_empty() {
            self.catch_up = true;
            for departed in self.departed.values_mut() {
                // With no list only its page tells whether it was one of them.
                departed.found |= changed.items.is_none();
                if named(&departed.item) {
                    departed.state = departed.state.after(change);
                }
            }
            if changed.items.is_none() && self.gains_by(change) {
                let departed = self.departed.values().map(|departed| departed.item);
                self.meet(&departed.collect::<Vec<ItemId>>());
            }
            return;
        }
        self.read_again_if(changed, self.loses_by(change));
    }

    /// Reads the grid again at the answer of a change over a selection, where no viewer is
    /// open: when it may hold an item of those changed and `shows` says that would show, or
    /// its first reads may be from before the change.
    fn read_again_if(&mut self, changed: &SelectionChanged, shows: bool) {
        let held = || {
            let tiles = self.items.pages.values().flat_map(|loaded| &loaded.tiles);
            let mut items = tiles.filter_map(super::selection::item_of);
            items.any(|(item, _)| changed.names(&item))
        };
        if changed.items.is_none() || (shows && held()) {
            self.apply(Reaction::ReloadNow, None);
        } else if self.learning() {
            // As at one item's.
            self.reload_pending = true;
        }
    }

    /// An edit or a filing over a selection was answered: `done` is what it changed, `None`
    /// where it failed. Which of the items that takes out of the grid only the library can
    /// tell, so the grid is read again, under an open viewer once that is closed, and none
    /// leaves the selection. The grid of a collection a filing names is read again though it
    /// holds none of the items: it may gain them.
    pub(super) fn selection_edited(&mut self, done: Option<&SelectionChanged>) {
        // An order changed by hand changes nothing a summary tells.
        if !done.is_some_and(SelectionChanged::is_of_order) {
            self.summary_edited();
        }
        let Some(changed) = done.filter(|changed| changed.count > 0) else {
            return;
        };
        if self.search_out {
            self.after_install.reload = true;
        }
        if !self.viewers.is_empty() {
            self.catch_up = true;
        } else if self.shows_collection_of(changed) {
            self.apply(Reaction::ReloadNow, None);
        } else {
            self.read_again_if(changed, true);
        }
    }

    /// Whether the grid shows the items of a collection `changed` names, or a search of
    /// them alone.
    fn shows_collection_of(&self, changed: &SelectionChanged) -> bool {
        let Place::Collection { id } = self.place() else {
            return false;
        };
        changed.collections.contains(&id) && self.reading.as_ref().is_none_or(|read| read.scoped)
    }

    /// A `purge` job ended, whose last batch may have been of items this device does not
    /// see: the Trash is read again, under a viewer once that is closed.
    pub(super) fn purge_ended(&mut self) {
        if self.place() != Place::Trash {
            return;
        }
        if self.viewers.is_empty() {
            self.apply(Reaction::ReloadNow, None);
        } else {
            self.catch_up = true;
        }
    }

    /// Counts a departure or a return: the reads out were asked for at other offsets, and
    /// what the viewers say of the grid afterwards changes. It may tell what was unclear
    /// or put off.
    fn count_departure(&mut self) {
        self.departures += 1;
        self.nudge = true;
        let unclear = std::mem::take(&mut self.unclear);
        for page in unclear.into_iter().chain(std::mem::take(&mut self.put_off)) {
            if self.items.pages.contains_key(&page) {
                self.ask_refresh([page]);
            }
        }
        for page in &self.misread {
            if let Some(loaded) = self.items.pages.get_mut(page) {
                loaded.fresh = false;
            }
        }
    }

    /// Under an open viewer, has the pages of the loaded `items`, which a change named,
    /// read again to find those that left or came back; of any other the place may have
    /// changed.
    fn meet(&mut self, items: &[ItemId]) {
        for item in items {
            match self.departed_at(*item).or_else(|| self.position_of(*item)) {
                Some(at) => {
                    self.named.insert(*item);
                    self.ask_refresh([(at / PAGE) as u32]);
                }
                None => self.state.may_have_changed = true,
            }
        }
    }

    /// The pages still to be read again, but those that failed, which wait for a retry.
    pub(super) fn to_reread(&self) -> impl Iterator<Item = u32> {
        let pages = self.refresh.iter().chain(&self.refresh_again).copied();
        pages.filter(|page| !self.items.failed.contains_key(page))
    }

    /// The page to read again now under an open viewer: one at a time, the lowest first,
    /// so that each is asked for at an offset that counts what was found before it.
    pub(super) fn next_reread(&self) -> Option<u32> {
        if (self.refresh.iter()).any(|page| self.items.in_flight.contains(page)) {
            return None;
        }
        let lowest = self.to_reread().min()?;
        let free = !self.items.in_flight.contains(&lowest) && !self.held.contains(&lowest);
        free.then_some(lowest)
    }

    /// Takes a range of the run read under an open viewer, `page` laid at its place, after
    /// the first read of the generation. Of a page held, the items it lacks have left when
    /// each was named by a change, the others are there in their order from its first on,
    /// and the total is lower by as many or more. An answer that is neither so nor as the
    /// page held was read too early, or tells of an item that moved or was not loaded: the
    /// page stays, and the place may have changed. Nothing is judged by an answer that a
    /// page still to be read again may explain: one lower, whose items left may have moved
    /// this page's, or any while it does not say what is expected.
    pub(super) fn range_answered(&mut self, page: u32, answer: Answer) {
        let expected = self.library_total();
        let as_expected = expected == Some(answer.total);
        let held = (self.items.pages.get(&page))
            .filter(|held| held.placed && (held.fresh || !self.misread.contains(&page)));
        let fresh = held.is_some_and(|held| held.fresh);
        if held.is_some() && self.to_reread().any(|other| other < page) {
            self.refresh.insert(page);
            return;
        }
        // Whether it says what is expected, and of a page held what that has.
        let settled = as_expected
            && held
                .filter(|held| held.fresh)
                .is_none_or(|held| same_tiles(&held.tiles, &self.lay(page, answer.tiles.clone())));
        let gone = held.and_then(|held| self.gone_from(page, held, &answer));
        let mut changed = false;
        match gone {
            Some(gone) if gone.iter().all(|(_, item, _)| self.named.contains(item)) => {
                for (at, item, tile) in gone {
                    let departed = Departed {
                        item,
                        tile,
                        state: ItemState::default(),
                        uncertain: false,
                        found: true,
                        carried: false,
                    };
                    self.departed.insert(at, departed);
                }
                self.count_departure();
                let tiles = self.lay(page, answer.tiles);
                changed |= self.store(ListKind::Items, page, tiles);
            }
            // Once the place may have changed there is nothing to wait for.
            _ if !settled
                && self.to_reread().next().is_some()
                && !(held.is_some() && self.state.may_have_changed) =>
            {
                self.put_off.insert(page);
                return;
            }
            // The notice of it is still to come.
            Some(_) => {
                self.unclear(page);
                return;
            }
            None if fresh && !settled => {
                self.unclear(page);
                return;
            }
            None if fresh => {
                let tiles = self.lay(page, answer.tiles);
                changed |= self.store(ListKind::Items, page, tiles);
            }
            None => {
                if !as_expected {
                    // The place changed under the snapshot: what is on screen stays.
                    self.state.may_have_changed = true;
                }
                self.note_read(page, as_expected);
                let tiles = self.lay(page, answer.tiles);
                if tiles.is_empty() {
                    let detail = "the page had no tiles".to_owned();
                    let failure = GridFailure::Failed { detail };
                    self.items.failed.insert(page, failure);
                    self.nudge = true;
                } else {
                    changed |= self.store(ListKind::Items, page, tiles);
                }
            }
        }
        if !self.refresh.contains(&page) {
            // What named them is in what is held now.
            let named = std::mem::take(&mut self.named);
            let elsewhere = |item: &ItemId| {
                let at = self.departed_at(*item).or_else(|| self.position_of(*item));
                at.is_some_and(|at| (at / PAGE) as u32 != page)
            };
            self.named = named.into_iter().filter(elsewhere).collect();
        }
        changed |= self.evict();
        if changed {
            self.state.tiles_version += 1;
        }
    }

    /// Notes of a page to be stored whether its tiles may be off their places: its total was
    /// not the expected, or a command out, or the return of an item whose page is to be
    /// read again, could hide that.
    pub(super) fn note_read(&mut self, page: u32, as_expected: bool) {
        if as_expected && !self.return_awaited() && self.commands_out() == (false, false) {
            self.misread.remove(&page);
        } else {
            self.misread.insert(page);
        }
    }

    /// The items of the page `held` that `answer` lacks, with their positions and tiles,
    /// if they can have left: the others are there in their order, followed only by items
    /// not held, and the total is lower than the expected by as many or more. `None` if
    /// they cannot, or none is lacking.
    fn gone_from(
        &self,
        page: u32,
        held: &Loaded,
        answer: &Answer,
    ) -> Option<Vec<(u64, ItemId, Tile)>> {
        fn id(tile: &Tile) -> Option<&str> {
            match tile {
                Tile::Item { item } => Some(&item.id),
                _ => None,
            }
        }
        let answered: Vec<&str> = answer.tiles.iter().filter_map(id).collect();
        let there: HashSet<&str> = answered.iter().copied().collect();
        let (mut gone, mut left) = (Vec::new(), Vec::new());
        for (at, tile) in (u64::from(page) * PAGE..).zip(&held.tiles) {
            let Some(id) = id(tile).filter(|_| !self.departed.contains_key(&at)) else {
                continue;
            };
            if there.contains(id) {
                left.push(id);
            } else {
                gone.push((at, id.parse().ok()?, tile.clone()));
            }
        }
        let fits = answered.starts_with(&left)
            && (self.library_total())
                .is_some_and(|expected| answer.total + gone.len() as u64 <= expected);
        (fits && !gone.is_empty()).then_some(gone)
    }

    /// Leaves the page `page` as it is held, for an answer that could not be told apart.
    fn unclear(&mut self, page: u32) {
        self.state.may_have_changed = true;
        self.unclear.insert(page);
        if let Some(held) = self.items.pages.get_mut(&page) {
            held.fresh = true;
        }
    }

    /// Does what a notice of changed items asks, `mine` being this grid's device. Under
    /// an open viewer it has the pages of the loaded items it names read again. This
    /// device's own is left alone for the items its commands took out, once for each command
    /// and unless what became of one is uncertain, for those that a command out would take
    /// out and for those of a page not read again yet with a command out, whose answer
    /// accounts for them, and, once, for one not loaded whose command was accounted for: its
    /// notice comes after a reload that read what it says.
    pub(super) fn items_changed(
        &mut self,
        items: &[ItemId],
        places: &[ApiPlace],
        device: Option<i64>,
        mine: i64,
    ) {
        self.note_during_search(places, device, mine);
        // A search is touched by what touches All.
        let place = if self.reading.is_some() {
            Place::All
        } else {
            self.place()
        };
        let holding = self.pages_holding(items);
        let reaction = react(place, places, device, mine, holding.is_some());
        let reloads = reaction == Reaction::ReloadNow && self.viewers.is_empty();
        if reaction != Reaction::Ignore && !reloads {
            self.recount_children();
            if !self.has_items {
                return;
            }
        }
        if reaction == Reaction::Ignore || self.viewers.is_empty() {
            if reaction == Reaction::ReloadNow {
                for item in items {
                    self.take_accounted(*item);
                }
            }
            self.apply(reaction, holding);
            return;
        }
        if items.is_empty() {
            self.state.may_have_changed = true;
        }
        if reaction != Reaction::ReloadNow {
            self.meet(items);
            return;
        }
        let mut left = Vec::new();
        for item in items {
            let departed = self.departed_at(*item);
            let unread = self.fresh_position_of(*item).is_none();
            let awaited = departed.is_some()
                || self.leaving(*item)
                || self.strays_by(*item, |_| true)
                || (unread && self.position_of(*item).is_some());
            if awaited && let Some(out) = self.commands.get_mut(item) {
                out.left_alone = true;
                continue;
            }
            let late = self.take_accounted(*item);
            if let Some(departed) = departed.and_then(|at| self.departed.get_mut(&at)) {
                if std::mem::take(&mut departed.uncertain) || departed.found || !late {
                    left.push(*item);
                }
            } else if self.position_of(*item).is_some() || !late {
                left.push(*item);
            }
        }
        self.meet(&left);
    }

    /// Takes a notice of the item for that of one command accounted for, if any is left.
    fn take_accounted(&mut self, item: ItemId) -> bool {
        let Some(left) = self.accounted.get_mut(&item) else {
            return false;
        };
        *left -= 1;
        if *left == 0 {
            self.accounted.remove(&item);
        }
        true
    }

    /// Counts a viewer out and forgets the tile it wanted. After the last, the departed
    /// are taken out, positions and count becoming the library's, and the grid reloads; so
    /// it does for a change it was to catch up with.
    pub(super) fn close_viewer(&mut self, viewer: u64) {
        self.viewers.remove(&viewer);
        self.viewing.remove(&viewer);
        if !self.viewers.is_empty() {
            return;
        }
        self.named.clear();
        self.unclear.clear();
        self.put_off.clear();
        let catch_up = std::mem::take(&mut self.catch_up);
        if self.departed.is_empty() {
            self.put_back(true);
            if catch_up {
                self.apply(Reaction::ReloadNow, None);
            }
            return;
        }
        self.mark_strays(|_| true);
        let gone: Vec<u64> = self.departed.keys().copied().collect();
        self.items.pages = closed_up(std::mem::take(&mut self.items.pages), &gone);
        self.forget_in_before(&self.departed.values().map(|left| left.item).collect());
        self.items.total = self.library_total();
        self.close_up_selection();
        self.departed.clear();
        self.departures += 1;
        self.state.tiles_version += 1;
        self.put_back(true);
        self.apply(Reaction::ReloadNow, None);
    }

    /// Marks the items departed, or held on a page that is `of` a kind, that have a command
    /// out, before a generation that may count them or not.
    fn mark_strays(&mut self, of: impl Fn(u32) -> bool) {
        let held: Vec<ItemId> = (self.commands.keys().copied())
            .filter(|item| {
                let at = self.departed_at(*item);
                let at = at.or_else(|| self.position_in(*item, |_| true));
                at.is_some_and(|at| of((at / PAGE) as u32))
            })
            .collect();
        for item in held {
            if let Some(out) = self.commands.get_mut(&item) {
                out.stray = true;
            }
        }
    }

    /// Before a new generation, while the pages are still the last one's. In the
    /// `same_order` under an open viewer the run is kept, with the departed at their
    /// positions, but for those that its reads will have again; else nothing has departed
    /// from it. Its reads come after every notice so far. The commands stay out.
    pub(super) fn keep_or_forget_departed(&mut self, same_order: bool) {
        if same_order && !self.viewers.is_empty() {
            // Pages off their places are not of the run that is kept.
            let misread = std::mem::take(&mut self.misread);
            self.mark_strays(|page| misread.contains(&page));
            for (page, loaded) in &mut self.items.pages {
                loaded.placed &= !misread.contains(page);
            }
            let (holds, sees) = (self.holds(), self.sees_sensitive);
            self.departed.retain(|_, departed| {
                departed.carried = true;
                departed.found || !departed.state.belongs(holds, sees)
            });
        } else {
            self.mark_strays(|_| true);
            self.departed.clear();
            for loaded in self.items.pages.values_mut() {
                loaded.placed = false;
            }
        }
        self.held.clear();
        self.named.clear();
        self.unclear.clear();
        self.misread.clear();
        self.put_off.clear();
        for out in self.commands.values_mut() {
            out.left_alone = false;
        }
    }

    /// The pages holding an item with a command out, or one named and not read again yet:
    /// where it was must be known when the answer comes.
    pub(super) fn pages_awaited(&self) -> impl Iterator<Item = u32> {
        self.commands
            .keys()
            .chain(&self.named)
            .filter_map(|item| self.position_of(*item))
            .map(|position| (position / PAGE) as u32)
    }
}

#[cfg(test)]
mod tests;
