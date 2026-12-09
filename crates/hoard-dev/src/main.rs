//! `hoard-dev`, the developer command-line client: each command is one call of the
//! core's API client, printed as JSON. Never shipped.

mod store;

use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::Arc;

use clap::{Parser, Subcommand, ValueEnum};
use hoard_api::{
    DeviceChange, GridQuery, InviteRequest, ItemId, ItemStateChange, Order, Role, ServerEvent,
    UserChange,
};
use hoard_core::api::{ApiClient, ClientError, GridPlace};
use hoard_core::events::{Connection, EventStream, Update};
use hoard_core::http::{HttpClient, ReqwestHttpClient};
use hoard_core::pairing;
use hoard_core::runtime::Core;
use serde::Serialize;
use serde_json::{Value, json};

use store::FileSecretStore;

#[derive(Parser)]
#[command(
    name = "hoard-dev",
    about = "Drives a Hoard server's API from the command line"
)]
struct Cli {
    /// Call the bundled server over its local socket, as the owner.
    #[arg(long, global = true, conflicts_with = "server")]
    socket: Option<PathBuf>,
    /// Call the server at this base URL as a paired device, with its stored token.
    #[arg(long, global = true)]
    server: Option<String>,
    /// Where tokens are kept [default: $XDG_CONFIG_HOME/hoard-dev/tokens.json].
    #[arg(long, global = true)]
    store: Option<PathBuf>,
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// The server's info.
    Info,
    /// What a pairing link would do, using nothing up.
    Look {
        link: String,
    },
    /// Pairs this machine from a link, keeping the token in the store.
    Pair {
        link: String,
        #[arg(long)]
        name: String,
    },
    Me,
    DeviceChange {
        #[arg(long)]
        name: Option<String>,
        #[arg(long)]
        shows_sensitive: Option<bool>,
    },
    Devices,
    RevokeDevice {
        id: i64,
    },
    Users,
    UserChange {
        id: i64,
        #[arg(long)]
        name: Option<String>,
        #[arg(long)]
        role: Option<RoleArg>,
        #[arg(long)]
        sensitive_granted: Option<bool>,
    },
    UserRemove {
        id: i64,
    },
    UserDevices {
        id: i64,
    },
    UserRevokeDevice {
        user: i64,
        device: i64,
    },
    /// Shows whether the network listener is open, or turns it on or off.
    Sharing {
        switch: Option<Switch>,
    },
    Invite {
        name: String,
        role: RoleArg,
    },
    DeviceCode,
    CodeState {
        id: i64,
    },
    WithdrawCode {
        id: i64,
    },
    Items {
        place: PlaceArg,
        #[arg(long, default_value_t = 0)]
        offset: u32,
        #[arg(long, default_value_t = 100)]
        limit: u32,
        #[arg(long)]
        order: Option<OrderArg>,
        #[arg(long)]
        until: Option<i64>,
    },
    Item {
        id: ItemId,
    },
    /// Prints the library's events and the connection's state, one JSON line each, until
    /// interrupted; exits 1 if the server ends the stream.
    Events,
    ItemChange {
        id: ItemId,
        #[arg(long)]
        inbox: Option<bool>,
        #[arg(long)]
        sensitive: Option<bool>,
        #[arg(long)]
        trashed: Option<bool>,
    },
}

#[derive(Clone, Copy, ValueEnum)]
enum Switch {
    On,
    Off,
}

#[derive(Clone, Copy, ValueEnum)]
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

#[derive(Clone, Copy, ValueEnum)]
enum PlaceArg {
    All,
    Inbox,
    Trash,
}

impl From<PlaceArg> for GridPlace {
    fn from(place: PlaceArg) -> GridPlace {
        match place {
            PlaceArg::All => GridPlace::All,
            PlaceArg::Inbox => GridPlace::Inbox,
            PlaceArg::Trash => GridPlace::Trash,
        }
    }
}

#[derive(Clone, Copy, ValueEnum)]
enum OrderArg {
    AddedNewest,
    AddedOldest,
    TrashedNewest,
    TrashedOldest,
}

impl From<OrderArg> for Order {
    fn from(order: OrderArg) -> Order {
        match order {
            OrderArg::AddedNewest => Order::AddedNewest,
            OrderArg::AddedOldest => Order::AddedOldest,
            OrderArg::TrashedNewest => Order::TrashedNewest,
            OrderArg::TrashedOldest => Order::TrashedOldest,
        }
    }
}

/// Everything a command needs, owned so that it can move into the core's runtime.
struct Context {
    socket: Option<PathBuf>,
    server: Option<String>,
    secrets: Arc<FileSecretStore>,
}

impl Context {
    /// The client the global options name.
    fn client(&self) -> Result<ApiClient, Failure> {
        match (&self.socket, &self.server) {
            (Some(socket), _) => Ok(ApiClient::local(Arc::new(ReqwestHttpClient::unix_socket(
                socket,
            )))),
            (None, Some(server)) => Ok(ApiClient::paired(
                Arc::new(ReqwestHttpClient::new()),
                server.clone(),
                self.secrets.as_ref(),
            )?),
            (None, None) => Err(Failure::Usage(
                "this command needs --socket <path> or --server <base URL>".into(),
            )),
        }
    }
}

enum Failure {
    Usage(String),
    Client(ClientError),
}

impl From<ClientError> for Failure {
    fn from(error: ClientError) -> Failure {
        Failure::Client(error)
    }
}

fn value(result: &impl Serialize) -> Result<Value, Failure> {
    Ok(serde_json::to_value(result).expect("hoard-api types serialize"))
}

async fn run(command: Command, context: Context) -> Result<Value, Failure> {
    let http: Arc<dyn HttpClient> = Arc::new(ReqwestHttpClient::new());
    match command {
        Command::Look { link } => {
            let look = pairing::look(http, &pairing::parse(&link)?).await?;
            Ok(json!({"server": look.server, "code": look.code}))
        }
        Command::Pair { link, name } => {
            let link = pairing::parse(&link)?;
            let paired = pairing::pair(http, context.secrets.as_ref(), &link, name).await?;
            // Never the token.
            Ok(json!({
                "user": paired.user,
                "device": paired.device,
                "library_name": paired.library_name,
            }))
        }
        command => call(command, &context.client()?).await,
    }
}

async fn call(command: Command, client: &ApiClient) -> Result<Value, Failure> {
    match command {
        Command::Info => value(&client.server_info().await?),
        Command::Me => value(&client.me().await?),
        Command::DeviceChange {
            name,
            shows_sensitive,
        } => value(
            &client
                .change_this_device(DeviceChange {
                    name,
                    shows_sensitive,
                })
                .await?,
        ),
        Command::Devices => value(&client.my_devices().await?),
        Command::RevokeDevice { id } => done(client.revoke_my_device(id).await),
        Command::Users => value(&client.users().await?),
        Command::UserChange {
            id,
            name,
            role,
            sensitive_granted,
        } => value(
            &client
                .change_user(
                    id,
                    UserChange {
                        name,
                        role: role.map(Role::from),
                        sensitive_granted,
                    },
                )
                .await?,
        ),
        Command::UserRemove { id } => done(client.remove_user(id).await),
        Command::UserDevices { id } => value(&client.devices_of(id).await?),
        Command::UserRevokeDevice { user, device } => {
            done(client.revoke_device(user, device).await)
        }
        Command::Sharing { switch: None } => value(&client.sharing().await?),
        Command::Sharing {
            switch: Some(switch),
        } => value(&client.change_sharing(matches!(switch, Switch::On)).await?),
        Command::Invite { name, role } => value(
            &client
                .invite(InviteRequest {
                    name,
                    role: role.into(),
                })
                .await?,
        ),
        Command::DeviceCode => value(&client.device_code().await?),
        Command::CodeState { id } => value(&client.code_state(id).await?),
        Command::WithdrawCode { id } => done(client.withdraw_code(id).await),
        Command::Items {
            place,
            offset,
            limit,
            order,
            until,
        } => value(
            &client
                .grid(
                    place.into(),
                    GridQuery {
                        offset,
                        limit,
                        order: order.map(Order::from),
                        until,
                    },
                )
                .await?,
        ),
        Command::Item { id } => value(&client.item(id).await?),
        Command::ItemChange {
            id,
            inbox,
            sensitive,
            trashed,
        } => done(
            client
                .change_item(
                    id,
                    ItemStateChange {
                        inbox,
                        sensitive,
                        trashed,
                    },
                )
                .await,
        ),
        Command::Look { .. } | Command::Pair { .. } | Command::Events => {
            unreachable!("handled before `call`")
        }
    }
}

/// One update as the JSON line `events` prints.
fn update_line(update: &Update) -> Value {
    match update {
        Update::Event(ServerEvent::Unknown) => json!({"type": "unknown"}),
        Update::Event(event) => value(event).unwrap_or_else(|_| json!({"type": "unknown"})),
        Update::Connection(Connection::Connecting) => json!({"connection": "connecting"}),
        Update::Connection(Connection::Connected) => json!({"connection": "connected"}),
        Update::Connection(Connection::Retrying {
            error,
            next_attempt_in,
        }) => json!({
            "connection": "retrying",
            "error": error.to_string(),
            "next_attempt_in_ms": next_attempt_in.as_millis() as u64,
        }),
        Update::Connection(Connection::Ended { error }) => {
            json!({"connection": "ended", "error": error.to_string()})
        }
    }
}

/// Prints the stream's updates until it ends, which is a failure.
fn events(core: &Core, client: ApiClient) -> Result<Value, String> {
    let stream = EventStream::start(core, client);
    let mut updates = stream.subscribe();
    let ended = core
        .block_on(async move {
            while let Some(update) = updates.next().await {
                println!("{}", update_line(&update));
                if let Update::Connection(Connection::Ended { error }) = update {
                    return Some(error);
                }
            }
            None
        })
        .map_err(|e| ClientError::from(e).to_string())?;
    drop(stream);
    match ended {
        Some(error) => Err(format!("the event stream ended: {error}")),
        None => Err("the event stream ended".to_owned()),
    }
}

/// A call with no body to print.
fn done(result: Result<(), ClientError>) -> Result<Value, Failure> {
    result?;
    Ok(json!({"done": true}))
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    match execute(cli) {
        Ok(output) => {
            println!(
                "{}",
                serde_json::to_string_pretty(&output).expect("a value prints")
            );
            ExitCode::SUCCESS
        }
        Err(message) => {
            eprintln!("hoard-dev: {message}");
            ExitCode::FAILURE
        }
    }
}

fn execute(cli: Cli) -> Result<Value, String> {
    let store = cli
        .store
        .or_else(FileSecretStore::default_path)
        .ok_or("no --store, and neither XDG_CONFIG_HOME nor HOME is set")?;
    let context = Context {
        socket: cli.socket,
        server: cli.server,
        secrets: Arc::new(FileSecretStore::new(store)),
    };
    let core = Core::new().map_err(|e| format!("cannot start the runtime: {e}"))?;
    if matches!(cli.command, Command::Events) {
        let client = context.client().map_err(|failure| match failure {
            Failure::Usage(message) => message,
            Failure::Client(error) => error.to_string(),
        })?;
        return events(&core, client);
    }
    let result = core
        .block_on(run(cli.command, context))
        .map_err(|e| ClientError::from(e).to_string())?;
    result.map_err(|failure| match failure {
        Failure::Usage(message) => message,
        Failure::Client(error) => error.to_string(),
    })
}

#[cfg(test)]
mod tests {
    use clap::CommandFactory;

    use super::*;

    #[test]
    fn the_command_line_is_well_formed() {
        Cli::command().debug_assert();
    }

    #[test]
    fn global_options_may_follow_the_command() {
        let cli = Cli::try_parse_from(["hoard-dev", "me", "--server", "http://x:1"]).unwrap();
        assert_eq!(cli.server.as_deref(), Some("http://x:1"));
        assert!(
            Cli::try_parse_from(["hoard-dev", "me", "--socket", "s", "--server", "u"]).is_err()
        );
    }
}
