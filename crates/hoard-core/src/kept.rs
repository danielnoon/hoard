//! What the device keeps per library between uses: `kept.json`, beside `libraries.json`
//! (docs/design/core.md, "Platform seams"). Nothing secret is in it.

use std::collections::BTreeMap;
use std::io;
use std::path::PathBuf;
use std::sync::Mutex;

use serde::{Deserialize, Serialize};

use crate::filestore;
use crate::shell::{LastShown, Place};

const FILE: &str = "kept.json";
const VERSION: u32 = 1;

/// What is kept of one library. Each field has a default, so that a later slice adds
/// one without a new version.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
struct Library {
    #[serde(default)]
    last_shown: Option<LastShown>,
    /// The order kept for each place, as the server's sort text, by [`place_key`].
    #[serde(default)]
    orders: BTreeMap<String, String>,
}

/// How `kept.json` names a place.
fn place_key(place: Place) -> String {
    match place {
        Place::All => "all".to_owned(),
        Place::Inbox => "inbox".to_owned(),
        Place::Trash => "trash".to_owned(),
        Place::Collections => "collections".to_owned(),
        Place::Tags => "tags".to_owned(),
        Place::Collection { id } => format!("collection:{id}"),
        Place::Tag { id } => format!("tag:{id}"),
    }
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct File {
    version: u32,
    libraries: BTreeMap<String, Library>,
}

/// The kept file, loaded once and written whole at each change.
pub(crate) struct Kept {
    dir: PathBuf,
    file: Mutex<File>,
}

impl Kept {
    /// Loads `kept.json` from `dir`. A missing file is nothing; one that does not parse
    /// or is of another version is moved aside to `kept.json.damaged`.
    pub(crate) fn load(dir: PathBuf) -> io::Result<Kept> {
        let file =
            filestore::load::<File>(&dir, FILE, |file| file.version == VERSION)?.unwrap_or(File {
                version: VERSION,
                libraries: BTreeMap::new(),
            });
        Ok(Kept {
            dir,
            file: Mutex::new(file),
        })
    }

    pub(crate) fn last_shown(&self, library: &str) -> Option<LastShown> {
        self.file
            .lock()
            .expect("kept lock")
            .libraries
            .get(library)
            .and_then(|kept| kept.last_shown)
    }

    /// Keeps `shown` for `library` and saves at once. A failed save changes nothing.
    pub(crate) fn keep_last_shown(&self, library: &str, shown: LastShown) -> io::Result<()> {
        self.change(|file| {
            file.libraries
                .entry(library.to_owned())
                .or_default()
                .last_shown = Some(shown);
            true
        })
    }

    /// The order kept for `place` in `library`, as the server's sort text.
    pub(crate) fn order(&self, library: &str, place: Place) -> Option<String> {
        self.file
            .lock()
            .expect("kept lock")
            .libraries
            .get(library)
            .and_then(|kept| kept.orders.get(&place_key(place)).cloned())
    }

    /// Keeps `order`, a sort's text, for `place` in `library` and saves at once.
    pub(crate) fn keep_order(&self, library: &str, place: Place, order: &str) -> io::Result<()> {
        self.change(|file| {
            file.libraries
                .entry(library.to_owned())
                .or_default()
                .orders
                .insert(place_key(place), order.to_owned());
            true
        })
    }

    /// Drops what is kept of `library`.
    pub(crate) fn forget(&self, library: &str) -> io::Result<()> {
        self.change(|file| file.libraries.remove(library).is_some())
    }

    fn change(&self, change: impl FnOnce(&mut File) -> bool) -> io::Result<()> {
        let mut file = self.file.lock().expect("kept lock");
        let mut next = File {
            version: VERSION,
            libraries: file.libraries.clone(),
        };
        if change(&mut next) {
            filestore::save(&self.dir, FILE, &next)?;
            *file = next;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;
    use crate::shell::Place;

    fn dir(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("hoard-core-kept-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        dir
    }

    fn shown(place: Place, position: u64) -> LastShown {
        LastShown { place, position }
    }

    #[test]
    fn what_is_kept_is_there_after_loading_again_for_each_kind_of_place() {
        let dir = dir("places");
        let places = [
            Place::All,
            Place::Inbox,
            Place::Trash,
            Place::Collections,
            Place::Tags,
            Place::Collection { id: 7 },
            Place::Tag { id: 9 },
        ];
        for (index, place) in places.into_iter().enumerate() {
            let kept = Kept::load(dir.clone()).unwrap();
            let last = shown(place, index as u64 * 10);
            kept.keep_last_shown("lib", last).unwrap();
            assert_eq!(kept.last_shown("lib"), Some(last));
            assert_eq!(
                Kept::load(dir.clone()).unwrap().last_shown("lib"),
                Some(last)
            );
        }
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn each_library_has_its_own_and_forgetting_removes_only_that_one() {
        let dir = dir("own");
        let kept = Kept::load(dir.clone()).unwrap();
        assert_eq!(kept.last_shown("a"), None);
        kept.keep_last_shown("a", shown(Place::Inbox, 3)).unwrap();
        kept.keep_last_shown("b", shown(Place::Trash, 4)).unwrap();
        assert_eq!(kept.last_shown("a"), Some(shown(Place::Inbox, 3)));
        assert_eq!(kept.last_shown("b"), Some(shown(Place::Trash, 4)));
        kept.forget("a").unwrap();
        let again = Kept::load(dir.clone()).unwrap();
        assert_eq!(again.last_shown("a"), None);
        assert_eq!(again.last_shown("b"), Some(shown(Place::Trash, 4)));
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn a_damaged_file_or_one_of_another_version_is_moved_aside() {
        for (name, content) in [
            ("damaged", &b"{\"version\": 1, \"libr"[..]),
            ("version", br#"{"version": 2, "libraries": {}}"#),
        ] {
            let dir = dir(name);
            fs::create_dir_all(&dir).unwrap();
            fs::write(dir.join(FILE), content).unwrap();
            let kept = Kept::load(dir.clone()).unwrap();
            assert_eq!(kept.last_shown("a"), None);
            assert!(dir.join("kept.json.damaged").exists(), "{name}");
            assert!(!dir.join(FILE).exists(), "{name}");
            // And it can be written again.
            kept.keep_last_shown("a", shown(Place::All, 1)).unwrap();
            assert_eq!(
                Kept::load(dir.clone()).unwrap().last_shown("a"),
                Some(shown(Place::All, 1))
            );
            let _ = fs::remove_dir_all(dir);
        }
    }

    #[test]
    fn a_write_goes_to_a_temporary_file_renamed_over_the_old_one() {
        let dir = dir("atomic");
        let kept = Kept::load(dir.clone()).unwrap();
        kept.keep_last_shown("a", shown(Place::All, 1)).unwrap();
        kept.keep_last_shown("a", shown(Place::All, 2)).unwrap();
        let mut names: Vec<_> = fs::read_dir(&dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        assert_eq!(names, [FILE]);
        // A stale temporary file from an interrupted write does not matter.
        fs::write(dir.join("kept.json.tmp"), b"half").unwrap();
        kept.keep_last_shown("a", shown(Place::All, 3)).unwrap();
        assert_eq!(
            Kept::load(dir.clone()).unwrap().last_shown("a"),
            Some(shown(Place::All, 3))
        );
        assert!(!dir.join("kept.json.tmp").exists());
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn a_file_in_the_documented_form_loads() {
        let dir = dir("extra");
        fs::create_dir_all(&dir).unwrap();
        fs::write(
            dir.join(FILE),
            br#"{"version":1,"libraries":{"a":{"last_shown":{"place":"Inbox","position":5}}}}"#,
        )
        .unwrap();
        assert_eq!(
            Kept::load(dir.clone()).unwrap().last_shown("a"),
            Some(shown(Place::Inbox, 5))
        );
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn an_order_is_kept_per_place_and_a_file_from_before_orders_loads() {
        let dir = dir("orders");
        let kept = Kept::load(dir.clone()).unwrap();
        assert_eq!(kept.order("a", Place::All), None);
        kept.keep_order("a", Place::All, "title:asc").unwrap();
        kept.keep_order("a", Place::Collection { id: 4 }, "random:9")
            .unwrap();
        kept.keep_last_shown("a", shown(Place::All, 1)).unwrap();
        let again = Kept::load(dir.clone()).unwrap();
        assert_eq!(again.order("a", Place::All).as_deref(), Some("title:asc"));
        assert_eq!(
            again.order("a", Place::Collection { id: 4 }).as_deref(),
            Some("random:9")
        );
        assert_eq!(again.order("a", Place::Collection { id: 5 }), None);
        assert_eq!(again.order("b", Place::All), None);
        let text = fs::read_to_string(dir.join(FILE)).unwrap();
        assert!(text.contains("\"collection:4\""), "{text}");
        // What a version of this file from before the orders held still loads.
        fs::write(
            dir.join(FILE),
            br#"{"version":1,"libraries":{"a":{"last_shown":{"place":"Inbox","position":5}}}}"#,
        )
        .unwrap();
        let old = Kept::load(dir.clone()).unwrap();
        assert_eq!(old.last_shown("a"), Some(shown(Place::Inbox, 5)));
        assert_eq!(old.order("a", Place::All), None);
        old.keep_order("a", Place::Tags, "added:desc").unwrap();
        assert_eq!(old.last_shown("a"), Some(shown(Place::Inbox, 5)));
        let _ = fs::remove_dir_all(dir);
    }
}
