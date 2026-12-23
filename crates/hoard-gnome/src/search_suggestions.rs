//! The search entry's suggestions (docs/design/gnome-screens.md, Suggestions): the
//! completions of the word at the cursor, in a popover hung from the entry that never
//! takes focus. First the rules, with no widgets.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;

use adw::prelude::*;
use gtk::{gdk, glib};
use hoard_core::query::{QueryEditor, Suggestion, SuggestionKind};

use crate::strings;
use crate::suggestions::{field_row, tag_row};

/// The most rows asked for.
const SUGGESTED: u32 = 8;

/// What a completion does to the entry, in characters: `insert` in place of `start` to
/// `end`, then the cursor at `cursor`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Completion {
    pub start: i32,
    pub end: i32,
    pub insert: String,
    pub cursor: i32,
}

/// The completion of `suggestion` in `text`, one space after it (added, or the one that
/// follows); a key gets none, since its value must touch the colon.
pub fn completion(text: &str, suggestion: &Suggestion) -> Completion {
    let length = text.chars().count();
    let end = (suggestion.replaces.end as usize).min(length);
    let start = (suggestion.replaces.start as usize).min(end);
    let mut insert = suggestion.replacement.clone();
    let mut cursor = start + insert.chars().count();
    let key = matches!(suggestion.kind, SuggestionKind::Field { .. }) && insert.ends_with(':');
    if !key {
        if !text.chars().nth(end).is_some_and(char::is_whitespace) {
            insert.push(' ');
        }
        cursor += 1;
    }
    Completion {
        start: start as i32,
        end: end as i32,
        insert,
        cursor: cursor as i32,
    }
}

/// What a key in the entry does with the suggestions.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeyAction {
    Choose {
        down: bool,
    },
    Complete,
    Close,
    /// The entry has the key.
    Pass,
}

/// What `key` does, `open` being whether the popover shows.
pub fn key_action(open: bool, key: gdk::Key, state: gdk::ModifierType) -> KeyAction {
    let chord = state.intersects(
        gdk::ModifierType::CONTROL_MASK
            | gdk::ModifierType::ALT_MASK
            | gdk::ModifierType::SUPER_MASK,
    );
    if !open || chord {
        return KeyAction::Pass;
    }
    match key {
        gdk::Key::Up => KeyAction::Choose { down: false },
        gdk::Key::Down => KeyAction::Choose { down: true },
        gdk::Key::Tab if !state.contains(gdk::ModifierType::SHIFT_MASK) => KeyAction::Complete,
        gdk::Key::Escape => KeyAction::Close,
        _ => KeyAction::Pass,
    }
}

/// The row chosen after Up or Down among `rows`, going round.
pub fn step(chosen: usize, rows: usize, down: bool) -> usize {
    match (rows, down) {
        (0, _) => 0,
        (_, true) => (chosen + 1) % rows,
        (_, false) => (chosen + rows - 1) % rows,
    }
}

fn is_field(suggestion: &Suggestion) -> bool {
    matches!(suggestion.kind, SuggestionKind::Field { .. })
}

/// Whether "Tags" and "Fields" head the rows: only when both kinds are there.
pub fn has_headings(rows: &[Suggestion]) -> bool {
    rows.iter().any(is_field) && !rows.iter().all(is_field)
}

/// The rows shown, and what they are for.
pub struct Rows {
    pub text: String,
    pub cursor: u32,
    pub suggestions: Vec<Suggestion>,
    pub chosen: usize,
}

impl Rows {
    /// The row chosen, if the rows are for `text` and `cursor`.
    fn chosen_for(&self, text: &str, cursor: u32) -> Option<&Suggestion> {
        (self.text == text && self.cursor == cursor)
            .then(|| self.suggestions.get(self.chosen))
            .flatten()
    }
}

/// The popover of suggestions hung from the search entry.
pub struct SearchSuggestions {
    entry: gtk::Entry,
    popover: gtk::Popover,
    list: gtk::ListBox,
    focus: gtk::EventControllerFocus,
    editor: RefCell<Option<Arc<QueryEditor>>>,
    rows: RefCell<Option<Rows>>,
    /// Numbers the changes asked about and the closings, so that an answer for an older
    /// one is dropped.
    generation: Cell<u64>,
    complete: Box<dyn Fn(Completion)>,
    /// The window's surface, whose width is watched while the entry is realized.
    watched: RefCell<Option<(gdk::Surface, glib::SignalHandlerId)>>,
}

impl SearchSuggestions {
    /// The suggestions of `entry`; `complete` writes a completion into it.
    pub fn new(
        entry: &gtk::Entry,
        complete: impl Fn(Completion) + 'static,
    ) -> Rc<SearchSuggestions> {
        let list = gtk::ListBox::builder()
            .selection_mode(gtk::SelectionMode::Single)
            .activate_on_single_click(true)
            .focusable(false)
            .css_classes(["navigation-sidebar", "hoard-suggestions"])
            .build();
        let hint = gtk::Label::builder()
            .label(strings::search_suggestions_hint())
            .wrap(true)
            // So that the hint takes the list's width rather than setting the popover's.
            .max_width_chars(20)
            .xalign(0.0)
            .margin_start(14)
            .margin_end(14)
            .margin_top(6)
            .margin_bottom(8)
            .css_classes(["dim-label", "caption"])
            .build();
        let content = gtk::Box::new(gtk::Orientation::Vertical, 0);
        content.append(&list);
        content.append(&gtk::Separator::new(gtk::Orientation::Horizontal));
        content.append(&hint);
        let popover = gtk::Popover::builder()
            .autohide(false)
            .has_arrow(false)
            .focusable(false)
            .position(gtk::PositionType::Bottom)
            .child(&content)
            .css_classes(["menu"])
            .build();
        popover.set_parent(entry);
        let focus = gtk::EventControllerFocus::new();
        entry.add_controller(focus.clone());
        let this = Rc::new(SearchSuggestions {
            entry: entry.clone(),
            popover,
            list,
            focus,
            editor: RefCell::new(None),
            rows: RefCell::new(None),
            generation: Cell::new(0),
            complete: Box::new(complete),
            watched: RefCell::new(None),
        });
        this.connect();
        this
    }

    fn connect(self: &Rc<Self>) {
        self.entry.connect_destroy({
            let popover = self.popover.downgrade();
            move |_| {
                if let Some(popover) = popover.upgrade() {
                    popover.unparent();
                }
            }
        });
        self.list.set_header_func({
            let this = Rc::downgrade(self);
            move |row, _| {
                if let Some(this) = this.upgrade() {
                    this.head(row);
                }
            }
        });
        self.list.connect_row_activated({
            let this = Rc::downgrade(self);
            move |_, row| {
                if let Some(this) = this.upgrade() {
                    if let Some(rows) = this.rows.borrow_mut().as_mut() {
                        rows.chosen = row.index() as usize;
                    }
                    this.complete_chosen();
                }
            }
        });
        self.focus.connect_contains_focus_notify({
            let this = Rc::downgrade(self);
            move |focus| {
                if !focus.contains_focus()
                    && let Some(this) = this.upgrade()
                {
                    this.close();
                }
            }
        });
        // The cursor moved with the popover open: the word at it may be another. It never
        // opens the popover.
        self.entry.connect_cursor_position_notify({
            let this = Rc::downgrade(self);
            move |_| {
                if let Some(this) = this.upgrade()
                    && this.popover.is_visible()
                {
                    this.text_changed();
                }
            }
        });
        // The width is measured as the rows show, so a window that changes width closes
        // them.
        self.entry.connect_realize({
            let this = Rc::downgrade(self);
            move |entry| {
                let Some(this) = this.upgrade() else {
                    return;
                };
                let Some(surface) = entry.native().and_then(|native| native.surface()) else {
                    return;
                };
                let id = surface.connect_width_notify({
                    let this = Rc::downgrade(&this);
                    move |_| {
                        if let Some(this) = this.upgrade() {
                            this.close();
                        }
                    }
                });
                *this.watched.borrow_mut() = Some((surface, id));
            }
        });
        self.entry.connect_unrealize({
            let this = Rc::downgrade(self);
            move |_| {
                if let Some(this) = this.upgrade()
                    && let Some((surface, id)) = this.watched.borrow_mut().take()
                {
                    surface.disconnect(id);
                }
            }
        });
    }

    /// What suggests, made with `TextUnits::Chars`.
    pub fn set_editor(&self, editor: Arc<QueryEditor>) {
        *self.editor.borrow_mut() = Some(editor);
    }

    fn number(&self) -> u64 {
        let next = self.generation.get() + 1;
        self.generation.set(next);
        next
    }

    /// Asks for the completions of the word at the cursor. The rows shown stay until the
    /// answer replaces them.
    pub fn text_changed(self: &Rc<Self>) {
        let generation = self.number();
        let Some(editor) = self.editor.borrow().clone() else {
            return;
        };
        let this = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            let Some(this) = this.upgrade() else {
                return;
            };
            if this.generation.get() != generation {
                return;
            }
            // Read only now: inside the entry's `changed` the cursor has not moved yet.
            let text = this.entry.text().to_string();
            let cursor = this.entry.position().max(0) as u32;
            let found = editor.suggest(text.clone(), cursor, SUGGESTED).await;
            if this.generation.get() != generation || !this.focus.contains_focus() {
                return;
            }
            match found {
                Ok(suggestions) if !suggestions.is_empty() => this.show(Rows {
                    text,
                    cursor,
                    suggestions,
                    chosen: 0,
                }),
                _ => this.close(),
            }
        });
    }

    /// Closes the popover; an answer on its way opens nothing.
    pub fn close(&self) {
        self.number();
        self.popover.popdown();
        self.rows.borrow_mut().take();
    }

    /// Takes a key of the entry, when the popover has a use for it.
    pub fn key(&self, key: gdk::Key, state: gdk::ModifierType) -> glib::Propagation {
        match key_action(self.popover.is_visible(), key, state) {
            KeyAction::Choose { down } => {
                let chosen = self.rows.borrow_mut().as_mut().map(|rows| {
                    rows.chosen = step(rows.chosen, rows.suggestions.len(), down);
                    rows.chosen
                });
                if let Some(chosen) = chosen {
                    self.select(chosen);
                }
            }
            KeyAction::Complete => self.complete_chosen(),
            KeyAction::Close => self.close(),
            KeyAction::Pass => return glib::Propagation::Proceed,
        }
        glib::Propagation::Stop
    }

    /// Completes the row chosen; nothing when the rows are for an older text or cursor.
    fn complete_chosen(&self) {
        let text = self.entry.text();
        let cursor = self.entry.position().max(0) as u32;
        let done = self.rows.borrow().as_ref().and_then(|rows| {
            rows.chosen_for(&text, cursor)
                .map(|suggestion| completion(&text, suggestion))
        });
        // With no borrow held: writing the entry closes the popover.
        if let Some(done) = done {
            (self.complete)(done);
        }
    }

    fn select(&self, index: usize) {
        self.list
            .select_row(self.list.row_at_index(index as i32).as_ref());
    }

    /// The heading above `row`, where the kind changes and both kinds are there.
    fn head(&self, row: &gtk::ListBoxRow) {
        let rows = self.rows.borrow();
        let heading = rows.as_ref().and_then(|rows| {
            let at = row.index() as usize;
            let field = is_field(rows.suggestions.get(at)?);
            let first = at == 0 || is_field(rows.suggestions.get(at - 1)?) != field;
            (first && has_headings(&rows.suggestions)).then(|| {
                if field {
                    strings::details_fields()
                } else {
                    strings::place_tags()
                }
            })
        });
        let label = heading.map(|heading| {
            gtk::Label::builder()
                .label(heading)
                .xalign(0.0)
                .margin_start(8)
                .margin_top(6)
                .margin_bottom(2)
                .css_classes(["dim-label", "caption-heading"])
                .build()
        });
        row.set_header(label.as_ref());
    }

    /// Fills the list with `rows`, the first chosen, and shows it under the entry at its
    /// width.
    fn show(&self, rows: Rows) {
        let widgets: Vec<gtk::Box> = rows
            .suggestions
            .iter()
            .map(|suggestion| {
                if is_field(suggestion) {
                    field_row(suggestion)
                } else {
                    tag_row(suggestion)
                }
            })
            .collect();
        self.list.remove_all();
        // Before the rows are appended, which asks for their headings.
        *self.rows.borrow_mut() = Some(rows);
        for widget in widgets {
            let item = gtk::ListBoxRow::builder()
                .focusable(false)
                .child(&widget)
                .build();
            self.list.append(&item);
        }
        self.list.invalidate_headers();
        self.select(0);
        // The entry's whole rectangle, its padding included: its start edge and width.
        let Some(bounds) = self.entry.compute_bounds(&self.entry) else {
            return;
        };
        let (width, height) = (bounds.width() as i32, bounds.height() as i32);
        self.list.set_width_request(width);
        self.popover.set_pointing_to(Some(&gdk::Rectangle::new(
            bounds.x() as i32,
            bounds.y() as i32,
            width,
            height,
        )));
        let was_open = self.popover.is_visible();
        self.popover.popup();
        // A `GtkEntry` has no layout manager to lay the popover out again.
        if was_open {
            self.popover.present();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use hoard_core::query::TextSpan;

    fn span(start: u32, end: u32) -> TextSpan {
        TextSpan { start, end }
    }

    fn tag(replacement: &str, start: u32, end: u32) -> Suggestion {
        Suggestion {
            shown: replacement.trim_matches('"').to_owned(),
            bold: span(0, 0),
            replacement: replacement.to_owned(),
            replaces: span(start, end),
            kind: SuggestionKind::Tag {
                id: 1,
                name: replacement.to_owned(),
                parent: None,
                item_count: 1,
                alias: false,
            },
        }
    }

    fn field(replacement: &str, start: u32, end: u32) -> Suggestion {
        let mut suggestion = tag(replacement, start, end);
        suggestion.kind = SuggestionKind::Field {
            key: replacement.trim_end_matches(':').to_owned(),
            name: None,
        };
        suggestion
    }

    fn completed(text: &str, suggestion: &Suggestion) -> (String, i32) {
        let done = completion(text, suggestion);
        let chars: Vec<char> = text.chars().collect();
        let mut out: String = chars[..done.start as usize].iter().collect();
        out.push_str(&done.insert);
        out.extend(&chars[done.end as usize..]);
        (out, done.cursor)
    }

    #[test]
    fn a_word_at_the_end_is_followed_by_a_space() {
        assert_eq!(
            completed("cat ske", &tag("sketch", 4, 7)),
            ("cat sketch ".to_owned(), 11)
        );
    }

    #[test]
    fn a_word_in_the_middle_uses_the_space_there() {
        assert_eq!(
            completed("cat ske dog", &tag("sketch", 4, 7)),
            ("cat sketch dog".to_owned(), 11)
        );
    }

    #[test]
    fn a_word_after_a_minus_is_replaced_alone() {
        assert_eq!(
            completed("-ske", &tag("sketch", 1, 4)),
            ("-sketch ".to_owned(), 8)
        );
    }

    #[test]
    fn spans_and_the_cursor_count_characters() {
        assert_eq!(
            completed("éé ske ü", &tag("skétch", 3, 6)),
            ("éé skétch ü".to_owned(), 10)
        );
    }

    #[test]
    fn a_quoted_name_is_put_in_whole() {
        assert_eq!(
            completed("\"big c", &tag("\"big cat\"", 0, 6)),
            ("\"big cat\" ".to_owned(), 10)
        );
    }

    #[test]
    fn a_key_gets_no_space_and_the_cursor_follows_its_colon() {
        assert_eq!(
            completed("a rat", &field("rating:", 2, 5)),
            ("a rating:".to_owned(), 9)
        );
        // The colon that is there is inside the span replaced.
        assert_eq!(
            completed("rat:4", &field("rating:", 0, 4)),
            ("rating:4".to_owned(), 7)
        );
    }

    #[test]
    fn a_span_past_the_text_is_clamped() {
        assert_eq!(
            completed("ske", &tag("sketch", 0, 90)),
            ("sketch ".to_owned(), 7)
        );
        assert_eq!(
            completion("ab", &tag("x", 90, 90)),
            Completion {
                start: 2,
                end: 2,
                insert: "x ".to_owned(),
                cursor: 4
            }
        );
    }

    fn none() -> gdk::ModifierType {
        gdk::ModifierType::empty()
    }

    #[test]
    fn with_the_popover_open_the_keys_act_on_it() {
        use KeyAction::*;
        let open = |key| key_action(true, key, none());
        assert_eq!(open(gdk::Key::Up), Choose { down: false });
        assert_eq!(open(gdk::Key::Down), Choose { down: true });
        assert_eq!(open(gdk::Key::Tab), Complete);
        assert_eq!(open(gdk::Key::Escape), Close);
        assert_eq!(open(gdk::Key::Return), Pass);
        assert_eq!(open(gdk::Key::KP_Enter), Pass);
        assert_eq!(open(gdk::Key::a), Pass);
    }

    #[test]
    fn with_it_closed_every_key_passes() {
        for key in [
            gdk::Key::Up,
            gdk::Key::Down,
            gdk::Key::Tab,
            gdk::Key::Escape,
        ] {
            assert_eq!(key_action(false, key, none()), KeyAction::Pass);
        }
    }

    #[test]
    fn chords_and_shift_tab_pass() {
        for state in [
            gdk::ModifierType::CONTROL_MASK,
            gdk::ModifierType::ALT_MASK,
            gdk::ModifierType::SUPER_MASK,
        ] {
            for key in [gdk::Key::Down, gdk::Key::Tab, gdk::Key::Escape] {
                assert_eq!(key_action(true, key, state), KeyAction::Pass);
            }
        }
        let shift = gdk::ModifierType::SHIFT_MASK;
        assert_eq!(key_action(true, gdk::Key::Tab, shift), KeyAction::Pass);
        assert_eq!(
            key_action(true, gdk::Key::ISO_Left_Tab, shift),
            KeyAction::Pass
        );
    }

    #[test]
    fn up_and_down_go_round() {
        assert_eq!(step(0, 3, true), 1);
        assert_eq!(step(2, 3, true), 0);
        assert_eq!(step(0, 3, false), 2);
        assert_eq!(step(2, 3, false), 1);
        assert_eq!(step(0, 0, true), 0);
    }

    #[test]
    fn the_headings_show_only_with_both_kinds() {
        let tags = [tag("a", 0, 1), tag("b", 0, 1)];
        let fields = [field("a:", 0, 1)];
        assert!(!has_headings(&tags));
        assert!(!has_headings(&fields));
        assert!(!has_headings(&[]));
        assert!(has_headings(&[tags[0].clone(), fields[0].clone()]));
    }

    #[test]
    fn rows_for_an_older_text_or_cursor_complete_nothing() {
        let mut rows = Rows {
            text: "ske".to_owned(),
            cursor: 3,
            suggestions: vec![tag("sketch", 0, 3), tag("skew", 0, 3)],
            chosen: 1,
        };
        assert_eq!(rows.chosen_for("ske", 3), Some(&rows.suggestions[1]));
        assert_eq!(rows.chosen_for("sket", 3), None);
        assert_eq!(rows.chosen_for("ske", 2), None);
        rows.chosen = 2;
        assert_eq!(rows.chosen_for("ske", 3), None);
    }
}
