//! What the device keeps per library between uses: `kept.json`, beside `libraries.json`
//! (docs/design/core.md, "Platform seams"). Nothing secret is in it.

use std::collections::BTreeMap;
use std::io;
use std::path::PathBuf;
use std::sync::Mutex;

use serde::{Deserialize, Serialize};

use crate::filestore;
use crate::grid::RecentSearch;
use crate::runtime::blocking;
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
    /// The last searches submitted, newest first.
    #[serde(default)]
    recent_searches: Vec<StoredSearch>,
}

/// The most recent searches a library keeps.
const MOST_RECENT: usize = 10;

/// A recent search as `kept.json` writes it: the place as [`place_key`] names it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct StoredSearch {
    text: String,
    place: String,
    everywhere: bool,
}

/// Puts `search` first in `list`, with no other of the same text and at most
/// [`MOST_RECENT`] in all.
fn add_recent(list: &mut Vec<StoredSearch>, search: StoredSearch) {
    let text = search.text.trim().to_owned();
    list.retain(|kept| kept.text.trim() != text);
    list.insert(0, StoredSearch { text, ..search });
    list.truncate(MOST_RECENT);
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

/// The place `key` names, as [`place_key`] writes it.
fn place_of_key(key: &str) -> Option<Place> {
    Some(match key {
        "all" => Place::All,
        "inbox" => Place::Inbox,
        "trash" => Place::Trash,
        "collections" => Place::Collections,
        "tags" => Place::Tags,
        _ => {
            let (kind, id) = key.split_once(':')?;
            let id = id.parse().ok()?;
            match kind {
                "collection" => Place::Collection { id },
                "tag" => Place::Tag { id },
                _ => return None,
            }
        }
    })
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct File {
    version: u32,
    libraries: BTreeMap<String, Library>,
}

/// The kept file, loaded once and written whole at each change.
pub(crate) struct Kept {
    dir: PathBuf,
    /// Held through a change and its save, so that each is made to what the last left.
    /// Taken before `file`.
    writing: Mutex<()>,
    /// What is saved. Not held during a save, so a reader never waits for one.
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
            writing: Mutex::new(()),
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

    /// Forgets the order kept for `place` in `library` and saves at once; with `only`,
    /// just when the kept text is that one.
    pub(crate) fn forget_order(
        &self,
        library: &str,
        place: Place,
        only: Option<&str>,
    ) -> io::Result<()> {
        self.change(|file| {
            let Some(kept) = file.libraries.get_mut(library) else {
                return false;
            };
            let key = place_key(place);
            let named = kept
                .orders
                .get(&key)
                .is_some_and(|order| only.is_none_or(|only| only == order));
            named && kept.orders.remove(&key).is_some()
        })
    }

    /// The searches kept for `library`, newest first. An entry whose place is not one this
    /// build knows is left out.
    pub(crate) fn recent_searches(&self, library: &str) -> Vec<RecentSearch> {
        self.file
            .lock()
            .expect("kept lock")
            .libraries
            .get(library)
            .map(|kept| {
                kept.recent_searches
                    .iter()
                    .filter_map(|stored| {
                        Some(RecentSearch {
                            text: stored.text.clone(),
                            place: place_of_key(&stored.place)?,
                            everywhere: stored.everywhere,
                        })
                    })
                    .collect()
            })
            .unwrap_or_default()
    }

    /// Keeps `search` as the newest of `library`'s recent searches and saves at once.
    pub(crate) fn keep_search(&self, library: &str, search: &RecentSearch) -> io::Result<()> {
        self.change(|file| {
            add_recent(
                &mut file
                    .libraries
                    .entry(library.to_owned())
                    .or_default()
                    .recent_searches,
                StoredSearch {
                    text: search.text.clone(),
                    place: place_key(search.place),
                    everywhere: search.everywhere,
                },
            );
            true
        })
    }

    /// Removes the recent search of `library` with the text, place and scope of
    /// `search`, and saves at once.
    pub(crate) fn drop_search(&self, library: &str, search: &RecentSearch) -> io::Result<()> {
        self.change(|file| {
            let Some(kept) = file.libraries.get_mut(library) else {
                return false;
            };
            let (text, place) = (search.text.trim(), place_key(search.place));
            let before = kept.recent_searches.len();
            kept.recent_searches.retain(|stored| {
                stored.text.trim() != text
                    || stored.place != place
                    || stored.everywhere != search.everywhere
            });
            kept.recent_searches.len() != before
        })
    }

    /// Empties `library`'s recent searches and saves at once.
    pub(crate) fn forget_searches(&self, library: &str) -> io::Result<()> {
        self.change(|file| {
            file.libraries
                .get_mut(library)
                .is_some_and(|kept| !std::mem::take(&mut kept.recent_searches).is_empty())
        })
    }

    /// Drops what is kept of `library`.
    pub(crate) fn forget(&self, library: &str) -> io::Result<()> {
        self.change(|file| file.libraries.remove(library).is_some())
    }

    /// Keeps of `new` what is kept of `old` too, unless something is kept of `new` already,
    /// which stays. Whether it did.
    pub(crate) fn copy(&self, old: &str, new: &str) -> io::Result<bool> {
        let mut copied = false;
        self.change(|file| {
            if !file.libraries.contains_key(new)
                && let Some(kept) = file.libraries.get(old).cloned()
            {
                file.libraries.insert(new.to_owned(), kept);
                copied = true;
            }
            copied
        })?;
        Ok(copied)
    }

    fn change(&self, change: impl FnOnce(&mut File) -> bool) -> io::Result<()> {
        blocking(|| {
            let _writing = self.writing.lock().expect("kept writer's lock");
            let mut next = File {
                version: VERSION,
                libraries: self.file.lock().expect("kept lock").libraries.clone(),
            };
            if change(&mut next) {
                filestore::save(&self.dir, FILE, &next)?;
                *self.file.lock().expect("kept lock") = next;
            }
            Ok(())
        })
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

    fn search(text: &str, place: Place, everywhere: bool) -> RecentSearch {
        RecentSearch {
            text: text.to_owned(),
            place,
            everywhere,
        }
    }

    #[test]
    fn recent_searches_are_newest_first_ten_at_most_and_each_text_once() {
        let dir = dir("recent");
        let kept = Kept::load(dir.clone()).unwrap();
        assert!(kept.recent_searches("a").is_empty());
        for n in 0..12 {
            kept.keep_search("a", &search(&format!("q{n}"), Place::All, true))
                .unwrap();
        }
        let list = kept.recent_searches("a");
        assert_eq!(list.len(), 10);
        assert_eq!(list[0].text, "q11");
        assert_eq!(list[9].text, "q2");
        // The same text again moves to the front, with its new place and scope.
        kept.keep_search("a", &search("q5", Place::Tag { id: 3 }, false))
            .unwrap();
        let list = kept.recent_searches("a");
        assert_eq!(list.len(), 10);
        assert_eq!(list[0], search("q5", Place::Tag { id: 3 }, false));
        assert_eq!(list.iter().filter(|s| s.text == "q5").count(), 1);
        assert_eq!(list[1].text, "q11");
        // Another library has its own, and they survive loading again.
        assert!(kept.recent_searches("b").is_empty());
        let again = Kept::load(dir.clone()).unwrap();
        assert_eq!(again.recent_searches("a"), list);
        let text = fs::read_to_string(dir.join(FILE)).unwrap();
        assert!(text.contains("\"tag:3\""), "{text}");
        again.forget_searches("a").unwrap();
        assert!(again.recent_searches("a").is_empty());
        assert!(
            Kept::load(dir.clone())
                .unwrap()
                .recent_searches("a")
                .is_empty()
        );
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn a_places_order_is_forgotten_and_only_the_one_named_when_one_is() {
        let dir = dir("forget-order");
        let kept = Kept::load(dir.clone()).unwrap();
        let place = Place::Collection { id: 4 };
        kept.keep_order("a", place, "title:asc").unwrap();
        kept.keep_order("a", Place::All, "added:asc").unwrap();
        kept.keep_search("a", &search("red", place, false)).unwrap();
        kept.forget_order("a", place, Some("size:asc")).unwrap();
        assert_eq!(kept.order("a", place).as_deref(), Some("title:asc"));
        kept.forget_order("a", place, Some("title:asc")).unwrap();
        assert_eq!(kept.order("a", place), None);
        kept.keep_order("a", place, "title:asc").unwrap();
        kept.forget_order("a", place, None).unwrap();
        let again = Kept::load(dir.clone()).unwrap();
        assert_eq!(again.order("a", place), None);
        assert_eq!(again.order("a", Place::All).as_deref(), Some("added:asc"));
        assert_eq!(again.recent_searches("a").len(), 1);
        // Nothing to forget writes nothing.
        fs::remove_file(dir.join(FILE)).unwrap();
        again.forget_order("a", place, None).unwrap();
        again.forget_order("b", Place::All, None).unwrap();
        assert!(!dir.join(FILE).exists());
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn a_search_is_dropped_by_its_text_place_and_scope() {
        let dir = dir("drop-search");
        let kept = Kept::load(dir.clone()).unwrap();
        kept.keep_search("a", &search("red", Place::All, true))
            .unwrap();
        kept.keep_search("a", &search("blue", Place::All, true))
            .unwrap();
        for other in [
            search("red", Place::Inbox, true),
            search("red", Place::All, false),
            search("green", Place::All, true),
        ] {
            kept.drop_search("a", &other).unwrap();
        }
        assert_eq!(kept.recent_searches("a").len(), 2);
        kept.drop_search("a", &search(" red ", Place::All, true))
            .unwrap();
        let again = Kept::load(dir.clone()).unwrap();
        assert_eq!(
            again.recent_searches("a"),
            vec![search("blue", Place::All, true)]
        );
        fs::remove_file(dir.join(FILE)).unwrap();
        again
            .drop_search("b", &search("blue", Place::All, true))
            .unwrap();
        assert!(!dir.join(FILE).exists());
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn a_text_is_kept_and_compared_trimmed() {
        let mut list = Vec::new();
        for text in ["red", " red ", "blue"] {
            add_recent(
                &mut list,
                StoredSearch {
                    text: text.into(),
                    place: "all".into(),
                    everywhere: true,
                },
            );
        }
        let texts: Vec<_> = list.iter().map(|s| s.text.as_str()).collect();
        assert_eq!(texts, ["blue", "red"]);
    }

    #[test]
    fn a_file_from_before_recent_searches_loads_and_an_unknown_place_is_left_out() {
        let dir = dir("recent-old");
        fs::create_dir_all(&dir).unwrap();
        fs::write(
            dir.join(FILE),
            br#"{"version":1,"libraries":{"a":{"last_shown":{"place":"Inbox","position":5}}}}"#,
        )
        .unwrap();
        let kept = Kept::load(dir.clone()).unwrap();
        assert!(kept.recent_searches("a").is_empty());
        fs::write(
            dir.join(FILE),
            br#"{"version":1,"libraries":{"a":{"recent_searches":[
                {"text":"x","place":"somewhere:1","everywhere":false},
                {"text":"y","place":"collection:2","everywhere":true}]}}}"#,
        )
        .unwrap();
        let kept = Kept::load(dir.clone()).unwrap();
        assert_eq!(
            kept.recent_searches("a"),
            vec![search("y", Place::Collection { id: 2 }, true)]
        );
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn a_copy_keeps_the_same_of_both_unless_the_new_name_has_something() {
        let dir = dir("copy");
        let shown = |position| LastShown {
            place: Place::Inbox,
            position,
        };
        let kept = Kept::load(dir.clone()).unwrap();
        kept.keep_last_shown("old", shown(3)).unwrap();
        kept.keep_order("old", Place::All, "title:asc").unwrap();
        assert!(kept.copy("old", "new").unwrap());
        kept.keep_last_shown("older", shown(9)).unwrap();
        assert!(!kept.copy("older", "new").unwrap());
        assert!(!kept.copy("nothing", "newer").unwrap());
        // And it is on the disk.
        for kept in [kept, Kept::load(dir.clone()).unwrap()] {
            assert_eq!(kept.last_shown("new"), Some(shown(3)));
            assert_eq!(kept.order("new", Place::All).as_deref(), Some("title:asc"));
            assert_eq!(kept.last_shown("old"), Some(shown(3)));
            assert_eq!(kept.last_shown("newer"), None);
        }
        let _ = fs::remove_dir_all(dir);
    }
}
