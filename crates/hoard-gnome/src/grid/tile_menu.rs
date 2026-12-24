//! The menus of a tile (docs/design/gnome-screens.md, The tile's menu): an item's, and a
//! folder's, which has Open alone until M3 adds its actions.

use gtk::gio;
use gtk::prelude::ToVariant;
use hoard_core::grid::Tile;

use crate::strings;

/// The actions' group, installed on the grid.
pub const GROUP: &str = "tile";

/// A menu item that runs `action`, showing `accel` beside its label.
pub fn menu_item(label: &str, action: &str, accel: Option<&str>) -> gio::MenuItem {
    let item = gio::MenuItem::new(Some(label), Some(action));
    if let Some(accel) = accel {
        item.set_attribute_value("accel", Some(&accel.to_variant()));
    }
    item
}

/// Mark as Triaged and Move to Trash of the group `group`, each there only while its
/// action is enabled.
pub fn state_section(group: &str) -> gio::Menu {
    let section = gio::Menu::new();
    for (label, action, accel) in [
        (strings::mark_as_triaged(), "triage", "<Control>m"),
        (strings::move_to_trash(), "trash", "Delete"),
    ] {
        let item = menu_item(label, &format!("{group}.{action}"), Some(accel));
        item.set_attribute_value("hidden-when", Some(&"action-disabled".to_variant()));
        section.append_item(&item);
    }
    section
}

/// An item's menu: Open and Details, then Copy and Open in Another App, then what acts
/// on its state.
pub fn item() -> gio::Menu {
    let menu = gio::Menu::new();
    let opening = gio::Menu::new();
    opening.append_item(&menu_item(strings::open(), "tile.open", None));
    opening.append_item(&menu_item(
        strings::details(),
        "tile.details",
        Some("<Alt>Return"),
    ));
    menu.append_section(None, &opening);
    let acting = gio::Menu::new();
    acting.append_item(&menu_item(strings::copy(), "tile.copy", Some("<Control>c")));
    acting.append_item(&menu_item(
        strings::open_in_another_app(),
        "tile.open-with",
        None,
    ));
    menu.append_section(None, &acting);
    menu.append_section(None, &state_section(GROUP));
    menu
}

/// A folder's menu: Open alone.
pub fn folder() -> gio::Menu {
    let menu = gio::Menu::new();
    menu.append_item(&menu_item(strings::open(), "tile.open", None));
    menu
}

/// Whether `key` is left to the tile's menu while it is open: every key but Escape, which
/// the grid's own handler lets through to close it as well as the menu.
pub fn left_to_menu(menu_open: bool, key: gtk::gdk::Key) -> bool {
    menu_open && key != gtk::gdk::Key::Escape
}

/// What an open menu is for: the tile it opened on, kept as it was then. A quiet reload
/// can put another item at its position, and the menu's actions are for this one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Target {
    Item { position: u64, id: String },
    Folder { position: u64, id: i64 },
}

impl Target {
    /// The target of the menu of `tile` at `position`; none for a tile that is not
    /// loaded.
    pub fn of(position: u64, tile: &Tile) -> Option<Target> {
        match tile {
            Tile::Item { item } => Some(Target::Item {
                position,
                id: item.id.clone(),
            }),
            Tile::Child { child } => Some(Target::Folder {
                position,
                id: child.id,
            }),
            Tile::Waiting => None,
        }
    }

    pub fn position(&self) -> u64 {
        match self {
            Target::Item { position, .. } | Target::Folder { position, .. } => *position,
        }
    }

    /// Whether `tile`, what is now at the target's position, is still the target.
    pub fn is_still(&self, tile: &Tile) -> bool {
        Target::of(self.position(), tile).as_ref() == Some(self)
    }
}

#[cfg(test)]
mod tests {
    use hoard_core::grid::{ChildKind, GridChild, GridItem, ItemKind};

    use super::*;

    fn item(id: &str) -> Tile {
        Tile::Item {
            item: GridItem {
                id: id.to_owned(),
                kind: ItemKind::Image,
                title: None,
                duration_ms: None,
                page_count: 0,
                thumbnail: None,
                sort_value: None,
            },
        }
    }

    fn folder(id: i64) -> Tile {
        Tile::Child {
            child: GridChild {
                id,
                name: "f".to_owned(),
                kind: ChildKind::Regular,
                item_count: None,
            },
        }
    }

    #[test]
    fn an_open_menu_has_every_key_but_escape() {
        use gtk::gdk::Key;
        assert!(left_to_menu(true, Key::a));
        assert!(left_to_menu(true, Key::Down));
        assert!(left_to_menu(true, Key::Return));
        assert!(!left_to_menu(true, Key::Escape));
        assert!(!left_to_menu(false, Key::a));
    }

    #[test]
    fn the_menu_holds_the_tile_it_opened_on() {
        assert_eq!(
            Target::of(3, &item("a")),
            Some(Target::Item {
                position: 3,
                id: "a".to_owned()
            })
        );
        assert_eq!(
            Target::of(1, &folder(9)),
            Some(Target::Folder { position: 1, id: 9 })
        );
        assert_eq!(Target::of(0, &Tile::Waiting), None);
    }

    #[test]
    fn a_reload_that_puts_another_item_there_is_not_the_target() {
        let target = Target::of(3, &item("a")).unwrap();
        assert!(target.is_still(&item("a")));
        assert!(!target.is_still(&item("b")));
        assert!(!target.is_still(&folder(1)));
        assert!(!target.is_still(&Tile::Waiting));
    }
}
