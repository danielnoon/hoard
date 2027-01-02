//! The app's own settings: a GLib key file (docs/design/gnome.md, Settings).

use std::path::PathBuf;

use gtk::glib;

use crate::grid::layout::TileSize;
use crate::viewer::wheel::ScrollWheel;

/// The window's smallest size: a width or height under it is not a size anyone kept.
const MIN_WIDTH: i32 = 360;
const MIN_HEIGHT: i32 = 294;

/// The most a window's width or height may be: a larger one is not a size anyone kept.
const MAX_SIDE: i32 = 32768;

/// The largest settings file that is read, in bytes.
const MAX_FILE: u64 = 64 * 1024;

const GROUP: &str = "window";
const VIEW: &str = "view";
const BACKGROUND: &str = "background";
const SHARING: &str = "sharing";
const VIEWER: &str = "viewer";
const SELECTION: &str = "selection";
const PLAYBACK: &str = "playback";
/// The development copy's own group.
const DEVEL: &str = "devel";

/// The window's size and whether it was maximised.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WindowSize {
    pub width: i32,
    pub height: i32,
    pub maximized: bool,
}

impl Default for WindowSize {
    fn default() -> WindowSize {
        WindowSize {
            width: 1200,
            height: 760,
            maximized: false,
        }
    }
}

/// Whether the app keeps running with its window closed, and starts at login.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Background {
    /// Run in Background: closing the window hides the app.
    pub run: bool,
    /// Start at Login: the app starts without a window when the user logs in.
    pub at_login: bool,
}

impl Default for Background {
    fn default() -> Background {
        Background {
            run: true,
            at_login: false,
        }
    }
}

/// The settings file, read once and written whole at each change.
pub struct Settings {
    path: PathBuf,
    /// The file as loaded, with what this build does not know: each write starts from it.
    keys: glib::KeyFile,
    window: WindowSize,
    background: Background,
    /// Whether the person left sharing on the network on.
    sharing: bool,
    tile_size: TileSize,
    /// Whether the viewer's details are open.
    viewer_details: bool,
    /// Whether the details of a selection are shown while items are being selected.
    selection_details: bool,
    /// Whether a video or a sound plays again from its start when it ends.
    playback_repeat: bool,
    /// What the viewer's plain scroll wheel does.
    scroll_wheel: ScrollWheel,
}

impl Settings {
    /// Reads `path`; a file that is missing, too large, cannot be read or cannot be
    /// parsed gives the defaults.
    pub fn load(path: PathBuf) -> Settings {
        let keys = load_keys(&path);
        Settings {
            window: read_window(&keys).unwrap_or_default(),
            background: read_background(&keys),
            sharing: keys.boolean(SHARING, "on").unwrap_or(false),
            tile_size: read_tile_size(&keys),
            viewer_details: keys.boolean(VIEWER, "details").unwrap_or(false),
            selection_details: keys.boolean(SELECTION, "details").unwrap_or(false),
            playback_repeat: keys.boolean(PLAYBACK, "repeat").unwrap_or(false),
            scroll_wheel: read_scroll_wheel(&keys),
            path,
            keys,
        }
    }

    pub fn background(&self) -> Background {
        self.background
    }

    /// Keeps `background` and writes the file.
    pub fn set_background(&mut self, background: Background) -> std::io::Result<()> {
        self.background = background;
        self.keys
            .set_boolean(BACKGROUND, "run-in-background", background.run);
        self.keys
            .set_boolean(BACKGROUND, "start-at-login", background.at_login);
        self.write()
    }

    /// Whether sharing on the network is remembered as on; off in a new install.
    pub fn sharing(&self) -> bool {
        self.sharing
    }

    /// Keeps `on` and writes the file.
    pub fn set_sharing(&mut self, on: bool) -> std::io::Result<()> {
        self.sharing = on;
        self.keys.set_boolean(SHARING, "on", on);
        self.write()
    }

    pub fn window(&self) -> WindowSize {
        self.window
    }

    /// Keeps `size` and writes the file.
    pub fn set_window(&mut self, size: WindowSize) -> std::io::Result<()> {
        self.window = size;
        self.keys.set_integer(GROUP, "width", size.width);
        self.keys.set_integer(GROUP, "height", size.height);
        self.keys.set_boolean(GROUP, "maximized", size.maximized);
        self.write()
    }

    /// The tile size of the grids; medium in a new install.
    pub fn tile_size(&self) -> TileSize {
        self.tile_size
    }

    /// Keeps `size` and writes the file.
    pub fn set_tile_size(&mut self, size: TileSize) -> std::io::Result<()> {
        self.tile_size = size;
        self.keys.set_string(VIEW, "tile-size", size.name());
        self.write()
    }

    /// Whether the viewer's details are left open; off in a new install.
    pub fn viewer_details(&self) -> bool {
        self.viewer_details
    }

    /// Keeps `on` and writes the file.
    pub fn set_viewer_details(&mut self, on: bool) -> std::io::Result<()> {
        self.viewer_details = on;
        self.keys.set_boolean(VIEWER, "details", on);
        self.write()
    }

    /// Whether the details of a selection are left shown; off in a new install.
    pub fn selection_details(&self) -> bool {
        self.selection_details
    }

    /// Keeps `on` and writes the file.
    pub fn set_selection_details(&mut self, on: bool) -> std::io::Result<()> {
        self.selection_details = on;
        self.keys.set_boolean(SELECTION, "details", on);
        self.write()
    }

    /// The id of the item that was open in the viewer when the development copy quit.
    pub fn devel_item(&self) -> Option<String> {
        self.keys
            .string(DEVEL, "item")
            .ok()
            .map(|text| text.to_string())
            .filter(|text| !text.is_empty())
    }

    /// Keeps `item`, or removes the key for none, and writes the file.
    pub fn set_devel_item(&mut self, item: Option<&str>) -> std::io::Result<()> {
        match item {
            Some(id) => self.keys.set_string(DEVEL, "item", id),
            None => {
                let _ = self.keys.remove_key(DEVEL, "item");
            }
        }
        self.write()
    }

    /// Whether Repeat is on in the viewer's playback menu; off in a new install.
    pub fn playback_repeat(&self) -> bool {
        self.playback_repeat
    }

    /// Keeps `on` and writes the file.
    pub fn set_playback_repeat(&mut self, on: bool) -> std::io::Result<()> {
        self.playback_repeat = on;
        self.keys.set_boolean(PLAYBACK, "repeat", on);
        self.write()
    }

    /// What the viewer's plain scroll wheel does; previous and next item in a new install.
    pub fn scroll_wheel(&self) -> ScrollWheel {
        self.scroll_wheel
    }

    /// Keeps `mode` and writes the file.
    pub fn set_scroll_wheel(&mut self, mode: ScrollWheel) -> std::io::Result<()> {
        self.scroll_wheel = mode;
        self.keys.set_string(VIEWER, "scroll-wheel", mode.name());
        self.write()
    }

    /// Writes the key file through a temporary file, synced and renamed over the file
    /// (`g_file_set_contents`).
    fn write(&self) -> std::io::Result<()> {
        if let Some(dir) = self.path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        self.keys
            .save_to_file(&self.path)
            .map_err(|error| std::io::Error::other(error.message().to_owned()))
    }
}

/// The key file at `path`: an empty one when it is not a regular file, is over `MAX_FILE`,
/// is missing, cannot be read or cannot be parsed. At most `MAX_FILE + 1` bytes are read.
fn load_keys(path: &std::path::Path) -> glib::KeyFile {
    use std::io::Read;
    let keys = glib::KeyFile::new();
    let Some(data) = std::fs::metadata(path)
        .ok()
        .filter(|meta| meta.is_file() && meta.len() <= MAX_FILE)
        .and_then(|_| std::fs::File::open(path).ok())
        .and_then(|file| {
            let mut data = Vec::new();
            file.take(MAX_FILE + 1).read_to_end(&mut data).ok()?;
            (data.len() as u64 <= MAX_FILE).then_some(data)
        })
    else {
        return keys;
    };
    if keys
        .load_from_bytes(
            &glib::Bytes::from_owned(data),
            glib::KeyFileFlags::KEEP_COMMENTS,
        )
        .is_err()
    {
        return glib::KeyFile::new();
    }
    keys
}

/// Each key that is missing or cannot be parsed gives its default.
fn read_background(keys: &glib::KeyFile) -> Background {
    let default = Background::default();
    Background {
        run: keys
            .boolean(BACKGROUND, "run-in-background")
            .unwrap_or(default.run),
        at_login: keys
            .boolean(BACKGROUND, "start-at-login")
            .unwrap_or(default.at_login),
    }
}

/// A missing or unknown value is medium.
fn read_tile_size(keys: &glib::KeyFile) -> TileSize {
    keys.string(VIEW, "tile-size")
        .ok()
        .and_then(|text| TileSize::from_name(text.as_str()))
        .unwrap_or_default()
}

/// A missing or unknown value is previous and next item.
fn read_scroll_wheel(keys: &glib::KeyFile) -> ScrollWheel {
    keys.string(VIEWER, "scroll-wheel")
        .ok()
        .and_then(|text| ScrollWheel::from_name(text.as_str()))
        .unwrap_or_default()
}

fn read_window(keys: &glib::KeyFile) -> Option<WindowSize> {
    let width = keys.integer(GROUP, "width").ok()?;
    let height = keys.integer(GROUP, "height").ok()?;
    let maximized = keys.boolean(GROUP, "maximized").unwrap_or(false);
    if !(MIN_WIDTH..=MAX_SIDE).contains(&width) || !(MIN_HEIGHT..=MAX_SIDE).contains(&height) {
        return None;
    }
    Some(WindowSize {
        width,
        height,
        maximized,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An empty directory for the test `name`.
    fn dir(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("hoard-settings-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn a_missing_file_gives_the_defaults() {
        let dir = dir("missing");
        let settings = Settings::load(dir.join("settings.ini"));
        assert_eq!(settings.window(), WindowSize::default());
        assert_eq!(
            WindowSize::default(),
            WindowSize {
                width: 1200,
                height: 760,
                maximized: false
            }
        );
    }

    #[test]
    fn an_unreadable_or_garbled_file_gives_the_defaults() {
        let dir = dir("garbled");
        // A directory cannot be read as a file.
        assert_eq!(Settings::load(dir.clone()).window(), WindowSize::default());
        let path = dir.join("settings.ini");
        std::fs::write(&path, "this is [not a key file\n\u{0}\u{1}").unwrap();
        assert_eq!(Settings::load(path.clone()).window(), WindowSize::default());
        std::fs::write(&path, "[window]\nwidth=wide\nheight=760\n").unwrap();
        assert_eq!(Settings::load(path.clone()).window(), WindowSize::default());
        std::fs::write(&path, "[window]\nwidth=100\nheight=100\nmaximized=true\n").unwrap();
        assert_eq!(Settings::load(path).window(), WindowSize::default());
    }

    #[test]
    fn what_is_written_reads_back() {
        let dir = dir("roundtrip");
        let path = dir.join("hoard").join("settings.ini");
        let size = WindowSize {
            width: 900,
            height: 500,
            maximized: true,
        };
        let mut settings = Settings::load(path.clone());
        settings.set_window(size).unwrap();
        assert_eq!(settings.window(), size);
        assert_eq!(Settings::load(path).window(), size);
    }

    #[test]
    fn writing_goes_through_a_temporary_that_is_not_left() {
        let dir = dir("temporary");
        let path = dir.join("settings.ini");
        let mut settings = Settings::load(path.clone());
        settings.set_window(WindowSize::default()).unwrap();
        settings
            .set_window(WindowSize {
                width: 800,
                height: 600,
                maximized: false,
            })
            .unwrap();
        let names: Vec<_> = std::fs::read_dir(&dir)
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        assert_eq!(names, ["settings.ini"]);
    }

    #[test]
    fn the_background_keys_default_to_run_on_and_login_off() {
        let dir = dir("background-defaults");
        let path = dir.join("settings.ini");
        let expected = Background {
            run: true,
            at_login: false,
        };
        assert_eq!(Settings::load(path.clone()).background(), expected);
        std::fs::write(&path, "[background]\nrun-in-background=maybe\n").unwrap();
        assert_eq!(Settings::load(path.clone()).background(), expected);
        std::fs::write(&path, "[background]\nstart-at-login=true\n").unwrap();
        let read = Settings::load(path).background();
        assert!(read.run && read.at_login);
    }

    #[test]
    fn the_background_keys_read_back_and_each_group_keeps_the_other() {
        let dir = dir("background-roundtrip");
        let path = dir.join("settings.ini");
        let background = Background {
            run: false,
            at_login: true,
        };
        let size = WindowSize {
            width: 900,
            height: 500,
            maximized: true,
        };
        let mut settings = Settings::load(path.clone());
        settings.set_background(background).unwrap();
        assert_eq!(Settings::load(path.clone()).window(), WindowSize::default());
        settings.set_window(size).unwrap();
        let read = Settings::load(path.clone());
        assert_eq!(read.background(), background);
        assert_eq!(read.window(), size);
        let mut settings = Settings::load(path.clone());
        settings.set_background(Background::default()).unwrap();
        let read = Settings::load(path);
        assert_eq!(read.window(), size);
        assert_eq!(read.background(), Background::default());
    }

    #[test]
    fn sharing_defaults_to_off_and_reads_back_beside_the_other_groups() {
        let dir = dir("sharing");
        let path = dir.join("settings.ini");
        assert!(!Settings::load(path.clone()).sharing());
        std::fs::write(&path, "[sharing]\non=maybe\n").unwrap();
        assert!(!Settings::load(path.clone()).sharing());
        let background = Background {
            run: false,
            at_login: true,
        };
        let mut settings = Settings::load(path.clone());
        settings.set_background(background).unwrap();
        settings.set_sharing(true).unwrap();
        let read = Settings::load(path.clone());
        assert!(read.sharing());
        assert_eq!(read.background(), background);
        let mut settings = Settings::load(path.clone());
        settings.set_background(Background::default()).unwrap();
        assert!(Settings::load(path.clone()).sharing());
        settings.set_sharing(false).unwrap();
        assert!(!Settings::load(path).sharing());
    }

    #[test]
    fn the_tile_size_defaults_to_medium_and_reads_back_beside_the_other_groups() {
        let dir = dir("tile-size");
        let path = dir.join("settings.ini");
        assert_eq!(Settings::load(path.clone()).tile_size(), TileSize::Medium);
        for text in ["huge", "", "Large"] {
            std::fs::write(&path, format!("[view]\ntile-size={text}\n")).unwrap();
            assert_eq!(Settings::load(path.clone()).tile_size(), TileSize::Medium);
        }
        std::fs::write(&path, "[view]\ntile-size=extra-large\n").unwrap();
        assert_eq!(
            Settings::load(path.clone()).tile_size(),
            TileSize::ExtraLarge
        );
        let size = WindowSize {
            width: 900,
            height: 500,
            maximized: true,
        };
        let mut settings = Settings::load(path.clone());
        settings.set_window(size).unwrap();
        settings.set_sharing(true).unwrap();
        settings.set_tile_size(TileSize::Small).unwrap();
        let read = Settings::load(path.clone());
        assert_eq!(read.tile_size(), TileSize::Small);
        assert_eq!(read.window(), size);
        assert!(read.sharing());
        let mut settings = read;
        settings.set_window(WindowSize::default()).unwrap();
        assert_eq!(Settings::load(path).tile_size(), TileSize::Small);
    }

    #[test]
    fn the_scroll_wheel_defaults_to_items_and_reads_back_beside_the_other_keys() {
        let dir = dir("scroll-wheel");
        let path = dir.join("settings.ini");
        assert_eq!(
            Settings::load(path.clone()).scroll_wheel(),
            ScrollWheel::Items
        );
        for text in ["huge", "", "Zoom"] {
            std::fs::write(&path, format!("[viewer]\nscroll-wheel={text}\n")).unwrap();
            assert_eq!(
                Settings::load(path.clone()).scroll_wheel(),
                ScrollWheel::Items
            );
        }
        std::fs::write(&path, "[viewer]\ndetails=true\n[view]\ntile-size=small\n").unwrap();
        let mut settings = Settings::load(path.clone());
        settings.set_scroll_wheel(ScrollWheel::Zoom).unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains("scroll-wheel=zoom"), "{text}");
        let read = Settings::load(path);
        assert_eq!(read.scroll_wheel(), ScrollWheel::Zoom);
        assert!(read.viewer_details());
        assert_eq!(read.tile_size(), TileSize::Small);
    }

    #[test]
    fn the_viewers_details_default_to_closed_and_read_back_beside_the_other_groups() {
        let dir = dir("viewer-details");
        let path = dir.join("settings.ini");
        assert!(!Settings::load(path.clone()).viewer_details());
        std::fs::write(&path, "[viewer]\ndetails=maybe\n").unwrap();
        assert!(!Settings::load(path.clone()).viewer_details());
        let mut settings = Settings::load(path.clone());
        settings.set_tile_size(TileSize::Small).unwrap();
        settings.set_viewer_details(true).unwrap();
        let read = Settings::load(path.clone());
        assert!(read.viewer_details());
        assert_eq!(read.tile_size(), TileSize::Small);
        let mut settings = read;
        settings.set_sharing(true).unwrap();
        assert!(Settings::load(path.clone()).viewer_details());
        settings.set_viewer_details(false).unwrap();
        let read = Settings::load(path);
        assert!(!read.viewer_details());
        assert!(read.sharing());
    }

    #[test]
    fn a_selections_details_default_to_off_and_read_back_beside_the_other_groups() {
        let dir = dir("selection-details");
        let path = dir.join("settings.ini");
        assert!(!Settings::load(path.clone()).selection_details());
        std::fs::write(&path, "[selection]\ndetails=maybe\n").unwrap();
        assert!(!Settings::load(path.clone()).selection_details());
        let mut settings = Settings::load(path.clone());
        settings.set_viewer_details(true).unwrap();
        settings.set_selection_details(true).unwrap();
        let read = Settings::load(path.clone());
        assert!(read.selection_details());
        assert!(read.viewer_details());
        let mut settings = read;
        settings.set_tile_size(TileSize::Small).unwrap();
        assert!(Settings::load(path.clone()).selection_details());
        settings.set_selection_details(false).unwrap();
        let read = Settings::load(path);
        assert!(!read.selection_details());
        assert!(read.viewer_details());
        assert_eq!(read.tile_size(), TileSize::Small);
    }

    #[test]
    fn repeat_defaults_to_off_and_reads_back_beside_the_other_groups() {
        let dir = dir("playback-repeat");
        let path = dir.join("settings.ini");
        assert!(!Settings::load(path.clone()).playback_repeat());
        std::fs::write(&path, "[playback]\nrepeat=maybe\n").unwrap();
        assert!(!Settings::load(path.clone()).playback_repeat());
        let mut settings = Settings::load(path.clone());
        settings.set_viewer_details(true).unwrap();
        settings.set_playback_repeat(true).unwrap();
        let read = Settings::load(path.clone());
        assert!(read.playback_repeat());
        assert!(read.viewer_details());
        let mut settings = read;
        settings.set_tile_size(TileSize::Large).unwrap();
        assert!(Settings::load(path.clone()).playback_repeat());
        settings.set_playback_repeat(false).unwrap();
        let read = Settings::load(path);
        assert!(!read.playback_repeat());
        assert_eq!(read.tile_size(), TileSize::Large);
    }

    #[test]
    fn the_development_items_reads_back_beside_the_other_groups() {
        let dir = dir("devel-item");
        let path = dir.join("settings.ini");
        assert_eq!(Settings::load(path.clone()).devel_item(), None);
        std::fs::write(&path, "[devel]\nitem=\n").unwrap();
        assert_eq!(Settings::load(path.clone()).devel_item(), None);
        let mut settings = Settings::load(path.clone());
        settings.set_viewer_details(true).unwrap();
        settings.set_devel_item(Some("abc123")).unwrap();
        let read = Settings::load(path.clone());
        assert_eq!(read.devel_item().as_deref(), Some("abc123"));
        assert!(read.viewer_details());
        let mut settings = read;
        settings.set_tile_size(TileSize::Large).unwrap();
        assert_eq!(
            Settings::load(path.clone()).devel_item().as_deref(),
            Some("abc123")
        );
        settings.set_devel_item(None).unwrap();
        let read = Settings::load(path);
        assert_eq!(read.devel_item(), None);
        assert!(read.viewer_details());
        assert_eq!(read.tile_size(), TileSize::Large);
    }

    #[test]
    fn a_file_over_the_limit_gives_the_defaults() {
        let dir = dir("oversized");
        let path = dir.join("settings.ini");
        let mut text = String::from("[window]\nwidth=900\nheight=500\n[view]\ntile-size=large\n");
        text.push_str(&"# padding\n".repeat(7000));
        assert!(text.len() as u64 > MAX_FILE);
        std::fs::write(&path, text).unwrap();
        let settings = Settings::load(path);
        assert_eq!(settings.window(), WindowSize::default());
        assert_eq!(settings.tile_size(), TileSize::Medium);
    }

    #[test]
    fn a_side_over_the_limit_gives_the_default_size() {
        let dir = dir("huge-side");
        let path = dir.join("settings.ini");
        std::fs::write(&path, "[window]\nwidth=2147483647\nheight=500\n").unwrap();
        assert_eq!(Settings::load(path.clone()).window(), WindowSize::default());
        std::fs::write(&path, "[window]\nwidth=900\nheight=32769\n").unwrap();
        assert_eq!(Settings::load(path.clone()).window(), WindowSize::default());
        std::fs::write(&path, "[window]\nwidth=32768\nheight=32768\n").unwrap();
        assert_eq!(Settings::load(path).window().width, 32768);
    }

    #[test]
    fn a_group_or_key_this_build_does_not_know_is_kept() {
        let dir = dir("unknown");
        let path = dir.join("settings.ini");
        std::fs::write(
            &path,
            "[future]\nthing=yes\n\n[window]\nwidth=900\nheight=500\nsplit=3\n",
        )
        .unwrap();
        let mut settings = Settings::load(path.clone());
        settings.set_window(WindowSize::default()).unwrap();
        settings.set_background(Background::default()).unwrap();
        settings.set_sharing(true).unwrap();
        settings.set_tile_size(TileSize::Large).unwrap();
        let keys = glib::KeyFile::new();
        keys.load_from_file(&path, glib::KeyFileFlags::NONE)
            .unwrap();
        assert_eq!(keys.string("future", "thing").unwrap().as_str(), "yes");
        assert_eq!(keys.string(GROUP, "split").unwrap().as_str(), "3");
        assert_eq!(keys.string(VIEW, "tile-size").unwrap().as_str(), "large");
    }

    #[test]
    fn only_a_regular_file_is_read() {
        let dir = dir("regular");
        let path = dir.join("settings.ini");
        // A directory, and a FIFO, which would block a read, give the defaults.
        std::fs::create_dir(&path).unwrap();
        assert_eq!(Settings::load(path.clone()).tile_size(), TileSize::Medium);
        std::fs::remove_dir(&path).unwrap();
        let made = std::process::Command::new("mkfifo").arg(&path).status();
        if made.is_ok_and(|status| status.success()) {
            assert_eq!(Settings::load(path.clone()).tile_size(), TileSize::Medium);
            std::fs::remove_file(&path).unwrap();
        }
        // A symlink to a regular file is followed.
        let real = dir.join("real.ini");
        std::fs::write(&real, "[view]\ntile-size=large\n").unwrap();
        std::os::unix::fs::symlink(&real, &path).unwrap();
        assert_eq!(Settings::load(path).tile_size(), TileSize::Large);
    }

    #[test]
    fn a_comment_written_by_hand_survives_a_write() {
        let dir = dir("comment");
        let path = dir.join("settings.ini");
        std::fs::write(&path, "# mine\n[window]\nwidth=900\nheight=500\n").unwrap();
        let mut settings = Settings::load(path.clone());
        settings.set_tile_size(TileSize::Large).unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains("# mine"), "{text}");
    }

    #[test]
    fn a_failed_write_keeps_the_value_and_the_next_write_carries_it() {
        let dir = dir("failed");
        // The settings file's parent is a file, so the directory cannot be made.
        let blocker = dir.join("blocker");
        std::fs::write(&blocker, "").unwrap();
        let path = blocker.join("settings.ini");
        let mut settings = Settings::load(path);
        assert!(settings.set_tile_size(TileSize::Small).is_err());
        assert_eq!(settings.tile_size(), TileSize::Small);
        // Now the place is writable.
        settings.path = dir.join("ok").join("settings.ini");
        settings.set_sharing(true).unwrap();
        let read = Settings::load(settings.path.clone());
        assert_eq!(read.tile_size(), TileSize::Small);
        assert!(read.sharing());
    }
}
