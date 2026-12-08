//! A sparse list model: N positions, item objects created only when GTK asks for one.
//!
//! Objects are tracked weakly, so a position keeps the same object for as long as anyone
//! (GTK's bound tiles, the selection model) holds it, and nothing is kept otherwise.

use gtk::gio;
use gtk::glib;
use gtk::prelude::*;
use gtk::subclass::prelude::*;
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};

/// Item objects currently alive.
pub static ITEMS_ALIVE: AtomicUsize = AtomicUsize::new(0);
/// Calls to `ListModel::item` since start.
pub static GET_ITEM_CALLS: AtomicU64 = AtomicU64::new(0);

mod item_imp {
    use super::*;

    #[derive(Default)]
    pub struct TileItem {
        pub position: Cell<u32>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for TileItem {
        const NAME: &'static str = "SpikeTileItem";
        type Type = super::TileItem;
    }

    impl ObjectImpl for TileItem {
        fn constructed(&self) {
            self.parent_constructed();
            ITEMS_ALIVE.fetch_add(1, Ordering::Relaxed);
        }
    }

    impl Drop for TileItem {
        fn drop(&mut self) {
            ITEMS_ALIVE.fetch_sub(1, Ordering::Relaxed);
        }
    }
}

glib::wrapper! {
    pub struct TileItem(ObjectSubclass<item_imp::TileItem>);
}

impl TileItem {
    fn new(position: u32) -> Self {
        let obj: Self = glib::Object::new();
        obj.imp().position.set(position);
        obj
    }

    pub fn position(&self) -> u32 {
        self.imp().position.get()
    }
}

mod model_imp {
    use super::*;

    #[derive(Default)]
    pub struct SparseModel {
        pub n: Cell<u32>,
        pub items: RefCell<HashMap<u32, glib::WeakRef<TileItem>>>,
        /// Map size after the last prune; the next prune waits until it doubles.
        pub pruned_at: Cell<usize>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for SparseModel {
        const NAME: &'static str = "SpikeSparseModel";
        type Type = super::SparseModel;
        type Interfaces = (gio::ListModel,);
    }

    impl ObjectImpl for SparseModel {}

    impl ListModelImpl for SparseModel {
        fn item_type(&self) -> glib::Type {
            TileItem::static_type()
        }

        fn n_items(&self) -> u32 {
            self.n.get()
        }

        fn item(&self, position: u32) -> Option<glib::Object> {
            GET_ITEM_CALLS.fetch_add(1, Ordering::Relaxed);
            if position >= self.n.get() {
                return None;
            }
            let mut items = self.items.borrow_mut();
            if let Some(item) = items.get(&position).and_then(|w| w.upgrade()) {
                return Some(item.upcast());
            }
            if items.len() > 8192.max(self.pruned_at.get() * 2) {
                items.retain(|_, w| w.upgrade().is_some());
                self.pruned_at.set(items.len());
            }
            let item = TileItem::new(position);
            items.insert(position, item.downgrade());
            Some(item.upcast())
        }
    }
}

glib::wrapper! {
    pub struct SparseModel(ObjectSubclass<model_imp::SparseModel>)
        @implements gio::ListModel;
}

impl SparseModel {
    pub fn new(n: u32) -> Self {
        let obj: Self = glib::Object::new();
        obj.imp().n.set(n);
        obj
    }
}
