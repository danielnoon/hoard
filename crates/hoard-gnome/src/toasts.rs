//! The window's toasts (docs/design/gnome.md, Toasts): one overlay for the window, through
//! which every toast of it goes, so that one that stays does not keep the others waiting,
//! and Ctrl+Z finds the Undo that shows.

use std::cell::RefCell;
use std::rc::Rc;

use adw::prelude::*;

/// Which of the toasts added are still to be taken down or pressed.
#[derive(Debug)]
struct Slots<T> {
    /// The one with no timeout, while it shows.
    standing: Option<T>,
    /// The one whose button Ctrl+Z presses.
    undo: Option<T>,
}

impl<T> Default for Slots<T> {
    fn default() -> Slots<T> {
        Slots {
            standing: None,
            undo: None,
        }
    }
}

impl<T: Clone + PartialEq> Slots<T> {
    /// `toast` is to be shown, staying if `stays` and Ctrl+Z's if `undo`. Gives the one to
    /// take down first.
    fn coming(&mut self, toast: &T, stays: bool, undo: bool) -> Option<T> {
        let before = self.standing.take();
        if let Some(before) = &before {
            self.gone(before);
        }
        if stays {
            self.standing = Some(toast.clone());
        }
        if undo {
            self.undo = Some(toast.clone());
        }
        before
    }

    /// `toast` shows no more.
    fn gone(&mut self, toast: &T) {
        self.standing.take_if(|held| held == toast);
        self.undo.take_if(|held| held == toast);
    }

    /// The toast Ctrl+Z presses, which is then no longer held.
    fn take_undo(&mut self) -> Option<T> {
        self.undo.take()
    }
}

/// The toasts of one window.
pub struct Toasts {
    overlay: adw::ToastOverlay,
    slots: Rc<RefCell<Slots<adw::Toast>>>,
}

impl Toasts {
    pub fn new(overlay: adw::ToastOverlay) -> Rc<Toasts> {
        Rc::new(Toasts {
            overlay,
            slots: Rc::default(),
        })
    }

    /// The overlay, to present a dialog over or to style.
    pub fn overlay(&self) -> &adw::ToastOverlay {
        &self.overlay
    }

    /// Takes down a toast that stays (timeout 0) and shows `toast`. Toasts with a timeout
    /// queue as the overlay has them.
    pub fn add(&self, toast: adw::Toast) {
        let stays = toast.timeout() == 0;
        self.show(toast, stays, false);
    }

    /// As [`Toasts::add`], and Ctrl+Z presses its button while it shows.
    pub fn add_with_undo(&self, toast: adw::Toast) {
        let stays = toast.timeout() == 0;
        self.show(toast, stays, true);
    }

    /// As [`Toasts::add`], for the wait for a file, whose toast has no timeout and is not
    /// taken down by the toasts that come after it: its Cancel stays.
    pub fn add_progress(&self, toast: adw::Toast) {
        self.show(toast, false, false);
    }

    fn show(&self, toast: adw::Toast, stays: bool, undo: bool) {
        let before = self.slots.borrow_mut().coming(&toast, stays, undo);
        // Not while the slots are borrowed: dismissing calls back into them.
        if let Some(before) = before {
            before.dismiss();
        }
        let slots = self.slots.clone();
        toast.connect_dismissed(move |toast| slots.borrow_mut().gone(toast));
        self.overlay.add_toast(toast);
    }

    /// Presses the button of Ctrl+Z's toast as a click does, and takes it down; false
    /// with none.
    pub fn press_undo(&self) -> bool {
        let toast = self.slots.borrow_mut().take_undo();
        let Some(toast) = toast else { return false };
        toast.emit_by_name::<()>("button-clicked", &[]);
        toast.dismiss();
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_toast_that_stays_goes_when_any_other_comes() {
        let mut slots = Slots::default();
        assert_eq!(slots.coming(&1, true, true), None);
        // One with a timeout takes it down, and stands in nothing.
        assert_eq!(slots.coming(&2, false, false), Some(1));
        assert_eq!(slots.take_undo(), None);
        assert_eq!(slots.coming(&3, true, false), None);
        assert_eq!(slots.coming(&4, true, true), Some(3));
        assert_eq!(slots.coming(&5, false, false), Some(4));
    }

    #[test]
    fn control_z_has_the_toast_that_shows() {
        let mut slots = Slots::default();
        // One item's toast, which has a timeout, and then another's.
        slots.coming(&1, false, true);
        slots.coming(&2, false, true);
        assert_eq!(slots.take_undo(), Some(2));
        assert_eq!(slots.take_undo(), None, "once");
        // A toast with a timeout queues behind it, which still shows.
        slots.coming(&3, false, true);
        slots.coming(&4, false, false);
        assert_eq!(slots.take_undo(), Some(3));
        // One that is gone is not pressed.
        slots.coming(&5, false, true);
        slots.gone(&5);
        assert_eq!(slots.take_undo(), None);
        // Nor is one that stayed and was taken down by another.
        slots.coming(&6, true, true);
        slots.coming(&7, false, false);
        assert_eq!(slots.take_undo(), None);
    }
}
