//! The app's window: the sidebar beside the content, and in the content a page for each
//! state of the bundled library (docs/design/gnome-screens.md, The window and Starting).

use std::rc::Rc;

use adw::prelude::*;
use gtk::{gio, glib};
use hoard_core::shell::ShellState;

use crate::settings::WindowSize;
use crate::sidebar::{Place, Sidebar};
use crate::strings;
use crate::supervisor::{Failure, LibraryState};
use hoard_api::serve::ServeFailure;

/// The stack's pages.
const NOTHING: &str = "nothing";
const STARTING: &str = "starting";
const COULD_NOT_START: &str = "could-not-start";
const STOPPED: &str = "stopped";

/// The width under which the sidebar slides over the content.
const NARROW: &str = "max-width: 700sp";

/// The window's smallest size, Files' minimum.
const MIN_WIDTH: i32 = 360;
const MIN_HEIGHT: i32 = 294;

/// The window and the parts of it that change.
pub struct Window {
    window: adw::ApplicationWindow,
    sidebar: Rc<Sidebar>,
    toasts: adw::ToastOverlay,
    stack: gtk::Stack,
    could_not_start: adw::StatusPage,
}

impl Window {
    /// Builds the window. `try_again` is called by Try Again and Start Again,
    /// `copy_details` by Copy Details.
    pub fn new(
        application: &adw::Application,
        size: WindowSize,
        menu: &gio::MenuModel,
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

        let title = adw::WindowTitle::new(&Place::All.title(), "");
        let sidebar_button = gtk::ToggleButton::builder()
            .icon_name("sidebar-show-symbolic")
            .tooltip_text(strings::show_sidebar())
            .visible(false)
            .build();
        let content_header = adw::HeaderBar::builder().title_widget(&title).build();
        content_header.pack_start(&sidebar_button);
        let content = adw::ToolbarView::new();
        content.add_top_bar(&content_header);
        content.set_content(Some(&stack));

        let split = adw::OverlaySplitView::builder().content(&content).build();
        let sidebar = Sidebar::new(menu, {
            let (title, split) = (title.clone(), split.clone());
            move |place, chosen| {
                title.set_title(&place.title());
                // Only a person's choice puts the overlaid sidebar away.
                if chosen && split.is_collapsed() {
                    split.set_show_sidebar(false);
                }
            }
        });
        split.set_sidebar(Some(sidebar.widget()));
        split
            .bind_property("show-sidebar", &sidebar_button, "active")
            .bidirectional()
            .sync_create()
            .build();

        let page = adw::NavigationPage::builder()
            .tag("library")
            .title(strings::app_name())
            .child(&split)
            .build();
        let navigation = adw::NavigationView::new();
        navigation.add(&page);
        let toasts = adw::ToastOverlay::new();
        toasts.set_child(Some(&navigation));

        let window = adw::ApplicationWindow::builder()
            .application(application)
            .title(strings::app_name())
            .default_width(size.width)
            .default_height(size.height)
            .maximized(size.maximized)
            .width_request(MIN_WIDTH)
            .height_request(MIN_HEIGHT)
            .content(&toasts)
            .build();

        // Under 700 sp the sidebar slides over the content, from a button in the header.
        let breakpoint = adw::Breakpoint::new(
            adw::BreakpointCondition::parse(NARROW).expect("the breakpoint condition parses"),
        );
        breakpoint.add_setter(&split, "collapsed", Some(&true.to_value()));
        breakpoint.add_setter(&split, "show-sidebar", Some(&false.to_value()));
        breakpoint.add_setter(&sidebar_button, "visible", Some(&true.to_value()));
        window.add_breakpoint(breakpoint);

        // F9 flips the sidebar, only while it is over the content.
        let toggle = gio::SimpleAction::new("toggle-sidebar", None);
        toggle.set_enabled(split.is_collapsed());
        toggle.connect_activate({
            let split = split.clone();
            move |_, _| split.set_show_sidebar(!split.shows_sidebar())
        });
        split.connect_collapsed_notify({
            let toggle = toggle.clone();
            move |split| toggle.set_enabled(split.is_collapsed())
        });
        window.add_action(&toggle);

        // F10: the main menu, from the sidebar's button, which is shown first when the
        // sidebar is over the content.
        let main_menu = gio::SimpleAction::new("main-menu", None);
        main_menu.connect_activate({
            let (split, button) = (split.clone(), sidebar.menu_button().clone());
            move |_, _| {
                if split.is_collapsed() && !split.shows_sidebar() {
                    split.set_show_sidebar(true);
                    let button = button.clone();
                    glib::idle_add_local_once(move || button.popup());
                } else {
                    button.popup();
                }
            }
        });
        window.add_action(&main_menu);
        // Closing the window quits, which stops the library: background running comes
        // with `gnome-background`.
        window.connect_close_request(|window| {
            let _ = WidgetExt::activate_action(window, "app.quit", None);
            glib::Propagation::Stop
        });
        Window {
            window,
            sidebar,
            toasts,
            stack,
            could_not_start,
        }
    }

    pub fn present(&self) {
        self.window.present();
    }

    /// The window's size as it is kept: its size unmaximised, and whether it is
    /// maximised.
    pub fn size(&self) -> WindowSize {
        let (width, height) = self.window.default_size();
        WindowSize {
            width,
            height,
            maximized: self.window.is_maximized(),
        }
    }

    /// The window, to be the parent of the dialogs.
    pub fn widget(&self) -> &adw::ApplicationWindow {
        &self.window
    }

    /// Shows what the shell's state gives in the sidebar.
    pub fn shell_changed(&self, state: &ShellState) {
        self.sidebar.update(state);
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
