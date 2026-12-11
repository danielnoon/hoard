//! The grid's list model over the core's `GridModel` (docs/design/gnome.md, Grid):
//! sized by the tile count, making a small tile object per position on demand and
//! keeping only weak references to them, so that a position gives the same object while
//! GTK holds it and nothing is kept otherwise.

use std::cell::{Cell, OnceCell, RefCell};
use std::collections::HashMap;
use std::sync::{Arc, OnceLock};

use futures_channel::mpsc::{UnboundedReceiver, UnboundedSender, unbounded};
use gtk::glib::subclass::Signal;
use gtk::prelude::*;
use gtk::subclass::prelude::*;
use gtk::{gio, glib};
use hoard_core::grid::{GridListener, GridModel, GridState, Tile};
use hoard_core::listener::ListenerError;

/// A table of weak references by position, pruned of the dead ones when it has doubled
/// since the last prune, so that its cost stays amortised however many are made.
pub struct WeakTable<W> {
    entries: HashMap<u32, W>,
    /// The size after the last prune.
    kept: usize,
    /// Entries looked at by prunes, for the test that they are amortised.
    scanned: usize,
}

/// The least a table grows to before it is first pruned.
const PRUNE_FLOOR: usize = 64;

/// A weak reference.
pub trait Upgrade {
    type Strong;
    fn upgrade(&self) -> Option<Self::Strong>;
}

impl<T: ObjectType> Upgrade for glib::WeakRef<T> {
    type Strong = T;
    fn upgrade(&self) -> Option<T> {
        glib::WeakRef::upgrade(self)
    }
}

impl<W: Upgrade> Default for WeakTable<W> {
    fn default() -> Self {
        WeakTable {
            entries: HashMap::new(),
            kept: 0,
            scanned: 0,
        }
    }
}

impl<W: Upgrade> WeakTable<W> {
    /// The live value at `position`.
    pub fn get(&self, position: u32) -> Option<W::Strong> {
        self.entries.get(&position)?.upgrade()
    }

    pub fn insert(&mut self, position: u32, weak: W) {
        self.entries.insert(position, weak);
        if self.entries.len() >= 2 * self.kept.max(PRUNE_FLOOR) {
            self.scanned += self.entries.len();
            self.entries.retain(|_, weak| weak.upgrade().is_some());
            self.kept = self.entries.len();
        }
    }

    /// Forgets every position from `count` on.
    pub fn truncate(&mut self, count: u32) {
        self.entries.retain(|position, _| *position < count);
    }

    /// Forgets every position from `first` up to but not including `end`.
    pub fn forget(&mut self, first: u32, end: u32) {
        self.entries
            .retain(|position, _| *position < first || *position >= end);
    }

    /// Forgets every position.
    pub fn clear(&mut self) {
        self.entries.clear();
        self.kept = 0;
    }

    /// Moves every position from `from` on by `by`, over what is there: the caller has
    /// forgotten the positions that `by` would land on.
    pub fn shift(&mut self, from: u32, by: i64) {
        let moved: Vec<_> = self
            .entries
            .keys()
            .copied()
            .filter(|position| *position >= from)
            .collect();
        let mut taken = Vec::with_capacity(moved.len());
        for position in moved {
            if let Some(weak) = self.entries.remove(&position) {
                taken.push((position, weak));
            }
        }
        for (position, weak) in taken {
            let to = i64::from(position) + by;
            if let Ok(to) = u32::try_from(to) {
                self.entries.insert(to, weak);
            }
        }
    }

    /// The live values, in no order.
    pub fn live(&self) -> Vec<(u32, W::Strong)> {
        self.entries
            .iter()
            .filter_map(|(position, weak)| Some((*position, weak.upgrade()?)))
            .collect()
    }
}

/// The children and the items a state gives, none until both are counted. Their sum is
/// held to what the list can count.
pub fn tile_counts(state: &GridState) -> (u32, u32) {
    match (state.children_count, state.item_count) {
        (Some(children), Some(items)) => {
            let children = u32::try_from(children).unwrap_or(u32::MAX);
            let items = u32::try_from(items).unwrap_or(u32::MAX);
            (children, items.min(u32::MAX - children))
        }
        _ => (0, 0),
    }
}

/// What a position of the list is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Slot {
    /// A tile, at this position of the core's one space.
    Tile(u64),
    /// Empty room that ends a row of folder tiles, so that the items begin on a new one.
    Filler,
}

/// The list's positions over the core's: the children, filler positions to the end of
/// their row, then the items. The core's positions are those of the children and the
/// items alone.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Spaced {
    pub children: u32,
    pub pad: u32,
    pub items: u32,
}

impl Spaced {
    /// `children` and `items` in a grid of `columns`: the pad is `(k - C mod k) mod k`,
    /// none with no children.
    pub fn new(children: u32, items: u32, columns: u32) -> Spaced {
        let columns = columns.max(1);
        Spaced {
            children,
            pad: (columns - children % columns) % columns,
            items,
        }
    }

    /// The list's size.
    pub fn n_items(&self) -> u32 {
        self.children
            .saturating_add(self.pad)
            .saturating_add(self.items)
    }

    /// What the list's `position` is.
    pub fn slot(&self, list: u32) -> Slot {
        if list < self.children {
            Slot::Tile(u64::from(list))
        } else if list < self.children.saturating_add(self.pad) {
            Slot::Filler
        } else {
            Slot::Tile(u64::from(list - self.pad))
        }
    }

    /// The list's position of the core's `position`.
    pub fn to_list(self, core: u64) -> u32 {
        if core < u64::from(self.children) {
            core as u32
        } else {
            u32::try_from(core.saturating_add(u64::from(self.pad))).unwrap_or(u32::MAX)
        }
    }

    /// Where the keyboard goes from the list's `from` one step `forward` or back, when
    /// that step lands on a filler: past them, to the first item or the last folder.
    /// GTK leaves the focus where it is instead, there being no tile to go to.
    pub fn across_filler(self, from: u32, forward: bool) -> Option<u32> {
        let next = if forward {
            from.checked_add(1)?
        } else {
            from.checked_sub(1)?
        };
        if next >= self.n_items() || self.slot(next) != Slot::Filler {
            return None;
        }
        if forward {
            let first_item = self.children + self.pad;
            (first_item < self.n_items()).then_some(first_item)
        } else {
            self.children.checked_sub(1)
        }
    }

    /// The core's positions `(first, count)` the list's `count` positions from `first`
    /// hold, fillers left out; none when they hold no tile.
    pub fn core_range(&self, first: u32, count: u32) -> Option<(u64, u64)> {
        let (children, pad) = (u64::from(self.children), u64::from(self.pad));
        let to_core = |list: u64| {
            if list <= children {
                list
            } else if list <= children + pad {
                children
            } else {
                list - pad
            }
        };
        let start = to_core(u64::from(first));
        let end = to_core(u64::from(first) + u64::from(count));
        (end > start).then_some((start, end - start))
    }
}

/// Sorted `positions` as runs `(first, count)` to read, a gap wider than `gap` starting
/// another.
pub fn runs(mut positions: Vec<u32>, gap: u32) -> Vec<(u32, u32)> {
    positions.sort_unstable();
    let mut runs: Vec<(u32, u32)> = Vec::new();
    for position in positions {
        match runs.last_mut() {
            Some((first, count)) if position - (*first + *count - 1) <= gap => {
                *count = position - *first + 1;
            }
            _ => runs.push((position, 1)),
        }
    }
    runs
}

mod imp {
    use super::*;

    #[derive(Default)]
    pub struct TileObject {
        /// The core's position; a filler's is not one.
        pub position: Cell<u32>,
        pub filler: Cell<bool>,
        pub tile: RefCell<Option<Tile>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for TileObject {
        const NAME: &'static str = "HoardTileObject";
        type Type = super::TileObject;
    }

    impl ObjectImpl for TileObject {
        fn signals() -> &'static [Signal] {
            static SIGNALS: OnceLock<Vec<Signal>> = OnceLock::new();
            SIGNALS.get_or_init(|| vec![Signal::builder("changed").build()])
        }
    }

    #[derive(Default)]
    pub struct GridListModel {
        pub grid: OnceCell<Arc<GridModel>>,
        pub spaced: Cell<Spaced>,
        pub columns: Cell<u32>,
        pub version: Cell<u64>,
        pub table: RefCell<WeakTable<glib::WeakRef<super::TileObject>>>,
        /// The range last given to `GridModel::show`.
        pub shown: Cell<Option<(u64, u64)>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for GridListModel {
        const NAME: &'static str = "HoardGridListModel";
        type Type = super::GridListModel;
        type Interfaces = (gio::ListModel,);
    }

    impl ObjectImpl for GridListModel {}

    impl ListModelImpl for GridListModel {
        fn item_type(&self) -> glib::Type {
            super::TileObject::static_type()
        }

        fn n_items(&self) -> u32 {
            self.spaced.get().n_items()
        }

        fn item(&self, position: u32) -> Option<glib::Object> {
            let spaced = self.spaced.get();
            if position >= spaced.n_items() {
                return None;
            }
            if let Some(tile) = self.table.borrow().get(position) {
                return Some(tile.upcast());
            }
            let object = match spaced.slot(position) {
                Slot::Filler => super::TileObject::filler(),
                Slot::Tile(core) => {
                    let tile = self.grid.get()?.tiles(core, 1).pop();
                    super::TileObject::new(core as u32, tile)
                }
            };
            self.table.borrow_mut().insert(position, object.downgrade());
            Some(object.upcast())
        }
    }
}

glib::wrapper! {
    /// What the grid has at one position, as GTK binds it.
    pub struct TileObject(ObjectSubclass<imp::TileObject>);
}

impl TileObject {
    fn new(position: u32, tile: Option<Tile>) -> TileObject {
        let object: TileObject = glib::Object::new();
        object.imp().position.set(position);
        *object.imp().tile.borrow_mut() = tile;
        object
    }

    /// An empty position that ends a row of folder tiles.
    fn filler() -> TileObject {
        let object: TileObject = glib::Object::new();
        object.imp().filler.set(true);
        object
    }

    /// The core's position of the tile; a filler has none.
    pub fn position(&self) -> u32 {
        self.imp().position.get()
    }

    pub fn is_filler(&self) -> bool {
        self.imp().filler.get()
    }

    /// The tile, `None` past the end.
    pub fn tile(&self) -> Option<Tile> {
        self.imp().tile.borrow().clone()
    }

    /// Takes the tile read again, and says so if it differs.
    fn set_tile(&self, tile: Option<Tile>) {
        if *self.imp().tile.borrow() == tile {
            return;
        }
        *self.imp().tile.borrow_mut() = tile;
        self.refill();
    }

    /// Has the bound tile show its tile again.
    pub fn refill(&self) {
        self.emit_by_name::<()>("changed", &[]);
    }

    /// Calls `f` whenever the tile changes, or the bound tiles are asked to refill.
    pub fn connect_changed(&self, f: impl Fn(&TileObject) + 'static) -> glib::SignalHandlerId {
        self.connect_local("changed", false, move |values| {
            let object = values[0].get::<TileObject>().expect("a tile object");
            f(&object);
            None
        })
    }
}

glib::wrapper! {
    /// The tiles of one grid, as a `GListModel`.
    pub struct GridListModel(ObjectSubclass<imp::GridListModel>)
        @implements gio::ListModel;
}

/// Live tiles further apart than this are read in separate runs.
const RUN_GAP: u32 = 64;

impl GridListModel {
    pub fn new(grid: Arc<GridModel>) -> GridListModel {
        let model: GridListModel = glib::Object::new();
        model.imp().columns.set(1);
        model
            .imp()
            .grid
            .set(grid)
            .unwrap_or_else(|_| unreachable!("set once"));
        model
    }

    fn grid(&self) -> &Arc<GridModel> {
        self.imp().grid.get().expect("set when made")
    }

    /// Takes a state of the grid: its size, and the live tiles read again when the
    /// tiles' version has risen. A change of the children's count is told as one change
    /// of the whole list, whose fillers move with it; a change of the items' alone, at
    /// the end.
    pub fn update(&self, state: &GridState) {
        let imp = self.imp();
        let (children, items) = tile_counts(state);
        let before = imp.spaced.get();
        let after = Spaced::new(children, items, imp.columns.get());
        imp.spaced.set(after);
        if after.children != before.children {
            imp.table.borrow_mut().clear();
            self.items_changed(0, before.n_items(), after.n_items());
        } else if after.items < before.items {
            let count = after.n_items();
            imp.table.borrow_mut().truncate(count);
            self.items_changed(count, before.items - after.items, 0);
        } else if after.items > before.items {
            self.items_changed(before.n_items(), 0, after.items - before.items);
        }
        if imp.version.replace(state.tiles_version) != state.tiles_version {
            self.refresh();
        }
    }

    /// Takes the number of `columns`, which changes the filler positions after the
    /// children alone: the items' positions move by the difference.
    pub fn set_columns(&self, columns: u32) {
        let imp = self.imp();
        let columns = columns.max(1);
        if imp.columns.replace(columns) == columns {
            return;
        }
        let before = imp.spaced.get();
        let after = Spaced::new(before.children, before.items, columns);
        if after.pad == before.pad {
            return;
        }
        imp.spaced.set(after);
        {
            let mut table = imp.table.borrow_mut();
            let end = before.children.saturating_add(before.pad);
            table.forget(before.children, end);
            table.shift(end, i64::from(after.pad) - i64::from(before.pad));
        }
        self.items_changed(before.children, before.pad, after.pad);
    }

    /// Reads the live tiles again, in runs, and gives each its tile.
    fn refresh(&self) {
        let live = self.imp().table.borrow().live();
        // By the core's position; a filler has no tile.
        let objects: HashMap<u32, TileObject> = live
            .into_iter()
            .filter(|(_, object)| !object.is_filler())
            .map(|(_, object)| (object.position(), object))
            .collect();
        for (first, count) in runs(objects.keys().copied().collect(), RUN_GAP) {
            let tiles = self.grid().tiles(u64::from(first), u64::from(count));
            for (offset, tile) in tiles.into_iter().enumerate() {
                if let Some(object) = objects.get(&(first + offset as u32)) {
                    object.set_tile(Some(tile));
                }
            }
        }
    }

    /// Has every bound tile show its tile again: after a new generation of the
    /// thumbnails' failures, or a change of the thumbnail size.
    pub fn refill(&self) {
        for (_, object) in self.imp().table.borrow().live() {
            if !object.is_filler() {
                object.refill();
            }
        }
    }

    /// Says which tiles are on screen, `count` from the core's position `first`, when
    /// that has changed.
    pub fn show(&self, first: u64, count: u64) {
        if self.imp().shown.replace(Some((first, count))) != Some((first, count)) {
            self.grid().show(first, count);
        }
    }

    /// The list's positions over the core's.
    pub fn spaced(&self) -> Spaced {
        self.imp().spaced.get()
    }
}

/// Sends a grid's states to the main loop.
struct GridStates(UnboundedSender<GridState>);

impl GridListener for GridStates {
    fn on_change(&self, state: GridState) -> Result<(), ListenerError> {
        // The receiver is gone only once the grid's page has.
        let _ = self.0.unbounded_send(state);
        Ok(())
    }
}

/// Watches `grid`: the watch's id and its states, which arrive on a core thread and are
/// read on the main loop.
pub fn watch(grid: &GridModel) -> (u64, UnboundedReceiver<GridState>) {
    let (send, states) = unbounded();
    (grid.watch(Arc::new(GridStates(send))), states)
}

#[cfg(test)]
mod tests {
    use std::rc::{Rc, Weak};

    use hoard_core::grid::GridStatus;
    use hoard_core::shell::Place;

    use super::*;

    impl Upgrade for Weak<u32> {
        type Strong = Rc<u32>;
        fn upgrade(&self) -> Option<Rc<u32>> {
            Weak::upgrade(self)
        }
    }

    #[test]
    fn a_tile_says_it_changed_only_when_it_differs() {
        use std::cell::Cell;
        let object = TileObject::new(0, Some(Tile::Waiting));
        let told = Rc::new(Cell::new(0));
        object.connect_changed({
            let told = told.clone();
            move |_| told.set(told.get() + 1)
        });
        object.set_tile(Some(Tile::Waiting));
        assert_eq!(told.get(), 0);
        object.set_tile(None);
        assert_eq!(told.get(), 1);
        object.set_tile(None);
        assert_eq!(told.get(), 1);
        object.refill();
        assert_eq!(told.get(), 2);
    }

    #[test]
    fn a_position_gives_its_live_value_and_nothing_once_dropped() {
        let mut table = WeakTable::default();
        let held = Rc::new(7);
        table.insert(3, Rc::downgrade(&held));
        assert_eq!(table.get(3).as_deref(), Some(&7));
        assert!(table.get(4).is_none());
        drop(held);
        assert!(table.get(3).is_none());
    }

    #[test]
    fn pruning_is_amortised() {
        let mut table = WeakTable::default();
        let mut held = Vec::new();
        let made = 100_000u32;
        for position in 0..made {
            let value = Rc::new(position);
            table.insert(position, Rc::downgrade(&value));
            // GTK holds about the bound tiles: the last 400 made.
            held.push(value);
            if held.len() > 400 {
                held.remove(0);
            }
        }
        // Each prune looks at what has at least doubled since the last: a few looks
        // per value made, not one per value per insert.
        assert!(table.scanned < 3 * made as usize, "{}", table.scanned);
        assert!(table.entries.len() < 2 * 800);
        assert_eq!(table.live().len(), 400);
    }

    #[test]
    fn a_truncated_table_forgets_the_tail() {
        let mut table = WeakTable::default();
        let values: Vec<_> = (0..10).map(Rc::new).collect();
        for (position, value) in values.iter().enumerate() {
            table.insert(position as u32, Rc::downgrade(value));
        }
        table.truncate(4);
        let mut live: Vec<_> = table.live().into_iter().map(|(p, _)| p).collect();
        live.sort_unstable();
        assert_eq!(live, [0, 1, 2, 3]);
    }

    fn state(children: Option<u64>, items: Option<u64>) -> GridState {
        GridState {
            place: Place::All,
            name: None,
            path: vec![],
            collection_kind: None,
            children_count: children,
            item_count: items,
            status: GridStatus::Loading,
            order: None,
            default_order: None,
            sortable: vec![],
            own_order: false,
            trashed_order: false,
            may_have_changed: false,
            tiles_version: 0,
            searchable: true,
            scoped_search: false,
            search: None,
        }
    }

    #[test]
    fn the_size_is_the_children_and_the_items_once_both_are_counted() {
        assert_eq!(tile_counts(&state(Some(0), None)), (0, 0));
        assert_eq!(tile_counts(&state(None, Some(5))), (0, 0));
        assert_eq!(tile_counts(&state(Some(0), Some(10_000))), (0, 10_000));
        assert_eq!(tile_counts(&state(Some(3), Some(5))), (3, 5));
        assert_eq!(tile_counts(&state(Some(0), Some(u64::MAX))), (0, u32::MAX));
        assert_eq!(
            tile_counts(&state(Some(3), Some(u64::MAX))),
            (3, u32::MAX - 3)
        );
    }

    #[test]
    fn the_pad_ends_the_row_of_folder_tiles() {
        // Children C in k columns: (k - C mod k) mod k, none with no children.
        let pad = |children, columns| Spaced::new(children, 10, columns).pad;
        assert_eq!(pad(0, 5), 0);
        assert_eq!(pad(1, 5), 4);
        assert_eq!(pad(3, 5), 2);
        assert_eq!(pad(4, 5), 1);
        assert_eq!(pad(5, 5), 0);
        assert_eq!(pad(7, 5), 3);
        assert_eq!(pad(3, 1), 0);
        assert_eq!(pad(3, 0), 0);
        assert_eq!(pad(3, 3), 0);
    }

    #[test]
    fn the_list_is_the_children_the_pad_and_the_items() {
        let spaced = Spaced::new(3, 4, 5);
        assert_eq!(spaced.n_items(), 3 + 2 + 4);
        let slots: Vec<_> = (0..9).map(|list| spaced.slot(list)).collect();
        assert_eq!(
            slots,
            [
                Slot::Tile(0),
                Slot::Tile(1),
                Slot::Tile(2),
                Slot::Filler,
                Slot::Filler,
                Slot::Tile(3),
                Slot::Tile(4),
                Slot::Tile(5),
                Slot::Tile(6)
            ]
        );
        // And back: every tile's list position holds that tile.
        for core in 0..7 {
            assert_eq!(spaced.slot(spaced.to_list(core)), Slot::Tile(core));
        }
        assert_eq!(spaced.to_list(2), 2);
        assert_eq!(spaced.to_list(3), 5);
        // No children: the list is the core's.
        let plain = Spaced::new(0, 4, 5);
        assert_eq!(plain.n_items(), 4);
        assert_eq!(plain.slot(2), Slot::Tile(2));
        assert_eq!(plain.to_list(2), 2);
    }

    #[test]
    fn a_range_of_the_list_is_the_range_of_the_core_it_holds() {
        // Three children, two fillers, four items: core 0..7.
        let spaced = Spaced::new(3, 4, 5);
        assert_eq!(spaced.core_range(0, 9), Some((0, 7)));
        assert_eq!(spaced.core_range(0, 3), Some((0, 3)));
        assert_eq!(spaced.core_range(1, 3), Some((1, 2)));
        // Only fillers.
        assert_eq!(spaced.core_range(3, 2), None);
        assert_eq!(spaced.core_range(4, 1), None);
        // From a filler on, to the items.
        assert_eq!(spaced.core_range(4, 3), Some((3, 2)));
        assert_eq!(spaced.core_range(5, 2), Some((3, 2)));
        assert_eq!(spaced.core_range(2, 5), Some((2, 3)));
        assert_eq!(spaced.core_range(0, 0), None);
        let plain = Spaced::new(0, 4, 5);
        assert_eq!(plain.core_range(1, 2), Some((1, 2)));
        // A pad of none.
        let full = Spaced::new(5, 3, 5);
        assert_eq!(full.core_range(4, 3), Some((4, 3)));
    }

    #[test]
    fn the_keyboard_steps_over_the_fillers() {
        let spaced = Spaced::new(3, 4, 5);
        // Right from the last folder goes to the first item; Left from it, back.
        assert_eq!(spaced.across_filler(2, true), Some(5));
        assert_eq!(spaced.across_filler(5, false), Some(2));
        // Steps that land on a tile are GTK's.
        assert_eq!(spaced.across_filler(0, true), None);
        assert_eq!(spaced.across_filler(5, true), None);
        assert_eq!(spaced.across_filler(2, false), None);
        assert_eq!(spaced.across_filler(0, false), None);
        // No fillers, or no items to go to.
        assert_eq!(Spaced::new(5, 4, 5).across_filler(4, true), None);
        assert_eq!(Spaced::new(3, 0, 5).across_filler(2, true), None);
    }

    #[test]
    fn a_kept_position_is_found_in_the_list_through_the_pad() {
        // The core's position kept; the list's after a change of columns.
        let at_five = Spaced::new(3, 20, 5);
        let at_two = Spaced::new(3, 20, 2);
        assert_eq!((at_five.pad, at_two.pad), (2, 1));
        assert_eq!(at_five.to_list(10), 12);
        assert_eq!(at_two.to_list(10), 11);
        assert_eq!(at_two.core_range(at_two.to_list(10), 1), Some((10, 1)));
    }

    #[test]
    fn a_shift_moves_the_positions_from_one_on() {
        let mut table = WeakTable::default();
        let values: Vec<_> = (0..8).map(Rc::new).collect();
        for (position, value) in values.iter().enumerate() {
            table.insert(position as u32, Rc::downgrade(value));
        }
        let keys = |table: &WeakTable<Weak<u32>>| {
            let mut live: Vec<_> = table
                .live()
                .into_iter()
                .map(|(position, value)| (position, *value))
                .collect();
            live.sort_unstable();
            live
        };
        // Children 0..2, fillers 2..4 (pad 2) change to a pad of 1: forget the fillers,
        // move the items down by one.
        table.forget(2, 4);
        table.shift(4, -1);
        assert_eq!(
            keys(&table),
            [(0, 0), (1, 1), (3, 4), (4, 5), (5, 6), (6, 7)]
        );
        // And to a pad of 3.
        table.forget(2, 3);
        table.shift(3, 2);
        assert_eq!(
            keys(&table),
            [(0, 0), (1, 1), (5, 4), (6, 5), (7, 6), (8, 7)]
        );
        table.clear();
        assert!(table.live().is_empty());
    }

    #[test]
    fn live_positions_are_read_in_runs() {
        assert_eq!(runs(vec![], 64), []);
        assert_eq!(runs(vec![5, 3, 4, 10], 64), [(3, 8)]);
        assert_eq!(runs(vec![0, 1, 2, 500, 501], 64), [(0, 3), (500, 2)]);
        assert_eq!(runs(vec![0, 64], 64), [(0, 65)]);
        assert_eq!(runs(vec![0, 65], 64), [(0, 1), (65, 1)]);
    }
}
