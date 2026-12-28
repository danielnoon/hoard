# 0107: A Windows virtual machine on the owner's computer, for iterating; CI's `windows` job stays the check

- Date: 2026-12-28
- Status: Accepted

## Context

Windows code was built only in CI's `windows` job
([decision 0054](0054-the-full-check-runs-in-ci.md) keeps the full check there, and the
Windows design of 2026-12-23 kept everything Windows there). Each try at a compile error
or a failing test cost a push and a run of several minutes. `server-on-windows`, the
first Windows slice, was being built that way on 2026-12-28, and M3 holds four spikes
and an app after it. How a session checks Windows code before it pushes was an open
question of [windows.md](../design/windows.md).

The owner asked on 2026-12-28 for a Windows virtual machine that sessions reach
directly. Seen that day in the session container: QEMU 11.0.3, OVMF and `/dev/kvm`; a
machine with UEFI firmware started with KVM on, a port forwarded from 127.0.0.1 only,
and answered QMP. The container has no `swtpm`, which Windows 11's TPM needs. The host
has GNOME Boxes as a Flatpak and no libvirt.

## Decision

Windows code was built only in CI's `windows` job; now a session may also build and test
it in a Windows virtual machine on the owner's computer, reached over SSH, for iteration
only and never as evidence, because a CI round trip per try is too slow for the Windows
work M3 begins. The owner confirmed that sentence, and chose each point marked.

- **CI's `windows` job is the check; the virtual machine is never evidence**, as the
  development copy of the GNOME app is not
  ([decision 0078](0078-a-development-copy-of-the-gnome-app.md)).
- **It runs in the session container**, under QEMU with KVM, capped at 4 cores, 8 GB of
  memory and a 64 GB disk, its files outside the repository. Boxes was ruled out: a
  session cannot start or stop its machines without `distrobox-host-exec`.
- **Windows 11, from Microsoft's ISO** (owner's choice, over Windows Server 2025's
  evaluation, which is the runner's system and needs no TPM, and over Windows 11
  Enterprise's 90-day evaluation): it is the app's target, so one machine serves the
  server now and the app later.
- **The image, its licence, the installation, the account, its password and trusting
  the key are the owner's.** A session does none of them and holds no password.
- **Sessions reach it through Windows' OpenSSH server**, by key only, on a port
  forwarded from 127.0.0.1.
- **Code reaches it by `git push` over that connection** (owner's choice, over fetching
  the pushed branch from GitHub, and over a shared folder): unpushed work can be tried,
  the machine holds no GitHub credentials, and the build stays on its own disk.
- **One session uses it at a time**, it counts among the sessions building at once, and
  a session that finds it absent works through CI and does not create it.
- **Its commands and its provisioning are a slice**, `windows-vm` (owner's choice, over
  writing them with this record, untried): they cannot be tried until Windows is
  installed.

## Consequences

- A second environment to keep like CI's: Build Tools, Rust, nasm and ffmpeg drift from
  the runner's unless the provisioning script follows the job. It is Windows 11 where
  the runner is Windows Server 2025, which is one more reason it is never evidence.
- 8 GB of memory, and 64 GB of disk or more with its snapshot, on a machine that has
  run out of both. The machine is off when no session is using it.
- The guest reaches the internet, as cargo and rustup need; nothing reaches the guest
  but a loopback address, by key.
- Looking at the app stays the owner's eyes: the machine draws in software, and playback
  is judged on the real machine.
- Until `windows-vm` is built, sessions work through CI as before.
