//! The app's own settings: a GLib key file (docs/design/gnome.md, Settings).

use std::path::PathBuf;

use gtk::glib;

/// The window's smallest size: a width or height under it is not a size anyone kept.
const MIN_WIDTH: i32 = 360;
const MIN_HEIGHT: i32 = 294;

const GROUP: &str = "window";
const BACKGROUND: &str = "background";
const SHARING: &str = "sharing";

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
    window: WindowSize,
    background: Background,
    /// Whether the person left sharing on the network on.
    sharing: bool,
}

impl Settings {
    /// Reads `path`; a file that is missing, cannot be read or cannot be parsed gives the
    /// defaults.
    pub fn load(path: PathBuf) -> Settings {
        let window = read_window(&path).unwrap_or_default();
        let background = read_background(&path);
        let sharing = read_sharing(&path);
        Settings {
            path,
            window,
            background,
            sharing,
        }
    }

    pub fn background(&self) -> Background {
        self.background
    }

    /// Keeps `background` and writes the file.
    pub fn set_background(&mut self, background: Background) -> std::io::Result<()> {
        self.background = background;
        self.write()
    }

    /// Whether sharing on the network is remembered as on; off in a new install.
    pub fn sharing(&self) -> bool {
        self.sharing
    }

    /// Keeps `on` and writes the file.
    pub fn set_sharing(&mut self, on: bool) -> std::io::Result<()> {
        self.sharing = on;
        self.write()
    }

    pub fn window(&self) -> WindowSize {
        self.window
    }

    /// Keeps `size` and writes the file.
    pub fn set_window(&mut self, size: WindowSize) -> std::io::Result<()> {
        self.window = size;
        self.write()
    }

    /// Writes each group, through a temporary file renamed over the file.
    fn write(&self) -> std::io::Result<()> {
        let keys = glib::KeyFile::new();
        keys.set_integer(GROUP, "width", self.window.width);
        keys.set_integer(GROUP, "height", self.window.height);
        keys.set_boolean(GROUP, "maximized", self.window.maximized);
        keys.set_boolean(BACKGROUND, "run-in-background", self.background.run);
        keys.set_boolean(BACKGROUND, "start-at-login", self.background.at_login);
        keys.set_boolean(SHARING, "on", self.sharing);
        if let Some(dir) = self.path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let mut temporary = self.path.clone().into_os_string();
        temporary.push(".tmp");
        let temporary = PathBuf::from(temporary);
        std::fs::write(&temporary, keys.to_data().as_bytes())?;
        std::fs::rename(&temporary, &self.path).inspect_err(|_| {
            let _ = std::fs::remove_file(&temporary);
        })
    }
}

/// Each key that is missing or cannot be parsed gives its default.
fn read_background(path: &std::path::Path) -> Background {
    let default = Background::default();
    let keys = glib::KeyFile::new();
    if keys.load_from_file(path, glib::KeyFileFlags::NONE).is_err() {
        return default;
    }
    Background {
        run: keys
            .boolean(BACKGROUND, "run-in-background")
            .unwrap_or(default.run),
        at_login: keys
            .boolean(BACKGROUND, "start-at-login")
            .unwrap_or(default.at_login),
    }
}

/// A missing or unparsable key is off.
fn read_sharing(path: &std::path::Path) -> bool {
    let keys = glib::KeyFile::new();
    keys.load_from_file(path, glib::KeyFileFlags::NONE).is_ok()
        && keys.boolean(SHARING, "on").unwrap_or(false)
}

fn read_window(path: &std::path::Path) -> Option<WindowSize> {
    let keys = glib::KeyFile::new();
    keys.load_from_file(path, glib::KeyFileFlags::NONE).ok()?;
    let width = keys.integer(GROUP, "width").ok()?;
    let height = keys.integer(GROUP, "height").ok()?;
    let maximized = keys.boolean(GROUP, "maximized").unwrap_or(false);
    if width < MIN_WIDTH || height < MIN_HEIGHT {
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
}
