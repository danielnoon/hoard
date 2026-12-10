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
