//! The menus of a tile (docs/design/gnome-screens.md, The tile's menu): an item's, and a
//! folder's, which has Open alone until M3 adds its actions.

use gtk::gio;
use gtk::prelude::*;
use hoard_core::grid::Tile;

use crate::item_states::StateActions;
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

/// Mark as Triaged, the marks of sensitivity, Move to Trash, Restore and Delete
/// Permanently of the group `group`. With `offered`, those it offers; without, all, each
/// there only while its action is enabled.
pub fn state_section(group: &str, offered: Option<StateActions>) -> gio::Menu {
    let section = gio::Menu::new();
    for (label, action, accel, there) in [
        (
            strings::mark_as_triaged(),
            "triage",
            Some("<Control>m"),
            offered.is_none_or(|offered| offered.triage),
        ),
        (
            strings::mark_as_sensitive(),
            "mark-sensitive",
            None,
            offered.is_none_or(|offered| offered.mark_sensitive),
        ),
        (
            strings::mark_as_sensitive_asking(),
            "hide-as-sensitive",
            None,
            offered.is_none_or(|offered| offered.hide_as_sensitive),
        ),
        (
            strings::mark_as_not_sensitive(),
            "mark-not-sensitive",
            None,
            offered.is_none_or(|offered| offered.mark_not_sensitive),
        ),
        (
            strings::move_to_trash(),
            "trash",
            Some("Delete"),
            offered.is_none_or(|offered| offered.trash),
        ),
        (
            strings::restore(),
            "restore",
            None,
            offered.is_none_or(|offered| offered.restore),
        ),
        (
            strings::delete_permanently(),
            "delete",
            Some("Delete"),
            offered.is_none_or(|offered| offered.delete),
        ),
    ] {
        if !there {
            continue;
        }
        let item = menu_item(label, &format!("{group}.{action}"), accel);
        if offered.is_none() {
            item.set_attribute_value("hidden-when", Some(&"action-disabled".to_variant()));
        }
        section.append_item(&item);
    }
    section
}

/// A selected tile's menu: what acts on the selection's state as `offered` now, alone.
pub fn selection(offered: StateActions) -> gio::Menu {
    let menu = gio::Menu::new();
    let acting = state_section(GROUP, Some(offered));
    if acting.n_items() > 0 {
        menu.append_section(None, &acting);
    }
    menu
}

/// An item's menu: Open and Details, then Copy and Open in Another App, with Open
/// Original in Another App when `has_original`, then what acts on its state as `offered`
/// now, and last Select when `select`: the popover keeps its former height when entries come
/// and go in a model it has, so each opening makes its own.
pub fn item(offered: StateActions, has_original: bool, select: bool) -> gio::Menu {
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
    if has_original {
        acting.append_item(&menu_item(
            strings::open_original_in_another_app(),
            "tile.open-original",
            None,
        ));
    }
    menu.append_section(None, &acting);
    let acting = state_section(GROUP, Some(offered));
    if acting.n_items() > 0 {
        menu.append_section(None, &acting);
    }
    if select {
        let selecting = gio::Menu::new();
        selecting.append_item(&menu_item(strings::select(), "tile.select", None));
        menu.append_section(None, &selecting);
    }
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
    Item {
        position: u64,
        id: String,
    },
    Folder {
        position: u64,
        id: i64,
    },
    /// A selected tile: the menu is the selection's, not the tile's.
    Selection {
        position: u64,
    },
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
            Target::Item { position, .. }
            | Target::Folder { position, .. }
            | Target::Selection { position } => *position,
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
                has_original: false,
                sensitive: false,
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

    /// The actions a menu names, section by section.
    fn actions(menu: &gio::Menu) -> Vec<Vec<String>> {
        (0..menu.n_items())
            .map(|at| {
                let section = menu.item_link(at, "section").expect("a section");
                (0..section.n_items())
                    .filter_map(|at| {
                        section
                            .item_attribute_value(at, "action", None)
                            .and_then(|action| action.get::<String>())
                    })
                    .collect()
            })
            .collect()
    }

    #[test]
    fn an_items_menu_holds_what_is_offered_and_no_more() {
        let section = |triage, trash| {
            actions(&super::item(
                StateActions {
                    triage,
                    trash,
                    restore: false,
                    delete: false,
                    ..StateActions::default()
                },
                false,
                false,
            ))
            .into_iter()
            .skip(2)
            .collect::<Vec<_>>()
        };
        assert_eq!(
            section(true, true),
            [vec!["tile.triage".to_owned(), "tile.trash".to_owned()]]
        );
        assert_eq!(section(false, true), [vec!["tile.trash".to_owned()]]);
        assert!(section(false, false).is_empty());
        // In the Trash the last section is Restore, and Delete Permanently for an admin.
        let restore = StateActions {
            restore: true,
            ..StateActions::default()
        };
        assert_eq!(
            actions(&super::item(restore, false, false)).pop(),
            Some(vec!["tile.restore".to_owned()])
        );
        let admin = StateActions {
            delete: true,
            ..restore
        };
        assert_eq!(
            actions(&super::item(admin, false, false)).pop(),
            Some(vec!["tile.restore".to_owned(), "tile.delete".to_owned()])
        );
    }

    #[test]
    fn a_selected_tiles_menu_holds_the_selections_actions_alone_for_each_run_and_role() {
        use hoard_core::shell::Abilities;

        use crate::item_states::{Run, Sight, offered};
        use hoard_core::grid::SelectedSensitive;

        let role = |triage, delete| Abilities {
            add: false,
            make_collection: false,
            see_trash: triage,
            administer: false,
            edit: false,
            make_tags: false,
            triage,
            delete_for_good: delete,
        };
        let (editor, admin, viewer) = (role(true, false), role(true, true), role(false, false));
        for (run, who, expected) in [
            (Run::Inbox, editor, &["tile.triage", "tile.trash"][..]),
            (Run::Inbox, admin, &["tile.triage", "tile.trash"]),
            (Run::Elsewhere, editor, &["tile.trash"]),
            (Run::Elsewhere, admin, &["tile.trash"]),
            (Run::Trash, editor, &["tile.restore"]),
            (Run::Trash, admin, &["tile.restore", "tile.delete"]),
            (Run::Inbox, viewer, &[]),
            (Run::Elsewhere, viewer, &[]),
            (Run::Trash, viewer, &[]),
        ] {
            // Without the marks, which have a test of their own.
            let mut offered = offered(run, who, Sight::Sees, SelectedSensitive::None);
            offered.mark_sensitive = false;
            let menu = selection(offered);
            assert_eq!(actions(&menu).concat(), expected, "{run:?} {who:?}");
        }
    }

    #[test]
    fn the_marks_stand_between_mark_as_triaged_and_move_to_trash() {
        let all = StateActions {
            triage: true,
            trash: true,
            mark_sensitive: true,
            hide_as_sensitive: true,
            mark_not_sensitive: true,
            ..StateActions::default()
        };
        assert_eq!(
            actions(&selection(all)).concat(),
            [
                "tile.triage",
                "tile.mark-sensitive",
                "tile.hide-as-sensitive",
                "tile.mark-not-sensitive",
                "tile.trash"
            ]
        );
    }

    #[test]
    fn select_is_last_in_a_section_of_its_own_when_offered() {
        let trash = StateActions {
            trash: true,
            ..StateActions::default()
        };
        for offered in [trash, StateActions::default()] {
            let with = actions(&super::item(offered, true, true));
            let without = actions(&super::item(offered, true, false));
            assert_eq!(with.last(), Some(&vec!["tile.select".to_owned()]));
            assert_eq!(with[..with.len() - 1], without);
            assert!(!without.concat().contains(&"tile.select".to_owned()));
        }
    }

    #[test]
    fn open_original_is_there_only_for_an_item_with_one() {
        let acting = |has_original| {
            actions(&super::item(StateActions::default(), has_original, false))[1].clone()
        };
        assert_eq!(acting(false), ["tile.copy", "tile.open-with"]);
        assert_eq!(
            acting(true),
            ["tile.copy", "tile.open-with", "tile.open-original"]
        );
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
