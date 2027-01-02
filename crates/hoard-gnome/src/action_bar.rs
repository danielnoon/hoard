//! The bar under the grid while items are being selected (docs/design/gnome-screens.md,
//! The action bar).

use std::cell::Cell;
use std::rc::Rc;

use adw::prelude::*;
use gtk::gio;

use crate::grid::tile_menu::state_section;
use crate::item_states::StateActions;
use crate::search::Width;
use crate::selection_actions::StateChangeAsked;
use crate::strings;

/// What the bar shows: how many items are selected, which actions are offered, and for
/// someone the details are offered to, whether they are on.
#[derive(Clone, Copy, Debug)]
pub struct Shown {
    pub count: u64,
    pub offered: StateActions,
    pub details: Option<bool>,
}

pub struct ActionBar {
    bar: gtk::ActionBar,
    triage: gtk::Button,
    trash: gtk::Button,
    restore: gtk::Button,
    delete: gtk::Button,
    /// Details, which shows and hides the details of the selection.
    details: gtk::ToggleButton,
    /// More Actions, whose menu holds the marks of sensitivity.
    more: gtk::MenuButton,
    /// The marks the menu was made for.
    marks: Cell<StateActions>,
}

/// The group of the actions of More Actions' menu.
const GROUP: &str = "bar";

impl ActionBar {
    /// The bar, not revealed; `on_action` is called by its buttons, and `on_details` by
    /// Details.
    pub fn new(
        on_action: impl Fn(StateChangeAsked) + 'static,
        on_details: impl Fn() + 'static,
    ) -> ActionBar {
        let bar = gtk::ActionBar::builder().revealed(false).build();
        let on_action = Rc::new(on_action);
        let more = gtk::MenuButton::builder()
            .direction(gtk::ArrowType::Up)
            .icon_name("view-more-symbolic")
            .tooltip_text(strings::more_actions())
            .visible(false)
            .build();
        let group = gio::SimpleActionGroup::new();
        for (name, asked) in [
            ("mark-sensitive", StateChangeAsked::MarkSensitive),
            ("mark-not-sensitive", StateChangeAsked::MarkNotSensitive),
        ] {
            let action = gio::SimpleAction::new(name, None);
            let on_action = on_action.clone();
            action.connect_activate(move |_, _| on_action(asked));
            group.add_action(&action);
        }
        more.insert_action_group(GROUP, Some(&group));
        let button = |asked| {
            let button = gtk::Button::new();
            button.set_visible(false);
            let on_action = on_action.clone();
            button.connect_clicked(move |_| on_action(asked));
            button
        };
        let triage = button(StateChangeAsked::Triage);
        let restore = button(StateChangeAsked::Restore);
        let trash = button(StateChangeAsked::Trash);
        let delete = button(StateChangeAsked::DeleteForGood);
        restore.set_label(strings::restore());
        delete.set_label(strings::delete_permanently());
        delete.add_css_class("destructive-action");
        let details = gtk::ToggleButton::builder()
            .tooltip_text(strings::details_of_selection_tooltip())
            .visible(false)
            .build();
        // Clicked, not toggled: what the button shows is set from the setting.
        details.connect_clicked(move |_| on_details());
        bar.pack_start(&triage);
        bar.pack_start(&restore);
        // Packed first at the end, so that it is the very last.
        bar.pack_end(&more);
        bar.pack_end(&details);
        bar.pack_end(&delete);
        bar.pack_end(&trash);
        let bar = ActionBar {
            bar,
            triage,
            trash,
            restore,
            delete,
            details,
            more,
            marks: Cell::default(),
        };
        bar.set_width(Width::Wide);
        bar
    }

    pub fn widget(&self) -> &gtk::ActionBar {
        &self.bar
    }

    /// Lays the bar out for a window as wide as `width`: icons in the narrowest, but
    /// Restore and Delete Permanently, which keep their labels.
    pub fn set_width(&self, width: Width) {
        for (button, label, icon) in [
            (
                &self.triage,
                strings::mark_as_triaged(),
                "object-select-symbolic",
            ),
            (&self.trash, strings::move_to_trash(), "user-trash-symbolic"),
        ] {
            if width == Width::Narrow {
                button.set_icon_name(icon);
                button.set_tooltip_text(Some(label));
            } else {
                button.set_label(label);
                button.set_tooltip_text(None);
            }
        }
        const ICON: &str = "sidebar-show-right-symbolic";
        if width == Width::Narrow {
            self.details.set_icon_name(ICON);
        } else {
            let content = adw::ButtonContent::builder()
                .icon_name(ICON)
                .label(strings::details())
                .build();
            self.details.set_child(Some(&content));
        }
    }

    /// Reveals the bar with `shown`, or hides it while nothing is being selected.
    pub fn show(&self, shown: Option<Shown>) {
        if let Some(Shown {
            count,
            offered,
            details,
        }) = shown
        {
            self.details.set_visible(details.is_some());
            self.details.set_active(details == Some(true));
            for (button, there) in [
                (&self.triage, offered.triage),
                (&self.trash, offered.trash),
                (&self.restore, offered.restore),
                (&self.delete, offered.delete),
            ] {
                button.set_visible(there);
                button.set_sensitive(count > 0);
            }
            let marks = offered.marks_alone();
            if self.marks.replace(marks) != marks {
                let menu = state_section(GROUP, Some(marks));
                self.more.set_menu_model(Some(&menu));
            }
            self.more.set_visible(offered.marks());
            self.more.set_sensitive(count > 0);
        }
        self.bar.set_revealed(shown.is_some());
    }
}
