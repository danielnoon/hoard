//! Items of a regular collection's grid put in another order by hand: the loaded tiles move
//! at the call, and the grid reads no items until the library has answered
//! (docs/design/core.md, "Collections", "An order changed by hand").

use std::collections::{BTreeMap, HashSet};

use hoard_api::ItemId;

use super::data::{Data, ListKind, Loaded, PAGE};
use super::departed::closed_up;
use super::records::{GridOrder, Step, Tile};
use super::selection::{AskedOf, item_of};
use crate::shell::{FilingError, Place};

/// Positions of a list to be moved, side by side, before what is at another.
#[derive(Debug, Clone, Copy)]
pub(super) struct Moving<'a> {
    /// In order.
    moved: &'a [u64],
    /// Where the first of them ends.
    start: u64,
}

impl<'a> Moving<'a> {
    /// `target` is a position of the list as it is, or its count for the end; among
    /// `moved`, it means the first after it that is not.
    pub(super) fn new(moved: &'a [u64], target: u64) -> Moving<'a> {
        let before = moved.partition_point(|at| *at < target) as u64;
        Moving {
            moved,
            start: target - before,
        }
    }

    /// Whether everything stays where it is.
    fn is_still(&self) -> bool {
        (self.start..).zip(self.moved).all(|(to, at)| to == *at)
    }

    /// Where what is at `at` ends.
    fn end_of(&self, at: u64) -> u64 {
        match self.moved.binary_search(&at) {
            Ok(nth) => self.start + nth as u64,
            Err(before) => {
                let left = at - before as u64;
                if left < self.start {
                    left
                } else {
                    left + self.moved.len() as u64
                }
            }
        }
    }

    /// The pages of a list of `total`, made again from the loaded tiles alone. A page that
    /// is not known whole is to be read, and one with no tile known is not there.
    fn pages(&self, pages: &BTreeMap<u32, Loaded>, total: u64) -> BTreeMap<u32, Loaded> {
        let mut tiles: Vec<(u64, &Tile, &Loaded)> = Vec::new();
        for (page, loaded) in pages {
            let known = (u64::from(*page) * PAGE..).zip(&loaded.tiles);
            let known = known.filter(|(_, tile)| **tile != Tile::Waiting);
            tiles.extend(known.map(|(at, tile)| (self.end_of(at), tile, loaded)));
        }
        tiles.sort_unstable_by_key(|(at, ..)| *at);
        let mut made: BTreeMap<u32, Loaded> = BTreeMap::new();
        for (at, tile, from) in tiles {
            let page = made.entry((at / PAGE) as u32).or_insert(Loaded {
                tiles: Vec::new(),
                fresh: true,
                placed: true,
            });
            page.tiles.resize((at % PAGE) as usize, Tile::Waiting);
            page.tiles.push(tile.clone());
            page.fresh &= from.fresh;
            page.placed &= from.placed;
        }
        for (page, loaded) in &mut made {
            let whole = total.saturating_sub(u64::from(*page) * PAGE).min(PAGE);
            loaded.fresh &=
                loaded.tiles.len() as u64 == whole && !loaded.tiles.contains(&Tile::Waiting);
        }
        made
    }
}

/// The tiles as they were before the first of the reorders shown.
#[derive(Debug)]
struct Before {
    pages: BTreeMap<u32, Loaded>,
    asked_of: Option<AskedOf>,
}

/// The reorders of this grid that are not answered yet, and what is to be done once they are.
#[derive(Debug, Default)]
pub(super) struct Placing {
    /// How many are out.
    out: usize,
    /// No page of items is asked for, nor its answer taken, nor the grid read again, until
    /// the last is answered. A new generation ends this.
    waits: bool,
    /// Kept while tiles are shown moved, in the generation they were moved in; after the
    /// last answer only until an open viewer is closed.
    before: Option<Before>,
    /// The library answered one, well or not.
    answered: bool,
    /// One got no answer.
    lost: bool,
    /// The grid is to be read again whatever the library answered.
    reload: bool,
}

impl Placing {
    pub(super) fn waits(&self) -> bool {
        self.waits
    }

    /// A generation begins, which reads the tiles over.
    pub(super) fn overtaken(&mut self) {
        *self = Placing {
            out: self.out,
            lost: self.lost,
            ..Placing::default()
        };
    }

    /// The tiles kept to be put back.
    pub(super) fn kept_tiles(&mut self) -> impl Iterator<Item = &mut Tile> {
        let pages = (self.before.iter_mut()).flat_map(|before| before.pages.values_mut());
        pages.flat_map(|loaded| &mut loaded.tiles)
    }
}

/// How a reorder ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Ended {
    /// The library made it, or refused it.
    Answered,
    /// It may have been made.
    NoAnswer,
    /// Nothing was sent.
    NotSent,
    /// Its sending panicked, or it was never sent for that of one before it.
    Failed,
}

pub(super) fn refused(detail: &str) -> FilingError {
    FilingError::Refused {
        detail: detail.to_owned(),
    }
}

impl Data {
    /// The collection whose own order the grid shows, where its items can be put in another
    /// by hand.
    pub(super) fn placeable(&self) -> Result<i64, FilingError> {
        match self.place() {
            Place::Collection { id } if self.state.own_order && self.shows_own_order() => Ok(id),
            _ => Err(refused("not a regular collection's grid in its own order")),
        }
    }

    pub(super) fn shows_own_order(&self) -> bool {
        self.reading.is_none() && self.state.order == Some(GridOrder::Collection)
    }

    /// The item of the tile at `position`, and its position among the items.
    pub(super) fn item_at(&self, position: u64) -> Result<(u64, ItemId), FilingError> {
        let children = self.child_tiles().unwrap_or(0);
        let item = item_of(&self.tile_at(position)).map(|(id, _)| (position - children, id));
        item.ok_or_else(|| refused("no item is loaded at the position"))
    }

    /// The positions of the loaded items that `named` says are to be moved, in order.
    pub(super) fn loaded_of(&self, named: impl Fn(ItemId) -> bool) -> Vec<u64> {
        let all = 0..self.items.total.unwrap_or(0);
        let loaded = self.loaded_in(all).filter(|tile| named(tile.id));
        loaded.map(|tile| tile.at).collect()
    }

    /// Where the step takes the items at `moved`, in order, of which `all` says whether they
    /// are all there are; `None` where that is not known, or nowhere.
    pub(super) fn step_target(&self, moved: &[u64], all: bool, step: Step) -> Option<u64> {
        let (first, last) = (*moved.first()?, *moved.last()?);
        let total = self.items.total?;
        match step {
            Step::ToStart => Some(0),
            Step::ToEnd => Some(total),
            Step::Earlier if all => first.checked_sub(1),
            Step::Later if all => (last + 1 < total).then_some(last + 2),
            Step::Earlier | Step::Later => None,
        }
    }

    /// A reorder is taken, which moves the loaded items at `moved`, in order, to `target`;
    /// `None` where that is not known. Under an open viewer nothing moves.
    pub(super) fn reorder_taken(&mut self, moved: &[u64], target: Option<u64>) {
        self.placing.out += 1;
        if !self.viewers.is_empty() {
            return;
        }
        self.placing.waits = true;
        let Some(target) = target else {
            return;
        };
        let before = Before {
            pages: self.items.pages.clone(),
            asked_of: self.asked_of.clone(),
        };
        if self.show_moved(ListKind::Items, moved, target) {
            self.placing.before.get_or_insert(before);
            // What was asked for until now is of the order before.
            self.departures += 1;
            self.forget_positions();
        }
    }

    /// Moves the loaded tiles of a list. Returns whether any has another place.
    pub(super) fn show_moved(&mut self, kind: ListKind, moved: &[u64], target: u64) -> bool {
        let moving = Moving::new(moved, target);
        if moving.is_still() {
            return false;
        }
        let list = self.list_mut(kind);
        list.pages = moving.pages(&list.pages, list.total.unwrap_or(0));
        self.state.tiles_version += 1;
        true
    }

    /// A reorder ended, and the observers were told of what it changed. After the last one
    /// out the tiles are put back if the library answered none, and the grid is read again
    /// if it answered any and tiles moved, or a reload waits. The tiles go back first, so
    /// that a reload that fails leaves the order the library last gave. Under an open viewer
    /// both are done once that is closed.
    pub(super) fn reorder_ended(&mut self, end: Ended) {
        let placing = &mut self.placing;
        placing.out = placing.out.saturating_sub(1);
        placing.answered |= end == Ended::Answered;
        placing.lost |= matches!(end, Ended::NoAnswer | Ended::Failed);
        placing.reload |= end == Ended::Failed;
        if placing.out > 0 {
            return;
        }
        let placing = std::mem::take(placing);
        let moved = placing.answered && placing.before.is_some();
        let reload = moved || placing.reload || (placing.waits && self.reload_pending);
        if !moved {
            self.placing.before = placing.before;
            // The library may have made it.
            self.state.may_have_changed |= placing.lost && self.shows_own_order();
        }
        let watched = !self.viewers.is_empty();
        if !watched {
            self.put_back();
        }
        if reload && watched {
            self.catch_up = true;
            self.reload_pending = false;
        } else if reload {
            self.begin_generation_keeping_failure(true);
        }
    }

    /// Takes the items that departed under a viewer out of the tiles kept to be put back.
    /// These are given up where one was not loaded then: the places after it are not known.
    pub(super) fn forget_in_before(&mut self, gone: &HashSet<ItemId>) {
        let Some(mut before) = self.placing.before.take() else {
            return;
        };
        let mut at = Vec::new();
        for (page, loaded) in &before.pages {
            let tiles = (u64::from(*page) * PAGE..).zip(&loaded.tiles);
            let left =
                tiles.filter(|(_, tile)| item_of(tile).is_some_and(|(id, _)| gone.contains(&id)));
            at.extend(left.map(|(at, _)| at));
        }
        if at.len() == gone.len() {
            before.pages = closed_up(before.pages, &at);
            self.placing.before = Some(before);
        }
    }

    /// Puts the tiles back where they were before the reorders that got no answer, if none
    /// is out and any was shown.
    pub(super) fn put_back(&mut self) {
        if self.placing.out > 0 {
            return;
        }
        let Some(before) = self.placing.before.take() else {
            return;
        };
        self.items.pages = before.pages;
        // What was read since was laid among the tiles moved.
        self.departures += 1;
        self.forget_positions();
        self.asked_of = before.asked_of;
        self.state.tiles_version += 1;
    }
}

#[cfg(test)]
mod tests;
