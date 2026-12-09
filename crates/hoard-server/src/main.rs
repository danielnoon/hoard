//! The `hoard-server` command line. The server itself is the `hoard_server` library.

use std::io::IsTerminal;
use std::path::PathBuf;
use std::process::ExitCode;

use clap::{Parser, Subcommand};
use hoard_server::{ServeOptions, Server};
use tokio::signal::unix::{SignalKind, signal};

#[derive(Parser)]
#[command(name = "hoard-server", version, about = "The Hoard server")]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Serve a library over its local socket until stopped with SIGTERM or SIGINT
    Serve {
        /// The library directory. Created, readable only by this user, if missing
        #[arg(long, value_name = "DIR")]
        library: PathBuf,
        /// Where to put the local socket instead of `server.sock` in the library
        /// directory
        #[arg(long, value_name = "PATH")]
        socket: Option<PathBuf>,
    },
    /// Print the API's OpenAPI document; crates/hoard-api/openapi.json is this output
    Openapi,
}

fn main() -> ExitCode {
    match Cli::parse().command {
        Command::Serve { library, socket } => serve(ServeOptions { library, socket }),
        Command::Openapi => {
            let document = hoard_server::api::openapi()
                .to_pretty_json()
                .expect("the OpenAPI document serializes");
            println!("{document}");
            ExitCode::SUCCESS
        }
    }
}

fn serve(options: ServeOptions) -> ExitCode {
    // The log goes to standard error, which the app that supervises the server keeps.
    tracing_subscriber::fmt()
        .with_writer(std::io::stderr)
        .with_ansi(std::io::stderr().is_terminal())
        .with_target(false)
        .init();
    let runtime = match tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
    {
        Ok(runtime) => runtime,
        Err(error) => {
            tracing::error!("could not start the async runtime: {error}");
            return ExitCode::FAILURE;
        }
    };
    runtime.block_on(async {
        // Signal handlers go in before the socket exists: whoever sees the socket may
        // send SIGTERM at once, and it must stop the server cleanly.
        let (mut terminate, mut interrupt) = match (
            signal(SignalKind::terminate()),
            signal(SignalKind::interrupt()),
        ) {
            (Ok(terminate), Ok(interrupt)) => (terminate, interrupt),
            (Err(error), _) | (_, Err(error)) => {
                tracing::error!("could not handle signals: {error}");
                return ExitCode::FAILURE;
            }
        };
        let server = match Server::open(&options).await {
            Ok(server) => server,
            Err(error) => {
                tracing::error!("{error}");
                return ExitCode::FAILURE;
            }
        };
        tracing::info!(
            library = %server.library().display(),
            library_id = %server.identity().id,
            socket = %server.socket().display(),
            version = env!("CARGO_PKG_VERSION"),
            "listening"
        );
        let shutdown = async move {
            tokio::select! {
                _ = terminate.recv() => {}
                _ = interrupt.recv() => {}
            }
            tracing::info!("stopping");
        };
        match server.run(shutdown).await {
            Ok(()) => {
                tracing::info!("stopped");
                ExitCode::SUCCESS
            }
            Err(error) => {
                tracing::error!("the server failed: {error}");
                ExitCode::FAILURE
            }
        }
    })
}
