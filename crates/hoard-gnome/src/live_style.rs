//! The development copy's live `style.css`: the file in the source folder is loaded over
//! the bundled one and again whenever it changes (docs/design/gnome.md, Development
//! copy).

use gtk::gio::{self, prelude::*};

/// The stylesheet in the source folder, a path compiled in.
const PATH: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/resources/style.css");

/// Loads the source folder's `style.css` over the bundled one and watches it. The
/// monitor lives as long as the app. A file that is missing or does not parse leaves the
/// bundled styles, with one line on stderr.
pub fn start() {
    let Some(display) = gtk::gdk::Display::default() else {
        return;
    };
    let provider = gtk::CssProvider::new();
    provider.connect_parsing_error(|_, section, error| {
        eprintln!(
            "hoard-gnome: {PATH}: {} (line {})",
            error,
            section.start_location().lines() + 1
        );
    });
    gtk::style_context_add_provider_for_display(
        &display,
        &provider,
        gtk::STYLE_PROVIDER_PRIORITY_APPLICATION + 1,
    );
    load(&provider);
    let file = gio::File::for_path(PATH);
    match file.monitor_file(gio::FileMonitorFlags::NONE, gio::Cancellable::NONE) {
        Ok(monitor) => {
            monitor.connect_changed(move |_, _, _, event| {
                use gio::FileMonitorEvent::{Changed, ChangesDoneHint, Created};
                if matches!(event, ChangesDoneHint | Changed | Created) {
                    load(&provider);
                }
            });
            // Kept alive for the app's life.
            std::mem::forget(monitor);
        }
        Err(error) => eprintln!("hoard-gnome: cannot watch {PATH}: {error}"),
    }
}

fn load(provider: &gtk::CssProvider) {
    if !std::path::Path::new(PATH).is_file() {
        eprintln!("hoard-gnome: {PATH} is missing; the bundled styles stay");
        return;
    }
    provider.load_from_path(PATH);
}
