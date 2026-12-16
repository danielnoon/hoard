//! Preferences: the background switches, the viewer's scroll wheel and the library's
//! status and location
//! (docs/design/gnome-screens.md, Preferences).

use std::cell::Cell;
use std::path::Path;
use std::rc::Rc;

use adw::prelude::*;

use crate::background::Switches;
use crate::sharing;
use crate::strings;
use crate::supervisor::LibraryState;
use crate::viewer::wheel::ScrollWheel;

/// What the library's Status row says, and whether it offers Start Again.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Status {
    Starting,
    Running,
    Stopped,
}

impl Status {
    /// None for a state that leaves the row as it is.
    fn of(state: &LibraryState) -> Option<Status> {
        match state {
            LibraryState::Starting { .. } => Some(Status::Starting),
            LibraryState::Ready => Some(Status::Running),
            LibraryState::Stopped | LibraryState::CouldNotStart(_) => Some(Status::Stopped),
            LibraryState::Quitting => None,
        }
    }

    fn text(self) -> &'static str {
        match self {
            Status::Starting => strings::status_starting(),
            Status::Running => strings::status_running(),
            Status::Stopped => strings::status_stopped(),
        }
    }
}

/// The open Preferences dialog and the rows that change.
pub struct Preferences {
    dialog: adw::PreferencesDialog,
    background: adw::PreferencesGroup,
    run: adw::SwitchRow,
    at_login: adw::SwitchRow,
    status: adw::ActionRow,
    share: adw::ActionRow,
    start_again: gtk::Button,
    /// True while the app sets the switches, so that their handlers stay quiet.
    setting: Rc<Cell<bool>>,
}

impl Preferences {
    /// Builds the dialog. `on_run` and `on_at_login` are called when a person flips the
    /// switch, `try_again` by Start Again, `on_share` by the Share With Other Devices
    /// row; `location` is the library's directory. `scroll_wheel` is what the viewer's
    /// wheel does now, and `on_scroll_wheel` is called when a person chooses another.
    pub fn new(
        on_run: impl Fn(bool) + 'static,
        on_at_login: impl Fn(bool) + 'static,
        try_again: impl Fn() + 'static,
        on_share: impl Fn() + 'static,
        scroll_wheel: ScrollWheel,
        on_scroll_wheel: impl Fn(ScrollWheel) + 'static,
        location: &Path,
    ) -> Preferences {
        let setting = Rc::new(Cell::new(false));
        let switch = |title: &str, subtitle: &str, handler: Box<dyn Fn(bool)>| {
            let row = adw::SwitchRow::builder()
                .title(title)
                .subtitle(subtitle)
                .build();
            let setting = setting.clone();
            row.connect_active_notify(move |row| {
                if !setting.get() {
                    handler(row.is_active());
                }
            });
            row
        };
        let run = switch(
            strings::run_in_background(),
            strings::run_in_background_subtitle(),
            Box::new(on_run),
        );
        let at_login = switch(
            strings::start_at_login(),
            strings::start_at_login_subtitle(),
            Box::new(on_at_login),
        );
        let background = adw::PreferencesGroup::builder()
            .title(strings::preferences_background())
            .build();
        background.add(&run);
        background.add(&at_login);

        const MODES: [ScrollWheel; 2] = [ScrollWheel::Items, ScrollWheel::Zoom];
        let wheel = adw::ComboRow::builder()
            .title(strings::scroll_wheel())
            .model(&gtk::StringList::new(&[
                strings::scroll_wheel_items(),
                strings::scroll_wheel_zoom(),
            ]))
            .selected(
                MODES
                    .iter()
                    .position(|mode| *mode == scroll_wheel)
                    .unwrap_or(0) as u32,
            )
            .build();
        wheel.connect_selected_notify(move |row| {
            if let Some(mode) = MODES.get(row.selected() as usize) {
                on_scroll_wheel(*mode);
            }
        });
        let viewer = adw::PreferencesGroup::builder()
            .title(strings::preferences_viewer())
            .build();
        viewer.add(&wheel);

        let status = adw::ActionRow::builder()
            .title(strings::library_status())
            .css_classes(["property"])
            .build();
        let start_again = gtk::Button::builder()
            .label(strings::start_again())
            .valign(gtk::Align::Center)
            .visible(false)
            .build();
        start_again.connect_clicked(move |_| try_again());
        status.add_suffix(&start_again);

        let dialog = adw::PreferencesDialog::builder()
            .title(strings::preferences())
            .search_enabled(false)
            .build();
        let copy = gtk::Button::builder()
            .icon_name("edit-copy-symbolic")
            .tooltip_text(strings::copy())
            .valign(gtk::Align::Center)
            .css_classes(["flat"])
            .build();
        let location = location.to_string_lossy().into_owned();
        copy.connect_clicked({
            let (dialog, location) = (dialog.clone(), location.clone());
            move |_| {
                dialog.clipboard().set_text(&location);
                dialog.add_toast(adw::Toast::new(strings::location_copied()));
            }
        });
        let location_row = adw::ActionRow::builder()
            .title(strings::library_location())
            .subtitle(glib_escape(&location))
            .subtitle_selectable(true)
            .css_classes(["property"])
            .build();
        location_row.add_suffix(&copy);

        let share = adw::ActionRow::builder()
            .title(strings::share_with_other_devices())
            .subtitle(sharing::row_subtitle(false, &[]))
            .activatable(true)
            .build();
        share.add_suffix(&gtk::Image::from_icon_name("go-next-symbolic"));
        share.connect_activated(move |_| on_share());

        let library = adw::PreferencesGroup::builder()
            .title(strings::preferences_library())
            .build();
        library.add(&status);
        library.add(&location_row);
        library.add(&share);

        let page = adw::PreferencesPage::new();
        page.add(&background);
        page.add(&viewer);
        page.add(&library);
        dialog.add(&page);
        Preferences {
            dialog,
            background,
            run,
            at_login,
            status,
            share,
            start_again,
            setting,
        }
    }

    pub fn dialog(&self) -> &adw::PreferencesDialog {
        &self.dialog
    }

    /// Shows `switches` without calling the handlers.
    pub fn show_switches(&self, switches: &Switches) {
        self.setting.set(true);
        for (row, switch) in [
            (&self.run, switches.run),
            (&self.at_login, switches.at_login),
        ] {
            row.set_active(switch.active);
            row.set_sensitive(switch.sensitive);
        }
        self.setting.set(false);
        self.background
            .set_description(switches.refused_note.then(strings::background_refused));
    }

    /// Shows whether sharing is `on` and where, in the Share With Other Devices row.
    pub fn show_sharing(&self, on: bool, addresses: &[String]) {
        self.share
            .set_subtitle(&gtk::glib::markup_escape_text(&sharing::row_subtitle(
                on, addresses,
            )));
    }

    /// Shows the Share With Other Devices row only while it can be used.
    pub fn show_share_row(&self, available: bool) {
        self.share.set_visible(available);
    }

    /// Shows the library's status for `state`.
    pub fn draw(&self, state: &LibraryState) {
        let Some(status) = Status::of(state) else {
            return;
        };
        self.status.set_subtitle(status.text());
        self.start_again.set_visible(status == Status::Stopped);
    }
}

/// `text` as markup: a path may hold `&` or `<`.
fn glib_escape(text: &str) -> String {
    gtk::glib::markup_escape_text(text).into()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::supervisor::Failure;

    #[test]
    fn each_state_has_its_status() {
        let status = |state| Status::of(&state).map(Status::text);
        assert_eq!(
            status(LibraryState::Starting { shown: false }),
            Some("Starting")
        );
        assert_eq!(
            status(LibraryState::Starting { shown: true }),
            Some("Starting")
        );
        assert_eq!(status(LibraryState::Ready), Some("Running"));
        assert_eq!(status(LibraryState::Stopped), Some("Stopped"));
        assert_eq!(
            status(LibraryState::CouldNotStart(Failure::Other)),
            Some("Stopped")
        );
        assert_eq!(status(LibraryState::Quitting), None);
    }
}
