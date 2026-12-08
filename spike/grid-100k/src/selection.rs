//! A multi-selection that is only a bitset of positions. Unlike GtkMultiSelection, it
//! never fetches items, so selecting a million positions keeps the model sparse.
//! (GtkMultiSelection fetches and holds every item whose selection changes, so it can
//! follow them across items-changed; gtkmultiselection.c, GTK 4.24.1.)

use crate::model::SparseModel;
use gtk::gio;
use gtk::glib;
use gtk::prelude::*;
use gtk::subclass::prelude::*;
use std::cell::RefCell;

mod imp {
    use super::*;

    pub struct BitsetSelection {
        pub model: RefCell<Option<SparseModel>>,
        pub selected: RefCell<gtk::Bitset>,
    }

    impl Default for BitsetSelection {
        fn default() -> Self {
            BitsetSelection {
                model: RefCell::new(None),
                selected: RefCell::new(gtk::Bitset::new_empty()),
            }
        }
    }

    #[glib::object_subclass]
    impl ObjectSubclass for BitsetSelection {
        const NAME: &'static str = "SpikeBitsetSelection";
        type Type = super::BitsetSelection;
        type Interfaces = (gio::ListModel, gtk::SelectionModel);
    }

    impl ObjectImpl for BitsetSelection {}

    impl ListModelImpl for BitsetSelection {
        fn item_type(&self) -> glib::Type {
            crate::model::TileItem::static_type()
        }

        fn n_items(&self) -> u32 {
            self.model.borrow().as_ref().map_or(0, |m| m.n_items())
        }

        fn item(&self, position: u32) -> Option<glib::Object> {
            self.model.borrow().as_ref().and_then(|m| m.item(position))
        }
    }

    impl SelectionModelImpl for BitsetSelection {
        fn is_selected(&self, position: u32) -> bool {
            self.selected.borrow().contains(position)
        }

        fn selection_in_range(&self, _position: u32, _n_items: u32) -> gtk::Bitset {
            self.selected.borrow().copy()
        }

        fn set_selection(&self, selected: &gtk::Bitset, mask: &gtk::Bitset) -> bool {
            // changes = (current XOR selected) AND mask, as GTK computes it.
            let changes = {
                let cur = self.selected.borrow();
                let a = selected.copy();
                a.difference(&cur);
                a.intersect(mask);
                a
            };
            {
                let cur = self.selected.borrow_mut();
                cur.subtract(mask);
                let add = selected.copy();
                add.intersect(mask);
                cur.union(&add);
                let n = self.n_items();
                if !cur.is_empty() && cur.maximum() >= n {
                    cur.remove_range_closed(n, cur.maximum());
                }
            }
            if !changes.is_empty() {
                let (min, max) = (changes.minimum(), changes.maximum());
                self.obj().selection_changed(min, max - min + 1);
            }
            true
        }
    }
}

glib::wrapper! {
    pub struct BitsetSelection(ObjectSubclass<imp::BitsetSelection>)
        @implements gio::ListModel, gtk::SelectionModel;
}

impl BitsetSelection {
    pub fn new(model: &SparseModel) -> Self {
        let obj: Self = glib::Object::new();
        obj.set_model(model);
        obj
    }

    pub fn set_model(&self, model: &SparseModel) {
        let old = self.n_items();
        self.imp().model.replace(Some(model.clone()));
        self.imp().selected.replace(gtk::Bitset::new_empty());
        self.items_changed(0, old, model.n_items());
    }
}
