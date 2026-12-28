//! Reading the folders the user gave, before their files become rows.

use std::fs;
use std::path::{Path, PathBuf};

/// The extensions of the files a folder's walk takes: pictures, video and sound, those
/// of the set and the convertible formats (docs/design/core.md, `uploads()`). Compared
/// with a file's extension case-insensitively.
#[rustfmt::skip]
pub(super) const MEDIA_EXTENSIONS: &[&str] = &[
    // Pictures.
    "jpg", "jpeg", "jpe", "jfif", "png", "webp", "avif", "gif", "apng", "heic", "heif", "hif",
    "jxl", "tif", "tiff", "bmp",
    // Video.
    "mp4", "m4v", "mov", "qt", "mkv", "webm", "avi", "wmv", "flv", "mpg", "mpeg", "mpe", "m2ts",
    "mts", "ts", "3gp", "3g2", "ogv", "vob",
    // Sound.
    "mp3", "m4a", "aac", "ogg", "oga", "opus", "flac", "wav", "wave", "wma", "aif", "aiff", "mka",
];

/// A file found, or a path that could not be read.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Found {
    pub name: String,
    pub size: u64,
    /// `None` when the path could not be read.
    pub path: Option<PathBuf>,
}

/// What a walk found, and how many files inside folders it passed over as not media.
#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct Walked {
    pub found: Vec<Found>,
    pub passed_over: u32,
}

/// The files of `paths`, in order; a folder's entries by the bytes of their names, folders
/// read through where they stand. Inside a folder, names starting with a dot and symlinked
/// folders are left out, and a file (or symlinked file) whose extension is not one of
/// [`MEDIA_EXTENSIONS`], or that has none, is passed over and counted. A path given on its
/// own is taken whatever its name, if it is a file or a folder; any other kind (a FIFO,
/// a socket, a device) is unreadable.
pub(super) fn walk(paths: &[String]) -> Walked {
    let mut walked = Walked::default();
    for path in paths {
        let path = Path::new(path);
        match fs::metadata(path) {
            Ok(meta) if meta.is_dir() => folder(path, &mut walked),
            Ok(meta) if meta.is_file() => walked.found.push(file(path, meta.len())),
            // A FIFO, a socket or a device: opening it could block or never end.
            Ok(_) | Err(_) => walked.found.push(unreadable(path)),
        }
    }
    walked
}

/// What a walk is when it could not run: every path of the add, unreadable.
pub(super) fn unreadable_all(paths: &[String]) -> Walked {
    Walked {
        found: paths
            .iter()
            .map(|path| unreadable(Path::new(path)))
            .collect(),
        passed_over: 0,
    }
}

/// Whether `path`'s extension is a picture's, a video's or a sound's.
fn is_media(path: &Path) -> bool {
    path.extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| {
            MEDIA_EXTENSIONS
                .iter()
                .any(|media| media.eq_ignore_ascii_case(extension))
        })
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

/// A file inside a folder: taken if it is media, else passed over.
fn take(path: &Path, size: u64, walked: &mut Walked) {
    if is_media(path) {
        walked.found.push(file(path, size));
    } else {
        walked.passed_over += 1;
    }
}

fn folder(path: &Path, walked: &mut Walked) {
    let Ok(entries) = fs::read_dir(path) else {
        walked.found.push(unreadable(path));
        return;
    };
    let mut names = Vec::new();
    for entry in entries {
        match entry {
            Ok(entry) => names.push(entry.file_name()),
            Err(_) => walked.found.push(unreadable(path)),
        }
    }
    names.sort_by(|a, b| a.as_encoded_bytes().cmp(b.as_encoded_bytes()));
    for name in names {
        if name.to_string_lossy().starts_with('.') {
            continue;
        }
        let path = path.join(name);
        let Ok(meta) = fs::symlink_metadata(&path) else {
            walked.found.push(unreadable(&path));
            continue;
        };
        if meta.is_dir() {
            folder(&path, walked);
        } else if meta.is_symlink() {
            match fs::metadata(&path) {
                Ok(target) if target.is_file() => take(&path, target.len(), walked),
                Ok(_) => {}
                // A dangling link: by its name, a picture it cannot read, or passed over.
                Err(_) if is_media(&path) => walked.found.push(unreadable(&path)),
                Err(_) => walked.passed_over += 1,
            }
        } else if meta.is_file() {
            take(&path, meta.len(), walked);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::{Measured, measure_paths};
    use super::{unreadable_all, walk};
    #[cfg(unix)]
    use std::os::unix::fs::{symlink as symlink_dir, symlink as symlink_file};
    #[cfg(windows)]
    use std::os::windows::fs::{symlink_dir, symlink_file};

    fn write(path: &std::path::Path, bytes: usize) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, vec![0u8; bytes]).unwrap();
    }

    #[test]
    fn a_folder_is_counted_by_the_walk_and_a_file_and_a_missing_path_as_one_file() {
        let dir = std::env::temp_dir().join(format!("hoard-measure-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        write(&dir.join("pics/a.png"), 10);
        write(&dir.join("pics/.hidden.png"), 100);
        write(&dir.join("pics/.hidden/x.png"), 100);
        write(&dir.join("pics/sub/b.png"), 5);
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
        write(&dir.join("pics/a.png"), 10);
        write(&dir.join("elsewhere/b.png"), 100);
        if symlink_dir(dir.join("elsewhere"), dir.join("pics/link")).is_err() {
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

    #[test]
    fn a_folder_takes_only_media_extensions_and_counts_the_rest_and_a_path_alone_is_taken() {
        let dir = std::env::temp_dir().join(format!("hoard-walk-media-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        write(&dir.join("pics/a.png"), 1);
        write(&dir.join("pics/B.JPG"), 2);
        write(&dir.join("pics/c.Mkv"), 3);
        write(&dir.join("pics/d.flac"), 4);
        write(&dir.join("pics/notes.txt"), 5);
        write(&dir.join("pics/README"), 6);
        write(&dir.join("pics/archive.tar.gz"), 7);
        write(&dir.join("pics/more.d/e.jxl"), 8);
        write(&dir.join("pics/more.d/f.pdf"), 9);
        write(&dir.join("alone.txt"), 10);
        let alone = dir.join("alone.txt").to_string_lossy().into_owned();
        let pics = dir.join("pics").to_string_lossy().into_owned();
        let walked = walk(&[pics.clone(), alone.clone()]);
        let measured = measure_paths(vec![pics.clone()]);
        let _ = std::fs::remove_dir_all(&dir);
        let names: Vec<&str> = walked.found.iter().map(|f| f.name.as_str()).collect();
        // A folder whose name has a dot in it is still read through.
        assert_eq!(
            names,
            ["B.JPG", "a.png", "c.Mkv", "d.flac", "e.jxl", "alone.txt"]
        );
        assert_eq!(walked.passed_over, 4);
        assert_eq!(
            measured,
            vec![Measured {
                path: pics,
                files: 5,
                bytes: 1 + 2 + 3 + 4 + 8,
                folder: true
            }]
        );
    }

    #[test]
    fn every_media_extension_is_lowercase_and_listed_once() {
        let list = super::MEDIA_EXTENSIONS;
        for (i, extension) in list.iter().enumerate() {
            assert_eq!(*extension, extension.to_ascii_lowercase());
            assert!(!list[..i].contains(extension), "{extension} twice");
        }
        for extension in [
            "jpg", "heic", "jxl", "tiff", "mp4", "mkv", "avi", "mp3", "opus", "wav",
        ] {
            assert!(list.contains(&extension), "{extension}");
        }
    }

    #[test]
    fn a_dangling_symlink_inside_a_folder_is_passed_over_unless_its_name_is_media() {
        let dir = std::env::temp_dir().join(format!("hoard-walk-dangling-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        write(&dir.join("pics/a.png"), 1);
        let (notes, photo) = (dir.join("pics/notes.txt"), dir.join("pics/photo.jpg"));
        let linked = symlink_file(dir.join("nowhere.txt"), &notes)
            .and_then(|()| symlink_file(dir.join("nowhere.jpg"), &photo));
        if linked.is_err() {
            // A system that cannot make a symlink has nothing to show here.
            let _ = std::fs::remove_dir_all(&dir);
            return;
        }
        let walked = walk(&[dir.join("pics").to_string_lossy().into_owned()]);
        let _ = std::fs::remove_dir_all(&dir);
        let found: Vec<(&str, bool)> = walked
            .found
            .iter()
            .map(|f| (f.name.as_str(), f.path.is_some()))
            .collect();
        // A media name it cannot read is a row that says so; any other is passed over.
        assert_eq!(found, [("a.png", true), ("photo.jpg", false)]);
        assert_eq!(walked.passed_over, 1);
    }

    #[cfg(unix)]
    #[test]
    fn a_path_that_is_neither_a_file_nor_a_folder_is_unreadable_and_not_opened() {
        let dir = std::env::temp_dir().join(format!("hoard-walk-socket-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let socket = dir.join("odd.sock");
        let _listener = std::os::unix::net::UnixListener::bind(&socket).unwrap();
        let walked = walk(&[socket.to_string_lossy().into_owned()]);
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(walked.found.len(), 1);
        assert_eq!(walked.found[0].name, "odd.sock");
        assert_eq!(walked.found[0].path, None);
    }

    #[test]
    fn a_walk_that_could_not_run_gives_each_path_as_unreadable_by_its_file_name() {
        let walked = unreadable_all(&["/a/b/one.png".into(), "two".into()]);
        let found: Vec<_> = walked
            .found
            .iter()
            .map(|f| (f.name.as_str(), f.size, f.path.is_none()))
            .collect();
        assert_eq!(found, [("one.png", 0, true), ("two", 0, true)]);
        assert_eq!(walked.passed_over, 0);
    }
}
