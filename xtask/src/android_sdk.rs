//! `cargo xtask android-sdk`: the Android SDK packages the build pins, read from the app's
//! build file, so that they are written in one place (docs/design/tooling.md).

use std::fs;
use std::path::Path;

/// The file that pins the packages, from the repository root.
const BUILD_FILE: &str = "android/app/build.gradle.kts";

/// Prints the packages as `sdkmanager` names them, one per line.
pub fn run(root: &Path) -> Result<(), String> {
    let build_file = fs::read_to_string(root.join(BUILD_FILE))
        .map_err(|error| format!("could not read {BUILD_FILE}: {error}"))?;
    for package in packages(&build_file)? {
        println!("{package}");
    }
    Ok(())
}

/// The platform, the build-tools and the NDK that the build file's text pins.
fn packages(build_file: &str) -> Result<[String; 3], String> {
    let (major, minor) = setting(build_file, "compileSdk", compile_sdk)?;
    let build_tools = setting(build_file, "buildToolsVersion", |line| {
        version(line, "buildToolsVersion")
    })?;
    let ndk = setting(build_file, "ndkVersion", |line| version(line, "ndkVersion"))?;
    Ok([
        format!("platforms;android-{major}.{minor}"),
        format!("build-tools;{build_tools}"),
        format!("ndk;{ndk}"),
    ])
}

/// What `read` makes of the first trimmed line it recognises.
fn setting<'a, T>(
    build_file: &'a str,
    name: &str,
    read: impl Fn(&'a str) -> Option<T>,
) -> Result<T, String> {
    build_file
        .lines()
        .find_map(|line| read(line.trim()))
        .ok_or_else(|| format!("could not read `{name}` in {BUILD_FILE}"))
}

/// The major and minor API level of a `compileSdk` line.
fn compile_sdk(line: &str) -> Option<(&str, &str)> {
    let (major, minor) = line
        .strip_prefix("compileSdk { version = release(")?
        .strip_suffix(" } }")?
        .split_once(") { minorApiLevel = ")?;
    let number = |text: &str| !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit());
    (number(major) && number(minor)).then_some((major, minor))
}

/// The quoted version, digits and dots, of a line that assigns one to `name`.
fn version<'a>(line: &'a str, name: &str) -> Option<&'a str> {
    let version = line
        .strip_prefix(name)?
        .strip_prefix(" = \"")?
        .strip_suffix('"')?;
    let numeric = version.bytes().all(|b| b.is_ascii_digit() || b == b'.');
    (!version.is_empty() && numeric).then_some(version)
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::{BUILD_FILE, packages};

    const COMPILE_SDK: &str = "    compileSdk { version = release(12) { minorApiLevel = 3 } }\n";
    const BUILD_TOOLS: &str = "    buildToolsVersion = \"4.5.6\"\n";
    const NDK: &str = "    ndkVersion = \"7.8.9\"\n";
    /// The build file's other lines that name `ndkVersion`.
    const NDK_ELSEWHERE: &str = "    abstract val ndkVersion: Property<String>\n            \
                                 ndkVersion.set(android.ndkVersion)\n";

    fn build_file(lines: &[&str]) -> String {
        format!("android {{\n{}}}\n{NDK_ELSEWHERE}", lines.concat())
    }

    #[test]
    fn the_three_settings_give_the_three_packages() {
        assert_eq!(
            packages(&build_file(&[COMPILE_SDK, BUILD_TOOLS, NDK])).unwrap(),
            ["platforms;android-12.3", "build-tools;4.5.6", "ndk;7.8.9"]
        );
    }

    fn fails_naming(lines: &[&str], setting: &str) {
        let error = packages(&build_file(lines)).unwrap_err();
        assert!(error.contains(BUILD_FILE), "{error}");
        assert!(error.contains(setting), "{error}");
    }

    #[test]
    fn a_missing_setting_is_named() {
        fails_naming(&[BUILD_TOOLS, NDK], "compileSdk");
        fails_naming(&[COMPILE_SDK, NDK], "buildToolsVersion");
        fails_naming(&[COMPILE_SDK, BUILD_TOOLS], "ndkVersion");
    }

    #[test]
    fn a_compile_sdk_of_another_shape_is_refused() {
        for line in [
            "compileSdk { version = release(12) }\n",
            "compileSdk = 12\n",
            "compileSdk { version = release(12) { minorApiLevel = x } }\n",
        ] {
            fails_naming(&[line, BUILD_TOOLS, NDK], "compileSdk");
        }
    }

    #[test]
    fn a_version_that_is_not_a_quoted_number_is_refused() {
        fails_naming(
            &[COMPILE_SDK, BUILD_TOOLS, "ndkVersion = \"$ndk\"\n"],
            "ndkVersion",
        );
        fails_naming(
            &[COMPILE_SDK, "buildToolsVersion = 4.5.6\n", NDK],
            "buildToolsVersion",
        );
    }

    #[test]
    fn the_repositorys_build_file_can_be_read() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
        let text = std::fs::read_to_string(root.join(BUILD_FILE)).unwrap();
        let [platform, build_tools, ndk] = packages(&text).unwrap();
        assert!(platform.starts_with("platforms;android-"), "{platform}");
        assert!(build_tools.starts_with("build-tools;"), "{build_tools}");
        assert!(ndk.starts_with("ndk;"), "{ndk}");
    }
}
