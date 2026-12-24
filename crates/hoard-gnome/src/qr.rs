//! The add-a-device link as a QR code, drawn with cairo (docs/design/gnome-screens.md,
//! Share With Other Devices).

use std::cell::RefCell;
use std::rc::Rc;

use adw::prelude::*;
use qrcode::{Color, QrCode};

/// The code's side, in application pixels.
pub const SIZE: i32 = 260;
/// The white square's corner radius, in pixels.
const RADIUS: f64 = 12.0;
/// The blank border around the modules, in modules.
const QUIET_ZONE: usize = 4;

/// A QR code's modules: a square grid, dark or light.
pub struct Modules {
    pub width: usize,
    dark: Vec<bool>,
}

impl Modules {
    pub fn dark(&self, x: usize, y: usize) -> bool {
        self.dark[y * self.width + x]
    }
}

/// The modules of `link`, none when it is too long for a code.
pub fn modules(link: &str) -> Option<Modules> {
    let code = QrCode::new(link.as_bytes()).ok()?;
    Some(Modules {
        width: code.width(),
        dark: code
            .to_colors()
            .into_iter()
            .map(|c| c == Color::Dark)
            .collect(),
    })
}

/// The drawing of a QR code: one drawing area, which shows whichever modules it is given.
pub struct Code {
    area: gtk::DrawingArea,
    modules: Rc<RefCell<Option<Modules>>>,
}

impl Default for Code {
    fn default() -> Code {
        Code::new()
    }
}

impl Code {
    /// A white square with nothing on it yet.
    pub fn new() -> Code {
        let area = gtk::DrawingArea::builder()
            .content_width(SIZE)
            .content_height(SIZE)
            .halign(gtk::Align::Center)
            .build();
        let modules: Rc<RefCell<Option<Modules>>> = Rc::new(RefCell::new(None));
        area.set_draw_func({
            let modules = modules.clone();
            move |_, cairo, width, height| {
                if let Some(modules) = &*modules.borrow() {
                    draw(modules, cairo, width, height);
                }
            }
        });
        Code { area, modules }
    }

    pub fn widget(&self) -> &gtk::DrawingArea {
        &self.area
    }

    /// Draws `modules` instead of what was shown.
    pub fn show(&self, modules: Option<Modules>) {
        *self.modules.borrow_mut() = modules;
        self.area.queue_draw();
    }
}

/// The white square's module size and side in pixels for `modules` and the `space`
/// given: whole pixels per module where they fit, the quiet zone inside the square.
fn square(modules: usize, space: i32) -> (f64, f64) {
    let units = (modules + 2 * QUIET_ZONE) as f64;
    let space = f64::from(space);
    let whole = (space / units).floor();
    // A smaller space than a pixel per module falls back to a fraction.
    let module = if whole >= 1.0 { whole } else { space / units };
    (module, module * units)
}

/// A white rounded square holding the modules in black, centred; nothing is drawn
/// outside it, so what is behind shows around it.
fn draw(modules: &Modules, cairo: &gtk::cairo::Context, width: i32, height: i32) {
    let (module, side) = square(modules.width, width.min(height));
    let (left, top) = (
        ((f64::from(width) - side) / 2.0).floor(),
        ((f64::from(height) - side) / 2.0).floor(),
    );
    // Within the quiet zone, so no module sits on a rounded-off corner.
    let radius = RADIUS.min(module * QUIET_ZONE as f64);
    let pi = std::f64::consts::PI;
    cairo.new_sub_path();
    cairo.arc(left + side - radius, top + radius, radius, -pi / 2.0, 0.0);
    cairo.arc(
        left + side - radius,
        top + side - radius,
        radius,
        0.0,
        pi / 2.0,
    );
    cairo.arc(left + radius, top + side - radius, radius, pi / 2.0, pi);
    cairo.arc(left + radius, top + radius, radius, pi, 3.0 * pi / 2.0);
    cairo.close_path();
    cairo.set_source_rgb(1.0, 1.0, 1.0);
    let _ = cairo.fill();
    cairo.set_source_rgb(0.0, 0.0, 0.0);
    for y in 0..modules.width {
        for x in 0..modules.width {
            if modules.dark(x, y) {
                cairo.rectangle(
                    left + module * (x + QUIET_ZONE) as f64,
                    top + module * (y + QUIET_ZONE) as f64,
                    module,
                    module,
                );
            }
        }
    }
    let _ = cairo.fill();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pairing_link_makes_a_square_grid_of_a_versions_width_with_dark_modules() {
        // As long as a real one: Tailscale's address and the local network's, and a code.
        let link = format!(
            "hoard://pair?to=http%3A%2F%2F100.101.12.7%3A4673\
             &to=http%3A%2F%2F192.168.100.120%3A4673&code={}",
            "ab".repeat(16)
        );
        let modules = modules(&link).unwrap();
        // Version v is 17 + 4v modules wide.
        assert!(modules.width >= 21 && (modules.width - 17).is_multiple_of(4));
        assert_eq!(modules.dark.len(), modules.width * modules.width);
        assert!(modules.dark.iter().any(|d| *d));
        // The finder pattern's corner is dark.
        assert!(modules.dark(0, 0));
    }

    #[test]
    fn a_link_too_long_for_a_code_has_no_modules() {
        // The largest code holds under 3000 bytes.
        assert!(modules(&"a".repeat(3000)).is_none());
    }

    #[test]
    fn the_square_has_whole_pixels_per_module_with_the_quiet_zone_inside() {
        // A pairing link makes a code of 41 modules; with a quiet zone of 4 on each
        // side it is 49 units across.
        let (module, side) = square(41, 260);
        assert_eq!((module, side), (5.0, 245.0));
        let (module, side) = square(29, 260);
        assert_eq!((module, side), (7.0, 259.0));
        // A pixel per unit is still whole; less than that falls back to a fraction.
        let (module, side) = square(29, 37);
        assert_eq!((module, side), (1.0, 37.0));
        let (module, side) = square(29, 20);
        assert!(module < 1.0 && (side - 20.0).abs() < 1e-9);
        let (_, side) = square(57, 100);
        assert!(side <= 100.0);
    }
}
