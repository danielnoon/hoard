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

/// What the bar shows: how many items are selected, and which actions are offered.
#[derive(Clone, Copy, Debug)]
pub struct Shown {
    pub count: u64,
    pub offered: StateActions,
}

pub struct ActionBar {
    bar: gtk::ActionBar,
    triage: gtk::Button,
    trash: gtk::Button,
    restore: gtk::Button,
    delete: gtk::Button,
    /// More Actions, whose menu holds the marks of sensitivity.
    more: gtk::MenuButton,
    /// The marks the menu was made for.
    marks: Cell<StateActions>,
}

/// The group of the actions of More Actions' menu.
const GROUP: &str = "bar";

impl ActionBar {
    /// The bar, not revealed; `on_action` is called by its buttons.
    pub fn new(on_action: impl Fn(StateChangeAsked) + 'static) -> ActionBar {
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
            ("hide-as-sensitive", StateChangeAsked::HideAsSensitive),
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
        bar.pack_start(&triage);
        bar.pack_start(&restore);
        // Packed first at the end, so that it is the very last.
        bar.pack_end(&more);
        bar.pack_end(&delete);
        bar.pack_end(&trash);
        let bar = ActionBar {
            bar,
            triage,
            trash,
            restore,
            delete,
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
    }

    /// Reveals the bar with `shown`, or hides it while nothing is being selected.
    pub fn show(&self, shown: Option<Shown>) {
        if let Some(Shown { count, offered }) = shown {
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
