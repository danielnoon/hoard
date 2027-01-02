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

/// Where a key takes the keyboard's focus in a grid.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Movement {
    /// Along the list by this many positions: Left and Right, turned round in a
    /// right-to-left layout.
    Along(i64),
    /// Down, or up, by this many rows: the other arrows, Page Up and Page Down.
    Rows(i64),
    /// Home and End.
    First,
    Last,
}

impl Movement {
    /// How far it goes in a grid of `columns`; none for Home and End, which go to an end.
    pub fn step(self, columns: u32) -> Option<i64> {
        match self {
            Movement::Along(by) => Some(by),
            Movement::Rows(by) => Some(by * i64::from(columns)),
            Movement::First | Movement::Last => None,
        }
    }
}

impl Spaced {
    /// `children` and `items` in a grid of `columns`: the pad is `(k - C mod k) mod k`,
    /// none with no children, and none with no items, which there is nothing to begin
    /// on a new row.
    pub fn new(children: u32, items: u32, columns: u32) -> Spaced {
        let columns = columns.max(1);
        let pad = if items == 0 {
            0
        } else {
            (columns - children % columns) % columns
        };
        Spaced {
            children,
            pad,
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

    /// Where the keyboard goes from the list's `from` by `step` positions (`1` and `-1`
    /// for Right and Left; a row, `columns`, for Down and Up; a page's rows for Page Down
    /// and Page Up) when that lands on a filler, GTK leaving the focus where it is
    /// instead, there being no tile to go to. A step along a row goes past the fillers:
    /// to the first item or the last folder. A step down or up goes on by the same step,
    /// to the tile below or above the fillers, or if there is none to the last tile or
    /// folder. `None` when the step lands on a tile, or off the list, which are GTK's.
    pub fn across_filler(self, from: u32, step: i64, columns: u32) -> Option<u32> {
        let count = i64::from(self.n_items());
        let landing = i64::from(from) + step;
        if step == 0 || !(0..count).contains(&landing) {
            return None;
        }
        if self.slot(landing as u32) != Slot::Filler {
            return None;
        }
        let forward = step > 0;
        let first_item = self.children.checked_add(self.pad)?;
        let along_row = !step
            .unsigned_abs()
            .is_multiple_of(u64::from(columns.max(1)));
        if !along_row {
            // The fillers are one row, so one more step clears them.
            let beyond = landing + step;
            if (0..count).contains(&beyond) {
                return Some(beyond as u32);
            }
        }
        if forward {
            if first_item < self.n_items() {
                // Down and Page Down keep to the column where there is a tile in it.
                Some(if along_row {
                    first_item
                } else {
                    self.n_items() - 1
                })
            } else {
                None
            }
        } else {
            self.children.checked_sub(1)
        }
    }

    /// Where `movement` takes the focus from the list's `from`, as GTK clamps it at the
    /// grid's ends, and over the fillers as [`Spaced::across_filler`] has it: `from`
    /// itself where there is nowhere to go.
    pub fn moved(self, from: u32, movement: Movement, columns: u32) -> u32 {
        let columns = i64::from(columns.max(1));
        let last = i64::from(self.n_items()) - 1;
        let at = i64::from(from);
        if last < 0 {
            return from;
        }
        let to = match movement {
            Movement::First => 0,
            Movement::Last => last,
            Movement::Along(by) => (at + by).clamp(0, last),
            // To the same column of the row it lands in, the first or the last at most,
            // or the last tile where that row has none there.
            Movement::Rows(by) => {
                let row = (at / columns + by).clamp(0, last / columns);
                let to = (row * columns + at % columns).min(last);
                // GTK goes on along a last row that is full, to its end.
                if by > 0 && to == at && (last + 1) % columns == 0 {
                    last
                } else {
                    to
                }
            }
        };
        let to = to as u32;
        if self.slot(to) == Slot::Filler {
            let step = i64::from(to) - at;
            return self
                .across_filler(from, step, columns as u32)
                .unwrap_or(from);
        }
        to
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

/// The list's positions and the weak table of what was made at them, which move
/// together: each change says the `items-changed` it is, as `(position, removed,
/// added)`, having moved the table to match.
pub struct Positions<W> {
    spaced: Spaced,
    columns: u32,
    table: WeakTable<W>,
}

impl<W: Upgrade> Default for Positions<W> {
    fn default() -> Self {
        Positions {
            spaced: Spaced::default(),
            columns: 1,
            table: WeakTable::default(),
        }
    }
}

impl<W: Upgrade> Positions<W> {
    pub fn spaced(&self) -> Spaced {
        self.spaced
    }

    pub fn table(&self) -> &WeakTable<W> {
        &self.table
    }

    pub fn table_mut(&mut self) -> &mut WeakTable<W> {
        &mut self.table
    }

    /// Takes the counts of `children` and `items`. A change of the children's count, or
    /// of the pad, is one change of the whole list, whose fillers move with it; a
    /// change of the items' alone is at the end.
    pub fn update(&mut self, children: u32, items: u32) -> Option<(u32, u32, u32)> {
        let before = self.spaced;
        let after = Spaced::new(children, items, self.columns);
        self.spaced = after;
        if after.children != before.children || after.pad != before.pad {
            self.table.clear();
            Some((0, before.n_items(), after.n_items()))
        } else if after.items < before.items {
            let count = after.n_items();
            self.table.truncate(count);
            Some((count, before.items - after.items, 0))
        } else if after.items > before.items {
            Some((before.n_items(), 0, after.items - before.items))
        } else {
            None
        }
    }

    /// Takes the number of `columns`, which changes the filler positions after the
    /// children alone: the items' positions move by the difference.
    pub fn set_columns(&mut self, columns: u32) -> Option<(u32, u32, u32)> {
        let columns = columns.max(1);
        if std::mem::replace(&mut self.columns, columns) == columns {
            return None;
        }
        let before = self.spaced;
        let after = Spaced::new(before.children, before.items, columns);
        if after.pad == before.pad {
            return None;
        }
        self.spaced = after;
        let end = before.children.saturating_add(before.pad);
        self.table.forget(before.children, end);
        self.table
            .shift(end, i64::from(after.pad) - i64::from(before.pad));
        Some((before.children, before.pad, after.pad))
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
        pub positions: RefCell<Positions<glib::WeakRef<super::TileObject>>>,
        pub version: Cell<u64>,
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
            self.positions.borrow().spaced().n_items()
        }

        fn item(&self, position: u32) -> Option<glib::Object> {
            let spaced = self.positions.borrow().spaced();
            if position >= spaced.n_items() {
                return None;
            }
            if let Some(tile) = self.positions.borrow().table().get(position) {
                return Some(tile.upcast());
            }
            let object = match spaced.slot(position) {
                Slot::Filler => super::TileObject::filler(),
                Slot::Tile(core) => {
                    let tile = self.grid.get()?.tiles(core, 1).pop();
                    super::TileObject::new(core as u32, tile)
                }
            };
            self.positions
                .borrow_mut()
                .table_mut()
                .insert(position, object.downgrade());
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
    /// tiles' version has risen.
    pub fn update(&self, state: &GridState) {
        let imp = self.imp();
        let (children, items) = tile_counts(state);
        let change = imp.positions.borrow_mut().update(children, items);
        if let Some((position, removed, added)) = change {
            self.items_changed(position, removed, added);
        }
        if imp.version.replace(state.tiles_version) != state.tiles_version {
            self.refresh();
        }
    }

    /// Takes the number of `columns`, which moves the filler positions.
    pub fn set_columns(&self, columns: u32) {
        let change = self.imp().positions.borrow_mut().set_columns(columns);
        if let Some((position, removed, added)) = change {
            self.items_changed(position, removed, added);
        }
    }

    /// Reads the live tiles again, in runs, and gives each its tile.
    fn refresh(&self) {
        let live = self.imp().positions.borrow().table().live();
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
        for (_, object) in self.imp().positions.borrow().table().live() {
            if !object.is_filler() {
                object.refill();
            }
        }
    }

    /// Whether a tile GTK holds shows an item.
    pub fn shows_an_item(&self) -> bool {
        let live = self.imp().positions.borrow().table().live();
        live.iter()
            .any(|(_, object)| matches!(object.tile(), Some(Tile::Item { .. })))
    }

    /// Whether a tile GTK holds shows the item `id`.
    pub fn shows(&self, id: &str) -> bool {
        let live = self.imp().positions.borrow().table().live();
        live.iter()
            .any(|(_, object)| matches!(object.tile(), Some(Tile::Item { item }) if item.id == id))
    }

    /// Whether a tile GTK holds shows an item `is` holds for.
    pub fn shows_any(&self, is: impl Fn(&str) -> bool) -> bool {
        let live = self.imp().positions.borrow().table().live();
        live.iter()
            .any(|(_, object)| matches!(object.tile(), Some(Tile::Item { item }) if is(&item.id)))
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
        self.imp().positions.borrow().spaced()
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

    #[test]
    fn a_key_moves_the_focus_as_far_as_the_grids_ends() {
        use Movement::{Along, First, Last, Rows};
        // Rows of five: 0 to 4, 5 to 9, 10 to 11.
        let grid = Spaced::new(0, 12, 5);
        let moved = |from, movement| grid.moved(from, movement, 5);
        assert_eq!(moved(3, Along(1)), 4);
        assert_eq!(moved(5, Along(-1)), 4);
        assert_eq!(moved(1, Rows(1)), 6);
        assert_eq!(moved(6, Rows(-1)), 1);
        assert_eq!(moved(7, First), 0);
        assert_eq!(moved(7, Last), 11);
        // At the ends.
        assert_eq!(moved(0, Along(-1)), 0);
        assert_eq!(moved(11, Along(1)), 11);
        assert_eq!(moved(2, Rows(-1)), 2);
        assert_eq!(moved(10, Rows(1)), 10);
        assert_eq!(moved(0, First), 0);
        assert_eq!(moved(11, Last), 11);
        // Down where the last row has no tile beneath goes to the last tile.
        assert_eq!(moved(8, Rows(1)), 11);
        // A page past an end stops in the end's row, in its column.
        assert_eq!(moved(1, Rows(3)), 11);
        assert_eq!(moved(0, Rows(3)), 10);
        assert_eq!(moved(11, Rows(-3)), 1);
        // Down in a last row that is full goes to its end, as GTK has it.
        assert_eq!(Spaced::new(0, 10, 5).moved(6, Rows(1), 5), 9);
        assert_eq!(Spaced::default().moved(0, Last, 5), 0);
    }

    #[test]
    fn a_key_goes_over_the_fillers() {
        use Movement::{Along, First, Last, Rows};
        // Two folders, three fillers, then items at 5 to 11, in rows of five.
        let grid = Spaced::new(2, 7, 5);
        let moved = |from, movement| grid.moved(from, movement, 5);
        assert_eq!(moved(1, Along(1)), 5);
        assert_eq!(moved(5, Along(-1)), 1);
        // Up onto a filler goes to the last folder, a page past the top too.
        assert_eq!(moved(8, Rows(-1)), 1);
        assert_eq!(moved(8, Rows(-4)), 1);
        assert_eq!(moved(6, Rows(-1)), 1);
        assert_eq!(moved(5, Rows(-1)), 0);
        assert_eq!(moved(1, Rows(1)), 6);
        assert_eq!(moved(8, First), 0);
        assert_eq!(moved(0, Last), 11);
        // Seven folders in two rows: down from the first onto a filler, and past it.
        let grid = Spaced::new(7, 10, 5);
        assert_eq!(grid.moved(3, Rows(1), 5), 13);
        assert_eq!(grid.moved(13, Rows(-1), 5), 3);
    }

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
            refreshing: false,
            tiles_version: 0,
            searchable: true,
            scoped_search: false,
            search: None,
            selection: None,
            unseen: false,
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
    fn the_keyboard_steps_over_the_fillers_along_a_row() {
        let spaced = Spaced::new(3, 4, 5);
        // Right from the last folder goes to the first item; Left from it, back.
        assert_eq!(spaced.across_filler(2, 1, 5), Some(5));
        assert_eq!(spaced.across_filler(5, -1, 5), Some(2));
        // Steps that land on a tile are GTK's.
        assert_eq!(spaced.across_filler(0, 1, 5), None);
        assert_eq!(spaced.across_filler(5, 1, 5), None);
        assert_eq!(spaced.across_filler(2, -1, 5), None);
        assert_eq!(spaced.across_filler(0, -1, 5), None);
        // No fillers, or no items to go to.
        assert_eq!(Spaced::new(5, 4, 5).across_filler(4, 1, 5), None);
        assert_eq!(Spaced::new(3, 0, 5).across_filler(2, 1, 5), None);
    }

    #[test]
    fn the_keyboard_steps_over_the_fillers_down_and_up() {
        // Seven folders in five columns: row 0 is 0..5, row 1 is 5, 6 and three
        // fillers (7..10), row 2 is the items 10..14, row 3 the item 14.
        let spaced = Spaced::new(7, 5, 5);
        assert_eq!(spaced.n_items(), 15);
        // Down from a folder over a filler goes to the item below the fillers.
        assert_eq!(spaced.across_filler(2, 5, 5), Some(12));
        assert_eq!(spaced.across_filler(4, 5, 5), Some(14));
        // Down onto a folder, or an item, is GTK's.
        assert_eq!(spaced.across_filler(0, 5, 5), None);
        assert_eq!(spaced.across_filler(10, 5, 5), None);
        // Up from the items under the fillers goes to the folder above them.
        assert_eq!(spaced.across_filler(12, -5, 5), Some(2));
        assert_eq!(spaced.across_filler(10, -5, 5), None);
        assert_eq!(spaced.across_filler(11, -5, 5), None);
        // Past the end: the last item; nothing above: the last folder.
        let short = Spaced::new(7, 2, 5);
        assert_eq!(short.across_filler(4, 5, 5), Some(short.n_items() - 1));
        let one_row = Spaced::new(3, 4, 5);
        assert_eq!(one_row.across_filler(8, -5, 5), Some(2));
        // No items below.
        assert_eq!(Spaced::new(7, 0, 5).across_filler(4, 5, 5), None);
    }

    #[test]
    fn there_are_no_fillers_without_items() {
        let spaced = Spaced::new(3, 0, 5);
        assert_eq!(spaced.pad, 0);
        assert_eq!(spaced.n_items(), 3);
        assert_eq!(spaced.slot(2), Slot::Tile(2));
        assert_eq!(spaced.core_range(0, 3), Some((0, 3)));
        assert_eq!(spaced.to_list(2), 2);
    }

    /// Records what a table holds at the positions, by number.
    fn held(table: &WeakTable<Weak<u32>>, count: u32) -> Vec<Option<u32>> {
        (0..count).map(|p| table.get(p).map(|v| *v)).collect()
    }

    /// Makes what the list would make at each position, and holds it.
    fn made(positions: &mut Positions<Weak<u32>>, keep: &mut Vec<Rc<u32>>) {
        for list in 0..positions.spaced().n_items() {
            let value = Rc::new(match positions.spaced().slot(list) {
                Slot::Tile(core) => core as u32,
                Slot::Filler => 1000,
            });
            positions.table_mut().insert(list, Rc::downgrade(&value));
            keep.push(value);
        }
    }

    #[test]
    fn the_list_changes_come_with_the_table_moved_to_match() {
        let mut positions: Positions<Weak<u32>> = Positions::default();
        let mut keep = Vec::new();
        // Three folders and four items, five columns: two fillers.
        positions.set_columns(5);
        assert_eq!(positions.update(3, 4), Some((0, 0, 9)));
        made(&mut positions, &mut keep);
        assert_eq!(positions.update(3, 4), None);
        assert_eq!(
            held(positions.table(), 9),
            [0, 1, 2, 1000, 1000, 3, 4, 5, 6].map(Some)
        );
        // Four columns: one filler. The items move up by one, the fillers are forgotten.
        assert_eq!(positions.set_columns(4), Some((3, 2, 1)));
        assert_eq!(
            held(positions.table(), 8),
            [
                Some(0),
                Some(1),
                Some(2),
                None,
                Some(3),
                Some(4),
                Some(5),
                Some(6)
            ]
        );
        // The same columns again, or a change that moves no pad, tell nothing.
        assert_eq!(positions.set_columns(4), None);
        assert_eq!(positions.set_columns(1), Some((3, 1, 0)));
        assert_eq!(held(positions.table(), 7), [0, 1, 2, 3, 4, 5, 6].map(Some));
        assert_eq!(positions.set_columns(5), Some((3, 0, 2)));
        // Items are added at the end and removed from it, the table following.
        assert_eq!(positions.update(3, 6), Some((9, 0, 2)));
        assert_eq!(positions.update(3, 2), Some((7, 4, 0)));
        assert!(positions.table().get(8).is_none());
        // The children changing is the whole list, and forgets the table.
        assert_eq!(positions.update(4, 2), Some((0, 7, 7)));
        assert!(positions.table().live().is_empty());
        // The items going to none takes the fillers with them: that is the whole list,
        // as is their coming back.
        assert_eq!(positions.update(4, 0), Some((0, 7, 4)));
        assert_eq!(positions.spaced().pad, 0);
        assert_eq!(positions.update(4, 3), Some((0, 4, 8)));
        // Columns change with no items: the pad stays none, nothing is told.
        assert_eq!(positions.update(4, 0), Some((0, 8, 4)));
        assert_eq!(positions.set_columns(3), None);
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
