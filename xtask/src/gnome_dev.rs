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
/// data, state, config and cache. A non-empty variable is taken as it is, as GLib does;
/// an unset or empty one gives the default under `HOME`.
fn folders(env: &HashMap<String, String>) -> Result<[PathBuf; 4], String> {
    let home = env
        .get("HOME")
        .filter(|home| !home.is_empty())
        .map(PathBuf::from);
    let pick = |variable: &str, default: &str| -> Result<PathBuf, String> {
        match env
            .get(variable)
            .filter(|value| !value.is_empty())
            .map(PathBuf::from)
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
    let exe = std::env::current_exe()
        .map_err(|error| format!("could not find this program's own path: {error}"))?;
    let binary = sibling_binary(&exe)?;
    build(root)?;
    stop(owner_pid()?)?;
    if fresh {
        remove_folders(&folders)?;
    }
    let log = start(&binary, &folders[1])?;
    eprintln!(
        "    started in {:.1} s; its log is {}",
        began.elapsed().as_secs_f64(),
        log.display()
    );
    Ok(())
}

/// The `hoard-gnome` that cargo built beside `exe` (xtask runs from the same target
/// directory and profile as the build).
fn sibling_binary(exe: &Path) -> Result<PathBuf, String> {
    exe.parent()
        .map(|dir| dir.join("hoard-gnome"))
        .ok_or_else(|| format!("{} has no folder", exe.display()))
}

/// The process id in gdbus's `(uint32 1234,)`.
fn parse_pid(output: &str) -> Option<u32> {
    output
        .split_once("uint32")?
        .1
        .trim_start()
        .split(|c: char| !c.is_ascii_digit())
        .next()?
        .parse()
        .ok()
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

/// Runs `gdbus call` on the session bus with `args`.
fn gdbus(args: &[&str]) -> Result<std::process::Output, String> {
    Command::new("gdbus")
        .args(["call", "--session"])
        .args(args)
        .output()
        .map_err(|error| format!("could not run gdbus: {error}"))
}

/// Whether the session bus has an owner for the copy's name.
fn has_owner() -> Result<bool, String> {
    let output = gdbus(&[
        "--dest",
        "org.freedesktop.DBus",
        "--object-path",
        "/org/freedesktop/DBus",
        "--method",
        "org.freedesktop.DBus.NameHasOwner",
        APP_ID,
    ])?;
    if !output.status.success() {
        return Err(format!(
            "gdbus could not ask the session bus ({}): {}",
            output.status,
            String::from_utf8_lossy(&output.stderr).trim()
        ));
    }
    Ok(String::from_utf8_lossy(&output.stdout).contains("true"))
}

/// The process id of the name's owner, or none when it has none.
fn owner_pid() -> Result<Option<u32>, String> {
    if !has_owner()? {
        return Ok(None);
    }
    let output = gdbus(&[
        "--dest",
        "org.freedesktop.DBus",
        "--object-path",
        "/org/freedesktop/DBus",
        "--method",
        "org.freedesktop.DBus.GetConnectionUnixProcessID",
        APP_ID,
    ])?;
    if !output.status.success() {
        // The owner went between the two questions.
        return Ok(None);
    }
    let text = String::from_utf8_lossy(&output.stdout);
    parse_pid(&text)
        .map(Some)
        .ok_or_else(|| format!("gdbus answered with no process id: {}", text.trim()))
}

/// Looks every `POLL` until `done` says so; false past `LIMIT`.
fn wait_until(mut done: impl FnMut() -> Result<bool, String>) -> Result<bool, String> {
    let began = Instant::now();
    loop {
        if done()? {
            return Ok(true);
        }
        if began.elapsed() >= LIMIT {
            return Ok(false);
        }
        #[allow(
            clippy::disallowed_methods,
            reason = "a poll of the session bus and /proc: nothing announces the change to this program"
        )]
        std::thread::sleep(POLL);
    }
}

/// Asks the copy running as `old` to quit and waits until its name has left the bus and
/// its process is gone.
fn stop(old: Option<u32>) -> Result<(), String> {
    let Some(old) = old else {
        return Ok(());
    };
    eprintln!("    asking the running development copy (pid {old}) to quit");
    let output = gdbus(&[
        "--dest",
        APP_ID,
        "--object-path",
        "/dev/beaw/Hoard/Devel",
        "--method",
        "org.gtk.Actions.Activate",
        "quit",
        "[]",
        "{}",
    ])?;
    if !output.status.success() {
        return Err(format!(
            "gdbus could not activate the copy's quit action ({})",
            output.status
        ));
    }
    let gone = wait_until(|| Ok(!has_owner()? && !Path::new(&format!("/proc/{old}")).exists()))?;
    if gone {
        Ok(())
    } else {
        Err(
            "the development copy did not quit within 30 s; it may be asking whether to \
             stop adding files. Answer it, or close it, and run this again."
                .to_owned(),
        )
    }
}

/// Starts the copy at `binary` detached, its output in `<state>/dev-copy.log`, and waits
/// until the name's owner is that process. Returns the log's path.
fn start(binary: &Path, state: &Path) -> Result<PathBuf, String> {
    fs::create_dir_all(state)
        .map_err(|error| format!("could not create {}: {error}", state.display()))?;
    let log = state.join("dev-copy.log");
    let file = fs::File::create(&log)
        .map_err(|error| format!("could not open {}: {error}", log.display()))?;
    let again = file
        .try_clone()
        .map_err(|error| format!("could not open {}: {error}", log.display()))?;
    let mut child = Command::new(binary)
        .stdin(Stdio::null())
        .stdout(file)
        .stderr(again)
        .process_group(0)
        .spawn()
        .map_err(|error| format!("could not start {}: {error}", binary.display()))?;
    let mut failure = None;
    let appeared = wait_until(|| {
        if let Ok(Some(status)) = child.try_wait() {
            failure = Some(format!(
                "the development copy exited ({status}) before it took its name; the end of \
                 {}:\n{}",
                log.display(),
                tail(&log)
            ));
            return Ok(true);
        }
        match owner_pid()? {
            Some(pid) if pid == child.id() => Ok(true),
            Some(pid) => {
                failure = Some(format!(
                    "another development copy took the app id first (pid {pid}); run this again"
                ));
                Ok(true)
            }
            None => Ok(false),
        }
    })?;
    if let Some(failure) = failure {
        return Err(failure);
    }
    if appeared {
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
    fn a_relative_value_is_taken_as_it_is() {
        let got = folders(&env(&[("HOME", "/home/a"), ("XDG_DATA_HOME", "rel")])).unwrap();
        assert_eq!(got[0], PathBuf::from("rel/hoard-devel"));
    }

    #[test]
    fn the_copy_is_started_beside_xtasks_own_executable() {
        assert_eq!(
            sibling_binary(Path::new("/t/debug/xtask")).unwrap(),
            PathBuf::from("/t/debug/hoard-gnome")
        );
    }

    #[test]
    fn the_pid_is_read_from_gdbus_output() {
        assert_eq!(parse_pid("(uint32 1234,)\n"), Some(1234));
        assert_eq!(parse_pid("(true,)"), None);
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
