//! The collections selected in a grid, in place of items: its folder tiles, held by their IDs
//! (docs/design/core.md, "Collections", "A selection of collections").
//!
//! A call over tiles that are not loaded is held as the positions it asked for, until their
//! pages are read, which the grid does while a selection of collections is held. Positions
//! here are those of the grid's children.

use std::collections::{HashMap, HashSet};
use std::ops::Range;

use hoard_api::SELECTION_IDS;

use super::{Runs, Selection, contains, joined, length, without};
use crate::grid::data::{Data, PAGE};
use crate::grid::records::{ChildKind, Run, Selecting, Tile};
use crate::shell::{Place, ShellCollectionKind};

const MOST: u64 = SELECTION_IDS as u64;

#[derive(Debug, Default)]
pub(in crate::grid) struct Collections {
    /// The selected, each with the position its tile was last seen at.
    named: HashMap<i64, u64>,
    /// The positions asked for whose tiles are not loaded: those to be selected, and those
    /// to be taken out. None is in both.
    adding: Runs,
    removing: Runs,
    /// No page of this generation's children is still to be read: those named are all in it.
    confirmed: bool,
}

impl Collections {
    pub(super) fn is_empty(&self) -> bool {
        self.named.is_empty() && !self.is_asking()
    }

    /// Whether positions asked for are still to be read.
    fn is_asking(&self) -> bool {
        !self.adding.is_empty() || !self.removing.is_empty()
    }

    /// Whether what is selected may still change by what is read of the children.
    pub(super) fn is_reading(&self) -> bool {
        self.is_asking() || (!self.named.is_empty() && !self.confirmed)
    }

    /// Those named that no position asked for decides.
    fn settled(&self) -> impl Iterator<Item = i64> {
        let asked = |at| contains(&self.adding, at) || contains(&self.removing, at);
        let settled = self.named.iter().filter(move |(_, at)| !asked(**at));
        settled.map(|(id, _)| *id)
    }

    pub(super) fn count(&self) -> u64 {
        self.settled().count() as u64 + length(&self.adding)
    }

    /// What is selected, as far as it is known.
    fn known(&self) -> (HashSet<i64>, Runs) {
        (self.settled().collect(), self.adding.clone())
    }

    /// Selects `tiles`, each a position with its collection where that is loaded, or takes
    /// them out. Selecting stops at the most a request can name.
    fn select(&mut self, tiles: &[(u64, Option<i64>)], selected: bool) {
        let mut room = MOST.saturating_sub(self.count());
        let counted: HashSet<u64> = (self.named.values().copied())
            .filter(|at| !contains(&self.removing, *at))
            .collect();
        let mut asked = Runs::new();
        for (at, id) in tiles {
            if !selected {
                match id {
                    Some(id) => drop(self.named.remove(id)),
                    None => asked.push(*at..*at + 1),
                }
                continue;
            }
            let held = match id {
                Some(id) => self.named.contains_key(id),
                None => contains(&self.adding, *at) || counted.contains(at),
            };
            if !held {
                if room == 0 {
                    break;
                }
                room -= 1;
            }
            match id {
                Some(id) => drop(self.named.insert(*id, *at)),
                None => asked.push(*at..*at + 1),
            }
        }
        let asked = joined(asked);
        for runs in [&mut self.adding, &mut self.removing] {
            *runs = without(runs, &asked);
        }
        let runs = if selected {
            &mut self.adding
        } else {
            &mut self.removing
        };
        runs.extend(asked);
        *runs = joined(std::mem::take(runs));
    }

    /// Takes what the tiles loaded, each a position with its collection, say of the
    /// positions asked for and of where the named are; `read` is the collections of this
    /// generation's. Returns whether that answered any.
    fn saw(&mut self, loaded: &[(u64, i64)], read: &HashSet<i64>) -> bool {
        let mut answered = Vec::new();
        for (at, id) in loaded {
            if contains(&self.adding, *at) {
                answered.push(*at..*at + 1);
                if (self.named.len() as u64) < MOST {
                    self.named.insert(*id, *at);
                }
            } else if contains(&self.removing, *at) {
                answered.push(*at..*at + 1);
                self.named.remove(id);
            }
            if let Some(held) = self.named.get_mut(id) {
                *held = *at;
            }
        }
        let answered = joined(answered);
        for runs in [&mut self.adding, &mut self.removing] {
            *runs = without(runs, &answered);
        }
        // With every one of the named read, no other tile is one to take out.
        if self.named.keys().all(|id| read.contains(id)) {
            self.removing.clear();
        }
        !answered.is_empty()
    }
}

impl Data {
    /// What the selection holds: one kind, whatever else was asked for and taken out again.
    pub(in crate::grid) fn selecting(&self) -> Selecting {
        let total = self.library_total().unwrap_or(0);
        match &self.selection {
            Some(selection) if selection.collections.count() > 0 => Selecting::Collections,
            Some(selection) if selection.count(total) > 0 => Selecting::Items,
            _ => Selecting::Nothing,
        }
    }

    /// Whether the grid's children can be selected: those of a place of collections, with no
    /// search.
    fn has_collections(&self) -> bool {
        let place = match self.place() {
            Place::Collections => true,
            Place::Collection { .. } => {
                self.state.collection_kind != Some(ShellCollectionKind::Smart)
            }
            _ => false,
        };
        place && self.state.search.is_none()
    }

    /// The collection of the folder tile at `position`, if it is loaded.
    fn collection_at(&self, position: u64) -> Option<i64> {
        self.children.get(position).and_then(collection_of)
    }

    /// Selects the folder tiles from `first` to `last`, or takes them out.
    pub(in crate::grid) fn select_children(&mut self, first: u64, last: u64, selected: bool) {
        if !self.has_collections() || self.selecting() == Selecting::Items {
            return;
        }
        self.begin_selecting();
        let (first, last) = (first.min(last), first.max(last));
        let end = last.saturating_add(1).min(self.children.total.unwrap_or(0));
        if first >= end {
            return;
        }
        let tiles = (first..end).map(|at| (at, self.collection_at(at)));
        let tiles: Vec<_> = tiles.collect();
        let pages = self.pages_unread();
        if (tiles.iter()).any(|(at, id)| id.is_none() || pages.contains(&((at / PAGE) as u32))) {
            // A page that could not be read is tried again.
            self.children.failed.clear();
        }
        let selection = self.selection.as_mut().expect("it was begun");
        let before = selection.collections.known();
        selection.collections.select(&tiles, selected);
        if selected {
            selection.drop_items();
        }
        if selection.collections.known() != before {
            selection.lost = false;
            self.selection_version += 1;
        }
    }

    /// Selects the folder tile if it is not selected, and takes it out if it is.
    pub(in crate::grid) fn toggle_child(&mut self, position: u64) {
        let selected = self.selected_children_in(position, 1).is_empty();
        self.select_children(position, position, selected);
    }

    /// Whether "select all" is of the collections among the children; `None` while it is not
    /// known whether there are any, and no items.
    pub(super) fn selects_all_collections(&self) -> Option<bool> {
        match self.selecting() {
            Selecting::Collections => return Some(true),
            Selecting::Items => return Some(false),
            Selecting::Nothing if !self.has_collections() => return Some(false),
            Selecting::Nothing => {}
        }
        let items = if self.has_items {
            self.library_total()
        } else {
            Some(0)
        };
        match (self.children.total, items) {
            (Some(0), _) | (_, Some(1..)) => Some(false),
            (Some(_), Some(0)) => Some(true),
            _ => None,
        }
    }

    /// The positions of the selected folder tiles among `count` from `first`.
    pub(in crate::grid) fn selected_children_in(&self, first: u64, count: u64) -> Vec<Run> {
        let Some((selection, total)) = self.selection.as_ref().zip(self.children.total) else {
            return Vec::new();
        };
        let collections = &selection.collections;
        if collections.is_empty() {
            return Vec::new();
        }
        let selected = |at: &u64| match self.collection_at(*at) {
            Some(id) => collections.named.contains_key(&id),
            None => contains(&collections.adding, *at),
        };
        let window = first..first.saturating_add(count).min(total);
        let runs = joined(window.filter(selected).map(|at| at..at + 1).collect());
        let run = |run: Range<u64>| Run {
            first: run.start,
            count: run.end - run.start,
        };
        runs.into_iter().map(run).collect()
    }

    /// The collections selected that are known, in the order of their tiles.
    pub(in crate::grid) fn selected_collections(&self) -> Vec<i64> {
        let Some(Selection { collections, .. }) = &self.selection else {
            return Vec::new();
        };
        let named = collections.named.iter();
        let mut named: Vec<(u64, i64)> = named
            .filter(|(_, at)| !contains(&collections.removing, **at))
            .map(|(id, at)| (*at, *id))
            .collect();
        named.sort_unstable();
        named.into_iter().map(|(_, id)| id).collect()
    }

    pub(in crate::grid) fn is_asking_for_collections(&self) -> bool {
        (self.selection.as_ref()).is_some_and(|selection| selection.collections.is_asking())
    }

    /// The pages of children to read for the selection: every one not read in this
    /// generation, while it holds collections or may come to.
    pub(in crate::grid) fn pages_of_selection(&self) -> Vec<u32> {
        if (self.selection.as_ref()).is_none_or(|s| s.collections.is_empty()) {
            return Vec::new();
        }
        self.pages_unread()
    }

    /// The pages of children not read in this generation.
    fn pages_unread(&self) -> Vec<u32> {
        let total = self.children.total.unwrap_or(0);
        let read = |page: &u32| (self.children.pages.get(page)).is_some_and(|page| page.placed);
        (0..total.div_ceil(PAGE) as u32)
            .filter(|page| !read(page))
            .collect()
    }

    /// The positions asked for and not read yet name other tiles now, or none: they are given
    /// up.
    pub(in crate::grid) fn give_up_children(&mut self) {
        if let Some(selection) = &mut self.selection
            && selection.collections.is_asking()
        {
            selection.collections.adding.clear();
            selection.collections.removing.clear();
            selection.lost = true;
            self.selection_version += 1;
        }
    }

    /// Where each selected collection's tile was last seen.
    pub(in crate::grid) fn places_of_selected(&self) -> HashMap<i64, u64> {
        let selection = self.selection.as_ref();
        selection.map_or_else(HashMap::new, |s| s.collections.named.clone())
    }

    /// The children were moved, or put back: `to` says where the tile of a collection that
    /// was last seen at a position is now.
    pub(in crate::grid) fn children_moved(&mut self, to: impl Fn(i64, u64) -> u64) {
        self.give_up_children();
        if let Some(selection) = &mut self.selection {
            for (id, at) in &mut selection.collections.named {
                *at = to(*id, *at);
            }
        }
    }

    /// Follows what was read of the children. Called after every change of the data.
    pub(in crate::grid) fn follow_collections(&mut self) {
        let asked = match &self.selection {
            Some(Selection { collections, .. }) if !collections.is_empty() => {
                joined([&collections.adding[..], &collections.removing[..]].concat())
            }
            _ => return,
        };
        let children = &self.children;
        let failed = children.failed.keys().any(|page| {
            let first = u64::from(*page) * PAGE;
            length(&without(
                &asked,
                std::slice::from_ref(&(first..first + PAGE)),
            )) < length(&asked)
        });
        if self.failure.is_some() || self.children.shifted || failed {
            self.give_up_children();
        }
        let tiles_of = |placed: bool| {
            let pages = self.children.pages.iter();
            pages
                .filter(move |(_, loaded)| loaded.placed == placed)
                .flat_map(|(page, loaded)| (u64::from(*page) * PAGE..).zip(&loaded.tiles))
                .filter_map(|(at, tile)| Some((at, collection_of(tile)?)))
        };
        // Those of this generation last: one may show at its place of before too.
        let loaded: Vec<(u64, i64)> = tiles_of(false).chain(tiles_of(true)).collect();
        // Every child there is was read, each once: one that is in no page is known to be gone,
        // though another device moved some between two reads.
        let read: HashSet<i64> = tiles_of(true).map(|(_, id)| id).collect();
        let whole = self.children.learned
            && !self.children.shifted
            && self.children.total == Some(read.len() as u64);
        // Tiles shown moved go back, or are read again, before any is known not to be there.
        let pending = !self.children.learned
            || self.placing.moved_children()
            || (self.pages_of_selection().iter())
                .any(|page| !self.children.failed.contains_key(page));
        let selection = self.selection.as_mut().expect("it holds collections");
        let collections = &mut selection.collections;
        let mut changed = collections.saw(&loaded, &read);
        collections.confirmed = whole || !pending;
        if collections.confirmed {
            let before = collections.named.len();
            collections.named.retain(|id, _| read.contains(id));
            if collections.named.len() != before {
                changed = true;
                selection.lost |= !whole;
            }
        }
        self.selection_version += u64::from(changed);
    }
}

fn collection_of(tile: &Tile) -> Option<i64> {
    match tile {
        Tile::Child { child } if child.kind != ChildKind::Tag => Some(child.id),
        _ => None,
    }
}

#[cfg(test)]
mod tests;
