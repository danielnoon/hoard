//! The secret store seam: where the platform keeps device tokens
//! (docs/design/core.md, "Platform seams").

use std::collections::HashMap;
use std::fmt;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use crate::runtime::blocking;

/// The platform's secure storage, by string key. Implemented in Kotlin on Android and
/// in Rust elsewhere.
#[uniffi::export(rust, foreign)]
pub trait SecretStore: Send + Sync {
    /// The secret under `key`, or `None` if there is none.
    fn get(&self, key: String) -> Result<Option<String>, SecretStoreError>;
    /// Keeps `secret` under `key`, replacing any.
    fn set(&self, key: String, secret: String) -> Result<(), SecretStoreError>;
    /// Forgets `key`; no error if there was nothing.
    fn remove(&self, key: String) -> Result<(), SecretStoreError>;
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Error)]
pub enum SecretStoreError {
    /// The store could not read or write.
    Failed { detail: String },
}

impl fmt::Display for SecretStoreError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            SecretStoreError::Failed { detail } => write!(f, "secret store failed: {detail}"),
        }
    }
}

impl std::error::Error for SecretStoreError {}

impl From<uniffi::UnexpectedUniFFICallbackError> for SecretStoreError {
    fn from(error: uniffi::UnexpectedUniFFICallbackError) -> Self {
        SecretStoreError::Failed {
            detail: error.reason,
        }
    }
}

/// The platform's store as the core calls it: a call that is slow to return, such as one
/// that waits for a keyring to be unlocked, holds up none of the core's other work.
pub(crate) struct OffWorkers(pub Arc<dyn SecretStore>);

impl SecretStore for OffWorkers {
    fn get(&self, key: String) -> Result<Option<String>, SecretStoreError> {
        blocking(|| self.0.get(key))
    }

    fn set(&self, key: String, secret: String) -> Result<(), SecretStoreError> {
        blocking(|| self.0.set(key, secret))
    }

    fn remove(&self, key: String) -> Result<(), SecretStoreError> {
        blocking(|| self.0.remove(key))
    }
}

/// A store in memory, for tests and Rust callers that keep nothing between runs.
#[derive(Default)]
pub struct MemorySecretStore {
    secrets: Mutex<HashMap<String, String>>,
}

impl MemorySecretStore {
    pub fn new() -> Self {
        MemorySecretStore::default()
    }

    /// The map, even after a thread panicked holding it: it is always whole.
    fn secrets(&self) -> MutexGuard<'_, HashMap<String, String>> {
        self.secrets.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl fmt::Debug for MemorySecretStore {
    /// Lists the keys only.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let secrets = self.secrets();
        let mut keys: Vec<_> = secrets.keys().collect();
        keys.sort();
        f.debug_struct("MemorySecretStore")
            .field("keys", &keys)
            .finish()
    }
}

impl SecretStore for MemorySecretStore {
    fn get(&self, key: String) -> Result<Option<String>, SecretStoreError> {
        Ok(self.secrets().get(&key).cloned())
    }

    fn set(&self, key: String, secret: String) -> Result<(), SecretStoreError> {
        self.secrets().insert(key, secret);
        Ok(())
    }

    fn remove(&self, key: String) -> Result<(), SecretStoreError> {
        self.secrets().remove(&key);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_secret_is_kept_replaced_and_removed() {
        let store = MemorySecretStore::new();
        assert_eq!(store.get("k".into()), Ok(None));
        store.set("k".into(), "one".into()).unwrap();
        store.set("k".into(), "two".into()).unwrap();
        assert_eq!(store.get("k".into()), Ok(Some("two".into())));
        store.remove("k".into()).unwrap();
        store.remove("k".into()).unwrap();
        assert_eq!(store.get("k".into()), Ok(None));
    }

    #[test]
    fn debug_lists_keys_and_not_secrets() {
        let store = MemorySecretStore::new();
        store.set("k".into(), "hunter2".into()).unwrap();
        let shown = format!("{store:?}");
        assert!(
            shown.contains("\"k\"") && !shown.contains("hunter2"),
            "{shown}"
        );
    }

    #[test]
    fn the_store_keeps_working_after_a_thread_panicked_holding_its_lock() {
        let store = std::sync::Arc::new(MemorySecretStore::new());
        let poisoner = store.clone();
        let _ = std::thread::spawn(move || {
            let _held = poisoner.secrets.lock().unwrap();
            panic!("poisoning the lock");
        })
        .join();
        store.set("k".into(), "one".into()).unwrap();
        assert_eq!(store.get("k".into()), Ok(Some("one".into())));
        assert!(format!("{store:?}").contains("\"k\""));
    }
}
