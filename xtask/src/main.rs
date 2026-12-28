//! Repository tasks for Hoard. Run as `cargo xtask <command>`.

mod android;
mod android_sdk;
mod check;
mod flatpak;
mod gnome_dev;
mod licences;
mod openapi;
mod page_size;
#[cfg(test)]
mod scratch;
mod slices;
mod strings;
mod windows_vm;

use std::path::PathBuf;
use std::process::ExitCode;

use clap::{Parser, Subcommand};

#[derive(Parser)]
#[command(
    name = "xtask",
    bin_name = "cargo xtask",
    about = "Repository tasks for Hoard"
)]
struct Cli {
    #[command(subcommand)]
    command: Task,
}

#[derive(Subcommand)]
enum Task {
    /// Run everything CI runs, stopping at the first failure. The steps, in order:
    /// strings, licences, openapi, flatpak, fmt, clippy, test, deny, android, slices, each described under
    /// `--skip` in `--help`. docs/design/tooling.md says how CI runs them
    Check(check::CheckArgs),
    /// Build the Android app's debug and release APKs, check their native libraries for
    /// 16 KB page size, and run the core's HTTP contract suite against the app's OkHttp
    /// client on the host's JVM. Needs the Android toolchain in docs/design/tooling.md
    Android(android::AndroidArgs),
    /// Print the Android SDK packages the build pins, read from
    /// android/app/build.gradle.kts, one per line as `sdkmanager --install` takes them
    /// (docs/design/tooling.md)
    AndroidSdk,
    /// Generate each platform's string files from strings/catalog.toml
    /// (docs/design/strings.md)
    Strings,
    /// Write crates/hoard-api/openapi.json from the server's code
    /// (docs/design/server.md)
    Openapi,
    /// Builds the GNOME app's development copy and the server, restarts the copy and
    /// leaves it running (docs/design/gnome.md, Development copy)
    GnomeDev {
        /// Remove the copy's `hoard-devel` folders first: a fresh library
        #[arg(long)]
        fresh: bool,
    },
    /// Write the AboutLibraries entries for the Rust crates the core ships, from
    /// `cargo metadata`, into android/app/aboutlibraries/ (docs/design/tooling.md)
    Licences,
    /// Write the Flatpak's crate sources from Cargo.lock, by default to
    /// flatpak/cargo-sources.json, which is not committed. Run before a local Flatpak
    /// build; CI runs it. Refuses a package that is not from crates.io
    /// (docs/design/tooling.md)
    FlatpakSources {
        /// Write here instead
        #[arg(long, value_name = "PATH")]
        output: Option<PathBuf>,
    },
    /// Rewrite flatpak/rust-toolchain.json for the channel in rust-toolchain.toml, with
    /// the checksums from static.rust-lang.org. Needs curl and network
    /// (docs/design/tooling.md)
    FlatpakToolchain,
    /// Build and test this worktree's code in the owner's Windows virtual machine
    /// (docs/design/tooling.md, The Windows virtual machine)
    WindowsVm {
        #[command(subcommand)]
        task: windows_vm::VmTask,
    },
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    let result = match &cli.command {
        Task::Check(args) => check::run(args),
        Task::Android(args) => android::run(&check::workspace_root(), args),
        Task::AndroidSdk => android_sdk::run(&check::workspace_root()),
        Task::Strings => strings::run(&check::workspace_root()),
        Task::Openapi => openapi::run(&check::workspace_root()),
        Task::GnomeDev { fresh } => gnome_dev::run(&check::workspace_root(), *fresh),
        Task::Licences => licences::run(&check::workspace_root()),
        Task::FlatpakSources { output } => {
            flatpak::write_sources(&check::workspace_root(), output.as_deref())
        }
        Task::FlatpakToolchain => flatpak::write_toolchain(&check::workspace_root()),
        Task::WindowsVm { task } => windows_vm::run(&check::workspace_root(), task),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("error: {error}");
            ExitCode::FAILURE
        }
    }
}
