//! What the Windows app needs that is not interface (docs/design/windows.md, "The parts"):
//! the library on this PC, `hoard-server.exe` run as a child and watched.
//!
//! Empty on every other system.
#![cfg(windows)]

mod client;
mod library;
mod process;

pub use hoard_supervisor::{Failure, LibraryState};
pub use library::{BundledLibrary, LibraryListener};

#[cfg(test)]
mod tests;
