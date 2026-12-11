//! `cargo xtask licences` and the `licences` step of the check: AboutLibraries entries
//! for the Rust crates the core ships, written from `cargo metadata`
//! (docs/design/tooling.md, "The check command"; docs/design/android-screens.md,
//! "About Hoard").
//!
//! AboutLibraries lists the Gradle dependencies itself; the Rust crates are added to its
//! list as JSON files in its config directory, [`DIR`]: one library under `libraries/`
//! for each crate, and, for each crate that ships licence files, one licence under
//! `licenses/` holding their text, so a copyright line the licence requires is shown.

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
    let dir = root.join(DIR);
    let present = present(&dir)?;
    for stale in present.keys().filter(|path| !wanted.contains_key(*path)) {
        fs::remove_file(dir.join(stale))
            .map_err(|error| format!("could not remove {DIR}/{stale}: {error}"))?;
    }
    let mut written = 0;
    for (path, contents) in &wanted {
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
    eprintln!(
        "{} files in {DIR}, {written} written, {} removed",
        wanted.len(),
        present
            .keys()
            .filter(|path| !wanted.contains_key(*path))
            .count()
    );
    Ok(())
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

/// Every file the entries consist of, from `cargo metadata` for [`TARGET`].
fn generate(root: &Path) -> Result<BTreeMap<String, String>, String> {
    let args = [
        "metadata",
        "--format-version",
        "1",
        "--locked",
        "--filter-platform",
        TARGET,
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
    let json = String::from_utf8(output.stdout)
        .map_err(|_| "cargo metadata printed output that is not UTF-8".to_owned())?;
    files(&parse(&json)?)
}

// ---------------------------------------------------------------------------------
// What `cargo metadata` says, and the crates it leads to.
// ---------------------------------------------------------------------------------

#[derive(Deserialize)]
struct Metadata {
    packages: Vec<Package>,
    workspace_members: Vec<String>,
    resolve: Resolve,
}

#[derive(Deserialize)]
#[cfg_attr(test, derive(Debug))]
struct Package {
    id: String,
    name: String,
    version: String,
    license: Option<String>,
    repository: Option<String>,
    homepage: Option<String>,
    manifest_path: PathBuf,
}

#[derive(Deserialize)]
struct Resolve {
    nodes: Vec<Node>,
}

#[derive(Deserialize)]
struct Node {
    id: String,
    deps: Vec<Dep>,
}

#[derive(Deserialize)]
struct Dep {
    pkg: String,
    dep_kinds: Vec<DepKind>,
}

#[derive(Deserialize)]
struct DepKind {
    /// `null` for a normal dependency, else `"dev"` or `"build"`.
    kind: Option<String>,
}

fn parse(json: &str) -> Result<Metadata, String> {
    serde_json::from_str(json).map_err(|error| format!("could not read cargo metadata: {error}"))
}

/// The packages `hoard-core` reaches through normal dependencies, other than the
/// workspace's own, by name and version.
fn shipped(metadata: &Metadata) -> Result<Vec<&Package>, String> {
    let by_id: BTreeMap<&str, &Package> = metadata
        .packages
        .iter()
        .map(|package| (package.id.as_str(), package))
        .collect();
    let nodes: BTreeMap<&str, &Node> = metadata
        .resolve
        .nodes
        .iter()
        .map(|node| (node.id.as_str(), node))
        .collect();
    let start = metadata
        .workspace_members
        .iter()
        .find(|id| {
            by_id
                .get(id.as_str())
                .is_some_and(|package| package.name == ROOT_CRATE)
        })
        .ok_or_else(|| format!("the workspace has no crate named {ROOT_CRATE}"))?;

    let mut seen: BTreeSet<&str> = BTreeSet::new();
    let mut pending = vec![start.as_str()];
    while let Some(id) = pending.pop() {
        if !seen.insert(id) {
            continue;
        }
        let Some(node) = nodes.get(id) else { continue };
        for dep in &node.deps {
            if dep.dep_kinds.iter().any(|kind| kind.kind.is_none()) {
                pending.push(dep.pkg.as_str());
            }
        }
    }

    let mut packages: Vec<&Package> = seen
        .into_iter()
        .filter(|id| !metadata.workspace_members.iter().any(|member| member == id))
        .filter_map(|id| by_id.get(id).copied())
        .collect();
    packages.sort_by(|a, b| (&a.name, &a.version).cmp(&(&b.name, &b.version)));
    Ok(packages)
}

/// The SPDX ids in a licence expression: its `OR`, `AND` and `WITH` split, sorted, each
/// once. A `/` between ids, which older crates use, splits too.
fn spdx_ids(expression: &str) -> Vec<String> {
    let ids: BTreeSet<&str> = expression
        .split(|c: char| c.is_whitespace() || matches!(c, '(' | ')' | '/'))
        .filter(|token| !token.is_empty() && !matches!(*token, "OR" | "AND" | "WITH"))
        .collect();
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
            Some(format!("{name}\n\n{}", text.trim()))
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

/// The files of the entries, by path relative to [`DIR`].
fn files(metadata: &Metadata) -> Result<BTreeMap<String, String>, String> {
    let packages = shipped(metadata)?;
    let mut versions: BTreeMap<&str, usize> = BTreeMap::new();
    for package in &packages {
        *versions.entry(package.name.as_str()).or_default() += 1;
    }

    let mut files = BTreeMap::new();
    for package in packages {
        // Two versions of a crate are two entries; the version tells them apart.
        let key = if versions[package.name.as_str()] > 1 {
            format!("{}@{}", package.name, package.version)
        } else {
            package.name.clone()
        };
        let unique_id = format!("rust:{key}");
        let expression = package.license.clone().unwrap_or_default();
        // A crate that ships its licence's text has it shown, with its copyright line;
        // otherwise its entry names the SPDX ids, whose standard texts AboutLibraries
        // knows.
        let licences = match licence_text(&package.manifest_path) {
            Some(content) => {
                let licence = Licence {
                    name: if expression.is_empty() {
                        package.name.clone()
                    } else {
                        expression
                    },
                    hash: unique_id.clone(),
                    content,
                };
                files.insert(format!("licenses/{key}.json"), json(&licence)?);
                vec![unique_id.clone()]
            }
            None => spdx_ids(&expression),
        };
        let library = Library {
            unique_id,
            artifact_version: package.version.clone(),
            name: package.name.clone(),
            website: package
                .repository
                .clone()
                .or_else(|| package.homepage.clone())
                .filter(|website| !website.is_empty()),
            licenses: licences,
        };
        files.insert(format!("libraries/{key}.json"), json(&library)?);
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

    /// A workspace of `hoard-core` and `hoard-query`; `core` reaches `alpha` (normal),
    /// which reaches `beta` and, in another version, `beta` 2; `core` has `dev-only` as
    /// a dev dependency and `build-only` as a build dependency, `beta` has
    /// `deep-dev` as a dev dependency. `query` is the workspace's own.
    fn fixture(dir: &Path) -> Metadata {
        let package =
            |name: &str, version: &str, license: Option<&str>, repository: Option<&str>| {
                serde_json::json!({
                    "id": format!("{name}@{version}"),
                    "name": name,
                    "version": version,
                    "license": license,
                    "repository": repository,
                    "homepage": null,
                    "manifest_path": dir.join(format!("{name}-{version}")).join("Cargo.toml"),
                })
            };
        let dep = |pkg: &str, kinds: &[Option<&str>]| {
            serde_json::json!({
                "pkg": pkg,
                "dep_kinds": kinds.iter().map(|kind| serde_json::json!({ "kind": kind })).collect::<Vec<_>>(),
            })
        };
        let json = serde_json::json!({
            "packages": [
                package("hoard-core", "0.0.0", Some("MIT OR Apache-2.0"), None),
                package("hoard-query", "0.0.0", Some("MIT OR Apache-2.0"), None),
                package("alpha", "1.0.0", Some("MIT OR Apache-2.0"), Some("https://example.org/alpha")),
                package("beta", "1.2.0", Some("(MIT AND Zlib) OR Apache-2.0 WITH LLVM-exception"), None),
                package("beta", "2.0.0", Some("MIT/Apache-2.0"), Some("")),
                package("dev-only", "1.0.0", Some("MIT"), None),
                package("build-only", "1.0.0", Some("MIT"), None),
                package("deep-dev", "1.0.0", Some("MIT"), None),
            ],
            "workspace_members": ["hoard-core@0.0.0", "hoard-query@0.0.0"],
            "resolve": { "nodes": [
                { "id": "hoard-core@0.0.0", "deps": [
                    dep("hoard-query@0.0.0", &[None]),
                    dep("alpha@1.0.0", &[None, Some("dev")]),
                    dep("dev-only@1.0.0", &[Some("dev")]),
                    dep("build-only@1.0.0", &[Some("build")]),
                ] },
                { "id": "hoard-query@0.0.0", "deps": [dep("beta@2.0.0", &[None])] },
                { "id": "alpha@1.0.0", "deps": [dep("beta@1.2.0", &[None])] },
                { "id": "beta@1.2.0", "deps": [dep("deep-dev@1.0.0", &[Some("dev")])] },
                { "id": "beta@2.0.0", "deps": [] },
                { "id": "dev-only@1.0.0", "deps": [] },
                { "id": "build-only@1.0.0", "deps": [] },
                { "id": "deep-dev@1.0.0", "deps": [] },
            ] },
        });
        parse(&json.to_string()).unwrap()
    }

    fn names(metadata: &Metadata) -> Vec<String> {
        shipped(metadata)
            .unwrap()
            .iter()
            .map(|package| format!("{} {}", package.name, package.version))
            .collect()
    }

    #[test]
    fn the_walk_follows_normal_dependencies_only_and_leaves_out_the_workspace() {
        let scratch = Scratch::new();
        let metadata = fixture(&scratch.0);
        assert_eq!(
            names(&metadata),
            ["alpha 1.0.0", "beta 1.2.0", "beta 2.0.0"]
        );
    }

    #[test]
    fn a_workspace_without_the_core_is_an_error() {
        let scratch = Scratch::new();
        let mut metadata = fixture(&scratch.0);
        metadata
            .workspace_members
            .retain(|id| id != "hoard-core@0.0.0");
        assert!(shipped(&metadata).unwrap_err().contains("hoard-core"));
    }

    #[test]
    fn an_expression_is_split_into_its_ids() {
        assert_eq!(spdx_ids("MIT OR Apache-2.0"), ["Apache-2.0", "MIT"]);
        assert_eq!(
            spdx_ids("(MIT AND Zlib) OR Apache-2.0 WITH LLVM-exception"),
            ["Apache-2.0", "LLVM-exception", "MIT", "Zlib"]
        );
        assert_eq!(spdx_ids("MIT/Apache-2.0"), ["Apache-2.0", "MIT"]);
        assert_eq!(spdx_ids("MIT OR MIT"), ["MIT"]);
        assert!(spdx_ids("").is_empty());
    }

    #[test]
    fn a_crate_without_licence_files_names_its_ids_and_a_crate_with_them_carries_their_text() {
        let scratch = Scratch::new();
        let metadata = fixture(&scratch.0);
        let alpha = scratch.0.join("alpha-1.0.0");
        fs::create_dir_all(&alpha).unwrap();
        fs::write(
            alpha.join("LICENSE-MIT"),
            "MIT\r\n\r\nCopyright (c) Alpha\r\n",
        )
        .unwrap();
        fs::write(alpha.join("LICENSE-APACHE"), "Apache text\n").unwrap();
        fs::write(alpha.join("README.md"), "not a licence").unwrap();

        let files = files(&metadata).unwrap();

        let library = &files["libraries/alpha.json"];
        assert!(library.contains(r#""uniqueId": "rust:alpha""#), "{library}");
        assert!(
            library.contains(r#""artifactVersion": "1.0.0""#),
            "{library}"
        );
        assert!(
            library.contains(r#""website": "https://example.org/alpha""#),
            "{library}"
        );
        assert!(library.contains(r#""rust:alpha""#), "{library}");
        let licence: serde_json::Value =
            serde_json::from_str(&files["licenses/alpha.json"]).unwrap();
        assert_eq!(licence["hash"], "rust:alpha");
        assert_eq!(licence["name"], "MIT OR Apache-2.0");
        assert_eq!(
            licence["content"],
            "LICENSE-APACHE\n\nApache text\n\n\nLICENSE-MIT\n\nMIT\n\nCopyright (c) Alpha"
        );

        // Two versions of beta, with no licence files: told apart, naming ids.
        let old: serde_json::Value =
            serde_json::from_str(&files["libraries/beta@1.2.0.json"]).unwrap();
        assert_eq!(old["uniqueId"], "rust:beta@1.2.0");
        assert_eq!(
            old["licenses"],
            serde_json::json!(["Apache-2.0", "LLVM-exception", "MIT", "Zlib"])
        );
        assert!(old.get("website").is_none());
        let new: serde_json::Value =
            serde_json::from_str(&files["libraries/beta@2.0.0.json"]).unwrap();
        assert_eq!(new["licenses"], serde_json::json!(["Apache-2.0", "MIT"]));
        assert!(
            new.get("website").is_none(),
            "an empty repository is no website"
        );
        assert!(!files.contains_key("licenses/beta@1.2.0.json"));
        assert_eq!(files.len(), 4);
    }

    #[test]
    fn the_output_is_the_same_when_made_again() {
        let scratch = Scratch::new();
        let metadata = fixture(&scratch.0);
        assert_eq!(files(&metadata).unwrap(), files(&metadata).unwrap());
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

        for (path, contents) in &wanted {
            fs::create_dir_all(dir.join(path).parent().unwrap()).unwrap();
            fs::write(dir.join(path), contents).unwrap();
        }
        assert!(differing(&wanted, &present(&dir).unwrap()).is_empty());

        fs::write(dir.join("libraries/a.json"), "{\"x\": 1}\n").unwrap();
        fs::write(dir.join("libraries/old.json"), "{}\n").unwrap();
        assert_eq!(
            differing(&wanted, &present(&dir).unwrap()),
            ["libraries/a.json", "libraries/old.json"]
        );
    }
}
