//! The `hoard-server` command line. The server itself is the `hoard_server` library.

use std::future::Future;
use std::io::{self, IsTerminal};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use clap::{Parser, Subcommand};
use hoard_api::Role;
use hoard_server::local_endpoint;
use hoard_server::network::DEFAULT_PORT;
use hoard_server::{ServeOptions, Server};
use tokio::sync::oneshot;

#[derive(Parser)]
#[command(name = "hoard-server", version = hoard_api::VERSION, about = "The Hoard server")]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Serve a library over its local socket and the network until stopped with SIGTERM
    /// or SIGINT, or on Windows with Ctrl-C or Ctrl-Break
    Serve {
        /// The library directory. Created, readable only by this user, if missing
        #[arg(long, value_name = "DIR")]
        library: PathBuf,
        /// Where to put the local socket instead of `server.sock` in the library
        /// directory. On Windows, the name of the pipe to use, `\\.\pipe\...`
        #[arg(long, value_name = "PATH")]
        socket: Option<PathBuf>,
        /// Start with the network listener closed, serving the local socket only. An
        /// admin can open it through the API
        #[arg(long)]
        local_only: bool,
        /// Stop cleanly when standard input closes, as well as when told to by a signal
        #[arg(long)]
        stop_when_stdin_closes: bool,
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
            stop_when_stdin_closes,
            port,
            advertise_address,
        } => serve(
            ServeOptions {
                library,
                socket,
                local_only,
                port,
                fixed_addresses: (!advertise_address.is_empty()).then_some(advertise_address),
            },
            stop_when_stdin_closes,
        ),
        Command::Invite {
            library,
            socket,
            name,
            role,
        } => invite(&library, socket, &name, role.into()),
        Command::Openapi => {
            let document = hoard_server::api::openapi()
                .to_pretty_json()
                .expect("the OpenAPI document serializes");
            println!("{document}");
            ExitCode::SUCCESS
        }
    }
}

fn invite(library: &Path, socket: Option<PathBuf>, name: &str, role: Role) -> ExitCode {
    let not_running = || {
        eprintln!("No server is running on {}", library.display());
        ExitCode::FAILURE
    };
    let socket = match socket.map_or_else(|| local_endpoint::default_path(library), Ok) {
        Ok(socket) => socket,
        // No library there, so no server on it.
        Err(error) if error.kind() == io::ErrorKind::NotFound => return not_running(),
        Err(error) => {
            eprintln!(
                "could not find the server of {}: {error}",
                library.display()
            );
            return ExitCode::FAILURE;
        }
    };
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
    match runtime.block_on(hoard_server::invite::make(&socket, name, role)) {
        Ok(made) => {
            let left = hoard_server::invite::lasts(made.expires_at - hoard_server::accounts::now());
            println!("{}", made.link);
            eprintln!("Open this link in Hoard on the new device. It works once, for {left}.");
            ExitCode::SUCCESS
        }
        Err(hoard_server::invite::InviteError::NotRunning) => not_running(),
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}

/// Completes when a signal tells the server to stop: SIGTERM or SIGINT. The handlers are in
/// place once this returns.
#[cfg(unix)]
fn stop_signals() -> io::Result<impl Future<Output = ()> + Send + 'static> {
    use tokio::signal::unix::{SignalKind, signal};
    let mut terminate = signal(SignalKind::terminate())?;
    let mut interrupt = signal(SignalKind::interrupt())?;
    Ok(async move {
        tokio::select! {
            _ = terminate.recv() => {}
            _ = interrupt.recv() => {}
        }
    })
}

/// Completes when the console tells the server to stop: Ctrl-C or Ctrl-Break. The handlers
/// are in place once this returns.
#[cfg(windows)]
fn stop_signals() -> io::Result<impl Future<Output = ()> + Send + 'static> {
    use tokio::signal::windows::{ctrl_break, ctrl_c};
    let mut ctrl_c = ctrl_c()?;
    let mut ctrl_break = ctrl_break()?;
    Ok(async move {
        tokio::select! {
            _ = ctrl_c.recv() => {}
            _ = ctrl_break.recv() => {}
        }
    })
}

/// Completes when standard input closes; what comes on it before is discarded. Read on a
/// thread of its own and not with `tokio::io::stdin`, whose read cannot be cancelled and
/// would hold the runtime open once something else had stopped the server.
fn stdin_closes() -> io::Result<impl Future<Output = ()> + Send + 'static> {
    let (closed, closes) = oneshot::channel::<()>();
    std::thread::Builder::new()
        .name("stdin".to_owned())
        .spawn(move || {
            // An input that cannot be read counts as closed.
            let _ = io::copy(&mut io::stdin().lock(), &mut io::sink());
            let _ = closed.send(());
        })?;
    Ok(async {
        let _ = closes.await;
    })
}

fn serve(options: ServeOptions, stop_when_stdin_closes: bool) -> ExitCode {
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
        // tell the server to stop at once, and it must do so cleanly.
        let signals = match stop_signals() {
            Ok(signals) => signals,
            Err(error) => {
                tracing::error!("could not handle signals: {error}");
                return ExitCode::FAILURE;
            }
        };
        let stdin_closes = match stop_when_stdin_closes.then(stdin_closes).transpose() {
            Ok(closes) => closes,
            Err(error) => {
                tracing::error!("could not watch standard input: {error}");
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
                () = signals => {}
                () = async {
                    match stdin_closes {
                        Some(closes) => closes.await,
                        None => std::future::pending().await,
                    }
                } => {}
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
