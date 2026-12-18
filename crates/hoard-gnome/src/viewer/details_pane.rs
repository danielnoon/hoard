//! The details pane: the sections of `details` for the item shown, drawn into a toolbar
//! view with a header of its own (docs/design/gnome-screens.md, Details).
//!
//! It is one widget, which an `AdwMultiLayoutView` moves between the end pane of a split
//! view and a bottom sheet. It is rebuilt only when what it shows changes.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use adw::prelude::*;
use gtk::accessible::AccessibleExtManual;
use gtk::{gio, glib};
use hoard_core::grid::PathStep;
use hoard_core::query::QueryEditor;
use hoard_core::shell::{Abilities, Place};
use hoard_core::viewer::{Details, ViewerState};

use crate::strings;
use crate::tag_entry::{DetailsEvents, TagEntry};

use super::details::{self, Form, PaneState, Value};

/// The wait for the details after which a spinner shows.
const SPINNER_AFTER: Duration = Duration::from_secs(1);

/// What the pane asks of the viewer.
pub struct PaneEvents {
    /// A tag or collection chip was pressed: go to that place, whose name and path
    /// (its ancestors, nearest last) these are.
    pub go_to: Box<dyn Fn(Place, String, Vec<PathStep>)>,
    /// Try Again was pressed.
    pub retry: Box<dyn Fn()>,
    /// Makes what the tag entry of the editing form asks of the page; called once.
    pub tag_events: Box<dyn Fn() -> DetailsEvents>,
}

/// The editing form: made once, and its values set in place.
struct EditForm {
    root: gtk::Box,
    head: gtk::Box,
    tags: gtk::Box,
    entry: TagEntry,
    /// The sections that are not typed in: Collections, Fields, File, and what stands in
    /// their place while the details load or could not be read.
    rest: gtk::Box,
    /// The title and description the head shows, to draw it again only when they change.
    head_shows: RefCell<Option<(Option<String>, Option<String>)>>,
}

/// What was drawn last, to draw again only when it changes.
#[derive(PartialEq)]
struct Drawn {
    item: Option<String>,
    title: Option<String>,
    state: PaneState,
    details: Option<Details>,
}

pub struct DetailsPane {
    root: adw::ToolbarView,
    header: adw::HeaderBar,
    scrolled: gtk::ScrolledWindow,
    content: gtk::Box,
    /// What takes the focus when the widget that had it is removed.
    focus_target: gtk::Widget,
    events: PaneEvents,
    /// What suggests tags in the editing form; none without a core.
    editor: Option<Arc<QueryEditor>>,
    abilities: Cell<Abilities>,
    form: Cell<Form>,
    edit: RefCell<Option<EditForm>>,
    /// The last state shown, for when the spinner's wait ends.
    state: RefCell<Option<ViewerState>>,
    waited: Cell<bool>,
    wait: RefCell<Option<glib::SourceId>>,
    drawn: RefCell<Option<Drawn>>,
    /// Try Again of the load that failed, when it is drawn.
    retry_button: RefCell<Option<gtk::Button>>,
}

impl DetailsPane {
    pub fn new(
        events: PaneEvents,
        focus_target: gtk::Widget,
        editor: Option<Arc<QueryEditor>>,
        abilities: Abilities,
    ) -> Rc<DetailsPane> {
        let header = adw::HeaderBar::builder()
            .title_widget(&adw::WindowTitle::new(strings::details(), ""))
            .show_start_title_buttons(false)
            .show_back_button(false)
            .build();
        let content = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(18)
            .margin_top(6)
            .margin_bottom(18)
            .margin_start(12)
            .margin_end(12)
            .build();
        let scrolled = gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::Never)
            .vexpand(true)
            // A sheet is as tall as what is in it, up to what the window leaves.
            .propagate_natural_height(true)
            .child(&content)
            .build();
        let root = adw::ToolbarView::builder()
            .content(&scrolled)
            .css_classes(["hoard-details"])
            .build();
        root.add_top_bar(&header);
        let pane = Rc::new(DetailsPane {
            root,
            header,
            scrolled,
            content,
            focus_target,
            events,
            editor,
            abilities: Cell::new(abilities),
            form: Cell::new(Form::Viewing),
            edit: RefCell::new(None),
            state: RefCell::new(None),
            waited: Cell::new(false),
            wait: RefCell::new(None),
            drawn: RefCell::new(None),
            retry_button: RefCell::new(None),
        });
        pane.choose_form();
        pane
    }

    /// The role changed: the form may turn into the other.
    pub fn set_abilities(self: &Rc<Self>, abilities: Abilities) {
        self.abilities.set(abilities);
        if let Some(edit) = &*self.edit.borrow() {
            edit.entry.set_may_make(abilities.make_tags);
        }
        if self.choose_form() {
            let state = self.state.borrow().clone();
            if let Some(state) = state {
                self.show(&state);
            }
        }
    }

    /// Picks the form from the abilities. Whether it changed.
    fn choose_form(self: &Rc<Self>) -> bool {
        let form = details::form_for(self.abilities.get().edit, self.editor.is_some());
        if self.form.replace(form) == form {
            return false;
        }
        // The form the focus was in goes; it goes to the media.
        let had_focus = self
            .root
            .root()
            .and_then(|root| root.focus())
            .is_some_and(|focus| focus.is_ancestor(&self.root));
        match form {
            Form::Editing => {
                let root = self.edit_form();
                self.scrolled.set_child(Some(&root));
            }
            Form::Viewing => self.scrolled.set_child(Some(&self.content)),
        }
        // What was drawn is of the other form.
        *self.drawn.borrow_mut() = None;
        if had_focus {
            self.focus_target.grab_focus();
        }
        true
    }

    /// The editing form's root, made the first time it is needed.
    fn edit_form(self: &Rc<Self>) -> gtk::Box {
        if let Some(edit) = &*self.edit.borrow() {
            return edit.root.clone();
        }
        let root = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(18)
            .margin_top(6)
            .margin_bottom(18)
            .margin_start(12)
            .margin_end(12)
            .build();
        let head = gtk::Box::new(gtk::Orientation::Vertical, 6);
        let entry = TagEntry::new_details(
            self.editor.clone().expect("the form needs the editor"),
            self.abilities.get().make_tags,
            (self.events.tag_events)(),
        );
        let tags = gtk::Box::new(gtk::Orientation::Vertical, 6);
        tags.append(&text_label(strings::place_tags(), &["heading"]));
        tags.append(entry.widget());
        let rest = gtk::Box::new(gtk::Orientation::Vertical, 18);
        root.append(&head);
        root.append(&tags);
        root.append(&rest);
        *self.edit.borrow_mut() = Some(EditForm {
            root: root.clone(),
            head,
            tags,
            entry,
            rest,
            head_shows: RefCell::new(None),
        });
        root
    }

    /// The tag entry, in the editing form.
    pub fn tag_entry(&self) -> Option<TagEntry> {
        self.edit.borrow().as_ref().map(|edit| edit.entry.clone())
    }

    /// Puts the focus in the tag entry; whether there is one to take it.
    pub fn focus_tags(&self) -> bool {
        let edit = self.edit.borrow();
        match edit.as_ref() {
            Some(edit) if self.form.get() == Form::Editing && edit.tags.is_visible() => {
                edit.entry.focus_text()
            }
            _ => false,
        }
    }

    /// The box the sections go into.
    fn sections_box(&self) -> gtk::Box {
        match &*self.edit.borrow() {
            Some(edit) if self.form.get() == Form::Editing => edit.rest.clone(),
            _ => self.content.clone(),
        }
    }

    pub fn widget(&self) -> &adw::ToolbarView {
        &self.root
    }

    /// The most height the pane asks for, which is what a sheet is: the pane scrolls past
    /// it. `None` for the pane beside the media, which has all the height.
    pub fn set_max_height(&self, height: Option<i32>) {
        self.scrolled.set_max_content_height(height.unwrap_or(-1));
    }

    pub fn header(&self) -> &adw::HeaderBar {
        &self.header
    }

    /// Shows `state`: nothing is built again unless what the pane shows has changed.
    pub fn show(self: &Rc<Self>, state: &ViewerState) {
        let id = state.item.as_ref().map(|item| item.id.clone());
        let (new_item, was_waiting) = {
            let drawn = self.drawn.borrow();
            (
                drawn.as_ref().is_none_or(|drawn| drawn.item != id),
                drawn.as_ref().is_some_and(|drawn| {
                    matches!(drawn.state, PaneState::Title | PaneState::Spinner)
                }),
            )
        };
        // The wait for a second starts again for a new item, and when the pane goes back
        // to loading from something else (Try Again).
        let loading_again = !was_waiting && details::pane_state(state, false) == PaneState::Title;
        if new_item || loading_again {
            self.waited.set(false);
            if let Some(timer) = self.wait.borrow_mut().take() {
                timer.remove();
            }
        }
        *self.state.borrow_mut() = Some(state.clone());
        let pane = details::pane_state(state, self.waited.get());
        if pane == PaneState::Title && self.wait.borrow().is_none() {
            let weak = Rc::downgrade(self);
            let timer = glib::timeout_add_local_once(SPINNER_AFTER, move || {
                if let Some(pane) = weak.upgrade() {
                    pane.wait.borrow_mut().take();
                    pane.waited.set(true);
                    let state = pane.state.borrow().clone();
                    if let Some(state) = state {
                        pane.show(&state);
                    }
                }
            });
            *self.wait.borrow_mut() = Some(timer);
        } else if pane != PaneState::Title
            && pane != PaneState::Spinner
            && let Some(timer) = self.wait.borrow_mut().take()
        {
            timer.remove();
        }
        let title = state
            .details
            .as_ref()
            .and_then(|details| details.title.clone())
            .or_else(|| state.item.as_ref().and_then(|item| item.title.clone()))
            .filter(|title| !title.is_empty());
        let drawn = Drawn {
            item: id,
            title,
            state: pane,
            details: state.details.clone(),
        };
        // The tag entry is set in place and never drawn again.
        if self.form.get() == Form::Editing
            && let Some(edit) = &*self.edit.borrow()
        {
            let tags = state
                .details
                .as_ref()
                .map(|details| details.tags.as_slice())
                .unwrap_or_default();
            edit.entry.update(drawn.item.clone(), tags);
        }
        if self.drawn.borrow().as_ref() == Some(&drawn) {
            return;
        }
        // A rebuild removes what had the focus: it goes back to the media.
        let drawn_into = self.sections_box();
        let focus = self.root.root().and_then(|root| root.focus());
        let had_focus = focus
            .as_ref()
            .is_some_and(|focus| focus.is_ancestor(&drawn_into));
        let in_tags = self.edit.borrow().as_ref().is_some_and(|edit| {
            self.form.get() == Form::Editing
                && focus
                    .as_ref()
                    .is_some_and(|focus| focus.is_ancestor(&edit.tags))
        });
        let head_changed = self.head_changed(&drawn);
        let in_head = head_changed
            && self.edit.borrow().as_ref().is_some_and(|edit| {
                self.form.get() == Form::Editing
                    && focus
                        .as_ref()
                        .is_some_and(|focus| focus.is_ancestor(&edit.head))
            });
        self.draw(&drawn, head_changed);
        if had_focus || in_head {
            self.focus_target.grab_focus();
        }
        if in_tags {
            match details::tags_focus_goes(drawn.state) {
                details::FocusGoes::Stays => {}
                details::FocusGoes::Media => {
                    self.focus_target.grab_focus();
                }
                details::FocusGoes::TryAgain => {
                    let retry = self.retry_button.borrow().clone();
                    match retry {
                        Some(retry) => {
                            retry.grab_focus();
                        }
                        None => {
                            self.focus_target.grab_focus();
                        }
                    }
                }
            }
        }
        // The editing form keeps its place from item to item.
        if new_item && self.form.get() == Form::Viewing {
            self.scrolled.vadjustment().set_value(0.0);
        }
        *self.drawn.borrow_mut() = Some(drawn);
    }

    /// Whether the editing form's head must be drawn again for `drawn`: it is when what it
    /// shows changed. Always for the other form, which has no head of its own.
    fn head_changed(&self, drawn: &Drawn) -> bool {
        let edit = self.edit.borrow();
        let Some(edit) = edit.as_ref().filter(|_| self.form.get() == Form::Editing) else {
            return true;
        };
        let shows = (drawn.state != PaneState::Gone).then(|| {
            (
                drawn.title.clone(),
                drawn
                    .details
                    .as_ref()
                    .and_then(|details| details.description.clone())
                    .filter(|description| !description.is_empty()),
            )
        });
        let changed = *edit.head_shows.borrow() != shows;
        *edit.head_shows.borrow_mut() = shows;
        changed
    }

    fn draw(self: &Rc<Self>, drawn: &Drawn, head_changed: bool) {
        self.retry_button.borrow_mut().take();
        let into = self.sections_box();
        while let Some(child) = into.first_child() {
            into.remove(&child);
        }
        // The editing form's head is its own box, and its tag entry stays.
        let head_into = match &*self.edit.borrow() {
            Some(edit) if self.form.get() == Form::Editing => {
                while head_changed && let Some(child) = edit.head.first_child() {
                    edit.head.remove(&child);
                }
                edit.tags.set_visible(details::tags_shown(drawn.state));
                edit.head.clone()
            }
            _ => self.content.clone(),
        };
        if drawn.state == PaneState::Gone {
            return;
        }
        let details = drawn.details.as_ref();
        let description = details
            .and_then(|details| details.description.clone())
            .filter(|description| !description.is_empty());
        if head_changed && (drawn.title.is_some() || description.is_some()) {
            let head = gtk::Box::new(gtk::Orientation::Vertical, 6);
            if let Some(title) = &drawn.title {
                head.append(&text_label(title, &["title-2"]));
            }
            if let Some(description) = &description {
                head.append(&text_label(description, &["dim-label"]));
            }
            head_into.append(&head);
        }
        match drawn.state {
            PaneState::Title | PaneState::Gone => {}
            PaneState::Spinner => {
                let spinner = adw::Spinner::builder()
                    .halign(gtk::Align::Center)
                    .width_request(32)
                    .height_request(32)
                    .margin_top(12)
                    .build();
                into.append(&spinner);
            }
            PaneState::Failed { can_retry } => {
                let failed = gtk::Box::new(gtk::Orientation::Vertical, 12);
                failed.set_margin_top(12);
                failed.append(&text_label(strings::details_could_not_load(), &["heading"]));
                if can_retry {
                    let retry = gtk::Button::builder()
                        .label(strings::try_again())
                        .css_classes(["pill"])
                        .halign(gtk::Align::Center)
                        .build();
                    retry.connect_clicked({
                        let weak = Rc::downgrade(self);
                        move |_| {
                            if let Some(pane) = weak.upgrade() {
                                (pane.events.retry)();
                            }
                        }
                    });
                    failed.append(&retry);
                    *self.retry_button.borrow_mut() = Some(retry);
                }
                into.append(&failed);
            }
            PaneState::Ready => {
                if let Some(details) = details {
                    self.sections(details);
                }
            }
        }
    }

    /// The sections that have something in them.
    fn sections(self: &Rc<Self>, details: &Details) {
        // The editing form has the tags in its entry.
        if !details.tags.is_empty() && self.form.get() == Form::Viewing {
            let chips = chips();
            for tag in &details.tags {
                let path = details::path_text(&tag.path, &tag.name);
                let chip = self.chip("tag-symbolic", &tag.name, &path);
                let (id, name, steps) = (tag.id, tag.name.clone(), tag.path.clone());
                self.on_chip(&chip, Place::Tag { id }, name, steps);
                chips.append(&chip);
            }
            self.section(strings::place_tags(), &chips);
        }
        if !details.collections.is_empty() {
            let chips = chips();
            for collection in &details.collections {
                let path = details::path_text(&collection.path, &collection.name);
                let chip = self.chip("collection-symbolic", &path, &path);
                let (id, name, steps) = (
                    collection.id,
                    collection.name.clone(),
                    collection.path.clone(),
                );
                self.on_chip(&chip, Place::Collection { id }, name, steps);
                chips.append(&chip);
            }
            self.section(strings::collections_heading(), &chips);
        }
        // A field shows only when the item has a value for it.
        let zone = glib::TimeZone::local();
        let shown: Vec<_> = details
            .fields
            .iter()
            .filter_map(|field| {
                Some((
                    details::field_name(field),
                    details::field_shown(field, &zone)?,
                ))
            })
            .collect();
        if !shown.is_empty() {
            let group = adw::PreferencesGroup::new();
            for (name, value) in shown {
                group.add(&self.field_row(&name, value));
            }
            self.section(strings::details_fields(), &group);
        }
        let group = adw::PreferencesGroup::new();
        for (name, value) in details::file_rows(&details.files) {
            group.add(&property_row(&name, &value));
        }
        self.section(strings::details_file(), &group);
    }

    fn section(&self, heading: &str, body: &impl IsA<gtk::Widget>) {
        let section = gtk::Box::new(gtk::Orientation::Vertical, 6);
        section.append(&text_label(heading, &["heading"]));
        section.append(body);
        self.sections_box().append(&section);
    }

    /// A pill with an icon and a name.
    fn chip(&self, icon: &str, label: &str, tooltip: &str) -> gtk::Button {
        let inside = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        inside.append(&gtk::Image::from_icon_name(icon));
        let name = gtk::Label::builder()
            .label(label)
            .ellipsize(gtk::pango::EllipsizeMode::End)
            .build();
        inside.append(&name);
        gtk::Button::builder()
            .child(&inside)
            .css_classes(["flat", "hoard-chip"])
            .tooltip_text(tooltip)
            .build()
    }

    fn on_chip(
        self: &Rc<Self>,
        chip: &gtk::Button,
        place: Place,
        name: String,
        path: Vec<PathStep>,
    ) {
        let weak = Rc::downgrade(self);
        chip.connect_clicked(move |_| {
            if let Some(pane) = weak.upgrade() {
                (pane.events.go_to)(place, name.clone(), path.clone());
            }
        });
    }

    fn field_row(&self, name: &str, value: Value) -> adw::ActionRow {
        match value {
            Value::Text(text) => property_row(name, &text),
            Value::Stars { filled } => {
                let row = property_row(name, &details::stars_text(filled));
                row.upcast_ref::<gtk::Widget>().update_property(&[
                    gtk::accessible::Property::Label(&format!(
                        "{name}, {}",
                        details::stars_label(filled)
                    )),
                ]);
                row
            }
            Value::Link { text, target } => {
                let row = property_row(name, &text);
                row.set_subtitle_selectable(false);
                row.set_activatable(true);
                row.add_suffix(&gtk::Image::from_icon_name("adw-external-link-symbolic"));
                row.connect_activated(move |row| {
                    let window = row.root().and_downcast::<gtk::Window>();
                    gtk::UriLauncher::new(&target).launch(
                        window.as_ref(),
                        gio::Cancellable::NONE,
                        |result| {
                            if let Err(error) = result {
                                eprintln!("hoard-gnome: could not open the link: {error}");
                            }
                        },
                    );
                });
                row
            }
        }
    }
}

impl Drop for DetailsPane {
    fn drop(&mut self) {
        if let Some(timer) = self.wait.take() {
            timer.remove();
        }
    }
}

fn chips() -> adw::WrapBox {
    adw::WrapBox::builder()
        .child_spacing(6)
        .line_spacing(6)
        .build()
}

fn text_label(text: &str, classes: &[&str]) -> gtk::Label {
    gtk::Label::builder()
        .label(text)
        .xalign(0.0)
        .wrap(true)
        .wrap_mode(gtk::pango::WrapMode::WordChar)
        .selectable(true)
        .css_classes(classes.to_vec())
        .build()
}

/// A row with the name above its value, which can be selected.
fn property_row(name: &str, value: &str) -> adw::ActionRow {
    adw::ActionRow::builder()
        .title(name)
        .subtitle(value)
        .use_markup(false)
        .subtitle_selectable(true)
        .css_classes(["property"])
        .build()
}
