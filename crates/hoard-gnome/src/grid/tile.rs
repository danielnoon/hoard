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
use crate::item_states::Leaving;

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
        /// The items on their way out, which are dimmed.
        pub leaving: RefCell<Rc<RefCell<Leaving>>>,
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

    /// Follows `object` and shows its tile.
    fn bind(&self, object: &TileObject, loader: &Rc<Thumbnails>, side: &Rc<Cell<i32>>) {
        let handler = object.connect_changed({
            let (tile, loader, side) = (self.downgrade(), loader.clone(), side.clone());
            move |object| {
                if let Some(tile) = tile.upgrade() {
                    tile.fill(object, &loader, side.get());
                }
            }
        });
        *self.imp().bound.borrow_mut() = Some((object.clone(), handler));
        self.set_filler(object.is_filler());
        self.fill(object, loader, side.get());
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
    fn fill(&self, object: &TileObject, loader: &Rc<Thumbnails>, side: i32) {
        let imp = self.imp();
        if matches!(
            object.tile(),
            Some(Tile::Item { item }) if imp.leaving.borrow().borrow().contains(&item.id)
        ) {
            self.add_css_class(LEAVING);
        } else {
            self.remove_css_class(LEAVING);
        }
        if object.is_filler() {
            self.clear_thumbnail(loader);
            self.show_folder(None);
            self.show_badge(None);
            self.set_tooltip_text(None);
            return;
        }
        if !matches!(object.tile(), Some(Tile::Child { .. })) {
            self.show_folder(None);
        }
        match object.tile() {
            None | Some(Tile::Waiting) => {
                self.clear_thumbnail(loader);
                self.show_badge(None);
                self.set_tooltip_text(None);
            }
            Some(Tile::Child { child }) => {
                self.clear_thumbnail(loader);
                self.show_folder(Some(&child));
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
                let request = match layout::thumbnail_for(side, self.scale_factor()) {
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

    /// Shows a folder's icon, name and count in the well, or hides them.
    fn show_folder(&self, child: Option<&GridChild>) {
        let imp = self.imp();
        let Some(child) = child else {
            imp.folder.set_visible(false);
            return;
        };
        imp.folder_icon
            .set_icon_name(Some(layout::folder_icon(child.kind)));
        imp.folder_name.set_label(&child.name);
        let count = layout::folder_count(child.item_count);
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

/// Whether a click with this mouse `button` opens a tile: the primary and the middle
/// buttons do.
fn opens(button: u32) -> bool {
    matches!(button, 1 | 2)
}

/// Asks for a tile's menu: the tile, its core position, and where the pointer is in the
/// tile's own coordinates (none when the keyboard asked).
pub type MenuRequest = Rc<dyn Fn(&gtk::Widget, u64, Option<(f64, f64)>)>;

/// The class of a tile on its way out, which is dimmed.
const LEAVING: &str = "hoard-tile-leaving";

/// The factory of a grid's tiles. `leaving` are the items it dims; `side` is a tile's side as the grid lays it out, which
/// chooses the thumbnail's size; `open` is called with the core's position of a tile
/// that is clicked, once on its release; `menu` with that of a tile whose menu is asked
/// for with the secondary button or a long press.
pub fn factory(
    loader: Rc<Thumbnails>,
    side: Rc<Cell<i32>>,
    leaving: Rc<RefCell<Leaving>>,
    open: Rc<dyn Fn(u64)>,
    menu: MenuRequest,
) -> gtk::SignalListItemFactory {
    let factory = gtk::SignalListItemFactory::new();
    factory.connect_setup(move |_, item| {
        let item = item.downcast_ref::<gtk::ListItem>().expect("a list item");
        let tile = TileWidget::new();
        *tile.imp().leaving.borrow_mut() = leaving.clone();
        // Any button, to take the primary and the middle ones: the secondary is the
        // tile's menu.
        let click = gtk::GestureClick::builder().button(0).build();
        click.connect_released({
            let (tile, open) = (tile.downgrade(), open.clone());
            move |click, presses, _, _| {
                if presses != 1 || !opens(click.current_button()) {
                    return;
                }
                if let Some(position) = tile.upgrade().and_then(|tile| tile.core_position()) {
                    open(position);
                }
            }
        });
        tile.add_controller(click);
        // The tile's menu: the secondary button on press, as menus open, and a long
        // press on a touch screen.
        let secondary = gtk::GestureClick::builder().button(3).build();
        secondary.connect_pressed({
            let (tile, menu) = (tile.downgrade(), menu.clone());
            move |gesture, _, x, y| {
                if let Some(tile) = tile.upgrade()
                    && let Some(position) = tile.core_position()
                {
                    gesture.set_state(gtk::EventSequenceState::Claimed);
                    menu(tile.upcast_ref(), position, Some((x, y)));
                }
            }
        });
        tile.add_controller(secondary);
        let long = gtk::GestureLongPress::builder().touch_only(true).build();
        long.connect_pressed({
            let (tile, menu) = (tile.downgrade(), menu.clone());
            move |gesture, x, y| {
                if let Some(tile) = tile.upgrade()
                    && let Some(position) = tile.core_position()
                {
                    gesture.set_state(gtk::EventSequenceState::Claimed);
                    menu(tile.upcast_ref(), position, Some((x, y)));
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
            // A filler is not a stop for the keyboard, nor chosen or opened.
            let real = !object.is_filler();
            item.set_focusable(real);
            item.set_activatable(real);
            item.set_selectable(real);
            tile.bind(&object, &loader, &side);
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
    fn the_primary_and_middle_buttons_open_a_tile() {
        assert!(opens(1));
        assert!(opens(2));
        // The secondary button is the menu's.
        assert!(!opens(3));
        assert!(!opens(0));
    }
}
