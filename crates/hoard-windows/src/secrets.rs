//! The core's secrets in Windows Credential Manager (docs/design/windows.md, "Tokens").

use std::io;
use std::ptr::null_mut;

use hoard_core::secrets::{SecretStore, SecretStoreError};
use windows_sys::Win32::Foundation::ERROR_NOT_FOUND;
use windows_sys::Win32::Security::Credentials::{
    CRED_PERSIST_LOCAL_MACHINE, CRED_TYPE_GENERIC, CREDENTIALW, CredDeleteW, CredFree, CredReadW,
    CredWriteW,
};
use windows_sys::core::BOOL;

/// The core's secret store over Windows Credential Manager: one generic credential for each
/// key, kept on this PC only.
#[derive(Debug)]
pub struct CredentialStore {
    name: String,
}

impl CredentialStore {
    /// The app's own: its entries begin with `Hoard/`.
    pub fn new() -> CredentialStore {
        CredentialStore::named("Hoard")
    }

    /// One whose entries begin with `name` and a slash.
    fn named(name: impl Into<String>) -> CredentialStore {
        CredentialStore { name: name.into() }
    }

    /// The name of the entry for `key`, as Windows takes it.
    ///
    /// Windows compares names without regard to case. The core's keys name a library by its
    /// ID, which pairing takes only as 32 lowercase hex characters, so no two of those are
    /// one entry. A library from before there were IDs is named by its address, whose path
    /// keeps its case. Each was first kept in a libraries file of version 1, which is older
    /// than the Windows app; a file of version 2 can go on holding it.
    fn target(&self, key: &str) -> Result<Vec<u16>, SecretStoreError> {
        if key.contains('\0') {
            // Windows would read the name only as far as that.
            return Err(SecretStoreError::Failed {
                detail: "the key holds a NUL".to_owned(),
            });
        }
        Ok(format!("{}/{key}", self.name)
            .encode_utf16()
            .chain([0])
            .collect())
    }
}

impl Default for CredentialStore {
    fn default() -> CredentialStore {
        CredentialStore::new()
    }
}

impl SecretStore for CredentialStore {
    fn get(&self, key: String) -> Result<Option<String>, SecretStoreError> {
        let target = self.target(&key)?;
        match read(&target) {
            Ok(secret) => match String::from_utf8(secret) {
                Ok(secret) => Ok(Some(secret)),
                // Without the error, whose `Debug` holds the bytes.
                Err(_) => Err(SecretStoreError::Failed {
                    detail: "the credential is not UTF-8".to_owned(),
                }),
            },
            Err(error) if is_not_found(&error) => Ok(None),
            Err(error) => Err(failed("reading", &error)),
        }
    }

    fn set(&self, key: String, secret: String) -> Result<(), SecretStoreError> {
        let target = self.target(&key)?;
        write(target, secret.into_bytes()).map_err(|error| failed("writing", &error))
    }

    fn remove(&self, key: String) -> Result<(), SecretStoreError> {
        let target = self.target(&key)?;
        // SAFETY: `target` ends in a NUL and outlives the call.
        match check(unsafe { CredDeleteW(target.as_ptr(), CRED_TYPE_GENERIC, 0) }) {
            Err(error) if !is_not_found(&error) => Err(failed("removing", &error)),
            _ => Ok(()),
        }
    }
}

/// A credential Windows allocated for the caller to free with `CredFree`.
struct Credential(*mut CREDENTIALW);

impl Drop for Credential {
    fn drop(&mut self) {
        // SAFETY: every `Credential` holds what a `CredReadW` that succeeded gave, and
        // nothing else frees it.
        unsafe { CredFree(self.0.cast()) };
    }
}

/// What the generic credential `target`, which ends in a NUL, holds.
fn read(target: &[u16]) -> io::Result<Vec<u8>> {
    debug_assert_eq!(target.last(), Some(&0));
    let mut credential = null_mut();
    // SAFETY: `target` ends in a NUL and outlives the call, and `credential` is a place to
    // write a pointer.
    check(unsafe { CredReadW(target.as_ptr(), CRED_TYPE_GENERIC, 0, &mut credential) })?;
    let credential = Credential(credential);
    // SAFETY: the call succeeded, so the pointer is to a credential, which nothing changes
    // and nothing frees before `credential` is dropped.
    let held = unsafe { &*credential.0 };
    if held.CredentialBlobSize == 0 {
        // The pointer may then be null, which no slice can be made from.
        return Ok(Vec::new());
    }
    // SAFETY: the blob is that many bytes, in the same allocation as the credential.
    let blob = unsafe {
        std::slice::from_raw_parts(held.CredentialBlob, held.CredentialBlobSize as usize)
    };
    Ok(blob.to_vec())
}

/// Keeps `blob` as the generic credential `target`, which ends in a NUL, in place of any.
fn write(mut target: Vec<u16>, mut blob: Vec<u8>) -> io::Result<()> {
    debug_assert_eq!(target.last(), Some(&0));
    let credential = CREDENTIALW {
        Type: CRED_TYPE_GENERIC,
        TargetName: target.as_mut_ptr(),
        CredentialBlobSize: u32::try_from(blob.len()).map_err(io::Error::other)?,
        CredentialBlob: blob.as_mut_ptr(),
        // Never `CRED_PERSIST_ENTERPRISE`, which roams in a domain profile.
        Persist: CRED_PERSIST_LOCAL_MACHINE,
        ..Default::default()
    };
    // SAFETY: the name ends in a NUL, the blob has the size given, both outlive the call,
    // and every pointer not set is null, which the call takes for what is not given.
    check(unsafe { CredWriteW(&credential, 0) })
}

/// The error the last call to Windows left, for a call that says only that it failed.
fn check(result: BOOL) -> io::Result<()> {
    if result == 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(())
    }
}

fn is_not_found(error: &io::Error) -> bool {
    error.raw_os_error() == Some(ERROR_NOT_FOUND as i32)
}

fn failed(doing: &str, error: &io::Error) -> SecretStoreError {
    SecretStoreError::Failed {
        detail: format!("{doing} the credential: {error}"),
    }
}

#[cfg(test)]
mod tests {
    use std::io::Write;
    use std::sync::atomic::{AtomicU32, Ordering};

    use windows_sys::Win32::Security::Credentials::CRED_MAX_CREDENTIAL_BLOB_SIZE;

    use super::*;

    /// A store under a name of one test's own, and the only keys that test uses, which are
    /// removed on drop.
    struct Scratch {
        store: CredentialStore,
        keys: &'static [&'static str],
    }

    impl Scratch {
        fn new(keys: &'static [&'static str]) -> Scratch {
            static NEXT: AtomicU32 = AtomicU32::new(0);
            let n = NEXT.fetch_add(1, Ordering::Relaxed);
            let name = format!("Hoard-test-{}-{n}", std::process::id());
            Scratch {
                store: CredentialStore::named(name),
                keys,
            }
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            for key in self.keys {
                if let Err(failure) = self.store.remove((*key).to_owned()) {
                    // Not with `eprintln!`, which a test that passes does not show.
                    let name = &self.store.name;
                    let _ = writeln!(io::stderr(), "{name}/{key} may be left: {failure}");
                }
            }
        }
    }

    /// The characters before the NUL that ends them; none at a null pointer.
    ///
    /// # Safety
    ///
    /// `text` is null, or points at characters that end in a NUL.
    unsafe fn characters(text: *const u16) -> String {
        if text.is_null() {
            return String::new();
        }
        // SAFETY: the caller vouches for the characters, which are read no further than the
        // NUL.
        let characters = unsafe {
            let length = (0..).take_while(|&at| *text.add(at) != 0).count();
            std::slice::from_raw_parts(text, length)
        };
        String::from_utf16(characters).unwrap()
    }

    /// The text of a failure, in both its forms.
    fn text(failure: SecretStoreError) -> String {
        format!("{failure} {failure:?}")
    }

    #[test]
    fn a_secret_is_kept_read_by_another_store_replaced_and_removed() {
        let scratch = Scratch::new(&["k"]);
        let store = &scratch.store;
        let another = CredentialStore::named(store.name.clone());
        assert_eq!(store.get("k".into()), Ok(None));
        store.set("k".into(), "one é".into()).unwrap();
        assert_eq!(another.get("k".into()), Ok(Some("one é".into())));
        store.set("k".into(), "two".into()).unwrap();
        assert_eq!(another.get("k".into()), Ok(Some("two".into())));
        store.set("k".into(), String::new()).unwrap();
        assert_eq!(another.get("k".into()), Ok(Some(String::new())));
        store.remove("k".into()).unwrap();
        assert_eq!(another.get("k".into()), Ok(None));
        store.remove("k".into()).unwrap();
    }

    #[test]
    fn the_entry_is_a_generic_credential_of_this_pc_under_the_stores_name_and_the_key() {
        let scratch = Scratch::new(&["device-token ab"]);
        let store = &scratch.store;
        store
            .set("device-token ab".into(), "made up é".into())
            .unwrap();

        let name = format!("{}/device-token ab", store.name);
        let target: Vec<u16> = name.encode_utf16().chain([0]).collect();
        let mut entry = null_mut();
        // SAFETY: `target` ends in a NUL and outlives the call, and `entry` is a place to
        // write a pointer.
        check(unsafe { CredReadW(target.as_ptr(), CRED_TYPE_GENERIC, 0, &mut entry) }).unwrap();
        let entry = Credential(entry);
        // SAFETY: the call succeeded, and nothing frees the credential before `entry` is
        // dropped.
        let held = unsafe { &*entry.0 };
        assert_eq!(held.Persist, CRED_PERSIST_LOCAL_MACHINE);
        // SAFETY: Windows gives a name that ends in a NUL, in the same allocation.
        assert_eq!(unsafe { characters(held.TargetName) }, name);
        // SAFETY: as above, or null.
        assert_eq!(unsafe { characters(held.UserName) }, "");
        assert!(!held.CredentialBlob.is_null());
        // SAFETY: the blob is that many bytes, in the same allocation, and not null.
        let blob = unsafe {
            std::slice::from_raw_parts(held.CredentialBlob, held.CredentialBlobSize as usize)
        };
        assert_eq!(blob, b"made up \xc3\xa9");
    }

    #[test]
    fn keys_that_differ_only_in_case_are_one_entry() {
        let scratch = Scratch::new(&["K"]);
        let store = &scratch.store;
        store.set("K".into(), "one".into()).unwrap();
        assert_eq!(store.get("k".into()), Ok(Some("one".into())));
    }

    #[test]
    fn the_apps_own_entries_begin_with_its_name() {
        let target = CredentialStore::new().target("device-token ab").unwrap();
        assert_eq!(
            String::from_utf16(&target).unwrap(),
            "Hoard/device-token ab\0"
        );
    }

    #[test]
    fn removing_one_key_leaves_the_other() {
        let scratch = Scratch::new(&["a", "b"]);
        let store = &scratch.store;
        store.set("a".into(), "one".into()).unwrap();
        store.set("b".into(), "two".into()).unwrap();
        store.remove("a".into()).unwrap();
        assert_eq!(store.get("a".into()), Ok(None));
        assert_eq!(store.get("b".into()), Ok(Some("two".into())));
    }

    #[test]
    fn a_secret_too_long_fails_without_showing_it_and_leaves_what_was_there() {
        let scratch = Scratch::new(&["k"]);
        let store = &scratch.store;
        let longest = "a".repeat(CRED_MAX_CREDENTIAL_BLOB_SIZE as usize);
        store.set("k".into(), longest.clone()).unwrap();
        let too_long = "hunter2".repeat(CRED_MAX_CREDENTIAL_BLOB_SIZE as usize / 7 + 1);
        let failure = text(store.set("k".into(), too_long).unwrap_err());
        assert!(!failure.contains("hunter2"), "{failure}");
        assert!(!format!("{store:?}").contains("hunter2"));
        assert_eq!(store.get("k".into()), Ok(Some(longest)));
    }

    #[test]
    fn a_key_that_holds_a_nul_fails_without_showing_the_secret() {
        // What Windows would read the key as.
        let scratch = Scratch::new(&["k"]);
        let store = &scratch.store;
        let failure = text(store.set("k\0k".into(), "hunter2".into()).unwrap_err());
        assert!(failure.contains("NUL"), "{failure}");
        assert!(!failure.contains("hunter2"), "{failure}");
        store.get("k\0k".into()).unwrap_err();
        store.remove("k\0k".into()).unwrap_err();
        assert_eq!(store.get("k".into()), Ok(None));
    }

    #[test]
    fn an_entry_that_is_not_utf8_fails_without_showing_it() {
        let scratch = Scratch::new(&["k"]);
        let store = &scratch.store;
        write(store.target("k").unwrap(), b"hunter2\xff".to_vec()).unwrap();
        let failure = text(store.get("k".into()).unwrap_err());
        assert!(failure.contains("not UTF-8"), "{failure}");
        assert!(!failure.contains("hunter2"), "{failure}");
        assert!(!failure.contains("104, 117"), "{failure}");
    }
}
