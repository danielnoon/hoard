//! The Hoard GNOME app.

use adw::prelude::*;

/// User-facing text, generated from `strings/catalog.toml` by `cargo xtask strings`.
mod strings;

/// The application's id: the Flatpak's app id, the desktop file's name and the D-Bus name
/// that makes a second launch present the running window.
pub const APP_ID: &str = "dev.beaw.Hoard";

fn main() -> gtk::glib::ExitCode {
    let application = adw::Application::builder().application_id(APP_ID).build();
    application.connect_activate(activate);
    application.run()
}

/// Presents the app's window, building it on the first activation.
fn activate(application: &adw::Application) {
    if let Some(window) = application.active_window() {
        window.present();
        return;
    }
    let content = adw::ToolbarView::new();
    content.add_top_bar(&adw::HeaderBar::new());
    adw::ApplicationWindow::builder()
        .application(application)
        .title(strings::app_name())
        .default_width(1200)
        .default_height(760)
        .content(&content)
        .build()
        .present();
}

#[cfg(test)]
mod tests {
    use super::strings;

    #[test]
    fn generated_strings_fill_their_placeholders() {
        assert_eq!(strings::app_name(), "Hoard");
        assert_eq!(strings::core_version("1.2.3"), "hoard-core 1.2.3");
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
