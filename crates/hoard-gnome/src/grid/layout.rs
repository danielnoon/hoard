//! The grid's measures and what a tile shows of its item, with no GTK
//! (docs/design/gnome-screens.md, Tiles).

use hoard_core::api::ThumbnailSize;
use hoard_core::grid::{ChildKind, GridItem, ItemKind};

use crate::strings;

/// The space between two tiles, and twice the space around one.
pub const GAP: i32 = 12;

/// The four tile sizes, each the most a tile's side may measure.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TileSize {
    Small,
    #[default]
    Medium,
    Large,
    ExtraLarge,
}

impl TileSize {
    /// Every size, smallest first.
    pub const ALL: [TileSize; 4] = [
        TileSize::Small,
        TileSize::Medium,
        TileSize::Large,
        TileSize::ExtraLarge,
    ];

    /// The next size up; none at the largest.
    pub fn larger(self) -> Option<TileSize> {
        let at = Self::ALL.iter().position(|size| *size == self)?;
        Self::ALL.get(at + 1).copied()
    }

    /// The next size down; none at the smallest.
    pub fn smaller(self) -> Option<TileSize> {
        let at = Self::ALL.iter().position(|size| *size == self)?;
        at.checked_sub(1).map(|at| Self::ALL[at])
    }

    /// The size's name: its value in the settings file and its toggle's name.
    pub fn name(self) -> &'static str {
        match self {
            TileSize::Small => "small",
            TileSize::Medium => "medium",
            TileSize::Large => "large",
            TileSize::ExtraLarge => "extra-large",
        }
    }

    /// The size named `text`, none for any other.
    pub fn from_name(text: &str) -> Option<TileSize> {
        Self::ALL.into_iter().find(|size| size.name() == text)
    }

    /// The pixel size of the size's icon in the tile size toggles.
    pub fn icon_pixels(self) -> i32 {
        match self {
            TileSize::Small => 10,
            TileSize::Medium => 14,
            TileSize::Large => 18,
            TileSize::ExtraLarge => 22,
        }
    }

    /// The most a tile's side measures, in application pixels.
    pub fn side(self) -> i32 {
        match self {
            TileSize::Small => 128,
            TileSize::Medium => 192,
            TileSize::Large => 256,
            TileSize::ExtraLarge => 384,
        }
    }
}

/// As few columns as keep a tile at or under `size` in a grid `grid_width` wide inside
/// its margins: ⌈(W + 12) / (S + 12)⌉, at least one.
pub fn columns(grid_width: i32, size: TileSize) -> u32 {
    let room = (grid_width + GAP).max(1);
    let per = size.side() + GAP;
    (room + per - 1) as u32 / per as u32
}

/// A grid as laid out in its place.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Fit {
    pub margin: i32,
    pub columns: u32,
    /// A tile's side as drawn.
    pub side: i32,
    /// A tile's side were the grid as wide as `full`: what its thumbnail is chosen by.
    pub full_side: i32,
}

/// The layout of a grid `width` wide that is `full` wide with nothing beside it: the
/// margin and the columns are those of `full`, so that the details pane shrinks the
/// tiles and moves none to another row or column.
pub fn fit(width: i32, full: i32, size: TileSize, text_scale: f64) -> Fit {
    let full = full.max(width);
    let margin = margin(full, text_scale);
    let columns = columns(full - 2 * margin, size);
    let side = |width: i32| ((width - 2 * margin + GAP) / columns as i32 - GAP).max(1);
    Fit {
        margin,
        columns,
        side: side(width),
        full_side: side(full),
    }
}

/// Whether the view's position `value` is a scroll from `set`, the one last set: GTK
/// sets whole pixels, and near the top can hand one back a pixel lower.
pub fn scrolled(value: f64, set: f64) -> bool {
    (value - set).abs() > 1.0
}

/// The position nearest `value` that shows all of the row at `row`, of a grid of `rows`
/// rows `upper` high seen through `page`.
pub fn keep_row_in_view(value: f64, row: u64, upper: f64, page: f64, rows: u64) -> f64 {
    if rows == 0 {
        return value;
    }
    let height = upper / rows as f64;
    let top = row as f64 * height;
    // The top last: a row higher than the view shows its top.
    value.max(top + height - page).min(top)
}

/// What a folder tile shows above its name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FolderFit {
    /// The icon's side.
    pub icon: i32,
    /// Whether the count is under the name.
    pub count: bool,
}

/// What a folder tile `side` wide has room for, its text `text_scale` times as high.
pub fn folder_fit(side: i32, text_scale: f64) -> FolderFit {
    let side = f64::from(side);
    // The name's line and the count's, and the 4 px above each.
    let (name, count) = (19.0 * text_scale, 16.0 * text_scale);
    if side >= 48.0 + 4.0 + name + 4.0 + count {
        return FolderFit {
            icon: 48,
            count: true,
        };
    }
    // The largest icon that leaves 4 px above it and below the name.
    let icon = [32, 24]
        .into_iter()
        .find(|icon| side >= f64::from(*icon) + 4.0 + name + 8.0)
        .unwrap_or(16);
    FolderFit { icon, count: false }
}

/// How many rows are above the view's top, of a grid of `rows` rows scrolled to `value`
/// of `upper`: by the view's own height, which a row's whole pixels do not add up to.
pub fn rows_above(value: f64, upper: f64, rows: u64) -> f64 {
    if upper <= 0.0 {
        return 0.0;
    }
    value * rows as f64 / upper
}

/// The scroll value that puts `above` rows over the view's top, as far as a grid `upper`
/// high seen through `page` reaches.
pub fn scroll_to_rows(above: f64, upper: f64, page: f64, rows: u64) -> f64 {
    if rows == 0 {
        return 0.0;
    }
    (above * upper / rows as f64).min(upper - page).max(0.0)
}

/// The tile a change of size keeps in view, in the core's positions. `held` is the one a
/// change of size last scrolled to, with the view's scroll value there: it stays the one
/// until the person has scrolled, so that steps one way and back cannot drift by a row.
/// Then, and at the start, it is the first shown.
pub fn tile_to_keep(
    held: Option<(u64, f64)>,
    value: f64,
    first_shown: impl FnOnce() -> u64,
) -> u64 {
    still_held(held, value).map_or_else(first_shown, |(position, _)| position)
}

/// `held` while the view is still at its value, none once it has been scrolled from it.
pub fn still_held(held: Option<(u64, f64)>, value: f64) -> Option<(u64, f64)> {
    // Half a pixel: the view may round what it was set to.
    held.filter(|&(_, at)| (at - value).abs() < 0.5)
}

/// `held` in a grid laid out `width` wide that was `was` wide: none once the width has
/// changed, after which its value names another tile.
pub fn held_at_width(held: Option<(u64, f64)>, was: i32, width: i32) -> Option<(u64, f64)> {
    held.filter(|_| was == width)
}

/// The grid's margin in a window or content `width` wide at a text scale of
/// `text_scale`: 12 under 500 sp, else 18. A sp is a pixel at a scale of 1, as
/// libadwaita's breakpoints count it.
pub fn margin(width: i32, text_scale: f64) -> i32 {
    if f64::from(width) < 500.0 * text_scale {
        12
    } else {
        18
    }
}

/// The icon in the well of a folder tile.
pub fn folder_icon(kind: ChildKind) -> &'static str {
    match kind {
        ChildKind::Regular | ChildKind::Other => "collection-symbolic",
        ChildKind::Smart => "folder-loupe-symbolic",
        ChildKind::Tag => "tag-symbolic",
    }
}

/// The line under a folder tile's name: "86 items", none where the count is not known.
pub fn folder_count(count: Option<u64>) -> Option<String> {
    count.map(strings::count_items)
}

/// The thumbnail for a tile `side` application pixels wide at `scale`: the 256 px one
/// while the tile is at most 256 device pixels, the 512 px one above.
pub fn thumbnail_for(side: i32, scale: i32) -> ThumbnailSize {
    if side.saturating_mul(scale.max(1)) <= 256 {
        ThumbnailSize::Small
    } else {
        ThumbnailSize::Large
    }
}

/// The badge at a tile's bottom start, for what is not a still image.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Badge {
    pub icon: &'static str,
    /// The length or the page count; none for an animation.
    pub text: Option<String>,
}

/// The pages glyph, bundled (docs/design/gnome-screens.md, Icons).
pub const PAGES_ICON: &str = "pages-symbolic";

/// The badge of `item`: a video's and a sound's icon and length, several pages' glyph
/// and count, an animation's icon alone; none for a still image of one page.
pub fn badge(item: &GridItem) -> Option<Badge> {
    let length = || item.duration_ms.map(length);
    match item.kind {
        ItemKind::Video => Some(Badge {
            icon: "media-playback-start-symbolic",
            text: length(),
        }),
        ItemKind::Audio => Some(Badge {
            icon: "audio-x-generic-symbolic",
            text: length(),
        }),
        _ if item.page_count > 1 => Some(Badge {
            icon: PAGES_ICON,
            text: Some(item.page_count.to_string()),
        }),
        ItemKind::Animation => Some(Badge {
            icon: "media-playlist-repeat-symbolic",
            text: None,
        }),
        ItemKind::Image | ItemKind::Other => None,
    }
}

/// A length as `m:ss`, or `h:mm:ss` from an hour, in whole seconds.
pub fn length(ms: u64) -> String {
    let seconds = ms / 1000;
    let (hours, minutes, seconds) = (seconds / 3600, seconds / 60 % 60, seconds % 60);
    if hours > 0 {
        format!("{hours}:{minutes:02}:{seconds:02}")
    } else {
        format!("{minutes}:{seconds:02}")
    }
}

/// The icon in the well of an item with no thumbnail to show: its kind's, or
/// `image-missing-symbolic` when its thumbnail could not be had.
pub fn kind_icon(kind: ItemKind, failed: bool) -> &'static str {
    if failed {
        return "image-missing-symbolic";
    }
    match kind {
        ItemKind::Video => "video-x-generic-symbolic",
        ItemKind::Audio => "audio-x-generic-symbolic",
        ItemKind::Image | ItemKind::Animation => "image-x-generic-symbolic",
        // A kind from a newer library.
        ItemKind::Other => "image-missing-symbolic",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_step_one_at_a_time_and_stop_at_their_ends() {
        use TileSize::*;
        assert_eq!(Small.smaller(), None);
        assert_eq!(Small.larger(), Some(Medium));
        assert_eq!(Medium.smaller(), Some(Small));
        assert_eq!(Medium.larger(), Some(Large));
        assert_eq!(Large.smaller(), Some(Medium));
        assert_eq!(Large.larger(), Some(ExtraLarge));
        assert_eq!(ExtraLarge.smaller(), Some(Large));
        assert_eq!(ExtraLarge.larger(), None);
    }

    #[test]
    fn a_size_is_named_and_found_by_its_name() {
        let names: Vec<_> = TileSize::ALL.iter().map(|size| size.name()).collect();
        assert_eq!(names, ["small", "medium", "large", "extra-large"]);
        for size in TileSize::ALL {
            assert_eq!(TileSize::from_name(size.name()), Some(size));
        }
        assert_eq!(TileSize::from_name("huge"), None);
        assert_eq!(TileSize::from_name("Small"), None);
        assert_eq!(TileSize::from_name(""), None);
    }

    #[test]
    fn the_icons_grow_with_the_sizes() {
        let pixels: Vec<_> = TileSize::ALL
            .iter()
            .map(|size| size.icon_pixels())
            .collect();
        assert_eq!(pixels, [10, 14, 18, 22]);
    }

    const SIZES: [TileSize; 4] = [
        TileSize::Small,
        TileSize::Medium,
        TileSize::Large,
        TileSize::ExtraLarge,
    ];

    /// The grid's width inside its margins in a window `window` wide, with the sidebar
    /// beside the content over 700: a quarter of the window, from 180 to 280.
    fn grid_width(window: i32) -> i32 {
        let sidebar = if window > 700 {
            (window / 4).clamp(180, 280)
        } else {
            0
        };
        let content = window - sidebar;
        content - 2 * margin(window, 1.0)
    }

    fn row(window: i32) -> Vec<u32> {
        SIZES
            .iter()
            .map(|size| columns(grid_width(window), *size))
            .collect()
    }

    #[test]
    fn columns_follow_the_table_of_gnome_screens() {
        assert_eq!(row(360), [3, 2, 2, 1]);
        assert_eq!(row(620), [5, 3, 3, 2]);
        assert_eq!(row(1200), [7, 5, 4, 3]);
        assert_eq!(row(3440), [23, 16, 12, 8]);
    }

    #[test]
    fn the_details_beside_the_grid_shrink_its_tiles_and_move_none() {
        // At 1200 the sidebar takes 280 of it, and the details 320 of the rest.
        let (full, beside) = (920, 600);
        let medium = fit(full, full, TileSize::Medium, 1.0);
        assert_eq!(
            medium,
            Fit {
                margin: 18,
                columns: 5,
                side: 167,
                full_side: 167
            }
        );
        let shrunk = fit(beside, full, TileSize::Medium, 1.0);
        assert_eq!(
            shrunk,
            Fit {
                margin: 18,
                columns: 5,
                side: 103,
                full_side: 167
            }
        );
        // Every width of the slide, and every size.
        for size in SIZES {
            let columns = fit(full, full, size, 1.0).columns;
            for width in beside..=full {
                let fit = fit(width, full, size, 1.0);
                assert_eq!(fit.columns, columns, "{width} {size:?}");
                assert_eq!(fit.margin, 18, "{width} {size:?}");
            }
        }
    }

    #[test]
    fn a_grid_with_nothing_beside_it_is_laid_out_as_before() {
        for size in SIZES {
            for width in [360, 499, 500, 920, 3160] {
                let margin = margin(width, 1.0);
                let n = columns(width - 2 * margin, size);
                let side = (width - 2 * margin + GAP) / n as i32 - GAP;
                let fit = fit(width, width, size, 1.0);
                assert_eq!((fit.margin, fit.columns), (margin, n), "{width} {size:?}");
                assert_eq!((fit.side, fit.full_side), (side, side), "{width} {size:?}");
            }
        }
    }

    #[test]
    fn the_row_at_the_top_stays_by_the_same_part_of_it() {
        // 100 rows of 180, scrolled a quarter into the 21st.
        let above = rows_above(3645.0, 18_000.0, 100);
        assert_eq!(above, 20.25);
        // The rows shrink to 116.
        assert_eq!(scroll_to_rows(above, 11_600.0, 600.0, 100), 2349.0);
        assert_eq!(scroll_to_rows(above, 18_000.0, 600.0, 100), 3645.0);
        // At the end, as far as the grid reaches.
        assert_eq!(scroll_to_rows(99.0, 11_600.0, 600.0, 100), 11_000.0);
        // A grid that fits, or has nothing.
        assert_eq!(scroll_to_rows(2.0, 500.0, 600.0, 4), 0.0);
        assert_eq!(rows_above(0.0, 0.0, 0), 0.0);
        assert_eq!(scroll_to_rows(0.0, 0.0, 600.0, 0), 0.0);
    }

    #[test]
    fn a_position_handed_back_a_pixel_lower_is_no_scroll() {
        // What was set, cut to a whole pixel, and the pixel GTK loses near the top.
        assert!(!scrolled(72.0, 72.75));
        assert!(!scrolled(166.0, 167.0));
        assert!(!scrolled(167.0, 167.0));
        assert!(scrolled(165.0, 167.0));
        assert!(scrolled(169.0, 167.0));
    }

    #[test]
    fn a_row_kept_in_view_moves_the_view_no_further_than_it_must() {
        // 100 rows of 150, 600 of them in view.
        let keep = |value, row| keep_row_in_view(value, row, 15_000.0, 600.0, 100);
        assert_eq!(keep(0.0, 2), 0.0);
        // Below the view: its foot comes to the view's.
        assert_eq!(keep(0.0, 4), 150.0);
        // Above it: its top comes to the view's.
        assert_eq!(keep(900.0, 3), 450.0);
        // A row higher than the view shows its top.
        assert_eq!(keep_row_in_view(0.0, 3, 15_000.0, 100.0, 100), 450.0);
        assert_eq!(keep_row_in_view(0.0, 0, 0.0, 600.0, 0), 0.0);
    }

    #[test]
    fn a_folder_tile_too_small_for_its_count_shows_a_smaller_icon_and_its_name() {
        let fit = |side| folder_fit(side, 1.0);
        let shows = |icon, count| FolderFit { icon, count };
        // The icon, the name and the count are 91 high.
        assert_eq!(fit(192), shows(48, true));
        assert_eq!(fit(91), shows(48, true));
        assert_eq!(fit(90), shows(32, false));
        assert_eq!(fit(68), shows(32, false));
        assert_eq!(fit(63), shows(32, false));
        assert_eq!(fit(62), shows(24, false));
        assert_eq!(fit(55), shows(24, false));
        assert_eq!(fit(54), shows(16, false));
        assert_eq!(fit(20), shows(16, false));
        // Larger text takes more room.
        assert_eq!(folder_fit(100, 1.5), shows(32, false));
        assert_eq!(folder_fit(109, 1.5), shows(48, true));
    }

    #[test]
    fn a_change_of_size_holds_its_tile_until_the_person_scrolls() {
        let held = Some((48, 960.0));
        assert_eq!(tile_to_keep(held, 960.0, || 40), 48);
        assert_eq!(tile_to_keep(held, 960.2, || 40), 48);
        assert_eq!(tile_to_keep(held, 1200.0, || 40), 40);
        assert_eq!(tile_to_keep(None, 960.0, || 40), 40);
    }

    #[test]
    fn a_tile_never_grows_past_its_size() {
        for size in SIZES {
            for width in 1..2000 {
                let n = columns(width, size) as i32;
                assert!(n >= 1);
                // Each tile's side once the gaps are shared out.
                let side = (width + GAP) / n - GAP;
                assert!(side <= size.side(), "{width} {size:?}");
                if n > 1 {
                    // One column fewer would be too wide.
                    let wider = f64::from(width + GAP) / f64::from(n - 1) - f64::from(GAP);
                    assert!(wider > f64::from(size.side()), "{width} {size:?}");
                }
            }
        }
        assert_eq!(columns(0, TileSize::Small), 1);
    }

    #[test]
    fn the_grid_starts_at_medium() {
        assert_eq!(TileSize::default(), TileSize::Medium);
        let sides: Vec<_> = SIZES.iter().map(|size| size.side()).collect();
        assert_eq!(sides, [128, 192, 256, 384]);
    }

    #[test]
    fn the_margin_narrows_under_500() {
        assert_eq!(margin(499, 1.0), 12);
        assert_eq!(margin(500, 1.0), 18);
    }

    #[test]
    fn the_margin_breakpoint_scales_with_the_text() {
        // At 150% the breakpoint is 750 px.
        assert_eq!(margin(749, 1.5), 12);
        assert_eq!(margin(750, 1.5), 18);
        assert_eq!(margin(500, 1.5), 12);
    }

    #[test]
    fn each_kind_of_child_has_its_icon() {
        assert_eq!(folder_icon(ChildKind::Regular), "collection-symbolic");
        assert_eq!(folder_icon(ChildKind::Other), "collection-symbolic");
        assert_eq!(folder_icon(ChildKind::Smart), "folder-loupe-symbolic");
        assert_eq!(folder_icon(ChildKind::Tag), "tag-symbolic");
    }

    #[test]
    fn a_folder_counts_its_items_when_it_knows() {
        assert_eq!(folder_count(None), None);
        assert_eq!(folder_count(Some(0)).as_deref(), Some("0 items"));
        assert_eq!(folder_count(Some(1)).as_deref(), Some("1 item"));
        assert_eq!(folder_count(Some(86)).as_deref(), Some("86 items"));
    }

    #[test]
    fn the_large_thumbnail_is_for_tiles_over_256_device_pixels() {
        assert_eq!(thumbnail_for(192, 1), ThumbnailSize::Small);
        assert_eq!(thumbnail_for(256, 1), ThumbnailSize::Small);
        assert_eq!(thumbnail_for(257, 1), ThumbnailSize::Large);
        assert_eq!(thumbnail_for(384, 1), ThumbnailSize::Large);
        assert_eq!(thumbnail_for(128, 2), ThumbnailSize::Small);
        assert_eq!(thumbnail_for(129, 2), ThumbnailSize::Large);
        assert_eq!(thumbnail_for(192, 2), ThumbnailSize::Large);
    }

    fn item(kind: ItemKind, duration_ms: Option<u64>, page_count: u32) -> GridItem {
        GridItem {
            id: "i".to_owned(),
            kind,
            title: None,
            duration_ms,
            page_count,
            has_original: false,
            sensitive: false,
            thumbnail: None,
            sort_value: None,
        }
    }

    fn shown(badge: Option<Badge>) -> Option<(&'static str, Option<String>)> {
        badge.map(|badge| (badge.icon, badge.text))
    }

    #[test]
    fn each_kind_has_its_badge() {
        assert_eq!(shown(badge(&item(ItemKind::Image, None, 1))), None);
        assert_eq!(shown(badge(&item(ItemKind::Other, None, 1))), None);
        assert_eq!(
            shown(badge(&item(ItemKind::Video, Some(83_000), 1))),
            Some(("media-playback-start-symbolic", Some("1:23".to_owned())))
        );
        assert_eq!(
            shown(badge(&item(ItemKind::Audio, Some(3_725_400), 1))),
            Some(("audio-x-generic-symbolic", Some("1:02:05".to_owned())))
        );
        assert_eq!(
            shown(badge(&item(ItemKind::Video, None, 1))),
            Some(("media-playback-start-symbolic", None))
        );
        assert_eq!(
            shown(badge(&item(ItemKind::Image, None, 12))),
            Some(("pages-symbolic", Some("12".to_owned())))
        );
        assert_eq!(
            shown(badge(&item(ItemKind::Animation, None, 1))),
            Some(("media-playlist-repeat-symbolic", None))
        );
    }

    #[test]
    fn a_length_is_minutes_and_seconds_or_hours_too() {
        assert_eq!(length(0), "0:00");
        assert_eq!(length(999), "0:00");
        assert_eq!(length(5_000), "0:05");
        assert_eq!(length(59_999), "0:59");
        assert_eq!(length(600_000), "10:00");
        assert_eq!(length(3_599_000), "59:59");
        assert_eq!(length(3_600_000), "1:00:00");
        assert_eq!(length(36_061_000), "10:01:01");
    }

    #[test]
    fn a_tile_without_a_thumbnail_shows_its_kind() {
        assert_eq!(
            kind_icon(ItemKind::Image, false),
            "image-x-generic-symbolic"
        );
        assert_eq!(
            kind_icon(ItemKind::Video, false),
            "video-x-generic-symbolic"
        );
        assert_eq!(
            kind_icon(ItemKind::Audio, false),
            "audio-x-generic-symbolic"
        );
        assert_eq!(kind_icon(ItemKind::Video, true), "image-missing-symbolic");
    }

    #[test]
    fn an_item_of_another_kind_shows_the_missing_image_icon() {
        assert_eq!(kind_icon(ItemKind::Other, false), "image-missing-symbolic");
        assert_eq!(kind_icon(ItemKind::Other, true), "image-missing-symbolic");
    }
}
