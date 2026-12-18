//! Which build this is: the app, or the development copy (docs/design/gnome.md,
//! Development copy).

/// Which build this is: the app, or the development copy.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Profile {
    App,
    Devel,
}

impl Profile {
    /// This build's profile: `Devel` with the cargo feature `devel`.
    pub const fn current() -> Profile {
        if cfg!(feature = "devel") {
            Profile::Devel
        } else {
            Profile::App
        }
    }

    /// The application's id: the Flatpak's app id, the desktop file's name and the D-Bus
    /// name that makes a second launch present the running window.
    pub const fn app_id(self) -> &'static str {
        match self {
            Profile::App => "dev.beaw.Hoard",
            Profile::Devel => "dev.beaw.Hoard.Devel",
        }
    }

    /// The folder under each GLib user directory.
    pub const fn folder(self) -> &'static str {
        match self {
            Profile::App => "hoard",
            Profile::Devel => "hoard-devel",
        }
    }

    /// Whether the app may run in the background and ask the Background portal.
    pub const fn background(self) -> bool {
        matches!(self, Profile::App)
    }
}

/// The resources' base path, the same for both profiles: libadwaita finds the icons and
/// style.css under it.
pub const RESOURCE_BASE_PATH: &str = "/dev/beaw/Hoard";

/// The icon the About dialog shows: the app's, for both profiles.
pub const ICON: &str = "dev.beaw.Hoard";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_profile_has_its_id_and_folder() {
        assert_eq!(Profile::App.app_id(), "dev.beaw.Hoard");
        assert_eq!(Profile::App.folder(), "hoard");
        assert_eq!(Profile::Devel.app_id(), "dev.beaw.Hoard.Devel");
        assert_eq!(Profile::Devel.folder(), "hoard-devel");
    }

    #[test]
    fn only_the_app_runs_in_the_background() {
        assert!(Profile::App.background());
        assert!(!Profile::Devel.background());
    }

    #[test]
    fn the_feature_chooses_the_current_profile() {
        assert_eq!(
            Profile::current() == Profile::Devel,
            cfg!(feature = "devel")
        );
    }
}
