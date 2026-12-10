//! How the per-device JSON files are read and written: `libraries.json` and `kept.json`
//! (docs/design/core.md, "Platform seams").

use std::fs;
use std::io::{self, Write};
use std::path::Path;

use serde::Serialize;
use serde::de::DeserializeOwned;

/// What `name` in `dir` holds, when it parses and `accept` takes it. A missing file is
/// `None`; one that does not parse, or `accept` refuses, is moved aside to
/// `<name>.damaged` and is `None` too.
pub(crate) fn load<T: DeserializeOwned>(
    dir: &Path,
    name: &str,
    accept: impl Fn(&T) -> bool,
) -> io::Result<Option<T>> {
    fs::create_dir_all(dir)?;
    let path = dir.join(name);
    let bytes = match fs::read(&path) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error),
    };
    match serde_json::from_slice::<T>(&bytes) {
        Ok(value) if accept(&value) => Ok(Some(value)),
        _ => {
            fs::rename(&path, dir.join(format!("{name}.damaged")))?;
            Ok(None)
        }
    }
}

/// Writes `name` in `dir` whole: to a temporary file, then renamed over the old one.
pub(crate) fn save(dir: &Path, name: &str, value: &impl Serialize) -> io::Result<()> {
    fs::create_dir_all(dir)?;
    let bytes = serde_json::to_vec_pretty(value).map_err(io::Error::other)?;
    let temporary = dir.join(format!("{name}.tmp"));
    let mut file = fs::File::create(&temporary)?;
    file.write_all(&bytes)?;
    file.sync_all()?;
    drop(file);
    fs::rename(&temporary, dir.join(name))
}
