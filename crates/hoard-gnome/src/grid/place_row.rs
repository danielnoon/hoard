//! The row above a collection's, a tag's or the Tags grid: the path bar at its start and
//! the count at its end (docs/design/gnome-screens.md, The row above the grid).
//!
//! Both are widgets of the app's own that place their children by hand: the path folds
//! its leading parts into a "…" menu when it is wider than its room, and the count
//! leaves when it and the path do not both fit.

use std::cell::{Cell, RefCell};

use gtk::prelude::*;
use gtk::subclass::prelude::*;
use gtk::{gio, glib, pango};

use crate::navigation::{PathPart, fits, fold};
use crate::strings;

/// The row's height.
const HEIGHT: i32 = 44;

/// The space between the path and the count, at the least.
const SPACING: i32 = 12;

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
        pub count: gtk::Label,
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
        }

        fn dispose(&self) {
            if let Some(path) = self.path.borrow_mut().take() {
                path.unparent();
            }
            self.count.unparent();
        }
    }

    impl WidgetImpl for PlaceRow {
        fn measure(&self, orientation: gtk::Orientation, _for_size: i32) -> (i32, i32, i32, i32) {
            let path = self.path.borrow();
            let Some(path) = &*path else {
                return (0, 0, -1, -1);
            };
            match orientation {
                gtk::Orientation::Horizontal => {
                    let (least, natural, _, _) = path.measure(orientation, -1);
                    let count = self.count_width();
                    let spacing = if count > 0 { SPACING + count } else { 0 };
                    (least, natural + spacing, -1, -1)
                }
                _ => (HEIGHT, HEIGHT, -1, -1),
            }
        }

        fn size_allocate(&self, width: i32, height: i32, _baseline: i32) {
            let path = self.path.borrow();
            let Some(path) = &*path else { return };
            let (_, natural, _, _) = path.measure(gtk::Orientation::Horizontal, -1);
            let count = self.count_width();
            let show = count > 0 && fits(natural, count, SPACING, width);
            self.count.set_child_visible(show);
            let rtl = self.obj().direction() == gtk::TextDirection::Rtl;
            let path_width = natural.min(width);
            let at = |x: i32, wide: i32| {
                Some(
                    gtk::gsk::Transform::new().translate(&gtk::graphene::Point::new(
                        start_at(rtl, width, x, wide) as f32,
                        0.0,
                    )),
                )
            };
            path.allocate(path_width, height, -1, at(0, path_width));
            if show {
                self.count
                    .allocate(count, height, -1, at(width - count, count));
            }
        }
    }

    impl PlaceRow {
        /// The count's natural width, none with no count.
        fn count_width(&self) -> i32 {
            if self.count.label().is_empty() {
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
