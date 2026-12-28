//! The virtual machine as the host sees it: its files, QEMU and swtpm, QMP, its state.

use std::fs::{self, File};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::os::unix::net::UnixStream;
use std::os::unix::process::CommandExt;
use std::path::Path;
#[cfg(test)]
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::time::Duration;

use super::wait_until;

/// The port on 127.0.0.1 that reaches the guest's SSH server.
pub const PORT: u16 = 2222;

/// The machine's name, by which its process is known.
const NAME: &str = "hoard-windows";
/// The Secure Boot firmware with Microsoft's keys, and its variables to start from.
const FIRMWARE_CODE: &str = "/usr/share/OVMF/OVMF_CODE_4M.ms.fd";
pub const FIRMWARE_VARS: &str = "/usr/share/OVMF/OVMF_VARS_4M.ms.fd";
/// How long QEMU has to answer QMP, and QMP to answer a command.
const QMP_LIMIT: Duration = Duration::from_secs(30);

/// Whether `program` is in a folder of `PATH`.
fn on_path(program: &str) -> bool {
    std::env::var_os("PATH")
        .is_some_and(|path| std::env::split_paths(&path).any(|dir| dir.join(program).is_file()))
}

/// Refuses, naming each program of `programs` and file the machine needs that is not
/// there.
pub fn check_needs(programs: &[&str]) -> Result<(), String> {
    let mut missing: Vec<&str> = programs
        .iter()
        .copied()
        .filter(|program| !on_path(program))
        .collect();
    for file in [FIRMWARE_CODE, FIRMWARE_VARS, "/dev/kvm"] {
        if !Path::new(file).exists() {
            missing.push(file);
        }
    }
    if missing.is_empty() {
        Ok(())
    } else {
        Err(format!("missing: {}", missing.join(", ")))
    }
}

/// Whether the process whose id is in the file at `path` is still there and is the one
/// with `word` in its command line. Returns its id.
fn process(path: &Path, word: &str) -> Option<u32> {
    let pid: u32 = fs::read_to_string(path).ok()?.trim().parse().ok()?;
    // A process that has exited and is not yet waited for has an empty one.
    let line = fs::read(format!("/proc/{pid}/cmdline")).ok()?;
    String::from_utf8_lossy(&line).contains(word).then_some(pid)
}

/// The id of QEMU's process while it runs.
pub fn qemu_pid(dir: &Path) -> Option<u32> {
    process(&dir.join("qemu.pid"), NAME)
}

/// Whether QMP's socket takes a connection.
pub fn answers(dir: &Path) -> bool {
    UnixStream::connect(dir.join("qmp.sock")).is_ok()
}

/// Sends QMP's `command`, one that takes no arguments, and waits for its reply.
pub fn qmp(dir: &Path, command: &str) -> Result<(), String> {
    let failed = |error: &dyn std::fmt::Display| format!("QMP {command}: {error}");
    let mut stream = UnixStream::connect(dir.join("qmp.sock")).map_err(|error| failed(&error))?;
    stream
        .set_read_timeout(Some(QMP_LIMIT))
        .map_err(|error| failed(&error))?;
    let mut lines = BufReader::new(stream.try_clone().map_err(|error| failed(&error))?).lines();
    let mut next = || -> Result<serde_json::Value, String> {
        let line = lines
            .next()
            .ok_or_else(|| failed(&"the connection closed"))?
            .map_err(|error| failed(&error))?;
        serde_json::from_str(&line).map_err(|error| failed(&error))
    };
    next()?; // The greeting.
    for execute in ["qmp_capabilities", command] {
        let request = serde_json::json!({ "execute": execute });
        writeln!(stream, "{request}").map_err(|error| failed(&error))?;
        loop {
            let reply = next()?;
            if let Some(error) = reply.get("error") {
                return Err(failed(error));
            }
            // Anything else is an event.
            if reply.get("return").is_some() {
                break;
            }
        }
    }
    Ok(())
}

/// The last lines of the file at `path`.
fn tail(path: &Path) -> String {
    let text = fs::read_to_string(path).unwrap_or_default();
    let lines: Vec<&str> = text.lines().collect();
    lines[lines.len().saturating_sub(20)..].join("\n")
}

/// What to say when QEMU has exited while it was waited for.
pub fn exited(dir: &Path) -> String {
    let log = dir.join("qemu.log");
    format!("QEMU exited; the end of {}:\n{}", log.display(), tail(&log))
}

/// Ends the swtpm that `swtpm.pid` still names, and waits until it is gone: it holds the
/// TPM's state, so no other starts beside it.
fn end_swtpm(dir: &Path) -> Result<(), String> {
    let file = dir.join("swtpm.pid");
    // The socket's path is in the command line of this machine's swtpm alone.
    let socket = dir.join("tpm.sock").display().to_string();
    let Some(pid) = process(&file, &socket) else {
        return Ok(());
    };
    Command::new("kill")
        .arg(pid.to_string())
        .status()
        .map_err(|error| format!("could not run kill: {error}"))?;
    if wait_until(QMP_LIMIT, || Ok(process(&file, &socket).is_none()))? {
        Ok(())
    } else {
        Err(format!("the swtpm left behind did not end, pid {pid}"))
    }
}

/// Gives `child` to `check`, and kills and waits for it when that fails.
fn kill_on_error(
    mut child: Child,
    check: impl FnOnce(&mut Child) -> Result<(), String>,
) -> Result<(), String> {
    let checked = check(&mut child);
    if checked.is_err() {
        let _ = child.kill();
        let _ = child.wait();
    }
    checked
}

/// Starts swtpm and then QEMU, detached, and waits until QEMU answers QMP.
pub fn boot(dir: &Path, window: bool, iso: Option<&Path>) -> Result<(), String> {
    check_needs(&["swtpm", "qemu-system-x86_64"])?;
    end_swtpm(dir)?;
    let at = |name: &str| dir.join(name).display().to_string();
    let status = Command::new("swtpm")
        .args(["socket", "--tpm2"])
        .args(["--tpmstate", &format!("dir={}", at("tpm"))])
        .args(["--ctrl", &format!("type=unixio,path={}", at("tpm.sock"))])
        .args(["--pid", &format!("file={}", at("swtpm.pid"))])
        .args(["--terminate", "--daemon"])
        .status()
        .map_err(|error| format!("could not run swtpm: {error}"))?;
    if !status.success() {
        return Err(format!("swtpm did not start ({status})"));
    }
    let started = start_qemu(dir, window, iso);
    if started.is_err() {
        // It ends itself only once QEMU has connected and gone. The failure to start is
        // the one to report.
        let _ = end_swtpm(dir);
    }
    started
}

fn start_qemu(dir: &Path, window: bool, iso: Option<&Path>) -> Result<(), String> {
    let log = dir.join("qemu.log");
    let opened = |error| format!("could not open {}: {error}", log.display());
    let file = File::create(&log).map_err(opened)?;
    let again = file.try_clone().map_err(opened)?;
    let child = Command::new("qemu-system-x86_64")
        .args(qemu_args(dir, window, iso))
        .stdin(Stdio::null())
        .stdout(file)
        .stderr(again)
        .process_group(0)
        .spawn()
        .map_err(|error| format!("could not start qemu-system-x86_64: {error}"))?;
    kill_on_error(child, |child| {
        let up = wait_until(QMP_LIMIT, || {
            if gone(child) {
                return Err(exited(dir));
            }
            Ok(answers(dir))
        })?;
        if up {
            qmp(dir, "query-status")
        } else {
            Err(format!("QEMU did not answer QMP: {}", tail(&log)))
        }
    })
}

/// Whether `child` has exited.
fn gone(child: &mut Child) -> bool {
    matches!(child.try_wait(), Ok(Some(_)))
}

/// The arguments of QEMU for the machine whose files are in `dir`. `iso` is given to
/// `create` alone.
pub fn qemu_args(dir: &Path, window: bool, iso: Option<&Path>) -> Vec<String> {
    let plain = |name: &str| dir.join(name).display().to_string();
    // In a list of options a comma ends a value, and two stand for one.
    let listed = |path: &str| path.replace(',', ",,");
    let at = |name: &str| listed(&plain(name));
    let mut args: Vec<String> = Vec::new();
    let mut add = |option: &str, value: String| args.extend([option.to_owned(), value]);
    add("-name", NAME.to_owned());
    add("-machine", "q35,accel=kvm,smm=on".to_owned());
    add(
        "-global",
        "driver=cfi.pflash01,property=secure,value=on".to_owned(),
    );
    add(
        "-cpu",
        "host,hv-relaxed,hv-vapic,hv-spinlocks=0x1fff,hv-vpindex,hv-runtime,hv-synic,\
         hv-stimer,hv-time,hv-frequencies,hv-tlbflush,hv-ipi"
            .to_owned(),
    );
    add("-smp", "4,sockets=1,cores=4".to_owned());
    add("-m", "8G".to_owned());
    add("-rtc", "base=localtime".to_owned());
    add(
        "-drive",
        format!("if=pflash,unit=0,format=raw,readonly=on,file={FIRMWARE_CODE}"),
    );
    add(
        "-drive",
        format!("if=pflash,unit=1,format=raw,file={}", at("vars.fd")),
    );
    add(
        "-drive",
        format!(
            "if=none,id=disk,file={},format=qcow2,discard=unmap,detect-zeroes=unmap",
            at("disk.qcow2")
        ),
    );
    add(
        "-device",
        "nvme,drive=disk,serial=hoard,bootindex=0".to_owned(),
    );
    add(
        "-netdev",
        format!("user,id=net,hostfwd=tcp:127.0.0.1:{PORT}-:22"),
    );
    add("-device", "e1000e,netdev=net".to_owned());
    add(
        "-chardev",
        format!("socket,id=chrtpm,path={}", at("tpm.sock")),
    );
    add("-tpmdev", "emulator,id=tpm0,chardev=chrtpm".to_owned());
    add("-device", "tpm-crb,tpmdev=tpm0".to_owned());
    add("-device", "qemu-xhci".to_owned());
    add("-device", "usb-tablet".to_owned());
    add("-vga", "std".to_owned());
    add("-display", if window { "gtk" } else { "none" }.to_owned());
    add(
        "-qmp",
        format!("unix:{},server=on,wait=off", at("qmp.sock")),
    );
    add("-pidfile", plain("qemu.pid"));
    if let Some(iso) = iso {
        add(
            "-drive",
            format!(
                "if=none,id=iso,media=cdrom,format=raw,readonly=on,file={}",
                listed(&iso.display().to_string())
            ),
        );
        add("-device", "ide-cd,drive=iso,bootindex=1".to_owned());
        add(
            "-drive",
            format!(
                "if=none,id=setup,format=raw,readonly=on,file=fat:{}",
                at("setup")
            ),
        );
        add("-device", "usb-storage,drive=setup".to_owned());
    }
    args
}

/// What `status` says of the machine.
#[derive(Debug, PartialEq, Eq)]
pub enum State {
    Absent,
    Off,
    Starting,
    Ready,
    /// The worktree whose `run` or `provision` holds the lock.
    InUse(String),
}

/// The state, from what was seen: whether the disk is there, what the lock's holder
/// wrote, whether QMP answers a connection, and whether the port gave an SSH banner.
pub fn state(disk: bool, holder: Option<&str>, qmp: bool, banner: bool) -> State {
    if !disk {
        return State::Absent;
    }
    if let Some((command, worktree)) = holder.and_then(|holder| holder.split_once(' '))
        && matches!(command, "run" | "provision")
    {
        return State::InUse(worktree.to_owned());
    }
    match (qmp, banner) {
        (false, _) => State::Off,
        (true, true) => State::Ready,
        (true, false) => State::Starting,
    }
}

/// Whether the server at `address` sends an SSH banner within `limit`.
pub fn banner(address: SocketAddr, limit: Duration) -> bool {
    let Ok(mut stream) = TcpStream::connect_timeout(&address, limit) else {
        return false;
    };
    let mut start = [0; 4];
    stream.set_read_timeout(Some(limit)).is_ok()
        && stream.read_exact(&mut start).is_ok()
        && &start == b"SSH-"
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;

    fn joined(window: bool, iso: Option<&str>) -> String {
        qemu_args(Path::new("/d"), window, iso.map(Path::new)).join(" ")
    }

    #[test]
    fn the_port_is_forwarded_from_loopback_alone() {
        let args = joined(false, None);
        assert!(args.contains("hostfwd=tcp:127.0.0.1:2222-:22 "), "{args}");
        assert_eq!(args.matches("hostfwd").count(), 1);
    }

    #[test]
    fn there_is_a_window_only_when_asked_for() {
        assert!(joined(false, None).contains("-display none"));
        assert!(joined(true, None).contains("-display gtk"));
    }

    #[test]
    fn only_create_has_the_installer_and_the_setup_drive() {
        let without = joined(false, None);
        assert!(!without.contains("cdrom") && !without.contains("/d/setup"));
        let with = joined(true, Some("/w.iso"));
        assert!(with.contains("media=cdrom,format=raw,readonly=on,file=/w.iso"));
        assert!(with.contains("-device ide-cd,drive=iso,bootindex=1"));
        assert!(with.contains("file=fat:/d/setup -device usb-storage,drive=setup"));
        // The bus of the setup drive is there before the drive asks for it.
        assert!(with.find("qemu-xhci").unwrap() < with.find("usb-storage").unwrap());
    }

    #[test]
    fn each_state_is_told_apart() {
        let run = Some("run /work/one");
        assert_eq!(state(false, run, true, true), State::Absent);
        assert_eq!(
            state(true, run, false, false),
            State::InUse("/work/one".into())
        );
        assert_eq!(
            state(true, Some("provision /w"), true, true),
            State::InUse("/w".into())
        );
        assert_eq!(state(true, None, false, false), State::Off);
        assert_eq!(state(true, None, true, false), State::Starting);
        assert_eq!(state(true, None, true, true), State::Ready);
        // A `start` holding the lock does not make the machine in use.
        assert_eq!(state(true, Some("start /w"), true, false), State::Starting);
    }

    #[test]
    fn only_a_server_that_says_ssh_has_a_banner() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        // Connections are accepted by the kernel; nothing is said, as with QEMU's port
        // before Windows listens.
        assert!(!banner(address, Duration::from_millis(200)));
        let serve = std::thread::spawn(move || {
            // The first accepted is the silent one above.
            let _silent = listener.accept().unwrap();
            let (mut stream, _) = listener.accept().unwrap();
            stream
                .write_all(b"SSH-2.0-OpenSSH_for_Windows_9.5\r\n")
                .unwrap();
        });
        assert!(banner(address, Duration::from_secs(60)));
        serve.join().unwrap();
    }

    #[test]
    fn a_closed_port_has_no_banner() {
        // An address no other test listens on, so that none is given this port once it
        // is closed.
        let address = TcpListener::bind("127.0.0.77:0")
            .unwrap()
            .local_addr()
            .unwrap();
        assert!(!banner(address, Duration::from_secs(60)));
    }

    use crate::scratch::Scratch;
    use std::os::unix::net::UnixListener;

    #[test]
    fn a_comma_in_a_path_is_doubled_where_qemu_splits_options() {
        let args = qemu_args(Path::new("/d,x"), true, Some(Path::new("/w,in.iso"))).join(" ");
        for want in [
            "file=/d,,x/vars.fd",
            "file=/d,,x/disk.qcow2,",
            "path=/d,,x/tpm.sock",
            "unix:/d,,x/qmp.sock,server=on",
            "file=fat:/d,,x/setup",
            "file=/w,,in.iso",
            // Not a list of options: taken as it is.
            "-pidfile /d,x/qemu.pid",
        ] {
            assert!(args.contains(want), "{want}: {args}");
        }
    }

    /// Serves one QMP connection: the greeting, then `replies` for each request.
    fn serve(dir: &Path, replies: &'static [&'static str]) -> std::thread::JoinHandle<()> {
        let listener = UnixListener::bind(dir.join("qmp.sock")).unwrap();
        std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut requests = BufReader::new(stream.try_clone().unwrap()).lines();
            writeln!(stream, r#"{{"QMP": {{}}}}"#).unwrap();
            for reply in replies {
                requests.next().unwrap().unwrap();
                writeln!(stream, "{reply}").unwrap();
            }
        })
    }

    #[test]
    fn qmp_reads_past_events_to_the_reply() {
        let scratch = Scratch::new();
        let server = serve(
            &scratch.0,
            &[
                r#"{"return": {}}"#,
                "{\"event\": \"POWERDOWN\"}\n{\"return\": {}}",
            ],
        );
        qmp(&scratch.0, "system_powerdown").unwrap();
        server.join().unwrap();
    }

    #[test]
    fn qmp_reports_an_error_and_a_closed_connection() {
        let scratch = Scratch::new();
        let server = serve(
            &scratch.0,
            &[
                r#"{"return": {}}"#,
                r#"{"error": {"desc": "no such thing"}}"#,
            ],
        );
        let error = qmp(&scratch.0, "nonsense").unwrap_err();
        assert!(error.contains("no such thing"), "{error}");
        server.join().unwrap();

        let scratch = Scratch::new();
        let server = serve(&scratch.0, &[r#"{"return": {}}"#]);
        let error = qmp(&scratch.0, "query-status").unwrap_err();
        assert!(error.contains("query-status"), "{error}");
        server.join().unwrap();
    }

    /// A process with `word` in its command line, which lives while its input is open.
    fn waiting(word: &str) -> Child {
        let mut child = Command::new("sh")
            .args(["-c", "echo here; read line", "sh", word])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        // It says so itself: its command line is not there the moment it is spawned.
        let mut here = String::new();
        BufReader::new(child.stdout.take().unwrap())
            .read_line(&mut here)
            .unwrap();
        child
    }

    #[test]
    fn a_pid_file_names_a_process_only_while_it_is_that_program() {
        let scratch = Scratch::new();
        let file = scratch.0.join("pid");
        assert_eq!(process(&file, "needle"), None);
        fs::write(&file, "not a number").unwrap();
        assert_eq!(process(&file, "needle"), None);
        let mut child = waiting("needle");
        fs::write(&file, format!("{}\n", child.id())).unwrap();
        assert_eq!(process(&file, "needle"), Some(child.id()));
        // The number has gone to another program.
        assert_eq!(process(&file, "something-else"), None);
        child.kill().unwrap();
        child.wait().unwrap();
        assert_eq!(process(&file, "needle"), None);
    }

    #[test]
    fn an_swtpm_left_behind_is_ended_and_no_other_process() {
        let scratch = Scratch::new();
        let file = scratch.0.join("swtpm.pid");
        end_swtpm(&scratch.0).unwrap();

        let mut other = waiting("path=/elsewhere/tpm.sock");
        fs::write(&file, other.id().to_string()).unwrap();
        end_swtpm(&scratch.0).unwrap();
        assert!(!gone(&mut other));
        other.kill().unwrap();
        other.wait().unwrap();

        let word = format!("path={}", scratch.0.join("tpm.sock").display());
        let mut left = waiting(&word);
        // Its input stays open: only being killed ends it.
        let input = left.stdin.take();
        fs::write(&file, left.id().to_string()).unwrap();
        end_swtpm(&scratch.0).unwrap();
        assert!(!left.wait().unwrap().success());
        drop(input);
    }

    #[test]
    fn a_child_that_fails_its_check_is_killed_and_waited_for() {
        let child = waiting("x");
        let proc = PathBuf::from(format!("/proc/{}", child.id()));
        assert_eq!(
            kill_on_error(child, |_| Err("no".to_owned())),
            Err("no".to_owned())
        );
        assert!(!proc.exists());
    }
}
