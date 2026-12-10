//! The app's window: for now, a page for each state of the bundled library
//! (docs/design/gnome-screens.md, Starting).

use adw::prelude::*;
use gtk::glib;

use crate::strings;
use crate::supervisor::{Failure, LibraryState};
use hoard_api::serve::ServeFailure;

/// The stack's pages.
const NOTHING: &str = "nothing";
const STARTING: &str = "starting";
const COULD_NOT_START: &str = "could-not-start";
const STOPPED: &str = "stopped";

/// The window and the parts of it that change.
pub struct Window {
    window: adw::ApplicationWindow,
    toasts: adw::ToastOverlay,
    stack: gtk::Stack,
    could_not_start: adw::StatusPage,
}

impl Window {
    /// Builds the window. `try_again` is called by Try Again and Start Again,
    /// `copy_details` by Copy Details.
    pub fn new(
        application: &adw::Application,
        try_again: impl Fn() + Clone + 'static,
        copy_details: impl Fn() + Clone + 'static,
    ) -> Window {
        let stack = gtk::Stack::new();
        stack.add_named(&adw::Bin::new(), Some(NOTHING));

        let starting = adw::StatusPage::builder()
            .title(strings::library_starting())
            .build();
        starting.set_paintable(Some(&adw::SpinnerPaintable::new(Some(&starting))));
        stack.add_named(&starting, Some(STARTING));

        let could_not_start = failure_page(
            strings::library_could_not_start(),
            strings::try_again(),
            try_again.clone(),
            copy_details.clone(),
        );
        stack.add_named(&could_not_start, Some(COULD_NOT_START));

        let stopped = failure_page(
            strings::library_stopped(),
            strings::start_again(),
            try_again,
            copy_details,
        );
        stopped.set_description(Some(strings::library_stopped_description()));
        stack.add_named(&stopped, Some(STOPPED));

        let toasts = adw::ToastOverlay::new();
        toasts.set_child(Some(&stack));
        let content = adw::ToolbarView::new();
        content.add_top_bar(&adw::HeaderBar::new());
        content.set_content(Some(&toasts));
        let window = adw::ApplicationWindow::builder()
            .application(application)
            .title(strings::app_name())
            .default_width(1200)
            .default_height(760)
            .content(&content)
            .build();
        // Closing the window quits, which stops the library: background running comes
        // with `gnome-background`.
        window.connect_close_request(|window| {
            let _ = WidgetExt::activate_action(window, "app.quit", None);
            glib::Propagation::Stop
        });
        Window {
            window,
            toasts,
            stack,
            could_not_start,
        }
    }

    pub fn present(&self) {
        self.window.present();
    }

    pub fn hide(&self) {
        self.window.set_visible(false);
    }

    /// Shows the page for `state`.
    pub fn draw(&self, state: &LibraryState) {
        let page = match state {
            LibraryState::Starting { shown: false } | LibraryState::Ready => NOTHING,
            LibraryState::Starting { shown: true } => STARTING,
            LibraryState::CouldNotStart(failure) => {
                self.could_not_start.set_description(Some(reason(*failure)));
                COULD_NOT_START
            }
            LibraryState::Stopped => STOPPED,
            LibraryState::Quitting => return,
        };
        self.stack.set_visible_child_name(page);
    }

    /// Puts `details` on the clipboard and says so.
    pub fn copy(&self, details: &str) {
        self.window.clipboard().set_text(details);
        self.toasts
            .add_toast(adw::Toast::new(strings::details_copied()));
    }
}

/// The reason the library could not start, in a sentence.
fn reason(failure: Failure) -> &'static str {
    match failure {
        Failure::Serve(ServeFailure::InUse) => strings::library_in_use(),
        Failure::Serve(ServeFailure::NotWritable) => strings::library_not_writable(),
        Failure::Serve(ServeFailure::NewerLibrary) => strings::library_newer(),
        Failure::Other => strings::library_server_failed(),
    }
}

/// A status page with the warning icon, `title`, a suggested pill that calls `again`
/// and Copy Details.
fn failure_page(
    title: &str,
    again_label: &str,
    again: impl Fn() + 'static,
    copy_details: impl Fn() + 'static,
) -> adw::StatusPage {
    let again_button = gtk::Button::builder()
        .label(again_label)
        .css_classes(["pill", "suggested-action"])
        .build();
    again_button.connect_clicked(move |_| again());
    let copy_button = gtk::Button::builder()
        .label(strings::copy_details())
        .css_classes(["pill"])
        .build();
    copy_button.connect_clicked(move |_| copy_details());
    let buttons = gtk::Box::builder()
        .orientation(gtk::Orientation::Horizontal)
        .spacing(12)
        .halign(gtk::Align::Center)
        .build();
    buttons.append(&again_button);
    buttons.append(&copy_button);
    adw::StatusPage::builder()
        .icon_name("dialog-warning-symbolic")
        .title(title)
        .child(&buttons)
        .build()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_failure_has_its_sentence() {
        assert_eq!(
            reason(Failure::Serve(ServeFailure::InUse)),
            "Another copy of Hoard is using this library"
        );
        assert_eq!(
            reason(Failure::Serve(ServeFailure::NotWritable)),
            "The folder it is kept in cannot be written to"
        );
        assert_eq!(
            reason(Failure::Serve(ServeFailure::NewerLibrary)),
            "It was last opened by a newer version of Hoard"
        );
        assert_eq!(reason(Failure::Other), "Hoard's server could not start");
    }
}
