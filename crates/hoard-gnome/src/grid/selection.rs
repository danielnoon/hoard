//! The grid view's selection model (docs/design/gnome.md, Grid): it holds no selection,
//! and answers GTK from the one the core's grid holds. Of what GTK asks to change it
//! takes the rubber band alone; every other way of selecting is the page's.

use std::cell::OnceCell;
use std::sync::Arc;

use gtk::prelude::*;
use gtk::subclass::prelude::*;
use gtk::{gio, glib};
use hoard_core::grid::{GridModel, GridState, Run};
use hoard_core::shell::{Abilities, Place};

use super::model::{GridListModel, Spaced};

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

/// The runs of list positions, `(first, count)`, that a rubber band swept, from the two
/// sets GTK gives on its release in a list of `n_items`: what is selected of `mask`. With
/// no modifier or with Ctrl the swept are `selected`; with Shift, which would take them
/// out, `selected` is empty and they are the mask. With no modifier the mask is
/// everything, so nothing selected of everything is a sweep of nothing, unless tiles were
/// `touched`: then Shift swept them all.
pub fn swept(
    selected: Vec<(u32, u32)>,
    mask: Vec<(u32, u32)>,
    n_items: u32,
    touched: bool,
) -> Vec<(u32, u32)> {
    if !selected.is_empty() {
        selected
    } else if mask == [(0, n_items)] && !touched {
        Vec::new()
    } else {
        mask
    }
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

mod imp {
    use super::*;

    #[derive(Default)]
    pub struct GridSelection {
        pub list: OnceCell<GridListModel>,
        pub grid: OnceCell<Arc<GridModel>>,
        /// The view, which marks the tiles a rubber band touches as active.
        pub view: glib::WeakRef<gtk::GridView>,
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

        /// Whether a rubber band touches a tile now.
        fn touches(&self) -> bool {
            let mut at = self.view.upgrade().and_then(|view| view.first_child());
            while let Some(tile) = at {
                if tile.state_flags().contains(gtk::StateFlags::ACTIVE) {
                    return true;
                }
                at = tile.next_sibling();
            }
            false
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

        /// The rubber band's alone. It adds what was swept, whatever the modifier.
        fn set_selection(&self, selected: &gtk::Bitset, mask: &gtk::Bitset) -> bool {
            let n_items = self.n_items();
            let swept = swept(
                runs_of(selected, n_items),
                runs_of(mask, n_items),
                n_items,
                self.touches(),
            );
            let items = items_at(self.list().spaced(), &swept);
            for &(first, last) in &items {
                self.grid().select(first, last, true);
            }
            !items.is_empty()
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

    /// The view the model is given to.
    pub fn set_view(&self, view: &gtk::GridView) {
        self.imp().view.set(Some(view));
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

    #[test]
    fn a_rubber_band_adds_what_it_swept_whatever_the_modifier() {
        let rows = vec![(1, 2), (6, 2)];
        let all = vec![(0, 20)];
        // No modifier: select the swept, clear the rest.
        assert_eq!(swept(rows.clone(), all.clone(), 20, true), rows);
        // Ctrl: select the swept, keep the rest.
        assert_eq!(swept(rows.clone(), rows.clone(), 20, true), rows);
        // Shift, and Ctrl+Shift: take the swept out.
        assert_eq!(swept(vec![], rows.clone(), 20, true), rows);
        // Shift over every tile.
        assert_eq!(swept(vec![], all.clone(), 20, true), all);
    }

    #[test]
    fn a_rubber_band_over_nothing_adds_nothing() {
        assert!(swept(vec![], vec![(0, 20)], 20, false).is_empty());
        assert!(swept(vec![], vec![], 20, false).is_empty());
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
