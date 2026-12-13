//! The viewer (docs/design/gnome-screens.md, The viewer).

/// A picture's zoom and pan, with no GTK.
pub mod zoom;

/// When the header and the controls are shown, with no GTK.
pub mod chrome;

/// What the viewer shows for a state, with no GTK.
pub mod shown;
