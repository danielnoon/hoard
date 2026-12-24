//! The widget that draws a picture at its zoom and pans it
//! (docs/design/gnome-screens.md, The viewer).
//!
//! Until the file is decoded it draws the grid's thumbnail, fitted and not zoomable.
//! Once it has the picture it draws that at [`Zoom`]'s scale and offset, which a
//! pinch, Ctrl and the wheel and a drag change.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use gtk::prelude::*;
use gtk::subclass::prelude::*;
use gtk::{gdk, glib, graphene, gsk};

use super::wheel::{ScrollWheel, WheelAction, wheel_action};
use super::zoom::{Zoom, scroll_factor};

/// How far a notch of a mouse wheel pans a zoomed picture, in logical pixels.
const WHEEL_PAN: f64 = 60.0;

mod imp {
    use super::*;

    #[derive(Default)]
    pub struct Picture {
        /// The grid's thumbnail, drawn fitted while there is no picture.
        pub thumbnail: RefCell<Option<gdk::Texture>>,
        pub texture: RefCell<Option<gdk::Texture>>,
        pub zoom: RefCell<Option<Zoom>>,
        /// The pointer's last position over the picture, for zooms that have none of
        /// their own.
        pub pointer: Cell<Option<(f64, f64)>>,
        pub pinch: RefCell<Option<gtk::GestureZoom>>,
        pub scale_handler: RefCell<Option<(gdk::Surface, glib::SignalHandlerId)>>,
        /// Whether there was a pinch since [`super::Picture::forget_pinch`].
        pub pinched: Cell<bool>,
        /// The zoom a pinch began with.
        pub pinch_from: RefCell<Option<Zoom>>,
        /// What the last press has come to.
        pub(super) drag: Cell<Drag>,
        pub changed: RefCell<Option<Rc<dyn Fn()>>>,
        /// What the plain wheel does, shared with the application's setting.
        pub scroll_wheel: RefCell<Rc<Cell<ScrollWheel>>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for Picture {
        const NAME: &'static str = "HoardPicture";
        type Type = super::Picture;
        type ParentType = gtk::Widget;
    }

    impl ObjectImpl for Picture {
        fn constructed(&self) {
            self.parent_constructed();
            self.obj().install_controllers();
        }
    }

    impl WidgetImpl for Picture {
        fn realize(&self) {
            self.parent_realize();
            let picture = self.obj();
            if let Some(surface) = picture.native().and_then(|native| native.surface()) {
                let weak = picture.downgrade();
                let handler = surface.connect_scale_notify(move |_| {
                    if let Some(picture) = weak.upgrade() {
                        picture.device_changed();
                    }
                });
                *self.scale_handler.borrow_mut() = Some((surface, handler));
            }
        }

        fn unrealize(&self) {
            if let Some((surface, handler)) = self.scale_handler.take() {
                surface.disconnect(handler);
            }
            self.parent_unrealize();
        }

        fn size_allocate(&self, width: i32, height: i32, baseline: i32) {
            self.parent_size_allocate(width, height, baseline);
            let before = self.zoom.borrow().clone();
            let device = self.obj().device_scale();
            if let Some(zoom) = &mut *self.zoom.borrow_mut() {
                zoom.set_device(device);
                zoom.resize((f64::from(width), f64::from(height)));
            }
            if *self.zoom.borrow() != before {
                self.obj().changed();
            }
        }

        fn snapshot(&self, snapshot: &gtk::Snapshot) {
            let widget = self.obj();
            let (width, height) = (f64::from(widget.width()), f64::from(widget.height()));
            let clip = graphene::Rect::new(0.0, 0.0, width as f32, height as f32);
            if let (Some(texture), Some(zoom)) = (&*self.texture.borrow(), &*self.zoom.borrow()) {
                let ((x, y), (w, h)) = zoom.placed();
                let filter = if zoom.scale() < zoom.full_scale() {
                    gsk::ScalingFilter::Trilinear
                } else {
                    gsk::ScalingFilter::Linear
                };
                snapshot.push_clip(&clip);
                snapshot.append_scaled_texture(
                    texture,
                    filter,
                    &graphene::Rect::new(x as f32, y as f32, w as f32, h as f32),
                );
                snapshot.pop();
            } else if let Some(texture) = &*self.thumbnail.borrow() {
                let (tw, th) = (f64::from(texture.width()), f64::from(texture.height()));
                if tw <= 0.0 || th <= 0.0 {
                    return;
                }
                let scale = (width / tw).min(height / th);
                let (w, h) = (tw * scale, th * scale);
                snapshot.append_scaled_texture(
                    texture,
                    gsk::ScalingFilter::Linear,
                    &graphene::Rect::new(
                        ((width - w) / 2.0) as f32,
                        ((height - h) / 2.0) as f32,
                        w as f32,
                        h as f32,
                    ),
                );
            }
        }
    }
}

/// What the press on the picture has come to.
#[derive(Clone, Copy, Default)]
struct Drag {
    /// Where the drag was when last panned, from where it began.
    last: (f64, f64),
    /// Whether it has passed GTK's drag threshold, which makes the press a drag.
    past: bool,
}

impl Drag {
    /// The pointer is at `offset` from the press, `passes` being whether that is past the
    /// threshold. How far to pan, or none while the press is not a drag.
    fn to(&mut self, offset: (f64, f64), passes: bool) -> Option<(f64, f64)> {
        if !self.past {
            if !passes {
                return None;
            }
            // Panned from here on, so that the picture does not jump.
            (self.past, self.last) = (true, offset);
        }
        let (x, y) = std::mem::replace(&mut self.last, offset);
        Some((offset.0 - x, offset.1 - y))
    }
}

/// Puts `frame` where the picture is, leaving its zoom alone. Without a picture there is
/// nothing it could be a frame of.
fn next_frame<T>(picture: &mut Option<T>, zoom: &Option<Zoom>, frame: T) -> bool {
    if zoom.is_none() {
        return false;
    }
    *picture = Some(frame);
    true
}

glib::wrapper! {
    /// A picture in the viewer.
    pub struct Picture(ObjectSubclass<imp::Picture>) @extends gtk::Widget, @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl Picture {
    pub fn new() -> Picture {
        glib::Object::builder().build()
    }

    /// The screen's scale at the surface, which may be fractional; the widget's whole
    /// number until there is a surface.
    fn device_scale(&self) -> f64 {
        self.native()
            .and_then(|native| native.surface())
            .map_or_else(|| f64::from(self.scale_factor()), |surface| surface.scale())
    }

    /// The surface's scale changed: another monitor.
    fn device_changed(&self) {
        self.with_zoom(|zoom, _| zoom.set_device(self.device_scale()));
    }

    /// Called whenever the zoom changes: the level, the pan, and the room.
    pub fn connect_zoom_changed(&self, f: impl Fn() + 'static) {
        *self.imp().changed.borrow_mut() = Some(Rc::new(f));
    }

    fn changed(&self) {
        self.queue_draw();
        let changed = self.imp().changed.borrow().clone();
        if let Some(changed) = changed {
            changed();
        }
    }

    /// Reads what the plain wheel does from `mode`, at each scroll.
    pub fn set_scroll_wheel(&self, mode: Rc<Cell<ScrollWheel>>) {
        *self.imp().scroll_wheel.borrow_mut() = mode;
    }

    /// Shows `texture` fitted until the picture arrives; none shows nothing.
    pub fn set_thumbnail(&self, texture: Option<gdk::Texture>) {
        *self.imp().thumbnail.borrow_mut() = texture;
        self.queue_draw();
    }

    /// Shows the picture, fitted.
    pub fn set_picture(&self, texture: gdk::Texture) {
        let imp = self.imp();
        let room = (f64::from(self.width()), f64::from(self.height()));
        let device = self.device_scale();
        let size = (
            texture.width().max(1) as u32,
            texture.height().max(1) as u32,
        );
        *imp.zoom.borrow_mut() = Some(Zoom::new(size, room, device));
        *imp.texture.borrow_mut() = Some(texture);
        self.changed();
    }

    /// Shows `texture` as the next frame of the picture, at the zoom and pan of the one
    /// before; a frame of another size is drawn in that one's place.
    pub fn set_frame(&self, texture: gdk::Texture) {
        let imp = self.imp();
        if next_frame(&mut imp.texture.borrow_mut(), &imp.zoom.borrow(), texture) {
            self.queue_draw();
        }
    }

    /// Forgets the pinches so far.
    pub fn forget_pinch(&self) {
        self.imp().pinched.set(false);
    }

    /// Whether there was a pinch since the last [`forget_pinch`](Self::forget_pinch).
    pub fn pinched(&self) -> bool {
        self.imp().pinched.get()
    }

    /// Whether the last press on the picture became a drag, wherever it has got to since.
    pub fn dragged(&self) -> bool {
        self.imp().drag.get().past
    }

    /// Shows nothing: the item is another one.
    pub fn clear(&self) {
        let imp = self.imp();
        *imp.thumbnail.borrow_mut() = None;
        *imp.texture.borrow_mut() = None;
        *imp.zoom.borrow_mut() = None;
        self.changed();
    }

    /// The zoom, while there is a picture.
    pub fn zoom(&self) -> Option<Zoom> {
        self.imp().zoom.borrow().clone()
    }

    /// Changes the zoom with `f`, about the pointer for those that need a point.
    fn with_zoom(&self, f: impl FnOnce(&mut Zoom, (f64, f64))) {
        let imp = self.imp();
        let pointer = imp.pointer.get().unwrap_or((
            f64::from(self.width()) / 2.0,
            f64::from(self.height()) / 2.0,
        ));
        let changed = {
            let mut zoom = imp.zoom.borrow_mut();
            let Some(zoom) = &mut *zoom else { return };
            let before = zoom.clone();
            f(zoom, pointer);
            *zoom != before
        };
        if changed {
            self.changed();
        }
    }

    pub fn zoom_in(&self) {
        self.with_zoom(|zoom, _| zoom.zoom_in(None));
    }

    pub fn zoom_out(&self) {
        self.with_zoom(|zoom, _| zoom.zoom_out(None));
    }

    pub fn fit(&self) {
        self.with_zoom(|zoom, _| zoom.fit());
    }

    /// Shows the picture's pixels one for one about the pointer.
    pub fn full_size(&self) {
        self.with_zoom(|zoom, pointer| zoom.set_full_size(pointer));
    }

    /// Where `controller`'s current event was, in this widget's coordinates.
    fn event_position(&self, controller: &impl IsA<gtk::EventController>) -> Option<(f64, f64)> {
        let (x, y) = controller.current_event()?.position()?;
        let native = self.native()?;
        let (offset_x, offset_y) = native.surface_transform();
        let point = native.compute_point(
            self,
            &graphene::Point::new((x - offset_x) as f32, (y - offset_y) as f32),
        )?;
        Some((f64::from(point.x()), f64::from(point.y())))
    }

    fn install_controllers(&self) {
        self.set_overflow(gtk::Overflow::Hidden);

        let motion = gtk::EventControllerMotion::new();
        motion.connect_motion({
            let picture = self.downgrade();
            move |_, x, y| {
                if let Some(picture) = picture.upgrade() {
                    picture.imp().pointer.set(Some((x, y)));
                }
            }
        });
        self.add_controller(motion);

        // Ctrl and the wheel zoom at the pointer, and so does the wheel alone when
        // Preferences says Zoom; a wheel or a two-finger scroll pans a picture zoomed
        // in. What is left, a fitted picture's scroll, goes on to the viewer, which
        // steps to the previous or next item in the other mode.
        let scroll = gtk::EventControllerScroll::new(gtk::EventControllerScrollFlags::BOTH_AXES);
        scroll.connect_scroll({
            let picture = self.downgrade();
            move |scroll, dx, dy| {
                let Some(picture) = picture.upgrade() else {
                    return glib::Propagation::Proceed;
                };
                if picture.zoom().is_none() {
                    return glib::Propagation::Proceed;
                }
                let wheel = scroll.unit() == gdk::ScrollUnit::Wheel;
                let mode = picture.imp().scroll_wheel.borrow().get();
                let ctrl = scroll
                    .current_event_state()
                    .contains(gdk::ModifierType::CONTROL_MASK);
                let fits = picture.zoom().is_some_and(|zoom| zoom.fits());
                match wheel_action(mode, ctrl, wheel, dy != 0.0, fits) {
                    WheelAction::Zoom => {
                        // About where the scroll happened; the pointer's last motion,
                        // or the centre, when the event does not say.
                        let at = picture.event_position(scroll);
                        picture.with_zoom(|zoom, pointer| {
                            zoom.zoom_by(scroll_factor(dy, wheel), at.unwrap_or(pointer));
                        });
                        return glib::Propagation::Stop;
                    }
                    WheelAction::Pass => return glib::Propagation::Proceed,
                    WheelAction::Pan => {}
                }
                let step = if wheel { WHEEL_PAN } else { 1.0 };
                picture.with_zoom(|zoom, _| zoom.pan_by(-dx * step, -dy * step));
                glib::Propagation::Stop
            }
        });
        self.add_controller(scroll);

        // A pinch zooms at its centre.
        let pinch = gtk::GestureZoom::new();
        pinch.connect_begin({
            let picture = self.downgrade();
            move |_, _| {
                if let Some(picture) = picture.upgrade() {
                    picture.imp().pinched.set(true);
                    *picture.imp().pinch_from.borrow_mut() = picture.zoom();
                }
            }
        });
        pinch.connect_scale_changed({
            let picture = self.downgrade();
            move |pinch, scale| {
                let Some(picture) = picture.upgrade() else {
                    return;
                };
                let from = picture.imp().pinch_from.borrow().clone();
                let (Some(from), Some(centre)) = (from, pinch.bounding_box_center()) else {
                    return;
                };
                picture.with_zoom(|zoom, _| {
                    *zoom = from;
                    zoom.zoom_by(scale, centre);
                });
            }
        });
        *self.imp().pinch.borrow_mut() = Some(pinch.clone());
        self.add_controller(pinch);

        // A drag pans a picture zoomed in.
        let drag = gtk::GestureDrag::new();
        drag.connect_drag_begin({
            let picture = self.downgrade();
            move |_, _, _| {
                if let Some(picture) = picture.upgrade() {
                    picture.imp().drag.set(Drag::default());
                }
            }
        });
        drag.connect_drag_update({
            let picture = self.downgrade();
            move |drag, x, y| {
                let Some(picture) = picture.upgrade() else {
                    return;
                };
                let passes = picture.drag_check_threshold(0, 0, x as i32, y as i32);
                let mut state = picture.imp().drag.get();
                let pan = state.to((x, y), passes);
                picture.imp().drag.set(state);
                let Some((dx, dy)) = pan else {
                    return;
                };
                // Two fingers are a pinch, not a drag.
                let pinching = picture
                    .imp()
                    .pinch
                    .borrow()
                    .as_ref()
                    .is_some_and(|pinch| pinch.sequences().len() > 1);
                if !pinching && picture.zoom().is_some_and(|zoom| !zoom.fits()) {
                    drag.set_state(gtk::EventSequenceState::Claimed);
                    picture.with_zoom(|zoom, _| zoom.pan_by(dx, dy));
                }
            }
        });
        self.add_controller(drag);
    }
}

impl Default for Picture {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_press_is_a_drag_once_past_the_threshold_and_stays_one() {
        let mut drag = Drag::default();
        // A click that moves a pixel: nothing to claim or pan.
        assert_eq!(drag.to((1.0, 0.0), false), None);
        assert!(!drag.past);
        // Past the threshold the picture starts from where the pointer is.
        assert_eq!(drag.to((12.0, 0.0), true), Some((0.0, 0.0)));
        assert_eq!(drag.to((20.0, 5.0), true), Some((8.0, 5.0)));
        // Back where it began, it is still a drag.
        assert_eq!(drag.to((0.0, 0.0), false), Some((-20.0, -5.0)));
        assert!(drag.past);
    }

    #[test]
    fn a_frame_keeps_the_zoom_and_the_position() {
        let mut zoom = Zoom::new((4000, 3000), (800.0, 600.0), 1.0);
        zoom.zoom_by(3.0, (100.0, 100.0));
        zoom.pan_by(-40.0, -20.0);
        let (mut picture, zoom) = (Some(1), Some(zoom));
        let before = zoom.clone();
        assert!(next_frame(&mut picture, &zoom, 2));
        assert_eq!((picture, zoom), (Some(2), before));
        // A frame that arrives when nothing is shown is not shown.
        let mut picture = None;
        assert!(!next_frame(&mut picture, &None, 2));
        assert_eq!(picture, None);
    }
}
