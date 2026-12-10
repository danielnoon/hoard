//! The strings catalog and the files generated from it: `cargo xtask strings` and the
//! `strings` step of the check. Design: docs/design/strings.md.

pub mod android;
pub mod capitals;
pub mod catalog;
pub mod rust;

use std::fs;
use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};

/// The catalog, relative to the repository root.
pub const CATALOG: &str = "strings/catalog.toml";
/// Android's generated string resources.
pub const ANDROID: &str = "android/app/src/main/res/values/strings.xml";
/// The GNOME app's generated module of strings.
pub const GNOME: &str = "crates/hoard-gnome/src/strings.rs";

/// A generated file: where it goes, relative to the root, and what it holds.
pub struct Generated {
    pub path: &'static str,
    pub contents: String,
}

/// `cargo xtask strings`: writes every generated file that differs from the catalog.
pub fn run(root: &Path) -> Result<(), String> {
    for file in generate(root)? {
        let path = root.join(file.path);
        if fs::read_to_string(&path).is_ok_and(|current| current == file.contents) {
            eprintln!("unchanged {}", file.path);
            continue;
        }
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)
                .map_err(|error| format!("could not create {}: {error}", parent.display()))?;
        }
        fs::write(&path, &file.contents)
            .map_err(|error| format!("could not write {}: {error}", file.path))?;
        eprintln!("wrote {}", file.path);
    }
    Ok(())
}

/// The check's `strings` step: the catalog is valid and every generated file matches it.
pub fn check(root: &Path) -> Result<(), String> {
    let generated = generate(root)?;
    let stale = stale(root, &generated);
    if stale.is_empty() {
        return Ok(());
    }
    let mut message = format!(
        "generated files do not match {CATALOG}; run `cargo xtask strings` and commit the \
         result:"
    );
    for path in stale {
        message.push_str(&format!("\n      {path}"));
    }
    Err(message)
}

/// Reads and validates the catalog, and generates every file from it.
pub fn generate(root: &Path) -> Result<Vec<Generated>, String> {
    let source = fs::read_to_string(root.join(CATALOG))
        .map_err(|error| format!("could not read {CATALOG}: {error}"))?;
    let catalog = catalog::parse(&source).map_err(|problems| {
        let mut message = format!(
            "{CATALOG} breaks the rules in docs/design/strings.md ({} problems):",
            problems.len()
        );
        for problem in problems {
            message.push_str(&format!("\n      {problem}"));
        }
        message
    })?;
    Ok(vec![
        Generated {
            path: ANDROID,
            contents: android::generate(&catalog),
        },
        Generated {
            path: GNOME,
            contents: rustfmt(root, &rust::generate(&catalog))?,
        },
    ])
}

/// The generated files whose contents on disk differ from `generated`, or are missing.
pub fn stale(root: &Path, generated: &[Generated]) -> Vec<&'static str> {
    generated
        .iter()
        .filter(|file| {
            fs::read_to_string(root.join(file.path))
                .map_or(true, |current| current != file.contents)
        })
        .map(|file| file.path)
        .collect()
}

/// Formats Rust source the way `cargo fmt` does for this workspace.
fn rustfmt(root: &Path, source: &str) -> Result<String, String> {
    let mut child = Command::new("rustfmt")
        .args(["--edition", "2024"])
        .current_dir(root)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|error| format!("could not run rustfmt: {error}"))?;
    let mut stdin = child.stdin.take().expect("stdin is piped");
    let input = source.to_owned();
    let writer = std::thread::spawn(move || stdin.write_all(input.as_bytes()));
    let output = child
        .wait_with_output()
        .map_err(|error| format!("could not run rustfmt: {error}"))?;
    writer
        .join()
        .expect("the writer thread does not panic")
        .map_err(|error| format!("could not write to rustfmt: {error}"))?;
    if !output.status.success() {
        return Err(format!(
            "rustfmt refused the generated module ({}):\n{}",
            output.status,
            String::from_utf8_lossy(&output.stderr)
        ));
    }
    String::from_utf8(output.stdout).map_err(|error| format!("rustfmt wrote non-UTF-8: {error}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scratch::Scratch;

    const CATALOG_SOURCE: &str = r#"
        [app_name]
        note = "The app's name"
        text = "Hoard"

        [items_selected]
        note = "Header bar subtitle while items are selected"
        args = { count = "number" }
        one = "One item selected"
        other = "{count} items selected"
    "#;

    fn root_with_catalog(source: &str) -> Scratch {
        let scratch = Scratch::new();
        fs::create_dir_all(scratch.0.join("strings")).unwrap();
        fs::write(scratch.0.join(CATALOG), source).unwrap();
        scratch
    }

    #[test]
    fn generating_writes_both_files_and_then_nothing_is_stale() {
        let root = root_with_catalog(CATALOG_SOURCE);
        assert!(check(&root.0).is_err(), "nothing generated yet");

        run(&root.0).unwrap();
        check(&root.0).unwrap();
        let rust = fs::read_to_string(root.0.join(GNOME)).unwrap();
        assert!(
            rust.contains("pub fn items_selected(count: u64) -> String {"),
            "{rust}"
        );
        let xml = fs::read_to_string(root.0.join(ANDROID)).unwrap();
        assert!(xml.contains("<plurals name=\"items_selected\">"), "{xml}");

        // A second run leaves the files as they are.
        run(&root.0).unwrap();
        assert_eq!(fs::read_to_string(root.0.join(GNOME)).unwrap(), rust);
    }

    #[test]
    fn a_catalog_edited_without_regenerating_is_stale() {
        let root = root_with_catalog(CATALOG_SOURCE);
        run(&root.0).unwrap();
        fs::write(
            root.0.join(CATALOG),
            CATALOG_SOURCE.replace("\"Hoard\"", "\"Hoard!\""),
        )
        .unwrap();

        let error = check(&root.0).unwrap_err();
        assert!(error.contains(ANDROID), "{error}");
        assert!(error.contains(GNOME), "{error}");
        assert!(error.contains("cargo xtask strings"), "{error}");
    }

    #[test]
    fn a_hand_edited_generated_file_is_stale() {
        let root = root_with_catalog(CATALOG_SOURCE);
        run(&root.0).unwrap();
        let path = root.0.join(ANDROID);
        let edited = fs::read_to_string(&path)
            .unwrap()
            .replace("Hoard", "Hoarde");
        fs::write(&path, edited).unwrap();

        let generated = generate(&root.0).unwrap();
        assert_eq!(stale(&root.0, &generated), [ANDROID]);
    }

    #[test]
    fn an_invalid_catalog_fails_with_each_problem() {
        let root = root_with_catalog("[a]\ntext = \"t\"\n\n[b]\nnote = \"n\"\ntext = \"{x}\"");
        let error = check(&root.0).unwrap_err();
        assert!(error.contains("2 problems"), "{error}");
        assert!(error.contains("key `a`"), "{error}");
        assert!(error.contains("key `b`"), "{error}");
    }
}
