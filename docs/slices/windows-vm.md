# Slice: windows-vm

- Track: windows-vm, milestone M3
- Design areas: [tooling.md](../design/tooling.md#the-windows-virtual-machine),
  [windows.md](../design/windows.md#building-and-checking)
- Issues taken: none
- Model: medium; the hardest decision left is how a small state machine (absent, off,
  starting, ready, in use) is read from a lock, a socket and a port. What only a real
  Windows can show (quoting, elevation, killing a process tree) is tried by the
  orchestrator.

## Goal

A session builds and tests its worktree's unpushed Windows code in the owner's virtual
machine with one command.

## Acceptance checks

Seen on the real machine, by the orchestrator:

- [x] From a worktree with an unpushed commit and an uncommitted change to a tracked
  file, `cargo xtask windows-vm run -- cargo test -p hoard-query` runs that code in the
  machine and prints its result; a failing test makes the command fail.
- [x] `status` tells absent, off, starting, ready and in use (with the worktree) apart.
- [x] A second `run` is refused while one holds the lock, and names its worktree.
- [x] A `run` past its limit ends, and leaves no process of it in the machine.
- [x] `stop` shuts Windows down and QEMU and swtpm exit; it is refused during a `run`.
- [x] `reset` returns the disk to the provisioned snapshot.
- [x] A connection with a password is refused; port 2222 listens on 127.0.0.1 only.

By the implementer:

- [x] The unit tests below pass, with `cargo clippy -p xtask --all-targets -- -D warnings`.
- [x] `create`, `start`, `status`, `stop` and `reset` were run against a machine with an
  empty disk as far as that goes (see step 6).

## Out of scope

- A second session waiting for the lock instead of being refused.
- Forcing off a machine that will not shut down: `stop` says its pid and gives up.
- Sending untracked files.
- Building the Windows app (.NET, MSBuild's WinUI parts): the slices that need it.
- Building `xtask` on Windows.

## Plan

All in `xtask`, no new dependency. `serde_json` reads QMP. Pattern for a detached
process, waits and their clippy `allow`: `xtask/src/gnome_dev.rs`.

1. **`xtask/src/windows_vm/mod.rs`**: `pub fn run(root: &Path, task: &VmTask) ->
   Result<(), String>` and the clap enum `VmTask`, hung on `Task::WindowsVm` in
   `main.rs`:
   - `status`; `create --iso <PATH>`; `provision`; `start [--window]`;
     `run [--limit <MINUTES>, default 30] -- <COMMAND>...` (required, trailing);
     `stop`; `reset`.
   - Split the module by part: `machine.rs` (paths, QEMU and swtpm, QMP, state),
     `lock.rs`, `guest.rs` (ssh, scp, quoting, git push).
   - Folder: `$XDG_DATA_HOME` or `~/.local/share`, then `hoard-windows-vm/`, mode 0700.
     It may be a link to a folder elsewhere (on this computer it is, to
     `/var/mnt/games/hoard-windows-vm`): use it as found, never replace it.
     Files: `disk.qcow2`, `vars.fd`, `tpm/`, `tpm.sock`, `key`, `key.pub`,
     `known_hosts`, `lock`, `qmp.sock`, `qemu.log`, `setup/`.
2. **The machine.** swtpm, then QEMU, exactly as smoke-tested on 2026-12-28:
   ```
   swtpm socket --tpm2 --tpmstate dir=D/tpm --ctrl type=unixio,path=D/tpm.sock --terminate --daemon
   qemu-system-x86_64 -name hoard-windows -machine q35,accel=kvm,smm=on
     -global driver=cfi.pflash01,property=secure,value=on
     -cpu host,hv-relaxed,hv-vapic,hv-spinlocks=0x1fff,hv-vpindex,hv-runtime,hv-synic,hv-stimer,hv-time,hv-frequencies,hv-tlbflush,hv-ipi
     -smp 4,sockets=1,cores=4 -m 8G -rtc base=localtime
     -drive if=pflash,unit=0,format=raw,readonly=on,file=/usr/share/OVMF/OVMF_CODE_4M.ms.fd
     -drive if=pflash,unit=1,format=raw,file=D/vars.fd
     -drive if=none,id=disk,file=D/disk.qcow2,format=qcow2,discard=unmap,detect-zeroes=unmap
     -device nvme,drive=disk,serial=hoard,bootindex=0
     -netdev user,id=net,hostfwd=tcp:127.0.0.1:2222-:22 -device e1000e,netdev=net
     -chardev socket,id=chrtpm,path=D/tpm.sock -tpmdev emulator,id=tpm0,chardev=chrtpm -device tpm-crb,tpmdev=tpm0
     -device qemu-xhci -device usb-tablet -vga std -display none|gtk
     -qmp unix:D/qmp.sock,server=on,wait=off
   ```
   For `create` add the ISO as a read-only CD-ROM on SATA with `bootindex=1`, and
   `-drive if=none,id=setup,format=raw,readonly=on,file=fat:D/setup -device
   usb-storage,drive=setup`. QEMU runs in its own process group, detached, its output in
   `qemu.log`. If QEMU exits while being waited for, fail with the log's tail.
   Before starting, check that `swtpm`, `qemu-system-x86_64`, the firmware and
   `/dev/kvm` are there and name what is missing.
3. **State**, a pure function over what was seen: no `disk.qcow2` is absent; the lock
   held by a `run` or a `provision` is in use, with its worktree; `qmp.sock` refusing a
   connection is off; the port giving an `SSH-` banner within 2 s is ready; otherwise
   starting. (QEMU accepts the TCP connection before Windows listens, so only the
   banner counts.) `status` prints the state and the disk file's allocated size.
4. **The lock**: `lock`, held with `File::try_lock` for the life of every command but
   `status`; whoever takes it writes `<command> <worktree>` into it. A refusal quotes it.
   Try for 1 s, since `status` probes the lock for an instant.
5. **The commands.**
   - `create`: refused when a disk exists. Makes the folder, a 64G qcow2, `vars.fd` from
     `OVMF_VARS_4M.ms.fd`, `tpm/`, the key pair (`ssh-keygen -t ed25519 -N ""`), and
     `setup/` with `key.pub` and `setup.ps1`; starts with the window; returns once QMP
     answers, printing the owner's steps (`xtask/windows-vm/owner-steps.txt`, included
     in the binary).
   - `start`: already ready is success; running with `--window` asked is an error
     saying to stop it first; waits up to 5 minutes for the banner.
   - `provision`: when the snapshot `provisioned` exists the machine must be off, and it
     is restored first. Starts, copies `provision.ps1` and `rust-toolchain.toml` with
     `scp`, runs it with a 90 minute limit, shuts down, deletes the old snapshot and
     takes `provisioned` (`qemu-img snapshot -c`).
   - `run`: takes the lock, starts if off, ends what an earlier run left, sends the
     worktree, runs the command with inherited output, ends it at the limit. Exit status
     other than 0 is an error that names it. It leaves the machine on.
   - `stop`: off is success. `shutdown /s /t 0` over SSH when ready, else QMP
     `system_powerdown`; waits up to 10 minutes for QEMU to exit. Never kills it.
   - `reset`: machine off, snapshot there; `qemu-img snapshot -a provisioned`.
   - **SSH options**, all passed by the command: `-F none -p 2222 -i D/key -o
     IdentitiesOnly=yes -o BatchMode=yes -o UserKnownHostsFile=D/known_hosts -o
     StrictHostKeyChecking=accept-new -o ConnectTimeout=10`, user `vm`, `-n` for
     commands.
   - **A command in the guest** is `powershell -NoProfile -NonInteractive -OutputFormat
     Text -EncodedCommand <base64 of UTF-16LE>` (a base64 encoder of a few lines). The
     script turns progress off, writes `$PID` to `C:\hoard-run.pid`, goes to `C:\hoard`,
     and ends `& 'cargo' 'test' ...; exit $LASTEXITCODE`, each argument in single quotes
     with `'` doubled. An argument holding `"` is refused: Windows PowerShell 5.1 passes
     it on wrongly. Ending a run is `taskkill /T /F` on that pid, when it is still a
     `powershell`.
   - **Sending the worktree**: `git stash create` gives a commit of the tracked changes
     without touching the worktree or the stash list; empty output means clean, use
     `HEAD`. `git push --force --receive-pack="git receive-pack"
     vm@127.0.0.1:C:/hoard <sha>:refs/heads/incoming` with `GIT_SSH_COMMAND`, then in
     the guest `git checkout --force --detach <sha>` and `git clean -fd` (not `-x`: the
     guest's `target` stays). Print the commit and how many untracked files were not sent.
6. **Trying it without Windows**: point `XDG_DATA_HOME` at a scratch folder and use an
   empty file as the ISO. The owner allowed one short look at the window (2026-12-28);
   close the machine at once by QMP `quit`. Headless otherwise. Stop everything started.
7. **`xtask/windows-vm/setup.ps1`** (the owner runs it once, elevated, from the setup
   drive; ASCII, Windows PowerShell 5.1, safe to run twice): stops unless elevated and
   the user is `vm`; adds `OpenSSH.Server~~~~0.0.1.0`; writes `key.pub` to
   `C:\ProgramData\ssh\administrators_authorized_keys` with `icacls /inheritance:r
   /grant Administrators:F /grant SYSTEM:F`; puts `PasswordAuthentication no` and
   `KbdInteractiveAuthentication no` in `sshd_config` ahead of any `Match`; sets
   `DefaultShell` to Windows PowerShell; opens the rule `OpenSSH-Server-In-TCP` on every
   profile; starts sshd, automatic; turns sleep and hibernation off.
8. **`xtask/windows-vm/provision.ps1`** (`$ErrorActionPreference = 'Stop'`, each piece
   skipped when already there): Git 2.56.1.2 from its GitHub release, SHA-256
   `4666c08263a3d9e2b2631cc27a4b4b4fac67ce9815470b8fe10219dc09bd8b1f`, silent;
   `core.autocrlf false`, `safe.directory C:/hoard` system-wide; Build Tools from
   `https://aka.ms/vs/17/release/vs_buildtools.exe`, its Authenticode signature checked
   as Microsoft's (it has no published hash), `--quiet --wait --norestart --nocache
   --add Microsoft.VisualStudio.Workload.VCTools --add
   Microsoft.VisualStudio.Component.VC.Tools.x86.x64 --add
   Microsoft.VisualStudio.Component.Windows11SDK.26100`, exit 0 or 3010 accepted;
   rustup-init checked against its published `.sha256`, no default toolchain, then the
   toolchain `rust-toolchain.toml` names; nasm and ffmpeg with the URLs and hashes of
   the `windows` job in `origin/track/server-on-windows`'s `ci.yml`, unpacked under
   `C:\tools` and put on the machine's `PATH`; `git init C:\hoard`. Downloads nothing
   else. Prints each version at its end.
9. **Tests** (unit, beside the code, `crate::scratch::Scratch` for files): QEMU's
   arguments (loopback only, window or none, ISO only for `create`); each state; the
   lock refusing a second holder and quoting the first; quoting and the encoded command
   against known values; the banner read from a local listener, one that answers and one
   that does not; sending from a scratch repository to a local bare one (unpushed
   commit, uncommitted change, stash list and worktree untouched, untracked file left).
10. **Docs**: `tooling.md`'s section describes what was built; the orchestrator adds what
    the real machine showed.

## Decisions made here

The owner's, 2026-12-28, all written into
[tooling.md](../design/tooling.md#the-windows-virtual-machine):

- `swtpm` 0.10.1 installed in the session container.
- Secure Boot firmware (OVMF's `ms` variant).
- NVMe disk and e1000e network, over virtio; SATA if setup cannot see the disk.
- One administrator account, `vm` (planned as `hoard`; the owner renamed it while installing); a session provisions over SSH.
- Downloads: Build Tools 2022 (its terms accepted by the owner), rustup and the pinned
  toolchain, Git, nasm and ffmpeg at pull request 378's pins.
- The window may show for the installation and one short check.
- The files live on the drive at `/var/mnt/games`, through a link at the usual path.
- Windows' own disk encryption is turned off in the machine.
- A session may `reset` without asking, though the owner may use the machine for other things.
- Two commands more than the design had: `create` and `provision`.

## State

Approved by the owner, 2026-12-28.

Built, and every acceptance check shown on 2026-12-28 against the owner's Windows 11 Pro
(build 26300); what was seen is in tooling.md's section. Open: CI on the head commit, the
independent review.

For "Not verified": `setup.ps1` as it now stands has not been run whole (the owner ran it
before the account's name and the disk encryption changed; it parses, and the new part ran
over SSH); `provision` over an existing snapshot.

## Next step

The review of 08a5738f..e331bede ran on 2026-12-28. Fix these, test-first where a unit
test can show it; the orchestrator retries them on the real machine.

1. `provision` ends what an earlier run left (`end_run`) after its `start`, as `run` does.
2. `provision.ps1`: `Add-ToPath` first drops the machine `PATH`'s other entries under
   `C:\tools\<program>\`, so a new pin wins. After installing Build Tools, throw unless
   `Find-BuildTools` finds them.
3. The pid file holds the process id and its start time (`(Get-Process -Id
   $PID).StartTime.Ticks`); `END_RUN` ends the tree only when both match, and removes the
   file; a script that comes to its end removes it too.
4. The checkout script notes itself in the pid file like a run, so that its limit ends it:
   one prologue shared by both.
5. `stop`: SSH's `shutdown` that fails falls back to the power button, and the request is
   made again every 30 s of the wait, by whichever way answers then.
6. `quote`: double U+2018, U+2019, U+201A and U+201B as `'` is; refuse an empty argument,
   and one that holds white space and ends in a backslash (PowerShell 5.1 passes both on
   wrongly). tooling.md's rule names what is refused.
7. Exit status: ssh carries 8 bits. In the guest, a status outside 0 to 254 is printed in
   full on the error stream and becomes 1. ssh's own 255 is reported as the connection
   having failed.
8. `options`: `ServerAliveInterval=15`, `ServerAliveCountMax=4`, so that a push or a copy
   to a hung guest ends.
9. `start_qemu` kills and waits for its child on every error, `query-status` included.
   `create` refuses while QEMU runs (`off`), before it removes anything.
10. `Lock` unlocks in `Drop` (`File::unlock`): a child between fork and exec holds a copy
    of the descriptor.
11. `boot` ends a swtpm that `swtpm.pid` still names before it starts another.
12. `git stash create` failing says that `git add -N` files are the usual cause: add them
    or unstage them.
13. The new snapshot is taken under a temporary tag before the old one is deleted, then
    given its name; `provision` interrupted between them leaves a usable `provisioned`.
14. Commas in the ISO's path and the folder's are doubled for QEMU's options.
15. Tests: `limited` and `succeeded` (limit reached, `at_limit` before the kill, a status
    named), `qmp` against a scratch Unix socket (an event first, an error, a closed
    connection), `process` (stale file, a pid of another program), the cases of 6, and
    `send` with a staged new file and with `git add -N`.
16. tooling.md: `start --window` is refused on a running machine, not stopped for it;
    "Absent means CI" loses "or the command does not exist yet"; a run's end reaches the
    processes still in its tree; and the guest reaches what listens on the computer's
    127.0.0.1, through 10.0.2.2, since it has the internet by the same network.

Dropped: the instant between taking the lock and writing its holder (a message at worst);
a PowerShell cmdlet given to `run` reporting 1 (the design says one program).
