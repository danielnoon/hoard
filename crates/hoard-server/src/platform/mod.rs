//! What the server asks of the operating system beyond the standard library, one function
//! for each need and the same ones on every system (docs/design/server.md, "On Windows").

#[cfg(unix)]
mod unix;
#[cfg(unix)]
pub(crate) use unix::*;

#[cfg(windows)]
mod windows;
#[cfg(windows)]
pub(crate) use windows::*;
