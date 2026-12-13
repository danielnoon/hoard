//! Keyboard Shortcuts and About (docs/design/gnome-screens.md, Keyboard Shortcuts and
//! About).

use crate::{APP_ID, strings};

const WEBSITE: &str = "https://github.com/danielnoon/hoard";
const ISSUES: &str = "https://github.com/danielnoon/hoard/issues";

/// The Keyboard Shortcuts dialog. Each slice that adds a key adds it here.
pub fn shortcuts() -> adw::ShortcutsDialog {
    let general = adw::ShortcutsSection::new(Some(strings::shortcuts_general()));
    for (title, accelerator) in [
        (strings::shortcut_main_menu(), "F10"),
        (strings::shortcut_preferences(), "<Control>comma"),
        (strings::shortcut_sidebar(), "F9"),
        (strings::shortcut_shortcuts(), "<Control>question"),
        (strings::shortcut_close_window(), "<Control>w"),
        (strings::shortcut_quit(), "<Control>q"),
    ] {
        general.add(adw::ShortcutsItem::new(title, accelerator));
    }
    let library = adw::ShortcutsSection::new(Some(strings::shortcuts_library()));
    for (title, accelerator) in [
        (strings::shortcut_open(), "Return"),
        (strings::shortcut_back(), "<Alt>Left"),
        (strings::shortcut_forward(), "<Alt>Right"),
        (strings::shortcut_up(), "<Alt>Up"),
        (strings::shortcut_reload(), "F5 <Control>r"),
        (strings::shortcut_larger_tiles(), "<Control>plus"),
        (strings::shortcut_smaller_tiles(), "<Control>minus"),
    ] {
        library.add(adw::ShortcutsItem::new(title, accelerator));
    }
    let search = adw::ShortcutsSection::new(Some(strings::shortcuts_search()));
    for (title, accelerator) in [
        (strings::shortcut_search_here(), "<Control>f"),
        (strings::shortcut_search_everywhere(), "<Shift><Control>f"),
    ] {
        search.add(adw::ShortcutsItem::new(title, accelerator));
    }
    let dialog = adw::ShortcutsDialog::new();
    dialog.add(library);
    dialog.add(search);
    dialog.add(general);
    dialog
}

/// The About dialog; `details` is what its Troubleshooting page shows.
pub fn about(details: &str) -> adw::AboutDialog {
    let dialog = adw::AboutDialog::new();
    dialog.set_application_icon(APP_ID);
    dialog.set_application_name(strings::app_name());
    dialog.set_version(env!("CARGO_PKG_VERSION"));
    dialog.set_developer_name(strings::about_developers());
    dialog.set_website(WEBSITE);
    dialog.set_issue_url(ISSUES);
    dialog.set_license_type(gtk::License::Custom);
    dialog.set_license(strings::about_licence());
    dialog.set_debug_info(details);
    dialog
}
