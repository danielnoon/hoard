//! The `hoard-server` command line. The server itself is the `hoard_server` library.

use std::io::IsTerminal;
use std::path::PathBuf;
use std::process::ExitCode;

use clap::{Parser, Subcommand};
use hoard_api::Role;
use hoard_server::library::SOCKET_FILE;
use hoard_server::network::DEFAULT_PORT;
use hoard_server::{ServeOptions, Server};
use tokio::signal::unix::{SignalKind, signal};

#[derive(Parser)]
#[command(name = "hoard-server", version = hoard_api::VERSION, about = "The Hoard server")]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Serve a library over its local socket and the network until stopped with SIGTERM
    /// or SIGINT
    Serve {
        /// The library directory. Created, readable only by this user, if missing
        #[arg(long, value_name = "DIR")]
        library: PathBuf,
        /// Where to put the local socket instead of `server.sock` in the library
        /// directory
        #[arg(long, value_name = "PATH")]
        socket: Option<PathBuf>,
        /// Start with the network listener closed, serving the local socket only. An
        /// admin can open it through the API
        #[arg(long)]
        local_only: bool,
        /// The network listener's port, on every IPv4 interface
        #[arg(long, value_name = "PORT", default_value_t = DEFAULT_PORT)]
        port: u16,
        /// Base URLs to report in place of probing the host's routes; hidden, for tests
        #[arg(long = "advertise-address", hide = true, value_name = "URL")]
        advertise_address: Vec<String>,
    },
    /// Make an invite for a new user on a running server and print its link. The first
    /// admin of a library is made this way
    Invite {
        /// The library directory the server is serving
        #[arg(long, value_name = "DIR")]
        library: PathBuf,
        /// The server's local socket, if it is not `server.sock` in the library directory
        #[arg(long, value_name = "PATH")]
        socket: Option<PathBuf>,
        /// The new user's name
        #[arg(long)]
        name: String,
        /// The new user's role
        #[arg(long, value_enum)]
        role: RoleArg,
    },
    /// Print the API's OpenAPI document; crates/hoard-api/openapi.json is this output
    Openapi,
}

#[derive(Clone, Copy, clap::ValueEnum)]
enum RoleArg {
    Viewer,
    Editor,
    Admin,
}

impl From<RoleArg> for Role {
    fn from(role: RoleArg) -> Role {
        match role {
            RoleArg::Viewer => Role::Viewer,
            RoleArg::Editor => Role::Editor,
            RoleArg::Admin => Role::Admin,
        }
    }
}

fn main() -> ExitCode {
    match Cli::parse().command {
        Command::Serve {
            library,
            socket,
            local_only,
            port,
            advertise_address,
        } => serve(ServeOptions {
            library,
            socket,
            local_only,
            port,
            fixed_addresses: (!advertise_address.is_empty()).then_some(advertise_address),
        }),
        Command::Invite {
            library,
            socket,
            name,
            role,
        } => invite(
            &library,
            &socket.unwrap_or_else(|| library.join(SOCKET_FILE)),
            &name,
            role.into(),
        ),
        Command::Openapi => {
            let document = hoard_server::api::openapi()
                .to_pretty_json()
                .expect("the OpenAPI document serializes");
            println!("{document}");
            ExitCode::SUCCESS
        }
    }
}

fn invite(library: &std::path::Path, socket: &std::path::Path, name: &str, role: Role) -> ExitCode {
    let runtime = match tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    {
        Ok(runtime) => runtime,
        Err(error) => {
            eprintln!("could not start the async runtime: {error}");
            return ExitCode::FAILURE;
        }
    };
    match runtime.block_on(hoard_server::invite::make(socket, name, role)) {
        Ok(made) => {
            let left = hoard_server::invite::lasts(made.expires_at - hoard_server::accounts::now());
            println!("{}", made.link);
            eprintln!("Open this link in Hoard on the new device. It works once, for {left}.");
            ExitCode::SUCCESS
        }
        Err(hoard_server::invite::InviteError::NotRunning) => {
            eprintln!("No server is running on {}", library.display());
            ExitCode::FAILURE
        }
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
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
                // The app that supervises the server words the reason from the status.
                return match error.failure() {
                    Some(failure) => ExitCode::from(failure.code()),
                    None => ExitCode::FAILURE,
                };
            }
        };
        let sharing = server.sharing();
        let network = match (sharing.on, sharing.addresses.is_empty()) {
            (false, _) => "off".to_owned(),
            // Open, with no route to report an address for.
            (true, true) => "on".to_owned(),
            (true, false) => sharing.addresses.join(" "),
        };
        tracing::info!(
            library = %server.library().display(),
            library_id = %server.identity().id,
            socket = %server.socket().display(),
            network = %network,
            version = hoard_api::VERSION,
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
