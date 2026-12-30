//! How the per-device JSON files are read and written: `libraries.json` and `kept.json`
//! (docs/design/core.md, "Platform seams").

use std::fs;
use std::io::{self, Write};
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};

use serde::Serialize;
use serde::de::DeserializeOwned;

/// What `name` in `dir` holds, when it parses and `accept` takes it. A missing file is
/// `None`; one that does not parse, or `accept` refuses, is moved aside to
/// `<name>.damaged` and is `None` too. So is a path that cannot be read as a file (a
/// directory, no permission), after a try at moving it aside, and one that cannot be
/// moved aside: the device starts empty rather than not at all.
pub(crate) fn load<T: DeserializeOwned>(
    dir: &Path,
    name: &str,
    accept: impl Fn(&T) -> bool,
) -> io::Result<Option<T>> {
    fs::create_dir_all(dir)?;
    let path = dir.join(name);
    let bytes = match fs::read(&path) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(_) => {
            let _ = fs::rename(&path, dir.join(format!("{name}.damaged")));
            return Ok(None);
        }
    };
    match serde_json::from_slice::<T>(&bytes) {
        Ok(value) if accept(&value) => Ok(Some(value)),
        _ => {
            let _ = fs::rename(&path, dir.join(format!("{name}.damaged")));
            Ok(None)
        }
    }
}

/// Counts the temporary files this process has made, so that no two writes share one.
static WRITES: AtomicU64 = AtomicU64::new(0);

/// What a test does as a save into a directory begins: a slow disk's part.
#[cfg(test)]
type Hook = std::sync::Arc<dyn Fn() + Send + Sync>;
#[cfg(test)]
static BEFORE_SAVES: std::sync::Mutex<Vec<(std::path::PathBuf, Hook)>> =
    std::sync::Mutex::new(Vec::new());

/// Has every save into `dir` from now on call `hook` first.
#[cfg(test)]
pub(crate) fn before_saves(dir: &Path, hook: impl Fn() + Send + Sync + 'static) {
    let mut hooks = BEFORE_SAVES.lock().expect("hooks lock");
    hooks.push((dir.to_owned(), std::sync::Arc::new(hook)));
}

/// Writes `name` in `dir` whole: to a temporary file named for the process and the
/// write, then renamed over the old one, and the directory synced.
pub(crate) fn save(dir: &Path, name: &str, value: &impl Serialize) -> io::Result<()> {
    #[cfg(test)]
    {
        let hooks = BEFORE_SAVES.lock().expect("hooks lock").clone();
        for (_, hook) in hooks.iter().filter(|(of, _)| of == dir) {
            hook();
        }
    }
    fs::create_dir_all(dir)?;
    let bytes = serde_json::to_vec_pretty(value).map_err(io::Error::other)?;
    let n = WRITES.fetch_add(1, Ordering::Relaxed);
    let temporary = dir.join(format!("{name}.{}.{n}.tmp", std::process::id()));
    let written = (|| {
        let mut file = fs::File::create(&temporary)?;
        file.write_all(&bytes)?;
        file.sync_all()?;
        drop(file);
        fs::rename(&temporary, dir.join(name))
    })();
    if let Err(error) = written {
        let _ = fs::remove_file(&temporary);
        return Err(error);
    }
    // The new file is in place; the rename is kept across a crash only once the
    // directory is on disk, which is tried and not required.
    #[cfg(unix)]
    let _ = fs::File::open(dir).and_then(|directory| directory.sync_all());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dir(name: &str) -> std::path::PathBuf {
        let dir =
            std::env::temp_dir().join(format!("hoard-filestore-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    fn a_file_that_is_a_directory_loads_as_nothing() {
        let dir = dir("directory");
        fs::create_dir_all(dir.join("a.json")).unwrap();
        let loaded = load::<Vec<u8>>(&dir, "a.json", |_| true).unwrap();
        assert_eq!(loaded, None);
    }

    #[test]
    fn a_failed_save_leaves_no_temporary_file() {
        let dir = dir("failed");
        fs::create_dir_all(dir.join("a.json").join("in")).unwrap();
        assert!(save(&dir, "a.json", &vec![1]).is_err());
        let names: Vec<_> = fs::read_dir(&dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(names, ["a.json"]);
    }

    #[test]
    fn saves_leave_no_temporary_file_and_name_them_apart() {
        let dir = dir("saves");
        save(&dir, "a.json", &vec![1]).unwrap();
        save(&dir, "a.json", &vec![2]).unwrap();
        let names: Vec<_> = fs::read_dir(&dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(names, ["a.json"]);
        assert_eq!(
            load::<Vec<u8>>(&dir, "a.json", |_| true).unwrap(),
            Some(vec![2])
        );
        let first = WRITES.fetch_add(0, Ordering::Relaxed);
        save(&dir, "a.json", &vec![3]).unwrap();
        assert!(WRITES.load(Ordering::Relaxed) > first);
    }
}
