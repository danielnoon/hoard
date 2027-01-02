//! The grid view's selection model (docs/design/gnome.md, Grid): it holds no selection,
//! and answers GTK from the one the core's grid holds. Of what GTK asks to change it
//! takes the rubber band alone; every other way of selecting is the page's.

use std::cell::{Cell, OnceCell};
use std::sync::Arc;

use gtk::prelude::*;
use gtk::subclass::prelude::*;
use gtk::{gdk, gio, glib};
use hoard_core::grid::{GridModel, GridState, Run};
use hoard_core::shell::{Abilities, Place};

use super::layout::GAP;
use super::model::{GridListModel, Spaced};
use super::tile::TileWidget;

/// Whether someone with these `abilities` may act on a selection, which is who selecting
/// is offered to.
pub fn may_select(abilities: Abilities) -> bool {
    abilities.triage || abilities.edit || abilities.delete_for_good
}

/// Whether the tiles `state` gives can be selected: not the top level of Tags, whose
/// tiles are all folders.
pub fn has_selectable_tiles(state: &GridState) -> bool {
    state.place != Place::Tags
        || state
            .search
            .as_ref()
            .is_some_and(|search| search.results_shown)
}

/// Whether `state` gives items, which are what is selected.
pub fn has_items(state: &GridState) -> bool {
    state.item_count.is_some_and(|count| count > 0)
}

/// How much of a tile's width, and of its height, a rubber band covers to take it, so that
/// one it only brushes is left.
const TAKEN: f64 = 0.2;

/// A rectangle in the view.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Area {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

/// Where a view's tiles are, on the screen and off it: all are of one size, so that one of
/// them gives the place of every other.
#[derive(Clone, Copy, Debug)]
pub struct Tiles {
    /// The list position of a tile, and its place. Its width is every column's: GTK shares
    /// the view's among them in whole pixels, and leaves what remains after the last.
    pub position: u32,
    pub at: Area,
    pub gap: f64,
    pub columns: u32,
    /// Whether a row runs from the left to the right.
    pub ltr: bool,
}

impl Tiles {
    fn place(&self, position: u32) -> Area {
        let cell = |position: u32| {
            let columns = self.columns.max(1);
            (f64::from(position % columns), f64::from(position / columns))
        };
        let ((column, row), (from_column, from_row)) = (cell(position), cell(self.position));
        let forward = if self.ltr { 1.0 } else { -1.0 };
        Area {
            x: self.at.x + forward * (column - from_column) * (self.at.width + self.gap),
            y: self.at.y + (row - from_row) * (self.at.height + self.gap),
            ..self.at
        }
    }
}

/// Whether a rubber band over `band` takes the tile at the list's `position`.
pub fn takes(band: Area, tiles: &Tiles, position: u32) -> bool {
    let covers = |from: f64, length: f64, tile: f64, side: f64| {
        let covered = (from + length).min(tile + side) - from.max(tile);
        covered >= TAKEN * side
    };
    let tile = tiles.place(position);
    covers(band.x, band.width, tile.x, tile.width)
        && covers(band.y, band.height, tile.y, tile.height)
}

/// The runs of list positions, `(first, count)`, that a rubber band swept, from the two
/// sets GTK gives on its release: what is selected of `mask`, less what the band does not
/// take. With no modifier or with Ctrl the swept are `selected`; with Shift, which would
/// take them out, `selected` is empty and they are the mask. With no modifier the mask is
/// everything, of which a band that swept nothing takes nothing.
pub fn swept(
    selected: Vec<(u32, u32)>,
    mask: Vec<(u32, u32)>,
    takes: impl Fn(u32) -> bool,
) -> Vec<(u32, u32)> {
    let touched = if selected.is_empty() { mask } else { selected };
    let positions = touched
        .into_iter()
        .flat_map(|(first, count)| first..first + count);
    super::model::runs(positions.filter(|&position| takes(position)).collect(), 1)
}

/// The items at the list's `runs`, as the core's first and last positions of each run:
/// folder tiles and fillers are passed over, and so is what is past the end, which GTK
/// gives for the room after the last tile.
pub fn items_at(spaced: Spaced, runs: &[(u32, u32)]) -> Vec<(u64, u64)> {
    let past_end = u64::from(spaced.children) + u64::from(spaced.items);
    runs.iter()
        .filter_map(|&(first, count)| {
            let (first, count) = spaced.core_range(first, count)?;
            let items = first.max(u64::from(spaced.children));
            let end = (first + count).min(past_end);
            (items < end).then(|| (items, end - 1))
        })
        .collect()
}

/// The core's `runs` of items as runs of the list's positions.
pub fn list_runs(spaced: Spaced, runs: &[Run]) -> Vec<(u32, u32)> {
    runs.iter()
        .map(|run| {
            let count = u32::try_from(run.count).unwrap_or(u32::MAX);
            (spaced.to_list(run.first), count)
        })
        .collect()
}

/// The positions of `set`, a list's of `n_items`, as runs; the whole list is one without
/// being gone through.
fn runs_of(set: &gtk::Bitset, n_items: u32) -> Vec<(u32, u32)> {
    let all = u64::from(n_items);
    if n_items > 0 && set.size() == all && set.size_in_range(0, n_items - 1) == all {
        return vec![(0, n_items)];
    }
    let Some((rest, first)) = gtk::BitsetIter::init_first(set) else {
        return Vec::new();
    };
    super::model::runs(std::iter::once(first).chain(rest).collect(), 1)
}

/// The tiles the view has widgets of, each with the cell it fills.
fn cells(view: &gtk::GridView) -> impl Iterator<Item = (gtk::Widget, TileWidget)> {
    std::iter::successors(view.first_child(), |cell| cell.next_sibling()).filter_map(|cell| {
        let tile = cell.first_child().and_downcast::<TileWidget>()?;
        Some((cell, tile))
    })
}

/// The widget of the view's rubber band, which is there as long as the band is. GTK gives
/// it no name but the one it has in the CSS. It is the last child: GTK puts the tiles
/// before it.
fn rubber_band(view: &gtk::GridView) -> Option<gtk::Widget> {
    std::iter::successors(view.last_child(), |child| child.prev_sibling())
        .find(|child| child.css_name() == "rubberband")
}

/// Where a child of the view is, as it was last laid out. None before it first was, and of
/// one that GTK hides: what lies wholly outside the view it does not place, so that its
/// bounds are from before.
fn place(view: &gtk::GridView, child: &gtk::Widget) -> Option<Area> {
    if !child.is_child_visible() {
        return None;
    }
    let bounds = child.compute_bounds(view)?;
    Some(Area {
        x: bounds.x().into(),
        y: bounds.y().into(),
        width: bounds.width().into(),
        height: bounds.height().into(),
    })
    .filter(|area| area.width > 0.0 && area.height > 0.0)
}

/// Where the view's rubber band is, the part scrolled away too, and where its tiles are.
/// None while there is no band, or none that is placed: it takes nothing then.
fn band(view: &gtk::GridView) -> Option<(Area, Tiles)> {
    let band = place(view, &rubber_band(view)?)?;
    let (position, at) =
        cells(view).find_map(|(cell, tile)| Some((tile.list_position()?, place(view, &cell)?)))?;
    let tiles = Tiles {
        position,
        at,
        gap: f64::from(GAP),
        columns: view.max_columns(),
        ltr: view.direction() != gtk::TextDirection::Rtl,
    };
    Some((band, tiles))
}

/// Whether the keyboard's focus is in the view.
pub fn holds_focus(view: &gtk::GridView) -> bool {
    (view.root())
        .and_then(|root| gtk::prelude::RootExt::focus(&root))
        .is_some_and(|focus| focus == *view.upcast_ref::<gtk::Widget>() || focus.is_ancestor(view))
}

/// Puts the keyboard's focus in the view if it is elsewhere: on a tile on the screen that
/// was `taken`, a whole one if there is one, so that the grid does not scroll to another.
fn take_focus(view: &gtk::GridView, taken: impl Fn(u32) -> bool) {
    if holds_focus(view) {
        return;
    }
    let shown: Vec<(gtk::Widget, Area)> = cells(view)
        .filter(|(_, tile)| tile.list_position().is_some_and(&taken))
        .filter_map(|(cell, _)| place(view, &cell).map(|area| (cell, area)))
        .collect();
    let height = f64::from(view.height());
    let whole = |area: &Area| area.y >= 0.0 && area.y + area.height <= height;
    let tile = (shown.iter().find(|(_, area)| whole(area))).or(shown.first());
    match tile {
        Some((cell, _)) => cell.grab_focus(),
        None => view.grab_focus(),
    };
}

mod imp {
    use super::*;

    #[derive(Default)]
    pub struct GridSelection {
        pub list: OnceCell<GridListModel>,
        pub grid: OnceCell<Arc<GridModel>>,
        /// The view, whose rubber band it is.
        pub view: glib::WeakRef<gtk::GridView>,
        /// Whether the tiles a rubber band takes are followed, frame by frame.
        pub following: Cell<bool>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for GridSelection {
        const NAME: &'static str = "HoardGridSelection";
        type Type = super::GridSelection;
        type Interfaces = (gio::ListModel, gtk::SelectionModel);
    }

    impl ObjectImpl for GridSelection {}

    impl GridSelection {
        fn list(&self) -> &GridListModel {
            self.list.get().expect("set when made")
        }

        fn grid(&self) -> &Arc<GridModel> {
            self.grid.get().expect("set when made")
        }
    }

    impl ListModelImpl for GridSelection {
        fn item_type(&self) -> glib::Type {
            self.list().item_type()
        }

        fn n_items(&self) -> u32 {
            self.list().n_items()
        }

        fn item(&self, position: u32) -> Option<glib::Object> {
            self.list().item(position)
        }
    }

    impl SelectionModelImpl for GridSelection {
        fn is_selected(&self, position: u32) -> bool {
            let range = self.list().spaced().core_range(position, 1);
            range.is_some_and(|(first, count)| !self.grid().selected_in(first, count).is_empty())
        }

        fn selection_in_range(&self, position: u32, n_items: u32) -> gtk::Bitset {
            let set = gtk::Bitset::new_empty();
            let spaced = self.list().spaced();
            if let Some((first, count)) = spaced.core_range(position, n_items) {
                for (first, count) in list_runs(spaced, &self.grid().selected_in(first, count)) {
                    set.add_range(first, count);
                }
            }
            set
        }

        /// The rubber band's alone, which is still there. It adds what it took, whatever
        /// the modifier, and the keyboard's focus is in the grid then, where Escape ends the
        /// selecting.
        fn set_selection(&self, selected: &gtk::Bitset, mask: &gtk::Bitset) -> bool {
            let n_items = self.n_items();
            let Some(view) = self.view.upgrade() else {
                return false;
            };
            let Some((band, tiles)) = band(&view) else {
                return false;
            };
            let swept = swept(
                runs_of(selected, n_items),
                runs_of(mask, n_items),
                |position| takes(band, &tiles, position),
            );
            let spaced = self.list().spaced();
            let items = items_at(spaced, &swept);
            if items.is_empty() {
                return false;
            }
            for &(first, last) in &items {
                self.grid().select(first, last, true);
            }
            take_focus(&view, |position| {
                takes(band, &tiles, position) && !items_at(spaced, &[(position, 1)]).is_empty()
            });
            true
        }

        fn select_all(&self) -> bool {
            false
        }

        fn select_item(&self, _position: u32, _unselect_rest: bool) -> bool {
            false
        }

        fn select_range(&self, _position: u32, _n_items: u32, _unselect_rest: bool) -> bool {
            false
        }

        fn unselect_all(&self) -> bool {
            false
        }

        fn unselect_item(&self, _position: u32) -> bool {
            false
        }

        fn unselect_range(&self, _position: u32, _n_items: u32) -> bool {
            false
        }
    }
}

glib::wrapper! {
    /// The tiles of a grid with the core's selection over them.
    pub struct GridSelection(ObjectSubclass<imp::GridSelection>)
        @implements gio::ListModel, gtk::SelectionModel;
}

impl GridSelection {
    pub fn new(list: &GridListModel, grid: Arc<GridModel>) -> GridSelection {
        let model: GridSelection = glib::Object::new();
        list.connect_items_changed({
            let model = model.downgrade();
            move |_, position, removed, added| {
                if let Some(model) = model.upgrade() {
                    model.items_changed(position, removed, added);
                }
            }
        });
        let imp = model.imp();
        let set = imp.list.set(list.clone()).is_ok() && imp.grid.set(grid).is_ok();
        assert!(set, "a new model is set once");
        model
    }

    /// The view the model is given to. The tiles its rubber band takes are tinted while it
    /// is there.
    pub fn set_view(&self, view: &gtk::GridView) {
        self.imp().view.set(Some(view));
        // Nothing says that a band begins. It does as the pointer moves with the button
        // down, before the next frame.
        let motion = gtk::EventControllerMotion::new();
        motion.set_propagation_phase(gtk::PropagationPhase::Capture);
        motion.connect_motion({
            let model = self.downgrade();
            move |motion, _, _| {
                let held = motion.current_event_state();
                if held.contains(gdk::ModifierType::BUTTON1_MASK)
                    && let Some(model) = model.upgrade()
                {
                    model.follow_band();
                }
            }
        });
        view.add_controller(motion);
    }

    /// Tints the tiles the rubber band takes, at each frame until there is none.
    fn follow_band(&self) {
        let Some(view) = self.imp().view.upgrade() else {
            return;
        };
        if self.imp().following.replace(true) {
            return;
        }
        let model = self.downgrade();
        view.add_tick_callback(move |view, _| {
            let band = band(view);
            for (_, tile) in cells(view) {
                tile.set_taken(band.as_ref().is_some_and(|(band, tiles)| {
                    (tile.list_position()).is_some_and(|position| takes(*band, tiles, position))
                }));
            }
            // It may not be placed yet, or be out of sight for now.
            if rubber_band(view).is_some() {
                return glib::ControlFlow::Continue;
            }
            if let Some(model) = model.upgrade() {
                model.imp().following.set(false);
            }
            glib::ControlFlow::Break
        });
    }

    /// Has the view ask again which of its tiles are selected.
    pub fn changed(&self) {
        let n_items = self.n_items();
        if n_items > 0 {
            self.selection_changed(0, n_items);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOBODY: Abilities = Abilities {
        add: false,
        make_collection: false,
        see_trash: false,
        arrange_collections: false,
        manage_tags: false,
        administer: false,
        edit: false,
        make_tags: false,
        triage: false,
        delete_for_good: false,
    };

    #[test]
    fn who_may_act_on_a_selection_may_select() {
        assert!(!may_select(NOBODY));
        for one in [
            Abilities {
                triage: true,
                ..NOBODY
            },
            Abilities {
                edit: true,
                ..NOBODY
            },
            Abilities {
                delete_for_good: true,
                ..NOBODY
            },
        ] {
            assert!(may_select(one));
        }
        // What else a role can do is not done to a selection.
        assert!(!may_select(Abilities {
            add: true,
            make_collection: true,
            see_trash: true,
            administer: true,
            make_tags: true,
            ..NOBODY
        }));
    }

    /// Tiles of 100 by 100 in three columns with gaps of 10, the one at 4, in the middle of
    /// the second row, at (110, 50).
    fn tiles() -> Tiles {
        Tiles {
            position: 4,
            at: area(110.0, 50.0, 100.0, 100.0),
            gap: 10.0,
            columns: 3,
            ltr: true,
        }
    }

    fn area(x: f64, y: f64, width: f64, height: f64) -> Area {
        Area {
            x,
            y,
            width,
            height,
        }
    }

    /// Which of the first `count` tiles a band takes.
    fn taken(band: Area, tiles: &Tiles, count: u32) -> Vec<u32> {
        (0..count).filter(|&at| takes(band, tiles, at)).collect()
    }

    #[test]
    fn a_rubber_band_takes_a_tile_it_covers_a_fifth_of_on_each_axis() {
        for (width, height, is_taken) in [
            (20.0, 20.0, true),
            (19.0, 20.0, false),
            (20.0, 19.0, false),
            // The whole of one axis does not make up for the other.
            (19.0, 100.0, false),
            (100.0, 19.0, false),
            (100.0, 20.0, true),
            (100.0, 100.0, true),
        ] {
            // Over the tile's start corner, its end corner, and within it.
            for (x, y) in [
                (110.0, 50.0),
                (210.0 - width, 150.0 - height),
                (110.0 + (100.0 - width) / 2.0, 50.0 + (100.0 - height) / 2.0),
            ] {
                let band = area(x, y, width, height);
                assert_eq!(takes(band, &tiles(), 4), is_taken, "{band:?}");
            }
        }
        // From the gap before it, which does not count.
        assert!(!takes(area(101.0, 40.0, 28.0, 60.0), &tiles(), 4));
        assert!(takes(area(101.0, 40.0, 29.0, 60.0), &tiles(), 4));
    }

    #[test]
    fn a_rubber_band_leaves_the_neighbours_it_brushes() {
        // All of 4, and under a fifth of the tiles around it.
        assert_eq!(taken(area(85.0, 25.0, 140.0, 140.0), &tiles(), 9), [4]);
        // A little further on one axis, and on both.
        assert_eq!(
            taken(area(75.0, 25.0, 165.0, 140.0), &tiles(), 9),
            [3, 4, 5]
        );
        assert_eq!(
            taken(area(75.0, 15.0, 165.0, 165.0), &tiles(), 9),
            [0, 1, 2, 3, 4, 5, 6, 7, 8]
        );
        // In a gap it takes none.
        assert!(taken(area(101.0, 0.0, 8.0, 400.0), &tiles(), 9).is_empty());
    }

    #[test]
    fn a_rubber_band_takes_tiles_scrolled_away() {
        // Begun 100 rows above the one at 4, in the first column.
        let band = area(5.0, 50.0 - 11_000.0, 50.0, 11_050.0);
        let scrolled = Tiles {
            position: 304,
            ..tiles()
        };
        let expected: Vec<u32> = (1..=101).map(|row| row * 3).collect();
        assert_eq!(taken(band, &scrolled, 400), expected);
    }

    #[test]
    fn a_rubber_band_finds_the_columns_of_a_width_that_does_not_divide() {
        // As GTK does it: seven columns in 1000 pixels are 132 wide, and 4 remain.
        let (width, gap, columns) = (1000, 12, 7);
        let side = (width + gap) / columns - gap;
        assert_eq!((side, columns * (side + gap) - gap), (132, 996));
        let start = |column: i32| f64::from(column * (side + gap));
        let side = f64::from(side);
        let tiles = Tiles {
            position: 5,
            at: area(start(5), 0.0, side, side),
            gap: gap.into(),
            columns: 7,
            ltr: true,
        };
        for column in 0..7 {
            let at = column as u32;
            // To a fifth of its width from its start, and from its end.
            for x in [start(column) - 100.0, start(column) + 0.8 * side] {
                let over = |more: f64| match x < start(column) {
                    true => area(x, 0.0, 100.0 + 0.2 * side + more, side),
                    false => area(x - more, 0.0, 100.0 + more, side),
                };
                assert!(takes(over(0.1), &tiles, at), "column {column}");
                assert!(!takes(over(-0.1), &tiles, at), "column {column}");
            }
        }
    }

    #[test]
    fn a_rubber_band_counts_from_the_right_in_a_right_to_left_layout() {
        let tiles = Tiles {
            ltr: false,
            ..tiles()
        };
        assert_eq!(taken(area(0.0, 50.0, 90.0, 90.0), &tiles, 9), [5]);
        assert_eq!(taken(area(230.0, 50.0, 90.0, 90.0), &tiles, 9), [3]);
    }

    #[test]
    fn a_rubber_band_adds_what_it_took_whatever_the_modifier() {
        let rows = vec![(1, 2), (6, 2)];
        let all = vec![(0, 20)];
        let takes = |position| [1, 2, 6, 7].contains(&position);
        // No modifier: select the swept, clear the rest.
        assert_eq!(swept(rows.clone(), all.clone(), takes), rows);
        // Ctrl: select the swept, keep the rest.
        assert_eq!(swept(rows.clone(), rows.clone(), takes), rows);
        // Shift, and Ctrl+Shift: take the swept out.
        assert_eq!(swept(vec![], rows.clone(), takes), rows);
        // Shift over every tile.
        assert_eq!(swept(vec![], all.clone(), |_| true), all);
        // Less the ones it only brushed.
        assert_eq!(swept(rows, all, |at| at == 2 || at == 6), [(2, 1), (6, 1)]);
    }

    #[test]
    fn a_rubber_band_over_nothing_adds_nothing() {
        assert!(swept(vec![], vec![(0, 20)], |_| false).is_empty());
        assert!(swept(vec![(3, 2)], vec![(0, 20)], |_| false).is_empty());
        assert!(swept(vec![], vec![], |_| true).is_empty());
    }

    #[test]
    fn a_run_of_the_list_is_the_items_in_it() {
        // Two folders and three fillers in a row of five, then items.
        let spaced = Spaced::new(2, 10, 5);
        assert_eq!(items_at(spaced, &[(5, 3)]), [(2, 4)]);
        // Folders and fillers alone are nothing, and are passed over at a run's start.
        assert!(items_at(spaced, &[(0, 2), (2, 3), (1, 4)]).is_empty());
        assert_eq!(items_at(spaced, &[(1, 6)]), [(2, 3)]);
        assert_eq!(
            items_at(spaced, &[(1, 2), (6, 2), (11, 2)]),
            [(3, 4), (8, 9)]
        );
        // The last row has room after its last tile, at 14.
        assert_eq!(items_at(spaced, &[(13, 4)]), [(10, 11)]);
        assert!(items_at(spaced, &[(15, 2)]).is_empty());
        // With no folders they are the same.
        assert_eq!(items_at(Spaced::new(0, 10, 5), &[(0, 10)]), [(0, 9)]);
    }

    #[test]
    fn the_cores_runs_are_past_the_fillers_in_the_list() {
        let spaced = Spaced::new(2, 10, 5);
        let run = |first, count| Run { first, count };
        assert_eq!(list_runs(spaced, &[run(2, 1), run(5, 3)]), [(5, 1), (8, 3)]);
        // There and back.
        for (first, last) in items_at(spaced, &[(5, 1), (8, 3)]) {
            let list = list_runs(spaced, &[run(first, last - first + 1)]);
            assert_eq!(items_at(spaced, &list), [(first, last)]);
        }
        assert_eq!(list_runs(Spaced::new(0, 9, 5), &[run(3, 4)]), [(3, 4)]);
    }
}
