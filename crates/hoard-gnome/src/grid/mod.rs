//! A grid of a place: All or the Inbox in M2's first grid slice
//! (docs/design/gnome.md, Grid; docs/design/gnome-screens.md, A grid).

/// The grid's measures and a tile's badge, with no GTK.
pub mod layout;

/// What the view options offer of a grid's order and what choosing one sets, with no GTK.
pub mod order;

/// The View Options button and its popover.
pub mod view_options;

/// The thumbnails' queue, cache and loader.
pub mod thumbnails;

/// The list model over the core's grid.
pub mod model;

/// The selection model over the core's selection, and who may select what.
pub mod selection;

/// A tile and its factory.
pub mod tile;

/// The menus of a tile.
pub mod tile_menu;

/// The path bar and the count above the grid.
pub mod place_row;

/// The page of one grid.
pub mod view;

/// The frame meter of `HOARD_FRAME_STATS`.
pub mod frames;
