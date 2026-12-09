//! `cargo xtask openapi` and the `openapi` step of the check: the checked-in OpenAPI
//! document is what `hoard-server openapi` prints (docs/design/server.md).
//!
//! xtask runs the server's binary rather than linking the server, so the other xtask
//! commands do not compile it.

use std::fs;
use std::io;
use std::path::Path;

use crate::check::cargo_command;

/// The checked-in document, from the repository root.
pub const DOCUMENT: &str = "crates/hoard-api/openapi.json";

/// Writes the document from the server's current code.
pub fn run(root: &Path) -> Result<(), String> {
    let generated = generate(root)?;
    let path = root.join(DOCUMENT);
    fs::write(&path, generated).map_err(|error| format!("could not write {DOCUMENT}: {error}"))?;
    eprintln!("wrote {DOCUMENT}");
    Ok(())
}

/// Fails if the checked-in document differs from what the server's code generates.
pub fn check(root: &Path) -> Result<(), String> {
    let generated = generate(root)?;
    compare(&root.join(DOCUMENT), &generated)
}

/// What `hoard-server openapi` prints.
fn generate(root: &Path) -> Result<String, String> {
    let args = [
        "run",
        "--quiet",
        "--locked",
        "--package",
        "hoard-server",
        "--",
        "openapi",
    ];
    eprintln!("    cargo {}", args.join(" "));
    let output = cargo_command(root)
        .args(args)
        .output()
        .map_err(|error| format!("could not run cargo: {error}"))?;
    if !output.status.success() {
        return Err(format!(
            "`cargo {}` failed ({}):\n{}",
            args.join(" "),
            output.status,
            String::from_utf8_lossy(&output.stderr)
        ));
    }
    String::from_utf8(output.stdout)
        .map_err(|_| "hoard-server printed a document that is not UTF-8".to_owned())
}

/// Compares the file at `path` with `generated`.
fn compare(path: &Path, generated: &str) -> Result<(), String> {
    match fs::read_to_string(path) {
        Ok(current) if current == generated => Ok(()),
        Ok(_) => Err(format!(
            "{DOCUMENT} does not match the server's code; run `cargo xtask openapi` and \
             commit the result"
        )),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Err(format!(
            "{DOCUMENT} is missing; run `cargo xtask openapi` and commit the result"
        )),
        Err(error) => Err(format!("could not read {DOCUMENT}: {error}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scratch::Scratch;

    #[test]
    fn a_current_document_passes() {
        let scratch = Scratch::new();
        let path = scratch.0.join("openapi.json");
        fs::write(&path, "{}\n").unwrap();
        compare(&path, "{}\n").unwrap();
    }

    #[test]
    fn a_stale_document_fails_and_names_the_command() {
        let scratch = Scratch::new();
        let path = scratch.0.join("openapi.json");
        fs::write(&path, "{}\n").unwrap();
        let error = compare(&path, "{\"paths\": {}}\n").unwrap_err();
        assert!(error.contains("cargo xtask openapi"), "{error}");
    }

    #[test]
    fn a_missing_document_fails_and_names_the_command() {
        let scratch = Scratch::new();
        let error = compare(&scratch.0.join("openapi.json"), "{}\n").unwrap_err();
        assert!(error.contains("missing"), "{error}");
        assert!(error.contains("cargo xtask openapi"), "{error}");
    }
}
