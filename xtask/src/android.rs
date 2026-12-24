//! `cargo xtask android`: build the Android app's debug and release APKs and check their
//! native libraries for 16 KB page size, then run the core's HTTP contract suite against the
//! app's OkHttp client on the host's JVM. Also the `android` step of `cargo xtask check`.
//! Design: docs/design/android.md and docs/design/tooling.md.

use std::fmt;
use std::path::{Path, PathBuf};
use std::process::Command;

use clap::Args;

use crate::page_size::{self, Library, Verdict};

/// The library the app cannot run without. Its absence means the Rust build did not
/// reach the APK, which the alignment check alone would not notice.
const CORE_LIBRARY: &str = "lib/arm64-v8a/libhoard_core.so";

/// Where `assembleDebug` writes the APK, under `android/`.
const DEBUG_APK: &str = "app/build/outputs/apk/debug/app-debug.apk";

/// Where `assembleRelease` writes the minified, unsigned APK, under `android/`.
const RELEASE_APK: &str = "app/build/outputs/apk/release/app-release-unsigned.apk";

#[derive(Args)]
pub struct AndroidArgs {
    /// Check this APK instead of building any. Needs no Android toolchain.
    #[arg(long, value_name = "PATH")]
    apk: Option<PathBuf>,
}

/// The Gradle task that runs the HTTP contract suite on the host's JVM, in the
/// `httpTesting` build type (docs/design/android.md).
const CONTRACT_TEST: &str = "testHttpTestingUnitTest";

/// With an APK given, checks it. Otherwise builds the debug and release APKs, checks
/// them and runs the contract suite.
pub fn run(root: &Path, args: &AndroidArgs) -> Result<(), String> {
    match &args.apk {
        Some(apk) => check(apk),
        None => build_and_check(root),
    }
}

/// The `android` step of `cargo xtask check`: build the debug APK and the release APK,
/// check each, and run the contract suite.
pub fn build_and_check(root: &Path) -> Result<(), String> {
    require_toolchain(root)?;
    let project = root.join("android");
    gradle(&project, "assembleDebug")?;
    check(&project.join(DEBUG_APK))?;
    gradle(&project, "assembleRelease")?;
    check(&project.join(RELEASE_APK))?;
    gradle(&project, CONTRACT_TEST)
}

fn gradle(project: &Path, task: &str) -> Result<(), String> {
    eprintln!("    ./gradlew {task}");
    let status = Command::new(project.join("gradlew"))
        .current_dir(project)
        .arg(task)
        .status()
        .map_err(|error| format!("could not run android/gradlew: {error}"))?;
    if !status.success() {
        return Err(format!("`./gradlew {task}` failed ({status})"));
    }
    Ok(())
}

fn check(apk_path: &Path) -> Result<(), String> {
    let shown = apk_path.display();
    let apk =
        std::fs::read(apk_path).map_err(|error| format!("could not read {shown}: {error}"))?;
    let libraries = page_size::check_apk(&apk).map_err(|error| format!("{shown}: {error}"))?;
    eprintln!("    16 KB page size, {shown}:");
    for library in &libraries {
        eprintln!("      {library}");
    }
    assess(&libraries)
}

/// The Android SDK and cargo-ndk must be present. Without them the step fails and says
/// what to install, as the deny step does for cargo-deny.
fn require_toolchain(root: &Path) -> Result<(), String> {
    const SETUP: &str = "see docs/design/tooling.md, \"Android toolchain\", or leave the \
                         step out with `--skip android`";
    if std::env::var_os("ANDROID_HOME").is_none() {
        return Err(format!("ANDROID_HOME is not set; {SETUP}"));
    }
    let cargo = std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
    let has_cargo_ndk = Command::new(cargo)
        .current_dir(root)
        .args(["ndk", "--version"])
        .output()
        .is_ok_and(|output| output.status.success());
    if !has_cargo_ndk {
        return Err(format!("cargo-ndk is not installed; {SETUP}"));
    }
    Ok(())
}

/// Passes when the core library is packaged and every library passes.
fn assess(libraries: &[Library]) -> Result<(), String> {
    if !libraries.iter().any(|library| library.path == CORE_LIBRARY) {
        return Err(format!("the APK holds no {CORE_LIBRARY}"));
    }
    let failed: Vec<&str> = libraries
        .iter()
        .filter(|library| !library.verdict.passes())
        .map(|library| library.path.as_str())
        .collect();
    if failed.is_empty() {
        Ok(())
    } else {
        Err(format!(
            "not 16 KB page-size compliant: {}",
            failed.join(", ")
        ))
    }
}

impl fmt::Display for Library {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let result = if self.verdict.passes() { "ok" } else { "FAIL" };
        write!(f, "{result}: {} ({})", self.path, self.verdict)
    }
}

impl fmt::Display for Verdict {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Verdict::Aligned { min_load_align } => {
                write!(
                    f,
                    "on a 16 KB boundary, LOAD aligned to {min_load_align:#x}"
                )
            }
            Verdict::Exempt32Bit => f.write_str("32-bit, exempt"),
            Verdict::Compressed => f.write_str("stored compressed"),
            Verdict::Misplaced { offset } => {
                write!(f, "stored at offset {offset}, not on a 16 KB boundary")
            }
            Verdict::SmallLoadAlign { align } => {
                write!(f, "a LOAD segment aligned to {align:#x}, below 0x4000")
            }
            Verdict::Unreadable(why) => write!(f, "unreadable: {why}"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn library(path: &str, verdict: Verdict) -> Library {
        Library {
            path: path.to_owned(),
            verdict,
        }
    }

    const ALIGNED: Verdict = Verdict::Aligned {
        min_load_align: 0x4000,
    };

    #[test]
    fn passes_when_the_core_is_packaged_and_everything_is_aligned() {
        let libraries = [
            library(CORE_LIBRARY, ALIGNED),
            library("lib/armeabi-v7a/libhoard_core.so", Verdict::Exempt32Bit),
        ];
        assert_eq!(assess(&libraries), Ok(()));
    }

    #[test]
    fn fails_without_the_core_library() {
        let libraries = [library("lib/arm64-v8a/libjnidispatch.so", ALIGNED)];
        assert!(assess(&libraries).unwrap_err().contains(CORE_LIBRARY));
        assert!(assess(&[]).is_err());
    }

    #[test]
    fn fails_naming_each_library_that_fails() {
        let jna = "lib/arm64-v8a/libjnidispatch.so";
        let libraries = [
            library(CORE_LIBRARY, ALIGNED),
            library(jna, Verdict::SmallLoadAlign { align: 0x1000 }),
        ];
        let error = assess(&libraries).unwrap_err();
        assert!(error.contains(jna), "{error}");
        assert!(!error.contains(CORE_LIBRARY), "{error}");
    }
}
