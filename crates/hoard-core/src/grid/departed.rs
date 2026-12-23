//! The items this device took out of a grid while a viewer goes through it
//! (docs/design/core.md, "An item's state", "A grid under an open viewer").
//!
//! The *run* is the grid's items as the viewer goes through them, by position: a departed
//! item keeps its position in it, and the count stays. The *library's offset* of a run
//! position is that position less the departed before it, which is where the library, that
//! holds the departed no more, has the item.

use std::collections::BTreeMap;

use hoard_api::{ItemId, Place as ApiPlace, SearchScope};

use super::data::{Data, Loaded, PAGE, Reaction, react};
use super::records::Tile;
use crate::shell::Place;
use crate::states::{Change, StateError};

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
    /// Whether `change` takes an item out.
    fn loses_by(self, change: Change) -> bool {
        match self {
            Holds::NotTrashed => change == Change::MoveToTrash,
            Holds::Inbox => matches!(change, Change::MoveToTrash | Change::MarkTriaged),
            Holds::Trash => matches!(change, Change::Restore | Change::DeleteForGood),
        }
    }
}

/// What this device's commands made of a departed item.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
struct ItemState {
    trashed: bool,
    triaged: bool,
    deleted: bool,
}

impl ItemState {
    fn after(mut self, change: Change) -> ItemState {
        match change {
            Change::MoveToTrash => self.trashed = true,
            Change::Restore => self.trashed = false,
            Change::MarkTriaged => self.triaged = true,
            Change::ReturnToInbox => self.triaged = false,
            Change::DeleteForGood => self.deleted = true,
        }
        self
    }

    /// Whether the item is back where it was in a grid of `holds`. Never in the Trash's:
    /// an item trashed again is newer than the grid's snapshot.
    fn belongs(self, holds: Holds) -> bool {
        !self.deleted
            && match holds {
                Holds::NotTrashed => !self.trashed,
                Holds::Inbox => !self.trashed && !self.triaged,
                Holds::Trash => false,
            }
    }
}

/// An item that left the library's list and keeps its place in the run.
#[derive(Debug)]
pub(super) struct Departed {
    item: ItemId,
    tile: Tile,
    state: ItemState,
}

/// This device's commands on one item, not yet answered.
#[derive(Debug, Default)]
pub(super) struct Out {
    changes: Vec<Change>,
    /// A notice of the item was left alone, for the answer to account for.
    left_alone: bool,
}

impl Data {
    fn holds(&self) -> Holds {
        match (&self.reading, self.place()) {
            (Some(read), _) if read.scope == SearchScope::Inbox => Holds::Inbox,
            (Some(_), _) => Holds::NotTrashed,
            (None, Place::Inbox) => Holds::Inbox,
            (None, Place::Trash) => Holds::Trash,
            _ => Holds::NotTrashed,
        }
    }

    /// The position in the run of an item loaded in this generation.
    pub(super) fn position_of(&self, item: ItemId) -> Option<u64> {
        let id = item.to_string();
        self.items.pages.iter().find_map(|(page, loaded)| {
            let at = loaded
                .tiles
                .iter()
                .position(|tile| matches!(tile, Tile::Item { item } if item.id == id));
            at.filter(|_| loaded.fresh)
                .map(|at| u64::from(*page) * PAGE + at as u64)
        })
    }

    fn departed_at(&self, item: ItemId) -> Option<u64> {
        self.departed
            .iter()
            .find_map(|(position, departed)| (departed.item == item).then_some(*position))
    }

    /// The library's offset of the run's `position`.
    fn library_offset(&self, position: u64) -> u64 {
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

    /// Whether an answer of `total` items may hold a change of this device's that is not
    /// answered yet, so that its items would be laid off their places: the total is not
    /// the one expected while a command is out that takes an item out or brings one back,
    /// or both kinds are out, whose changes can hide each other in the total.
    pub(super) fn in_doubt(&self, total: u64) -> bool {
        let holds = self.holds();
        let (mut leaving, mut returning) = (false, false);
        for (item, out) in &self.commands {
            if let Some(at) = self.departed_at(*item) {
                let mut state = self.departed[&at].state;
                returning |= out.changes.iter().any(|change| {
                    state = state.after(*change);
                    state.belongs(holds)
                });
            } else {
                leaving |= self.leaving(*item);
            }
        }
        if self.library_total() == Some(total) {
            leaving && returning
        } else {
            leaving || returning
        }
    }

    /// Whether the item is loaded and a command out would take it out.
    fn leaving(&self, item: ItemId) -> bool {
        let holds = self.holds();
        self.commands
            .get(&item)
            .is_some_and(|out| out.changes.iter().any(|change| holds.loses_by(*change)))
            && self.position_of(item).is_some()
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
        self.commands.entry(item).or_default().changes.push(change);
    }

    /// A command on `item` was answered.
    pub(super) fn command_answered(
        &mut self,
        item: ItemId,
        change: Change,
        result: &Result<(), StateError>,
    ) {
        self.held.clear();
        let mut left_alone = false;
        if let Some(out) = self.commands.get_mut(&item) {
            left_alone = std::mem::take(&mut out.left_alone);
            if let Some(at) = out.changes.iter().position(|taken| *taken == change) {
                out.changes.remove(at);
            }
            if out.changes.is_empty() {
                self.commands.remove(&item);
            }
        }
        let holds = self.holds();
        let well = result.is_ok();
        let watched = !self.viewers.is_empty();
        let position = self.position_of(item);
        if well && self.search_out {
            // The search's first read may be from before the change.
            self.after_install.reload = true;
        }
        if well && let Some(at) = self.departed_at(item) {
            let departed = self.departed.get_mut(&at).expect("it departed");
            departed.state = departed.state.after(change);
            if departed.state.belongs(holds) {
                self.departed.remove(&at);
                self.count_departure();
                // Read again, to find an item that did not come back where it was.
                let page = (at / PAGE) as u32;
                if self.items.pages.contains_key(&page) {
                    self.ask_refresh([page]);
                }
            }
        } else if let Some(at) = position
            && holds.loses_by(change)
            && (well || (!watched && *result == Err(StateError::Gone)))
        {
            if watched {
                let departed = Departed {
                    item,
                    tile: self.items.get(at).cloned().unwrap_or(Tile::Waiting),
                    state: ItemState::default().after(change),
                };
                self.departed.insert(at, departed);
                self.count_departure();
            } else {
                self.apply(Reaction::ReloadNow, None);
            }
        } else if well && position.is_none() && self.learning() {
            // The first reads may be from before the change.
            self.reload_pending = true;
        } else if left_alone {
            let holding = self.pages_holding(&[item]);
            self.apply(Reaction::ReloadNow, holding);
        }
    }

    /// Counts a departure or a return: the reads out were asked for at other offsets, and
    /// what the viewers say of the grid afterwards changes.
    fn count_departure(&mut self) {
        self.departures += 1;
        self.nudge = true;
    }

    /// Does what a notice of changed items asks, `mine` being this grid's device. Under
    /// an open viewer this device's own is left alone for the items that departed, and
    /// for those that a command out would take out, whose answer accounts for them.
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
        if reaction != Reaction::ReloadNow || self.viewers.is_empty() {
            self.apply(reaction, holding);
            return;
        }
        let mut left = Vec::new();
        for item in items {
            if self.departed_at(*item).is_none() && !self.leaving(*item) {
                left.push(*item);
            } else if let Some(out) = self.commands.get_mut(item) {
                out.left_alone = true;
            }
        }
        if !left.is_empty() || items.is_empty() {
            let holding = self.pages_holding(&left);
            self.apply(reaction, holding);
        }
    }

    /// Counts a viewer out and forgets the tile it wanted. After the last, the departed
    /// are taken out, positions and count becoming the library's, and the grid reloads.
    pub(super) fn close_viewer(&mut self, viewer: u64) {
        self.viewers.remove(&viewer);
        self.viewing.remove(&viewer);
        if !self.viewers.is_empty() || self.departed.is_empty() {
            return;
        }
        let mut pages: BTreeMap<u32, Loaded> = BTreeMap::new();
        for (page, loaded) in std::mem::take(&mut self.items.pages) {
            for (at, tile) in loaded.tiles.into_iter().enumerate() {
                let position = u64::from(page) * PAGE + at as u64;
                if self.departed.contains_key(&position) {
                    continue;
                }
                let offset = self.library_offset(position);
                let moved = pages
                    .entry((offset / PAGE) as u32)
                    .or_insert_with(|| Loaded {
                        tiles: Vec::new(),
                        fresh: false,
                    });
                moved.tiles.resize((offset % PAGE) as usize, Tile::Waiting);
                moved.tiles.push(tile);
            }
        }
        self.items.pages = pages;
        self.items.total = self.library_total();
        self.departed.clear();
        self.departures += 1;
        self.state.tiles_version += 1;
        self.apply(Reaction::ReloadNow, None);
    }

    /// A new generation: nothing has departed from it, and its reads come after every
    /// notice so far. The commands stay out.
    pub(super) fn forget_departed(&mut self) {
        self.departed.clear();
        self.held.clear();
        for out in self.commands.values_mut() {
            out.left_alone = false;
        }
    }

    /// The pages holding an item with a command out: where it was must be known when the
    /// answer comes.
    pub(super) fn pages_with_commands(&self) -> impl Iterator<Item = u32> {
        self.commands
            .keys()
            .filter_map(|item| self.position_of(*item))
            .map(|position| (position / PAGE) as u32)
    }
}

#[cfg(test)]
mod tests;
