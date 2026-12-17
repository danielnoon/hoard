//! Reading the folders the user gave, before their files become rows.

use std::fs;
use std::path::{Path, PathBuf};

/// A file found, or a path that could not be read.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Found {
    pub name: String,
    pub size: u64,
    /// `None` when the path could not be read.
    pub path: Option<PathBuf>,
}

/// The files of `paths`, in order; a folder's entries by the bytes of their names, folders
/// read through where they stand. Names starting with a dot inside a folder, and symlinked
/// folders, are passed over; a symlinked file is taken.
pub(super) fn walk(paths: &[String]) -> Vec<Found> {
    let mut found = Vec::new();
    for path in paths {
        let path = Path::new(path);
        match fs::metadata(path) {
            Ok(meta) if meta.is_dir() => folder(path, &mut found),
            Ok(meta) => found.push(file(path, meta.len())),
            Err(_) => found.push(unreadable(path)),
        }
    }
    found
}

fn name_of(path: &Path) -> String {
    path.file_name()
        .unwrap_or(path.as_os_str())
        .to_string_lossy()
        .into_owned()
}

fn file(path: &Path, size: u64) -> Found {
    Found {
        name: name_of(path),
        size,
        path: Some(path.to_owned()),
    }
}

fn unreadable(path: &Path) -> Found {
    Found {
        name: name_of(path),
        size: 0,
        path: None,
    }
}

fn folder(path: &Path, found: &mut Vec<Found>) {
    let Ok(entries) = fs::read_dir(path) else {
        found.push(unreadable(path));
        return;
    };
    let mut names = Vec::new();
    for entry in entries {
        match entry {
            Ok(entry) => names.push(entry.file_name()),
            Err(_) => found.push(unreadable(path)),
        }
    }
    names.sort_by(|a, b| a.as_encoded_bytes().cmp(b.as_encoded_bytes()));
    for name in names {
        if name.to_string_lossy().starts_with('.') {
            continue;
        }
        let path = path.join(name);
        let Ok(meta) = fs::symlink_metadata(&path) else {
            found.push(unreadable(&path));
            continue;
        };
        if meta.is_dir() {
            folder(&path, found);
        } else if meta.is_symlink() {
            match fs::metadata(&path) {
                Ok(target) if target.is_file() => found.push(file(&path, target.len())),
                Ok(_) => {}
                Err(_) => found.push(unreadable(&path)),
            }
        } else if meta.is_file() {
            found.push(file(&path, meta.len()));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::{Measured, measure_paths};

    fn write(path: &std::path::Path, bytes: usize) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, vec![0u8; bytes]).unwrap();
    }

    #[test]
    fn a_folder_is_counted_by_the_walk_and_a_file_and_a_missing_path_as_one_file() {
        let dir = std::env::temp_dir().join(format!("hoard-measure-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        write(&dir.join("pics/a.bin"), 10);
        write(&dir.join("pics/.hidden.bin"), 100);
        write(&dir.join("pics/.hidden/x.bin"), 100);
        write(&dir.join("pics/sub/b.bin"), 5);
        write(&dir.join("one.bin"), 7);
        let (pics, one, missing) = (
            dir.join("pics").to_string_lossy().into_owned(),
            dir.join("one.bin").to_string_lossy().into_owned(),
            dir.join("missing").to_string_lossy().into_owned(),
        );
        let measured = measure_paths(vec![pics.clone(), one.clone(), missing.clone()]);
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(
            measured,
            vec![
                Measured {
                    path: pics,
                    files: 2,
                    bytes: 15,
                    folder: true
                },
                Measured {
                    path: one,
                    files: 1,
                    bytes: 7,
                    folder: false
                },
                Measured {
                    path: missing,
                    files: 1,
                    bytes: 0,
                    folder: false
                },
            ]
        );
    }

    #[test]
    fn a_symlinked_folder_inside_a_folder_is_not_followed() {
        let dir = std::env::temp_dir().join(format!("hoard-measure-link-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        write(&dir.join("pics/a.bin"), 10);
        write(&dir.join("elsewhere/b.bin"), 100);
        if std::os::unix::fs::symlink(dir.join("elsewhere"), dir.join("pics/link")).is_err() {
            // A system that cannot make a symlink has nothing to show here.
            let _ = std::fs::remove_dir_all(&dir);
            return;
        }
        let pics = dir.join("pics").to_string_lossy().into_owned();
        let measured = measure_paths(vec![pics.clone()]);
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(
            measured,
            vec![Measured {
                path: pics,
                files: 1,
                bytes: 10,
                folder: true
            }]
        );
    }
}
