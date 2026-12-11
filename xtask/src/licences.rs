//! `cargo xtask licences` and the `licences` step of the check: AboutLibraries entries
//! for the Rust crates the core ships, written from `cargo metadata`
//! (docs/design/tooling.md, "The check command"; docs/design/android-screens.md,
//! "About Hoard").
//!
//! AboutLibraries lists the Gradle dependencies itself; the Rust crates are added to its
//! list as JSON files in its config directory, [`DIR`]: one library under `libraries/`
//! for each crate, and, for each distinct text of the licence files crates ship, one
//! licence under `licenses/` holding it, so a copyright line the licence requires is
//! shown.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::check::cargo_command;

/// AboutLibraries' config directory, from the repository root.
pub const DIR: &str = "android/app/aboutlibraries";

/// The target the app ships for on a phone. The crates' graph is the same for x86_64.
const TARGET: &str = "aarch64-linux-android";

/// The workspace crate whose dependencies the app ships.
const ROOT_CRATE: &str = "hoard-core";

/// Writes the entries into [`DIR`], removing the files that are no longer produced.
pub fn run(root: &Path) -> Result<(), String> {
    let wanted = generate(root)?;
    let (written, removed) = write(&root.join(DIR), &wanted)?;
    eprintln!(
        "{} files in {DIR}, {written} written, {removed} removed",
        wanted.len()
    );
    Ok(())
}

/// Makes `dir` hold `wanted` and nothing else, touching only what differs. Returns how
/// many files were written and how many removed.
fn write(dir: &Path, wanted: &BTreeMap<String, String>) -> Result<(usize, usize), String> {
    let present = present(dir)?;
    let mut removed = 0;
    for stale in present.keys().filter(|path| !wanted.contains_key(*path)) {
        fs::remove_file(dir.join(stale))
            .map_err(|error| format!("could not remove {DIR}/{stale}: {error}"))?;
        removed += 1;
    }
    let mut written = 0;
    for (path, contents) in wanted {
        if present.get(path) == Some(contents) {
            continue;
        }
        let file = dir.join(path);
        if let Some(parent) = file.parent() {
            fs::create_dir_all(parent)
                .map_err(|error| format!("could not create {}: {error}", parent.display()))?;
        }
        fs::write(&file, contents)
            .map_err(|error| format!("could not write {DIR}/{path}: {error}"))?;
        written += 1;
    }
    Ok((written, removed))
}

/// Fails when the files in [`DIR`] differ from what the crates' metadata gives.
pub fn check(root: &Path) -> Result<(), String> {
    let wanted = generate(root)?;
    let present = present(&root.join(DIR))?;
    let differ = differing(&wanted, &present);
    if differ.is_empty() {
        return Ok(());
    }
    let mut message = format!(
        "{DIR} does not match the crates the core ships; run `cargo xtask licences` and \
         commit the result:"
    );
    for path in differ.iter().take(20) {
        message.push_str(&format!("\n      {path}"));
    }
    if differ.len() > 20 {
        message.push_str(&format!("\n      and {} more", differ.len() - 20));
    }
    Err(message)
}

/// The paths, relative to [`DIR`], that are in one of the two and not the other or differ.
fn differing(wanted: &BTreeMap<String, String>, present: &BTreeMap<String, String>) -> Vec<String> {
    let all: BTreeSet<&String> = wanted.keys().chain(present.keys()).collect();
    all.into_iter()
        .filter(|path| wanted.get(*path) != present.get(*path))
        .cloned()
        .collect()
}

/// The files under `dir` (relative path with `/`, contents); none if it is missing.
fn present(dir: &Path) -> Result<BTreeMap<String, String>, String> {
    let mut files = BTreeMap::new();
    let mut pending = vec![dir.to_path_buf()];
    while let Some(next) = pending.pop() {
        let entries = match fs::read_dir(&next) {
            Ok(entries) => entries,
            Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
            Err(error) => return Err(format!("could not read {}: {error}", next.display())),
        };
        for entry in entries {
            let path = entry
                .map_err(|error| format!("could not read {}: {error}", next.display()))?
                .path();
            if path.is_dir() {
                pending.push(path);
                continue;
            }
            let contents = fs::read_to_string(&path)
                .map_err(|error| format!("could not read {}: {error}", path.display()))?;
            let relative = path.strip_prefix(dir).expect("under dir");
            let relative: Vec<_> = relative.iter().map(|part| part.to_string_lossy()).collect();
            files.insert(relative.join("/"), contents);
        }
    }
    Ok(files)
}

/// Every file the entries consist of: the packages `cargo tree` says `hoard-core` is
/// built with for [`TARGET`], described by `cargo metadata`.
fn generate(root: &Path) -> Result<BTreeMap<String, String>, String> {
    let metadata = cargo_output(
        root,
        &[
            "metadata",
            "--format-version",
            "1",
            "--locked",
            "--filter-platform",
            TARGET,
        ],
    )?;
    let tree = cargo_output(
        root,
        &[
            "tree",
            "--package",
            ROOT_CRATE,
            "--locked",
            "--target",
            TARGET,
            "--edges",
            "normal",
            "--prefix",
            "depth",
            "--no-dedupe",
        ],
    )?;
    files(&parse(&metadata)?, &tree)
}

fn cargo_output(root: &Path, args: &[&str]) -> Result<String, String> {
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
        .map_err(|_| "cargo printed output that is not UTF-8".to_owned())
}

// ---------------------------------------------------------------------------------
// What `cargo metadata` says, and the crates it leads to.
// ---------------------------------------------------------------------------------

#[derive(Deserialize)]
struct Metadata {
    packages: Vec<Package>,
}

#[derive(Deserialize)]
#[cfg_attr(test, derive(Debug))]
struct Package {
    name: String,
    version: String,
    license: Option<String>,
    repository: Option<String>,
    homepage: Option<String>,
    manifest_path: PathBuf,
}

fn parse(json: &str) -> Result<Metadata, String> {
    serde_json::from_str(json).map_err(|error| format!("could not read cargo metadata: {error}"))
}

/// The crates in the output of `cargo tree --prefix depth --no-dedupe`, as name and
/// version: every one but the workspace's own (they are shown with their path) and the
/// proc macros with what only they build on, which do not end up in the library.
fn tree_crates(tree: &str) -> BTreeSet<(String, String)> {
    let mut crates = BTreeSet::new();
    // The depth of the proc macro whose dependencies are being passed over.
    let mut skipping: Option<usize> = None;
    for line in tree.lines() {
        let digits = line.bytes().take_while(u8::is_ascii_digit).count();
        let Ok(depth) = line[..digits].parse::<usize>() else {
            continue;
        };
        if skipping.is_some_and(|proc_macro| depth > proc_macro) {
            continue;
        }
        skipping = None;
        let rest = &line[digits..];
        if rest.contains("(proc-macro)") {
            skipping = Some(depth);
            continue;
        }
        let mut words = rest.split(' ');
        let (Some(name), Some(version)) = (words.next(), words.next()) else {
            continue;
        };
        // A crate of the workspace is shown with the path it is at.
        if words.next().is_some_and(|source| source.starts_with("(/")) {
            continue;
        }
        crates.insert((name.to_owned(), version.trim_start_matches('v').to_owned()));
    }
    crates
}

/// The packages `tree` lists, by name and version.
fn shipped<'a>(metadata: &'a Metadata, tree: &str) -> Result<Vec<&'a Package>, String> {
    let by_name: BTreeMap<(&str, &str), &Package> = metadata
        .packages
        .iter()
        .map(|package| ((package.name.as_str(), package.version.as_str()), package))
        .collect();
    tree_crates(tree)
        .into_iter()
        .map(|(name, version)| {
            by_name
                .get(&(name.as_str(), version.as_str()))
                .copied()
                .ok_or_else(|| {
                    format!("cargo tree lists {name} {version}, which cargo metadata does not")
                })
        })
        .collect()
}

/// The SPDX ids in a licence expression: its `OR` and `AND` split, sorted, each once. The
/// exception after a `WITH` is not a licence of its own and is left out (a crate's own
/// files carry its text); a `/` between ids, which older crates use, splits too.
fn spdx_ids(expression: &str) -> Vec<String> {
    let mut ids = BTreeSet::new();
    let mut after_with = false;
    for token in expression
        .split(|c: char| c.is_whitespace() || matches!(c, '(' | ')' | '/'))
        .filter(|token| !token.is_empty())
    {
        match token {
            "OR" | "AND" => {}
            "WITH" => after_with = true,
            _ if after_with => after_with = false,
            id => {
                ids.insert(id);
            }
        }
    }
    ids.into_iter().map(str::to_owned).collect()
}

/// The text of the `LICENSE*`, `LICENCE*` and `COPYING*` files beside `manifest`, each
/// under its name, in the order of their names; `None` when there are none.
fn licence_text(manifest: &Path) -> Option<String> {
    let dir = manifest.parent()?;
    let mut names: Vec<String> = fs::read_dir(dir)
        .ok()?
        .filter_map(Result::ok)
        .filter(|entry| entry.path().is_file())
        .filter_map(|entry| entry.file_name().into_string().ok())
        .filter(|name| {
            let upper = name.to_ascii_uppercase();
            ["LICENSE", "LICENCE", "COPYING"]
                .iter()
                .any(|prefix| upper.starts_with(prefix))
        })
        .collect();
    names.sort();
    let texts: Vec<String> = names
        .iter()
        .filter_map(|name| {
            let bytes = fs::read(dir.join(name)).ok()?;
            let text = String::from_utf8_lossy(&bytes).replace("\r\n", "\n");
            // The first line's indentation stays: a heading is centred with it.
            Some(format!(
                "{name}\n\n{}",
                text.trim_start_matches(['\n', '\r']).trim_end()
            ))
        })
        .collect();
    (!texts.is_empty()).then(|| texts.join("\n\n\n"))
}

#[derive(Serialize)]
struct Library {
    #[serde(rename = "uniqueId")]
    unique_id: String,
    #[serde(rename = "artifactVersion")]
    artifact_version: String,
    name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    website: Option<String>,
    licenses: Vec<String>,
}

#[derive(Serialize)]
struct Licence {
    name: String,
    hash: String,
    content: String,
}

/// FNV-1a, which names a licence text: written out so the name never depends on a
/// toolchain's hasher.
fn fnv1a(text: &str) -> u64 {
    text.bytes().fold(0xcbf2_9ce4_8422_2325, |hash, byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
    })
}

/// The files of the entries, by path relative to [`DIR`]. A licence text that several
/// crates ship is one licence they all name.
fn files(metadata: &Metadata, tree: &str) -> Result<BTreeMap<String, String>, String> {
    let packages = shipped(metadata, tree)?;
    let mut versions: BTreeMap<&str, usize> = BTreeMap::new();
    for package in &packages {
        *versions.entry(package.name.as_str()).or_default() += 1;
    }

    let mut files = BTreeMap::new();
    let mut licences: BTreeMap<String, Licence> = BTreeMap::new();
    for package in packages {
        // Two versions of a crate are two entries; the version tells them apart.
        let key = if versions[package.name.as_str()] > 1 {
            format!("{}@{}", package.name, package.version)
        } else {
            package.name.clone()
        };
        let expression = package.license.clone().unwrap_or_default();
        // A crate that ships its licence's text has it shown, with its copyright line;
        // otherwise its entry names the SPDX ids, whose standard texts AboutLibraries
        // knows.
        let named = match licence_text(&package.manifest_path) {
            Some(content) => {
                let file = format!("{:016x}", fnv1a(&content));
                let hash = format!("rust:{file}");
                // Named after the first crate that ships it, in the order of the crates.
                licences.entry(file).or_insert_with(|| Licence {
                    name: if expression.is_empty() {
                        "Licence".to_owned()
                    } else {
                        expression
                    },
                    hash: hash.clone(),
                    content,
                });
                vec![hash]
            }
            None => spdx_ids(&expression),
        };
        let library = Library {
            unique_id: format!("rust:{key}"),
            artifact_version: package.version.clone(),
            name: package.name.clone(),
            website: package
                .repository
                .clone()
                .or_else(|| package.homepage.clone())
                .filter(|website| !website.is_empty()),
            licenses: named,
        };
        files.insert(format!("libraries/{key}.json"), json(&library)?);
    }
    for (file, licence) in &licences {
        files.insert(format!("licenses/{file}.json"), json(licence)?);
    }
    Ok(files)
}

fn json(value: &impl Serialize) -> Result<String, String> {
    let mut text = serde_json::to_string_pretty(value)
        .map_err(|error| format!("could not write JSON: {error}"))?;
    text.push('\n');
    Ok(text)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scratch::Scratch;

    /// What `cargo tree --prefix depth --no-dedupe` prints for a workspace: `hoard-core`
    /// builds on `hoard-query` (the workspace's own), `alpha` and `macros`, a proc
    /// macro that builds on `only-for-macros` and on `beta` 1.2.0, which `alpha`
    /// builds on too; `hoard-query` builds on `beta` 2.0.0.
    const TREE: &str = "\
0hoard-core v0.0.0 (/work/crates/hoard-core)
1hoard-query v0.0.0 (/work/crates/hoard-query)
2beta v2.0.0
1alpha v1.0.0
2beta v1.2.0
1macros v1.0.0 (proc-macro)
2only-for-macros v1.0.0
2beta v1.2.0
3deep v1.0.0
1alpha v1.0.0
";

    fn metadata(dir: &Path) -> Metadata {
        let package =
            |name: &str, version: &str, license: Option<&str>, repository: Option<&str>| {
                serde_json::json!({
                    "name": name,
                    "version": version,
                    "license": license,
                    "repository": repository,
                    "homepage": null,
                    "manifest_path": dir.join(format!("{name}-{version}")).join("Cargo.toml"),
                })
            };
        let json = serde_json::json!({ "packages": [
            package("hoard-core", "0.0.0", Some("MIT OR Apache-2.0"), None),
            package("hoard-query", "0.0.0", Some("MIT OR Apache-2.0"), None),
            package("alpha", "1.0.0", Some("MIT OR Apache-2.0"), Some("https://example.org/alpha")),
            package("beta", "1.2.0", Some("(MIT AND Zlib) OR Apache-2.0 WITH LLVM-exception"), None),
            package("beta", "2.0.0", Some("MIT/Apache-2.0"), Some("")),
            package("macros", "1.0.0", Some("MIT"), None),
            package("only-for-macros", "1.0.0", Some("MIT"), None),
            package("deep", "1.0.0", Some("MIT"), None),
        ] });
        parse(&json.to_string()).unwrap()
    }

    fn names(metadata: &Metadata) -> Vec<String> {
        shipped(metadata, TREE)
            .unwrap()
            .iter()
            .map(|package| format!("{} {}", package.name, package.version))
            .collect()
    }

    #[test]
    fn the_crates_are_those_the_tree_lists_without_the_workspace_and_without_proc_macros_and_what_only_they_use()
     {
        let scratch = Scratch::new();
        // beta 1.2.0 is listed under the proc macro and under alpha: it is shipped.
        assert_eq!(
            names(&metadata(&scratch.0)),
            ["alpha 1.0.0", "beta 1.2.0", "beta 2.0.0"]
        );
    }

    #[test]
    fn a_crate_the_tree_lists_and_metadata_does_not_is_an_error() {
        let scratch = Scratch::new();
        let error = shipped(
            &metadata(&scratch.0),
            "0hoard-core v0.0.0 (/w)\n1gone v1.0.0\n",
        )
        .unwrap_err();
        assert!(error.contains("gone 1.0.0"), "{error}");
    }

    #[test]
    fn an_expression_is_split_into_its_ids_and_an_exception_is_left_out() {
        assert_eq!(spdx_ids("MIT OR Apache-2.0"), ["Apache-2.0", "MIT"]);
        assert_eq!(
            spdx_ids("(MIT AND Zlib) OR Apache-2.0 WITH LLVM-exception"),
            ["Apache-2.0", "MIT", "Zlib"]
        );
        assert_eq!(spdx_ids("MIT/Apache-2.0"), ["Apache-2.0", "MIT"]);
        assert_eq!(spdx_ids("MIT OR MIT"), ["MIT"]);
        assert!(spdx_ids("").is_empty());
    }

    fn licence_files(scratch: &Scratch, crate_dir: &str, files: &[(&str, &str)]) {
        let dir = scratch.0.join(crate_dir);
        fs::create_dir_all(&dir).unwrap();
        for (name, text) in files {
            fs::write(dir.join(name), text).unwrap();
        }
    }

    fn value(files: &BTreeMap<String, String>, path: &str) -> serde_json::Value {
        serde_json::from_str(&files[path]).unwrap()
    }

    #[test]
    fn a_crate_without_licence_files_names_its_ids_and_one_with_them_names_their_text() {
        let scratch = Scratch::new();
        licence_files(
            &scratch,
            "alpha-1.0.0",
            &[
                ("LICENSE-MIT", "MIT\r\n\r\nCopyright (c) Alpha\r\n"),
                ("LICENCE-APACHE", "Apache text\n"),
                ("COPYING", "Copying text\n"),
                ("license-extra", "lower case\n"),
                ("README.md", "not a licence"),
            ],
        );
        let files = files(&metadata(&scratch.0), TREE).unwrap();

        let library = value(&files, "libraries/alpha.json");
        assert_eq!(library["uniqueId"], "rust:alpha");
        assert_eq!(library["artifactVersion"], "1.0.0");
        assert_eq!(library["website"], "https://example.org/alpha");
        let hash = library["licenses"][0].as_str().unwrap();
        assert!(hash.starts_with("rust:"), "{hash}");
        let licence = value(
            &files,
            &format!("licenses/{}.json", hash.trim_start_matches("rust:")),
        );
        assert_eq!(licence["hash"], hash);
        assert_eq!(licence["name"], "MIT OR Apache-2.0");
        // The names sort with capitals before lower case; CRLF is made LF.
        assert_eq!(
            licence["content"],
            "COPYING\n\nCopying text\n\n\nLICENCE-APACHE\n\nApache text\n\n\nLICENSE-MIT\n\nMIT\n\nCopyright (c) Alpha\n\n\nlicense-extra\n\nlower case"
        );

        // Two versions of beta, with no licence files: told apart, naming ids.
        let old = value(&files, "libraries/beta@1.2.0.json");
        assert_eq!(old["uniqueId"], "rust:beta@1.2.0");
        assert_eq!(
            old["licenses"],
            serde_json::json!(["Apache-2.0", "MIT", "Zlib"])
        );
        assert!(old.get("website").is_none());
        let new = value(&files, "libraries/beta@2.0.0.json");
        assert_eq!(new["licenses"], serde_json::json!(["Apache-2.0", "MIT"]));
        assert!(
            new.get("website").is_none(),
            "an empty repository is no website"
        );
        assert_eq!(files.len(), 4);
    }

    #[test]
    fn crates_that_ship_the_same_text_share_one_licence_and_a_missing_license_field_is_named_licence()
     {
        let scratch = Scratch::new();
        licence_files(&scratch, "alpha-1.0.0", &[("LICENSE", "Same text\n")]);
        licence_files(&scratch, "beta-1.2.0", &[("LICENSE", "Same text\n")]);
        licence_files(&scratch, "beta-2.0.0", &[("LICENSE", "Other text\n")]);
        let mut metadata = metadata(&scratch.0);
        for package in &mut metadata.packages {
            if package.name == "beta" && package.version == "2.0.0" {
                package.license = None;
            }
        }
        let files = files(&metadata, TREE).unwrap();

        let licences =
            |library: &str| value(&files, &format!("libraries/{library}.json"))["licenses"].clone();
        assert_eq!(licences("alpha"), licences("beta@1.2.0"));
        assert_ne!(licences("alpha"), licences("beta@2.0.0"));
        assert_eq!(
            files
                .keys()
                .filter(|path| path.starts_with("licenses/"))
                .count(),
            2
        );
        let other = licences("beta@2.0.0")[0]
            .as_str()
            .unwrap()
            .trim_start_matches("rust:")
            .to_owned();
        assert_eq!(
            value(&files, &format!("licenses/{other}.json"))["name"],
            "Licence"
        );
    }

    #[test]
    fn the_output_is_the_same_when_made_again() {
        let scratch = Scratch::new();
        let metadata = metadata(&scratch.0);
        assert_eq!(
            files(&metadata, TREE).unwrap(),
            files(&metadata, TREE).unwrap()
        );
    }

    #[test]
    fn the_comparison_sees_missing_changed_and_stale_files() {
        let scratch = Scratch::new();
        let dir = scratch.0.join("out");
        let wanted: BTreeMap<String, String> = [
            ("libraries/a.json".to_owned(), "{}\n".to_owned()),
            ("licenses/a.json".to_owned(), "{ }\n".to_owned()),
        ]
        .into();
        assert_eq!(differing(&wanted, &present(&dir).unwrap()).len(), 2);
        write(&dir, &wanted).unwrap();
        assert!(differing(&wanted, &present(&dir).unwrap()).is_empty());

        fs::write(dir.join("libraries/a.json"), "{\"x\": 1}\n").unwrap();
        fs::write(dir.join("libraries/old.json"), "{}\n").unwrap();
        assert_eq!(
            differing(&wanted, &present(&dir).unwrap()),
            ["libraries/a.json", "libraries/old.json"]
        );
    }

    #[test]
    fn writing_removes_stale_files_and_leaves_current_ones_alone() {
        let scratch = Scratch::new();
        let dir = scratch.0.join("out");
        let wanted: BTreeMap<String, String> = [
            ("libraries/a.json".to_owned(), "{}\n".to_owned()),
            ("licenses/a.json".to_owned(), "{ }\n".to_owned()),
        ]
        .into();
        assert_eq!(write(&dir, &wanted).unwrap(), (2, 0));
        fs::write(dir.join("libraries/old.json"), "{}\n").unwrap();
        fs::write(dir.join("libraries/a.json"), "changed\n").unwrap();
        assert_eq!(write(&dir, &wanted).unwrap(), (1, 1));
        assert!(!dir.join("libraries/old.json").exists());
        assert_eq!(
            fs::read_to_string(dir.join("libraries/a.json")).unwrap(),
            "{}\n"
        );
        assert_eq!(write(&dir, &wanted).unwrap(), (0, 0));
    }
}
