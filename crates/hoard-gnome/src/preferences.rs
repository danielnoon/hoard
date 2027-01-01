//! Preferences: the background switches, the viewer's scroll wheel, the library's
//! status and location and the switch that shows sensitive items
//! (docs/design/gnome-screens.md, Preferences).

use std::cell::{Cell, RefCell};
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

/// The Show Sensitive Items switch: what the library last said, and what was asked of
/// it and not yet said. The app keeps it, not the dialog: one opened again while a
/// change is on its way shows it so.
#[derive(Debug, Default)]
pub struct SensitiveSwitch {
    granted: bool,
    shows: bool,
    asked: Option<bool>,
}

/// The switch's row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct SensitiveRow {
    /// The group is there only for someone who has been granted sensitive items.
    there: bool,
    on: bool,
    available: bool,
}

impl SensitiveSwitch {
    /// A state of the library says whether the person is `granted` sensitive items and
    /// whether this computer `shows` them.
    pub fn said(&mut self, granted: bool, shows: bool) {
        self.granted = granted;
        self.shows = shows;
        if !granted || self.asked == Some(shows) {
            self.asked = None;
        }
    }

    /// A person turned the switch `on` or off; whether the library is to be asked.
    fn pressed(&mut self, on: bool) -> bool {
        if self.asked.is_some() || on == self.shows {
            return false;
        }
        self.asked = Some(on);
        true
    }

    /// The library could not be asked, or refused.
    pub fn failed(&mut self) {
        self.asked = None;
    }

    fn row(&self) -> SensitiveRow {
        SensitiveRow {
            there: self.granted,
            on: self.asked.unwrap_or(self.shows),
            available: self.asked.is_none(),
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
    sensitive: adw::PreferencesGroup,
    show_sensitive: adw::SwitchRow,
    sensitive_switch: Rc<RefCell<SensitiveSwitch>>,
    /// True while the app sets the switches, so that their handlers stay quiet.
    setting: Rc<Cell<bool>>,
}

impl Preferences {
    /// Builds the dialog. `on_run` and `on_at_login` are called when a person flips the
    /// switch, `try_again` by Start Again, `on_share` by the Share With Other Devices
    /// row; `location` is the library's directory. `scroll_wheel` is what the viewer's
    /// wheel does now, and `on_scroll_wheel` is called when a person chooses another.
    /// `sensitive_switch` is the app's, and `on_show_sensitive` asks the library to show
    /// sensitive items here, or not.
    #[allow(
        clippy::too_many_arguments,
        reason = "each is one thing the caller has at hand, and a record of them would only be built to be taken apart"
    )]
    pub fn new(
        on_run: impl Fn(bool) + 'static,
        on_at_login: impl Fn(bool) + 'static,
        try_again: impl Fn() + 'static,
        on_share: impl Fn() + 'static,
        scroll_wheel: ScrollWheel,
        on_scroll_wheel: impl Fn(ScrollWheel) + 'static,
        sensitive_switch: Rc<RefCell<SensitiveSwitch>>,
        on_show_sensitive: impl Fn(bool) + 'static,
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

        let show_sensitive = switch(
            strings::show_sensitive_items(),
            strings::show_sensitive_items_subtitle(),
            Box::new({
                let state = sensitive_switch.clone();
                move |on| {
                    if state.borrow_mut().pressed(on) {
                        on_show_sensitive(on);
                    }
                }
            }),
        );
        // Unavailable from the press until the library has said.
        show_sensitive.connect_active_notify({
            let (state, setting) = (sensitive_switch.clone(), setting.clone());
            move |row| {
                if !setting.get() {
                    row.set_sensitive(state.borrow().row().available);
                }
            }
        });
        let sensitive = adw::PreferencesGroup::builder()
            .title(strings::preferences_sensitive())
            .visible(false)
            .build();
        sensitive.add(&show_sensitive);

        let page = adw::PreferencesPage::new();
        page.add(&background);
        page.add(&viewer);
        page.add(&library);
        page.add(&sensitive);
        dialog.add(&page);
        let preferences = Preferences {
            dialog,
            background,
            run,
            at_login,
            status,
            share,
            start_again,
            sensitive,
            show_sensitive,
            sensitive_switch,
            setting,
        };
        preferences.draw_sensitive();
        preferences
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

    /// The switch could not be changed: it has gone back, and the dialog says so.
    pub fn show_sensitive_failed(&self) {
        self.draw_sensitive();
        self.dialog
            .add_toast(adw::Toast::new(strings::could_not_change_sensitive()));
    }

    /// Draws the switch as the app has it.
    pub fn draw_sensitive(&self) {
        let row = self.sensitive_switch.borrow().row();
        self.setting.set(true);
        self.show_sensitive.set_active(row.on);
        self.show_sensitive.set_sensitive(row.available);
        self.setting.set(false);
        self.sensitive.set_visible(row.there);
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

    fn row(there: bool, on: bool, available: bool) -> SensitiveRow {
        SensitiveRow {
            there,
            on,
            available,
        }
    }

    #[test]
    fn the_sensitive_switch_is_there_only_with_the_grant() {
        let mut switch = SensitiveSwitch::default();
        assert!(!switch.row().there);
        switch.said(true, false);
        assert_eq!(switch.row(), row(true, false, true));
        switch.said(true, true);
        assert_eq!(switch.row(), row(true, true, true));
        switch.said(false, false);
        assert!(!switch.row().there);
    }

    #[test]
    fn the_switch_waits_for_the_state_that_says_what_was_asked() {
        for on in [true, false] {
            let mut switch = SensitiveSwitch::default();
            switch.said(true, !on);
            assert!(switch.pressed(on));
            assert_eq!(switch.row(), row(true, on, false));
            // A state with the old value does not move it.
            switch.said(true, !on);
            assert_eq!(switch.row(), row(true, on, false));
            switch.said(true, on);
            assert_eq!(switch.row(), row(true, on, true));
        }
    }

    #[test]
    fn a_dialog_opened_again_finds_the_change_on_its_way() {
        let kept = Rc::new(RefCell::new(SensitiveSwitch::default()));
        kept.borrow_mut().said(true, false);
        // Pressed in a dialog that is then closed, and a state comes meanwhile.
        assert!(Rc::clone(&kept).borrow_mut().pressed(true));
        kept.borrow_mut().said(true, false);
        // The one opened next draws this.
        assert_eq!(kept.borrow().row(), row(true, true, false));
        kept.borrow_mut().said(true, true);
        assert_eq!(kept.borrow().row(), row(true, true, true));
    }

    #[test]
    fn the_switch_goes_back_on_a_failure() {
        let mut switch = SensitiveSwitch::default();
        switch.said(true, false);
        assert!(switch.pressed(true));
        switch.failed();
        assert_eq!(switch.row(), row(true, false, true));
        // Nothing is asked for what the library holds, nor twice at once.
        assert!(!switch.pressed(false));
        assert!(switch.pressed(true));
        assert!(!switch.pressed(true));
        // The grant withdrawn meanwhile: nothing is waited for.
        switch.said(false, false);
        switch.said(true, false);
        assert_eq!(switch.row(), row(true, false, true));
    }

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
