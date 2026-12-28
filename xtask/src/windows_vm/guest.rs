//! What is said to the guest: ssh, scp, PowerShell's quoting, and `git push`.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use super::machine::PORT;

/// Who the commands sign in as, and where.
const ACCOUNT: &str = "vm@127.0.0.1";

/// Where a run notes the process id of its PowerShell, in the guest.
const PID_FILE: &str = "C:\\hoard-run.pid";

/// Ends what the last run left in the guest, when its PowerShell is still there.
pub const END_RUN: &str = "\
$ProgressPreference = 'SilentlyContinue'
$id = Get-Content 'C:\\hoard-run.pid' -ErrorAction SilentlyContinue
if ($id -and (Get-Process -Id $id -ErrorAction SilentlyContinue).ProcessName -eq 'powershell') {
    taskkill /T /F /PID $id | Out-Null
    exit $LASTEXITCODE
}
exit 0
";

/// The script that puts the guest's repository on `commit`, its build output kept.
pub fn checkout_script(commit: &str) -> String {
    format!(
        "$ProgressPreference = 'SilentlyContinue'\n\
         Set-Location 'C:\\hoard' -ErrorAction Stop\n\
         git checkout --quiet --force --detach {commit}\n\
         if ($LASTEXITCODE) {{ exit $LASTEXITCODE }}\n\
         git clean --quiet -fd\n\
         exit $LASTEXITCODE\n"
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
    if argument.contains('"') {
        return Err(format!(
            "cannot send `{argument}`: Windows PowerShell passes an argument holding a \
             double quote on wrongly"
        ));
    }
    Ok(format!("'{}'", argument.replace('\'', "''")))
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

/// The script that runs `argv` in `location` (a PowerShell expression), noting its own
/// process id first so that it can be ended.
pub fn run_script(location: &str, argv: &[String]) -> Result<String, String> {
    let quoted: Vec<String> = argv
        .iter()
        .map(|argument| quote(argument))
        .collect::<Result<_, _>>()?;
    // The status is 1 until the command sets it: a command that is not found sets none.
    Ok(format!(
        "$ProgressPreference = 'SilentlyContinue'\n\
         Set-Content -Path '{PID_FILE}' -Value $PID\n\
         Set-Location {location} -ErrorAction Stop\n\
         $global:LASTEXITCODE = 1\n\
         & {}; exit $LASTEXITCODE\n",
        quoted.join(" ")
    ))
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
    let mut commit = git(root, &["stash", "create"])?;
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

    #[test]
    fn the_script_notes_its_pid_and_ends_with_the_command() {
        let argv = ["cargo", "test", "-p", "hoard-query"].map(String::from);
        assert_eq!(
            run_script("'C:\\hoard'", &argv).unwrap(),
            "$ProgressPreference = 'SilentlyContinue'\n\
             Set-Content -Path 'C:\\hoard-run.pid' -Value $PID\n\
             Set-Location 'C:\\hoard' -ErrorAction Stop\n\
             $global:LASTEXITCODE = 1\n\
             & 'cargo' 'test' '-p' 'hoard-query'; exit $LASTEXITCODE\n"
        );
        assert!(run_script("x", &["a\"".to_owned()]).is_err());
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
}
