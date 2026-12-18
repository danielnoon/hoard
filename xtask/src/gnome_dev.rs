//! `cargo xtask gnome-dev`: builds the GNOME app's development copy and the server,
//! restarts the copy and leaves it running (docs/design/gnome.md, Development copy).

use std::collections::HashMap;
use std::fs;
use std::io;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use crate::check::cargo_command;

/// The development copy's application id, and so its name on the session bus.
const APP_ID: &str = "dev.beaw.Hoard.Devel";
/// The folder the copy keeps under each of the four user directories.
const FOLDER: &str = "hoard-devel";
/// How long to wait for the copy's name to leave the bus, and to appear on it.
const LIMIT: Duration = Duration::from_secs(30);
/// How often to look.
const POLL: Duration = Duration::from_millis(100);

/// The arguments of the build.
fn cargo_args() -> Vec<&'static str> {
    vec![
        "build",
        "--locked",
        "-p",
        "hoard-gnome",
        "--features",
        "hoard-gnome/devel",
        "-p",
        "hoard-server",
    ]
}

/// The four `hoard-devel` folders, from the environment's `XDG_*` variables and `HOME`:
/// data, state, config and cache. An unset or empty variable, or a relative one, gives
/// the default under `HOME`.
fn folders(env: &HashMap<String, String>) -> Result<[PathBuf; 4], String> {
    let home = env
        .get("HOME")
        .filter(|home| !home.is_empty())
        .map(PathBuf::from);
    let pick = |variable: &str, default: &str| -> Result<PathBuf, String> {
        match env
            .get(variable)
            .map(PathBuf::from)
            .filter(|path| path.is_absolute())
        {
            Some(base) => Ok(base.join(FOLDER)),
            None => home
                .as_ref()
                .map(|home| home.join(default).join(FOLDER))
                .ok_or_else(|| format!("neither {variable} nor HOME is set")),
        }
    };
    Ok([
        pick("XDG_DATA_HOME", ".local/share")?,
        pick("XDG_STATE_HOME", ".local/state")?,
        pick("XDG_CONFIG_HOME", ".config")?,
        pick("XDG_CACHE_HOME", ".cache")?,
    ])
}

/// Whether `path` is a folder this command may remove: its last component is exactly
/// `hoard-devel`.
fn is_devel_folder(path: &Path) -> bool {
    path.file_name().is_some_and(|name| name == FOLDER)
}

/// Removes each of `folders` whose last component is `hoard-devel`; a missing one is
/// fine, and any other path is refused before anything is removed.
fn remove_folders(folders: &[PathBuf]) -> Result<(), String> {
    if let Some(bad) = folders.iter().find(|path| !is_devel_folder(path)) {
        return Err(format!(
            "refusing to remove {}: its last component is not {FOLDER}",
            bad.display()
        ));
    }
    for folder in folders {
        match fs::remove_dir_all(folder) {
            Ok(()) => eprintln!("    removed {}", folder.display()),
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(format!("could not remove {}: {error}", folder.display())),
        }
    }
    Ok(())
}

pub fn run(root: &Path, fresh: bool) -> Result<(), String> {
    let began = Instant::now();
    let env: HashMap<String, String> = std::env::vars().collect();
    let folders = folders(&env)?;
    build(root)?;
    stop()?;
    if fresh {
        remove_folders(&folders)?;
    }
    let log = start(root, &folders[1])?;
    eprintln!(
        "    started in {:.1} s; its log is {}",
        began.elapsed().as_secs_f64(),
        log.display()
    );
    Ok(())
}

fn build(root: &Path) -> Result<(), String> {
    let args = cargo_args();
    eprintln!("    cargo {}", args.join(" "));
    let status = cargo_command(root)
        .args(&args)
        .status()
        .map_err(|error| format!("could not run cargo: {error}"))?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("`cargo {}` failed ({status})", args.join(" ")))
    }
}

/// Whether the session bus has an owner for the copy's name.
fn has_owner() -> Result<bool, String> {
    let output = Command::new("gdbus")
        .args([
            "call",
            "--session",
            "--dest",
            "org.freedesktop.DBus",
            "--object-path",
            "/org/freedesktop/DBus",
            "--method",
            "org.freedesktop.DBus.NameHasOwner",
            APP_ID,
        ])
        .output()
        .map_err(|error| format!("could not run gdbus: {error}"))?;
    if !output.status.success() {
        return Err(format!(
            "gdbus could not ask the session bus ({}): {}",
            output.status,
            String::from_utf8_lossy(&output.stderr).trim()
        ));
    }
    Ok(String::from_utf8_lossy(&output.stdout).contains("true"))
}

/// Looks every `POLL` until the name's ownership is `wanted`; false past `LIMIT`.
fn wait_for_owner(wanted: bool) -> Result<bool, String> {
    let began = Instant::now();
    loop {
        if has_owner()? == wanted {
            return Ok(true);
        }
        if began.elapsed() >= LIMIT {
            return Ok(false);
        }
        #[allow(
            clippy::disallowed_methods,
            reason = "a poll of the session bus: nothing announces the name's change to this program"
        )]
        std::thread::sleep(POLL);
    }
}

/// Asks a running copy to quit and waits until its name has left the bus.
fn stop() -> Result<(), String> {
    if !has_owner()? {
        return Ok(());
    }
    eprintln!("    asking the running development copy to quit");
    let status = Command::new("gdbus")
        .args([
            "call",
            "--session",
            "--dest",
            APP_ID,
            "--object-path",
            "/dev/beaw/Hoard/Devel",
            "--method",
            "org.gtk.Actions.Activate",
            "quit",
            "[]",
            "{}",
        ])
        .stdout(Stdio::null())
        .status()
        .map_err(|error| format!("could not run gdbus: {error}"))?;
    if !status.success() {
        return Err(format!(
            "gdbus could not activate the copy's quit action ({status})"
        ));
    }
    if wait_for_owner(false)? {
        Ok(())
    } else {
        Err(
            "the development copy did not quit within 30 s; it may be asking whether to \
             stop adding files. Answer it, or close it, and run this again."
                .to_owned(),
        )
    }
}

/// Starts the copy detached, its output in `<state>/dev-copy.log`, and waits for its
/// name. Returns the log's path.
fn start(root: &Path, state: &Path) -> Result<PathBuf, String> {
    fs::create_dir_all(state)
        .map_err(|error| format!("could not create {}: {error}", state.display()))?;
    let log = state.join("dev-copy.log");
    let file = fs::File::create(&log)
        .map_err(|error| format!("could not open {}: {error}", log.display()))?;
    let again = file
        .try_clone()
        .map_err(|error| format!("could not open {}: {error}", log.display()))?;
    let binary = root.join("target/debug/hoard-gnome");
    Command::new(&binary)
        .stdin(Stdio::null())
        .stdout(file)
        .stderr(again)
        .process_group(0)
        .spawn()
        .map_err(|error| format!("could not start {}: {error}", binary.display()))?;
    if wait_for_owner(true)? {
        Ok(log)
    } else {
        Err(format!(
            "the development copy did not appear on the session bus within 30 s; the end of \
             {}:\n{}",
            log.display(),
            tail(&log)
        ))
    }
}

/// The last lines of the file at `path`.
fn tail(path: &Path) -> String {
    let text = fs::read_to_string(path).unwrap_or_default();
    let lines: Vec<&str> = text.lines().collect();
    lines[lines.len().saturating_sub(20)..].join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scratch::Scratch;

    fn env(pairs: &[(&str, &str)]) -> HashMap<String, String> {
        pairs
            .iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect()
    }

    #[test]
    fn the_build_is_the_dev_profile_of_the_copy_and_the_server() {
        assert_eq!(
            cargo_args().join(" "),
            "build --locked -p hoard-gnome --features hoard-gnome/devel -p hoard-server"
        );
        assert!(!cargo_args().iter().any(|a| a.contains("release")));
    }

    #[test]
    fn the_folders_come_from_the_xdg_variables() {
        let got = folders(&env(&[
            ("HOME", "/home/a"),
            ("XDG_DATA_HOME", "/d"),
            ("XDG_STATE_HOME", "/s"),
            ("XDG_CONFIG_HOME", "/c"),
            ("XDG_CACHE_HOME", "/k"),
        ]))
        .unwrap();
        let want = ["/d", "/s", "/c", "/k"].map(|base| PathBuf::from(base).join("hoard-devel"));
        assert_eq!(got, want);
    }

    #[test]
    fn the_folders_default_under_home() {
        let got = folders(&env(&[("HOME", "/home/a"), ("XDG_DATA_HOME", "")])).unwrap();
        let want = [
            "/home/a/.local/share/hoard-devel",
            "/home/a/.local/state/hoard-devel",
            "/home/a/.config/hoard-devel",
            "/home/a/.cache/hoard-devel",
        ]
        .map(PathBuf::from);
        assert_eq!(got, want);
        assert!(folders(&env(&[])).is_err());
    }

    #[test]
    fn only_a_folder_named_hoard_devel_is_removed() {
        let scratch = Scratch::new();
        let good = scratch.0.join("hoard-devel");
        fs::create_dir_all(good.join("inner")).unwrap();
        let other = scratch.0.join("hoard");
        fs::create_dir_all(&other).unwrap();
        let error = remove_folders(&[good.clone(), other.clone()]).unwrap_err();
        assert!(error.contains("refusing"), "{error}");
        assert!(good.exists() && other.exists(), "nothing is removed");
        assert!(!is_devel_folder(Path::new("/x/hoard-devel2")));
        assert!(!is_devel_folder(Path::new("/")));
        remove_folders(&[good.clone(), scratch.0.join("missing").join("hoard-devel")]).unwrap();
        assert!(!good.exists() && other.exists());
    }
}
