//! What is said to the guest: ssh, scp, PowerShell's quoting, and `git push`.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use super::machine::PORT;

/// Who the commands sign in as, and where.
const ACCOUNT: &str = "vm@127.0.0.1";

/// Where a run notes the process id of its PowerShell, in the guest.
const PID_FILE: &str = "C:\\hoard-run.pid";

/// Turns off, for a run's command, the privileges that pass over access lists.
const DROP_PRIVILEGES: &str = include_str!("../../windows-vm/drop-privileges.ps1");

/// Ends what the last run left in the guest: the process that noted itself, and no other
/// that has its number since.
pub const END_RUN: &str = "\
$ProgressPreference = 'SilentlyContinue'
$file = 'C:\\hoard-run.pid'
$id, $ticks = (Get-Content $file -ErrorAction SilentlyContinue) -split ' '
$process = if ($id) { Get-Process -Id $id -ErrorAction SilentlyContinue }
if ($process -and $process.StartTime.Ticks -eq $ticks) {
    taskkill /T /F /PID $id | Out-Null
    if ($LASTEXITCODE) { exit $LASTEXITCODE }
}
Remove-Item $file -ErrorAction SilentlyContinue
exit 0
";

/// The script that puts the guest's repository on `commit`, its build output kept.
pub fn checkout_script(commit: &str) -> String {
    script(
        "'C:\\hoard'",
        &format!(
            "git checkout --quiet --force --detach {commit}\n\
             if (-not $LASTEXITCODE) {{ git clean --quiet -fd }}"
        ),
    )
}

/// The output of git run in `root`, trimmed.
fn git(root: &Path, args: &[&str]) -> Result<String, String> {
    let output = Command::new("git")
        .arg("-C")
        .arg(root)
        .args(args)
        .stdin(Stdio::null())
        .stderr(Stdio::inherit())
        .output()
        .map_err(|error| format!("could not run git: {error}"))?;
    if !output.status.success() {
        return Err(format!(
            "`git {}` failed ({})",
            args.join(" "),
            output.status
        ));
    }
    Ok(String::from_utf8_lossy(&output.stdout).trim().to_owned())
}

/// The options of every connection, for the key and known hosts in `dir`.
fn options(dir: &Path) -> Vec<String> {
    let mut args = vec!["-F".to_owned(), "none".to_owned()];
    args.extend(["-i".to_owned(), dir.join("key").display().to_string()]);
    for option in [
        "IdentitiesOnly=yes".to_owned(),
        "BatchMode=yes".to_owned(),
        format!("UserKnownHostsFile={}", dir.join("known_hosts").display()),
        "StrictHostKeyChecking=accept-new".to_owned(),
        "ConnectTimeout=10".to_owned(),
        // A push or a copy to a guest that has hung ends within a minute or so.
        "ServerAliveInterval=15".to_owned(),
        "ServerAliveCountMax=4".to_owned(),
        // Without it every command warns of the server's key exchange.
        "LogLevel=ERROR".to_owned(),
    ] {
        args.extend(["-o".to_owned(), option]);
    }
    args
}

/// `ssh` running `command` in the guest, with nothing on its input.
pub fn ssh(dir: &Path, command: &str) -> Command {
    let mut ssh = Command::new("ssh");
    ssh.args(options(dir))
        .args(["-p", &PORT.to_string(), "-n", ACCOUNT, command]);
    ssh
}

/// `scp` copying `files` into the account's home folder in the guest.
pub fn scp(dir: &Path, files: &[PathBuf]) -> Command {
    let mut scp = Command::new("scp");
    scp.args(options(dir))
        .args(["-q", "-P", &PORT.to_string()])
        .args(files)
        .arg(format!("{ACCOUNT}:."));
    scp
}

/// The guest's repository, as `git push` names it.
pub fn repository_url() -> String {
    format!("{ACCOUNT}:C:/hoard")
}

/// `GIT_SSH_COMMAND` for a push to the guest. git gives it to a shell.
pub fn git_ssh(dir: &Path) -> String {
    let mut words = vec!["ssh".to_owned()];
    words.extend(options(dir));
    words.extend(["-p".to_owned(), PORT.to_string()]);
    let quoted: Vec<String> = words
        .iter()
        .map(|word| format!("'{}'", word.replace('\'', "'\\''")))
        .collect();
    quoted.join(" ")
}

fn base64(bytes: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for chunk in bytes.chunks(3) {
        let mut group = [0; 4];
        group[1..=chunk.len()].copy_from_slice(chunk);
        let group = u32::from_be_bytes(group);
        for digit in 0..4 {
            out.push(if digit <= chunk.len() {
                char::from(ALPHABET[(group >> (18 - 6 * digit)) as usize & 63])
            } else {
                '='
            });
        }
    }
    out
}

/// `argument` as a PowerShell string literal that reaches a program unchanged.
fn quote(argument: &str) -> Result<String, String> {
    // Windows PowerShell 5.1 passes these on to a program wrongly.
    let wrong = if argument.contains('"') {
        Some("an argument holding a double quote")
    } else if argument.is_empty() {
        Some("an empty argument")
    } else if argument.contains(char::is_whitespace) && argument.ends_with('\\') {
        Some("an argument that holds white space and ends in a backslash")
    } else {
        None
    };
    if let Some(wrong) = wrong {
        return Err(format!(
            "cannot send `{argument}`: Windows PowerShell passes {wrong} on wrongly"
        ));
    }
    let mut literal = String::from("'");
    for character in argument.chars() {
        // Each of these ends a literal, and twice over stands for itself.
        if matches!(character, '\'' | '\u{2018}'..='\u{201B}') {
            literal.push(character);
        }
        literal.push(character);
    }
    literal.push('\'');
    Ok(literal)
}

/// The command line that runs `script` in the guest's PowerShell.
pub fn powershell(script: &str) -> String {
    let utf16: Vec<u8> = script.encode_utf16().flat_map(u16::to_le_bytes).collect();
    // The shell sshd starts is PowerShell too, which makes every failure 1 unless told
    // to pass the status on.
    format!(
        "powershell -NoProfile -NonInteractive -OutputFormat Text -EncodedCommand {}; \
         exit $LASTEXITCODE",
        base64(&utf16)
    )
}

/// `body`, run in `location` (a PowerShell expression), between what notes the script's
/// process, so that it can be ended, and what passes its status on. `body` leaves the
/// status in `$LASTEXITCODE`.
fn script(location: &str, body: &str) -> String {
    // The status is 1 until a program sets it: one that is not found sets none. ssh
    // carries 8 bits of a status, and 255 is its own.
    format!(
        "$ProgressPreference = 'SilentlyContinue'\n\
         Set-Content -Path '{PID_FILE}' \
         -Value \"$PID $((Get-Process -Id $PID).StartTime.Ticks)\"\n\
         $global:LASTEXITCODE = 1\n\
         Set-Location {location} -ErrorAction Stop\n\
         {body}\n\
         $status = $LASTEXITCODE\n\
         Remove-Item '{PID_FILE}' -ErrorAction SilentlyContinue\n\
         if ($status -lt 0 -or $status -gt 254) {{\n\
         [Console]::Error.WriteLine(\"the command exited with status $status\")\n\
         $status = 1\n\
         }}\n\
         exit $status\n"
    )
}

/// The script that runs `argv` in the guest's repository, without the privileges that
/// pass over access lists.
pub fn command_script(argv: &[String]) -> Result<String, String> {
    let call = call(argv)?;
    Ok(script("'C:\\hoard'", &format!("{DROP_PRIVILEGES}{call}")))
}

/// The script that runs `argv` in `location`, with all an administrator may do.
pub fn run_script(location: &str, argv: &[String]) -> Result<String, String> {
    Ok(script(location, &call(argv)?))
}

/// The PowerShell that calls the program `argv` names with its arguments.
fn call(argv: &[String]) -> Result<String, String> {
    let quoted: Vec<String> = argv
        .iter()
        .map(|argument| quote(argument))
        .collect::<Result<_, _>>()?;
    Ok(format!("& {}", quoted.join(" ")))
}

/// What [`send`] did.
#[derive(Debug)]
pub struct Sent {
    pub commit: String,
    pub untracked: usize,
}

/// Pushes the worktree at `root`, uncommitted changes to tracked files included, to the
/// `incoming` branch of the repository at `url`. The worktree and the stash list are
/// not touched.
pub fn send(root: &Path, url: &str, ssh: &str) -> Result<Sent, String> {
    let mut commit = git(root, &["stash", "create"]).map_err(|error| {
        format!(
            "{error}. Files added with `git add -N` are the usual cause: add them or \
             unstage them"
        )
    })?;
    if commit.is_empty() {
        commit = git(root, &["rev-parse", "HEAD"])?;
    }
    let refspec = format!("{commit}:refs/heads/incoming");
    let status = Command::new("git")
        .arg("-C")
        .arg(root)
        .args(["push", "--quiet", "--force"])
        .arg("--receive-pack=git receive-pack")
        .args([url, &refspec])
        .env("GIT_SSH_COMMAND", ssh)
        .stdin(Stdio::null())
        .status()
        .map_err(|error| format!("could not run git: {error}"))?;
    if !status.success() {
        return Err(format!("`git push` to the machine failed ({status})"));
    }
    let untracked = git(root, &["ls-files", "--others", "--exclude-standard"])?;
    Ok(Sent {
        commit,
        untracked: untracked.lines().count(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scratch::Scratch;
    use std::fs;

    #[test]
    fn base64_is_the_standard_one() {
        assert_eq!(base64(b""), "");
        assert_eq!(base64(b"f"), "Zg==");
        assert_eq!(base64(b"fo"), "Zm8=");
        assert_eq!(base64(b"foo"), "Zm9v");
        assert_eq!(base64(b"foobar"), "Zm9vYmFy");
        assert_eq!(base64(&[0xfb, 0xff, 0xfe]), "+//+");
    }

    #[test]
    fn an_argument_is_single_quoted_and_a_double_quote_refused() {
        assert_eq!(quote("cargo").unwrap(), "'cargo'");
        assert_eq!(quote("a b $x; `y`").unwrap(), "'a b $x; `y`'");
        assert_eq!(quote("it's").unwrap(), "'it''s'");
        // PowerShell takes these four for a single quote too.
        for mark in ['\u{2018}', '\u{2019}', '\u{201A}', '\u{201B}'] {
            assert_eq!(
                quote(&format!("a{mark}b")).unwrap(),
                format!("'a{mark}{mark}b'")
            );
        }
        assert!(quote("").is_err());
        assert!(quote("C:\\my dir\\").is_err());
        assert!(quote("a\tb\\").is_err());
        assert_eq!(quote("C:\\dir\\").unwrap(), "'C:\\dir\\'");
        assert_eq!(quote("C:\\my dir").unwrap(), "'C:\\my dir'");
        assert!(quote("say \"x\"").is_err());
    }

    #[test]
    fn the_command_is_encoded_as_utf_16() {
        assert_eq!(
            powershell("dir"),
            "powershell -NoProfile -NonInteractive -OutputFormat Text \
             -EncodedCommand ZABpAHIA; exit $LASTEXITCODE"
        );
    }

    const PROLOGUE: &str = "$ProgressPreference = 'SilentlyContinue'\n\
        Set-Content -Path 'C:\\hoard-run.pid' \
        -Value \"$PID $((Get-Process -Id $PID).StartTime.Ticks)\"\n\
        $global:LASTEXITCODE = 1\n";

    const EPILOGUE: &str = "$status = $LASTEXITCODE\n\
        Remove-Item 'C:\\hoard-run.pid' -ErrorAction SilentlyContinue\n\
        if ($status -lt 0 -or $status -gt 254) {\n\
        [Console]::Error.WriteLine(\"the command exited with status $status\")\n\
        $status = 1\n\
        }\n\
        exit $status\n";

    #[test]
    fn a_run_notes_itself_runs_the_command_and_passes_on_its_status() {
        let argv = ["cargo", "test", "-p", "hoard-query"].map(String::from);
        assert_eq!(
            command_script(&argv).unwrap(),
            format!(
                "{PROLOGUE}Set-Location 'C:\\hoard' -ErrorAction Stop\n\
                 {DROP_PRIVILEGES}& 'cargo' 'test' '-p' 'hoard-query'\n{EPILOGUE}"
            )
        );
        assert!(command_script(&["a\"".to_owned()]).is_err());
        assert!(!run_script("$HOME", &argv).unwrap().contains("Privilege"));
    }

    #[test]
    fn the_checkout_notes_itself_as_a_run_does() {
        assert_eq!(
            checkout_script("abc"),
            format!(
                "{PROLOGUE}Set-Location 'C:\\hoard' -ErrorAction Stop\n\
                 git checkout --quiet --force --detach abc\n\
                 if (-not $LASTEXITCODE) {{ git clean --quiet -fd }}\n{EPILOGUE}"
            )
        );
    }

    #[test]
    fn a_run_is_ended_only_as_the_process_that_noted_itself() {
        assert!(END_RUN.contains("$id, $ticks = "), "{END_RUN}");
        assert!(END_RUN.contains("$process.StartTime.Ticks -eq $ticks"));
        assert!(END_RUN.contains("Remove-Item $file"));
    }

    #[test]
    fn a_connection_to_a_hung_guest_ends() {
        let options = options(Path::new("/d")).join(" ");
        assert!(options.contains("-o ServerAliveInterval=15 "), "{options}");
        assert!(options.contains("-o ServerAliveCountMax=4"));
    }

    fn git(dir: &Path, args: &[&str]) -> String {
        let output = Command::new("git")
            .arg("-C")
            .arg(dir)
            .args(args)
            .stdin(Stdio::null())
            .output()
            .unwrap();
        assert!(output.status.success(), "git {args:?}: {output:?}");
        String::from_utf8(output.stdout).unwrap().trim().to_owned()
    }

    fn repository(scratch: &Scratch) -> (PathBuf, PathBuf) {
        let work = scratch.0.join("work");
        let bare = scratch.0.join("bare.git");
        fs::create_dir_all(&work).unwrap();
        fs::create_dir_all(&bare).unwrap();
        git(&bare, &["init", "--bare", "--quiet"]);
        git(&work, &["init", "--quiet"]);
        for (key, value) in [
            ("user.name", "t"),
            ("user.email", "t@example.invalid"),
            ("commit.gpgsign", "false"),
        ] {
            git(&work, &["config", key, value]);
        }
        fs::write(work.join("tracked"), "one\n").unwrap();
        git(&work, &["add", "tracked"]);
        git(&work, &["commit", "--quiet", "-m", "unpushed"]);
        (work, bare)
    }

    #[test]
    fn a_clean_worktree_sends_its_head() {
        let scratch = Scratch::new();
        let (work, bare) = repository(&scratch);
        let sent = send(&work, bare.to_str().unwrap(), "false").unwrap();
        assert_eq!(sent.commit, git(&work, &["rev-parse", "HEAD"]));
        assert_eq!(sent.untracked, 0);
        assert_eq!(git(&bare, &["rev-parse", "incoming"]), sent.commit);
    }

    #[test]
    fn uncommitted_changes_go_and_the_worktree_is_left_alone() {
        let scratch = Scratch::new();
        let (work, bare) = repository(&scratch);
        fs::write(work.join("tracked"), "two\n").unwrap();
        fs::write(work.join("untracked"), "no\n").unwrap();
        let head = git(&work, &["rev-parse", "HEAD"]);
        let before = git(&work, &["status", "--porcelain"]);
        let sent = send(&work, bare.to_str().unwrap(), "false").unwrap();
        assert_ne!(sent.commit, head);
        assert_eq!(sent.untracked, 1);
        assert_eq!(git(&bare, &["show", "incoming:tracked"]), "two");
        assert_eq!(
            git(&bare, &["ls-tree", "--name-only", "incoming"]),
            "tracked"
        );
        assert_eq!(git(&work, &["status", "--porcelain"]), before);
        assert_eq!(git(&work, &["rev-parse", "HEAD"]), head);
        assert_eq!(git(&work, &["stash", "list"]), "");
    }

    #[test]
    fn a_staged_new_file_is_sent() {
        let scratch = Scratch::new();
        let (work, bare) = repository(&scratch);
        fs::write(work.join("new"), "new\n").unwrap();
        git(&work, &["add", "new"]);
        let sent = send(&work, bare.to_str().unwrap(), "false").unwrap();
        assert_eq!(sent.untracked, 0);
        assert_eq!(git(&bare, &["show", "incoming:new"]), "new");
    }

    #[test]
    fn a_file_added_with_intent_alone_is_named_as_the_cause() {
        let scratch = Scratch::new();
        let (work, bare) = repository(&scratch);
        fs::write(work.join("new"), "new\n").unwrap();
        git(&work, &["add", "-N", "new"]);
        let error = send(&work, bare.to_str().unwrap(), "false").unwrap_err();
        assert!(error.contains("git add -N"), "{error}");
    }
}
