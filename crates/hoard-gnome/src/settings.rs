//! The app's own settings: a GLib key file (docs/design/gnome.md, Settings).

use std::path::PathBuf;

use gtk::glib;

/// The window's smallest size: a width or height under it is not a size anyone kept.
const MIN_WIDTH: i32 = 360;
const MIN_HEIGHT: i32 = 294;

const GROUP: &str = "window";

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

/// The settings file, read once and written whole at each change.
pub struct Settings {
    path: PathBuf,
    window: WindowSize,
}

impl Settings {
    /// Reads `path`; a file that is missing, cannot be read or cannot be parsed gives the
    /// defaults.
    pub fn load(path: PathBuf) -> Settings {
        let window = read_window(&path).unwrap_or_default();
        Settings { path, window }
    }

    pub fn window(&self) -> WindowSize {
        self.window
    }

    /// Keeps `size` and writes the file, through a temporary file renamed over it.
    pub fn set_window(&mut self, size: WindowSize) -> std::io::Result<()> {
        self.window = size;
        let keys = glib::KeyFile::new();
        keys.set_integer(GROUP, "width", size.width);
        keys.set_integer(GROUP, "height", size.height);
        keys.set_boolean(GROUP, "maximized", size.maximized);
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
}
