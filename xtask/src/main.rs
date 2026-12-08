//! Repository tasks for Hoard. Run as `cargo xtask <command>`.

mod android;
mod check;
mod page_size;
#[cfg(test)]
mod scratch;
mod slices;
mod strings;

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
    /// Run everything CI runs: formatting, lints, tests, dependency licences, and the
    /// rule that docs/slices/ holds no files on main
    Check(check::CheckArgs),
    /// Build the Android app's debug APK and check its native libraries for 16 KB page
    /// size. Needs the Android toolchain in docs/design/tooling.md
    Android(android::AndroidArgs),
    /// Generate each platform's string files from strings/catalog.toml
    /// (docs/design/strings.md)
    Strings,
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    let result = match &cli.command {
        Task::Check(args) => check::run(args),
        Task::Android(args) => android::run(&check::workspace_root(), args),
        Task::Strings => strings::run(&check::workspace_root()),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("error: {error}");
            ExitCode::FAILURE
        }
    }
}
