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
use hoard_core::grid::PathStep;
use hoard_core::query::{QueryEditor, Suggestion, SuggestionKind};
use hoard_core::shell::Place;
use hoard_core::upload_queue::TagToAdd;
use hoard_core::viewer::DetailsTag;

use crate::strings;
use crate::suggestions::tag_row;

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

/// What entering does in the details, where the item has the tags: nothing to make a
/// chip of, an edit to send.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Send {
    pub tag: TagToAdd,
    /// The tag's name, or the name typed, for a toast.
    pub name: String,
    /// The tag was chosen from the suggestions rather than typed.
    pub suggested: bool,
}

/// The result of entering in the details.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entered {
    pub send: Option<Send>,
    /// Whether the text is to be emptied.
    pub clear: bool,
}

impl TagChips {
    /// The chips of the tags an item carries.
    pub fn of_tags(tags: &[DetailsTag]) -> TagChips {
        TagChips {
            chips: tags
                .iter()
                .map(|tag| Chip {
                    name: tag.name.clone(),
                    id: Some(tag.id),
                })
                .collect(),
        }
    }

    fn has_id(&self, id: i64) -> bool {
        self.chips.iter().any(|chip| chip.id == Some(id))
    }

    /// Enter, a comma or a click in the details, `self` being the tags the item carries:
    /// the row chosen, else the text. A tag the item carries sends nothing and empties
    /// the text; a name that is no suggestion is sent whether or not the role may make
    /// tags, since it may be an alias. With no item the text stays and nothing is sent.
    fn enter_details(
        &self,
        row: Option<Row>,
        text: &str,
        suggestions: &[Suggestion],
        item_known: bool,
    ) -> Entered {
        if !item_known {
            return Entered {
                send: None,
                clear: false,
            };
        }
        let text = text.trim();
        let wanted = text.to_lowercase();
        let chosen = match row {
            Some(Row::Tag(suggestion)) => Some(suggestion),
            Some(Row::New) | None => suggestions
                .iter()
                .find(|suggestion| is_called(suggestion, &wanted))
                .cloned(),
        };
        let send = match chosen {
            Some(suggestion) => tag_of(&suggestion).and_then(|(id, name)| {
                (!self.has_id(id) && !self.has_name(name)).then(|| Send {
                    tag: TagToAdd::Existing { id },
                    name: name.to_owned(),
                    suggested: true,
                })
            }),
            None => (!text.is_empty() && !self.has_name(text)).then(|| Send {
                tag: TagToAdd::New {
                    name: text.to_owned(),
                },
                name: text.to_owned(),
                suggested: false,
            }),
        };
        Entered { send, clear: true }
    }
}

/// What entering does in Remove a Tag: the tag of the row chosen, else the one called as
/// the text, and whether the text is to be emptied. Text that is no tag stays.
fn enter_remove(
    row: Option<Row>,
    text: &str,
    suggestions: &[Suggestion],
) -> (Option<(i64, String)>, bool) {
    let wanted = text.trim().to_lowercase();
    let chosen = match row {
        Some(Row::Tag(suggestion)) => Some(suggestion),
        Some(Row::New) | None => suggestions
            .iter()
            .find(|suggestion| is_called(suggestion, &wanted))
            .cloned(),
    };
    let tag = chosen
        .as_ref()
        .and_then(tag_of)
        .map(|(id, name)| (id, name.to_owned()));
    let clear = tag.is_some();
    (tag, clear)
}

/// Whether what is entered may be sent: in the details of a selection, only while the
/// selection can be `named`. The text stays otherwise.
fn may_send(mode: Mode, named: impl FnOnce() -> bool) -> bool {
    mode == Mode::Options || named()
}

/// The lookup of what is typed, and an Enter in Remove a Tag that waits for its answer.
#[derive(Debug, Default)]
struct Lookup {
    under_way: bool,
    entered: bool,
}

/// What an answer of the lookup leads to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Answered {
    Show,
    /// The Enter that waited: the text is entered now.
    Enter,
    /// The Enter that waited, and the lookup failed.
    Failed,
}

impl Lookup {
    /// The text changed, which forgets an Enter; `asks` is whether it is looked up.
    fn typed(&mut self, asks: bool) {
        self.under_way = asks;
        self.entered = false;
    }

    /// Enter was pressed with no row chosen. Whether it waits.
    fn enter(&mut self) -> bool {
        self.entered = self.under_way;
        self.entered
    }

    fn answered(&mut self, found: bool) -> Answered {
        self.under_way = false;
        match (std::mem::take(&mut self.entered), found) {
            (false, _) => Answered::Show,
            (true, true) => Answered::Enter,
            (true, false) => Answered::Failed,
        }
    }
}

/// Whether the suggestions may end in a new tag: never in Remove a Tag.
fn may_offer(mode: Mode, may_make: bool) -> bool {
    mode != Mode::Remove && may_make
}

/// The suggestions without the tags the item carries.
fn without_carried(suggestions: Vec<Suggestion>, carried: &TagChips) -> Vec<Suggestion> {
    suggestions
        .into_iter()
        .filter(|suggestion| tag_of(suggestion).is_none_or(|(id, _)| !carried.has_id(id)))
        .collect()
}

/// What the entry is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    /// Add With Options: chips are made, and nothing is saved until the dialog is.
    Options,
    /// The details: the chips are the tags the item carries, and each change is sent.
    Details,
    /// Remove a Tag, in the details of a selection: no chips, and it takes only a
    /// suggestion.
    Remove,
}

/// A key of the text, which the entry may decide on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextKey {
    Backspace,
    Left,
}

/// What the entry does with a key of its text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextKeyAction {
    RemoveLastChip,
    FocusLastChip,
    /// The text has the key.
    Pass,
}

/// What a key of the text does. `at_start`: the cursor is at the start with nothing
/// selected; `repeat`: the key is held down and repeating; `chips`: how many there are.
pub fn text_key(
    mode: Mode,
    key: TextKey,
    empty: bool,
    at_start: bool,
    repeat: bool,
    chips: usize,
) -> TextKeyAction {
    if chips == 0 {
        return TextKeyAction::Pass;
    }
    match (mode, key) {
        (Mode::Options, TextKey::Backspace) if empty => TextKeyAction::RemoveLastChip,
        // A Backspace held down to empty the text stops at the empty text.
        (Mode::Details, TextKey::Backspace) if empty && !repeat => TextKeyAction::FocusLastChip,
        (Mode::Details, TextKey::Left) if at_start && !repeat => TextKeyAction::FocusLastChip,
        _ => TextKeyAction::Pass,
    }
}

/// A key on a chip's name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChipKey {
    Backspace,
    Delete,
    Left,
    Right,
    /// A character that is text.
    Character,
}

/// Where the focus goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Focus {
    Chip(usize),
    Entry,
}

/// What a chip does with a key.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChipAction {
    /// Removes this chip, the focus going to `then`.
    Remove {
        then: Focus,
    },
    Move(Focus),
    /// The character goes to the entry, which takes the focus.
    Type,
    /// Left at the first chip: nothing moves.
    Stay,
}

/// What the key `key` does on the chip `index` of `count`.
pub fn chip_key(key: ChipKey, index: usize, count: usize) -> ChipAction {
    match key {
        ChipKey::Backspace | ChipKey::Delete => ChipAction::Remove {
            then: if index > 0 {
                Focus::Chip(index - 1)
            } else {
                Focus::Entry
            },
        },
        ChipKey::Left if index > 0 => ChipAction::Move(Focus::Chip(index - 1)),
        ChipKey::Left => ChipAction::Stay,
        ChipKey::Right if index + 1 < count => ChipAction::Move(Focus::Chip(index + 1)),
        ChipKey::Right => ChipAction::Move(Focus::Entry),
        ChipKey::Character => ChipAction::Type,
    }
}

/// Text pasted into the entry: a tab or a line break becomes a space, so that a name
/// entered is always one the library can take.
pub fn pasted(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\r' => {
                if chars.peek() == Some(&'\n') {
                    chars.next();
                }
                out.push(' ');
            }
            '\n' | '\t' => out.push(' '),
            c => out.push(c),
        }
    }
    out
}

/// Tells a key pressed on its own from one repeating because it is held: a press of the
/// key that is already down is a repeat. Shared by the text and the chips, so that a
/// Backspace held while the focus moves to a chip stays a repeat there.
pub struct Held<K> {
    down: Cell<Option<K>>,
}

impl<K> Default for Held<K> {
    fn default() -> Self {
        Held {
            down: Cell::new(None),
        }
    }
}

impl<K: Copy + PartialEq> Held<K> {
    /// A press; whether it repeats a key still down.
    pub fn press(&self, key: K) -> bool {
        self.down.replace(Some(key)) == Some(key)
    }

    pub fn release(&self, key: K) {
        if self.down.get() == Some(key) {
            self.down.set(None);
        }
    }

    /// The focus left the entry: no key is known to be down.
    pub fn clear(&self) {
        self.down.set(None);
    }
}

/// The tag entry's idea of the item it adds to, which a step changes.
#[derive(Debug, Default)]
pub struct Target {
    item: Option<String>,
}

impl Target {
    pub fn item(&self) -> Option<&str> {
        self.item.as_deref()
    }

    /// The viewer shows `item`. Whether the text typed is to be emptied: a step to
    /// another item empties it, and the item becoming known after it was not (a step
    /// whose tile is still being read) does not, so that what is typed meanwhile is for
    /// the item that comes.
    pub fn set(&mut self, item: Option<String>) -> bool {
        let empty = self.item.is_some() && self.item != item;
        self.item = item;
        empty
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
    mode: Mode,
    /// In the details: what entering and removing call.
    events: Option<DetailsEvents>,
    /// In Remove a Tag: what entering a tag calls, and a lookup that failed under an
    /// Enter.
    on_remove: Option<OnRemove>,
    on_unknown: Option<OnUnknown>,
    /// In Remove a Tag: the lookup under way, and an Enter that waits for it.
    lookup: RefCell<Lookup>,
    /// Whether what is entered can be sent now; none where it always can.
    named: RefCell<Option<Box<dyn Fn() -> bool>>>,
    /// In the details: the tags the chips show, and the item they are of.
    tags: RefCell<Vec<DetailsTag>>,
    target: RefCell<Target>,
    /// At the field's end, while an edit takes more than a second.
    spinner: adw::Spinner,
    /// Whether Backspace is down, so that a press that repeats is known.
    held: Held<gdk::Key>,
}

/// What the entry in the details asks of the page.
pub struct DetailsEvents {
    /// A tag was entered for the item `String`: the tag, its name, and whether it was
    /// chosen from the suggestions.
    pub add: Box<dyn Fn(String, TagToAdd, String, bool)>,
    /// The chip of tag `i64`, called `String`, was removed from the item `String`.
    pub remove: Box<dyn Fn(String, i64, String)>,
    /// A chip's name was pressed: go to that tag as a place, whose name and path these are.
    pub go_to: Box<dyn Fn(Place, String, Vec<PathStep>)>,
}

/// Told of a tag entered in Remove a Tag: its id and its name.
pub type OnRemove = Box<dyn Fn(i64, String)>;

/// Told of a name entered in Remove a Tag that could not be looked up.
pub type OnUnknown = Box<dyn Fn(String)>;

/// The tag entry.
#[derive(Clone)]
pub struct TagEntry {
    inner: Rc<Inner>,
}

impl TagEntry {
    /// An entry that suggests with `editor` (made with `TextUnits::Chars`); `may_make` is
    /// whether a name no tag has makes a chip.
    pub fn new(editor: Arc<QueryEditor>, may_make: bool) -> TagEntry {
        TagEntry::build(editor, may_make, Mode::Options, None, None, None)
    }

    /// An entry for the details: its chips are the tags of an item, set by [`update`]
    /// (`TagEntry::update`), and each change is passed to `events`.
    pub fn new_details(
        editor: Arc<QueryEditor>,
        may_make: bool,
        events: DetailsEvents,
    ) -> TagEntry {
        TagEntry::build(editor, may_make, Mode::Details, Some(events), None, None)
    }

    /// An entry that takes a tag off: `remove` is told of the one entered, and `unknown`
    /// of a name entered that could not be looked up.
    pub fn new_remove(editor: Arc<QueryEditor>, remove: OnRemove, unknown: OnUnknown) -> TagEntry {
        TagEntry::build(
            editor,
            false,
            Mode::Remove,
            None,
            Some(remove),
            Some(unknown),
        )
    }

    /// Asks `named` before anything entered is sent: the text stays while it says no.
    pub fn set_named(&self, named: Box<dyn Fn() -> bool>) {
        *self.inner.named.borrow_mut() = Some(named);
    }

    fn build(
        editor: Arc<QueryEditor>,
        may_make: bool,
        mode: Mode,
        events: Option<DetailsEvents>,
        on_remove: Option<OnRemove>,
        on_unknown: Option<OnUnknown>,
    ) -> TagEntry {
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
        if mode == Mode::Remove {
            let icon = gtk::Image::builder()
                .icon_name("list-remove-symbolic")
                .margin_end(6)
                .build();
            root.append(&icon);
        }
        root.append(&wrap);
        let spinner = adw::Spinner::builder()
            .valign(gtk::Align::Center)
            .width_request(16)
            .height_request(16)
            .visible(false)
            .build();
        root.append(&spinner);
        let list = gtk::ListBox::builder()
            .selection_mode(gtk::SelectionMode::Single)
            .activate_on_single_click(true)
            .focusable(false)
            .css_classes(["navigation-sidebar", "hoard-suggestions"])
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
            mode,
            events,
            on_remove,
            on_unknown,
            lookup: RefCell::default(),
            named: RefCell::new(None),
            tags: RefCell::new(Vec::new()),
            target: RefCell::default(),
            spinner,
            held: Held::default(),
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

    /// In the details: shows `tags`, the ones `item` carries. A step to another item
    /// empties the text typed. The chips are drawn again only when they changed, and the
    /// focus on one of them stays on it when it is still there.
    pub fn update(&self, item: Option<String>, tags: &[DetailsTag]) {
        let inner = &self.inner;
        if inner.target.borrow_mut().set(item) {
            inner.generation.set(inner.generation.get() + 1);
            inner.text.set_text("");
            inner.clear_rows();
            inner.popover.popdown();
        }
        if *inner.tags.borrow() == tags {
            return;
        }
        let focused = inner.focused_chip();
        *inner.chips.borrow_mut() = TagChips::of_tags(tags);
        *inner.tags.borrow_mut() = tags.to_vec();
        inner.show_chips();
        if let Some(id) = focused {
            inner.focus_tag(id);
        }
    }

    /// Whether an edit is slow, for the spinner at the field's end.
    pub fn set_busy(&self, busy: bool) {
        self.inner.spinner.set_visible(busy);
    }

    /// Puts the keyboard's focus in the text.
    pub fn focus_text(&self) -> bool {
        self.inner.text.grab_focus_without_selecting()
    }

    /// Whether the focus is on a chip.
    pub fn chip_has_focus(&self) -> bool {
        self.inner.focused_chip().is_some()
    }

    /// Whether the suggestions are open.
    pub fn suggestions_open(&self) -> bool {
        self.inner.popover.is_visible()
    }

    pub fn close_suggestions(&self) {
        self.inner.popover.popdown();
        self.inner.list.unselect_all();
    }

    /// Whether the focus is in the text and it holds something that was not entered.
    pub fn has_typed_text(&self) -> bool {
        self.inner.text.has_focus() && !self.inner.text.text().is_empty()
    }

    /// Empties the text.
    pub fn empty_text(&self) {
        self.inner.text.set_text("");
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
        keys.connect_key_released({
            let inner = Rc::downgrade(self);
            move |_, key, _, _| {
                if let Some(inner) = inner.upgrade() {
                    inner.held.release(key);
                }
            }
        });
        self.text.add_controller(keys);
        // A tab or a line break pasted becomes a space.
        self.text.connect_insert_text(|text, new, position| {
            let fixed = pasted(new);
            if fixed != new {
                text.stop_signal_emission_by_name("insert-text");
                text.insert_text(&fixed, position);
            }
        });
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
        let within = gtk::EventControllerFocus::new();
        within.connect_contains_focus_notify({
            let inner = Rc::downgrade(self);
            move |within| {
                if !within.contains_focus()
                    && let Some(inner) = inner.upgrade()
                {
                    inner.held.clear();
                }
            }
        });
        self.root.add_controller(within);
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
        let empty_text = self.text.text().is_empty();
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
            // In the details Tab completes a row chosen and never enters typed text.
            gdk::Key::Tab
                if open && plain && (self.mode == Mode::Options || selected.is_some()) =>
            {
                let made = self.commit(selected);
                // A row chosen that the item carries empties the text and keeps the focus.
                if made || (self.mode == Mode::Details && selected.is_some()) {
                    glib::Propagation::Stop
                } else {
                    self.popover.popdown();
                    self.list.unselect_all();
                    glib::Propagation::Proceed
                }
            }
            gdk::Key::BackSpace | gdk::Key::Left if plain => {
                let which = if key == gdk::Key::Left {
                    TextKey::Left
                } else {
                    TextKey::Backspace
                };
                let repeat = self.held.press(key);
                let at_start = self.text.selection_bounds().is_none() && self.text.position() == 0;
                let chips = self.chips.borrow().chips().len();
                match text_key(self.mode, which, empty_text, at_start, repeat, chips) {
                    TextKeyAction::RemoveLastChip => {
                        self.chips.borrow_mut().remove_last();
                        self.chips_changed();
                        glib::Propagation::Stop
                    }
                    TextKeyAction::FocusLastChip => {
                        self.popover.popdown();
                        self.focus_chip(chips - 1);
                        glib::Propagation::Stop
                    }
                    TextKeyAction::Pass => glib::Propagation::Proceed,
                }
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
        let named = || self.named.borrow().as_ref().is_none_or(|named| named());
        if !may_send(self.mode, named) {
            return false;
        }
        // Remove a Tag takes only a suggestion, and waits for the ones on their way.
        if self.mode == Mode::Remove && row.is_none() && self.lookup.borrow_mut().enter() {
            return false;
        }
        let text = self.text.text().to_string();
        let row = row.and_then(|at| self.rows.borrow().get(at).cloned());
        match self.mode {
            Mode::Details => return self.commit_details(row, &text),
            Mode::Remove => return self.commit_remove(row, &text),
            Mode::Options => {}
        }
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

    /// In the details: sends the tag entered, and empties the text when that is due.
    fn commit_details(self: &Rc<Self>, row: Option<Row>, text: &str) -> bool {
        let item = self.target.borrow().item().map(str::to_owned);
        let entered = self.chips.borrow().enter_details(
            row,
            text,
            &self.suggestions.borrow(),
            item.is_some(),
        );
        if entered.clear {
            self.generation.set(self.generation.get() + 1);
            self.text.set_text("");
            self.clear_rows();
            self.popover.popdown();
        }
        match (entered.send, item, &self.events) {
            (Some(send), Some(item), Some(events)) => {
                (events.add)(item, send.tag, send.name, send.suggested);
                true
            }
            _ => false,
        }
    }

    /// In Remove a Tag: tells of the tag entered, and empties the text. Whether there was
    /// one.
    fn commit_remove(self: &Rc<Self>, row: Option<Row>, text: &str) -> bool {
        let (tag, clear) = enter_remove(row, text, &self.suggestions.borrow());
        if clear {
            self.generation.set(self.generation.get() + 1);
            self.text.set_text("");
            self.clear_rows();
            self.popover.popdown();
        }
        match (tag, &self.on_remove) {
            (Some((id, name)), Some(remove)) => {
                remove(id, name);
                true
            }
            _ => false,
        }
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
        let asks = !text.trim().is_empty();
        self.lookup.borrow_mut().typed(asks);
        if !asks {
            self.popover.popdown();
            return;
        }
        let inner = self.clone();
        glib::spawn_future_local(async move {
            let found = inner.editor.suggest_tags(text.clone(), SUGGESTED).await;
            if inner.generation.get() != generation {
                return;
            }
            let answered = inner.lookup.borrow_mut().answered(found.is_ok());
            *inner.suggestions.borrow_mut() = found.unwrap_or_default();
            if answered == Answered::Enter {
                inner.commit(None);
                // The text went with the tag entered.
                if inner.generation.get() != generation {
                    return;
                }
            }
            if answered == Answered::Failed
                && let Some(unknown) = &inner.on_unknown
            {
                unknown(text.trim().to_owned());
            }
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
        let mut suggestions = self.suggestions.borrow().clone();
        if self.mode == Mode::Details {
            suggestions = without_carried(suggestions, &self.chips.borrow());
            *self.suggestions.borrow_mut() = suggestions.clone();
        }
        let new = offers_new(
            &text,
            &suggestions,
            &self.chips.borrow(),
            may_offer(self.mode, self.may_make.get()),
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
            let widget = if self.mode == Mode::Details {
                self.details_chip(index)
            } else {
                self.chip(index, chip)
            };
            self.wrap.insert_child_after(&widget, previous.as_ref());
            previous = Some(widget.clone().upcast());
            self.shown.borrow_mut().push(widget.upcast());
        }
        let placeholder = match self.mode {
            Mode::Remove => strings::remove_a_tag(),
            Mode::Options | Mode::Details => strings::add_tags_placeholder(),
        };
        self.text
            .set_placeholder_text(chips.is_empty().then_some(placeholder));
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

    /// A chip of the details: its name, which goes to the tag as a place, and a button
    /// that takes the tag off the item.
    fn details_chip(self: &Rc<Self>, index: usize) -> gtk::Box {
        let tag = self.tags.borrow()[index].clone();
        let widget = gtk::Box::builder()
            .spacing(4)
            .css_classes(["hoard-chip"])
            .build();
        let inside = gtk::Box::new(gtk::Orientation::Horizontal, 4);
        inside.append(&gtk::Image::from_icon_name("tag-symbolic"));
        inside.append(
            &gtk::Label::builder()
                .label(&tag.name)
                .ellipsize(gtk::pango::EllipsizeMode::End)
                .max_width_chars(32)
                .build(),
        );
        let name = gtk::Button::builder()
            .child(&inside)
            .css_classes(["flat"])
            .tooltip_text(crate::viewer::details::path_text(&tag.path, &tag.name))
            .build();
        name.connect_clicked({
            let inner = Rc::downgrade(self);
            let tag = tag.clone();
            move |_| {
                if let Some(inner) = inner.upgrade()
                    && let Some(events) = &inner.events
                {
                    (events.go_to)(
                        Place::Tag { id: tag.id },
                        tag.name.clone(),
                        tag.path.clone(),
                    );
                }
            }
        });
        widget.append(&name);
        let remove = gtk::Button::builder()
            .icon_name("window-close-symbolic")
            .tooltip_text(strings::remove())
            .css_classes(["flat", "circular"])
            .valign(gtk::Align::Center)
            .focusable(false)
            .focus_on_click(false)
            .build();
        remove.connect_clicked({
            let inner = Rc::downgrade(self);
            let tag = tag.clone();
            move |_| {
                if let Some(inner) = inner.upgrade() {
                    inner.remove_tag(&tag);
                }
            }
        });
        widget.append(&remove);
        let keys = gtk::EventControllerKey::new();
        keys.set_propagation_phase(gtk::PropagationPhase::Capture);
        keys.connect_key_pressed({
            let inner = Rc::downgrade(self);
            move |_, key, _, state| match inner.upgrade() {
                Some(inner) => inner.chip_pressed(&tag, key, state),
                None => glib::Propagation::Proceed,
            }
        });
        keys.connect_key_released({
            let inner = Rc::downgrade(self);
            move |_, key, _, _| {
                if let Some(inner) = inner.upgrade() {
                    inner.held.release(key);
                }
            }
        });
        name.add_controller(keys);
        widget
    }

    /// Takes `tag` off the item shown: the core's state takes the chip away.
    fn remove_tag(&self, tag: &DetailsTag) {
        let item = self.target.borrow().item().map(str::to_owned);
        if let (Some(item), Some(events)) = (item, &self.events) {
            (events.remove)(item, tag.id, tag.name.clone());
        }
    }

    fn chip_pressed(
        self: &Rc<Self>,
        tag: &DetailsTag,
        key: gdk::Key,
        state: gdk::ModifierType,
    ) -> glib::Propagation {
        if state.intersects(
            gdk::ModifierType::CONTROL_MASK
                | gdk::ModifierType::ALT_MASK
                | gdk::ModifierType::SUPER_MASK,
        ) {
            return glib::Propagation::Proceed;
        }
        let pressed = match key {
            gdk::Key::BackSpace => ChipKey::Backspace,
            gdk::Key::Delete | gdk::Key::KP_Delete => ChipKey::Delete,
            gdk::Key::Left => ChipKey::Left,
            gdk::Key::Right => ChipKey::Right,
            _ => match key.to_unicode() {
                Some(c) if !c.is_control() && c != ' ' => ChipKey::Character,
                _ => return glib::Propagation::Proceed,
            },
        };
        let (index, count) = {
            let tags = self.tags.borrow();
            match tags.iter().position(|t| t.id == tag.id) {
                Some(index) => (index, tags.len()),
                None => return glib::Propagation::Proceed,
            }
        };
        let repeat = self.held.press(key);
        match chip_key(pressed, index, count) {
            // A key held down removes the one chip and no more.
            ChipAction::Remove { .. } if repeat => {}
            ChipAction::Remove { then } => {
                self.focus_to(then);
                self.remove_tag(tag);
            }
            ChipAction::Move(to) => self.focus_to(to),
            ChipAction::Type => {
                self.text.grab_focus_without_selecting();
                if let Some(c) = key.to_unicode() {
                    let mut at = self.text.position();
                    self.text.insert_text(&c.to_string(), &mut at);
                    self.text.set_position(at);
                }
            }
            ChipAction::Stay => {}
        }
        glib::Propagation::Stop
    }

    fn focus_to(&self, to: Focus) {
        match to {
            Focus::Chip(index) => self.focus_chip(index),
            Focus::Entry => {
                self.text.grab_focus_without_selecting();
            }
        }
    }

    /// The name button of the chip at `index`.
    fn chip_button(&self, index: usize) -> Option<gtk::Widget> {
        self.shown
            .borrow()
            .get(index)
            .and_then(|chip| chip.first_child())
    }

    fn focus_chip(&self, index: usize) {
        if let Some(button) = self.chip_button(index) {
            button.grab_focus();
        }
    }

    /// The id of the tag whose chip has the focus.
    fn focused_chip(&self) -> Option<i64> {
        let tags = self.tags.borrow();
        let shown = self.shown.borrow();
        shown
            .iter()
            .zip(tags.iter())
            .find(|(chip, _)| chip.first_child().is_some_and(|button| button.has_focus()))
            .map(|(_, tag)| tag.id)
    }

    /// Focuses the chip of tag `id`, else the text.
    fn focus_tag(&self, id: i64) {
        let at = self.tags.borrow().iter().position(|tag| tag.id == id);
        match at {
            Some(index) => self.focus_chip(index),
            None => {
                self.text.grab_focus_without_selecting();
            }
        }
    }

    fn chips_changed(self: &Rc<Self>) {
        self.show_chips();
    }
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
    use hoard_core::query::TextSpan;

    #[test]
    fn enter_before_the_suggestions_answered_waits_for_them() {
        let mut lookup = Lookup::default();
        assert!(!lookup.enter(), "nothing is looked up");
        lookup.typed(true);
        assert!(lookup.enter());
        assert_eq!(lookup.answered(true), Answered::Enter);
        assert!(!lookup.enter(), "answered: Enter acts at once");
        lookup.typed(true);
        assert!(lookup.enter());
        assert_eq!(lookup.answered(false), Answered::Failed);
        // Typing on, or the text emptied at the mode's end, forgets the Enter.
        for asks in [true, false] {
            lookup.typed(true);
            assert!(lookup.enter());
            lookup.typed(asks);
            assert_eq!(lookup.answered(true), Answered::Show);
        }
        // With no Enter an answer only shows, and a failure says nothing.
        lookup.typed(true);
        assert_eq!(lookup.answered(false), Answered::Show);
    }

    #[test]
    fn an_edit_that_cannot_be_named_is_not_entered() {
        for mode in [Mode::Details, Mode::Remove] {
            assert!(may_send(mode, || true));
            assert!(!may_send(mode, || false));
        }
        assert!(may_send(Mode::Options, || false), "nothing is sent there");
    }

    #[test]
    fn remove_a_tag_takes_only_a_suggestion() {
        let found = [tag(1, "ink"), tag(2, "inkwell")];
        let taken = |row, text: &str| enter_remove(row, text, &found);
        assert_eq!(
            taken(None, " INK "),
            (Some((1, "ink".to_owned())), true),
            "the tag named, once entered the text empties"
        );
        assert_eq!(
            taken(Some(Row::Tag(found[1].clone())), "in"),
            (Some((2, "inkwell".to_owned())), true)
        );
        // Text that is no tag does nothing and stays.
        assert_eq!(taken(None, "in"), (None, false));
        assert_eq!(taken(None, ""), (None, false));
        assert_eq!(enter_remove(None, "ink", &[]), (None, false));
    }

    #[test]
    fn remove_a_tag_never_offers_a_new_one() {
        assert!(!may_offer(Mode::Remove, true));
        assert!(may_offer(Mode::Details, true));
        assert!(!may_offer(Mode::Details, false));
        assert!(may_offer(Mode::Options, true));
    }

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

    fn carried(ids: &[(i64, &str)]) -> TagChips {
        TagChips {
            chips: ids
                .iter()
                .map(|(id, name)| Chip {
                    name: (*name).to_owned(),
                    id: Some(*id),
                })
                .collect(),
        }
    }

    #[test]
    fn in_the_details_a_suggestion_is_sent_by_its_id() {
        let chips = carried(&[]);
        let entered = chips.enter_details(Some(Row::Tag(tag(4, "anatomy"))), "ana", &[], true);
        assert_eq!(
            entered,
            Entered {
                send: Some(Send {
                    tag: TagToAdd::Existing { id: 4 },
                    name: "anatomy".to_owned(),
                    suggested: true
                }),
                clear: true
            }
        );
        // A name that is a suggestion's is that tag.
        let entered = chips.enter_details(None, " Anatomy ", &[tag(4, "anatomy")], true);
        assert_eq!(entered.send.unwrap().tag, TagToAdd::Existing { id: 4 });
    }

    #[test]
    fn in_the_details_a_name_is_sent_new_with_or_without_the_right_to_make_tags() {
        let chips = carried(&[]);
        let entered = chips.enter_details(None, "gestur", &[], true);
        let send = entered.send.unwrap();
        assert_eq!(
            send.tag,
            TagToAdd::New {
                name: "gestur".to_owned()
            }
        );
        assert!(!send.suggested);
        assert!(entered.clear);
    }

    #[test]
    fn in_the_details_a_tag_the_item_carries_sends_nothing_and_empties_the_text() {
        let chips = carried(&[(4, "anatomy")]);
        for entered in [
            chips.enter_details(Some(Row::Tag(tag(4, "anatomy"))), "a", &[], true),
            chips.enter_details(None, "ANATOMY", &[], true),
            chips.enter_details(None, "anatomy", &[tag(4, "anatomy")], true),
            chips.enter_details(None, "  ", &[], true),
        ] {
            assert_eq!(
                entered,
                Entered {
                    send: None,
                    clear: true
                }
            );
        }
    }

    #[test]
    fn suggestions_leave_out_the_tags_the_item_carries() {
        let left = without_carried(vec![tag(4, "a"), tag(5, "b")], &carried(&[(4, "a")]));
        assert_eq!(left.len(), 1);
        assert_eq!(tag_of(&left[0]).unwrap().0, 5);
    }

    #[test]
    fn without_an_item_enter_does_nothing_and_the_text_stays() {
        let entered = carried(&[]).enter_details(None, "gestur", &[], false);
        assert_eq!(
            entered,
            Entered {
                send: None,
                clear: false
            }
        );
    }

    #[test]
    fn a_step_empties_the_text_and_an_item_becoming_known_does_not() {
        let mut target = Target::default();
        assert!(!target.set(Some("a".to_owned())));
        assert!(!target.set(Some("a".to_owned())));
        assert!(target.set(Some("b".to_owned())));
        // A step whose tile is not read yet: the text goes, and what is typed after
        // stays for the item that comes.
        assert!(target.set(None));
        assert_eq!(target.item(), None);
        assert!(!target.set(Some("c".to_owned())));
        assert_eq!(target.item(), Some("c"));
    }

    #[test]
    fn a_backspace_in_the_empty_text_acts_as_the_mode_says() {
        use TextKeyAction::*;
        let key =
            |mode, repeat, chips| text_key(mode, TextKey::Backspace, true, true, repeat, chips);
        assert_eq!(key(Mode::Options, false, 2), RemoveLastChip);
        assert_eq!(key(Mode::Details, false, 2), FocusLastChip);
        // A held Backspace stops at the empty text.
        assert_eq!(key(Mode::Details, true, 2), Pass);
        assert_eq!(key(Mode::Details, false, 0), Pass);
        assert_eq!(
            text_key(Mode::Details, TextKey::Backspace, false, false, false, 2),
            Pass
        );
    }

    #[test]
    fn left_at_the_start_goes_to_the_last_chip_in_the_details_only() {
        use TextKeyAction::*;
        assert_eq!(
            text_key(Mode::Details, TextKey::Left, false, true, false, 1),
            FocusLastChip
        );
        assert_eq!(
            text_key(Mode::Details, TextKey::Left, false, false, false, 1),
            Pass
        );
        assert_eq!(
            text_key(Mode::Options, TextKey::Left, true, true, false, 1),
            Pass
        );
    }

    #[test]
    fn keys_on_a_chip_remove_move_or_return_to_the_entry() {
        assert_eq!(
            chip_key(ChipKey::Backspace, 2, 3),
            ChipAction::Remove {
                then: Focus::Chip(1)
            }
        );
        assert_eq!(
            chip_key(ChipKey::Delete, 0, 3),
            ChipAction::Remove { then: Focus::Entry }
        );
        assert_eq!(
            chip_key(ChipKey::Left, 1, 3),
            ChipAction::Move(Focus::Chip(0))
        );
        assert_eq!(chip_key(ChipKey::Left, 0, 3), ChipAction::Stay);
        assert_eq!(
            chip_key(ChipKey::Right, 1, 3),
            ChipAction::Move(Focus::Chip(2))
        );
        assert_eq!(
            chip_key(ChipKey::Right, 2, 3),
            ChipAction::Move(Focus::Entry)
        );
        assert_eq!(chip_key(ChipKey::Character, 0, 3), ChipAction::Type);
    }

    #[test]
    fn a_press_of_a_key_still_down_is_a_repeat() {
        let held = Held::<u32>::default();
        assert!(!held.press(1));
        assert!(held.press(1));
        held.release(1);
        assert!(!held.press(1));
        // Another key's release leaves it down; another key's press is its own.
        held.release(2);
        assert!(held.press(1));
        assert!(!held.press(2));
        held.clear();
        assert!(!held.press(2));
    }

    #[test]
    fn pasted_tabs_and_line_breaks_become_spaces() {
        assert_eq!(pasted("a\tb\nc\r\nd\re"), "a b c d e");
        assert_eq!(pasted("plain"), "plain");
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
