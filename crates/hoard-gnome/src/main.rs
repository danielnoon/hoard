//! The Hoard GNOME app.

use std::ops::ControlFlow;

use adw::prelude::*;

// The bundled server's supervisor, as `crate::supervisor`.
use hoard_supervisor as supervisor;

use profile::Profile;

/// The app: the supervisor driven on the main loop, the core made over the socket.
mod application;

/// The rules of background running.
mod background;

/// Which build this is: the app, or the development copy.
mod profile;

/// The viewer of an item.
mod viewer;

/// A grid of a place.
mod grid;

/// Adding files: the choosers, the drop and the paste.
mod adding;

/// The tag entry: chips and a text field that suggests tags.
mod tag_entry;

/// The edits on their way, which quitting waits for.
mod pending;

/// Add With Options.
mod add_dialog;

/// New Collection: what it says and decides, and its dialog.
mod new_collection;
mod new_collection_dialog;

/// The header while items are being selected.
mod selection_header;

/// The words of the progress of adding, without GTK.
mod progress;

/// The progress of adding: the sidebar's foot, the header's button and the list.
mod progress_widgets;

/// Copy and Open in Another App, of the tile's menu and the viewer's.
mod item_actions;

// Moving an item to the Trash and marking one triaged.
mod item_states;

/// The same for a selection.
mod selection_actions;

/// Editing the tags of a selection (docs/design/gnome-screens.md).
mod selection_edits;

/// The pane of the details of a selection.
mod selection_details;

/// The bar under the grid while items are selected.
mod action_bar;

/// The window's toasts.
mod toasts;

/// An item's original, fetched into the app's cache.
mod originals;

/// Where the library, the store and the server program are.
mod paths;

/// Keyboard Shortcuts and About.
mod dialogs;

/// The Background portal.
mod portal;

/// Preferences.
mod preferences;

/// The add-a-device link as a QR code.
mod qr;

/// The rules and texts of sharing.
mod sharing;

/// Share With Other Devices.
mod share_dialog;

/// The bundled server as a child process.
mod server_process;

/// The app's own settings.
mod settings;

/// Places, history and the path bar's parts, with no GTK.
mod navigation;

/// The window's sidebar.
mod sidebar;

/// Search, with no widgets.
mod search;

/// The search entry's suggestions.
mod search_suggestions;

/// User-facing text, generated from `strings/catalog.toml` by `cargo xtask strings`.
mod strings;

/// The rows the tag entry's and the search's suggestions share.
mod suggestions;

/// The window.
mod window;

/// The development copy's live `style.css`.
mod live_style;

/// The application's id: the Flatpak's app id, the desktop file's name and the D-Bus name
/// that makes a second launch present the running window (the dev profile's has its own).
pub const APP_ID: &str = Profile::current().app_id();

fn main() -> gtk::glib::ExitCode {
    gtk::gio::resources_register_include!("hoard.gresource").expect("the app's resources");
    // Playback reads through the app's own `hoard://` element (decision 0065).
    if let Err(error) = gstreamer::init()
        .map_err(|error| error.to_string())
        .and_then(|()| viewer::source::register_element().map_err(|error| error.to_string()))
    {
        eprintln!("hoard-gnome: no playback: {error}");
    }
    let application = adw::Application::builder().application_id(APP_ID).build();
    // libadwaita derives the base path from the id; the icons and style.css stay under
    // the app's own.
    application.set_resource_base_path(Some(profile::RESOURCE_BASE_PATH));
    let app = application::App::new(&application);
    if Profile::current().background() {
        application.add_main_option(
            "background",
            gtk::glib::Char::from(0u8),
            gtk::glib::OptionFlags::NONE,
            gtk::glib::OptionArg::None,
            strings::option_background(),
            None,
        );
        // A running Hoard is left as it is; otherwise this one starts without a window.
        application.connect_handle_local_options({
            let app = app.clone();
            move |application, options| {
                if !options.contains("background") {
                    return ControlFlow::Continue(());
                }
                if application.register(gtk::gio::Cancellable::NONE).is_ok()
                    && application.is_remote()
                {
                    return ControlFlow::Break(gtk::glib::ExitCode::SUCCESS);
                }
                app.set_windowless();
                ControlFlow::Continue(())
            }
        });
    }
    application.connect_startup({
        let app = app.clone();
        move |_| {
            if Profile::current() == Profile::Devel {
                live_style::start();
            }
            app.install_actions();
        }
    });
    application.connect_activate(move |_| app.activate());
    application.run()
}

#[cfg(test)]
mod tests {
    use super::strings;

    #[test]
    fn generated_strings_fill_their_placeholders() {
        assert_eq!(strings::app_name(), "Hoard");
        assert_eq!(strings::upload_progress(3, 10), "3 of 10 files uploaded");
        assert_eq!(
            strings::server_disk_full(95),
            "The server's disk is 95% full"
        );
    }

    #[test]
    fn generated_plurals_choose_their_form_by_count() {
        assert_eq!(strings::items_selected(1), "One item selected");
        assert_eq!(strings::items_selected(0), "0 items selected");
        assert_eq!(strings::items_selected(2), "2 items selected");
        assert_eq!(strings::tag_added("cats", 1), "Added cats to one item");
        assert_eq!(strings::tag_added("cats", 7), "Added cats to 7 items");
    }
}
