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
