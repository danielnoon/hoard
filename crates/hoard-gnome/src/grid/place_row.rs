//! The row above a collection's, a tag's, the Tags or the Trash's grid: the path bar at
//! its start and the count at its end, or in the Trash, which has no path, the count at
//! its start (docs/design/gnome-screens.md, The row above the grid).
//!
//! Both are widgets of the app's own that place their children by hand: the path folds
//! its leading parts into a "…" menu when it is wider than its room, and the count
//! leaves when it and the path do not both fit.

use std::cell::{Cell, RefCell};

use gtk::prelude::*;
use gtk::subclass::prelude::*;
use gtk::{gio, glib, pango};

use hoard_core::shell::{Abilities, TrashEmptying};

use crate::navigation::{PathPart, fits, fold};
use crate::search::ResultLine;
use crate::strings;

/// The row's height.
const HEIGHT: i32 = 44;

/// The space between the path and the count, at the least.
const SPACING: i32 = 12;

/// What is at the end of the row above the Trash's grid, in place of nothing: what
/// empties it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum End {
    None,
    /// "Empty Trash…".
    Button,
    /// A spinner and how far the emptying is.
    Progress(String),
}

/// Whether the Trash, `count` of whose items the person sees, is counted to hold
/// nothing, hidden from them (`unseen`) or not, or is not yet counted.
pub fn trash_is_empty(count: Option<u64>, unseen: bool) -> bool {
    !unseen && count.is_none_or(|count| count == 0)
}

/// The end of the row above the Trash's grid, which is `empty` as [`trash_is_empty`]
/// says.
pub fn trash_end(emptying: &TrashEmptying, abilities: Abilities, empty: bool) -> End {
    match *emptying {
        TrashEmptying::Running { done, total } if abilities.see_trash => {
            End::Progress(total.map_or_else(
                || strings::deleting().to_owned(),
                |total| strings::deleting_count(done, total),
            ))
        }
        TrashEmptying::No | TrashEmptying::Failed if abilities.delete_for_good && !empty => {
            End::Button
        }
        _ => End::None,
    }
}

/// Whether the count at the row's start is shown beside an `end` wide at its end, 0
/// with none: it gives way when both do not fit in `width`.
fn count_beside(count: i32, end: i32, width: i32) -> bool {
    end == 0 || fits(count, end, SPACING, width)
}

/// Where a child `wide` that starts `x` from the row's start is put in a row `width`
/// wide: from the left, or from the right in a right-to-left language.
fn start_at(rtl: bool, width: i32, x: i32, wide: i32) -> i32 {
    if rtl { width - x - wide } else { x }
}

/// The window action that goes to the part of the path with an index (a `u32`).
pub const GO_TO_PATH: &str = "win.go-to-path";

mod path_imp {
    use super::*;

    #[derive(Default)]
    pub struct PathBar {
        /// The "…" button, whose menu holds the folded parts.
        pub more: RefCell<Option<gtk::MenuButton>>,
        /// One widget per part: a flat button, and the place shown as a label.
        pub parts: RefCell<Vec<gtk::Widget>>,
        /// A `go-next-symbolic` image between parts.
        pub separators: RefCell<Vec<gtk::Image>>,
        pub shown: RefCell<Vec<PathPart>>,
        /// How many leading parts the last allocation folded.
        pub folded: Cell<usize>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for PathBar {
        const NAME: &'static str = "HoardPathBar";
        type Type = super::PathBar;
        type ParentType = gtk::Widget;

        fn class_init(class: &mut Self::Class) {
            class.set_css_name("hoard-pathbar");
        }
    }

    impl ObjectImpl for PathBar {
        fn constructed(&self) {
            self.parent_constructed();
            let obj = self.obj();
            obj.set_overflow(gtk::Overflow::Hidden);
            // A bare "…", with no arrow: the menu is the folded parts.
            let more = gtk::MenuButton::builder()
                .child(&gtk::Label::new(Some("…")))
                .tooltip_text(strings::path_parent_places())
                .css_classes(["flat"])
                .valign(gtk::Align::Center)
                .menu_model(&gio::Menu::new())
                .build();
            // The menu is made as it opens, from the parts folded then, and not while
            // the row is being allocated.
            more.set_create_popup_func(glib::clone!(
                #[weak]
                obj,
                move |_| obj.imp().fill_menu()
            ));
            more.set_parent(&*obj);
            *self.more.borrow_mut() = Some(more);
        }

        fn dispose(&self) {
            if let Some(more) = self.more.borrow_mut().take() {
                more.unparent();
            }
            for part in self.parts.borrow_mut().drain(..) {
                part.unparent();
            }
            for separator in self.separators.borrow_mut().drain(..) {
                separator.unparent();
            }
        }
    }

    impl WidgetImpl for PathBar {
        fn measure(&self, orientation: gtk::Orientation, for_size: i32) -> (i32, i32, i32, i32) {
            let widths = self.widths();
            let parts = self.parts.borrow();
            match orientation {
                gtk::Orientation::Horizontal => {
                    let separator = self.separator_width();
                    let all =
                        widths.iter().sum::<i32>() + separator * (widths.len() as i32 - 1).max(0);
                    // The smallest: the button, the parent and the place shown.
                    let most = widths.len().saturating_sub(2);
                    let ellipsis = if most > 0 { self.ellipsis_width() } else { 0 };
                    let rest: i32 = widths[most..].iter().sum::<i32>()
                        + separator * (widths.len() - most).saturating_sub(1) as i32;
                    let least = rest + if most > 0 { ellipsis + separator } else { 0 };
                    (least, all.max(least), -1, -1)
                }
                _ => {
                    let mut height = 0;
                    for part in parts.iter() {
                        height = height.max(part.measure(orientation, for_size).0);
                    }
                    if let Some(more) = &*self.more.borrow() {
                        height = height.max(more.measure(orientation, -1).0);
                    }
                    (height, height, -1, -1)
                }
            }
        }

        fn size_allocate(&self, width: i32, height: i32, _baseline: i32) {
            let widths = self.widths();
            let separator = self.separator_width();
            let ellipsis = self.ellipsis_width();
            let folded = fold(&widths, ellipsis, separator, width);
            self.folded.set(folded);
            let rtl = self.obj().direction() == gtk::TextDirection::Rtl;
            let parts = self.parts.borrow();
            let separators = self.separators.borrow();
            let more = self.more.borrow();
            // What is shown, left to right, with its width.
            let mut row: Vec<(gtk::Widget, i32)> = Vec::new();
            if folded > 0 {
                if let Some(more) = &*more {
                    row.push((more.clone().upcast(), ellipsis));
                }
                if let Some(first) = separators.get(folded - 1) {
                    row.push((first.clone().upcast(), separator));
                }
            }
            for index in folded..parts.len() {
                row.push((parts[index].clone(), widths[index]));
                if let Some(next) = separators.get(index) {
                    row.push((next.clone().upcast(), separator));
                }
            }
            let shown: Vec<&gtk::Widget> = row.iter().map(|(widget, _)| widget).collect();
            let all = parts
                .iter()
                .map(|part| part.upcast_ref::<gtk::Widget>())
                .chain(separators.iter().map(|image| image.upcast_ref()))
                .chain(more.iter().map(|more| more.upcast_ref()));
            for widget in all {
                widget.set_child_visible(shown.contains(&widget));
            }
            let mut x = 0;
            for (widget, wide) in &row {
                // The last that fits is cut short; the place shown ellipsizes.
                let wide = (*wide).min((width - x).max(0));
                let at = gtk::gsk::Transform::new().translate(&gtk::graphene::Point::new(
                    start_at(rtl, width, x, wide) as f32,
                    0.0,
                ));
                widget.allocate(wide, height, -1, Some(at));
                x += wide;
            }
        }
    }

    impl PathBar {
        /// The natural width of each part.
        fn widths(&self) -> Vec<i32> {
            self.parts
                .borrow()
                .iter()
                .map(|part| part.measure(gtk::Orientation::Horizontal, -1).1)
                .collect()
        }

        fn separator_width(&self) -> i32 {
            self.separators.borrow().first().map_or(16, |image| {
                image.measure(gtk::Orientation::Horizontal, -1).1
            })
        }

        fn ellipsis_width(&self) -> i32 {
            self.more
                .borrow()
                .as_ref()
                .map_or(0, |more| more.measure(gtk::Orientation::Horizontal, -1).1)
        }

        /// The menu of the parts the last allocation folded, in order, each with its icon.
        fn fill_menu(&self) {
            let folded = self.folded.get();
            let menu = gio::Menu::new();
            for (index, part) in self.shown.borrow().iter().take(folded).enumerate() {
                let item = gio::MenuItem::new(Some(&part.name), None);
                item.set_action_and_target_value(
                    Some(GO_TO_PATH),
                    Some(&(index as u32).to_variant()),
                );
                item.set_icon(&gio::ThemedIcon::new(part.icon));
                menu.append_item(&item);
            }
            if let Some(more) = &*self.more.borrow() {
                more.set_menu_model(Some(&menu));
            }
        }

        /// Replaces the parts shown.
        pub fn set(&self, parts: Vec<PathPart>) {
            let obj = self.obj();
            for widget in self.parts.borrow_mut().drain(..) {
                widget.unparent();
            }
            for separator in self.separators.borrow_mut().drain(..) {
                separator.unparent();
            }
            let last = parts.len().saturating_sub(1);
            for (index, part) in parts.iter().enumerate() {
                let widget: gtk::Widget = if index == last {
                    gtk::Label::builder()
                        .label(&part.name)
                        .css_classes(["heading"])
                        .ellipsize(pango::EllipsizeMode::End)
                        .single_line_mode(true)
                        .margin_start(6)
                        .margin_end(6)
                        .valign(gtk::Align::Center)
                        .build()
                        .upcast()
                } else {
                    gtk::Button::builder()
                        .label(&part.name)
                        .css_classes(["flat"])
                        .action_name(GO_TO_PATH)
                        .action_target(&(index as u32).to_variant())
                        .valign(gtk::Align::Center)
                        .build()
                        .upcast()
                };
                widget.set_parent(&*obj);
                self.parts.borrow_mut().push(widget);
                if index < last {
                    let image = gtk::Image::from_icon_name("go-next-symbolic");
                    image.add_css_class("dim-label");
                    image.set_valign(gtk::Align::Center);
                    image.set_parent(&*obj);
                    self.separators.borrow_mut().push(image);
                }
            }
            *self.shown.borrow_mut() = parts;
            self.folded.set(0);
            obj.queue_resize();
        }
    }
}

glib::wrapper! {
    /// The path from the top-level place to the one shown.
    pub struct PathBar(ObjectSubclass<path_imp::PathBar>)
        @extends gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl PathBar {
    fn new() -> PathBar {
        glib::Object::new()
    }

    /// Shows `parts`, the last as the place shown, when they differ from those shown.
    fn set(&self, parts: Vec<PathPart>) {
        if *self.imp().shown.borrow() != parts {
            self.imp().set(parts);
        }
    }
}

mod row_imp {
    use super::*;

    #[derive(Default)]
    pub struct PlaceRow {
        pub path: RefCell<Option<PathBar>>,
        /// The count, or in a search's line the order, at the row's end.
        pub count: gtk::Label,
        /// A search's line: the icon, the count or reason, the suffix, "showing the last".
        pub line: gtk::Box,
        pub icon: gtk::Image,
        pub main: gtk::Label,
        pub suffix: gtk::Label,
        pub last: gtk::Label,
        /// Whether the count stands at the row's start, in place of the path.
        pub count_leads: Cell<bool>,
        /// Whether the line is shown in place of the path.
        pub searching: Cell<bool>,
        /// The widget at the row's start, before the path or the line.
        pub start: RefCell<Option<gtk::Widget>>,
        /// What is at the row's end where the count leads: the button or the progress.
        pub end: gtk::Box,
        pub empty: gtk::Button,
        pub progress: gtk::Box,
        pub progress_text: gtk::Label,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for PlaceRow {
        const NAME: &'static str = "HoardPlaceRow";
        type Type = super::PlaceRow;
        type ParentType = gtk::Widget;

        fn class_init(class: &mut Self::Class) {
            class.set_css_name("hoard-place-row");
        }
    }

    impl ObjectImpl for PlaceRow {
        fn constructed(&self) {
            self.parent_constructed();
            let obj = self.obj();
            obj.add_css_class("hoard-place-row");
            obj.set_overflow(gtk::Overflow::Hidden);
            let path = PathBar::new();
            path.set_parent(&*obj);
            *self.path.borrow_mut() = Some(path);
            self.count.add_css_class("dim-label");
            self.count.set_xalign(1.0);
            self.count.set_parent(&*obj);

            self.line.set_orientation(gtk::Orientation::Horizontal);
            self.line.set_spacing(6);
            self.icon.set_icon_name(Some("dialog-warning-symbolic"));
            self.icon.add_css_class("error");
            self.icon.set_visible(false);
            self.line.append(&self.icon);
            for label in [&self.main, &self.suffix, &self.last] {
                label.set_ellipsize(pango::EllipsizeMode::End);
                label.set_single_line_mode(true);
                label.set_valign(gtk::Align::Center);
                self.line.append(label);
            }
            self.suffix.add_css_class("dim-label");
            self.last.add_css_class("dim-label");
            self.last.set_label(strings::search_showing_last());
            self.line.set_margin_start(6);
            self.line.set_margin_end(6);
            self.line.set_parent(&*obj);
            self.line.set_child_visible(false);

            self.empty.set_label(strings::empty_trash_button());
            self.empty.set_valign(gtk::Align::Center);
            self.progress.set_spacing(6);
            self.progress.append(
                &adw::Spinner::builder()
                    .width_request(16)
                    .height_request(16)
                    .valign(gtk::Align::Center)
                    .build(),
            );
            self.progress_text.set_ellipsize(pango::EllipsizeMode::End);
            self.progress.append(&self.progress_text);
            self.end.append(&self.empty);
            self.end.append(&self.progress);
            self.end.set_visible(false);
            self.end.set_parent(&*obj);
        }

        fn dispose(&self) {
            if let Some(path) = self.path.borrow_mut().take() {
                path.unparent();
            }
            if let Some(start) = self.start.borrow_mut().take() {
                start.unparent();
            }
            self.line.unparent();
            self.count.unparent();
            self.end.unparent();
        }
    }

    impl WidgetImpl for PlaceRow {
        fn measure(&self, orientation: gtk::Orientation, _for_size: i32) -> (i32, i32, i32, i32) {
            if self.path.borrow().is_none() {
                return (0, 0, -1, -1);
            }
            match orientation {
                gtk::Orientation::Horizontal => {
                    let (least, natural, _, _) = self.lead().measure(orientation, -1);
                    let start = self.start_width();
                    let count = self.count_width();
                    let spacing = if count > 0 { SPACING + count } else { 0 };
                    let end = self.end_width();
                    // Beside an end the count that leads can go.
                    let (least, natural) = if end > 0 && self.leads() {
                        (end, natural + SPACING + end)
                    } else {
                        (least, natural)
                    };
                    (start + least, start + natural + spacing, -1, -1)
                }
                _ => (HEIGHT, HEIGHT, -1, -1),
            }
        }

        fn size_allocate(&self, width: i32, height: i32, _baseline: i32) {
            let path = self.path.borrow();
            let Some(path) = &*path else { return };
            let searching = self.searching.get();
            let leads = self.leads();
            path.set_child_visible(!searching && !leads);
            self.line.set_child_visible(searching);
            let lead = self.lead();
            let (_, natural, _, _) = lead.measure(gtk::Orientation::Horizontal, -1);
            let start = self.start_width();
            let count = self.count_width();
            let show = count > 0 && fits(start + natural, count, SPACING, width);
            let end = self.end_width().min(width);
            let count_leads_shown = leads && count_beside(start + natural, end, width);
            self.count.set_child_visible(show || count_leads_shown);
            let rtl = self.obj().direction() == gtk::TextDirection::Rtl;
            let at = |x: i32, wide: i32| {
                Some(
                    gtk::gsk::Transform::new().translate(&gtk::graphene::Point::new(
                        start_at(rtl, width, x, wide) as f32,
                        0.0,
                    )),
                )
            };
            if let Some(widget) = &*self.start.borrow()
                && start > 0
            {
                widget.set_child_visible(true);
                widget.allocate(start, height, -1, at(0, start));
            } else if let Some(widget) = &*self.start.borrow() {
                widget.set_child_visible(false);
            }
            if !leads || count_leads_shown {
                let lead_width = natural.min((width - start).max(0));
                lead.allocate(lead_width, height, -1, at(start, lead_width));
            }
            if end > 0 {
                self.end.allocate(end, height, -1, at(width - end, end));
            }
            if show {
                self.count
                    .allocate(count, height, -1, at(width - count, count));
            }
        }
    }

    impl PlaceRow {
        /// Whether the count is what fills the row after the start.
        fn leads(&self) -> bool {
            self.count_leads.get() && !self.searching.get()
        }

        /// What fills the row after the start: the path, the count, or a search's line.
        fn lead(&self) -> gtk::Widget {
            if self.leads() {
                self.count.clone().upcast()
            } else if self.searching.get() {
                self.line.clone().upcast()
            } else {
                self.path
                    .borrow()
                    .clone()
                    .map_or_else(|| self.line.clone().upcast(), |path| path.upcast())
            }
        }

        /// The start widget's width plus the space after it, 0 with none shown.
        fn start_width(&self) -> i32 {
            match &*self.start.borrow() {
                Some(widget) if widget.is_visible() => {
                    widget.measure(gtk::Orientation::Horizontal, -1).1 + SPACING
                }
                _ => 0,
            }
        }

        /// The natural width of the end widget, none while it is not shown.
        fn end_width(&self) -> i32 {
            if self.end.get_visible() {
                self.end.measure(gtk::Orientation::Horizontal, -1).1
            } else {
                0
            }
        }

        /// The natural width of the count at the row's end, none with no count there.
        fn count_width(&self) -> i32 {
            if self.leads() || self.count.label().is_empty() {
                return 0;
            }
            self.count.measure(gtk::Orientation::Horizontal, -1).1
        }
    }
}

glib::wrapper! {
    /// The row above the grid: path and count.
    pub struct PlaceRow(ObjectSubclass<row_imp::PlaceRow>)
        @extends gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

/// Takes `widget` out of its parent, whatever the parent is.
pub fn detach(widget: &gtk::Widget) {
    let Some(parent) = widget.parent() else {
        return;
    };
    if let Some(container) = parent.downcast_ref::<gtk::Box>() {
        container.remove(widget);
    } else if let Some(row) = parent.downcast_ref::<PlaceRow>() {
        row.set_start(None);
    } else if let Some(revealer) = parent.downcast_ref::<gtk::Revealer>() {
        revealer.set_child(None::<&gtk::Widget>);
    } else {
        widget.unparent();
    }
}

impl PlaceRow {
    pub fn new() -> PlaceRow {
        glib::Object::new()
    }

    /// Shows `parts` and `count`, rebuilding the parts only when they differ.
    pub fn set(&self, parts: Vec<PathPart>, count: Option<String>) {
        let imp = self.imp();
        if let Some(path) = &*imp.path.borrow() {
            path.set(parts);
        }
        imp.count.set_label(count.as_deref().unwrap_or_default());
        self.queue_resize();
    }

    /// Shows `end` at the row's end; whether the button left with the focus on it.
    pub fn set_end(&self, end: End) -> bool {
        let imp = self.imp();
        let left = end != End::Button && imp.empty.is_focus();
        imp.empty.set_visible(end == End::Button);
        imp.progress.set_visible(matches!(end, End::Progress(_)));
        if let End::Progress(text) = &end {
            imp.progress_text.set_label(text);
        }
        imp.end.set_visible(end != End::None);
        self.queue_resize();
        left
    }

    /// Whether "Empty Trash…" is at the row's end.
    pub fn has_empty_button(&self) -> bool {
        let imp = self.imp();
        imp.end.get_visible() && imp.empty.get_visible()
    }

    /// Calls `empty` when "Empty Trash…" is pressed.
    pub fn connect_empty(&self, empty: impl Fn() + 'static) {
        self.imp().empty.connect_clicked(move |_| empty());
    }

    /// Puts the count at the row's start, dimmed as at its end, or back there.
    pub fn set_count_leads(&self, leads: bool) {
        let imp = self.imp();
        if imp.count_leads.replace(leads) == leads {
            return;
        }
        // Where the path's labels and a search's line start.
        imp.count.set_margin_start(if leads { 6 } else { 0 });
        imp.count.set_xalign(if leads { 0.0 } else { 1.0 });
        self.queue_resize();
    }

    /// Shows a search's line in place of the path and count, or with `None` the path and
    /// count again.
    pub fn set_line(&self, line: Option<ResultLine>) {
        let imp = self.imp();
        imp.searching.set(line.is_some());
        let Some(line) = line else {
            self.queue_resize();
            return;
        };
        let (main, suffix, mistake, order) = match line {
            ResultLine::Count {
                count,
                suffix,
                order,
            } => (count, suffix, false, order),
            ResultLine::Mistake { reason, order } => (reason, None, true, order),
            ResultLine::Blank { order } => (String::new(), None, false, order),
        };
        imp.icon.set_visible(mistake);
        imp.last.set_visible(mistake);
        imp.main.set_label(&main);
        imp.main.set_visible(!main.is_empty());
        imp.main
            .set_css_classes(if mistake { &["error"] } else { &["heading"] });
        imp.suffix.set_label(suffix.as_deref().unwrap_or_default());
        imp.suffix.set_visible(suffix.is_some());
        imp.count.set_label(order.unwrap_or_default());
        self.queue_resize();
    }

    /// Puts `widget` at the row's start, taking it from where it was; none takes the one
    /// there away.
    pub fn set_start(&self, widget: Option<&gtk::Widget>) {
        let imp = self.imp();
        if widget == imp.start.borrow().as_ref() {
            return;
        }
        if let Some(old) = imp.start.borrow_mut().take() {
            old.unparent();
        }
        if let Some(widget) = widget {
            detach(widget);
            widget.set_parent(self);
            *imp.start.borrow_mut() = Some(widget.clone());
        }
        self.queue_resize();
    }

    /// Whether a widget is at the start and visible.
    pub fn has_visible_start(&self) -> bool {
        self.imp()
            .start
            .borrow()
            .as_ref()
            .is_some_and(|widget| widget.is_visible())
    }

    /// Whether the margins are the grid's narrow ones.
    pub fn set_narrow(&self, narrow: bool) {
        if narrow {
            self.add_css_class("narrow");
        } else {
            self.remove_css_class("narrow");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn abilities(see_trash: bool, delete_for_good: bool) -> Abilities {
        Abilities {
            add: false,
            make_collection: false,
            see_trash,
            administer: false,
            edit: false,
            make_tags: false,
            triage: see_trash,
            delete_for_good,
            manage_tags: false,
            arrange_collections: false,
        }
    }

    #[test]
    fn the_trashs_row_ends_by_what_it_holds_seen_and_hidden() {
        let admin = abilities(true, true);
        for (count, unseen, end) in [
            (Some(0), false, End::None),
            (Some(0), true, End::Button),
            (Some(214), false, End::Button),
            (Some(214), true, End::Button),
            (None, false, End::None),
            (None, true, End::Button),
        ] {
            let empty = trash_is_empty(count, unseen);
            assert_eq!(
                trash_end(&TrashEmptying::No, admin, empty),
                end,
                "{count:?} {unseen}"
            );
        }
    }

    #[test]
    fn the_button_is_an_admins_while_the_trash_holds_something_and_is_not_emptied() {
        let admin = abilities(true, true);
        for emptying in [TrashEmptying::No, TrashEmptying::Failed] {
            assert_eq!(trash_end(&emptying, admin, false), End::Button);
            assert_eq!(trash_end(&emptying, admin, true), End::None);
            assert_eq!(
                trash_end(&emptying, abilities(true, false), false),
                End::None
            );
        }
    }

    #[test]
    fn everyone_who_sees_the_trash_sees_how_far_it_is_emptied() {
        let counting = TrashEmptying::Running {
            done: 0,
            total: None,
        };
        let counted = TrashEmptying::Running {
            done: 500,
            total: Some(2140),
        };
        for abilities in [abilities(true, true), abilities(true, false)] {
            // Also once the grid holds nothing and the job is not over.
            for empty in [false, true] {
                assert_eq!(
                    trash_end(&counting, abilities, empty),
                    End::Progress("Deleting…".to_owned())
                );
                assert_eq!(
                    trash_end(&counted, abilities, empty),
                    End::Progress("Deleting… 500 of 2140".to_owned())
                );
            }
        }
        assert_eq!(
            trash_end(&counted, abilities(false, false), false),
            End::None
        );
    }

    #[test]
    fn the_count_gives_way_to_the_end_when_both_do_not_fit() {
        assert!(count_beside(100, 80, 100 + SPACING + 80));
        assert!(!count_beside(100, 80, 100 + SPACING + 79));
        // With nothing at the end it stays however narrow.
        assert!(count_beside(100, 0, 10));
    }

    #[test]
    fn a_right_to_left_row_is_laid_out_from_the_right() {
        // 100 wide, a child 30 wide at 10 from the start.
        assert_eq!(start_at(false, 100, 10, 30), 10);
        assert_eq!(start_at(true, 100, 10, 30), 60);
        // The count at the end of the row is at the start of a right-to-left one.
        assert_eq!(start_at(false, 100, 100 - 20, 20), 80);
        assert_eq!(start_at(true, 100, 100 - 20, 20), 0);
        // A child that fills the row is at 0 both ways.
        assert_eq!(start_at(true, 100, 0, 100), 0);
    }
}
