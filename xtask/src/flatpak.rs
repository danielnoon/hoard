//! `cargo xtask flatpak-sources`, `cargo xtask flatpak-toolchain` and the `flatpak` step
//! of the check: the files the Flatpak's offline build reads
//! (docs/design/tooling.md#flatpak).
//!
//! The crates the build needs are `Cargo.lock`'s packages as Flatpak sources, written
//! just before a build and not committed. The Rust toolchain is a module committed in
//! `flatpak/rust-toolchain.json`, kept equal to `rust-toolchain.toml` by the check.

use std::fs;
use std::path::Path;
use std::process::Command;

use serde::Serialize;

/// Where `flatpak-sources` writes, from the repository root.
pub const SOURCES: &str = "flatpak/cargo-sources.json";
/// The committed toolchain module, from the repository root.
pub const TOOLCHAIN: &str = "flatpak/rust-toolchain.json";

const CRATES_IO: &str = "registry+https://github.com/rust-lang/crates.io-index";
const DIST: &str = "https://static.rust-lang.org/dist";
const TARGET: &str = "x86_64-unknown-linux-gnu";
/// The toolchain's components, and the directory each is unpacked into.
const COMPONENTS: [&str; 3] = ["rustc", "cargo", "rust-std"];

/// The pieces of a Flatpak module's source list that this file writes.
#[derive(Serialize)]
#[serde(
    tag = "type",
    rename_all = "kebab-case",
    rename_all_fields = "kebab-case"
)]
enum Source {
    Archive {
        #[serde(skip_serializing_if = "Option::is_none")]
        archive_type: Option<&'static str>,
        url: String,
        sha256: String,
        dest: String,
    },
    Inline {
        contents: String,
        dest: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        dest_filename: Option<&'static str>,
    },
}

/// A Flatpak module that runs shell commands.
#[derive(Serialize)]
#[serde(rename_all = "kebab-case")]
struct Module {
    name: &'static str,
    buildsystem: &'static str,
    only_arches: Vec<&'static str>,
    cleanup: Vec<&'static str>,
    build_options: BuildOptions,
    build_commands: Vec<String>,
    sources: Vec<Source>,
}

/// How flatpak-builder treats what a module installs.
#[derive(Serialize)]
#[serde(rename_all = "kebab-case")]
struct BuildOptions {
    /// flatpak-builder strips every binary a module installs and moves its debug
    /// information aside; done to the toolchain, that breaks `libLLVM.so` and rustc no
    /// longer loads. The toolchain is removed from the finished app anyway.
    strip: bool,
    no_debuginfo: bool,
}

/// Writes `flatpak/cargo-sources.json` (or `output`) from `Cargo.lock`.
pub fn write_sources(root: &Path, output: Option<&Path>) -> Result<(), String> {
    let generated = sources_from_lock(&read_lock(root)?)?;
    let path = output.map_or_else(|| root.join(SOURCES), Path::to_path_buf);
    fs::write(&path, generated)
        .map_err(|error| format!("could not write {}: {error}", path.display()))?;
    eprintln!("wrote {}", path.display());
    Ok(())
}

/// Rewrites `flatpak/rust-toolchain.json` for the channel in `rust-toolchain.toml`,
/// with the checksums static.rust-lang.org publishes.
pub fn write_toolchain(root: &Path) -> Result<(), String> {
    let version = channel(root)?;
    let mut sums = Vec::new();
    for component in COMPONENTS {
        let url = format!("{}.sha256", archive_url(component, &version));
        eprintln!("    curl {url}");
        sums.push(fetch_sha256(&url)?);
    }
    let path = root.join(TOOLCHAIN);
    fs::write(&path, toolchain_json(&version, &sums))
        .map_err(|error| format!("could not write {TOOLCHAIN}: {error}"))?;
    eprintln!("wrote {TOOLCHAIN}");
    Ok(())
}

/// The `flatpak` step: the toolchain module is for the pinned channel, and the sources
/// can be generated from `Cargo.lock`. Nothing is written.
pub fn check(root: &Path) -> Result<(), String> {
    sources_from_lock(&read_lock(root)?)?;
    let json = fs::read_to_string(root.join(TOOLCHAIN))
        .map_err(|error| format!("could not read {TOOLCHAIN}: {error}; {RUN_TOOLCHAIN}"))?;
    check_toolchain(&json, &channel(root)?)
}

const RUN_TOOLCHAIN: &str = "run `cargo xtask flatpak-toolchain` and commit the result";

fn read_lock(root: &Path) -> Result<String, String> {
    fs::read_to_string(root.join("Cargo.lock"))
        .map_err(|error| format!("could not read Cargo.lock: {error}"))
}

/// The `channel` of `rust-toolchain.toml`.
fn channel(root: &Path) -> Result<String, String> {
    let text = fs::read_to_string(root.join("rust-toolchain.toml"))
        .map_err(|error| format!("could not read rust-toolchain.toml: {error}"))?;
    let table: toml::Table = text
        .parse()
        .map_err(|error| format!("rust-toolchain.toml is not valid TOML: {error}"))?;
    table
        .get("toolchain")
        .and_then(|toolchain| toolchain.get("channel"))
        .and_then(toml::Value::as_str)
        .map(str::to_owned)
        .ok_or_else(|| "rust-toolchain.toml has no [toolchain] channel".to_owned())
}

fn archive_url(component: &str, version: &str) -> String {
    format!("{DIST}/{component}-{version}-{TARGET}.tar.xz")
}

/// The checksum in a `.sha256` file: `<hex>  <file name>`.
fn fetch_sha256(url: &str) -> Result<String, String> {
    let output = Command::new("curl")
        .args(["--fail", "--silent", "--show-error", url])
        .output()
        .map_err(|error| format!("could not run curl: {error}"))?;
    if !output.status.success() {
        return Err(format!(
            "curl {url} failed ({}):\n{}",
            output.status,
            String::from_utf8_lossy(&output.stderr)
        ));
    }
    let text = String::from_utf8_lossy(&output.stdout);
    parse_sha256(&text).ok_or_else(|| format!("{url} did not hold a sha256 sum"))
}

fn parse_sha256(text: &str) -> Option<String> {
    let sum = text.split_whitespace().next()?;
    (sum.len() == 64 && sum.bytes().all(|byte| byte.is_ascii_hexdigit()))
        .then(|| sum.to_ascii_lowercase())
}

/// The sources file for `Cargo.lock`'s text.
fn sources_from_lock(lock: &str) -> Result<String, String> {
    let table: toml::Table = lock
        .parse()
        .map_err(|error| format!("Cargo.lock is not valid TOML: {error}"))?;
    let packages = table
        .get("package")
        .and_then(toml::Value::as_array)
        .map_or(&[][..], Vec::as_slice);
    let mut sources = Vec::new();
    for package in packages {
        let field = |key: &str| package.get(key).and_then(toml::Value::as_str);
        let (Some(name), Some(version)) = (field("name"), field("version")) else {
            return Err("Cargo.lock has a package without a name or version".to_owned());
        };
        // Workspace members have no source.
        let Some(source) = field("source") else {
            continue;
        };
        if source != CRATES_IO {
            return Err(format!(
                "package {name} {version} comes from {source}; the Flatpak build takes \
                 crates from crates.io only"
            ));
        }
        let Some(checksum) = field("checksum") else {
            return Err(format!(
                "package {name} {version} has no checksum in Cargo.lock"
            ));
        };
        let dest = format!("cargo/vendor/{name}-{version}");
        sources.push(Source::Archive {
            archive_type: Some("tar-gzip"),
            url: format!("https://static.crates.io/crates/{name}/{name}-{version}.crate"),
            sha256: checksum.to_owned(),
            dest: dest.clone(),
        });
        sources.push(Source::Inline {
            contents: format!("{{\"package\":\"{checksum}\",\"files\":{{}}}}"),
            dest,
            dest_filename: Some(".cargo-checksum.json"),
        });
    }
    sources.push(Source::Inline {
        contents: "[source.crates-io]\nreplace-with = \"vendored-sources\"\n\n\
                   [source.vendored-sources]\ndirectory = \"cargo/vendor\"\n"
            .to_owned(),
        dest: "cargo".to_owned(),
        dest_filename: Some("config.toml"),
    });
    Ok(pretty(&sources))
}

/// The toolchain module for `version`, with the checksum of each component in
/// `COMPONENTS` order.
fn toolchain_json(version: &str, sums: &[String]) -> String {
    let module = Module {
        name: "rust-toolchain",
        buildsystem: "simple",
        only_arches: vec!["x86_64"],
        cleanup: vec!["*"],
        build_options: BuildOptions {
            strip: false,
            no_debuginfo: true,
        },
        build_commands: COMPONENTS
            .iter()
            .map(|component| {
                format!("./{component}/install.sh --prefix=/app/toolchain --disable-ldconfig")
            })
            .collect(),
        sources: COMPONENTS
            .iter()
            .zip(sums)
            .map(|(component, sum)| Source::Archive {
                archive_type: None,
                url: archive_url(component, version),
                sha256: sum.clone(),
                dest: (*component).to_owned(),
            })
            .collect(),
    };
    pretty(&module)
}

fn pretty(value: &impl Serialize) -> String {
    let mut text = serde_json::to_string_pretty(value).expect("these types always serialise");
    text.push('\n');
    text
}

/// Fails unless the module is what `toolchain_json` writes for `channel`, with whatever
/// sums it holds.
fn check_toolchain(json: &str, channel: &str) -> Result<(), String> {
    let module: serde_json::Value = serde_json::from_str(json)
        .map_err(|error| format!("{TOOLCHAIN} is not valid JSON: {error}; {RUN_TOOLCHAIN}"))?;
    let sources = module
        .get("sources")
        .and_then(serde_json::Value::as_array)
        .filter(|sources| !sources.is_empty())
        .ok_or_else(|| format!("{TOOLCHAIN} has no sources; {RUN_TOOLCHAIN}"))?;
    for source in sources {
        let url = source
            .get("url")
            .and_then(serde_json::Value::as_str)
            .unwrap_or_default();
        let version = url
            .strip_prefix(DIST)
            .and_then(|rest| rest.strip_suffix(&format!("-{TARGET}.tar.xz")))
            .and_then(|rest| rest.rsplit_once('-'))
            .map(|(_, version)| version);
        if version != Some(channel) {
            return Err(format!(
                "{TOOLCHAIN} has {url}, which is not version {channel} of \
                 rust-toolchain.toml; {RUN_TOOLCHAIN}"
            ));
        }
    }
    // The version is right; the rest of the file must be what the command writes, so a
    // hand edit of a command or a URL's host fails too. Only the sums are taken from it.
    let sums: Vec<String> = sources
        .iter()
        .map(|source| {
            source
                .get("sha256")
                .and_then(serde_json::Value::as_str)
                .unwrap_or_default()
                .to_owned()
        })
        .collect();
    if sums.len() != COMPONENTS.len() || json != toolchain_json(channel, &sums) {
        return Err(format!(
            "{TOOLCHAIN} is not what `cargo xtask flatpak-toolchain` writes for {channel}; \
             {RUN_TOOLCHAIN}"
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const LOCK: &str = r#"
version = 4

[[package]]
name = "aaa"
version = "1.0.0"
source = "registry+https://github.com/rust-lang/crates.io-index"
checksum = "1111111111111111111111111111111111111111111111111111111111111111"

[[package]]
name = "hoard-thing"
version = "0.0.0"
dependencies = ["aaa", "bbb"]

[[package]]
name = "bbb"
version = "0.2.3"
source = "registry+https://github.com/rust-lang/crates.io-index"
checksum = "2222222222222222222222222222222222222222222222222222222222222222"
"#;

    fn parse(json: &str) -> Vec<serde_json::Value> {
        serde_json::from_str(json).unwrap()
    }

    #[test]
    fn registry_packages_become_an_archive_and_a_checksum_file_each() {
        let sources = parse(&sources_from_lock(LOCK).unwrap());
        // Two packages, the workspace member skipped, and the cargo configuration.
        assert_eq!(sources.len(), 5);
        assert_eq!(sources[0]["type"], "archive");
        assert_eq!(sources[0]["archive-type"], "tar-gzip");
        assert_eq!(
            sources[0]["url"],
            "https://static.crates.io/crates/aaa/aaa-1.0.0.crate"
        );
        assert_eq!(sources[0]["sha256"], "1".repeat(64));
        assert_eq!(sources[0]["dest"], "cargo/vendor/aaa-1.0.0");
        assert_eq!(sources[1]["type"], "inline");
        assert_eq!(sources[1]["dest"], "cargo/vendor/aaa-1.0.0");
        assert_eq!(sources[1]["dest-filename"], ".cargo-checksum.json");
        let checksum_file: serde_json::Value =
            serde_json::from_str(sources[1]["contents"].as_str().unwrap()).unwrap();
        assert_eq!(checksum_file["package"], "1".repeat(64));
        assert_eq!(checksum_file["files"], serde_json::json!({}));
        assert_eq!(sources[2]["dest"], "cargo/vendor/bbb-0.2.3");
        assert_eq!(sources[4]["dest"], "cargo");
        assert_eq!(sources[4]["dest-filename"], "config.toml");
        let config: toml::Table = sources[4]["contents"].as_str().unwrap().parse().unwrap();
        assert_eq!(
            config["source"]["crates-io"]["replace-with"].as_str(),
            Some("vendored-sources")
        );
        assert_eq!(
            config["source"]["vendored-sources"]["directory"].as_str(),
            Some("cargo/vendor")
        );
    }

    #[test]
    fn a_package_from_another_source_is_refused_by_name() {
        let lock = r#"
[[package]]
name = "sneaky"
version = "0.1.0"
source = "git+https://example.com/sneaky#abc"
"#;
        let error = sources_from_lock(lock).unwrap_err();
        assert!(error.contains("sneaky 0.1.0"), "{error}");
        assert!(
            error.contains("git+https://example.com/sneaky#abc"),
            "{error}"
        );
    }

    #[test]
    fn the_toolchain_module_names_the_version_and_passes_its_own_check() {
        let sums: Vec<String> = ["a", "b", "c"].iter().map(|c| c.repeat(64)).collect();
        let json = toolchain_json("1.100.1", &sums);
        assert!(json.ends_with("}\n"));
        let module: serde_json::Value = serde_json::from_str(&json).unwrap();
        assert_eq!(module["sources"][2]["dest"], "rust-std");
        assert_eq!(
            module["sources"][2]["url"],
            "https://static.rust-lang.org/dist/rust-std-1.100.1-x86_64-unknown-linux-gnu.tar.xz"
        );
        assert_eq!(module["sources"][2]["sha256"], "c".repeat(64));
        check_toolchain(&json, "1.100.1").unwrap();
    }

    #[test]
    fn a_toolchain_module_for_another_version_fails_and_names_the_command() {
        let sums = vec!["a".repeat(64); 3];
        let json = toolchain_json("1.99.0", &sums);
        let error = check_toolchain(&json, "1.100.1").unwrap_err();
        assert!(error.contains("cargo xtask flatpak-toolchain"), "{error}");
        assert!(error.contains("1.100.1"), "{error}");
    }

    #[test]
    fn a_hand_edited_toolchain_module_fails_even_at_the_right_version() {
        let sums = vec!["a".repeat(64); 3];
        let json = toolchain_json("1.100.1", &sums);
        let edited = json.replace("--disable-ldconfig", "--disable-ldconfig --verbose");
        assert_ne!(json, edited);
        let error = check_toolchain(&edited, "1.100.1").unwrap_err();
        assert!(error.contains("cargo xtask flatpak-toolchain"), "{error}");
    }

    #[test]
    fn a_sha256_file_yields_its_sum() {
        let sum = "ab".repeat(32);
        assert_eq!(
            parse_sha256(&format!(
                "{sum}  rustc-1.100.1-x86_64-unknown-linux-gnu.tar.xz\n"
            )),
            Some(sum)
        );
        assert_eq!(parse_sha256("<html>"), None);
    }
}
