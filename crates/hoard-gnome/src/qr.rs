//! The add-a-device link as a QR code, drawn with cairo (docs/design/gnome-screens.md,
//! Share With Other Devices).

use adw::prelude::*;
use qrcode::{Color, QrCode};

/// The code's side, in application pixels.
const SIZE: i32 = 190;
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

/// A white square with `modules` in black, a quiet zone round them, each module the same
/// whole size where it fits, centred.
pub fn widget(modules: Modules) -> gtk::DrawingArea {
    let area = gtk::DrawingArea::builder()
        .content_width(SIZE)
        .content_height(SIZE)
        .halign(gtk::Align::Center)
        .build();
    area.set_draw_func(move |_, cairo, width, height| {
        let side = f64::from(width.min(height));
        let units = (modules.width + 2 * QUIET_ZONE) as f64;
        let whole = (side / units).floor();
        // Whole pixels per module keep the edges sharp; a smaller drawing area than a
        // module per pixel falls back to a fraction.
        let module = if whole >= 1.0 { whole } else { side / units };
        let used = module * units;
        let (left, top) = (
            ((f64::from(width) - used) / 2.0).floor(),
            ((f64::from(height) - used) / 2.0).floor(),
        );
        cairo.set_source_rgb(1.0, 1.0, 1.0);
        cairo.rectangle(left, top, used, used);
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
    });
    area
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pairing_link_makes_a_square_grid_of_a_versions_width_with_dark_modules() {
        let link = "hoard://pair?at=http%3A%2F%2F100.101.12.7%3A4673&code=ABCDEFGHJKLMNPQR";
        let modules = modules(link).unwrap();
        // Version v is 17 + 4v modules wide.
        assert!(modules.width >= 21 && (modules.width - 17).is_multiple_of(4));
        assert_eq!(modules.dark.len(), modules.width * modules.width);
        assert!(modules.dark.iter().any(|d| *d));
        // The finder pattern's corner is dark.
        assert!(modules.dark(0, 0));
    }
}
