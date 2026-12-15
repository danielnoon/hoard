//! The menus of a tile (docs/design/gnome-screens.md, The tile's menu): an item's, and a
//! folder's, which has Open alone until M3 adds its actions.

use gtk::gio;

use crate::strings;

/// The actions' group, installed on the grid.
pub const GROUP: &str = "tile";

/// A menu item that runs `action`, showing `accel` beside its label.
pub fn menu_item(label: &str, action: &str, accel: Option<&str>) -> gio::MenuItem {
    let item = gio::MenuItem::new(Some(label), Some(action));
    if let Some(accel) = accel {
        use gtk::prelude::ToVariant;
        item.set_attribute_value("accel", Some(&accel.to_variant()));
    }
    item
}

/// An item's menu: Open and Details, then Copy and Open in Another App.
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
    menu
}

/// A folder's menu: Open alone.
pub fn folder() -> gio::Menu {
    let menu = gio::Menu::new();
    menu.append_item(&menu_item(strings::open(), "tile.open", None));
    menu
}
