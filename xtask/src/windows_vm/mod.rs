//! `cargo xtask windows-vm`: the Windows virtual machine a session builds and tests in
//! (docs/design/tooling.md, The Windows virtual machine).

mod guest;
mod lock;
mod machine;

use std::collections::HashMap;
use std::fs::{self, DirBuilder};
use std::io;
use std::net::{Ipv4Addr, SocketAddr};
use std::os::unix::fs::{DirBuilderExt, MetadataExt};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus, Stdio};
use std::time::{Duration, Instant};

use clap::Subcommand;

use machine::State;

/// The folder of the machine's files, under the user's data directory.
const FOLDER: &str = "hoard-windows-vm";
/// The snapshot `reset` returns to.
const SNAPSHOT: &str = "provisioned";
/// The steps that are the owner's, printed by `create`.
const OWNER_STEPS: &str = include_str!("../../windows-vm/owner-steps.txt");
/// The script the owner runs in Windows, put on the setup drive.
const SETUP: &str = include_str!("../../windows-vm/setup.ps1");
/// How long Windows has to start its SSH server, and to shut down.
const START_LIMIT: Duration = Duration::from_secs(5 * 60);
const STOP_LIMIT: Duration = Duration::from_secs(10 * 60);
/// How long provisioning may take.
const PROVISION_LIMIT: Duration = Duration::from_secs(90 * 60);
/// How long one request to shut down has, and how long before it is made again.
const ASK_LIMIT: Duration = Duration::from_secs(30);
const ASK_AGAIN: Duration = Duration::from_secs(30);
/// How long a short command in the guest may take.
const GUEST_LIMIT: Duration = Duration::from_secs(10 * 60);
/// How long the port has to send its banner.
const BANNER_LIMIT: Duration = Duration::from_secs(2);
/// How often to look.
const POLL: Duration = Duration::from_millis(200);

#[derive(Subcommand)]
pub enum VmTask {
    /// Say which holds: absent, off, starting, ready, or in use and by which worktree
    Status,
    /// Make the machine and open Windows' installer in a window, for the owner's steps
    Create {
        /// Microsoft's Windows 11 ISO
        #[arg(long, value_name = "PATH")]
        iso: PathBuf,
    },
    /// Install the toolchain over SSH, shut down and take the snapshot `reset` returns to
    Provision,
    /// Start the machine and wait until its SSH server answers
    Start {
        /// Show its screen on the desktop (with the owner's leave)
        #[arg(long)]
        window: bool,
    },
    /// Send this worktree to the machine and run a command in it
    Run {
        /// End the command after this long
        #[arg(long, value_name = "MINUTES", default_value_t = 30,
              value_parser = clap::value_parser!(u64).range(1..=24 * 60))]
        limit: u64,
        /// The command and its arguments
        #[arg(last = true, required = true)]
        command: Vec<String>,
    },
    /// Ask Windows to shut down and wait for QEMU to exit
    Stop,
    /// Return the disk to the snapshot taken after provisioning
    Reset,
}

pub fn run(root: &Path, task: &VmTask) -> Result<(), String> {
    let env: HashMap<String, String> = std::env::vars().collect();
    let dir = folder(&env)?;
    let lock =
        |command: &str| lock::take(&dir.join("lock"), &format!("{command} {}", root.display()));
    match task {
        VmTask::Status => status(&dir),
        VmTask::Create { iso } => {
            make_folder(&dir)?;
            let _lock = lock("create")?;
            create(&dir, iso)
        }
        VmTask::Provision => {
            present(&dir)?;
            let _lock = lock("provision")?;
            provision(root, &dir)
        }
        VmTask::Start { window } => {
            present(&dir)?;
            let _lock = lock("start")?;
            start(&dir, *window)
        }
        VmTask::Run { limit, command } => {
            // Refused before anything is started or sent.
            let script = guest::run_script("'C:\\hoard'", command)?;
            present(&dir)?;
            let _lock = lock("run")?;
            run_command(root, &dir, &script, Duration::from_secs(limit * 60))
        }
        VmTask::Stop => {
            present(&dir)?;
            let _lock = lock("stop")?;
            stop(&dir)
        }
        VmTask::Reset => {
            present(&dir)?;
            let _lock = lock("reset")?;
            reset(&dir)
        }
    }
}

/// The machine's folder: `$XDG_DATA_HOME`, or `~/.local/share`, then
/// `hoard-windows-vm`.
fn folder(env: &HashMap<String, String>) -> Result<PathBuf, String> {
    let set = |name: &str| env.get(name).filter(|value| !value.is_empty());
    match (set("XDG_DATA_HOME"), set("HOME")) {
        (Some(data), _) => Ok(Path::new(data).join(FOLDER)),
        (None, Some(home)) => Ok(Path::new(home).join(".local/share").join(FOLDER)),
        (None, None) => Err("neither XDG_DATA_HOME nor HOME is set".to_owned()),
    }
}

/// Makes the folder, for its owner alone. One that is there already, or a link to one,
/// is used as found.
fn make_folder(dir: &Path) -> Result<(), String> {
    if dir.is_dir() {
        return Ok(());
    }
    if dir.symlink_metadata().is_ok() {
        return Err(format!(
            "{} is not a folder: is the drive it links to mounted?",
            dir.display()
        ));
    }
    DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(dir)
        .map_err(|error| format!("could not create {}: {error}", dir.display()))
}

/// Refuses when there is no machine.
fn present(dir: &Path) -> Result<(), String> {
    if dir.join("disk.qcow2").exists() {
        Ok(())
    } else {
        Err(format!(
            "there is no machine in {}: its owner makes it, with `create`",
            dir.display()
        ))
    }
}

/// Looks every `POLL` until `done` says so; false past `limit`.
fn wait_until(
    limit: Duration,
    mut done: impl FnMut() -> Result<bool, String>,
) -> Result<bool, String> {
    let began = Instant::now();
    loop {
        if done()? {
            return Ok(true);
        }
        if began.elapsed() >= limit {
            return Ok(false);
        }
        #[allow(
            clippy::disallowed_methods,
            reason = "a poll of another process: nothing announces the change to this program"
        )]
        std::thread::sleep(POLL);
    }
}

fn ssh_answers() -> bool {
    let address = SocketAddr::from((Ipv4Addr::LOCALHOST, machine::PORT));
    machine::banner(address, BANNER_LIMIT)
}

/// What the machine is doing, and who holds the lock.
fn look(dir: &Path, holder: Option<&str>) -> State {
    let qmp = machine::answers(dir);
    machine::state(
        dir.join("disk.qcow2").exists(),
        holder,
        qmp,
        qmp && ssh_answers(),
    )
}

fn status(dir: &Path) -> Result<(), String> {
    let holder = lock::holder(&dir.join("lock"))?;
    let state = look(dir, holder.as_deref());
    match &state {
        State::Absent => println!("absent"),
        State::Off => println!("off"),
        State::Starting => println!("starting"),
        State::Ready => println!("ready"),
        State::InUse(worktree) => println!("in use by {worktree}"),
    }
    if state != State::Absent {
        let disk = dir.join("disk.qcow2");
        let blocks = fs::metadata(&disk)
            .map_err(|error| format!("could not read {}: {error}", disk.display()))?
            .blocks();
        #[allow(clippy::cast_precision_loss, reason = "a size to one decimal place")]
        let size = (blocks * 512) as f64 / f64::from(1 << 30);
        println!("disk: {size:.1} GiB");
    }
    Ok(())
}

/// Runs a program of the host and fails unless it succeeds.
fn succeed(command: &mut Command) -> Result<(), String> {
    let program = command.get_program().to_string_lossy().into_owned();
    let status = command
        .stdin(Stdio::null())
        .status()
        .map_err(|error| format!("could not run {program}: {error}"))?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("{program} failed ({status})"))
    }
}

/// Removes the file at `path`, if it is there.
fn remove(path: &Path) -> Result<(), String> {
    match fs::remove_file(path) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => {
            Err(format!("could not remove {}: {error}", path.display()))
        }
        _ => Ok(()),
    }
}

fn create(dir: &Path, iso: &Path) -> Result<(), String> {
    may_create(dir)?;
    let disk = dir.join("disk.qcow2");
    if !iso.is_file() {
        return Err(format!("{} is not a file", iso.display()));
    }
    machine::check_needs(&["swtpm", "qemu-system-x86_64", "qemu-img", "ssh-keygen"])?;
    let written = |error| format!("could not prepare {}: {error}", dir.display());
    // What a machine before this one left: its TPM's state and its host key are not the
    // new one's.
    remove(&dir.join("known_hosts"))?;
    if dir.join("tpm").exists() {
        fs::remove_dir_all(dir.join("tpm")).map_err(written)?;
    }
    fs::create_dir_all(dir.join("tpm")).map_err(written)?;
    fs::create_dir_all(dir.join("setup")).map_err(written)?;
    fs::copy(machine::FIRMWARE_VARS, dir.join("vars.fd")).map_err(written)?;
    if !dir.join("key").exists() {
        succeed(
            Command::new("ssh-keygen")
                .args([
                    "-q",
                    "-t",
                    "ed25519",
                    "-N",
                    "",
                    "-C",
                    "hoard-windows-vm",
                    "-f",
                ])
                .arg(dir.join("key")),
        )?;
    }
    fs::copy(dir.join("key.pub"), dir.join("setup/key.pub")).map_err(written)?;
    fs::write(dir.join("setup/setup.ps1"), SETUP).map_err(written)?;
    succeed(
        Command::new("qemu-img")
            .args(["create", "-q", "-f", "qcow2"])
            .arg(&disk)
            .arg("64G"),
    )?;
    if let Err(error) = machine::boot(dir, true, Some(iso)) {
        // The empty disk would have the next `create` refused.
        remove(&disk)?;
        return Err(error);
    }
    println!("{OWNER_STEPS}");
    Ok(())
}

/// Refuses when there is a machine, or one is running.
fn may_create(dir: &Path) -> Result<(), String> {
    let disk = dir.join("disk.qcow2");
    if disk.exists() {
        return Err(format!(
            "there is a machine already: {} exists",
            disk.display()
        ));
    }
    // One whose disk was deleted under it still has its TPM's state and keys in use.
    off(dir)
}

/// Asks Windows to shut down over `ssh`, and presses the power button when there is no
/// `ssh` or it fails.
fn ask_to_shut_down(
    ssh: Option<Command>,
    button: impl FnOnce() -> Result<(), String>,
) -> Result<(), String> {
    if let Some(mut ssh) = ssh {
        eprintln!("    asking Windows to shut down");
        let status = limited(&mut ssh, ASK_LIMIT, || Ok(()))?;
        if status.is_some_and(|status| status.success()) {
            return Ok(());
        }
    }
    eprintln!("    pressing the machine's power button");
    button()
}

/// Calls `ask` at once and then `every` so often until `gone` says so; false past
/// `limit`.
fn ask_until_gone(
    limit: Duration,
    every: Duration,
    mut ask: impl FnMut(),
    mut gone: impl FnMut() -> bool,
) -> Result<bool, String> {
    let mut asked: Option<Instant> = None;
    wait_until(limit, || {
        if gone() {
            return Ok(true);
        }
        if asked.is_none_or(|at| at.elapsed() >= every) {
            ask();
            asked = Some(Instant::now());
        }
        Ok(false)
    })
}

/// Starts the machine if it is off, and waits for its SSH server.
fn start(dir: &Path, window: bool) -> Result<(), String> {
    if machine::answers(dir) {
        if window {
            return Err("the machine is running: `stop` it before `start --window`".to_owned());
        }
    } else {
        eprintln!("    starting the machine");
        machine::boot(dir, window, None)?;
    }
    let ready = wait_until(START_LIMIT, || {
        if machine::qemu_pid(dir).is_none() {
            return Err(machine::exited(dir));
        }
        Ok(ssh_answers())
    })?;
    if ready {
        Ok(())
    } else {
        Err("the machine's SSH server did not answer within 5 minutes; \
             `start --window`, after `stop`, shows its screen"
            .to_owned())
    }
}

/// Runs `command` for at most `limit`: none is its status when it was ended there, after
/// `at_limit`.
fn limited(
    command: &mut Command,
    limit: Duration,
    at_limit: impl FnOnce() -> Result<(), String>,
) -> Result<Option<ExitStatus>, String> {
    let program = command.get_program().to_string_lossy().into_owned();
    let failed = |error| format!("could not run {program}: {error}");
    let mut child = command.stdin(Stdio::null()).spawn().map_err(failed)?;
    let mut status = None;
    wait_until(limit, || {
        status = child.try_wait().map_err(failed)?;
        Ok(status.is_some())
    })?;
    if status.is_none() {
        let ended = at_limit();
        let _ = child.kill();
        let _ = child.wait();
        ended?;
    }
    Ok(status)
}

/// Fails unless `what`, run over ssh, ran to its end, within `limit`, with status 0.
fn succeeded(what: &str, status: Option<ExitStatus>, limit: Duration) -> Result<(), String> {
    match status {
        Some(status) if status.success() => Ok(()),
        Some(status) => match status.code() {
            // ssh's own: the guest's scripts exit with less.
            Some(255) => Err(format!("{what}: the connection to the machine failed")),
            Some(code) => Err(format!("{what} exited with status {code}")),
            None => Err(format!("{what} failed ({status})")),
        },
        None => Err(format!(
            "{what} was ended at its limit of {} minutes",
            limit.as_secs() / 60
        )),
    }
}

/// `ssh` running `script` in the guest.
fn guest_command(dir: &Path, script: &str) -> Command {
    guest::ssh(dir, &guest::powershell(script))
}

/// Ends what the last run left in the guest.
fn end_run(dir: &Path) -> Result<(), String> {
    let mut ssh = guest_command(dir, guest::END_RUN);
    let status = limited(&mut ssh, GUEST_LIMIT, || Ok(()))?;
    succeeded("ending the last run", status, GUEST_LIMIT)
}

/// Runs `script` in the guest, ending it at `limit`, and fails unless it succeeds.
fn in_guest(dir: &Path, what: &str, script: &str, limit: Duration) -> Result<(), String> {
    let mut ssh = guest_command(dir, script);
    // Ended in the guest first: dropping the connection leaves its processes running.
    let status = limited(&mut ssh, limit, || end_run(dir))?;
    succeeded(what, status, limit)
}

fn run_command(root: &Path, dir: &Path, script: &str, limit: Duration) -> Result<(), String> {
    start(dir, false)?;
    end_run(dir)?;
    let sent = guest::send(root, &guest::repository_url(), &guest::git_ssh(dir))?;
    in_guest(
        dir,
        "the checkout in the machine",
        &guest::checkout_script(&sent.commit),
        GUEST_LIMIT,
    )?;
    eprintln!(
        "    sent {}; {} untracked files were not sent",
        sent.commit, sent.untracked
    );
    in_guest(dir, "the command", script, limit)
}

fn provision(root: &Path, dir: &Path) -> Result<(), String> {
    if has_snapshot(dir)? {
        off(dir)?;
        snapshot(dir, "-a")?;
    }
    start(dir, false)?;
    end_run(dir)?;
    let files = [
        root.join("xtask/windows-vm/provision.ps1"),
        root.join("rust-toolchain.toml"),
    ];
    succeed(&mut guest::scp(dir, &files))?;
    let argv = [
        "powershell",
        "-NoProfile",
        "-NonInteractive",
        "-ExecutionPolicy",
        "Bypass",
        "-File",
        "provision.ps1",
    ]
    .map(String::from);
    let script = guest::run_script("$HOME", &argv)?;
    in_guest(dir, "provision.ps1", &script, PROVISION_LIMIT)?;
    stop(dir)?;
    retake(
        |flag| snapshot(dir, flag),
        || Ok(count_snapshots(&snapshot_list(dir)?)),
    )?;
    println!("provisioned, and off");
    Ok(())
}

/// Refuses unless QEMU is not running.
fn off(dir: &Path) -> Result<(), String> {
    if machine::answers(dir) || machine::qemu_pid(dir).is_some() {
        Err("the machine is running: `stop` it first".to_owned())
    } else {
        Ok(())
    }
}

/// `qemu-img snapshot` with `flag` on the snapshot `provisioned`.
fn snapshot(dir: &Path, flag: &str) -> Result<(), String> {
    succeed(
        Command::new("qemu-img")
            .args(["snapshot", flag, SNAPSHOT])
            .arg(dir.join("disk.qcow2")),
    )
}

/// Takes the snapshot anew with `snapshot`, given `qemu-img snapshot`'s flag, so that
/// one named `provisioned` is there at every step where one was. qemu-img renames none,
/// keeps several of one name, and applies and deletes the oldest of them.
fn retake(
    mut snapshot: impl FnMut(&str) -> Result<(), String>,
    mut count: impl FnMut() -> Result<usize, String>,
) -> Result<(), String> {
    snapshot("-c")?;
    while count()? > 1 {
        snapshot("-d")?;
    }
    Ok(())
}

/// How many snapshots `qemu-img snapshot -l` lists under the name: the second column is
/// the tag.
fn count_snapshots(list: &str) -> usize {
    list.lines()
        .filter(|line| line.split_whitespace().nth(1) == Some(SNAPSHOT))
        .count()
}

/// What `qemu-img snapshot -l` says of the disk.
fn snapshot_list(dir: &Path) -> Result<String, String> {
    // `-U` reads a disk that a running machine holds.
    let output = Command::new("qemu-img")
        .args(["snapshot", "-U", "-l"])
        .arg(dir.join("disk.qcow2"))
        .stderr(Stdio::inherit())
        .output()
        .map_err(|error| format!("could not run qemu-img: {error}"))?;
    if !output.status.success() {
        return Err(format!("qemu-img failed ({})", output.status));
    }
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

fn has_snapshot(dir: &Path) -> Result<bool, String> {
    Ok(count_snapshots(&snapshot_list(dir)?) > 0)
}

fn stop(dir: &Path) -> Result<(), String> {
    let pid = machine::qemu_pid(dir);
    if !machine::answers(dir) && pid.is_none() {
        return Ok(());
    }
    let gone = ask_until_gone(
        STOP_LIMIT,
        ASK_AGAIN,
        || {
            let ssh = ssh_answers().then(|| guest::ssh(dir, "shutdown /s /t 0"));
            // A request can fail as Windows goes: whether it went is what is looked at.
            if let Err(error) = ask_to_shut_down(ssh, || machine::qmp(dir, "system_powerdown")) {
                eprintln!("    {error}");
            }
        },
        || !machine::answers(dir) && machine::qemu_pid(dir).is_none(),
    )?;
    if gone {
        Ok(())
    } else {
        Err(format!(
            "the machine did not shut down within 10 minutes; QEMU is still running{}",
            pid.map(|pid| format!(", pid {pid}")).unwrap_or_default()
        ))
    }
}

fn reset(dir: &Path) -> Result<(), String> {
    off(dir)?;
    if !has_snapshot(dir)? {
        return Err("there is no snapshot to return to: `provision` takes it".to_owned());
    }
    snapshot(dir, "-a")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scratch::Scratch;

    #[test]
    fn the_folder_is_under_the_data_directory() {
        let env = |pairs: &[(&str, &str)]| {
            folder(
                &pairs
                    .iter()
                    .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
                    .collect(),
            )
        };
        assert_eq!(
            env(&[("XDG_DATA_HOME", "/d"), ("HOME", "/h")]).unwrap(),
            PathBuf::from("/d/hoard-windows-vm")
        );
        assert_eq!(
            env(&[("XDG_DATA_HOME", ""), ("HOME", "/h")]).unwrap(),
            PathBuf::from("/h/.local/share/hoard-windows-vm")
        );
        assert!(env(&[]).is_err());
    }

    #[test]
    fn a_link_is_used_as_found_and_one_to_nothing_refused() {
        let scratch = Scratch::new();
        let target = scratch.0.join("target");
        let link = scratch.0.join("link");
        std::os::unix::fs::symlink(&target, &link).unwrap();
        let error = make_folder(&link).unwrap_err();
        assert!(error.contains("mounted"), "{error}");
        assert!(present(&link).is_err());
        fs::create_dir(&target).unwrap();
        make_folder(&link).unwrap();
        assert!(link.symlink_metadata().unwrap().is_symlink());
        let new = scratch.0.join("new");
        make_folder(&new).unwrap();
        assert_eq!(fs::metadata(&new).unwrap().mode() & 0o777, 0o700);
    }

    #[test]
    fn the_snapshots_are_counted_by_their_tag() {
        let list = "Snapshot list:\n\
                    ID        TAG               VM SIZE   DATE\n\
                    1         provisioned           0 B   2026-12-28 12:00:00\n";
        assert_eq!(count_snapshots(list), 1);
        assert_eq!(count_snapshots(""), 0);
        assert_eq!(
            count_snapshots(&list.replace("provisioned ", "provisioned2 ")),
            0
        );
        let two = format!("{list}2         provisioned           0 B   2026-12-29 12:00:00\n");
        assert_eq!(count_snapshots(&two), 2);
    }

    #[test]
    fn retaking_the_snapshot_never_leaves_none() {
        use std::cell::RefCell;
        // As qemu-img does with snapshots of one name: `-c` adds one, `-d` takes the
        // oldest. None, one, and the two an interrupted retake leaves.
        for before in [vec![], vec![1], vec![1, 2]] {
            let had = !before.is_empty();
            let disk = RefCell::new(before);
            retake(
                |flag| {
                    match flag {
                        "-c" => disk.borrow_mut().push(9),
                        "-d" => drop(disk.borrow_mut().remove(0)),
                        other => panic!("{other}"),
                    }
                    assert!(!had || !disk.borrow().is_empty());
                    Ok(())
                },
                || Ok(disk.borrow().len()),
            )
            .unwrap();
            assert_eq!(*disk.borrow(), [9]);
        }
        // A snapshot that cannot be taken costs the old one nothing.
        retake(
            |flag| {
                assert_eq!(flag, "-c");
                Err("full".to_owned())
            },
            || Ok(1),
        )
        .unwrap_err();
    }

    #[test]
    fn create_is_refused_while_qemu_runs_or_a_disk_is_there() {
        let scratch = Scratch::new();
        may_create(&scratch.0).unwrap();
        let running = std::os::unix::net::UnixListener::bind(scratch.0.join("qmp.sock")).unwrap();
        let error = may_create(&scratch.0).unwrap_err();
        assert!(error.contains("running"), "{error}");
        drop(running);
        fs::write(scratch.0.join("disk.qcow2"), "").unwrap();
        let error = may_create(&scratch.0).unwrap_err();
        assert!(error.contains("already"), "{error}");
    }

    #[test]
    fn a_shutdown_that_ssh_cannot_ask_for_presses_the_power_button() {
        for (ssh, pressed) in [
            (None, true),
            (Some(Command::new("false")), true),
            (Some(Command::new("true")), false),
        ] {
            let mut button = false;
            ask_to_shut_down(ssh, || {
                button = true;
                Ok(())
            })
            .unwrap();
            assert_eq!(button, pressed);
        }
    }

    #[test]
    fn the_shutdown_is_asked_for_again_until_the_machine_is_gone() {
        let mut asked = 0;
        let mut looked = 0;
        let gone = ask_until_gone(
            Duration::from_secs(60),
            Duration::ZERO,
            || asked += 1,
            || {
                looked += 1;
                looked > 3
            },
        );
        assert_eq!((gone, asked), (Ok(true), 3));
        // Not asked again before its time, and given up at the limit.
        let mut asked = 0;
        let gone = ask_until_gone(
            Duration::ZERO,
            Duration::from_secs(60),
            || asked += 1,
            || false,
        );
        assert_eq!((gone, asked), (Ok(false), 1));
    }

    #[test]
    fn a_command_past_its_limit_is_ended_after_what_it_left_is() {
        let scratch = Scratch::new();
        let word = scratch.0.join("followed");
        fs::write(&word, "").unwrap();
        let running = || {
            fs::read_dir("/proc").unwrap().any(|entry| {
                fs::read(entry.unwrap().path().join("cmdline")).is_ok_and(|line| {
                    String::from_utf8_lossy(&line).contains(word.to_str().unwrap())
                })
            })
        };
        let mut command = Command::new("tail");
        command.arg("-f").arg(&word);
        let mut ran_at_limit = false;
        let status = limited(&mut command, Duration::ZERO, || {
            // Its command line may not be there the moment it is spawned.
            ran_at_limit = wait_until(Duration::from_secs(60), || Ok(running()))?;
            Ok(())
        });
        assert_eq!(status, Ok(None));
        assert!(ran_at_limit, "`at_limit` comes before the kill");
        assert!(!running());
    }

    #[test]
    fn a_command_within_its_limit_gives_its_status() {
        let status = limited(&mut Command::new("false"), Duration::from_secs(60), || {
            panic!("within the limit")
        })
        .unwrap();
        assert_eq!(status.and_then(|status| status.code()), Some(1));
    }

    #[test]
    fn a_failure_is_named_by_its_status() {
        use std::os::unix::process::ExitStatusExt;
        let limit = Duration::from_secs(120);
        // A wait status: the exit code in the second byte, a signal in the first.
        let of = |raw| succeeded("it", Some(ExitStatus::from_raw(raw)), limit);
        assert_eq!(of(0), Ok(()));
        assert_eq!(of(3 << 8), Err("it exited with status 3".to_owned()));
        let error = of(255 << 8).unwrap_err();
        assert!(
            error.contains("the connection to the machine failed"),
            "{error}"
        );
        assert!(of(9).unwrap_err().starts_with("it failed"));
        let error = succeeded("it", None, limit).unwrap_err();
        assert!(error.contains("limit of 2 minutes"), "{error}");
    }
}
