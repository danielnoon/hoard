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

    /// The live values, in no order.
    pub fn live(&self) -> Vec<(u32, W::Strong)> {
        self.entries
            .iter()
            .filter_map(|(position, weak)| Some((*position, weak.upgrade()?)))
            .collect()
    }
}

/// The tiles a state gives: the children and the items, none until both are counted.
pub fn tile_count(state: &GridState) -> u32 {
    match (state.children_count, state.item_count) {
        (Some(children), Some(items)) => {
            u32::try_from(children.saturating_add(items)).unwrap_or(u32::MAX)
        }
        _ => 0,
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
        pub position: Cell<u32>,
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
        pub count: Cell<u32>,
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
            self.count.get()
        }

        fn item(&self, position: u32) -> Option<glib::Object> {
            if position >= self.count.get() {
                return None;
            }
            if let Some(tile) = self.table.borrow().get(position) {
                return Some(tile.upcast());
            }
            let grid = self.grid.get()?;
            let tile = grid.tiles(u64::from(position), 1).pop();
            let object = super::TileObject::new(position, tile);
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

    pub fn position(&self) -> u32 {
        self.imp().position.get()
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
        let count = tile_count(state);
        let before = imp.count.replace(count);
        if count < before {
            imp.table.borrow_mut().truncate(count);
            self.items_changed(count, before - count, 0);
        } else if count > before {
            self.items_changed(before, 0, count - before);
        }
        if imp.version.replace(state.tiles_version) != state.tiles_version {
            self.refresh();
        }
    }

    /// Reads the live tiles again, in runs, and gives each its tile.
    fn refresh(&self) {
        let live = self.imp().table.borrow().live();
        let objects: HashMap<u32, TileObject> = live.into_iter().collect();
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
            object.refill();
        }
    }

    /// Says which tiles are on screen, when that has changed.
    pub fn show(&self, first: u64, count: u64) {
        if self.imp().shown.replace(Some((first, count))) != Some((first, count)) {
            self.grid().show(first, count);
        }
    }

    pub fn count(&self) -> u32 {
        self.imp().count.get()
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
        assert_eq!(tile_count(&state(Some(0), None)), 0);
        assert_eq!(tile_count(&state(None, Some(5))), 0);
        assert_eq!(tile_count(&state(Some(0), Some(10_000))), 10_000);
        assert_eq!(tile_count(&state(Some(3), Some(5))), 8);
        assert_eq!(tile_count(&state(Some(0), Some(u64::MAX))), u32::MAX);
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
