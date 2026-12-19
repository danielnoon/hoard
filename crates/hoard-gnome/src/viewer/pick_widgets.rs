//! The widgets of one row picked from, in the details' editing form: the stars, a date
//! with its popover, and a list of choices or of yes and no (docs/design/gnome-screens.md,
//! A row for each type of field, A date).
//!
//! A row shows what the library holds, set in place by [`PickRow::show`], and tells the
//! form what was picked; it keeps no value of its own beyond what it draws. What decides
//! is in [`pick_rows`].

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use adw::prelude::*;
use gtk::accessible::AccessibleExtManual;
use gtk::{gdk, glib};
use hoard_core::viewer::{DetailsField, DetailsValue};

use crate::strings;

use super::pick_rows::{
    Day, RatingKey, STARS, choice_change, choice_list, choice_selected, chooses_day, day_label,
    day_of, parse_day, pick_day, rating_after_click, rating_after_key, rating_change,
    rating_value_text, yes_no_change, yes_no_list, yes_no_selected,
};
use super::text_rows::Change;

/// What a row asks of the form that holds it: the change that was picked.
pub type OnPick = Rc<dyn Fn(&Rc<PickRow>, Change)>;

/// How a field is picked from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PickKind {
    Rating,
    Date,
    YesNo,
    Choice,
}

/// The widgets a kind of row is made of.
enum Editor {
    Stars {
        row: adw::ActionRow,
        /// The one control, and the one stop for Tab.
        control: gtk::Box,
        buttons: Vec<gtk::Button>,
        rating: Cell<u8>,
    },
    Date(DateEditor),
    Combo {
        row: adw::ComboRow,
        list: gtk::StringList,
        /// The field's choices, empty for a yes or no.
        choices: RefCell<Vec<String>>,
        yes_no: bool,
    },
}

struct DateEditor {
    row: adw::ActionRow,
    label: gtk::Label,
    popover: gtk::Popover,
    entry: gtk::Entry,
    calendar: gtk::Calendar,
    clear: gtk::Button,
    /// The moment the row shows, and the zone its day is in.
    ms: Cell<Option<i64>>,
    zone: RefCell<glib::TimeZone>,
}

pub struct PickRow {
    /// The key the core names the field by.
    key: String,
    name: RefCell<String>,
    /// The item the row shows, which a pick goes to.
    item: RefCell<Option<String>>,
    editor: Editor,
    spinner: adw::Spinner,
    /// Set while the row is set from what the library holds, not picked.
    quiet: Cell<bool>,
}

impl PickRow {
    pub fn new(key: &str, name: &str, kind: PickKind, on_pick: OnPick) -> Rc<PickRow> {
        let spinner = adw::Spinner::builder()
            .valign(gtk::Align::Center)
            .width_request(16)
            .height_request(16)
            .visible(false)
            .build();
        let editor = match kind {
            PickKind::Rating => stars_editor(name, &spinner),
            PickKind::Date => date_editor(name, &spinner),
            PickKind::YesNo | PickKind::Choice => {
                let list = gtk::StringList::new(&[]);
                let row = adw::ComboRow::builder().title(name).model(&list).build();
                row.add_suffix(&spinner);
                Editor::Combo {
                    row,
                    list,
                    choices: RefCell::default(),
                    yes_no: kind == PickKind::YesNo,
                }
            }
        };
        let row = Rc::new(PickRow {
            key: key.to_owned(),
            name: RefCell::new(name.to_owned()),
            item: RefCell::new(None),
            editor,
            spinner,
            quiet: Cell::new(false),
        });
        row.connect(&on_pick);
        row.set_list(&[]);
        row
    }

    fn connect(self: &Rc<Self>, on_pick: &OnPick) {
        // The row holds its own handlers, so they hold it weakly.
        let weak = Rc::downgrade(self);
        match &self.editor {
            Editor::Stars {
                control, buttons, ..
            } => {
                for (index, button) in buttons.iter().enumerate() {
                    let (weak, on_pick) = (weak.clone(), on_pick.clone());
                    let star = index as u8 + 1;
                    button.connect_clicked(move |_| {
                        if let Some(row) = weak.upgrade() {
                            row.stars_focus();
                            row.pick_rating(&on_pick, |rating| rating_after_click(rating, star));
                        }
                    });
                }
                let keys = gtk::EventControllerKey::new();
                keys.connect_key_pressed({
                    let (weak, on_pick) = (weak.clone(), on_pick.clone());
                    move |_, key, _, modifiers| {
                        if modifiers.intersects(
                            gdk::ModifierType::CONTROL_MASK
                                | gdk::ModifierType::ALT_MASK
                                | gdk::ModifierType::SHIFT_MASK,
                        ) {
                            return glib::Propagation::Proceed;
                        }
                        let Some(key) = rating_key(key) else {
                            return glib::Propagation::Proceed;
                        };
                        if let Some(row) = weak.upgrade() {
                            row.pick_rating(&on_pick, |rating| {
                                rating_after_key(rating, key).unwrap_or(rating)
                            });
                        }
                        glib::Propagation::Stop
                    }
                });
                control.add_controller(keys);
            }
            Editor::Date(date) => self.connect_date(date, on_pick),
            Editor::Combo { row, .. } => {
                row.connect_selected_notify({
                    let (weak, on_pick) = (weak.clone(), on_pick.clone());
                    move |combo| {
                        let Some(row) = weak.upgrade() else { return };
                        if row.quiet.get() {
                            return;
                        }
                        row.picked(combo.selected(), &on_pick);
                    }
                });
            }
        }
    }

    fn connect_date(self: &Rc<Self>, date: &DateEditor, on_pick: &OnPick) {
        let weak = Rc::downgrade(self);
        let open = {
            let weak = weak.clone();
            move |_: &adw::ActionRow| {
                if let Some(row) = weak.upgrade()
                    && row.item.borrow().is_some()
                {
                    row.open_date();
                }
            }
        };
        date.row.connect_activated(open);
        // The popover hangs from the row, so it goes when the row does.
        date.row.connect_destroy({
            let popover = date.popover.clone();
            move |_| popover.unparent()
        });
        date.entry.connect_changed({
            let weak = weak.clone();
            move |entry| {
                if let Some(row) = weak.upgrade()
                    && !row.quiet.get()
                {
                    row.typed_day(&entry.text());
                }
            }
        });
        date.entry.connect_activate({
            let (weak, on_pick) = (weak.clone(), on_pick.clone());
            move |entry| {
                // Text that is not a day does nothing.
                if let Some(day) = parse_day(&entry.text())
                    && let Some(row) = weak.upgrade()
                {
                    row.pick_on(day, &on_pick);
                }
            }
        });
        date.clear.connect_clicked({
            let (weak, on_pick) = (weak.clone(), on_pick.clone());
            move |_| {
                if let Some(row) = weak.upgrade() {
                    row.close_date();
                    on_pick(&row, Change::Clear);
                }
            }
        });
        // A day is chosen by a click on one (greyed days of the next or the last month
        // included) and by Enter or Space on the calendar; the arrows and the month
        // buttons only move. The date is read once the calendar has taken the choice.
        let hit = Rc::new(Cell::new(false));
        let click = gtk::GestureClick::new();
        click.set_propagation_phase(gtk::PropagationPhase::Capture);
        click.connect_pressed({
            let (hit, calendar) = (hit.clone(), date.calendar.clone());
            move |_, _, x, y| hit.set(is_day_cell(&calendar, x, y))
        });
        click.connect_released({
            let (weak, on_pick, hit) = (weak.clone(), on_pick.clone(), hit.clone());
            move |_, _, _, _| {
                if hit.replace(false) {
                    let (weak, on_pick) = (weak.clone(), on_pick.clone());
                    glib::idle_add_local_once(move || {
                        if let Some(row) = weak.upgrade() {
                            row.choose_in_calendar(&on_pick);
                        }
                    });
                }
            }
        });
        click.connect_cancel({
            let hit = hit.clone();
            move |_, _| hit.set(false)
        });
        click.connect_stopped({
            let hit = hit.clone();
            move |_| hit.set(false)
        });
        date.calendar.add_controller(click);
        let keys = gtk::EventControllerKey::new();
        keys.set_propagation_phase(gtk::PropagationPhase::Capture);
        keys.connect_key_pressed({
            let (weak, on_pick) = (weak.clone(), on_pick.clone());
            move |_, key, _, modifiers| {
                let plain = !modifiers.intersects(
                    gdk::ModifierType::CONTROL_MASK
                        | gdk::ModifierType::ALT_MASK
                        | gdk::ModifierType::SHIFT_MASK,
                );
                if plain && chooses_day(key) {
                    if let Some(row) = weak.upgrade() {
                        row.choose_in_calendar(&on_pick);
                    }
                    return glib::Propagation::Stop;
                }
                glib::Propagation::Proceed
            }
        });
        date.calendar.add_controller(keys);
    }

    /// The day the calendar is on was chosen.
    fn choose_in_calendar(self: &Rc<Self>, on_pick: &OnPick) {
        let Editor::Date(date) = &self.editor else {
            return;
        };
        if let Some(day) = day_in(&date.calendar.date()) {
            self.pick_on(day, on_pick);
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

    /// The item the row shows, which a pick goes to.
    pub fn item(&self) -> Option<String> {
        self.item.borrow().clone()
    }

    pub fn set_name(&self, name: &str) {
        if *self.name.borrow() == name {
            return;
        }
        *self.name.borrow_mut() = name.to_owned();
        match &self.editor {
            Editor::Stars { row, control, .. } => {
                row.set_title(name);
                control.update_property(&[gtk::accessible::Property::Label(name)]);
            }
            Editor::Date(date) => date.row.set_title(name),
            Editor::Combo { row, .. } => row.set_title(name),
        }
    }

    /// The row's widget, which goes in the group.
    pub fn row(&self) -> gtk::Widget {
        match &self.editor {
            Editor::Stars { row, .. } => row.clone().upcast(),
            Editor::Date(date) => date.row.clone().upcast(),
            Editor::Combo { row, .. } => row.clone().upcast(),
        }
    }

    /// A spinner at the row's end while a pick is past a second without an answer.
    pub fn set_busy(&self, busy: bool) {
        self.spinner.set_visible(busy);
    }

    /// The row shows the library's value of `field` for the item `item`, dates in `zone`.
    pub fn show(&self, item: &str, field: &DetailsField, zone: &glib::TimeZone) {
        *self.item.borrow_mut() = Some(item.to_owned());
        self.quiet.set(true);
        match (&self.editor, field.value.as_ref()) {
            (Editor::Stars { .. }, Some(DetailsValue::Rating { value })) => {
                self.set_rating((*value).min(STARS));
            }
            (Editor::Stars { .. }, _) => self.set_rating(0),
            (Editor::Date(_), Some(DetailsValue::Date { ms })) => self.set_date(Some(*ms), zone),
            (Editor::Date(_), _) => self.set_date(None, zone),
            (Editor::Combo { yes_no: true, .. }, value) => {
                self.set_list(&[]);
                let value = match value {
                    Some(DetailsValue::YesNo { value }) => Some(*value),
                    _ => None,
                };
                self.select(yes_no_selected(value));
            }
            (Editor::Combo { .. }, value) => {
                self.set_list(&field.choices);
                let name = match value {
                    Some(DetailsValue::Choice { name }) => Some(name.as_str()),
                    _ => None,
                };
                self.select(choice_selected(name, &field.choices));
            }
        }
        self.quiet.set(false);
    }

    /// The row has no item: it shows no value and takes no pick.
    pub fn unload(&self) {
        *self.item.borrow_mut() = None;
        self.quiet.set(true);
        match &self.editor {
            Editor::Stars { .. } => self.set_rating(0),
            Editor::Date(_) => {
                self.close_date();
                self.set_date(None, &glib::TimeZone::local());
            }
            Editor::Combo { .. } => {
                self.set_list(&[]);
                self.select(0);
            }
        }
        self.quiet.set(false);
    }

    // The stars.

    fn set_rating(&self, rating: u8) {
        let Editor::Stars {
            control,
            buttons,
            rating: held,
            ..
        } = &self.editor
        else {
            return;
        };
        held.set(rating);
        for (index, button) in buttons.iter().enumerate() {
            button.set_icon_name(if (index as u8) < rating {
                "starred-symbolic"
            } else {
                "non-starred-symbolic"
            });
        }
        control.update_property(&[
            gtk::accessible::Property::ValueNow(f64::from(rating)),
            gtk::accessible::Property::ValueText(&rating_value_text(rating)),
        ]);
    }

    fn stars_focus(&self) {
        if let Editor::Stars { control, .. } = &self.editor {
            control.grab_focus();
        }
    }

    /// A star was clicked or a key pressed: `next` makes the new rating from the one
    /// shown. Nothing is sent without an item, or when the rating stays.
    fn pick_rating(self: &Rc<Self>, on_pick: &OnPick, next: impl Fn(u8) -> u8) {
        let Editor::Stars { rating, .. } = &self.editor else {
            return;
        };
        let shown = rating.get();
        let new = next(shown);
        if new != shown && self.item.borrow().is_some() {
            on_pick(self, rating_change(new));
        }
    }

    // A date.

    fn set_date(&self, ms: Option<i64>, zone: &glib::TimeZone) {
        let Editor::Date(date) = &self.editor else {
            return;
        };
        date.ms.set(ms);
        *date.zone.borrow_mut() = zone.clone();
        let (text, dim) = day_label(ms, zone);
        date.label.set_label(&text);
        if dim {
            date.label.add_css_class("dim-label");
        } else {
            date.label.remove_css_class("dim-label");
        }
        date.clear.set_visible(ms.is_some());
    }

    /// Opens the popover with the value's day in the entry, selected, and the calendar at
    /// its month, or at this month.
    fn open_date(&self) {
        let Editor::Date(date) = &self.editor else {
            return;
        };
        let zone = date.zone.borrow().clone();
        let day = date.ms.get().and_then(|ms| day_of(ms, &zone));
        self.quiet.set(true);
        date.entry.set_text(&day.map(Day::text).unwrap_or_default());
        date.entry.remove_css_class("error");
        match day {
            Some(day) => self.show_day(date, day, &zone),
            None => {
                let today = glib::DateTime::now(&zone).ok().and_then(|now| day_in(&now));
                if let Some(today) = today {
                    self.show_day(date, today, &zone);
                }
            }
        }
        self.quiet.set(false);
        date.popover.popup();
        date.entry.grab_focus();
        date.entry.select_region(0, -1);
    }

    fn show_day(&self, date: &DateEditor, day: Day, zone: &glib::TimeZone) {
        let Some(month) = i32::try_from(day.month).ok() else {
            return;
        };
        let Ok(time) = glib::DateTime::new(zone, day.year, month, day.day as i32, 12, 0, 0.0)
        else {
            return;
        };
        date.calendar.set_date(&time);
    }

    /// The entry holds `text`: the calendar follows a day, and text that is not one is
    /// marked.
    fn typed_day(&self, text: &str) {
        let Editor::Date(date) = &self.editor else {
            return;
        };
        match parse_day(text) {
            Some(day) => {
                date.entry.remove_css_class("error");
                date.entry.update_state(&[gtk::accessible::State::Invalid(
                    gtk::AccessibleInvalidState::False,
                )]);
                let zone = date.zone.borrow().clone();
                self.quiet.set(true);
                self.show_day(date, day, &zone);
                self.quiet.set(false);
            }
            None => {
                let wrong = !text.trim().is_empty();
                if wrong {
                    date.entry.add_css_class("error");
                } else {
                    date.entry.remove_css_class("error");
                }
                date.entry
                    .update_state(&[gtk::accessible::State::Invalid(if wrong {
                        gtk::AccessibleInvalidState::True
                    } else {
                        gtk::AccessibleInvalidState::False
                    })]);
            }
        }
    }

    /// `day` was picked: it is saved and the popover closes.
    fn pick_on(self: &Rc<Self>, day: Day, on_pick: &OnPick) {
        let Editor::Date(date) = &self.editor else {
            return;
        };
        let change = pick_day(day, date.ms.get(), &date.zone.borrow());
        self.close_date();
        if let Some(change) = change
            && self.item.borrow().is_some()
        {
            on_pick(self, change);
        }
    }

    /// Closes the date's popover, the focus going back to the row.
    fn close_date(&self) {
        if let Editor::Date(date) = &self.editor
            && date.popover.is_visible()
        {
            date.popover.popdown();
            date.row.grab_focus();
        }
    }

    // A list.

    /// Sets the entries of the list to what the field's `choices` make, when they are not
    /// those it has; the selection is set after by the caller.
    fn set_list(&self, choices: &[String]) {
        let Editor::Combo {
            list,
            choices: held,
            yes_no,
            ..
        } = &self.editor
        else {
            return;
        };
        let wanted = if *yes_no {
            yes_no_list()
        } else {
            choice_list(choices)
        };
        let now: Vec<String> = (0..list.n_items())
            .filter_map(|index| list.string(index).map(|text| text.to_string()))
            .collect();
        if now != wanted {
            let was = self.quiet.replace(true);
            let entries: Vec<&str> = wanted.iter().map(String::as_str).collect();
            list.splice(0, list.n_items(), &entries);
            self.quiet.set(was);
        }
        *held.borrow_mut() = choices.to_vec();
    }

    fn select(&self, index: u32) {
        if let Editor::Combo { row, .. } = &self.editor
            && row.selected() != index
        {
            row.set_selected(index);
        }
    }

    /// The entry `index` was picked.
    fn picked(self: &Rc<Self>, index: u32, on_pick: &OnPick) {
        let Editor::Combo {
            choices, yes_no, ..
        } = &self.editor
        else {
            return;
        };
        let change = if *yes_no {
            yes_no_change(index)
        } else {
            choice_change(index, &choices.borrow())
        };
        match change {
            Some(change) if self.item.borrow().is_some() => on_pick(self, change),
            // Nothing to pick on: the list shows nothing picked.
            _ => {
                self.quiet.set(true);
                self.select(0);
                self.quiet.set(false);
            }
        }
    }

    /// Whether the focus is in the row, its popover included.
    pub fn has_focus(&self) -> bool {
        let row = self.row();
        row.root()
            .and_then(|root| root.focus())
            .is_some_and(|focus| focus == row || focus.is_ancestor(&row))
    }

    /// Takes the focus: the stars' control, or the row.
    pub fn focus(&self) {
        match &self.editor {
            Editor::Stars { control, .. } => control.grab_focus(),
            _ => self.row().grab_focus(),
        };
    }

    // Popovers.

    /// The popover of this row that is open, which is the date's, or the combo's list.
    pub fn open_popover(&self) -> Option<gtk::Popover> {
        match &self.editor {
            Editor::Date(date) => date.popover.is_visible().then(|| date.popover.clone()),
            Editor::Combo { row, .. } => open_popover_in(row.upcast_ref()),
            Editor::Stars { .. } => None,
        }
    }

    /// Closes the popover that is open, the focus going back to the row.
    pub fn close_popover(&self) {
        match &self.editor {
            Editor::Date(_) => self.close_date(),
            _ => {
                if let Some(popover) = self.open_popover() {
                    popover.popdown();
                }
            }
        }
    }
}

/// The popover under `widget` that is open, if any.
fn open_popover_in(widget: &gtk::Widget) -> Option<gtk::Popover> {
    let mut child = widget.first_child();
    while let Some(current) = child {
        if let Ok(popover) = current.clone().downcast::<gtk::Popover>() {
            if popover.is_visible() {
                return Some(popover);
            }
        } else if let Some(popover) = open_popover_in(&current) {
            return Some(popover);
        }
        child = current.next_sibling();
    }
    None
}

/// Whether the point (`x`, `y`) of `calendar` is on a day of the grid.
fn is_day_cell(calendar: &gtk::Calendar, x: f64, y: f64) -> bool {
    let mut at = calendar.pick(x, y, gtk::PickFlags::DEFAULT);
    while let Some(widget) = at {
        if widget.has_css_class("day-number") {
            return true;
        }
        if &widget == calendar.upcast_ref::<gtk::Widget>() {
            return false;
        }
        at = widget.parent();
    }
    false
}

/// What a key means to the stars.
fn rating_key(key: gdk::Key) -> Option<RatingKey> {
    Some(match key {
        gdk::Key::Left | gdk::Key::KP_Left => RatingKey::Lower,
        gdk::Key::Right | gdk::Key::KP_Right => RatingKey::Raise,
        gdk::Key::_0 | gdk::Key::KP_0 | gdk::Key::Delete | gdk::Key::KP_Delete => RatingKey::Clear,
        gdk::Key::BackSpace => RatingKey::Clear,
        gdk::Key::_1 | gdk::Key::KP_1 => RatingKey::Set(1),
        gdk::Key::_2 | gdk::Key::KP_2 => RatingKey::Set(2),
        gdk::Key::_3 | gdk::Key::KP_3 => RatingKey::Set(3),
        gdk::Key::_4 | gdk::Key::KP_4 => RatingKey::Set(4),
        gdk::Key::_5 | gdk::Key::KP_5 => RatingKey::Set(5),
        _ => return None,
    })
}

/// The day a calendar's date is on.
fn day_in(time: &glib::DateTime) -> Option<Day> {
    Some(Day {
        year: time.year(),
        month: u32::try_from(time.month()).ok()?,
        day: u32::try_from(time.day_of_month()).ok()?,
    })
}

fn stars_editor(name: &str, spinner: &adw::Spinner) -> Editor {
    let control = gtk::Box::builder()
        .valign(gtk::Align::Center)
        .focusable(true)
        .accessible_role(gtk::AccessibleRole::Slider)
        .build();
    control.update_property(&[
        gtk::accessible::Property::Label(name),
        gtk::accessible::Property::ValueMin(0.0),
        gtk::accessible::Property::ValueMax(f64::from(STARS)),
    ]);
    let buttons: Vec<gtk::Button> = (0..STARS)
        .map(|_| {
            let button = gtk::Button::builder()
                .icon_name("non-starred-symbolic")
                .css_classes(["flat"])
                .focusable(false)
                .focus_on_click(false)
                .build();
            control.append(&button);
            button
        })
        .collect();
    // One row, which is no stop of its own: the control is.
    let row = adw::ActionRow::builder()
        .title(name)
        .activatable(false)
        .focusable(false)
        .build();
    row.add_suffix(&control);
    row.add_suffix(spinner);
    Editor::Stars {
        row,
        control,
        buttons,
        rating: Cell::new(0),
    }
}

fn date_editor(name: &str, spinner: &adw::Spinner) -> Editor {
    let label = gtk::Label::builder().valign(gtk::Align::Center).build();
    let row = adw::ActionRow::builder()
        .title(name)
        .activatable(true)
        .build();
    row.add_suffix(&label);
    row.add_suffix(spinner);
    let entry = gtk::Entry::builder()
        .placeholder_text(strings::date_placeholder())
        .width_chars(12)
        .max_length(32)
        .build();
    let calendar = gtk::Calendar::new();
    let clear = gtk::Button::builder()
        .label(strings::date_clear())
        .css_classes(["flat"])
        .visible(false)
        .build();
    let content = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(6)
        .margin_top(6)
        .margin_bottom(6)
        .margin_start(6)
        .margin_end(6)
        .build();
    content.append(&entry);
    content.append(&calendar);
    content.append(&clear);
    let popover = gtk::Popover::builder().child(&content).build();
    popover.set_parent(&row);
    Editor::Date(DateEditor {
        row,
        label,
        popover,
        entry,
        calendar,
        clear,
        ms: Cell::new(None),
        zone: RefCell::new(glib::TimeZone::local()),
    })
}
