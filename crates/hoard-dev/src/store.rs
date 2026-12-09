//! The developer client's secret store: a JSON object of key to secret in a file only
//! the user can read (docs/design/core.md, "Platform seams").

use std::collections::BTreeMap;
use std::fmt;
use std::fs;
use std::io::Write;
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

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
        let config = match std::env::var_os("XDG_CONFIG_HOME").filter(|v| !v.is_empty()) {
            Some(dir) => PathBuf::from(dir),
            None => {
                PathBuf::from(std::env::var_os("HOME").filter(|v| !v.is_empty())?).join(".config")
            }
        };
        Some(config.join("hoard-dev").join("tokens.json"))
    }

    fn read(&self) -> Result<BTreeMap<String, String>, SecretStoreError> {
        match fs::read(&self.path) {
            Ok(bytes) => serde_json::from_slice(&bytes)
                .map_err(|e| failed(format!("{} is not a token file: {e}", self.path.display()))),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(BTreeMap::new()),
            Err(e) => Err(failed(format!("cannot read {}: {e}", self.path.display()))),
        }
    }

    /// Writes the whole object to a new file of mode 0600 beside the old one, then
    /// renames it over.
    fn write(&self, secrets: &BTreeMap<String, String>) -> Result<(), SecretStoreError> {
        let io = |e: std::io::Error| failed(format!("cannot write {}: {e}", self.path.display()));
        let directory = self.path.parent().unwrap_or(Path::new("."));
        fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(directory)
            .map_err(io)?;
        let mut temporary = self.path.as_os_str().to_owned();
        temporary.push(format!(".{}.tmp", std::process::id()));
        let temporary = PathBuf::from(temporary);
        let written = (|| {
            let mut file = fs::OpenOptions::new()
                .write(true)
                .create(true)
                .truncate(true)
                .mode(0o600)
                .open(&temporary)?;
            file.write_all(&serde_json::to_vec_pretty(secrets).expect("strings serialize"))?;
            file.sync_all()?;
            fs::rename(&temporary, &self.path)
        })();
        if written.is_err() {
            let _ = fs::remove_file(&temporary);
        }
        written.map_err(io)
    }
}

fn failed(detail: String) -> SecretStoreError {
    SecretStoreError::Failed { detail }
}

impl fmt::Debug for FileSecretStore {
    /// The path and the keys, never a secret.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let keys: Vec<String> = self
            .read()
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
        let _held = self.lock.lock().expect("store lock");
        Ok(self.read()?.remove(&key))
    }

    fn set(&self, key: String, secret: String) -> Result<(), SecretStoreError> {
        let _held = self.lock.lock().expect("store lock");
        let mut secrets = self.read()?;
        secrets.insert(key, secret);
        self.write(&secrets)
    }

    fn remove(&self, key: String) -> Result<(), SecretStoreError> {
        let _held = self.lock.lock().expect("store lock");
        let mut secrets = self.read()?;
        if secrets.remove(&key).is_some() {
            self.write(&secrets)?;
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
        let leftovers = fs::read_dir(path.parent().unwrap()).unwrap().count();
        assert_eq!(leftovers, 1, "a temporary file was left behind");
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
}
