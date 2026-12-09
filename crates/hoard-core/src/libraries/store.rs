//! The per-device file of paired libraries: `libraries.json` in the directory the
//! platform gives (docs/design/core.md, "Platform seams"). Nothing secret is in it.

use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

const FILE: &str = "libraries.json";
const VERSION: u32 = 1;

/// A paired library as the file keeps it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StoredLibrary {
    pub base: String,
    pub name: String,
    pub user_name: String,
    pub device_name: String,
    pub device_id: i64,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Stored {
    pub active: Option<String>,
    pub libraries: Vec<StoredLibrary>,
}

#[derive(Serialize, Deserialize)]
struct File {
    version: u32,
    #[serde(flatten)]
    stored: Stored,
}

pub struct Store {
    dir: PathBuf,
}

impl Store {
    pub fn new(dir: PathBuf) -> Store {
        Store { dir }
    }

    fn path(&self) -> PathBuf {
        self.dir.join(FILE)
    }

    /// What the file holds. A missing file is nothing; one that does not parse is moved
    /// aside to `libraries.json.damaged` and is nothing too.
    pub fn load(&self) -> io::Result<Stored> {
        fs::create_dir_all(&self.dir)?;
        let path = self.path();
        let bytes = match fs::read(&path) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                return Ok(Stored::default());
            }
            Err(error) => return Err(error),
        };
        match serde_json::from_slice::<File>(&bytes) {
            Ok(file) if file.version == VERSION => Ok(file.stored),
            _ => {
                let mut aside = path.clone().into_os_string();
                aside.push(".damaged");
                fs::rename(&path, Path::new(&aside))?;
                Ok(Stored::default())
            }
        }
    }

    /// Writes the file whole: to a temporary file, then renamed over the old one.
    pub fn save(&self, stored: &Stored) -> io::Result<()> {
        fs::create_dir_all(&self.dir)?;
        let bytes = serde_json::to_vec_pretty(&File {
            version: VERSION,
            stored: stored.clone(),
        })
        .map_err(io::Error::other)?;
        let temporary = self.dir.join(format!("{FILE}.tmp"));
        let mut file = fs::File::create(&temporary)?;
        file.write_all(&bytes)?;
        file.sync_all()?;
        drop(file);
        fs::rename(&temporary, self.path())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dir(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("hoard-core-store-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        dir
    }

    fn sample() -> Stored {
        Stored {
            active: Some("http://a:1".into()),
            libraries: vec![StoredLibrary {
                base: "http://a:1".into(),
                name: "lounge".into(),
                user_name: "ann".into(),
                device_name: "Phone".into(),
                device_id: 7,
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
        fs::write(dir.join(FILE), b"{\"version\": 1, \"libr").unwrap();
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
            br#"{"version": 2, "active": null, "libraries": []}"#,
        )
        .unwrap();
        assert_eq!(Store::new(dir.clone()).load().unwrap(), Stored::default());
        assert!(dir.join("libraries.json.damaged").exists());
        let _ = fs::remove_dir_all(dir);
    }
}
