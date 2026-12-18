//! Where the bundled library, the core's store and the server program are
//! (docs/design/gnome.md, the bundled server's lifetime).

use std::ffi::OsString;
use std::path::PathBuf;

use crate::profile::Profile;

/// The server's local socket's name in the library: the server's default.
const SOCKET_FILE: &str = "server.sock";

/// Where things are.
#[derive(Clone, Debug)]
pub struct Paths {
    /// The bundled library's directory.
    pub library: PathBuf,
    /// Where the core keeps the paired libraries and what the device remembers.
    pub store: PathBuf,
    /// The `hoard-server` program.
    pub server: PathBuf,
    /// The app's own settings file.
    pub settings: PathBuf,
}

impl Paths {
    /// The library in GLib's user data directory, the store in its user state
    /// directory, and `hoard-server` beside this program: `/app/bin` in the Flatpak,
    /// `target/<profile>` under cargo.
    pub fn find() -> Paths {
        Paths::find_for(Profile::current())
    }

    /// [`Paths::find`] for `profile`, whose folder replaces `hoard`.
    pub fn find_for(profile: Profile) -> Paths {
        let folder = profile.folder();
        let server = std::env::current_exe()
            .ok()
            .and_then(|exe| Some(exe.parent()?.join("hoard-server")))
            .unwrap_or_else(|| PathBuf::from("hoard-server"));
        Paths {
            library: glib::user_data_dir().join(folder).join("library"),
            store: glib::user_state_dir().join(folder),
            server,
            settings: glib::user_config_dir().join(folder).join("settings.ini"),
        }
    }

    /// The server's local socket.
    pub fn socket(&self) -> PathBuf {
        self.library.join(SOCKET_FILE)
    }

    /// The command that serves the library, on its local socket only.
    pub fn serve(&self) -> Vec<OsString> {
        vec![
            self.server.clone().into(),
            "serve".into(),
            "--library".into(),
            self.library.clone().into(),
            "--local-only".into(),
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_server_serves_the_library_on_its_socket_only() {
        let paths = Paths {
            library: PathBuf::from("/data/hoard/library"),
            store: PathBuf::from("/state/hoard"),
            server: PathBuf::from("/app/bin/hoard-server"),
            settings: PathBuf::from("/config/hoard/settings.ini"),
        };
        assert_eq!(
            paths.serve(),
            [
                "/app/bin/hoard-server",
                "serve",
                "--library",
                "/data/hoard/library",
                "--local-only"
            ]
        );
        assert_eq!(
            paths.socket(),
            PathBuf::from("/data/hoard/library/server.sock")
        );
    }

    #[test]
    fn the_library_and_the_store_are_the_apps_own() {
        let paths = Paths::find_for(Profile::App);
        assert_eq!(paths.library, glib::user_data_dir().join("hoard/library"));
        assert_eq!(paths.store, glib::user_state_dir().join("hoard"));
        assert_eq!(paths.server.file_name().unwrap(), "hoard-server");
        assert_eq!(
            paths.settings,
            glib::user_config_dir().join("hoard/settings.ini")
        );
    }

    #[test]
    fn the_dev_profile_uses_its_own_folders() {
        let paths = Paths::find_for(Profile::Devel);
        assert_eq!(
            paths.library,
            glib::user_data_dir().join("hoard-devel/library")
        );
        assert_eq!(paths.store, glib::user_state_dir().join("hoard-devel"));
        assert_eq!(
            paths.settings,
            glib::user_config_dir().join("hoard-devel/settings.ini")
        );
    }
}
