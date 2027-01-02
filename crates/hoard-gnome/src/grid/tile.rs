//! A grid's tile and the factory that makes, binds and unbinds it
//! (docs/design/gnome-screens.md, Tiles; docs/design/gnome.md, Grid).
//!
//! A tile is square: its height is the width the grid gives it. It holds the thumbnail
//! whole in a faint well, the kind's icon when there is no thumbnail to show, and the
//! badge at the bottom start. Bound, it asks the loader for its thumbnail, with its
//! position, which the loader's queue weighs against the shown range; unbound, it drops
//! the texture and withdraws the request.
//!
//! A folder tile is the same square: the child's icon, its name on one line and its
//! item count in the well. A filler, the empty position that ends a row of folder tiles,
//! draws nothing, takes no pointer and is not focusable.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use gtk::prelude::*;
use gtk::subclass::prelude::*;
use gtk::{gdk, glib, pango};
use hoard_core::api::ThumbnailSize;
use hoard_core::grid::{GridChild, ItemKind, Tile};

use super::layout::{self, Badge};
use super::model::TileObject;
use super::thumbnails::{Held, Missing, Shown, Thumbnails, Token, needs_asking};
use crate::item_states::Dimming;
use crate::strings;

thread_local! {
    /// The tile widgets alive, for the frame meter.
    static WIDGETS: Cell<usize> = const { Cell::new(0) };
}

/// How many tile widgets are alive.
pub fn widgets() -> usize {
    WIDGETS.with(Cell::get)
}

mod imp {
    use super::*;

    #[derive(Default)]
    pub struct TileWidget {
        pub well: gtk::Overlay,
        pub picture: gtk::Picture,
        pub icon: gtk::Image,
        pub badge: gtk::Box,
        pub badge_icon: gtk::Image,
        pub badge_label: gtk::Label,
        /// What a folder tile shows in its well.
        pub folder: gtk::Box,
        pub folder_icon: gtk::Image,
        pub folder_name: gtk::Label,
        pub folder_count: gtk::Label,
        /// The mark of a sensitive item, at the top end.
        pub sensitive: gtk::Image,
        /// The selection's mark, at the top start: drawn while items are being selected.
        pub mark: gtk::Image,
        /// The list item the tile is in, which says whether it is selected.
        pub list_item: glib::WeakRef<gtk::ListItem>,
        /// Whether items are being selected.
        pub selecting: RefCell<Rc<Selecting>>,
        /// Says which items are on their way out, which are dimmed.
        pub dimming: RefCell<Rc<Dimming>>,
        /// What it holds of its thumbnail.
        pub held: RefCell<Held>,
        /// The loader's token while it is asked for.
        pub token: Cell<Option<Token>>,
        /// The tile object bound, and the handler that follows it.
        pub bound: RefCell<Option<(TileObject, glib::SignalHandlerId)>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for TileWidget {
        const NAME: &'static str = "HoardTile";
        type Type = super::TileWidget;
        type ParentType = gtk::Widget;

        fn class_init(class: &mut Self::Class) {
            class.set_css_name("hoard-tile");
        }
    }

    impl ObjectImpl for TileWidget {
        fn constructed(&self) {
            self.parent_constructed();
            let obj = self.obj();
            obj.add_css_class("hoard-tile");
            obj.set_overflow(gtk::Overflow::Hidden);

            self.picture.set_content_fit(gtk::ContentFit::Contain);
            self.picture.set_can_shrink(true);
            self.well.set_child(Some(&self.picture));
            self.well.add_css_class("hoard-tile-well");
            self.well.set_overflow(gtk::Overflow::Hidden);

            self.icon.set_pixel_size(48);
            self.icon.add_css_class("hoard-tile-icon");
            self.icon.set_halign(gtk::Align::Center);
            self.icon.set_valign(gtk::Align::Center);
            self.icon.set_visible(false);
            self.well.add_overlay(&self.icon);

            self.folder_icon.set_pixel_size(48);
            self.folder_icon.add_css_class("hoard-tile-icon");
            self.folder_name.add_css_class("heading");
            self.folder_name.set_ellipsize(pango::EllipsizeMode::End);
            self.folder_name.set_single_line_mode(true);
            self.folder_count.add_css_class("dim-label");
            self.folder_count.add_css_class("caption");
            self.folder.set_orientation(gtk::Orientation::Vertical);
            self.folder.set_spacing(4);
            self.folder.set_margin_start(6);
            self.folder.set_margin_end(6);
            self.folder.set_halign(gtk::Align::Fill);
            self.folder.set_valign(gtk::Align::Center);
            self.folder.append(&self.folder_icon);
            self.folder.append(&self.folder_name);
            self.folder.append(&self.folder_count);
            self.folder.set_visible(false);
            self.well.add_overlay(&self.folder);

            self.badge.set_spacing(4);
            self.badge.add_css_class("hoard-tile-badge");
            self.badge.set_halign(gtk::Align::Start);
            self.badge.set_valign(gtk::Align::End);
            self.badge.append(&self.badge_icon);
            self.badge.append(&self.badge_label);
            self.badge.set_visible(false);
            self.well.add_overlay(&self.badge);

            self.sensitive.set_icon_name(Some("view-conceal-symbolic"));
            self.sensitive.add_css_class("hoard-tile-badge");
            self.sensitive.add_css_class("hoard-tile-sensitive");
            self.sensitive.set_halign(gtk::Align::End);
            self.sensitive.set_valign(gtk::Align::Start);
            self.sensitive.set_visible(false);
            self.well.add_overlay(&self.sensitive);

            self.mark.set_icon_name(Some("object-select-symbolic"));
            self.mark.add_css_class("hoard-tile-mark");
            self.mark.set_halign(gtk::Align::Start);
            self.mark.set_valign(gtk::Align::Start);
            self.well.add_overlay(&self.mark);

            self.well.set_parent(&*obj);
            WIDGETS.with(|count| count.set(count.get() + 1));
        }

        fn dispose(&self) {
            self.well.unparent();
            WIDGETS.with(|count| count.set(count.get().saturating_sub(1)));
        }
    }

    impl WidgetImpl for TileWidget {
        fn request_mode(&self) -> gtk::SizeRequestMode {
            gtk::SizeRequestMode::HeightForWidth
        }

        /// As wide as the grid's column, as high as it is wide.
        fn measure(&self, orientation: gtk::Orientation, for_size: i32) -> (i32, i32, i32, i32) {
            // Measured so that GTK may allocate it; its size is not the tile's.
            let _ = self.well.measure(orientation, -1);
            match orientation {
                gtk::Orientation::Vertical if for_size >= 0 => (for_size, for_size, -1, -1),
                _ => (0, layout::TileSize::default().side(), -1, -1),
            }
        }

        fn size_allocate(&self, width: i32, height: i32, baseline: i32) {
            self.well.allocate(width, height, baseline, None);
        }
    }
}

glib::wrapper! {
    pub struct TileWidget(ObjectSubclass<imp::TileWidget>)
        @extends gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl TileWidget {
    fn new() -> TileWidget {
        glib::Object::new()
    }

    /// The core's position of the tile bound, none for a filler or nothing.
    fn core_position(&self) -> Option<u64> {
        let bound = self.imp().bound.borrow();
        let (object, _) = bound.as_ref()?;
        (!object.is_filler()).then(|| u64::from(object.position()))
    }

    /// The list's position of the tile, a filler's too; none while it is in no list item.
    pub fn list_position(&self) -> Option<u32> {
        let position = self.imp().list_item.upgrade()?.position();
        (position != gtk::INVALID_LIST_POSITION).then_some(position)
    }

    /// Tints the tile while a rubber band takes it; never a folder's, nor a filler.
    pub fn set_taken(&self, taken: bool) {
        if taken && self.core_position().is_some() && !self.is_folder() {
            self.add_css_class(TAKEN);
        } else {
            self.remove_css_class(TAKEN);
        }
    }

    /// Whether the tile bound is a folder's.
    fn is_folder(&self) -> bool {
        let bound = self.imp().bound.borrow();
        (bound.as_ref())
            .is_some_and(|(object, _)| matches!(object.tile(), Some(Tile::Child { .. })))
    }

    /// Has the list item say whether the item is sensitive, and whether it is selected
    /// while items are being selected; a folder's and a filler's say nothing.
    fn describe(&self) {
        let imp = self.imp();
        let Some(item) = imp.list_item.upgrade() else {
            return;
        };
        let takes_part =
            imp.selecting.borrow().on.get() && self.core_position().is_some() && !self.is_folder();
        item.set_accessible_description(&description(
            self.is_sensitive(),
            takes_part.then(|| item.is_selected()),
        ));
    }

    /// Whether the tile bound is a sensitive item's.
    fn is_sensitive(&self) -> bool {
        let bound = self.imp().bound.borrow();
        (bound.as_ref()).is_some_and(
            |(object, _)| matches!(object.tile(), Some(Tile::Item { item }) if item.sensitive),
        )
    }

    /// Follows `object` and shows its tile.
    fn bind(&self, object: &TileObject, loader: &Rc<Thumbnails>, sides: &Sides) {
        let handler = object.connect_changed({
            let (tile, loader, sides) = (self.downgrade(), loader.clone(), sides.clone());
            move |object| {
                if let Some(tile) = tile.upgrade() {
                    tile.fill(object, &loader, &sides);
                }
            }
        });
        *self.imp().bound.borrow_mut() = Some((object.clone(), handler));
        self.set_filler(object.is_filler());
        self.fill(object, loader, sides);
    }

    /// Stops following its object, drops the texture and withdraws the request.
    fn unbind(&self, loader: &Thumbnails) {
        if let Some((object, handler)) = self.imp().bound.borrow_mut().take() {
            object.disconnect(handler);
        }
        self.clear_thumbnail(loader);
        self.set_tooltip_text(None);
        self.remove_css_class(LEAVING);
    }

    /// Draws nothing and takes no pointer, as a filler does.
    fn set_filler(&self, filler: bool) {
        let imp = self.imp();
        imp.well.set_visible(!filler);
        self.set_can_target(!filler);
        if filler {
            self.add_css_class("hoard-tile-filler");
        } else {
            self.remove_css_class("hoard-tile-filler");
        }
    }

    /// Shows the tile `object` holds now.
    fn fill(&self, object: &TileObject, loader: &Rc<Thumbnails>, sides: &Sides) {
        let imp = self.imp();
        if matches!(
            object.tile(),
            Some(Tile::Item { item }) if imp.dimming.borrow().dims(&item.id)
        ) {
            self.add_css_class(LEAVING);
        } else {
            self.remove_css_class(LEAVING);
        }
        self.describe();
        imp.sensitive.set_visible(self.is_sensitive());
        if object.is_filler() {
            self.clear_thumbnail(loader);
            self.show_folder(None, sides);
            self.show_badge(None);
            self.set_tooltip_text(None);
            return;
        }
        if !matches!(object.tile(), Some(Tile::Child { .. })) {
            self.show_folder(None, sides);
        }
        match object.tile() {
            None | Some(Tile::Waiting) => {
                self.clear_thumbnail(loader);
                self.show_badge(None);
                self.set_tooltip_text(None);
            }
            Some(Tile::Child { child }) => {
                self.clear_thumbnail(loader);
                self.show_folder(Some(&child), sides);
                self.show_badge(None);
                self.set_tooltip_text(Some(&child.name));
            }
            Some(Tile::Item { item }) => {
                self.set_tooltip_text(item.title.as_deref());
                self.show_badge(layout::badge(&item));
                let Some(thumbnails) = item.thumbnail else {
                    self.clear_thumbnail(loader);
                    self.show_icon(Some(layout::kind_icon(item.kind, false)));
                    return;
                };
                let request = match layout::thumbnail_for(sides.full.get(), self.scale_factor()) {
                    ThumbnailSize::Small => thumbnails.small,
                    ThumbnailSize::Large => thumbnails.large,
                };
                if !needs_asking(&imp.held.borrow(), &request.url, loader.generation()) {
                    return;
                }
                self.clear_thumbnail(loader);
                let (url, kind) = (request.url.clone(), item.kind);
                match loader.known(&request) {
                    Some(shown) => self.show(url, shown, kind, loader.generation()),
                    None => {
                        *imp.held.borrow_mut() = Held::Asked(url.clone());
                        let (tile, weak) = (self.downgrade(), Rc::downgrade(loader));
                        let position = u64::from(object.position());
                        let token = loader.want(request, position, move |shown, generation| {
                            let Some(tile) = tile.upgrade() else { return };
                            tile.imp().token.set(None);
                            tile.show(url.clone(), shown, kind, generation);
                            // A failure asked for before the generation began is asked
                            // for again.
                            let stale = weak.upgrade().is_some_and(|loader| {
                                needs_asking(&tile.imp().held.borrow(), &url, loader.generation())
                            });
                            if stale && let Some((object, _)) = &*tile.imp().bound.borrow() {
                                object.refill();
                            }
                        });
                        imp.token.set(Some(token));
                    }
                }
            }
        }
    }

    /// Shows the thumbnail at `url`, or the icon of what is missing, as answered in
    /// `generation`.
    fn show(&self, url: String, shown: Shown, kind: ItemKind, generation: u64) {
        let imp = self.imp();
        match shown {
            Shown::Texture(texture) => {
                imp.picture.set_paintable(Some(&texture));
                self.show_icon(None);
                *imp.held.borrow_mut() = Held::Texture(url);
            }
            Shown::Missing(missing) => {
                imp.picture.set_paintable(None::<&gdk::Paintable>);
                self.show_icon(Some(layout::kind_icon(kind, missing == Missing::Failed)));
                *imp.held.borrow_mut() = Held::Missing(url, generation, missing);
            }
        }
    }

    /// Back to the empty well, the request withdrawn.
    fn clear_thumbnail(&self, loader: &Thumbnails) {
        let imp = self.imp();
        if let Some(token) = imp.token.take() {
            loader.cancel(token);
        }
        *imp.held.borrow_mut() = Held::Nothing;
        imp.picture.set_paintable(None::<&gdk::Paintable>);
        self.show_icon(None);
    }

    /// Shows a folder's icon, name and count in the well, as far as a tile of its size
    /// has room for them, or hides them.
    fn show_folder(&self, child: Option<&GridChild>, sides: &Sides) {
        let imp = self.imp();
        imp.mark.set_visible(child.is_none());
        let Some(child) = child else {
            self.remove_css_class(FOLDER);
            imp.folder.set_visible(false);
            return;
        };
        self.add_css_class(FOLDER);
        imp.folder_icon
            .set_icon_name(Some(layout::folder_icon(child.kind)));
        imp.folder_name.set_label(&child.name);
        let fit = layout::folder_fit(sides.drawn.get(), Sides::text_scale());
        imp.folder_icon.set_pixel_size(fit.icon);
        let count = layout::folder_count(child.item_count).filter(|_| fit.count);
        imp.folder_count
            .set_label(count.as_deref().unwrap_or_default());
        imp.folder_count.set_visible(count.is_some());
        imp.folder.set_visible(true);
    }

    fn show_icon(&self, icon: Option<&str>) {
        let image = &self.imp().icon;
        image.set_icon_name(icon);
        image.set_visible(icon.is_some());
    }

    fn show_badge(&self, badge: Option<Badge>) {
        let imp = self.imp();
        let Some(badge) = badge else {
            imp.badge.set_visible(false);
            return;
        };
        imp.badge_icon.set_icon_name(Some(badge.icon));
        imp.badge_label
            .set_label(badge.text.as_deref().unwrap_or_default());
        imp.badge_label.set_visible(badge.text.is_some());
        imp.badge.set_visible(true);
    }
}

/// What a screen reader says of a tile beside its name: that it is `sensitive`, and
/// while items are being selected whether it is `selected`.
fn description(sensitive: bool, selected: Option<bool>) -> String {
    let selected = selected.map(|selected| {
        if selected {
            strings::tile_selected()
        } else {
            strings::tile_not_selected()
        }
    });
    let sensitive = sensitive.then(strings::sensitive);
    sensitive
        .into_iter()
        .chain(selected)
        .collect::<Vec<_>>()
        .join(", ")
}

/// What selecting is in a grid now, which its tiles share.
#[derive(Default)]
pub struct Selecting {
    /// Whether the person may select the grid's items.
    pub allowed: Cell<bool>,
    /// Whether items are being selected.
    pub on: Cell<bool>,
}

/// What a click on a tile does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Click {
    Open,
    /// Selects the item, or takes it out again.
    Toggle,
    /// Selects from the tile that had the focus to this one.
    Range,
    Nothing,
}

/// What a click with the mouse's `button` and Ctrl or Shift held does on an item's tile
/// or a `folder`'s, while items are being selected (`selecting`) or not, for someone who
/// is `allowed` to select here or not.
fn click(
    button: u32,
    ctrl: bool,
    shift: bool,
    selecting: bool,
    folder: bool,
    allowed: bool,
) -> Click {
    let act = |on_item| if folder { Click::Nothing } else { on_item };
    match button {
        1 | 2 if !allowed => Click::Open,
        1 if shift => act(Click::Range),
        1 if ctrl || selecting => act(Click::Toggle),
        1 => Click::Open,
        2 if selecting => act(Click::Open),
        2 => Click::Open,
        // The secondary button is the menu's.
        _ => Click::Nothing,
    }
}

/// Whether a press that has moved by `x` and `y` is a drag, compared as the view's rubber
/// band does. `gtk_drag_check_threshold` takes whole pixels, so that a band could begin on
/// a tile in the fraction it leaves out.
fn is_drag(x: f64, y: f64, threshold: i32) -> bool {
    let threshold = f64::from(threshold);
    x.abs() > threshold || y.abs() > threshold
}

/// What a grid does at its tiles' presses.
pub struct TileEvents {
    /// The primary or the middle button went down on a tile, before the view has moved
    /// the focus to it.
    pub pressed: Box<dyn Fn()>,
    /// The tile at the core's position was clicked: once, on the release.
    pub clicked: Box<dyn Fn(u64, Click)>,
    /// The tile's menu is asked for, with the secondary button or a long press.
    pub menu: MenuRequest,
}

/// Asks for a tile's menu: the tile, its core position, and where the pointer is in the
/// tile's own coordinates (none when the keyboard asked).
pub type MenuRequest = Box<dyn Fn(&gtk::Widget, u64, Option<(f64, f64)>)>;

/// The class of a tile on its way out, which is dimmed.
const LEAVING: &str = "hoard-tile-leaving";

/// The class of a folder's tile, which is dimmed while items are being selected.
const FOLDER: &str = "hoard-tile-folder";

/// The class of a tile the rubber band takes, before it is released.
const TAKEN: &str = "hoard-tile-taken";

/// The sides of a grid's tiles, shared with the grid, which sets them.
#[derive(Clone)]
pub struct Sides {
    /// The side a tile is drawn at, which chooses what a folder's tile has room for.
    pub drawn: Rc<Cell<i32>>,
    /// The side it has with no details pane beside the grid, which chooses the
    /// thumbnail's size: the pane shrinks the tiles and asks for no other pictures.
    pub full: Rc<Cell<i32>>,
}

impl Sides {
    /// The scale of the text a folder's tile shows.
    fn text_scale() -> f64 {
        gtk::Settings::default().map_or(1.0, |settings| super::view::text_scale(&settings))
    }
}

/// The factory of a grid's tiles. `dimming` says which it dims; `selecting` says what a
/// click does; `events` is what is done at the tiles' presses.
pub fn factory(
    loader: Rc<Thumbnails>,
    sides: Sides,
    dimming: Rc<Dimming>,
    selecting: Rc<Selecting>,
    events: TileEvents,
) -> gtk::SignalListItemFactory {
    let factory = gtk::SignalListItemFactory::new();
    let events = Rc::new(events);
    factory.connect_setup(move |_, item| {
        let item = item.downcast_ref::<gtk::ListItem>().expect("a list item");
        let tile = TileWidget::new();
        *tile.imp().dimming.borrow_mut() = dimming.clone();
        *tile.imp().selecting.borrow_mut() = selecting.clone();
        tile.imp().list_item.set(Some(item));
        item.connect_selected_notify({
            let tile = tile.downgrade();
            move |_| {
                if let Some(tile) = tile.upgrade() {
                    tile.describe();
                }
            }
        });
        // Any button, to take the primary and the middle ones: the secondary is the
        // tile's menu.
        let clicks = gtk::GestureClick::builder().button(0).build();
        clicks.connect_pressed({
            let (selecting, events) = (selecting.clone(), events.clone());
            move |clicks, presses, _, _| {
                if presses == 1 {
                    (events.pressed)();
                } else if selecting.allowed.get() && clicks.current_button() == gdk::BUTTON_PRIMARY
                {
                    // The view would activate the tile at a double-click, which is the
                    // primary button's alone and does nothing more than a click.
                    clicks.set_state(gtk::EventSequenceState::Claimed);
                }
            }
        });
        clicks.connect_released({
            let (tile, selecting, events) = (tile.downgrade(), selecting.clone(), events.clone());
            move |clicks, presses, _, _| {
                if presses != 1 {
                    return;
                }
                let Some(tile) = tile.upgrade() else { return };
                let held = clicks.current_event_state();
                let click = click(
                    clicks.current_button(),
                    held.contains(gdk::ModifierType::CONTROL_MASK),
                    held.contains(gdk::ModifierType::SHIFT_MASK),
                    selecting.on.get(),
                    tile.is_folder(),
                    selecting.allowed.get(),
                );
                if let Some(position) = tile.core_position() {
                    (events.clicked)(position, click);
                }
            }
        });
        tile.add_controller(clicks);
        // A drag begun on a tile is neither its click nor the view's rubber band, which
        // begins off the tiles. A touch is left to scroll.
        let drag = gtk::GestureDrag::new();
        drag.connect_drag_update({
            let (tile, selecting) = (tile.downgrade(), selecting.clone());
            move |drag, x, y| {
                let touch = drag.last_updated_sequence().is_some();
                if !touch
                    && selecting.allowed.get()
                    && (tile.upgrade())
                        .is_some_and(|tile| is_drag(x, y, tile.settings().gtk_dnd_drag_threshold()))
                {
                    drag.set_state(gtk::EventSequenceState::Claimed);
                }
            }
        });
        tile.add_controller(drag);
        // The tile's menu: the secondary button on press, as menus open, and a long
        // press on a touch screen.
        let secondary = gtk::GestureClick::builder().button(3).build();
        secondary.connect_pressed({
            let (tile, events) = (tile.downgrade(), events.clone());
            move |gesture, _, x, y| {
                if let Some(tile) = tile.upgrade()
                    && let Some(position) = tile.core_position()
                {
                    gesture.set_state(gtk::EventSequenceState::Claimed);
                    (events.menu)(tile.upcast_ref(), position, Some((x, y)));
                }
            }
        });
        tile.add_controller(secondary);
        let long = gtk::GestureLongPress::builder().touch_only(true).build();
        long.connect_pressed({
            let (tile, events) = (tile.downgrade(), events.clone());
            move |gesture, x, y| {
                if let Some(tile) = tile.upgrade()
                    && let Some(position) = tile.core_position()
                {
                    gesture.set_state(gtk::EventSequenceState::Claimed);
                    (events.menu)(tile.upcast_ref(), position, Some((x, y)));
                }
            }
        });
        tile.add_controller(long);
        item.set_child(Some(&tile));
    });
    factory.connect_bind({
        let loader = loader.clone();
        move |_, item| {
            let item = item.downcast_ref::<gtk::ListItem>().expect("a list item");
            let (Some(tile), Some(object)) = (
                item.child().and_downcast::<TileWidget>(),
                item.item().and_downcast::<TileObject>(),
            ) else {
                return;
            };
            // A filler is not a stop for the keyboard, nor opened. GTK selects nothing by
            // itself: the page does.
            let real = !object.is_filler();
            item.set_focusable(real);
            item.set_activatable(real);
            item.set_selectable(false);
            tile.bind(&object, &loader, &sides);
        }
    });
    factory.connect_unbind(move |_, item| {
        let item = item.downcast_ref::<gtk::ListItem>().expect("a list item");
        if let Some(tile) = item.child().and_downcast::<TileWidget>() {
            tile.unbind(&loader);
        }
    });
    factory
}

/// The tile `widget` is, or is inside, or holds as its child, with its core's position:
/// the tile the keyboard's focus is on.
pub fn tile_of(widget: &gtk::Widget) -> Option<(gtk::Widget, u64)> {
    let mut at = Some(widget.clone());
    while let Some(widget) = at {
        if let Some(tile) = widget.downcast_ref::<TileWidget>() {
            return tile.core_position().map(|at| (widget.clone(), at));
        }
        if let Some(tile) = widget.first_child().and_downcast::<TileWidget>() {
            return tile
                .core_position()
                .map(|at| (tile.upcast::<gtk::Widget>(), at));
        }
        at = widget.parent();
    }
    None
}

/// The core's position of the tile the keyboard's focus is `widget`'s.
pub fn position_of(widget: &gtk::Widget) -> Option<u64> {
    tile_of(widget).map(|(_, position)| position)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tile_says_that_it_is_sensitive_and_whether_it_is_selected() {
        assert_eq!(description(false, None), "");
        assert_eq!(description(true, None), "Sensitive");
        assert_eq!(description(false, Some(true)), "Selected");
        assert_eq!(description(true, Some(false)), "Sensitive, Not selected");
    }

    /// What a click does with Ctrl and Shift each way, in the order: neither, Ctrl,
    /// Shift, both.
    fn clicks(button: u32, selecting: bool, folder: bool, allowed: bool) -> [Click; 4] {
        [(false, false), (true, false), (false, true), (true, true)]
            .map(|(ctrl, shift)| click(button, ctrl, shift, selecting, folder, allowed))
    }

    #[test]
    fn a_click_on_an_item_opens_or_selects() {
        use Click::{Open, Range, Toggle};
        assert_eq!(clicks(1, false, false, true), [Open, Toggle, Range, Range]);
        assert_eq!(clicks(1, true, false, true), [Toggle, Toggle, Range, Range]);
        // The middle button opens, whatever is held.
        assert_eq!(clicks(2, false, false, true), [Open; 4]);
        assert_eq!(clicks(2, true, false, true), [Open; 4]);
    }

    #[test]
    fn a_click_on_a_folder_opens_it_or_does_nothing() {
        use Click::{Nothing, Open};
        assert_eq!(
            clicks(1, false, true, true),
            [Open, Nothing, Nothing, Nothing]
        );
        assert_eq!(clicks(1, true, true, true), [Nothing; 4]);
        assert_eq!(clicks(2, false, true, true), [Open; 4]);
        assert_eq!(clicks(2, true, true, true), [Nothing; 4]);
    }

    #[test]
    fn every_click_opens_for_someone_who_may_not_select() {
        for button in [1, 2] {
            for selecting in [false, true] {
                for folder in [false, true] {
                    assert_eq!(clicks(button, selecting, folder, false), [Click::Open; 4]);
                }
            }
        }
    }

    #[test]
    fn a_drag_begins_past_the_threshold_in_fractions_of_a_pixel() {
        for (offset, drag) in [(0.0, false), (8.0, false), (8.4, true), (9.0, true)] {
            for offset in [offset, -offset] {
                assert_eq!(is_drag(offset, 0.0, 8), drag, "{offset} across");
                assert_eq!(is_drag(0.0, offset, 8), drag, "{offset} down");
            }
        }
        // Each axis by itself, not the distance.
        assert!(!is_drag(8.0, 8.0, 8));
    }

    #[test]
    fn the_other_buttons_do_nothing() {
        for button in [0, 3, 8] {
            for allowed in [false, true] {
                assert_eq!(clicks(button, false, false, allowed), [Click::Nothing; 4]);
            }
        }
    }
}
