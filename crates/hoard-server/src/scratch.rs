//! What tests share: a scratch directory, and how long a wait may last. Used by the unit
//! tests and, as the doc-hidden `hoard_server::scratch`, by the integration tests and the
//! other crates' tests.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;

/// How long a test waits for something before it calls the wait a hang
/// (docs/design/tooling.md, "Tests and time"). Nothing is measured against it: it is long
/// enough that a machine that stalls for seconds, as CI's do, does not reach it.
pub const HANG: Duration = Duration::from_secs(60);

/// A fresh, empty directory under the system temporary directory, removed on drop.
///
/// Its path is kept short: a Unix socket path inside it must stay under 108 bytes.
pub struct Scratch(PathBuf);

impl Default for Scratch {
    fn default() -> Self {
        Self::new()
    }
}

impl Scratch {
    pub fn new() -> Self {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let path = std::env::temp_dir().join(format!(
            "hoard-server-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).unwrap();
        Scratch(path)
    }

    pub fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// Asserts that the mode of `path` is `mode`. On Windows nothing has one: a library has the
/// permissions of the folder it is in (docs/design/server.md, "On Windows").
#[cfg(test)]
pub(crate) fn assert_mode(path: &Path, mode: u32) {
    let metadata = fs::metadata(path).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let found = metadata.permissions().mode() & 0o777;
        assert_eq!(found, mode, "{found:o} is not {mode:o}: {}", path.display());
    }
    #[cfg(windows)]
    let _ = (metadata, mode);
}

/// Stops this user writing to a file, or making anything in a directory, until dropped.
pub struct Unwritable {
    path: PathBuf,
    #[cfg(unix)]
    before: fs::Permissions,
}

impl Unwritable {
    /// `None` for root, whom nothing stops.
    #[cfg(unix)]
    pub fn new(path: &Path) -> Option<Unwritable> {
        use std::os::unix::fs::PermissionsExt;
        if rustix::process::geteuid().is_root() {
            return None;
        }
        let before = fs::metadata(path).unwrap().permissions();
        fs::set_permissions(path, fs::Permissions::from_mode(before.mode() & 0o555)).unwrap();
        Some(Unwritable {
            path: path.to_owned(),
            before,
        })
    }

    /// `None` for a process with the privilege to restore files, whom an access list does not
    /// stop. An administrator's programs run from Git's bash have it switched on.
    #[cfg(windows)]
    pub fn new(path: &Path) -> Option<Unwritable> {
        // S-1-1-0 is everyone; WD and AD write and append data, or make files and folders.
        icacls(path, &["/deny", "*S-1-1-0:(WD,AD)"]);
        let unwritable = Unwritable {
            path: path.to_owned(),
        };
        let probe = path.join("can-be-written");
        if path.is_dir() && fs::create_dir(&probe).is_ok() {
            fs::remove_dir(&probe).unwrap();
            return None;
        }
        Some(unwritable)
    }
}

impl Drop for Unwritable {
    fn drop(&mut self) {
        #[cfg(unix)]
        fs::set_permissions(&self.path, self.before.clone()).unwrap();
        #[cfg(windows)]
        icacls(&self.path, &["/remove:d", "*S-1-1-0"]);
    }
}

/// Changes the access list of `path`.
#[cfg(windows)]
fn icacls(path: &Path, args: &[&str]) {
    let output = std::process::Command::new("icacls")
        .arg(path)
        .args(args)
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
}
