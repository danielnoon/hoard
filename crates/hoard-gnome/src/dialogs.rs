//! Keyboard Shortcuts and About (docs/design/gnome-screens.md, Keyboard Shortcuts and
//! About).

use crate::{profile, strings};

const WEBSITE: &str = "https://github.com/danielnoon/hoard";
const ISSUES: &str = "https://github.com/danielnoon/hoard/issues";

/// The Keyboard Shortcuts dialog. Each slice that adds a key adds it here. `edit` is
/// whether the user may edit items, which Add Tags is for; `triage` whether they may
/// triage, which Move to Trash and Mark as Triaged are for; `delete` whether they may
/// delete for good, which Delete does in the Trash. `select` is whether
/// they may select items, which the section Selection is for.
pub fn shortcuts(edit: bool, triage: bool, delete: bool, select: bool) -> adw::ShortcutsDialog {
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
    library.add(item(
        strings::shortcut_move_focus(),
        "Left Right Up Down",
        strings::shortcut_move_focus_pages(),
    ));
    for (title, accelerator) in [
        (strings::shortcut_first(), "Home"),
        (strings::shortcut_last(), "End"),
        (strings::shortcut_open(), "Return"),
        (strings::shortcut_open_with_details(), "<Alt>Return"),
        (strings::shortcut_tile_menu(), "<Shift>F10 Menu"),
        (strings::shortcut_copy(), "<Control>c"),
        (strings::shortcut_add_files(), "<Control>o"),
        (strings::shortcut_add_with_options(), "<Shift><Control>o"),
        (strings::shortcut_new_collection(), "<Shift><Control>n"),
        (strings::shortcut_paste(), "<Control>v"),
        (strings::shortcut_back(), "<Alt>Left"),
        (strings::shortcut_forward(), "<Alt>Right"),
        (strings::shortcut_up(), "<Alt>Up"),
        (strings::shortcut_reload(), "F5 <Control>r"),
        (strings::shortcut_larger_tiles(), "<Control>plus"),
        (strings::shortcut_smaller_tiles(), "<Control>minus"),
    ] {
        library.add(adw::ShortcutsItem::new(title, accelerator));
    }
    if triage {
        add_state_keys(&library, delete);
    }
    let search = adw::ShortcutsSection::new(Some(strings::shortcuts_search()));
    search.add(item(
        strings::shortcut_search_here(),
        "<Control>f",
        strings::shortcut_search_typing(),
    ));
    search.add(adw::ShortcutsItem::new(
        strings::shortcut_search_everywhere(),
        "<Shift><Control>f",
    ));
    let viewer = adw::ShortcutsSection::new(Some(strings::shortcuts_viewer()));
    // Page Up and Page Down are said in words: the dialog draws them by their GDK names.
    viewer.add(item(
        strings::shortcut_previous(),
        "Left",
        strings::shortcut_page_up(),
    ));
    viewer.add(item(
        strings::shortcut_next(),
        "Right",
        strings::shortcut_page_down(),
    ));
    for (title, accelerator) in [
        (strings::shortcut_first(), "Home"),
        (strings::shortcut_last(), "End"),
        (strings::shortcut_zoom_in(), "<Control>plus"),
        (strings::shortcut_zoom_out(), "<Control>minus"),
        (strings::shortcut_best_fit(), "<Control>0"),
        (strings::shortcut_full_size(), "<Control>1"),
        (strings::shortcut_fullscreen(), "F11"),
        (strings::shortcut_details(), "F9"),
        (strings::shortcut_copy(), "<Control>c"),
        (strings::shortcut_back(), "Escape <Alt>Left"),
    ] {
        viewer.add(adw::ShortcutsItem::new(title, accelerator));
    }
    if edit {
        viewer.add(adw::ShortcutsItem::new(
            strings::shortcut_add_tags(),
            "<Control>t",
        ));
    }
    if triage {
        add_state_keys(&viewer, delete);
    }
    let media = adw::ShortcutsSection::new(Some(strings::shortcuts_media()));
    for (title, accelerator) in [
        (strings::shortcut_play_pause(), "space"),
        (strings::shortcut_seek_back(), "Left"),
        (strings::shortcut_seek_forward(), "Right"),
        (strings::shortcut_volume_up(), "Up"),
        (strings::shortcut_volume_down(), "Down"),
        (strings::shortcut_mute(), "m"),
        (strings::shortcut_fullscreen(), "f F11"),
    ] {
        media.add(adw::ShortcutsItem::new(title, accelerator));
    }
    let dialog = adw::ShortcutsDialog::new();
    dialog.add(library);
    let selection = selection_keys(select, edit);
    if !selection.is_empty() {
        let section = adw::ShortcutsSection::new(Some(strings::shortcuts_selection()));
        for (title, accelerator) in selection {
            section.add(adw::ShortcutsItem::new(title, accelerator));
        }
        dialog.add(section);
    }
    dialog.add(search);
    dialog.add(viewer);
    dialog.add(media);
    dialog.add(general);
    dialog
}

/// The rows of the section Selection, none for someone who may not select; those of the
/// details for someone who may edit items.
fn selection_keys(select: bool, edit: bool) -> Vec<(&'static str, &'static str)> {
    if !select {
        return Vec::new();
    }
    let mut rows = vec![
        (strings::select(), "space"),
        (
            strings::shortcut_select_range(),
            "<Shift>Left <Shift>Right <Shift>Up <Shift>Down",
        ),
        (strings::select_all(), "<Control>a"),
        (strings::undo(), "<Control>z"),
        (strings::shortcut_stop_selecting(), "Escape"),
    ];
    if edit {
        rows.push((strings::shortcut_selection_details(), "F9"));
        rows.push((strings::shortcut_selection_tags(), "<Control>t"));
    }
    rows
}

/// A row with a line under its name.
fn item(title: &str, accelerator: &str, subtitle: &str) -> adw::ShortcutsItem {
    let item = adw::ShortcutsItem::new(title, accelerator);
    item.set_subtitle(subtitle);
    item
}

/// The two keys that act on an item's state, on a tile and in the viewer; with
/// `delete`, what Delete does in the Trash under Move to Trash.
fn add_state_keys(section: &adw::ShortcutsSection, delete: bool) {
    let trash = adw::ShortcutsItem::new(strings::move_to_trash(), "Delete");
    if delete {
        trash.set_subtitle(strings::shortcut_delete_in_trash());
    }
    section.add(trash);
    section.add(adw::ShortcutsItem::new(
        strings::mark_as_triaged(),
        "<Control>m",
    ));
}

/// The About dialog; `details` is what its Troubleshooting page shows.
pub fn about(details: &str) -> adw::AboutDialog {
    let dialog = adw::AboutDialog::new();
    dialog.set_application_icon(profile::ICON);
    dialog.set_application_name(strings::app_name());
    dialog.set_version(hoard_api::VERSION);
    dialog.set_developer_name(strings::about_developers());
    dialog.set_website(WEBSITE);
    dialog.set_issue_url(ISSUES);
    dialog.set_license_type(gtk::License::Custom);
    dialog.set_license(strings::about_licence());
    dialog.set_debug_info(details);
    dialog
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_keys_of_selecting_are_listed_for_whoever_may_select() {
        assert!(selection_keys(false, true).is_empty());
        let titles = |edit| -> Vec<_> {
            (selection_keys(true, edit).into_iter())
                .map(|(title, _)| title)
                .collect()
        };
        let mut all = vec![
            "Select",
            "Select a Range",
            "Select All",
            "Undo",
            "Stop Selecting",
        ];
        assert_eq!(titles(false), all);
        all.extend(["Details of the Selection", "Add Tags to the Selection"]);
        assert_eq!(titles(true), all);
    }
}
