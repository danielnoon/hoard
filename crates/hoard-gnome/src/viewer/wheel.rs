//! What the scroll wheel does in the viewer, with no GTK
//! (docs/design/gnome-screens.md, The viewer, Pointer and keys).

/// What the plain scroll wheel does: the Scroll Wheel row of Preferences.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ScrollWheel {
    /// Goes to the previous or next item.
    #[default]
    Items,
    /// Zooms a picture.
    Zoom,
}

impl ScrollWheel {
    /// The name the settings file keeps.
    pub fn name(self) -> &'static str {
        match self {
            ScrollWheel::Items => "items",
            ScrollWheel::Zoom => "zoom",
        }
    }

    /// The mode `text` names, none for any other text.
    pub fn from_name(text: &str) -> Option<ScrollWheel> {
        match text {
            "items" => Some(ScrollWheel::Items),
            "zoom" => Some(ScrollWheel::Zoom),
            _ => None,
        }
    }
}

/// The smooth-scroll distance, in the scroll's surface units, that steps one item. A
/// starting value for the owner to tune on a touchpad.
pub const TOUCHPAD_STEP: f64 = 100.0;

/// The parts a wheel notch is counted in: what high-resolution wheels report in.
const WHEEL_NOTCH: f64 = 120.0;

/// Turns vertical scroll deltas into whole items.
#[derive(Debug, Default)]
pub struct Stepper {
    count: f64,
    /// Whether the last scroll was a wheel's.
    wheel: Option<bool>,
}

impl Stepper {
    /// Counts `dy`; the signed number of items to move, positive for the next. A wheel
    /// notch is 1.0; a touchpad needs [`TOUCHPAD_STEP`]. The count starts from nothing
    /// after each step, on turning back and on changing between wheel and touchpad.
    pub fn scroll(&mut self, dy: f64, wheel: bool) -> i32 {
        if dy == 0.0 {
            return 0;
        }
        if self.wheel != Some(wheel) || self.count * dy < 0.0 {
            self.count = 0.0;
        }
        self.wheel = Some(wheel);
        // A wheel counts in 120ths of a notch, whole numbers, so that fractions add up
        // exactly: ten of 0.1 are a notch.
        let (travel, threshold) = if wheel {
            ((dy * WHEEL_NOTCH).round(), WHEEL_NOTCH)
        } else {
            (dy, TOUCHPAD_STEP)
        };
        self.count += travel;
        let items = (self.count / threshold).trunc();
        if items != 0.0 {
            self.count = 0.0;
        }
        items as i32
    }

    /// The fingers lifted: counts from nothing.
    pub fn end(&mut self) {
        self.count = 0.0;
    }
}

/// What a picture does with a scroll.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WheelAction {
    /// Zooms at the pointer.
    Zoom,
    /// Pans.
    Pan,
    /// Leaves it to whatever is behind the picture.
    Pass,
}

/// What a picture with its file decoded does with a scroll. `wheel` is whether it came
/// from a wheel, not a touchpad; `vertical` whether it turns up or down, not sideways;
/// `fits` whether the picture is fitted.
pub fn wheel_action(
    mode: ScrollWheel,
    ctrl: bool,
    wheel: bool,
    vertical: bool,
    fits: bool,
) -> WheelAction {
    if ctrl || (mode == ScrollWheel::Zoom && wheel && vertical) {
        WheelAction::Zoom
    } else if !fits {
        WheelAction::Pan
    } else {
        WheelAction::Pass
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_names_round_trip_and_the_default_is_items() {
        assert_eq!(ScrollWheel::default(), ScrollWheel::Items);
        for mode in [ScrollWheel::Items, ScrollWheel::Zoom] {
            assert_eq!(ScrollWheel::from_name(mode.name()), Some(mode));
        }
        assert_eq!(ScrollWheel::from_name("Zoom"), None);
    }

    #[test]
    fn a_wheel_notch_is_one_item() {
        let mut stepper = Stepper::default();
        assert_eq!(stepper.scroll(1.0, true), 1);
        assert_eq!(stepper.scroll(-1.0, true), -1);
        assert_eq!(stepper.scroll(2.0, true), 2);
        assert_eq!(stepper.scroll(-3.0, true), -3);
    }

    #[test]
    fn high_resolution_fractions_add_up_to_an_item() {
        let mut stepper = Stepper::default();
        for _ in 0..3 {
            assert_eq!(stepper.scroll(0.25, true), 0);
        }
        assert_eq!(stepper.scroll(0.25, true), 1);
        assert_eq!(stepper.scroll(0.25, true), 0);
    }

    #[test]
    fn a_touchpad_needs_its_step_of_travel() {
        let mut stepper = Stepper::default();
        assert_eq!(stepper.scroll(TOUCHPAD_STEP - 1.0, false), 0);
        assert_eq!(stepper.scroll(1.0, false), 1);
        assert_eq!(stepper.scroll(-(TOUCHPAD_STEP - 1.0), false), 0);
        assert_eq!(stepper.scroll(-1.0, false), -1);
    }

    #[test]
    fn a_long_touchpad_scroll_steps_once_per_step_counted_from_nothing() {
        let mut stepper = Stepper::default();
        // 1.5 steps in one event: one item, and the half is not kept.
        assert_eq!(stepper.scroll(TOUCHPAD_STEP * 1.5, false), 1);
        assert_eq!(stepper.scroll(TOUCHPAD_STEP * 0.5, false), 0);
        assert_eq!(stepper.scroll(TOUCHPAD_STEP * 0.5, false), 1);
        let steps: i32 = (0..20)
            .map(|_| stepper.scroll(TOUCHPAD_STEP / 4.0, false))
            .sum();
        assert_eq!(steps, 5);
    }

    #[test]
    fn turning_back_counts_from_nothing() {
        let mut stepper = Stepper::default();
        assert_eq!(stepper.scroll(TOUCHPAD_STEP * 0.9, false), 0);
        assert_eq!(stepper.scroll(-TOUCHPAD_STEP * 0.2, false), 0);
        assert_eq!(stepper.scroll(-TOUCHPAD_STEP * 0.7, false), 0);
        assert_eq!(stepper.scroll(-TOUCHPAD_STEP * 0.2, false), -1);
    }

    #[test]
    fn lifting_the_fingers_counts_from_nothing() {
        let mut stepper = Stepper::default();
        assert_eq!(stepper.scroll(TOUCHPAD_STEP * 0.9, false), 0);
        stepper.end();
        assert_eq!(stepper.scroll(TOUCHPAD_STEP * 0.2, false), 0);
    }

    #[test]
    fn changing_between_wheel_and_touchpad_counts_from_nothing() {
        let mut stepper = Stepper::default();
        assert_eq!(stepper.scroll(0.5, true), 0);
        assert_eq!(stepper.scroll(0.5, false), 0);
        assert_eq!(stepper.scroll(TOUCHPAD_STEP * 0.5, false), 0);
        assert_eq!(stepper.scroll(0.5, true), 0);
        assert_eq!(stepper.scroll(0.5, true), 1);
    }

    #[test]
    fn no_travel_changes_nothing() {
        let mut stepper = Stepper::default();
        assert_eq!(stepper.scroll(0.5, true), 0);
        assert_eq!(stepper.scroll(0.0, false), 0);
        assert_eq!(stepper.scroll(0.5, true), 1);
    }

    #[test]
    fn fractions_that_do_not_add_up_in_floating_point_still_make_an_item() {
        let mut stepper = Stepper::default();
        let steps: i32 = (0..10).map(|_| stepper.scroll(0.1, true)).sum();
        assert_eq!(steps, 1);
        let steps: i32 = (0..15).map(|_| stepper.scroll(1.0 / 15.0, true)).sum();
        assert_eq!(steps, 1);
    }

    #[test]
    fn each_row_of_the_table() {
        use ScrollWheel::{Items, Zoom};
        use WheelAction::{Pan, Pass, Zoom as Z};
        let action = wheel_action;
        for mode in [Items, Zoom] {
            for wheel in [false, true] {
                for vertical in [false, true] {
                    for fits in [false, true] {
                        assert_eq!(action(mode, true, wheel, vertical, fits), Z);
                    }
                }
            }
        }
        for fits in [false, true] {
            assert_eq!(action(Zoom, false, true, true, fits), Z);
        }
        // A sideways wheel, a tilt, never zooms.
        assert_eq!(action(Zoom, false, true, false, false), Pan);
        assert_eq!(action(Zoom, false, true, false, true), Pass);
        for mode in [Items, Zoom] {
            for wheel in [false, true] {
                for vertical in [false, true] {
                    if mode == Zoom && wheel && vertical {
                        continue;
                    }
                    assert_eq!(action(mode, false, wheel, vertical, false), Pan);
                    assert_eq!(action(mode, false, wheel, vertical, true), Pass);
                }
            }
        }
    }
}
