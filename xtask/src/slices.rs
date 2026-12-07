//! The rule that `docs/slices/` holds no files on `main`.
//!
//! A slice file lives only on its slice branch and is deleted before the slice merges.

use std::io;
use std::path::{Path, PathBuf};

/// Whether the rule applies to this run: always for a run aimed at `main`, and whenever
/// the checked-out branch is `main`.
pub fn enforced(for_main: bool, branch: Option<&str>) -> bool {
    for_main || branch == Some("main")
}

/// Every file under `dir`, at any depth, sorted. A missing directory holds no files.
pub fn stray_files(dir: &Path) -> io::Result<Vec<PathBuf>> {
    let mut found = Vec::new();
    collect(dir, &mut found)?;
    found.sort();
    Ok(found)
}

fn collect(dir: &Path, found: &mut Vec<PathBuf>) -> io::Result<()> {
    let entries = match std::fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error),
    };
    for entry in entries {
        let entry = entry?;
        if entry.file_type()?.is_dir() {
            collect(&entry.path(), found)?;
        } else {
            found.push(entry.path());
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::sync::atomic::{AtomicU32, Ordering};

    /// A fresh directory under the system temporary directory, removed on drop.
    struct Scratch(PathBuf);

    impl Scratch {
        fn new() -> Self {
            static NEXT: AtomicU32 = AtomicU32::new(0);
            let path = std::env::temp_dir().join(format!(
                "hoard-xtask-slices-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            fs::create_dir_all(&path).unwrap();
            Scratch(path)
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn missing_directory_holds_no_files() {
        let scratch = Scratch::new();
        let found = stray_files(&scratch.0.join("slices")).unwrap();
        assert!(found.is_empty());
    }

    #[test]
    fn empty_directory_holds_no_files() {
        let scratch = Scratch::new();
        let dir = scratch.0.join("slices");
        fs::create_dir(&dir).unwrap();
        assert!(stray_files(&dir).unwrap().is_empty());
    }

    #[test]
    fn a_slice_file_is_reported() {
        let scratch = Scratch::new();
        let dir = scratch.0.join("slices");
        fs::create_dir(&dir).unwrap();
        fs::write(dir.join("repo-scaffold.md"), "# Slice").unwrap();
        assert_eq!(
            stray_files(&dir).unwrap(),
            vec![dir.join("repo-scaffold.md")]
        );
    }

    #[test]
    fn files_are_found_at_any_depth_and_sorted() {
        let scratch = Scratch::new();
        let dir = scratch.0.join("slices");
        fs::create_dir_all(dir.join("old")).unwrap();
        fs::write(dir.join("b.md"), "").unwrap();
        fs::write(dir.join("a.md"), "").unwrap();
        fs::write(dir.join("old").join("c.md"), "").unwrap();
        assert_eq!(
            stray_files(&dir).unwrap(),
            vec![
                dir.join("a.md"),
                dir.join("b.md"),
                dir.join("old").join("c.md")
            ]
        );
    }

    #[test]
    fn a_directory_holding_only_empty_directories_holds_no_files() {
        let scratch = Scratch::new();
        let dir = scratch.0.join("slices");
        fs::create_dir_all(dir.join("old")).unwrap();
        assert!(stray_files(&dir).unwrap().is_empty());
    }

    #[test]
    fn enforced_when_aimed_at_main() {
        assert!(enforced(true, Some("slice/repo-scaffold")));
        assert!(enforced(true, None));
    }

    #[test]
    fn enforced_on_the_main_branch() {
        assert!(enforced(false, Some("main")));
    }

    #[test]
    fn not_enforced_on_another_branch_or_a_detached_head() {
        assert!(!enforced(false, Some("slice/repo-scaffold")));
        assert!(!enforced(false, Some("maintenance")));
        assert!(!enforced(false, None));
    }
}
