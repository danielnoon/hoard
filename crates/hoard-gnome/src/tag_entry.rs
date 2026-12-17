//! The tag entry: chips of tags, then a text field that suggests tags as it is typed
//! (docs/design/gnome-screens.md, Add With Options). Add With Options holds one, and the
//! details pane's tag editing reuses it.
//!
//! The model, [`TagChips`], has no widgets. The widget, [`TagEntry`], is a box styled as
//! an entry holding an `AdwWrapBox` of chips and a `GtkText`, with a popover of
//! suggestions hung from the box that never takes focus: the keys go to the text.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;

use adw::prelude::*;
use gtk::{gdk, glib};
use hoard_core::query::{QueryEditor, Suggestion, SuggestionKind, TextSpan};
use hoard_core::upload_queue::TagToAdd;

use crate::strings;

/// The longest a tag's name is.
const MAX_CHARS: i32 = 128;

/// The most suggestions asked for.
const SUGGESTED: u32 = 8;

/// One chip.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Chip {
    pub name: String,
    /// The tag's id; none for a name no tag has yet, which Add makes.
    pub id: Option<i64>,
}

/// The tag a suggestion is: its id and its own name (not the alias that matched).
fn tag_of(suggestion: &Suggestion) -> Option<(i64, &str)> {
    match &suggestion.kind {
        SuggestionKind::Tag { id, name, .. } => Some((*id, name)),
        SuggestionKind::Field { .. } => None,
    }
}

/// Whether `suggestion` is the tag called `wanted` (lowercase), by its name or by the alias
/// that matched.
fn is_called(suggestion: &Suggestion, wanted: &str) -> bool {
    match &suggestion.kind {
        SuggestionKind::Tag { name, alias, .. } => {
            name.to_lowercase() == wanted || (*alias && suggestion.shown.to_lowercase() == wanted)
        }
        SuggestionKind::Field { .. } => false,
    }
}

/// The chips of a tag entry.
#[derive(Debug, Default)]
pub struct TagChips {
    chips: Vec<Chip>,
}

impl TagChips {
    pub fn chips(&self) -> &[Chip] {
        &self.chips
    }

    fn has_name(&self, name: &str) -> bool {
        let name = name.to_lowercase();
        self.chips
            .iter()
            .any(|chip| chip.name.to_lowercase() == name)
    }

    /// Makes a chip of an existing tag, unless it has one. A field makes none.
    pub fn choose(&mut self, suggestion: &Suggestion) -> bool {
        let Some((id, name)) = tag_of(suggestion) else {
            return false;
        };
        if self.chips.iter().any(|chip| chip.id == Some(id)) || self.has_name(name) {
            return false;
        }
        self.chips.push(Chip {
            name: name.to_owned(),
            id: Some(id),
        });
        true
    }

    /// Enter or a comma with no row chosen: a chip of the suggestion whose tag is named
    /// `text` (trimmed, case ignored), else a new tag when `may_make`. Nothing for empty
    /// text or a name already chipped. Whether a chip was made.
    pub fn enter_text(&mut self, text: &str, suggestions: &[Suggestion], may_make: bool) -> bool {
        let text = text.trim();
        if text.is_empty() {
            return false;
        }
        let wanted = text.to_lowercase();
        if let Some(found) = suggestions
            .iter()
            .find(|suggestion| is_called(suggestion, &wanted))
        {
            return self.choose(found);
        }
        if !may_make || self.has_name(text) {
            return false;
        }
        self.chips.push(Chip {
            name: text.to_owned(),
            id: None,
        });
        true
    }

    /// Enter, a comma, Tab or a click: a chip of the row chosen, else of the text. Gives
    /// whether a chip was made and whether the text is to be cleared: it is when it made a
    /// chip, when a row was chosen, when it names a chip already there, and when it is
    /// empty; otherwise it stays.
    fn commit(
        &mut self,
        row: Option<Row>,
        text: &str,
        suggestions: &[Suggestion],
        may_make: bool,
    ) -> (bool, bool) {
        let chosen = row.is_some();
        let made = match row {
            Some(Row::Tag(suggestion)) => self.choose(&suggestion),
            Some(Row::New) | None => self.enter_text(text, suggestions, may_make),
        };
        let named = self.has_name(text.trim());
        (made, made || chosen || named || text.trim().is_empty())
    }

    pub fn remove(&mut self, index: usize) {
        if index < self.chips.len() {
            self.chips.remove(index);
        }
    }

    pub fn remove_last(&mut self) {
        self.chips.pop();
    }

    /// What an add takes: an existing tag by id, a new one by name.
    pub fn to_add(&self) -> Vec<TagToAdd> {
        self.chips
            .iter()
            .map(|chip| match chip.id {
                Some(id) => TagToAdd::Existing { id },
                None => TagToAdd::New {
                    name: chip.name.clone(),
                },
            })
            .collect()
    }
}

/// Whether the suggestions end in the row "New tag “text”": the role may make tags, the
/// text is not empty, no suggestion's tag is named so and no chip is.
pub fn offers_new(
    text: &str,
    suggestions: &[Suggestion],
    chips: &TagChips,
    may_make: bool,
) -> bool {
    let text = text.trim();
    let wanted = text.to_lowercase();
    may_make
        && !text.is_empty()
        && !chips.has_name(text)
        && !suggestions
            .iter()
            .any(|suggestion| is_called(suggestion, &wanted))
}

/// The row chosen after Up or Down among `rows`: none, then the first, on to the last,
/// then none again.
pub fn move_selection(selected: Option<usize>, rows: usize, down: bool) -> Option<usize> {
    if rows == 0 {
        return None;
    }
    match (selected, down) {
        (None, true) => Some(0),
        (None, false) => Some(rows - 1),
        (Some(at), true) => (at + 1 < rows).then_some(at + 1),
        (Some(at), false) => at.checked_sub(1),
    }
}

/// The bytes of `shown` the run `bold` (in characters) covers; none for an empty run.
fn bold_bytes(shown: &str, bold: TextSpan) -> Option<(usize, usize)> {
    let chars = shown.chars().count();
    let start = (bold.start as usize).min(chars);
    let end = (bold.end as usize).clamp(start, chars);
    let byte = |at: usize| shown.char_indices().nth(at).map_or(shown.len(), |(i, _)| i);
    (start != end).then(|| (byte(start), byte(end)))
}

/// What a row of the popover is.
#[derive(Clone)]
enum Row {
    Tag(Suggestion),
    /// "New tag “…”", of the text typed.
    New,
}

struct Inner {
    editor: Arc<QueryEditor>,
    may_make: Cell<bool>,
    root: gtk::Box,
    wrap: adw::WrapBox,
    text: gtk::Text,
    popover: gtk::Popover,
    list: gtk::ListBox,
    chips: RefCell<TagChips>,
    /// The chips' widgets, in order, in the wrap box before the text.
    shown: RefCell<Vec<gtk::Widget>>,
    suggestions: RefCell<Vec<Suggestion>>,
    rows: RefCell<Vec<Row>>,
    /// Numbers the changes of the text, so that an answer for an older one is dropped.
    generation: Cell<u64>,
}

/// The tag entry.
#[derive(Clone)]
pub struct TagEntry {
    inner: Rc<Inner>,
}

impl TagEntry {
    /// An entry that suggests with `editor` (made with `TextUnits::Chars`); `may_make` is
    /// whether a name no tag has makes a chip.
    pub fn new(editor: Arc<QueryEditor>, may_make: bool) -> TagEntry {
        let wrap = adw::WrapBox::builder()
            .child_spacing(6)
            .line_spacing(6)
            .hexpand(true)
            .build();
        let text = gtk::Text::builder()
            .max_length(MAX_CHARS)
            .placeholder_text(strings::add_tags_placeholder())
            .hexpand(true)
            .width_chars(8)
            .build();
        wrap.append(&text);
        let root = gtk::Box::builder().css_classes(["hoard-tag-entry"]).build();
        root.append(&wrap);
        let list = gtk::ListBox::builder()
            .selection_mode(gtk::SelectionMode::Single)
            .activate_on_single_click(true)
            .focusable(false)
            .css_classes(["navigation-sidebar"])
            .build();
        let popover = gtk::Popover::builder()
            .autohide(false)
            .has_arrow(false)
            .focusable(false)
            .position(gtk::PositionType::Bottom)
            .child(&list)
            .css_classes(["menu"])
            .build();
        popover.set_parent(&root);
        let inner = Rc::new(Inner {
            editor,
            may_make: Cell::new(may_make),
            root,
            wrap,
            text,
            popover,
            list,
            chips: RefCell::new(TagChips::default()),
            shown: RefCell::new(Vec::new()),
            suggestions: RefCell::new(Vec::new()),
            rows: RefCell::new(Vec::new()),
            generation: Cell::new(0),
        });
        inner.connect();
        TagEntry { inner }
    }

    /// The widget to put in a page.
    pub fn widget(&self) -> &gtk::Box {
        &self.inner.root
    }

    /// Whether a name no tag has makes a chip, as the role changes.
    pub fn set_may_make(&self, may_make: bool) {
        self.inner.may_make.set(may_make);
    }

    /// What an add takes.
    pub fn to_add(&self) -> Vec<TagToAdd> {
        self.inner.chips.borrow().to_add()
    }
}

impl Inner {
    fn connect(self: &Rc<Self>) {
        self.text.connect_changed({
            let inner = Rc::downgrade(self);
            move |_| {
                if let Some(inner) = inner.upgrade() {
                    inner.typed();
                }
            }
        });
        let keys = gtk::EventControllerKey::new();
        keys.set_propagation_phase(gtk::PropagationPhase::Capture);
        keys.connect_key_pressed({
            let inner = Rc::downgrade(self);
            move |_, key, _, state| match inner.upgrade() {
                Some(inner) => inner.key(key, state),
                None => glib::Propagation::Proceed,
            }
        });
        self.text.add_controller(keys);
        let focus = gtk::EventControllerFocus::new();
        focus.connect_leave({
            let inner = Rc::downgrade(self);
            move |_| {
                if let Some(inner) = inner.upgrade() {
                    inner.popover.popdown();
                    inner.list.unselect_all();
                }
            }
        });
        self.text.add_controller(focus);
        // A click in the field's blank part goes to the text.
        let click = gtk::GestureClick::new();
        click.connect_released({
            let text = self.text.downgrade();
            move |_, _, _, _| {
                if let Some(text) = text.upgrade() {
                    text.grab_focus();
                }
            }
        });
        self.root.add_controller(click);
        self.list.connect_row_activated({
            let inner = Rc::downgrade(self);
            move |_, row| {
                if let Some(inner) = inner.upgrade() {
                    inner.commit(Some(row.index() as usize));
                }
            }
        });
        self.root.connect_destroy({
            let popover = self.popover.downgrade();
            move |_| {
                if let Some(popover) = popover.upgrade() {
                    popover.unparent();
                }
            }
        });
        self.show_chips();
    }

    fn key(self: &Rc<Self>, key: gdk::Key, state: gdk::ModifierType) -> glib::Propagation {
        let plain = !state.intersects(
            gdk::ModifierType::CONTROL_MASK
                | gdk::ModifierType::ALT_MASK
                | gdk::ModifierType::SUPER_MASK,
        );
        let open = self.popover.is_visible();
        let empty = self.text.text().trim().is_empty();
        // A row is chosen only while the popover shows it.
        let selected = if open {
            self.list.selected_row().map(|row| row.index() as usize)
        } else {
            None
        };
        match key {
            gdk::Key::Up | gdk::Key::Down if open && plain => {
                let rows = self.rows.borrow().len();
                match move_selection(selected, rows, key == gdk::Key::Down) {
                    Some(at) => self
                        .list
                        .select_row(self.list.row_at_index(at as i32).as_ref()),
                    None => self.list.unselect_all(),
                }
                glib::Propagation::Stop
            }
            gdk::Key::Return | gdk::Key::KP_Enter if plain && !empty => {
                self.commit(selected);
                glib::Propagation::Stop
            }
            gdk::Key::comma if plain => {
                self.commit(selected);
                glib::Propagation::Stop
            }
            // Tab completes when it has something to complete; else focus moves on.
            gdk::Key::Tab if open && plain => {
                if self.commit(selected) {
                    glib::Propagation::Stop
                } else {
                    self.popover.popdown();
                    self.list.unselect_all();
                    glib::Propagation::Proceed
                }
            }
            gdk::Key::BackSpace
                if plain
                    && self.text.text().is_empty()
                    && !self.chips.borrow().chips().is_empty() =>
            {
                self.chips.borrow_mut().remove_last();
                self.chips_changed();
                glib::Propagation::Stop
            }
            gdk::Key::Escape if open => {
                self.popover.popdown();
                self.list.unselect_all();
                glib::Propagation::Stop
            }
            _ => glib::Propagation::Proceed,
        }
    }

    /// Makes a chip of the row chosen, else of the text typed, and clears the text when
    /// that is due. Whether a chip was made.
    fn commit(self: &Rc<Self>, row: Option<usize>) -> bool {
        let text = self.text.text().to_string();
        let row = row.and_then(|at| self.rows.borrow().get(at).cloned());
        let (made, clear) = self.chips.borrow_mut().commit(
            row,
            &text,
            &self.suggestions.borrow(),
            self.may_make.get(),
        );
        if clear {
            self.generation.set(self.generation.get() + 1);
            self.text.set_text("");
            self.clear_rows();
            self.popover.popdown();
        }
        if made {
            self.chips_changed();
        }
        made
    }

    /// Forgets the suggestions and the rows shown, and the row chosen.
    fn clear_rows(&self) {
        self.suggestions.borrow_mut().clear();
        self.rows.borrow_mut().clear();
        self.list.remove_all();
    }

    /// The text changed: asks for the suggestions of it.
    fn typed(self: &Rc<Self>) {
        let generation = self.generation.get() + 1;
        self.generation.set(generation);
        let text = self.text.text().to_string();
        // What was suggested is for the text before this one.
        self.clear_rows();
        if text.trim().is_empty() {
            self.popover.popdown();
            return;
        }
        let inner = self.clone();
        glib::spawn_future_local(async move {
            let found = inner.editor.suggest_tags(text, SUGGESTED).await;
            if inner.generation.get() != generation {
                return;
            }
            *inner.suggestions.borrow_mut() = found.unwrap_or_default();
            inner.show_suggestions();
        });
    }

    /// Fills the popover and opens it, or closes it when there is nothing to offer.
    fn show_suggestions(&self) {
        // An answer that comes after the focus has gone opens nothing.
        if !self.text.has_focus() {
            self.popover.popdown();
            return;
        }
        let text = self.text.text().to_string();
        let suggestions = self.suggestions.borrow().clone();
        let new = offers_new(
            &text,
            &suggestions,
            &self.chips.borrow(),
            self.may_make.get(),
        );
        let mut rows: Vec<Row> = suggestions.into_iter().map(Row::Tag).collect();
        if new {
            rows.push(Row::New);
        }
        self.list.remove_all();
        for row in &rows {
            let widget = match row {
                Row::Tag(suggestion) => tag_row(suggestion),
                Row::New => new_row(text.trim()),
            };
            let item = gtk::ListBoxRow::builder()
                .focusable(false)
                .child(&widget)
                .build();
            self.list.append(&item);
        }
        let empty = rows.is_empty();
        *self.rows.borrow_mut() = rows;
        if empty {
            self.popover.popdown();
            return;
        }
        // Hung from the field: its start edge and its width.
        let (width, height) = (self.root.width(), self.root.height());
        self.list.set_width_request(width);
        self.popover
            .set_pointing_to(Some(&gdk::Rectangle::new(0, 0, width, height)));
        self.popover.popup();
    }

    /// Shows the chips before the text, and the placeholder while there is none.
    fn show_chips(self: &Rc<Self>) {
        for widget in self.shown.borrow_mut().drain(..) {
            self.wrap.remove(&widget);
        }
        let chips = self.chips.borrow().chips().to_vec();
        let mut previous: Option<gtk::Widget> = None;
        for (index, chip) in chips.iter().enumerate() {
            let widget = self.chip(index, chip);
            self.wrap.insert_child_after(&widget, previous.as_ref());
            previous = Some(widget.clone().upcast());
            self.shown.borrow_mut().push(widget.upcast());
        }
        self.text
            .set_placeholder_text(chips.is_empty().then_some(strings::add_tags_placeholder()));
    }

    fn chip(self: &Rc<Self>, index: usize, chip: &Chip) -> gtk::Box {
        let widget = gtk::Box::builder()
            .spacing(4)
            .css_classes(["hoard-chip"])
            .build();
        widget.append(&gtk::Image::from_icon_name("tag-symbolic"));
        widget.append(
            &gtk::Label::builder()
                .label(&chip.name)
                .ellipsize(gtk::pango::EllipsizeMode::End)
                .max_width_chars(32)
                .build(),
        );
        if chip.id.is_none() {
            widget.append(&gtk::Image::from_icon_name("list-add-symbolic"));
        }
        let remove = gtk::Button::builder()
            .icon_name("window-close-symbolic")
            .tooltip_text(strings::remove())
            .css_classes(["flat", "circular"])
            .valign(gtk::Align::Center)
            .build();
        remove.connect_clicked({
            let inner = Rc::downgrade(self);
            move |_| {
                if let Some(inner) = inner.upgrade() {
                    inner.chips.borrow_mut().remove(index);
                    inner.chips_changed();
                }
            }
        });
        widget.append(&remove);
        widget
    }

    fn chips_changed(self: &Rc<Self>) {
        self.show_chips();
    }
}

/// A label of `text` with the bytes `bold` in bold; the text is shown as it is.
fn label(text: &str, bold: Option<(usize, usize)>, dim: bool) -> gtk::Label {
    let label = gtk::Label::builder().label(text).build();
    if dim {
        label.add_css_class("dim-label");
    }
    if let Some((start, end)) = bold {
        let attributes = gtk::pango::AttrList::new();
        let mut weight = gtk::pango::AttrInt::new_weight(gtk::pango::Weight::Bold);
        weight.set_start_index(start as u32);
        weight.set_end_index(end as u32);
        attributes.insert(weight);
        label.set_attributes(Some(&attributes));
    }
    label
}

/// A suggestion's row: the tag icon, its name with the typed part in bold, a dimmed
/// "in anatomy" or "also called sketchbook", and at the end the items it has.
fn tag_row(suggestion: &Suggestion) -> gtk::Box {
    let row = gtk::Box::builder().spacing(8).build();
    row.append(&gtk::Image::from_icon_name("tag-symbolic"));
    let SuggestionKind::Tag {
        name,
        parent,
        item_count,
        alias,
        ..
    } = &suggestion.kind
    else {
        return row;
    };
    let bold = bold_bytes(&suggestion.shown, suggestion.bold);
    if *alias {
        row.append(&label(name, None, false));
        // The alias ends the words, and the typed run is bold inside it.
        let words = strings::search_tag_alias(&suggestion.shown);
        let bold = words
            .strip_suffix(suggestion.shown.as_str())
            .zip(bold)
            .map(|(before, (start, end))| (before.len() + start, before.len() + end));
        row.append(&label(&words, bold, true));
    } else {
        row.append(&label(&suggestion.shown, bold, false));
        if let Some(parent) = parent {
            row.append(&label(&strings::search_tag_parent(parent), None, true));
        }
    }
    row.append(&gtk::Box::builder().hexpand(true).build());
    row.append(&label(&item_count.to_string(), None, true));
    row
}

/// The last row: the typed name as a tag that does not exist yet.
fn new_row(name: &str) -> gtk::Box {
    let row = gtk::Box::builder().spacing(8).build();
    row.append(&gtk::Image::from_icon_name("list-add-symbolic"));
    row.append(&gtk::Label::new(Some(&strings::new_tag_row(name))));
    row
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tag(id: i64, name: &str) -> Suggestion {
        Suggestion {
            shown: name.to_owned(),
            bold: TextSpan { start: 0, end: 1 },
            replacement: name.to_owned(),
            replaces: TextSpan { start: 0, end: 1 },
            kind: SuggestionKind::Tag {
                id,
                name: name.to_owned(),
                parent: None,
                item_count: 3,
                alias: false,
            },
        }
    }

    fn names(chips: &TagChips) -> Vec<String> {
        chips.chips().iter().map(|chip| chip.name.clone()).collect()
    }

    #[test]
    fn a_suggestion_chosen_makes_a_chip_once() {
        let mut chips = TagChips::default();
        assert!(chips.choose(&tag(4, "anatomy")));
        assert!(!chips.choose(&tag(4, "anatomy")));
        assert_eq!(names(&chips), ["anatomy"]);
        assert_eq!(chips.to_add(), vec![TagToAdd::Existing { id: 4 }]);
    }

    #[test]
    fn a_field_makes_no_chip() {
        let field = Suggestion {
            kind: SuggestionKind::Field {
                key: "rating:".to_owned(),
                name: None,
            },
            ..tag(1, "x")
        };
        assert!(!TagChips::default().choose(&field));
    }

    #[test]
    fn typed_text_is_the_tag_of_that_name_else_a_new_one() {
        let mut chips = TagChips::default();
        let suggestions = [tag(4, "Anatomy"), tag(5, "anatomy sketch")];
        assert!(chips.enter_text("  anatomy ", &suggestions, true));
        assert!(chips.enter_text("gestur", &suggestions, true));
        assert_eq!(
            chips.to_add(),
            vec![
                TagToAdd::Existing { id: 4 },
                TagToAdd::New {
                    name: "gestur".to_owned()
                }
            ]
        );
        assert_eq!(chips.chips()[1].id, None);
    }

    #[test]
    fn a_role_that_may_not_make_tags_makes_a_chip_of_an_existing_tag_only() {
        let mut chips = TagChips::default();
        assert!(!chips.enter_text("gestur", &[], false));
        assert!(chips.enter_text("anatomy", &[tag(4, "anatomy")], false));
        assert_eq!(names(&chips), ["anatomy"]);
    }

    #[test]
    fn empty_text_and_a_name_already_chipped_make_nothing() {
        let mut chips = TagChips::default();
        assert!(!chips.enter_text("", &[], true));
        assert!(!chips.enter_text("   ", &[], true));
        assert!(chips.enter_text("gestur", &[], true));
        assert!(!chips.enter_text("Gestur", &[], true));
        assert!(!chips.enter_text("gestur", &[tag(9, "gestur")], true));
        assert_eq!(names(&chips), ["gestur"]);
    }

    #[test]
    fn a_chip_is_removed_by_its_index_or_as_the_last() {
        let mut chips = TagChips::default();
        for name in ["a", "b", "c"] {
            chips.enter_text(name, &[], true);
        }
        chips.remove(1);
        assert_eq!(names(&chips), ["a", "c"]);
        chips.remove(7);
        chips.remove_last();
        assert_eq!(names(&chips), ["a"]);
        chips.remove_last();
        chips.remove_last();
        assert!(chips.chips().is_empty());
    }

    #[test]
    fn the_new_tag_row_is_offered_for_a_name_no_suggestion_or_chip_has() {
        let chips = TagChips::default();
        let suggestions = [tag(4, "gestural")];
        assert!(offers_new("gestur", &suggestions, &chips, true));
        assert!(!offers_new("Gestural", &suggestions, &chips, true));
        assert!(!offers_new("gestur", &suggestions, &chips, false));
        assert!(!offers_new("  ", &suggestions, &chips, true));
        let mut chipped = TagChips::default();
        chipped.enter_text("gestur", &[], true);
        assert!(!offers_new("gestur", &[], &chipped, true));
    }

    #[test]
    fn up_and_down_go_through_the_rows_and_none() {
        assert_eq!(move_selection(None, 3, true), Some(0));
        assert_eq!(move_selection(Some(0), 3, true), Some(1));
        assert_eq!(move_selection(Some(2), 3, true), None);
        assert_eq!(move_selection(None, 3, false), Some(2));
        assert_eq!(move_selection(Some(0), 3, false), None);
        assert_eq!(move_selection(None, 0, true), None);
    }

    #[test]
    fn the_matched_run_is_bold_in_bytes() {
        let bold = |shown, start, end| bold_bytes(shown, TextSpan { start, end });
        assert_eq!(bold("ab", 0, 1), Some((0, 1)));
        assert_eq!(bold("éé x", 1, 3), Some((2, 5)));
        assert_eq!(bold("ab", 1, 90), Some((1, 2)));
        assert_eq!(bold("ab", 1, 1), None);
    }

    fn alias(id: i64, name: &str, alias: &str) -> Suggestion {
        let mut suggestion = tag(id, name);
        suggestion.shown = alias.to_owned();
        if let SuggestionKind::Tag { alias, .. } = &mut suggestion.kind {
            *alias = true;
        }
        suggestion
    }

    #[test]
    fn an_alias_typed_in_full_is_its_tag_and_offers_no_new_one() {
        let suggestions = [alias(4, "drawing", "Sketchbook")];
        let mut chips = TagChips::default();
        assert!(!offers_new("sketchbook", &suggestions, &chips, true));
        assert!(chips.enter_text("sketchbook", &suggestions, false));
        assert_eq!(chips.to_add(), vec![TagToAdd::Existing { id: 4 }]);
        assert_eq!(names(&chips), ["drawing"]);
        // A part of the alias is neither.
        assert!(offers_new(
            "sketch",
            &suggestions,
            &TagChips::default(),
            true
        ));
    }

    #[test]
    fn typed_text_stays_unless_it_makes_a_chip_or_is_settled() {
        let mut chips = TagChips::default();
        // Unknown to a role that may not make tags: nothing, and the text stays.
        assert_eq!(chips.commit(None, "gestur", &[], false), (false, false));
        assert_eq!(chips.commit(None, "gestur", &[], true), (true, true));
        // Its name chipped already: no second chip, and the text goes.
        assert_eq!(chips.commit(None, "Gestur", &[], true), (false, true));
        assert_eq!(chips.commit(None, "  ", &[], true), (false, true));
        // A row chosen that is chipped already makes none, and the text goes.
        let row = Some(Row::Tag(tag(4, "anatomy")));
        assert_eq!(chips.commit(row.clone(), "ana", &[], true), (true, true));
        assert_eq!(chips.commit(row, "ana", &[], true), (false, true));
        // The row for a new tag takes the text.
        assert_eq!(
            chips.commit(Some(Row::New), "hands", &[], true),
            (true, true)
        );
        assert_eq!(chips.chips().len(), 3);
    }
}
