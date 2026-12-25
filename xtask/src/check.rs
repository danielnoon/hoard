//! `cargo xtask check`: everything CI runs, in one command.

use std::fmt;
use std::path::{Path, PathBuf};
use std::process::Command;

use clap::{Args, ValueEnum};

use crate::{android, flatpak, licences, openapi, slices, strings};

/// The version of cargo-deny the project is checked with. CI's `deny` job reads it
/// from this line, so keep the line's form: `const CARGO_DENY_VERSION: &str = "<v>";`.
const CARGO_DENY_VERSION: &str = "0.22.3";

#[derive(Args)]
pub struct CheckArgs {
    /// Apply the rules for `main` whatever branch is checked out: `docs/slices/` must
    /// hold no files. CI passes this; so does a track just before its pull request.
    #[arg(long)]
    for_main: bool,

    /// Leave a step out. May be given more than once.
    #[arg(long, value_name = "STEP")]
    skip: Vec<Step>,
}

/// One step of the check, in the order they run.
#[derive(Clone, Copy, Debug, PartialEq, Eq, ValueEnum)]
pub enum Step {
    /// The strings catalog is valid and the files generated from it are current:
    /// `cargo xtask strings`
    Strings,
    /// The AboutLibraries entries for the Rust crates the core ships match
    /// `cargo metadata`: `cargo xtask licences`
    Licences,
    /// The checked-in OpenAPI document matches the server's code: `cargo xtask openapi`
    Openapi,
    /// The Flatpak's files are consistent: flatpak/rust-toolchain.json is for the
    /// channel in rust-toolchain.toml, and Cargo.lock holds only crates.io packages:
    /// `cargo xtask flatpak-toolchain`, `cargo xtask flatpak-sources`
    Flatpak,
    /// Formatting: `cargo fmt --all --check`
    Fmt,
    /// Lints, warnings as errors: `cargo clippy`
    Clippy,
    /// Tests: `cargo test`
    Test,
    /// Dependencies: licences, banned or duplicate crates, and sources, by
    /// `cargo deny --all-features check licenses bans sources`
    Deny,
    /// The Android debug and release APKs build, their native libraries suit 16 KB
    /// pages, and the app's OkHttp client passes the HTTP contract suite: `cargo xtask android`
    Android,
    /// `docs/slices/` holds no files on `main`
    Slices,
}

impl Step {
    const ALL: [Step; 10] = [
        Step::Strings,
        Step::Licences,
        Step::Openapi,
        Step::Flatpak,
        Step::Fmt,
        Step::Clippy,
        Step::Test,
        Step::Deny,
        Step::Android,
        Step::Slices,
    ];
}

impl fmt::Display for Step {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Step::Strings => "strings",
            Step::Licences => "licences",
            Step::Openapi => "openapi",
            Step::Flatpak => "flatpak",
            Step::Fmt => "fmt",
            Step::Clippy => "clippy",
            Step::Test => "test",
            Step::Deny => "deny",
            Step::Android => "android",
            Step::Slices => "slices",
        })
    }
}

/// How a step ended when it did not fail.
enum Outcome {
    Passed,
    Skipped(String),
}

/// Runs the steps in order and stops at the first failure.
pub fn run(args: &CheckArgs) -> Result<(), String> {
    let root = workspace_root();
    for step in Step::ALL {
        eprintln!("==> {step}");
        let outcome = if args.skip.contains(&step) {
            Outcome::Skipped("left out with --skip".to_owned())
        } else {
            run_step(step, &root, args.for_main).map_err(|error| format!("{step}: {error}"))?
        };
        match outcome {
            Outcome::Passed => eprintln!("    {step}: passed"),
            Outcome::Skipped(why) => eprintln!("    {step}: skipped ({why})"),
        }
    }
    eprintln!("check: passed");
    Ok(())
}

fn run_step(step: Step, root: &Path, for_main: bool) -> Result<Outcome, String> {
    match step {
        Step::Strings => strings::check(root).map(|()| Outcome::Passed),
        Step::Licences => licences::check(root).map(|()| Outcome::Passed),
        Step::Openapi => openapi::check(root).map(|()| Outcome::Passed),
        Step::Flatpak => flatpak::check(root).map(|()| Outcome::Passed),
        Step::Fmt => cargo(root, &["fmt", "--all", "--check"]),
        Step::Clippy => cargo(
            root,
            &[
                "clippy",
                "--workspace",
                "--all-targets",
                "--locked",
                "--",
                "-D",
                "warnings",
            ],
        ),
        Step::Test => cargo(root, &["test", "--workspace", "--locked"]),
        Step::Deny => deny(root),
        Step::Android => android::build_and_check(root).map(|()| Outcome::Passed),
        Step::Slices => slices_step(root, for_main),
    }
}

/// The repository root: the directory above this crate's manifest.
pub fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("the xtask crate sits one level below the workspace root")
        .to_path_buf()
}

pub(crate) fn cargo_command(root: &Path) -> Command {
    let cargo = std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
    let mut command = Command::new(cargo);
    command.current_dir(root);
    command
}

fn cargo(root: &Path, args: &[&str]) -> Result<Outcome, String> {
    eprintln!("    cargo {}", args.join(" "));
    let status = cargo_command(root)
        .args(args)
        .status()
        .map_err(|error| format!("could not run cargo: {error}"))?;
    if status.success() {
        Ok(Outcome::Passed)
    } else {
        Err(format!("`cargo {}` failed ({status})", args.join(" ")))
    }
}

fn deny(root: &Path) -> Result<Outcome, String> {
    let installed = cargo_command(root)
        .args(["deny", "--version"])
        .output()
        .is_ok_and(|output| output.status.success());
    if !installed {
        return Err(format!(
            "cargo-deny is not installed; install it with \
             `cargo install --locked cargo-deny@{CARGO_DENY_VERSION}`"
        ));
    }
    // Advisories are left out on purpose: they change without the repository changing,
    // and are read in the hygiene pass (docs/design/tooling.md).
    cargo(
        root,
        &[
            "deny",
            "--all-features",
            "check",
            "licenses",
            "bans",
            "sources",
        ],
    )
}

fn slices_step(root: &Path, for_main: bool) -> Result<Outcome, String> {
    let branch = current_branch(root);
    if !slices::enforced(for_main, branch.as_deref()) {
        return Ok(Outcome::Skipped(
            "not on main; CI enforces it with --for-main".to_owned(),
        ));
    }
    let stray = slices::stray_files(&root.join("docs").join("slices"))
        .map_err(|error| format!("could not read docs/slices: {error}"))?;
    if stray.is_empty() {
        return Ok(Outcome::Passed);
    }
    let mut message = String::from(
        "docs/slices/ must hold no files on main; delete each slice file when its \
         slice is closed:",
    );
    for path in &stray {
        let shown = path.strip_prefix(root).unwrap_or(path);
        message.push_str(&format!("\n      {}", shown.display()));
    }
    Err(message)
}

/// The checked-out branch, or `None` on a detached head or outside a git checkout.
fn current_branch(root: &Path) -> Option<String> {
    let output = Command::new("git")
        .current_dir(root)
        .args(["branch", "--show-current"])
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let branch = String::from_utf8(output.stdout).ok()?;
    let branch = branch.trim();
    (!branch.is_empty()).then(|| branch.to_owned())
}
