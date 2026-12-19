//! The developer client's secret store: a JSON object of key to secret in a file only
//! the user can read (docs/design/core.md, "Platform seams").

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::fmt;
use std::fs;
use std::io::Write;
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};

use hoard_core::secrets::{SecretStore, SecretStoreError};

pub struct FileSecretStore {
    path: PathBuf,
    // Serialises this process's read-modify-write cycles.
    lock: Mutex<()>,
}

impl FileSecretStore {
    pub fn new(path: PathBuf) -> FileSecretStore {
        FileSecretStore {
            path,
            lock: Mutex::new(()),
        }
    }

    /// `$XDG_CONFIG_HOME/hoard-dev/tokens.json`, else `$HOME/.config/hoard-dev/tokens.json`.
    pub fn default_path() -> Option<PathBuf> {
        path_from(
            std::env::var_os("XDG_CONFIG_HOME"),
            std::env::var_os("HOME"),
        )
    }

    /// The path with a symlinked token file resolved, so a write goes to its target.
    fn resolved(&self) -> Result<PathBuf, SecretStoreError> {
        match fs::canonicalize(&self.path) {
            Ok(path) => Ok(path),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                // A missing file keeps its path; a dangling symlink is followed one
                // link at a time to where it points, so the target is made.
                let mut path = self.path.clone();
                for _ in 0..40 {
                    let is_link = fs::symlink_metadata(&path)
                        .map(|m| m.file_type().is_symlink())
                        .unwrap_or(false);
                    if !is_link {
                        return Ok(path);
                    }
                    let target = fs::read_link(&path)
                        .map_err(|e| failed(format!("cannot read link {}: {e}", path.display())))?;
                    path = path.parent().unwrap_or(Path::new(".")).join(target);
                }
                Err(failed(format!("too many links at {}", self.path.display())))
            }
            Err(e) => Err(failed(format!(
                "cannot resolve {}: {e}",
                self.path.display()
            ))),
        }
    }

    /// Holds this process's lock and an exclusive lock on the sidecar `<path>.lock`
    /// until the returned guard drops, so no other process loses a write either.
    fn locked(&self) -> Result<Held<'_>, SecretStoreError> {
        let process = self.lock.lock().unwrap_or_else(PoisonError::into_inner);
        let path = self.resolved()?;
        let io = |e: std::io::Error| failed(format!("cannot lock {}: {e}", path.display()));
        let directory = path.parent().unwrap_or(Path::new("."));
        fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(directory)
            .map_err(io)?;
        let mut sidecar = path.as_os_str().to_owned();
        sidecar.push(".lock");
        let file = fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(false)
            .mode(0o600)
            .open(sidecar)
            .map_err(io)?;
        file.lock().map_err(io)?;
        Ok(Held {
            path,
            _file: file,
            _process: process,
        })
    }

    fn read(path: &Path) -> Result<BTreeMap<String, String>, SecretStoreError> {
        match fs::read(path) {
            Ok(bytes) => serde_json::from_slice(&bytes)
                .map_err(|e| failed(format!("{} is not a token file: {e}", path.display()))),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(BTreeMap::new()),
            Err(e) => Err(failed(format!("cannot read {}: {e}", path.display()))),
        }
    }

    /// Writes the whole object to a new file of mode 0600 beside the old one, then
    /// renames it over.
    fn write(path: &Path, secrets: &BTreeMap<String, String>) -> Result<(), SecretStoreError> {
        let io = |e: std::io::Error| failed(format!("cannot write {}: {e}", path.display()));
        let directory = path.parent().unwrap_or(Path::new("."));
        fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(directory)
            .map_err(io)?;
        let mut temporary = path.as_os_str().to_owned();
        temporary.push(format!(".{}.tmp", std::process::id()));
        let temporary = PathBuf::from(temporary);
        let written = (|| {
            let mut file = fs::OpenOptions::new()
                .write(true)
                .create(true)
                .truncate(true)
                .mode(0o600)
                .open(&temporary)?;
            // A leftover of another mode is made private before anything is written.
            file.set_permissions(fs::Permissions::from_mode(0o600))?;
            file.write_all(&serde_json::to_vec_pretty(secrets).expect("strings serialize"))?;
            file.sync_all()?;
            fs::rename(&temporary, path)
        })();
        if written.is_err() {
            let _ = fs::remove_file(&temporary);
        }
        written.map_err(io)
    }
}

/// A held token-file lock: released when dropped.
struct Held<'a> {
    path: PathBuf,
    _file: fs::File,
    _process: std::sync::MutexGuard<'a, ()>,
}

/// `$XDG_CONFIG_HOME` or else `$HOME/.config`, then `hoard-dev/tokens.json`. An empty or
/// relative value is ignored, as the XDG specification says.
fn path_from(xdg: Option<OsString>, home: Option<OsString>) -> Option<PathBuf> {
    let absolute = |v: OsString| Some(PathBuf::from(v)).filter(|p| p.is_absolute());
    let config = match xdg.and_then(absolute) {
        Some(dir) => dir,
        None => home.and_then(absolute)?.join(".config"),
    };
    Some(config.join("hoard-dev").join("tokens.json"))
}

fn failed(detail: String) -> SecretStoreError {
    SecretStoreError::Failed { detail }
}

impl fmt::Debug for FileSecretStore {
    /// The path and the keys, never a secret.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // No lock and nothing made: a write renames whole files, so a read sees one.
        let keys: Vec<String> = self
            .resolved()
            .and_then(|path| Self::read(&path))
            .map(|m| m.into_keys().collect())
            .unwrap_or_default();
        f.debug_struct("FileSecretStore")
            .field("path", &self.path)
            .field("keys", &keys)
            .finish()
    }
}

impl SecretStore for FileSecretStore {
    fn get(&self, key: String) -> Result<Option<String>, SecretStoreError> {
        let held = self.locked()?;
        Ok(Self::read(&held.path)?.remove(&key))
    }

    fn set(&self, key: String, secret: String) -> Result<(), SecretStoreError> {
        let held = self.locked()?;
        let mut secrets = Self::read(&held.path)?;
        secrets.insert(key, secret);
        Self::write(&held.path, &secrets)
    }

    fn remove(&self, key: String) -> Result<(), SecretStoreError> {
        let held = self.locked()?;
        let mut secrets = Self::read(&held.path)?;
        if secrets.remove(&key).is_some() {
            Self::write(&held.path, &secrets)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::PermissionsExt;

    use super::*;

    struct Directory(PathBuf);

    impl Directory {
        fn new() -> Directory {
            static NEXT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
            let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            let path = std::env::temp_dir().join(format!("hoard-dev-{}-{n}", std::process::id()));
            let _ = fs::remove_dir_all(&path);
            Directory(path)
        }
    }

    impl Drop for Directory {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn a_secret_round_trips_through_a_file_of_mode_0600() {
        let directory = Directory::new();
        // The directory does not exist yet.
        let path = directory.0.join("config").join("tokens.json");
        let store = FileSecretStore::new(path.clone());
        assert_eq!(store.get("a".into()), Ok(None));
        store.set("a".into(), "one".into()).unwrap();
        store.set("b".into(), "two".into()).unwrap();
        store.set("a".into(), "three".into()).unwrap();
        let reopened = FileSecretStore::new(path.clone());
        assert_eq!(reopened.get("a".into()), Ok(Some("three".into())));
        assert_eq!(reopened.get("b".into()), Ok(Some("two".into())));
        reopened.remove("a".into()).unwrap();
        assert_eq!(store.get("a".into()), Ok(None));
        assert_eq!(
            fs::metadata(&path).unwrap().permissions().mode() & 0o777,
            0o600
        );
        let mut names: Vec<_> = fs::read_dir(path.parent().unwrap())
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        assert_eq!(
            names,
            ["tokens.json", "tokens.json.lock"],
            "a temporary file was left behind"
        );
    }

    #[test]
    fn debug_lists_keys_and_not_secrets() {
        let directory = Directory::new();
        let store = FileSecretStore::new(directory.0.join("tokens.json"));
        store
            .set("device-token http://x".into(), "hunter2".into())
            .unwrap();
        let shown = format!("{store:?}");
        assert!(shown.contains("device-token http://x"), "{shown}");
        assert!(!shown.contains("hunter2"), "{shown}");
    }

    #[test]
    fn a_file_that_is_not_json_is_a_failure() {
        let directory = Directory::new();
        fs::create_dir_all(&directory.0).unwrap();
        let path = directory.0.join("tokens.json");
        fs::write(&path, "not json").unwrap();
        assert!(matches!(
            FileSecretStore::new(path).get("a".into()),
            Err(SecretStoreError::Failed { .. })
        ));
    }

    #[test]
    fn two_stores_on_one_path_lose_no_write() {
        let directory = Directory::new();
        let path = directory.0.join("tokens.json");
        let threads: Vec<_> = (0..2)
            .map(|t| {
                let path = path.clone();
                std::thread::spawn(move || {
                    let store = FileSecretStore::new(path);
                    for n in 0..50 {
                        store.set(format!("{t}-{n}"), "s".into()).unwrap();
                    }
                })
            })
            .collect();
        for thread in threads {
            thread.join().unwrap();
        }
        let store = FileSecretStore::new(path);
        for t in 0..2 {
            for n in 0..50 {
                assert_eq!(store.get(format!("{t}-{n}")), Ok(Some("s".into())));
            }
        }
    }

    #[test]
    fn a_symlinked_token_file_stays_a_symlink_and_its_target_is_written() {
        let directory = Directory::new();
        fs::create_dir_all(directory.0.join("real")).unwrap();
        let target = directory.0.join("real").join("tokens.json");
        fs::write(&target, "{}").unwrap();
        let link = directory.0.join("tokens.json");
        std::os::unix::fs::symlink(&target, &link).unwrap();
        FileSecretStore::new(link.clone())
            .set("a".into(), "one".into())
            .unwrap();
        assert!(
            fs::symlink_metadata(&link)
                .unwrap()
                .file_type()
                .is_symlink()
        );
        let written = fs::read_to_string(&target).unwrap();
        assert!(written.contains("\"a\""), "{written}");
    }

    #[test]
    fn a_leftover_temporary_file_of_another_mode_is_made_private() {
        let directory = Directory::new();
        fs::create_dir_all(&directory.0).unwrap();
        let path = directory.0.join("tokens.json");
        let leftover = directory
            .0
            .join(format!("tokens.json.{}.tmp", std::process::id()));
        fs::write(&leftover, "old").unwrap();
        fs::set_permissions(&leftover, fs::Permissions::from_mode(0o644)).unwrap();
        FileSecretStore::new(path.clone())
            .set("a".into(), "one".into())
            .unwrap();
        assert_eq!(
            fs::metadata(&path).unwrap().permissions().mode() & 0o777,
            0o600
        );
        assert!(!leftover.exists());
    }

    #[test]
    fn the_store_keeps_working_after_a_thread_panicked_holding_its_lock() {
        let directory = Directory::new();
        let store = std::sync::Arc::new(FileSecretStore::new(directory.0.join("tokens.json")));
        let poisoner = store.clone();
        let _ = std::thread::spawn(move || {
            let _held = poisoner.lock.lock().unwrap();
            panic!("poisoning the lock");
        })
        .join();
        assert!(store.lock.is_poisoned());
        store.set("a".into(), "one".into()).unwrap();
        assert_eq!(store.get("a".into()), Ok(Some("one".into())));
        assert!(format!("{store:?}").contains("\"a\""));
    }

    #[test]
    fn a_dangling_symlinked_token_file_is_written_through_to_its_target() {
        let directory = Directory::new();
        fs::create_dir_all(directory.0.join("real")).unwrap();
        let link = directory.0.join("tokens.json");
        std::os::unix::fs::symlink("real/tokens.json", &link).unwrap();
        let store = FileSecretStore::new(link.clone());
        assert!(!format!("{store:?}").contains("\"a\""));
        assert!(!directory.0.join("tokens.json.lock").exists());
        store.set("a".into(), "one".into()).unwrap();
        assert!(
            fs::symlink_metadata(&link)
                .unwrap()
                .file_type()
                .is_symlink()
        );
        let written = fs::read_to_string(directory.0.join("real/tokens.json")).unwrap();
        assert!(written.contains("\"a\""), "{written}");
        assert_eq!(store.get("a".into()), Ok(Some("one".into())));
    }

    #[test]
    fn the_default_path_ignores_an_empty_or_relative_variable() {
        let os = |s: &str| Some(OsString::from(s));
        let home = PathBuf::from("/home/u/.config/hoard-dev/tokens.json");
        let xdg = PathBuf::from("/x/hoard-dev/tokens.json");
        assert_eq!(path_from(os("/x"), os("/home/u")), Some(xdg));
        assert_eq!(path_from(os("rel"), os("/home/u")), Some(home.clone()));
        assert_eq!(path_from(os(""), os("/home/u")), Some(home.clone()));
        assert_eq!(path_from(None, os("/home/u")), Some(home));
        assert_eq!(path_from(None, os("rel")), None);
        assert_eq!(path_from(None, None), None);
    }
}
