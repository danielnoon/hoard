//! A picture's zoom and pan in its room, with no GTK
//! (docs/design/gnome-screens.md, The viewer).
//!
//! Sizes are in logical pixels except the picture's own, which are its pixels. The
//! scale is logical pixels per picture pixel, so a scale of `1 / device` shows the
//! picture's pixels one for one on the screen, which the label calls 100 %. The pan is
//! where the picture's centre is, from the room's centre.

use gtk::gdk;

/// The most the picture is shown at: 2,000 % of its own pixels.
pub const MAX_PERCENT: f64 = 2000.0;

/// What Zoom In and Zoom Out multiply the scale by.
pub const STEP: f64 = 1.25;

/// What one notch of a mouse wheel with Ctrl multiplies the scale by.
const WHEEL_ZOOM: f64 = 1.15;

/// How many units of a smooth (touchpad) scroll make as much of a zoom as one notch of
/// a wheel: such a scroll sends many small steps.
const SURFACE_UNITS_PER_NOTCH: f64 = 10.0;

/// What a scroll of `dy` multiplies the scale by (Ctrl held): a notch of a wheel is
/// `dy` 1, a smooth scroll has `dy` in many small units. Scrolling up (negative) zooms
/// in.
pub fn scroll_factor(dy: f64, wheel: bool) -> f64 {
    let notches = if wheel {
        dy
    } else {
        dy / SURFACE_UNITS_PER_NOTCH
    };
    WHEEL_ZOOM.powf(-notches)
}

/// What Ctrl with a digit asks of the zoom.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LevelKey {
    /// Best Fit, on 0.
    Fit,
    /// Full Size, on 1.
    Full,
}

/// What the key being pressed gives with Shift, in the layout `group`: of `keys`, every
/// (group, level, keyval) of its keycode.
pub fn with_shift(
    keys: impl IntoIterator<Item = (i32, i32, gdk::Key)>,
    group: u32,
) -> Vec<gdk::Key> {
    keys.into_iter()
        // Level 1 is Shift's; AltGr's and a fifth level may hold digits too.
        .filter(|&(of, level, _)| u32::try_from(of) == Ok(group) && level == 1)
        .map(|(_, _, key)| key)
        .collect()
}

/// The level a key pressed with Ctrl asks for: the digit it gives, on the main row or
/// the keypad. Where a layout wants Shift for the digit (AZERTY), the key without Shift
/// counts too: `others` are what the same key gives with Shift ([`with_shift`]).
pub fn level_key(key: gdk::Key, shift: bool, others: &[gdk::Key]) -> Option<LevelKey> {
    match key {
        gdk::Key::_0 | gdk::Key::KP_0 => Some(LevelKey::Fit),
        gdk::Key::_1 | gdk::Key::KP_1 => Some(LevelKey::Full),
        _ if shift => None,
        _ => others.iter().find_map(|&other| match other {
            gdk::Key::_0 => Some(LevelKey::Fit),
            gdk::Key::_1 => Some(LevelKey::Full),
            _ => None,
        }),
    }
}

/// A picture in a room.
#[derive(Debug, Clone, PartialEq)]
pub struct Zoom {
    /// The picture's own size.
    picture: (f64, f64),
    /// The room's size in logical pixels.
    room: (f64, f64),
    /// Device pixels per logical pixel.
    device: f64,
    /// The scale chosen; `None` while the picture is fitted.
    level: Option<f64>,
    pan: (f64, f64),
}

impl Zoom {
    /// A fitted `picture` (width, height in its pixels) in a `room` on a screen of
    /// `device` pixels per logical pixel.
    pub fn new(picture: (u32, u32), room: (f64, f64), device: f64) -> Zoom {
        Zoom {
            picture: (f64::from(picture.0.max(1)), f64::from(picture.1.max(1))),
            room: (room.0.max(1.0), room.1.max(1.0)),
            device: device.max(0.1),
            level: None,
            pan: (0.0, 0.0),
        }
    }

    /// The screen's scale changed (another monitor): the level is kept, between the new
    /// limits.
    pub fn set_device(&mut self, device: f64) {
        let device = device.max(0.1);
        if (device - self.device).abs() < 1e-9 {
            return;
        }
        self.device = device;
        if let Some(level) = self.level {
            self.set_scale(level, self.centre());
        }
    }

    /// The scale that fills the room with the whole picture, a small one enlarged
    /// (owner, 2026-12-13).
    pub fn fit_scale(&self) -> f64 {
        (self.room.0 / self.picture.0).min(self.room.1 / self.picture.1)
    }

    /// The scale that shows the picture's pixels one for one.
    pub fn full_scale(&self) -> f64 {
        1.0 / self.device
    }

    fn max_scale(&self) -> f64 {
        (MAX_PERCENT / 100.0 / self.device).max(self.fit_scale())
    }

    /// The scale now.
    pub fn scale(&self) -> f64 {
        self.level.unwrap_or_else(|| self.fit_scale())
    }

    /// Whether the picture is fitted, which is when the back gesture is not withheld.
    pub fn fits(&self) -> bool {
        self.level.is_none()
    }

    /// The label of the Best Fit button: the scale in percent of the picture's pixels.
    pub fn percent(&self) -> u32 {
        (self.scale() * self.device * 100.0).round() as u32
    }

    /// Whether Zoom In has anywhere to go.
    pub fn can_zoom_in(&self) -> bool {
        self.scale() < self.max_scale()
    }

    /// Whether Zoom Out has anywhere to go.
    pub fn can_zoom_out(&self) -> bool {
        !self.fits()
    }

    /// The picture's top-left corner and its size on screen, in the room's coordinates.
    pub fn placed(&self) -> ((f64, f64), (f64, f64)) {
        let scale = self.scale();
        let size = (self.picture.0 * scale, self.picture.1 * scale);
        (
            (
                (self.room.0 - size.0) / 2.0 + self.pan.0,
                (self.room.1 - size.1) / 2.0 + self.pan.1,
            ),
            size,
        )
    }

    /// The room changed size. The point at its centre stays there; a picture that now
    /// fits is fitted.
    pub fn resize(&mut self, room: (f64, f64)) {
        self.room = (room.0.max(1.0), room.1.max(1.0));
        if let Some(level) = self.level {
            self.set_scale(level, (self.room.0 / 2.0, self.room.1 / 2.0));
        }
    }

    /// Zooms by `factor` about `about`, a point of the room, which stays under itself.
    pub fn zoom_by(&mut self, factor: f64, about: (f64, f64)) {
        self.set_scale(self.scale() * factor, about);
    }

    /// Zoom In: one step about the room's centre, or `about`.
    pub fn zoom_in(&mut self, about: Option<(f64, f64)>) {
        self.zoom_by(STEP, about.unwrap_or_else(|| self.centre()));
    }

    /// Zoom Out: one step; the step that would pass fit stops at fit.
    pub fn zoom_out(&mut self, about: Option<(f64, f64)>) {
        self.zoom_by(1.0 / STEP, about.unwrap_or_else(|| self.centre()));
    }

    /// Fits the picture to the room again.
    pub fn fit(&mut self) {
        self.level = None;
        self.pan = (0.0, 0.0);
    }

    /// Shows the picture's pixels one for one about `about`, which for a picture that
    /// fills the room at more than that is smaller than fit.
    pub fn set_full_size(&mut self, about: (f64, f64)) {
        let full = self.full_scale();
        self.set_scale_from(full, about, full.min(self.fit_scale()));
    }

    /// Moves the picture by `(dx, dy)`, kept inside its edges.
    pub fn pan_by(&mut self, dx: f64, dy: f64) {
        if self.fits() {
            return;
        }
        self.pan = (self.pan.0 + dx, self.pan.1 + dy);
        self.clamp_pan();
    }

    fn centre(&self) -> (f64, f64) {
        (self.room.0 / 2.0, self.room.1 / 2.0)
    }

    /// Takes `wanted` as the scale, between fit and the most, keeping the room's point
    /// `about` over the same point of the picture.
    fn set_scale(&mut self, wanted: f64, about: (f64, f64)) {
        let fit = self.fit_scale();
        self.set_scale_from(wanted, about, fit);
    }

    /// As `set_scale`, with `floor` the least it may be: below fit only for full size.
    fn set_scale_from(&mut self, wanted: f64, about: (f64, f64), floor: f64) {
        let (old, fit) = (self.scale(), self.fit_scale());
        let new = wanted.clamp(floor, self.max_scale());
        if (new - fit).abs() <= fit * 1e-9 {
            self.fit();
            return;
        }
        let centre = self.centre();
        let (cx, cy) = (about.0 - centre.0, about.1 - centre.1);
        let ratio = new / old;
        self.pan = (
            cx - (cx - self.pan.0) * ratio,
            cy - (cy - self.pan.1) * ratio,
        );
        self.level = Some(new);
        self.clamp_pan();
    }

    /// Keeps the picture inside an edge it covers, and centred on an axis it does not
    /// fill.
    fn clamp_pan(&mut self) {
        let scale = self.scale();
        let limit = |picture: f64, room: f64| ((picture * scale - room) / 2.0).max(0.0);
        let (x, y) = (
            limit(self.picture.0, self.room.0),
            limit(self.picture.1, self.room.1),
        );
        self.pan = (self.pan.0.clamp(-x, x), self.pan.1.clamp(-y, y));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_digit_that_wants_shift_is_had_without_it() {
        // AZERTY: the main row's 0 and 1 keys give a letter and a sign, the digit with
        // Shift.
        let zero = [gdk::Key::agrave, gdk::Key::_0, gdk::Key::at];
        let one = [gdk::Key::ampersand, gdk::Key::_1];
        for (key, others, level) in [
            (gdk::Key::agrave, &zero[..], LevelKey::Fit),
            (gdk::Key::ampersand, &one[..], LevelKey::Full),
        ] {
            assert_eq!(level_key(key, false, others), Some(level));
        }
        for (key, level) in [
            (gdk::Key::_0, LevelKey::Fit),
            (gdk::Key::_1, LevelKey::Full),
        ] {
            assert_eq!(level_key(key, true, &zero), Some(level));
        }
    }

    #[test]
    fn only_the_shift_level_of_the_same_layout_counts_as_another_level() {
        // AZERTY's 0 key, in the second layout of two.
        let azerty = [
            (0, 0, gdk::Key::_0),
            (0, 1, gdk::Key::parenright),
            (1, 0, gdk::Key::agrave),
            (1, 1, gdk::Key::_0),
            (1, 2, gdk::Key::at),
        ];
        let others = with_shift(azerty, 1);
        assert_eq!(
            level_key(gdk::Key::agrave, false, &others),
            Some(LevelKey::Fit)
        );
        // Variants with a digit on a letter key's third or fifth level (`lt`, `us`),
        // or in another layout.
        let variant = [
            (0, 0, gdk::Key::q),
            (0, 1, gdk::Key::Q),
            (0, 2, gdk::Key::_1),
            (0, 4, gdk::Key::_0),
            (1, 1, gdk::Key::_1),
        ];
        let others = with_shift(variant, 0);
        assert_eq!(level_key(gdk::Key::q, false, &others), None);
    }

    #[test]
    fn a_digit_is_the_key_itself_on_qwerty_and_on_the_keypad() {
        for (key, level) in [
            (gdk::Key::_0, LevelKey::Fit),
            (gdk::Key::KP_0, LevelKey::Fit),
            (gdk::Key::_1, LevelKey::Full),
            (gdk::Key::KP_1, LevelKey::Full),
        ] {
            assert_eq!(level_key(key, false, &[key]), Some(level));
        }
        // Ctrl+Shift with the 1 key stays unused.
        let one = [gdk::Key::_1, gdk::Key::exclam];
        assert_eq!(level_key(gdk::Key::exclam, true, &one), None);
        assert_eq!(level_key(gdk::Key::a, false, &[gdk::Key::A]), None);
    }

    fn close(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-6
    }

    /// A 4000 × 3000 picture in an 800 × 600 room on a screen of scale 1.
    fn big() -> Zoom {
        Zoom::new((4000, 3000), (800.0, 600.0), 1.0)
    }

    #[test]
    fn a_new_picture_is_fitted_and_says_so() {
        let zoom = big();
        assert!(zoom.fits());
        assert!(close(zoom.fit_scale(), 0.2));
        assert_eq!(zoom.percent(), 20);
        assert!(!zoom.can_zoom_out());
    }

    #[test]
    fn fit_follows_the_tighter_side() {
        let zoom = Zoom::new((1000, 4000), (800.0, 600.0), 1.0);
        assert!(close(zoom.fit_scale(), 0.15));
    }

    #[test]
    fn a_small_picture_is_enlarged_to_fill_the_room() {
        let zoom = Zoom::new((100, 50), (800.0, 600.0), 1.0);
        assert!(close(zoom.fit_scale(), 8.0));
        assert_eq!(zoom.percent(), 800);
        assert!(zoom.fits());
    }

    #[test]
    fn a_fit_above_the_limit_is_the_limit() {
        let mut zoom = Zoom::new((10, 10), (800.0, 600.0), 1.0);
        assert_eq!(zoom.percent(), 6000);
        assert!(!zoom.can_zoom_in());
        zoom.zoom_in(None);
        assert!(zoom.fits());
        assert_eq!(zoom.percent(), 6000);
    }

    #[test]
    fn a_small_picture_goes_down_to_full_size_and_back_to_fit() {
        let mut zoom = Zoom::new((100, 50), (800.0, 600.0), 1.0);
        zoom.set_full_size((400.0, 300.0));
        assert_eq!(zoom.percent(), 100);
        assert!(!zoom.fits());
        // Smaller than the room, so centred and not panned.
        let ((x, y), (w, h)) = zoom.placed();
        assert!(close(x, (800.0 - w) / 2.0) && close(y, (600.0 - h) / 2.0));
        zoom.pan_by(50.0, 50.0);
        let ((x2, _), _) = zoom.placed();
        assert!(close(x, x2));
        zoom.fit();
        assert!(zoom.fits());
        assert_eq!(zoom.percent(), 800);
    }

    #[test]
    fn percent_counts_device_pixels() {
        let zoom = Zoom::new((4000, 3000), (800.0, 600.0), 2.0);
        // 0.2 logical px per pixel is 0.4 device px per pixel.
        assert_eq!(zoom.percent(), 40);
        let mut zoom = zoom;
        zoom.set_full_size((400.0, 300.0));
        assert_eq!(zoom.percent(), 100);
        assert!(close(zoom.scale(), 0.5));
    }

    #[test]
    fn zooming_about_a_point_keeps_it_under_the_pointer() {
        let mut zoom = big();
        let about = (200.0, 100.0);
        let before = {
            let ((x, y), _) = zoom.placed();
            ((about.0 - x) / zoom.scale(), (about.1 - y) / zoom.scale())
        };
        zoom.zoom_by(2.0, about);
        assert!(!zoom.fits());
        let ((x, y), _) = zoom.placed();
        let after = ((about.0 - x) / zoom.scale(), (about.1 - y) / zoom.scale());
        assert!(close(before.0, after.0) && close(before.1, after.1));
    }

    #[test]
    fn the_level_is_never_below_fit() {
        let mut zoom = big();
        zoom.zoom_by(0.1, (10.0, 10.0));
        assert!(zoom.fits());
        assert!(close(zoom.scale(), 0.2));
    }

    #[test]
    fn the_level_stops_at_2000_percent() {
        let mut zoom = big();
        zoom.zoom_by(1000.0, (400.0, 300.0));
        assert_eq!(zoom.percent(), 2000);
        assert!(!zoom.can_zoom_in());
        zoom.zoom_in(None);
        assert_eq!(zoom.percent(), 2000);
    }

    #[test]
    fn the_maximum_is_in_device_pixels() {
        let mut zoom = Zoom::new((4000, 3000), (800.0, 600.0), 2.0);
        zoom.zoom_by(1000.0, (400.0, 300.0));
        assert_eq!(zoom.percent(), 2000);
        assert!(close(zoom.scale(), 10.0));
    }

    #[test]
    fn the_steps_multiply_and_the_step_past_fit_stops_at_fit() {
        let mut zoom = big();
        zoom.zoom_in(None);
        assert!(close(zoom.scale(), 0.25));
        zoom.zoom_in(None);
        assert!(close(zoom.scale(), 0.3125));
        zoom.zoom_out(None);
        assert!(close(zoom.scale(), 0.25));
        // 0.25 / 1.25 is 0.2: fit exactly, which is fitted.
        zoom.zoom_out(None);
        assert!(zoom.fits());
        zoom.zoom_in(None);
        zoom.zoom_by(1.1, (0.0, 0.0));
        zoom.zoom_out(None);
        zoom.zoom_out(None);
        assert!(zoom.fits());
        assert_eq!(zoom.percent(), 20);
    }

    #[test]
    fn a_picture_switches_between_fit_and_full_size() {
        let mut zoom = big();
        zoom.set_full_size((400.0, 300.0));
        assert_eq!(zoom.percent(), 100);
        assert!(!zoom.fits());
        zoom.fit();
        assert!(zoom.fits());
    }

    #[test]
    fn a_fitted_picture_is_centred_and_does_not_pan() {
        let mut zoom = big();
        zoom.pan_by(50.0, 50.0);
        let ((x, y), (w, h)) = zoom.placed();
        assert!(close(x, 0.0) && close(y, 0.0) && close(w, 800.0) && close(h, 600.0));
    }

    #[test]
    fn the_pan_stays_inside_the_edges_the_picture_covers() {
        let mut zoom = big();
        zoom.set_full_size((400.0, 300.0));
        // 4000 × 3000 in 800 × 600: 1600 and 1200 of overhang on each side.
        zoom.pan_by(100_000.0, 100_000.0);
        let ((x, y), _) = zoom.placed();
        assert!(close(x, 0.0) && close(y, 0.0));
        zoom.pan_by(-100_000.0, -100_000.0);
        let ((x, y), (w, h)) = zoom.placed();
        assert!(close(x + w, 800.0) && close(y + h, 600.0));
    }

    #[test]
    fn an_axis_the_picture_does_not_fill_stays_centred() {
        // Zoomed to 100 %, 1000 × 200 fills a 800 wide room but not its 600 height.
        let mut zoom = Zoom::new((2000, 200), (800.0, 600.0), 1.0);
        zoom.set_full_size((400.0, 300.0));
        zoom.pan_by(30.0, 40.0);
        let ((x, y), (_, h)) = zoom.placed();
        assert!(close(x, -1000.0 + 400.0 + 30.0));
        assert!(close(y, (600.0 - h) / 2.0));
    }

    #[test]
    fn zooming_near_an_edge_never_leaves_the_picture() {
        let mut zoom = big();
        zoom.zoom_by(2.0, (0.0, 0.0));
        let ((x, y), (w, h)) = zoom.placed();
        assert!(x <= 1e-9 && y <= 1e-9 && x + w >= 800.0 - 1e-9 && y + h >= 600.0 - 1e-9);
    }

    #[test]
    fn a_resized_room_keeps_the_point_at_its_centre() {
        let mut zoom = big();
        zoom.set_full_size((400.0, 300.0));
        zoom.pan_by(-300.0, -200.0);
        let at_centre = |zoom: &Zoom, room: (f64, f64)| {
            let ((x, y), _) = zoom.placed();
            (
                (room.0 / 2.0 - x) / zoom.scale(),
                (room.1 / 2.0 - y) / zoom.scale(),
            )
        };
        let before = at_centre(&zoom, (800.0, 600.0));
        zoom.resize((1000.0, 700.0));
        let after = at_centre(&zoom, (1000.0, 700.0));
        assert!(close(before.0, after.0) && close(before.1, after.1));
    }

    #[test]
    fn a_fitted_picture_stays_fitted_when_the_room_changes() {
        let mut zoom = big();
        zoom.resize((400.0, 300.0));
        assert!(zoom.fits());
        assert!(close(zoom.scale(), 0.1));
    }

    #[test]
    fn a_zoomed_picture_that_the_room_has_grown_to_fit_is_fitted() {
        let mut zoom = big();
        zoom.zoom_in(None);
        zoom.resize((4000.0, 3000.0));
        assert!(zoom.fits());
    }

    #[test]
    fn fitting_again_resets_the_pan() {
        let mut zoom = big();
        zoom.set_full_size((400.0, 300.0));
        zoom.pan_by(10.0, 10.0);
        zoom.fit();
        assert!(zoom.fits());
        let ((x, y), _) = zoom.placed();
        assert!(close(x, 0.0) && close(y, 0.0));
    }

    #[test]
    fn a_fractional_device_scale_shows_pictures_pixel_for_pixel_at_100_percent() {
        for device in [1.25, 1.5] {
            let mut zoom = Zoom::new((4000, 3000), (800.0, 600.0), device);
            zoom.set_full_size((400.0, 300.0));
            assert_eq!(zoom.percent(), 100);
            assert!(close(zoom.scale(), 1.0 / device));
            // 0.2 logical pixels per pixel is 0.2 × device of the screen's.
            let fitted = Zoom::new((4000, 3000), (800.0, 600.0), device);
            assert_eq!(fitted.percent(), (20.0 * device).round() as u32);
        }
    }

    #[test]
    fn the_cap_follows_a_fractional_device_scale() {
        for device in [1.25, 1.5] {
            let mut zoom = Zoom::new((4000, 3000), (800.0, 600.0), device);
            zoom.zoom_by(10_000.0, (400.0, 300.0));
            assert_eq!(zoom.percent(), 2000);
            assert!(close(zoom.scale(), 20.0 / device));
        }
    }

    #[test]
    fn a_changed_device_scale_keeps_the_level_between_the_new_limits() {
        let mut zoom = Zoom::new((4000, 3000), (800.0, 600.0), 1.0);
        zoom.zoom_by(10_000.0, (400.0, 300.0));
        zoom.set_device(2.0);
        assert_eq!(zoom.percent(), 2000);
        assert!(close(zoom.scale(), 10.0));
        let mut fitted = Zoom::new((4000, 3000), (800.0, 600.0), 1.0);
        fitted.set_device(1.5);
        assert!(fitted.fits());
        assert_eq!(fitted.percent(), 30);
    }

    #[test]
    fn a_wheel_notch_zooms_a_step_and_a_touchpad_a_tenth_of_it() {
        assert!(close(scroll_factor(-1.0, true), 1.15));
        assert!(close(scroll_factor(1.0, true), 1.0 / 1.15));
        assert!(close(scroll_factor(-1.0, false), 1.15f64.powf(0.1)));
        assert!(close(scroll_factor(-10.0, false), 1.15));
        assert!(close(scroll_factor(0.0, false), 1.0));
    }

    #[test]
    fn shrinking_the_room_while_zoomed_clamps_the_pan() {
        let mut zoom = big();
        zoom.set_full_size((400.0, 300.0));
        zoom.pan_by(-1600.0, -1200.0);
        zoom.resize((400.0, 300.0));
        let ((x, y), (w, h)) = zoom.placed();
        assert!(x <= 1e-9 && y <= 1e-9);
        assert!(x + w >= 400.0 - 1e-9 && y + h >= 300.0 - 1e-9);
    }

    #[test]
    fn zoom_in_from_a_fit_that_fills_one_axis_keeps_the_other_centred() {
        // Fit is 8: 800 × 200 in 800 × 600.
        let mut zoom = Zoom::new((100, 25), (800.0, 600.0), 1.0);
        zoom.zoom_in(None);
        assert!(!zoom.fits());
        let ((x, y), (w, h)) = zoom.placed();
        assert!(close(w, 1000.0) && close(x, -100.0));
        assert!(close(y, (600.0 - h) / 2.0));
    }

    #[test]
    fn fit_from_a_level_that_is_neither_fit_nor_full_fits() {
        let mut zoom = big();
        zoom.zoom_in(None);
        zoom.zoom_in(None);
        assert_ne!(zoom.percent(), 100);
        zoom.fit();
        assert!(zoom.fits());
    }

    #[test]
    fn zoom_in_stops_at_the_limit_with_device_2() {
        let mut zoom = Zoom::new((4000, 3000), (800.0, 600.0), 2.0);
        assert!(zoom.can_zoom_in());
        zoom.zoom_by(10_000.0, (400.0, 300.0));
        assert!(!zoom.can_zoom_in());
        assert_eq!(zoom.percent(), 2000);
    }
}
