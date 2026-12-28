//! The machine's lock: one command at a time, and who holds it.

use std::fs::{self, File, OpenOptions, TryLockError};
use std::io::{self, Write};
use std::path::Path;
use std::time::{Duration, Instant};

/// How long to try for the lock: `status` holds it for an instant to see whether it is
/// held.
const PATIENCE: Duration = Duration::from_secs(1);
/// How often to try.
const POLL: Duration = Duration::from_millis(50);

/// The lock, held until dropped.
#[derive(Debug)]
pub struct Lock(File);

impl Drop for Lock {
    fn drop(&mut self) {
        // Closing the file is not enough: a child between its fork and its exec holds a
        // copy of the descriptor, and the lock with it.
        let _ = self.0.unlock();
    }
}

fn failed(path: &Path, error: &io::Error) -> String {
    format!("could not lock {}: {error}", path.display())
}

fn open(path: &Path) -> Result<File, String> {
    OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(path)
        .map_err(|error| failed(path, &error))
}

fn contents(path: &Path) -> Result<String, String> {
    fs::read_to_string(path).map_err(|error| failed(path, &error))
}

/// Takes the lock in the file at `path` and writes `holder` into it. A refusal quotes
/// what the holder wrote.
pub fn take(path: &Path, holder: &str) -> Result<Lock, String> {
    let mut file = open(path)?;
    let began = Instant::now();
    loop {
        match file.try_lock() {
            Ok(()) => break,
            Err(TryLockError::WouldBlock) if began.elapsed() < PATIENCE => {
                #[allow(
                    clippy::disallowed_methods,
                    reason = "a poll of another process's file lock: nothing announces its release"
                )]
                std::thread::sleep(POLL);
            }
            Err(TryLockError::WouldBlock) => {
                return Err(format!(
                    "another command holds the machine: {}",
                    contents(path)?
                ));
            }
            Err(TryLockError::Error(error)) => return Err(failed(path, &error)),
        }
    }
    file.set_len(0)
        .and_then(|()| file.write_all(holder.as_bytes()))
        .map_err(|error| failed(path, &error))?;
    Ok(Lock(file))
}

/// What the holder of the lock wrote into it, or none when nothing holds it.
pub fn holder(path: &Path) -> Result<Option<String>, String> {
    if !path.exists() {
        return Ok(None);
    }
    let file = open(path)?;
    match file.try_lock() {
        // Released at once, and by name, as `Lock` is.
        Ok(()) => {
            drop(Lock(file));
            Ok(None)
        }
        Err(TryLockError::WouldBlock) => contents(path).map(Some),
        Err(TryLockError::Error(error)) => Err(failed(path, &error)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scratch::Scratch;

    #[test]
    fn a_second_holder_is_refused_and_told_the_first() {
        let scratch = Scratch::new();
        let path = scratch.0.join("lock");
        assert_eq!(holder(&path).unwrap(), None);
        let held = take(&path, "run /work/one").unwrap();
        assert_eq!(holder(&path).unwrap().as_deref(), Some("run /work/one"));
        let error = take(&path, "stop /work/two").unwrap_err();
        assert!(error.contains("run /work/one"), "{error}");
        drop(held);
        assert_eq!(holder(&path).unwrap(), None);
        let _again = take(&path, "stop /work/two").unwrap();
        assert_eq!(holder(&path).unwrap().as_deref(), Some("stop /work/two"));
    }

    #[test]
    fn a_dropped_lock_is_free_while_a_copy_of_its_descriptor_lives() {
        let scratch = Scratch::new();
        let path = scratch.0.join("lock");
        let held = take(&path, "run /work/one").unwrap();
        // As a child between its fork and its exec holds one.
        let copy = held.0.try_clone().unwrap();
        drop(held);
        assert_eq!(holder(&path).unwrap(), None);
        drop(copy);
    }
}
