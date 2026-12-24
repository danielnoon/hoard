//! The per-device file of paired libraries: `libraries.json` in the directory the
//! platform gives (docs/design/core.md, "Platform seams"). Nothing secret is in it.

use std::io;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::filestore;

const FILE: &str = "libraries.json";
const VERSION: u32 = 2;

/// A paired library as the file keeps it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StoredLibrary {
    /// `None` for one paired before libraries had IDs.
    pub library_id: Option<String>,
    /// Its addresses, in the order the library gave them; at least one.
    pub addresses: Vec<String>,
    pub name: String,
    pub user_name: String,
    pub device_name: String,
    pub device_id: i64,
    /// The user's role there as last read, by its lowercase name; `None` for a library
    /// kept from before roles were.
    pub role: Option<String>,
}

impl StoredLibrary {
    /// The library's `id`: its ID, or its one address when it has none.
    pub fn id(&self) -> &str {
        self.library_id.as_ref().unwrap_or(&self.addresses[0])
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Stored {
    /// The active library's `id`.
    pub active: Option<String>,
    pub libraries: Vec<StoredLibrary>,
}

#[derive(Serialize)]
struct File<'a> {
    version: u32,
    #[serde(flatten)]
    stored: &'a Stored,
}

/// The file's version 1, from before a library had an ID and more than one address.
#[derive(Deserialize)]
struct StoredV1 {
    active: Option<String>,
    libraries: Vec<LibraryV1>,
}

#[derive(Deserialize)]
struct LibraryV1 {
    /// The library's address, which named it too.
    base: String,
    name: String,
    user_name: String,
    device_name: String,
    device_id: i64,
    /// A file written before roles were kept has none.
    #[serde(default)]
    role: Option<String>,
}

impl From<StoredV1> for Stored {
    fn from(old: StoredV1) -> Stored {
        Stored {
            active: old.active,
            libraries: old
                .libraries
                .into_iter()
                .map(|library| StoredLibrary {
                    library_id: None,
                    addresses: vec![library.base],
                    name: library.name,
                    user_name: library.user_name,
                    device_name: library.device_name,
                    device_id: library.device_id,
                    role: library.role,
                })
                .collect(),
        }
    }
}

/// What a parsed file holds, by its version; `None` for a version this build does not
/// know or a shape that is not its version's. A library with no address is left out.
fn read(file: &Value) -> Option<Stored> {
    match file.get("version")?.as_u64()? {
        1 => StoredV1::deserialize(file).ok().map(Stored::from),
        2 => {
            let mut stored = Stored::deserialize(file).ok()?;
            stored
                .libraries
                .retain(|library| !library.addresses.is_empty());
            Some(stored)
        }
        _ => None,
    }
}

pub struct Store {
    dir: PathBuf,
}

impl Store {
    pub fn new(dir: PathBuf) -> Store {
        Store { dir }
    }

    /// What the file holds. A missing file is nothing; one that does not parse, or is of
    /// a version this build does not know, is moved aside to `libraries.json.damaged` and
    /// is nothing too. A file of version 1 is read and left as it is.
    pub fn load(&self) -> io::Result<Stored> {
        let file = filestore::load::<Value>(&self.dir, FILE, |file| read(file).is_some())?;
        Ok(file.as_ref().and_then(read).unwrap_or_default())
    }

    /// Writes the file whole: to a temporary file, then renamed over the old one.
    pub fn save(&self, stored: &Stored) -> io::Result<()> {
        filestore::save(
            &self.dir,
            FILE,
            &File {
                version: VERSION,
                stored,
            },
        )
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    fn dir(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("hoard-core-store-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        dir
    }

    fn sample() -> Stored {
        Stored {
            active: Some("ab".repeat(16)),
            libraries: vec![StoredLibrary {
                library_id: Some("ab".repeat(16)),
                addresses: vec!["http://a:1".into(), "http://b:1".into()],
                name: "lounge".into(),
                user_name: "ann".into(),
                device_name: "Phone".into(),
                device_id: 7,
                role: Some("viewer".into()),
            }],
        }
    }

    #[test]
    fn a_saved_file_loads_and_leaves_no_temporary_file() {
        let dir = dir("roundtrip");
        let store = Store::new(dir.clone());
        assert_eq!(store.load().unwrap(), Stored::default());
        store.save(&sample()).unwrap();
        store.save(&sample()).unwrap();
        assert_eq!(store.load().unwrap(), sample());
        let names: Vec<_> = fs::read_dir(&dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect();
        assert_eq!(names, [FILE]);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn a_damaged_file_is_moved_aside_and_the_store_starts_empty() {
        let dir = dir("damaged");
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join(FILE), b"{\"version\": 2, \"libr").unwrap();
        let store = Store::new(dir.clone());
        assert_eq!(store.load().unwrap(), Stored::default());
        assert!(dir.join("libraries.json.damaged").exists());
        assert!(!dir.join(FILE).exists());
        // And it can be written again.
        store.save(&sample()).unwrap();
        assert_eq!(store.load().unwrap(), sample());
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn a_file_of_another_version_is_set_aside_too() {
        let dir = dir("version");
        fs::create_dir_all(&dir).unwrap();
        fs::write(
            dir.join(FILE),
            br#"{"version": 3, "active": null, "libraries": []}"#,
        )
        .unwrap();
        assert_eq!(Store::new(dir.clone()).load().unwrap(), Stored::default());
        assert!(dir.join("libraries.json.damaged").exists());
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn a_file_of_version_1_loads_each_library_at_its_one_address_and_is_left_as_it_is() {
        let dir = dir("version-1");
        fs::create_dir_all(&dir).unwrap();
        let old = br#"{"version": 1, "active": "http://b:1", "libraries": [
            {"base": "http://a:1", "name": "lounge", "user_name": "ann",
             "device_name": "Phone", "device_id": 7},
            {"base": "http://b:1", "name": "attic", "user_name": "bob",
             "device_name": "Tablet", "device_id": 8, "role": "viewer"}]}"#;
        fs::write(dir.join(FILE), old).unwrap();
        let library = |address: &str, name: &str, user: &str, device: &str| StoredLibrary {
            library_id: None,
            addresses: vec![address.into()],
            name: name.into(),
            user_name: user.into(),
            device_name: device.into(),
            device_id: 7,
            role: None,
        };
        let expected = Stored {
            active: Some("http://b:1".into()),
            libraries: vec![
                library("http://a:1", "lounge", "ann", "Phone"),
                StoredLibrary {
                    device_id: 8,
                    role: Some("viewer".into()),
                    ..library("http://b:1", "attic", "bob", "Tablet")
                },
            ],
        };
        let store = Store::new(dir.clone());
        assert_eq!(store.load().unwrap(), expected);
        assert_eq!(expected.libraries[0].id(), "http://a:1");
        assert_eq!(fs::read(dir.join(FILE)).unwrap(), old);
        assert!(!dir.join("libraries.json.damaged").exists());

        // A change writes it as version 2, which loads the same.
        store.save(&expected).unwrap();
        let written: Value = serde_json::from_slice(&fs::read(dir.join(FILE)).unwrap()).unwrap();
        assert_eq!(written["version"], 2);
        assert_eq!(store.load().unwrap(), expected);

        // One with no libraries is read too, not set aside.
        fs::write(
            dir.join(FILE),
            br#"{"version": 1, "active": null, "libraries": []}"#,
        )
        .unwrap();
        assert_eq!(store.load().unwrap(), Stored::default());
        assert!(!dir.join("libraries.json.damaged").exists());
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn a_library_with_no_address_is_left_out() {
        let dir = dir("no-address");
        let store = Store::new(dir.clone());
        let mut stored = sample();
        stored.libraries.push(StoredLibrary {
            library_id: Some("cd".repeat(16)),
            addresses: vec![],
            ..stored.libraries[0].clone()
        });
        store.save(&stored).unwrap();
        assert_eq!(store.load().unwrap(), sample());
        let _ = fs::remove_dir_all(dir);
    }
}
