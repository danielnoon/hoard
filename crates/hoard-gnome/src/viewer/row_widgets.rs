//! The widgets of one row typed in, in the details' editing form: an `AdwEntryRow` (or the
//! description's text view in a row of its own), the note under it, its spinner and its
//! link button (docs/design/gnome-screens.md, A row for each type of field, Title and
//! description, An edit that is not saved).
//!
//! What decides is [`text_rows::Row`]; this only holds the widgets and tells it what
//! happened.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use adw::prelude::*;
use gtk::{gdk, gio, glib};

use crate::strings;

use super::text_rows::{Fill, Row, RowKind};

/// What a row asks of the form that holds it.
pub type OnSave = Rc<dyn Fn(&Rc<TypedRow>)>;

/// The most a web address takes, in characters.
const URL_CHARS: i32 = 2048;
/// How many lines tall the description grows before it scrolls.
const DESCRIPTION_LINES: i32 = 8;

/// The widget the text is typed in.
enum Editor {
    Entry(adw::EntryRow),
    Description {
        row: adw::PreferencesRow,
        view: gtk::TextView,
        /// The caption alone, large where the text would be, while the row is empty and
        /// without the focus.
        resting: gtk::Label,
        /// The caption small above the text, otherwise.
        raised: gtk::Label,
    },
}

pub struct TypedRow {
    /// The key the core names the field by: `title`, `description`, a field's key.
    key: String,
    name: RefCell<String>,
    editor: Editor,
    model: RefCell<Row>,
    /// Set while the text is put in by the library's value, not typed.
    quiet: Cell<bool>,
    note: gtk::ListBoxRow,
    note_label: gtk::Label,
    try_again: gtk::Button,
    spinner: adw::Spinner,
    busy: Cell<bool>,
    loading: Cell<bool>,
    link: Option<gtk::Button>,
    /// The address the link button opens.
    target: Rc<RefCell<Option<String>>>,
}

impl TypedRow {
    /// A row for the field `key`, called `name`, whose text is read as `kind`. `link` is
    /// whether it has the button that opens the address in it.
    pub fn new(key: &str, name: &str, kind: RowKind, link: bool, on_save: OnSave) -> Rc<TypedRow> {
        let (editor, spinner) = if key == "description" {
            description_editor(name)
        } else {
            let entry = adw::EntryRow::builder().title(name).build();
            match kind {
                RowKind::Url => {
                    entry.set_input_purpose(gtk::InputPurpose::Url);
                    if let Some(text) = entry
                        .delegate()
                        .and_then(|delegate| delegate.downcast::<gtk::Text>().ok())
                    {
                        text.set_max_length(URL_CHARS);
                    }
                }
                RowKind::Number => entry.set_input_purpose(gtk::InputPurpose::Number),
                RowKind::Text => {}
            }
            let spinner = spinner();
            entry.add_suffix(&spinner);
            (Editor::Entry(entry), spinner)
        };
        let target: Rc<RefCell<Option<String>>> = Rc::default();
        let link = link.then(|| {
            let button = gtk::Button::builder()
                .icon_name("adw-external-link-symbolic")
                .tooltip_text(strings::open_link())
                .valign(gtk::Align::Center)
                .css_classes(["flat"])
                .visible(false)
                .build();
            button.connect_clicked({
                let target = target.clone();
                move |button| {
                    let Some(address) = target.borrow().clone() else {
                        return;
                    };
                    let window = button.root().and_downcast::<gtk::Window>();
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
            button
        });
        if let (Some(button), Editor::Entry(entry)) = (&link, &editor) {
            entry.add_suffix(button);
        }
        let (note, note_label, try_again) = note_row();
        let row = Rc::new(TypedRow {
            key: key.to_owned(),
            name: RefCell::new(name.to_owned()),
            editor,
            model: RefCell::new(Row::new(kind)),
            quiet: Cell::new(false),
            note,
            note_label,
            try_again,
            spinner,
            busy: Cell::new(false),
            loading: Cell::new(false),
            link,
            target,
        });
        row.connect(&on_save);
        row.set_editable(false);
        row
    }

    fn connect(self: &Rc<Self>, on_save: &OnSave) {
        // The row holds its own handlers, so they hold it weakly.
        let weak = Rc::downgrade(self);
        let changed = {
            let weak = weak.clone();
            move || {
                if let Some(row) = weak.upgrade()
                    && !row.quiet.get()
                {
                    let text = row.text();
                    let fill = row.model.borrow_mut().text_changed(&text);
                    if let Fill::Set(text) = fill {
                        row.set_text(&text);
                    }
                    row.refresh();
                }
            }
        };
        let focus = gtk::EventControllerFocus::new();
        focus.connect_leave({
            let (weak, on_save) = (weak.clone(), on_save.clone());
            move |controller| {
                let Some(row) = weak.upgrade() else { return };
                // The window losing the keyboard is not the focus leaving the row: the
                // text keeps its place, unsaved.
                let window_active = controller
                    .widget()
                    .and_then(|widget| widget.root())
                    .and_downcast::<gtk::Window>()
                    .is_none_or(|window| window.is_active());
                if window_active {
                    on_save(&row);
                }
            }
        });
        self.try_again.connect_clicked({
            let (weak, on_save) = (weak.clone(), on_save.clone());
            move |_| {
                if let Some(row) = weak.upgrade() {
                    on_save(&row);
                }
            }
        });
        match &self.editor {
            Editor::Entry(entry) => {
                entry.connect_changed(move |_| changed());
                entry.connect_entry_activated({
                    let (weak, on_save) = (weak.clone(), on_save.clone());
                    move |_| {
                        if let Some(row) = weak.upgrade() {
                            on_save(&row);
                        }
                    }
                });
                entry.add_controller(focus);
            }
            Editor::Description { row, view, .. } => {
                view.buffer().connect_changed({
                    let weak = weak.clone();
                    move |_| {
                        changed();
                        if let Some(row) = weak.upgrade() {
                            row.rest(None);
                        }
                    }
                });
                focus.connect_enter({
                    let weak = weak.clone();
                    move |_| {
                        if let Some(row) = weak.upgrade() {
                            row.rest(Some(true));
                        }
                    }
                });
                focus.connect_leave({
                    let weak = weak.clone();
                    move |_| {
                        if let Some(row) = weak.upgrade() {
                            row.rest(Some(false));
                        }
                    }
                });
                // Ctrl+Enter saves, where Enter is a new line.
                let keys = gtk::EventControllerKey::new();
                keys.set_propagation_phase(gtk::PropagationPhase::Capture);
                keys.connect_key_pressed({
                    let (weak, on_save) = (weak.clone(), on_save.clone());
                    move |_, key, _, modifiers| {
                        let enter = matches!(key, gdk::Key::Return | gdk::Key::KP_Enter);
                        if enter && modifiers.contains(gdk::ModifierType::CONTROL_MASK) {
                            if let Some(row) = weak.upgrade() {
                                on_save(&row);
                            }
                            return glib::Propagation::Stop;
                        }
                        glib::Propagation::Proceed
                    }
                });
                view.add_controller(keys);
                row.add_controller(focus);
                // A click on the row, off the text, puts the cursor in it.
                let click = gtk::GestureClick::new();
                click.connect_released({
                    let view = view.clone();
                    move |_, _, _, _| {
                        view.grab_focus();
                    }
                });
                row.add_controller(click);
            }
        }
    }

    /// The key the core names the field by.
    pub fn key(&self) -> &str {
        &self.key
    }

    /// The name the row shows and a toast calls it by.
    pub fn name(&self) -> String {
        self.name.borrow().clone()
    }

    pub fn set_name(&self, name: &str) {
        if *self.name.borrow() == name {
            return;
        }
        *self.name.borrow_mut() = name.to_owned();
        match &self.editor {
            Editor::Entry(entry) => entry.set_title(name),
            Editor::Description {
                row,
                resting,
                raised,
                ..
            } => {
                row.set_title(name);
                resting.set_label(name);
                raised.set_label(name);
            }
        }
    }

    /// Draws the Description as its caption alone when it is empty and has not the
    /// focus, as an empty entry row shows its title; `focused` says whether it has the
    /// focus where the focus is changing and has not yet.
    fn rest(&self, focused: Option<bool>) {
        if let Editor::Description {
            resting, raised, ..
        } = &self.editor
        {
            let focused = focused.unwrap_or_else(|| self.has_focus());
            let rests = self.text().is_empty() && !focused;
            resting.set_visible(rests);
            raised.set_visible(!rests);
        }
    }

    pub fn kind(&self) -> RowKind {
        self.model.borrow().kind()
    }

    /// The row's widget, which goes in the group.
    pub fn row(&self) -> gtk::Widget {
        match &self.editor {
            Editor::Entry(entry) => entry.clone().upcast(),
            Editor::Description { row, .. } => row.clone().upcast(),
        }
    }

    /// The note under it, which goes in the group directly after.
    pub fn note_row(&self) -> gtk::Widget {
        self.note.clone().upcast()
    }

    /// Whether the focus is in the row.
    pub fn has_focus(&self) -> bool {
        let row = self.row();
        row.root()
            .and_then(|root| root.focus())
            .is_some_and(|focus| focus == row || focus.is_ancestor(&row))
    }

    /// The text as it is typed.
    pub fn text(&self) -> String {
        match &self.editor {
            Editor::Entry(entry) => entry.text().to_string(),
            Editor::Description { view, .. } => {
                let buffer = view.buffer();
                buffer
                    .text(&buffer.start_iter(), &buffer.end_iter(), false)
                    .to_string()
            }
        }
    }

    fn set_text(&self, text: &str) {
        self.quiet.set(true);
        match &self.editor {
            Editor::Entry(entry) => entry.set_text(text),
            Editor::Description { view, .. } => view.buffer().set_text(text),
        }
        self.quiet.set(false);
        self.rest(None);
    }

    /// Whether the row takes typing: not while the item's details are read. A row that
    /// does not is not insensitive, so that it keeps the focus.
    pub fn set_editable(&self, editable: bool) {
        match &self.editor {
            Editor::Entry(entry) => entry.set_editable(editable),
            Editor::Description { view, .. } => view.set_editable(editable),
        }
    }

    /// The row shows `held`, the library's value for the item `item`, and `link`, the
    /// address it opens.
    pub fn show(&self, item: &str, held: &str, link: Option<String>) {
        let text = self.text();
        let fill = self.model.borrow_mut().show(item, held, &text);
        if let Fill::Set(text) = fill {
            self.set_text(&text);
        }
        self.set_editable(true);
        self.set_link(link);
        self.refresh();
    }

    /// The row has no item: empty, and takes no change.
    pub fn unload(&self) {
        let kind = self.kind();
        *self.model.borrow_mut() = Row::new(kind);
        self.set_text("");
        self.set_editable(false);
        self.set_link(None);
        self.refresh();
    }

    fn set_link(&self, link: Option<String>) {
        if let Some(button) = &self.link {
            button.set_visible(link.is_some());
        }
        *self.target.borrow_mut() = link;
    }

    /// The model, for what only it decides.
    pub fn model(&self) -> std::cell::RefMut<'_, Row> {
        self.model.borrow_mut()
    }

    /// The answer to the save with `token` of the item `item`, `error` being what went
    /// wrong. Whether the row took it: a failure it did not is for a toast.
    pub fn answered(
        &self,
        item: &str,
        token: u64,
        error: Option<super::text_rows::Outcome>,
    ) -> bool {
        let text = self.text();
        let answered = self.model.borrow_mut().answered(item, token, &text, error);
        if let Fill::Set(text) = answered.fill {
            self.set_text(&text);
        }
        self.refresh();
        answered.handled
    }

    /// Escape: puts back what the library holds. Whether there was text to put back.
    pub fn put_back(&self) -> bool {
        let text = self.text();
        let put = self.model.borrow_mut().put_back(&text);
        match put {
            Some(held) => {
                self.set_text(&held);
                self.refresh();
                true
            }
            None => false,
        }
    }

    /// Whether the row holds text that Escape would put back.
    pub fn has_unsaved(&self) -> bool {
        let text = self.text();
        let model = self.model.borrow();
        model.unsaved(&text) || model.mark().changed
    }

    /// Draws the note, the `error` style and the spinner as the model has them.
    pub fn refresh(&self) {
        let mark = self.model.borrow().mark();
        let note = mark.note();
        match &note {
            Some(note) => {
                self.note_label.set_label(&note.sentences.join(". "));
                self.try_again.set_visible(note.try_again);
            }
            None => self.try_again.set_visible(false),
        }
        self.note.set_visible(note.is_some());
        let widget = self.row();
        if mark.failure.is_some() {
            widget.add_css_class("error");
        } else {
            widget.remove_css_class("error");
        }
        self.spinner
            .set_visible(self.busy.get() || self.loading.get());
    }

    /// A save is past a second without an answer.
    pub fn set_busy(&self, busy: bool) {
        if self.busy.replace(busy) != busy {
            self.refresh();
        }
    }

    /// The item's details are past a second in being read.
    pub fn set_loading(&self, loading: bool) {
        if self.loading.replace(loading) != loading {
            self.refresh();
        }
    }

    /// Where the cursor is in the text, in characters.
    pub fn cursor(&self) -> i32 {
        match &self.editor {
            Editor::Entry(entry) => entry.position(),
            Editor::Description { view, .. } => view.buffer().cursor_position(),
        }
    }

    /// Takes the focus back with the cursor at `cursor`, and nothing selected.
    pub fn restore_focus(&self, cursor: i32) {
        match &self.editor {
            Editor::Entry(entry) => {
                match entry
                    .delegate()
                    .and_then(|delegate| delegate.downcast::<gtk::Text>().ok())
                {
                    Some(text) => {
                        text.grab_focus_without_selecting();
                    }
                    None => {
                        entry.grab_focus();
                    }
                }
                entry.set_position(cursor);
            }
            Editor::Description { view, .. } => {
                view.grab_focus();
                let buffer = view.buffer();
                buffer.place_cursor(&buffer.iter_at_offset(cursor));
            }
        }
    }
}

fn spinner() -> adw::Spinner {
    adw::Spinner::builder()
        .valign(gtk::Align::Center)
        .width_request(16)
        .height_request(16)
        .visible(false)
        .build()
}

/// The description: a caption over a text view that wraps, as tall as its text up to
/// eight lines and scrolling beyond them.
fn description_editor(name: &str) -> (Editor, adw::Spinner) {
    let view = gtk::TextView::builder()
        .wrap_mode(gtk::WrapMode::WordChar)
        .accepts_tab(false)
        .top_margin(2)
        .bottom_margin(8)
        .left_margin(0)
        .right_margin(0)
        .css_classes(["hoard-description"])
        .build();
    let line = view.create_pango_layout(Some("Ag")).pixel_size().1.max(16);
    let scrolled = gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::Never)
        .propagate_natural_height(true)
        .max_content_height(line * DESCRIPTION_LINES)
        .child(&view)
        .build();
    let raised = gtk::Label::builder()
        .label(name)
        .xalign(0.0)
        .hexpand(true)
        .visible(false)
        .css_classes(["caption", "dim-label"])
        .build();
    let resting = gtk::Label::builder()
        .label(name)
        .xalign(0.0)
        .halign(gtk::Align::Start)
        .valign(gtk::Align::Center)
        .can_target(false)
        .css_classes(["dim-label"])
        .build();
    let spinner = spinner();
    let head = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    head.append(&raised);
    head.append(&spinner);
    // The text over which the caption lies while the row rests.
    let text = gtk::Overlay::new();
    text.set_child(Some(&scrolled));
    text.add_overlay(&resting);
    let body = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .margin_top(8)
        .margin_start(12)
        .margin_end(12)
        .height_request(56)
        .build();
    body.append(&head);
    body.append(&text);
    let row = adw::PreferencesRow::builder()
        .title(name)
        .activatable(false)
        .focusable(false)
        .child(&body)
        .build();
    (
        Editor::Description {
            row,
            view,
            resting,
            raised,
        },
        spinner,
    )
}

/// The note under a row: a warning's icon, the sentence in small text and, when the
/// outcome gives one, a flat button.
fn note_row() -> (gtk::ListBoxRow, gtk::Label, gtk::Button) {
    let label = gtk::Label::builder()
        .xalign(0.0)
        .hexpand(true)
        .wrap(true)
        .wrap_mode(gtk::pango::WrapMode::WordChar)
        .css_classes(["caption"])
        .build();
    let try_again = gtk::Button::builder()
        .label(strings::try_again())
        .valign(gtk::Align::Center)
        .css_classes(["flat"])
        .visible(false)
        .build();
    let inside = gtk::Box::builder()
        .spacing(8)
        .margin_top(6)
        .margin_bottom(6)
        .margin_start(12)
        .margin_end(12)
        .build();
    inside.append(&gtk::Image::from_icon_name("dialog-warning-symbolic"));
    inside.append(&label);
    inside.append(&try_again);
    let row = gtk::ListBoxRow::builder()
        .activatable(false)
        .selectable(false)
        .focusable(false)
        .visible(false)
        .child(&inside)
        .build();
    (row, label, try_again)
}
