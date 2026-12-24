//! The details pane: the sections of `details` for the item shown, drawn into a toolbar
//! view with a header of its own (docs/design/gnome-screens.md, Details).
//!
//! It is one widget, which an `AdwMultiLayoutView` moves between the end pane of a split
//! view and a bottom sheet. It is rebuilt only when what it shows changes.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use adw::prelude::*;
use gtk::accessible::AccessibleExtManual;
use gtk::{gio, glib};
use hoard_core::grid::PathStep;
use hoard_core::query::QueryEditor;
use hoard_core::shell::{Abilities, Place};
use hoard_core::viewer::{Details, DetailsField, FieldKind, ViewerState};

use crate::item_states::Run;
use crate::strings;
use crate::tag_entry::{DetailsEvents, TagEntry};

use super::details::{self, Form, PaneState, Value};
use super::editing::Answered;
use super::pick_widgets::{OnPick, PickKind, PickRow};
use super::row_widgets::{OnSave, TypedRow};
use super::text_rows::{Change, Left, RowKind, Save, outcome_of, value_text};

/// The wait for the details after which a spinner shows.
const SPINNER_AFTER: Duration = Duration::from_secs(1);

/// Sets or clears a field of an item: its id, the item's name for a toast that comes
/// late, the field's key and the row's name, the change and what is told of the answer.
pub type SendField = dyn Fn(String, String, (String, String), Change, Answered);

/// Sets or clears a field of an item as a pick: its id, the item's name for a toast that
/// comes late, the field's key and the row's name, and the change.
pub type PickField = dyn Fn(String, String, (String, String), Change);

/// Text typed in the rows with these names was dropped, from the item with this name.
pub type DroppedText = dyn Fn(&[String], &str);

/// What the pane asks of the viewer.
pub struct PaneEvents {
    /// A tag or collection chip was pressed: go to that place, whose name and path
    /// (its ancestors, nearest last) these are.
    pub go_to: Box<dyn Fn(Place, String, Vec<PathStep>)>,
    /// Try Again was pressed.
    pub retry: Box<dyn Fn()>,
    /// Makes what the tag entry of the editing form asks of the page; called once.
    pub tag_events: Box<dyn Fn() -> DetailsEvents>,
    /// Sets or clears a field of an item.
    pub field: Box<SendField>,
    /// A pick in a row of a field: the same, told as a pick.
    pub pick: Box<PickField>,
    /// Text typed in the rows called so was dropped, from the item named so.
    pub dropped: Box<DroppedText>,
    /// The name of the item shown, its title or else its file's name.
    pub item_name: Box<dyn Fn() -> String>,
}

/// How a field's row is made.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Shape {
    /// Typed in.
    Typed(RowKind),
    /// Picked from.
    Pick(PickKind),
    /// Shown as the other form shows a field, until its slice makes it a control.
    Property,
}

/// The shape of the row of `field`.
fn shape_of(field: &DetailsField) -> Shape {
    if !field.editable {
        return Shape::Property;
    }
    let kind = match field.kind {
        FieldKind::Text => RowKind::Text,
        FieldKind::Url => RowKind::Url,
        FieldKind::Number => RowKind::Number,
        FieldKind::Rating => return Shape::Pick(PickKind::Rating),
        FieldKind::Date => return Shape::Pick(PickKind::Date),
        FieldKind::YesNo => return Shape::Pick(PickKind::YesNo),
        FieldKind::Choice => return Shape::Pick(PickKind::Choice),
        FieldKind::Moment => return Shape::Property,
    };
    Shape::Typed(kind)
}

/// Whether the fields' rows must be laid out again, the kept rows being for `current`
/// and the library's fields `wanted`, each by key and shape in order. A field renamed
/// keeps its key and its row, and changes nothing here.
fn layout_changed(current: &[(&str, Shape)], wanted: &[(&str, Shape)]) -> bool {
    current != wanted
}

/// A field's row in the editing form, kept while its key and shape stay.
enum FieldRow {
    Typed(Rc<TypedRow>),
    Pick(Rc<PickRow>),
    Property(PropertyRow),
}

struct FieldEntry {
    key: String,
    shape: Shape,
    row: FieldRow,
}

impl FieldEntry {
    /// The widgets the row has in its group, in order.
    fn widgets(&self) -> Vec<gtk::Widget> {
        match &self.row {
            FieldRow::Typed(row) => vec![row.row(), row.note_row()],
            FieldRow::Pick(row) => vec![row.row()],
            FieldRow::Property(row) => vec![row.row.clone().upcast()],
        }
    }
}

/// A row in the `property` style whose value is set in place, left out of sight when it
/// has none.
struct PropertyRow {
    row: adw::ActionRow,
    icon: gtk::Image,
    /// The address the row opens.
    target: Rc<RefCell<Option<String>>>,
}

impl PropertyRow {
    fn new() -> PropertyRow {
        let row = property_row("", "");
        let icon = gtk::Image::from_icon_name("adw-external-link-symbolic");
        icon.set_visible(false);
        row.add_suffix(&icon);
        row.set_visible(false);
        let target: Rc<RefCell<Option<String>>> = Rc::default();
        row.connect_activated({
            let target = target.clone();
            move |row| {
                let Some(address) = target.borrow().clone() else {
                    return;
                };
                let window = row.root().and_downcast::<gtk::Window>();
                gtk::UriLauncher::new(&address).launch(
                    window.as_ref(),
                    gio::Cancellable::NONE,
                    |result| {
                        if let Err(error) = result {
                            eprintln!("hoard-gnome: could not open the link: {error}");
                        }
                    },
                );
            }
        });
        PropertyRow { row, icon, target }
    }

    fn update(&self, name: &str, value: Option<Value>) {
        let Some(value) = value else {
            self.row.set_visible(false);
            return;
        };
        self.row.set_visible(true);
        self.row.set_title(name);
        let widget = self.row.upcast_ref::<gtk::Widget>();
        widget.reset_property(gtk::AccessibleProperty::Label);
        let (subtitle, target) = match value {
            Value::Text(text) => (text, None),
            Value::Stars { filled } => {
                widget.update_property(&[gtk::accessible::Property::Label(&format!(
                    "{name}, {}",
                    details::stars_label(filled)
                ))]);
                (details::stars_text(filled), None)
            }
            Value::Link { text, target } => (text, Some(target)),
        };
        self.row.set_subtitle(&subtitle);
        self.row.set_subtitle_selectable(target.is_none());
        self.row.set_activatable(target.is_some());
        self.icon.set_visible(target.is_some());
        *self.target.borrow_mut() = target;
    }
}

/// The editing form: made once, and its values set in place.
struct EditForm {
    root: gtk::Box,
    /// What the pane scrolls: it brings a row that takes the focus into view.
    viewport: gtk::Viewport,
    /// The untitled group: Title and Description.
    head: adw::PreferencesGroup,
    title: Rc<TypedRow>,
    description: Rc<TypedRow>,
    tags: gtk::Box,
    entry: TagEntry,
    /// Collections, and what stands in the sections' place while the details load or
    /// could not be read.
    above: gtk::Box,
    /// Fields, whose rows are kept.
    fields_section: gtk::Box,
    fields_group: adw::PreferencesGroup,
    fields: RefCell<Vec<FieldEntry>>,
    /// File.
    below: gtk::Box,
    /// What a typed row asks when it is to save.
    on_save: OnSave,
    /// What a row picked from asks when something is picked.
    on_pick: OnPick,
}

impl EditForm {
    /// Every row typed in, Title and Description first.
    fn typed_rows(&self) -> Vec<Rc<TypedRow>> {
        let mut rows = vec![self.title.clone(), self.description.clone()];
        for entry in &*self.fields.borrow() {
            if let FieldRow::Typed(row) = &entry.row {
                rows.push(row.clone());
            }
        }
        rows
    }

    /// Every row picked from.
    fn pick_rows(&self) -> Vec<Rc<PickRow>> {
        self.fields
            .borrow()
            .iter()
            .filter_map(|entry| match &entry.row {
                FieldRow::Pick(row) => Some(row.clone()),
                _ => None,
            })
            .collect()
    }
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
    /// What the viewer goes through, which says whether an item not read yet is in the
    /// Trash.
    run: Run,
    form: Cell<Form>,
    edit: RefCell<Option<EditForm>>,
    /// Set while the fields' rows are laid out again: a row that loses the focus then is
    /// not leaving it, and saves nothing.
    relaying: Cell<bool>,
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
        run: Run,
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
            run,
            form: Cell::new(Form::Viewing),
            edit: RefCell::new(None),
            relaying: Cell::new(false),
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

    /// Picks the form from the abilities and the item shown. Whether it changed.
    fn choose_form(self: &Rc<Self>) -> bool {
        let edits = details::edits(self.state.borrow().as_ref(), self.abilities.get(), self.run);
        let form = details::form_for(edits, self.editor.is_some());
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
                self.edit_form();
                let viewport = self
                    .edit
                    .borrow()
                    .as_ref()
                    .map(|edit| edit.viewport.clone());
                self.scrolled.set_child(viewport.as_ref());
            }
            Form::Viewing => {
                // Text typed and not saved is dropped, as it is when its item is left.
                self.drop_rows();
                // The tag entry too: it would still hold it when the form is back.
                if let Some(edit) = &*self.edit.borrow() {
                    edit.entry.close_suggestions();
                    edit.entry.empty_text();
                }
                self.scrolled.set_child(Some(&self.content));
            }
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
        let on_save: OnSave = {
            let weak = Rc::downgrade(self);
            Rc::new(move |row| {
                if let Some(pane) = weak.upgrade() {
                    pane.save_row(row);
                }
            })
        };
        let on_pick: OnPick = {
            let weak = Rc::downgrade(self);
            Rc::new(move |row, change| {
                if let Some(pane) = weak.upgrade() {
                    pane.pick(row, change);
                }
            })
        };
        let title = TypedRow::new(
            "title",
            strings::edit_title(),
            RowKind::Text,
            false,
            on_save.clone(),
        );
        let description = TypedRow::new(
            "description",
            strings::edit_description(),
            RowKind::Text,
            false,
            on_save.clone(),
        );
        let head = adw::PreferencesGroup::new();
        for row in [&title, &description] {
            head.add(&row.row());
            head.add(&row.note_row());
        }
        let entry = TagEntry::new_details(
            self.editor.clone().expect("the form needs the editor"),
            self.abilities.get().make_tags,
            (self.events.tag_events)(),
        );
        let tags = gtk::Box::new(gtk::Orientation::Vertical, 6);
        tags.append(&text_label(strings::place_tags(), &["heading"]));
        tags.append(entry.widget());
        let above = gtk::Box::new(gtk::Orientation::Vertical, 18);
        let fields_group = adw::PreferencesGroup::new();
        let fields_section = gtk::Box::new(gtk::Orientation::Vertical, 6);
        fields_section.append(&text_label(strings::details_fields(), &["heading"]));
        fields_section.append(&fields_group);
        let below = gtk::Box::new(gtk::Orientation::Vertical, 18);
        root.append(&head);
        root.append(&tags);
        root.append(&above);
        root.append(&fields_section);
        root.append(&below);
        let viewport = gtk::Viewport::builder()
            .scroll_to_focus(true)
            .child(&root)
            .build();
        *self.edit.borrow_mut() = Some(EditForm {
            root: root.clone(),
            viewport,
            head,
            title,
            description,
            tags,
            entry,
            above,
            fields_section,
            fields_group,
            fields: RefCell::default(),
            below,
            on_save,
            on_pick,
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
            Some(edit) if self.form.get() == Form::Editing => edit.above.clone(),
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
        *self.state.borrow_mut() = Some(state.clone());
        self.choose_form();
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
        // The tag entry and the rows are set in place and never drawn again.
        if self.form.get() == Form::Editing
            && let Some(edit) = &*self.edit.borrow()
        {
            let tags = state
                .details
                .as_ref()
                .map(|details| details.tags.as_slice())
                .unwrap_or_default();
            edit.entry.update(drawn.item.clone(), tags);
            self.update_rows(edit, state, pane);
        }
        if self.drawn.borrow().as_ref() == Some(&drawn) {
            return;
        }
        // A rebuild removes what had the focus: it goes back to the media.
        let drawn_into = self.sections_box();
        let focus = self.root.root().and_then(|root| root.focus());
        let in_drawn = |widget: &gtk::Widget| {
            focus
                .as_ref()
                .is_some_and(|focus| focus.is_ancestor(widget))
        };
        let had_focus = in_drawn(drawn_into.upcast_ref())
            || self.edit.borrow().as_ref().is_some_and(|edit| {
                self.form.get() == Form::Editing && in_drawn(edit.below.upcast_ref())
            });
        // The form's own parts are not drawn again, but they give way to the load's
        // failure or to an item that is gone.
        let in_form = self.edit.borrow().as_ref().is_some_and(|edit| {
            self.form.get() == Form::Editing
                && (in_drawn(edit.tags.upcast_ref())
                    || in_drawn(edit.head.upcast_ref())
                    || in_drawn(edit.fields_section.upcast_ref()))
        });
        self.draw(&drawn);
        if had_focus {
            self.focus_target.grab_focus();
        }
        if in_form {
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

    fn draw(self: &Rc<Self>, drawn: &Drawn) {
        self.retry_button.borrow_mut().take();
        let editing = self.form.get() == Form::Editing;
        let into = self.sections_box();
        while let Some(child) = into.first_child() {
            into.remove(&child);
        }
        // The editing form's title, description, tag entry and fields are its own and
        // stay; they show unless the read failed or the item is gone.
        if let Some(edit) = &*self.edit.borrow()
            && editing
        {
            while let Some(child) = edit.below.first_child() {
                edit.below.remove(&child);
            }
            let shown = details::tags_shown(drawn.state);
            edit.head.set_visible(shown);
            edit.tags.set_visible(shown);
            edit.fields_section.set_visible(shown);
        }
        if drawn.state == PaneState::Gone {
            return;
        }
        let details = drawn.details.as_ref();
        let description = details
            .and_then(|details| details.description.clone())
            .filter(|description| !description.is_empty());
        if !editing && (drawn.title.is_some() || description.is_some()) {
            let head = gtk::Box::new(gtk::Orientation::Vertical, 6);
            if let Some(title) = &drawn.title {
                head.append(&text_label(title, &["title-2"]));
            }
            if let Some(description) = &description {
                head.append(&text_label(description, &["dim-label"]));
            }
            self.content.append(&head);
        }
        match drawn.state {
            PaneState::Title | PaneState::Gone => {}
            // The editing form shows it at the end of the Title row.
            PaneState::Spinner if editing => {}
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

    /// Sets the rows typed in to `state`: each shows what the library holds, or is empty
    /// and takes no change while the details are read, failed or gone.
    fn update_rows(self: &Rc<Self>, edit: &EditForm, state: &ViewerState, pane: PaneState) {
        let item = state.item.as_ref().map(|item| item.id.as_str());
        match (&state.details, item, pane) {
            (Some(details), Some(item), PaneState::Ready) => {
                let held = |text: &Option<String>| text.clone().unwrap_or_default();
                edit.title.set_loading(false);
                edit.title.show(item, &held(&details.title), None);
                edit.description
                    .show(item, &held(&details.description), None);
                self.sync_fields(edit, item, &details.fields);
            }
            _ => {
                for row in edit.typed_rows() {
                    row.unload();
                }
                edit.title.set_loading(pane == PaneState::Spinner);
                for entry in &*edit.fields.borrow() {
                    match &entry.row {
                        FieldRow::Property(row) => row.update("", None),
                        FieldRow::Pick(row) => row.unload(),
                        FieldRow::Typed(_) => {}
                    }
                }
            }
        }
    }

    /// Sets the fields' rows as `fields` lists them: made again only when the keys or
    /// their shapes change, set in place otherwise.
    fn sync_fields(self: &Rc<Self>, edit: &EditForm, item: &str, fields: &[DetailsField]) {
        let changed = {
            let entries = edit.fields.borrow();
            let current: Vec<_> = entries
                .iter()
                .map(|entry| (entry.key.as_str(), entry.shape))
                .collect();
            let wanted: Vec<_> = fields
                .iter()
                .map(|field| (field.key.as_str(), shape_of(field)))
                .collect();
            layout_changed(&current, &wanted)
        };
        if changed {
            self.relayout_fields(edit, fields);
        }
        let zone = glib::TimeZone::local();
        for (entry, field) in edit.fields.borrow().iter().zip(fields) {
            let name = details::field_name(field);
            match &entry.row {
                FieldRow::Typed(row) => {
                    row.set_name(&name);
                    row.show(item, &value_text(field.value.as_ref()), field.link.clone());
                }
                FieldRow::Pick(row) => {
                    row.set_name(&name);
                    row.show(item, field, &zone);
                }
                FieldRow::Property(row) => row.update(&name, details::field_shown(field, &zone)),
            }
        }
    }

    /// Puts the fields' rows in the order of `fields`. A row whose key and shape stay is
    /// kept, with what is typed in it; one for a field that is no more, or that has
    /// another shape, goes, and text not saved in it is dropped with a toast.
    fn relayout_fields(self: &Rc<Self>, edit: &EditForm, fields: &[DetailsField]) {
        let focused = edit
            .typed_rows()
            .into_iter()
            .find(|row| row.has_focus())
            .map(|row| (row.key().to_owned(), row.cursor()));
        let focused_pick = edit
            .pick_rows()
            .into_iter()
            .find(|row| row.has_focus())
            .map(|row| row.key().to_owned());
        self.relaying.set(true);
        let wanted: HashMap<&str, Shape> = fields
            .iter()
            .map(|field| (field.key.as_str(), shape_of(field)))
            .collect();
        let mut kept: HashMap<String, FieldEntry> = HashMap::new();
        let mut dropped = Vec::new();
        for entry in edit.fields.take() {
            let stays = wanted.get(entry.key.as_str()) == Some(&entry.shape);
            if !stays && let FieldRow::Typed(row) = &entry.row {
                let text = row.text();
                if row.model().dropped(&text) {
                    dropped.push(row.name());
                }
                // Its text is gone: leaving it must not save it.
                row.unload();
            }
            for widget in entry.widgets() {
                edit.fields_group.remove(&widget);
            }
            if stays {
                kept.insert(entry.key.clone(), entry);
            }
        }
        let mut entries = Vec::new();
        for field in fields {
            let entry = kept
                .remove(&field.key)
                .unwrap_or_else(|| self.new_entry(edit, field));
            for widget in entry.widgets() {
                edit.fields_group.add(&widget);
            }
            entries.push(entry);
        }
        *edit.fields.borrow_mut() = entries;
        if let Some((key, cursor)) = focused
            && let Some(row) = edit.typed_rows().into_iter().find(|row| row.key() == key)
            && !row.has_focus()
        {
            row.restore_focus(cursor);
        }
        if let Some(key) = focused_pick
            && let Some(row) = edit.pick_rows().into_iter().find(|row| row.key() == key)
            && !row.has_focus()
        {
            row.focus();
        }
        self.relaying.set(false);
        if !dropped.is_empty() {
            (self.events.dropped)(&dropped, &(self.events.item_name)());
        }
    }

    fn new_entry(&self, edit: &EditForm, field: &DetailsField) -> FieldEntry {
        let shape = shape_of(field);
        let row = match shape {
            Shape::Typed(kind) => FieldRow::Typed(TypedRow::new(
                &field.key,
                &details::field_name(field),
                kind,
                field.key == "source" || kind == RowKind::Url,
                edit.on_save.clone(),
            )),
            Shape::Pick(kind) => FieldRow::Pick(PickRow::new(
                &field.key,
                &details::field_name(field),
                kind,
                edit.on_pick.clone(),
            )),
            Shape::Property => FieldRow::Property(PropertyRow::new()),
        };
        FieldEntry {
            key: field.key.clone(),
            shape,
            row,
        }
    }

    /// Every row typed in.
    fn rows(&self) -> Vec<Rc<TypedRow>> {
        self.edit
            .borrow()
            .as_ref()
            .map(EditForm::typed_rows)
            .unwrap_or_default()
    }

    /// Saves the text of `row` to the item it began on, when it is not what the library
    /// holds.
    fn save_row(&self, row: &Rc<TypedRow>) {
        if self.relaying.get() {
            return;
        }
        let text = row.text();
        let save = row.model().save(&text);
        if let Save::Send {
            item,
            change,
            token,
        } = save
        {
            let title = (self.events.item_name)();
            let weak = Rc::downgrade(row);
            let kind = row.kind();
            let answered_item = item.clone();
            (self.events.field)(
                item,
                title,
                (row.key().to_owned(), row.name()),
                change,
                Box::new(move |result| {
                    let error = result.as_ref().err().map(|error| outcome_of(error, kind));
                    match weak.upgrade() {
                        Some(row) => row.answered(&answered_item, token, error),
                        None => error.is_none(),
                    }
                }),
            );
        }
        row.refresh();
    }

    /// Something was picked in `row`: it is sent to the item the row shows.
    fn pick(&self, row: &Rc<PickRow>, change: Change) {
        if self.relaying.get() {
            return;
        }
        if let Some(item) = row.item() {
            let title = (self.events.item_name)();
            (self.events.pick)(item, title, (row.key().to_owned(), row.name()), change);
        }
    }

    /// Whether a date's popover or a list of choices is open.
    pub fn popover_open(&self) -> bool {
        self.form.get() == Form::Editing
            && self.edit.borrow().as_ref().is_some_and(|edit| {
                edit.pick_rows()
                    .iter()
                    .any(|row| row.open_popover().is_some())
            })
    }

    /// Closes the popover that is open.
    pub fn close_popover(&self) {
        if let Some(edit) = &*self.edit.borrow() {
            for row in edit.pick_rows() {
                row.close_popover();
            }
        }
    }

    /// Saves every row's text: the details close, the window closes.
    pub fn save_typed(&self) {
        for row in self.rows() {
            self.save_row(&row);
        }
    }

    /// The item is left, `item_name` naming it: text typed goes to the item it was typed
    /// on, and what cannot be saved is dropped with a toast. Called before the pane shows
    /// the next item.
    pub fn leave_item(&self, item_name: &str) {
        let mut dropped = Vec::new();
        for row in self.rows() {
            let text = row.text();
            let left = row.model().leave(&text);
            match left {
                Left::Sent { item, change } => (self.events.field)(
                    item,
                    item_name.to_owned(),
                    (row.key().to_owned(), row.name()),
                    change,
                    Box::new(|_| false),
                ),
                Left::Dropped => dropped.push(row.name()),
                Left::Nothing => {}
            }
            row.refresh();
        }
        if !dropped.is_empty() {
            (self.events.dropped)(&dropped, item_name);
        }
    }

    /// The form gives way to the other: text not saved is dropped as it is when the item
    /// is left.
    fn drop_rows(&self) {
        let mut dropped = Vec::new();
        for row in self.rows() {
            let text = row.text();
            if row.model().dropped(&text) {
                dropped.push(row.name());
            }
            row.unload();
        }
        if !dropped.is_empty() {
            (self.events.dropped)(&dropped, &(self.events.item_name)());
        }
    }

    /// The row typed in that has the focus.
    fn focused_row(&self) -> Option<Rc<TypedRow>> {
        if self.form.get() != Form::Editing {
            return None;
        }
        self.rows().into_iter().find(|row| row.has_focus())
    }

    /// Whether the focus is in a row that holds text Escape would put back.
    pub fn row_text_unsaved(&self) -> bool {
        self.focused_row().is_some_and(|row| row.has_unsaved())
    }

    /// Escape: puts back what the library holds in the row with the focus.
    pub fn put_back_text(&self) {
        if let Some(row) = self.focused_row() {
            row.put_back();
        }
    }

    /// Shows a spinner at the end of each row whose key `busy` says is slow.
    pub fn set_busy(&self, busy: &dyn Fn(&str) -> bool) {
        for row in self.rows() {
            row.set_busy(busy(row.key()));
        }
        if let Some(edit) = &*self.edit.borrow() {
            for row in edit.pick_rows() {
                row.set_busy(busy(row.key()));
            }
        }
    }

    /// The sections that have something in them. The editing form keeps its Fields.
    fn sections(self: &Rc<Self>, details: &Details) {
        let editing = self.form.get() == Form::Editing;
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
        if editing {
            let group = adw::PreferencesGroup::new();
            for (name, value) in details::file_rows(&details.files) {
                group.add(&property_row(&name, &value));
            }
            if let Some(edit) = &*self.edit.borrow() {
                let section = gtk::Box::new(gtk::Orientation::Vertical, 6);
                section.append(&text_label(strings::details_file(), &["heading"]));
                section.append(&group);
                edit.below.append(&section);
            }
            return;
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

#[cfg(test)]
mod tests {
    use super::*;
    use hoard_core::viewer::DetailsValue;

    fn field(key: &str, kind: FieldKind, editable: bool) -> DetailsField {
        DetailsField {
            key: key.to_owned(),
            name: Some(key.to_owned()),
            kind,
            value: None::<DetailsValue>,
            editable,
            choices: Vec::new(),
            link: None,
        }
    }

    const TEXT: Shape = Shape::Typed(RowKind::Text);

    #[test]
    fn a_field_is_typed_in_when_its_kind_is_and_it_can_be_edited() {
        assert_eq!(shape_of(&field("a", FieldKind::Text, true)), TEXT);
        assert_eq!(
            shape_of(&field("a", FieldKind::Url, true)),
            Shape::Typed(RowKind::Url)
        );
        assert_eq!(
            shape_of(&field("a", FieldKind::Number, true)),
            Shape::Typed(RowKind::Number)
        );
        assert_eq!(
            shape_of(&field("a", FieldKind::Text, false)),
            Shape::Property
        );
        // A field that is picked from, and one nobody edits.
        for (kind, pick) in [
            (FieldKind::Rating, PickKind::Rating),
            (FieldKind::Date, PickKind::Date),
            (FieldKind::YesNo, PickKind::YesNo),
            (FieldKind::Choice, PickKind::Choice),
        ] {
            assert_eq!(shape_of(&field("a", kind, true)), Shape::Pick(pick));
            assert_eq!(shape_of(&field("a", kind, false)), Shape::Property);
        }
        assert_eq!(
            shape_of(&field("added", FieldKind::Moment, true)),
            Shape::Property
        );
    }

    #[test]
    fn the_rows_are_laid_out_again_only_when_keys_or_shapes_change() {
        let same = [("artist", TEXT), ("added", Shape::Property)];
        assert!(!layout_changed(&same, &same));
        // A field renamed keeps its key: nothing moves.
        assert!(!layout_changed(
            &same,
            &[("artist", TEXT), ("added", Shape::Property)]
        ));
        // Defined, deleted, moved, or of another type.
        assert!(layout_changed(&same, &[("artist", TEXT)]));
        assert!(layout_changed(&same[..1], &same));
        assert!(layout_changed(
            &same,
            &[("added", Shape::Property), ("artist", TEXT)]
        ));
        assert!(layout_changed(
            &same,
            &[
                ("artist", Shape::Typed(RowKind::Number)),
                ("added", Shape::Property)
            ]
        ));
        assert!(layout_changed(
            &same,
            &[("artist", TEXT), ("moved", Shape::Property)]
        ));
    }
}
