//! When the header and the controls over the media are shown, with no GTK
//! (docs/design/gnome-screens.md, Controls over the media).
//!
//! They fade out after [`HIDE_AFTER`] without the pointer moving or a key, and come
//! back on either; they stay while the pointer is over one of them and while keyboard
//! focus is on one of them. The page keeps the time of the last movement or key and
//! asks here; its timer is a GLib timeout set for the time [`recheck_in`] gives.

use std::time::Duration;

/// How long they stay once nothing has moved.
pub const HIDE_AFTER: Duration = Duration::from_secs(3);

/// Whether they are shown, `idle` after the last movement or key.
pub fn shown(idle: Duration, over_control: bool, focus_in_control: bool) -> bool {
    over_control || focus_in_control || idle < HIDE_AFTER
}

/// Whether a control takes the pointer: while `shown`, unless a press on the media
/// revealed it less than `double_click` ago (`revealed_by_press` is how long ago), so
/// that the second press of a double-click reaches the media too.
pub fn takes_pointer(
    shown: bool,
    revealed_by_press: Option<Duration>,
    double_click: Duration,
) -> bool {
    shown && revealed_by_press.is_none_or(|since| since >= double_click)
}

/// When to ask again if nothing happens in between: the time left until they hide.
/// None while they are hidden or held, which only a movement, a key or the pointer or
/// the focus leaving a control changes.
pub fn recheck_in(idle: Duration, over_control: bool, focus_in_control: bool) -> Option<Duration> {
    if over_control || focus_in_control {
        return None;
    }
    HIDE_AFTER.checked_sub(idle).filter(|left| !left.is_zero())
}

#[cfg(test)]
mod tests {
    use super::*;

    const SECOND: Duration = Duration::from_secs(1);

    #[test]
    fn they_are_shown_for_three_seconds_after_the_last_movement() {
        assert!(shown(Duration::ZERO, false, false));
        assert!(shown(2 * SECOND, false, false));
        assert!(!shown(3 * SECOND, false, false));
        assert!(!shown(60 * SECOND, false, false));
    }

    #[test]
    fn a_control_a_press_revealed_takes_no_pointer_for_the_double_click_time() {
        let double_click = Duration::from_millis(400);
        let after = |millis| Some(Duration::from_millis(millis));
        assert!(!takes_pointer(true, after(0), double_click));
        assert!(!takes_pointer(true, after(399), double_click));
        assert!(takes_pointer(true, after(400), double_click));
        assert!(takes_pointer(true, after(5000), double_click));
    }

    #[test]
    fn a_control_takes_the_pointer_while_it_is_shown() {
        let double_click = Duration::from_millis(400);
        assert!(takes_pointer(true, None, double_click));
        assert!(!takes_pointer(false, None, double_click));
        assert!(!takes_pointer(false, Some(SECOND), double_click));
    }

    #[test]
    fn the_pointer_over_a_control_holds_them() {
        assert!(shown(60 * SECOND, true, false));
    }

    #[test]
    fn focus_on_a_control_holds_them() {
        assert!(shown(60 * SECOND, false, true));
    }

    #[test]
    fn the_next_check_is_when_they_would_hide() {
        assert_eq!(recheck_in(SECOND, false, false), Some(2 * SECOND));
        assert_eq!(recheck_in(Duration::ZERO, false, false), Some(HIDE_AFTER));
    }

    #[test]
    fn nothing_is_due_once_hidden_or_while_held() {
        assert_eq!(recheck_in(3 * SECOND, false, false), None);
        assert_eq!(recheck_in(10 * SECOND, false, false), None);
        assert_eq!(recheck_in(SECOND, true, false), None);
        assert_eq!(recheck_in(SECOND, false, true), None);
    }
}
