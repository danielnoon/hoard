//! `hoard-dev`, the developer command-line client: each command is one call of the
//! core's API client, printed as JSON. Never shipped.

mod store;

use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::Arc;

use clap::{Parser, Subcommand, ValueEnum};
use hoard_api::{
    CollectionChange, CollectionId, CollectionItemsChange, CollectionItemsQuery, CollectionsQuery,
    CommitRequest, DeviceChange, FieldChange, FieldId, GridQuery, InviteRequest, ItemFieldsChange,
    ItemId, ItemStateChange, ItemTagsChange, NewCollection, NewField, NewTag, Role, SearchQuery,
    SearchScope, ServerEvent, SmartQuery, Sort, TagChange, TagChoice, TagId, TagSuggestionsQuery,
    TagsQuery, UserChange,
};
use hoard_core::api::{ApiClient, ClientError, GridPlace};
use hoard_core::events::{Connection, EventStream, Update};
use hoard_core::http::{HttpClient, ReqwestHttpClient};
use hoard_core::pairing;
use hoard_core::runtime::Core;
use hoard_core::uploads::{FileSource, UploadError, UploadId, UploadMetadata, Uploader};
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
        /// <key>:asc or <key>:desc, random:<seed>, collection or trashed:asc|desc.
        #[arg(long)]
        sort: Option<Sort>,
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
    /// A range of the top-level tags, or of one tag's children.
    Tags {
        #[arg(long)]
        parent: Option<i64>,
        #[arg(long, default_value_t = 0)]
        offset: u32,
        #[arg(long, default_value_t = 100)]
        limit: u32,
        #[arg(long)]
        until: Option<i64>,
    },
    /// The tags that complete TEXT: by name or alias, or a word in one.
    TagSuggestions {
        text: String,
        #[arg(long, default_value_t = 8)]
        limit: u32,
    },
    TagMake {
        name: String,
        #[arg(long)]
        parent: Option<i64>,
    },
    Tag {
        id: i64,
    },
    /// Changes a tag; BODY is a `TagChange` as JSON, for example
    /// '{"name":"Cats","parent":null,"add_aliases":["Felines"]}'.
    TagChange {
        id: i64,
        body: String,
    },
    TagDelete {
        id: i64,
    },
    /// A range of the items carrying a tag itself.
    TagItems {
        id: i64,
        #[arg(long, default_value_t = 0)]
        offset: u32,
        #[arg(long, default_value_t = 100)]
        limit: u32,
        /// <key>:asc or <key>:desc, random:<seed>, collection or trashed:asc|desc.
        #[arg(long)]
        sort: Option<Sort>,
        #[arg(long)]
        until: Option<i64>,
    },
    /// Adds tags to an item, each by ID or by name, and removes tags by ID; prints the
    /// item's tags after.
    ItemTags {
        id: ItemId,
        #[arg(long)]
        add: Vec<String>,
        #[arg(long)]
        remove: Vec<i64>,
    },
    /// Commits finished uploads into one item, or onto the item that holds the file
    /// already; prints the outcome. Tags are each an ID or a name.
    Commit {
        #[arg(required = true)]
        uploads: Vec<String>,
        #[arg(long = "tag")]
        tags: Vec<String>,
        #[arg(long = "collection")]
        collections: Vec<i64>,
        /// The IANA name of this machine's time zone, in which the server reads a photo's
        /// zoneless date.
        #[arg(long)]
        time_zone: Option<String>,
    },
    /// The tus version and extensions the server speaks.
    UploadOptions,
    /// Uploads a file, or sends the rest of one with --resume; prints the upload's ID.
    Upload {
        file: PathBuf,
        /// Send the rest of this upload instead of making one.
        #[arg(long)]
        resume: Option<String>,
    },
    /// What the server holds of an upload.
    UploadState {
        id: String,
    },
    /// Deletes an upload and what it holds.
    UploadCancel {
        id: String,
    },
    /// Uploads each file and commits it as an item of its own, with the options; prints
    /// each outcome. The first failure stops it.
    Add {
        #[arg(required = true)]
        files: Vec<PathBuf>,
        #[arg(long = "tag")]
        tags: Vec<String>,
        #[arg(long = "collection")]
        collections: Vec<i64>,
        #[arg(long)]
        time_zone: Option<String>,
    },
    /// A range of the top-level collections, or of one collection's children.
    Collections {
        #[arg(long)]
        parent: Option<i64>,
        #[arg(long, default_value_t = 0)]
        offset: u32,
        #[arg(long, default_value_t = 100)]
        limit: u32,
        #[arg(long)]
        until: Option<i64>,
    },
    /// Makes a regular collection, or a smart one when --query is given.
    CollectionMake {
        name: String,
        #[arg(long)]
        parent: Option<i64>,
        #[arg(long)]
        query: Option<String>,
        #[arg(long, requires = "query")]
        sort: Option<String>,
    },
    Collection {
        id: i64,
    },
    /// Changes a collection; BODY is a `CollectionChange` as JSON, for example
    /// '{"name":"Trips","parent":null,"before":7}'.
    CollectionChange {
        id: i64,
        body: String,
    },
    CollectionDelete {
        id: i64,
    },
    /// A range of a collection's items.
    CollectionItems {
        id: i64,
        #[arg(long, default_value_t = 0)]
        offset: u32,
        #[arg(long, default_value_t = 100)]
        limit: u32,
        /// <key>:asc or <key>:desc, random:<seed>, collection or trashed:asc|desc.
        #[arg(long)]
        sort: Option<Sort>,
        #[arg(long)]
        until: Option<i64>,
        /// Minutes east of UTC, in which a smart collection's dates are read.
        #[arg(long, default_value_t = 0, allow_hyphen_values = true)]
        utc_offset: i32,
    },
    /// Changes a collection's items; BODY is a `CollectionItemsChange` as JSON, for
    /// example '{"add":["<item id>"],"move":{"items":["<item id>"],"before":null}}'.
    CollectionItemsChange {
        id: i64,
        body: String,
    },
    Fields,
    /// Defines a custom field; its type is text, number, date, url, choice or yes-no.
    FieldDefine {
        key: String,
        name: String,
        r#type: FieldTypeArg,
        /// A choice of a single-choice field, once for each.
        #[arg(long)]
        choice: Vec<String>,
    },
    /// Changes a field; BODY is a `FieldChange` as JSON, for example
    /// '{"name":"Mood","add_choices":["Calm"]}'.
    FieldChange {
        id: i64,
        body: String,
    },
    FieldDelete {
        id: i64,
    },
    /// Sets and clears an item's field values; BODY is an `ItemFieldsChange` as JSON, for
    /// example '{"set":[{"key":"rating","value":4}],"clear":["artist"]}'.
    ItemFields {
        id: ItemId,
        body: String,
    },
    /// A range of the items a query matches; an empty query matches every item in the
    /// scope. A query with mistakes fails, and the mistakes are printed.
    Search {
        #[arg(default_value = "", allow_hyphen_values = true)]
        query: String,
        /// all, inbox, tag:{id} or collection:{id}.
        #[arg(long, default_value = "all")]
        scope: SearchScope,
        /// Minutes east of UTC, in which the query's dates are read.
        #[arg(long, default_value_t = 0, allow_hyphen_values = true)]
        utc_offset: i32,
        /// <key>:asc or <key>:desc, random:<seed>, collection or trashed:asc|desc.
        #[arg(long)]
        sort: Option<Sort>,
        #[arg(long, default_value_t = 0)]
        offset: u32,
        #[arg(long, default_value_t = 100)]
        limit: u32,
        #[arg(long)]
        until: Option<i64>,
    },
}

#[derive(Clone, Copy, ValueEnum)]
enum FieldTypeArg {
    Text,
    Number,
    Date,
    Url,
    Choice,
    YesNo,
}

impl From<FieldTypeArg> for hoard_api::FieldType {
    fn from(kind: FieldTypeArg) -> hoard_api::FieldType {
        match kind {
            FieldTypeArg::Text => hoard_api::FieldType::Text,
            FieldTypeArg::Number => hoard_api::FieldType::Number,
            FieldTypeArg::Date => hoard_api::FieldType::Date,
            FieldTypeArg::Url => hoard_api::FieldType::Url,
            FieldTypeArg::Choice => hoard_api::FieldType::Choice,
            FieldTypeArg::YesNo => hoard_api::FieldType::YesNo,
        }
    }
}

/// A JSON body argument as the `hoard-api` type it names.
fn json_arg<T: serde::de::DeserializeOwned>(body: &str) -> Result<T, Failure> {
    serde_json::from_str(body).map_err(|error| Failure::Usage(format!("BODY: {error}")))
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
    Upload(UploadError),
}

impl From<UploadError> for Failure {
    fn from(error: UploadError) -> Failure {
        Failure::Upload(error)
    }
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
            sort,
            until,
        } => value(
            &client
                .grid(
                    place.into(),
                    GridQuery {
                        offset,
                        limit,
                        sort: sort.map(|sort| sort.to_string()),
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
        Command::Tags {
            parent,
            offset,
            limit,
            until,
        } => value(
            &client
                .tags(TagsQuery {
                    parent: parent.map(TagId),
                    offset,
                    limit,
                    until,
                })
                .await?,
        ),
        Command::TagSuggestions { text, limit } => value(
            &client
                .tag_suggestions(TagSuggestionsQuery { text, limit })
                .await?,
        ),
        Command::TagMake { name, parent } => value(
            &client
                .make_tag(NewTag {
                    name,
                    parent: parent.map(TagId),
                })
                .await?,
        ),
        Command::Tag { id } => value(&client.tag(TagId(id)).await?),
        Command::TagChange { id, body } => {
            let change: TagChange = json_arg(&body)?;
            value(&client.change_tag(TagId(id), change).await?)
        }
        Command::TagDelete { id } => done(client.delete_tag(TagId(id)).await),
        Command::TagItems {
            id,
            offset,
            limit,
            sort,
            until,
        } => value(
            &client
                .tag_items(
                    TagId(id),
                    GridQuery {
                        offset,
                        limit,
                        sort: sort.map(|sort| sort.to_string()),
                        until,
                    },
                )
                .await?,
        ),
        Command::ItemTags { id, add, remove } => {
            let add = add.into_iter().map(tag_choice).collect();
            let remove = remove.into_iter().map(TagId).collect();
            value(
                &client
                    .change_item_tags(id, ItemTagsChange { add, remove })
                    .await?,
            )
        }
        Command::Commit {
            uploads,
            tags,
            collections,
            time_zone,
        } => value(
            &client
                .commit(CommitRequest {
                    uploads,
                    tags: tags.into_iter().map(tag_choice).collect(),
                    collections: collections.into_iter().map(CollectionId).collect(),
                    time_zone,
                })
                .await?,
        ),
        Command::UploadOptions => {
            let options = client.upload_options().await?;
            Ok(json!({
                "version": options.resumable,
                "versions": options.versions,
                "extensions": options.extensions,
            }))
        }
        Command::Upload { file, resume } => {
            let id = send_file(client, &file, resume).await?;
            Ok(json!({"upload": id.to_string()}))
        }
        Command::UploadState { id } => {
            let state = client.upload_state(&upload_id(&id)?).await?;
            Ok(json!({"offset": state.offset, "length": state.length}))
        }
        Command::UploadCancel { id } => done(client.terminate_upload(&upload_id(&id)?).await),
        Command::Add {
            files,
            tags,
            collections,
            time_zone,
        } => {
            for file in files {
                let id = send_file(client, &file, None).await?;
                let answer = client
                    .commit(CommitRequest {
                        uploads: vec![id.to_string()],
                        tags: tags.iter().cloned().map(tag_choice).collect(),
                        collections: collections.iter().copied().map(CollectionId).collect(),
                        time_zone: time_zone.clone(),
                    })
                    .await?;
                // Each answer as it comes, so a later failure leaves these shown.
                print_output(&value(&answer)?);
            }
            Ok(Value::Null)
        }
        Command::Collections {
            parent,
            offset,
            limit,
            until,
        } => value(
            &client
                .collections(CollectionsQuery {
                    parent: parent.map(CollectionId),
                    offset,
                    limit,
                    until,
                })
                .await?,
        ),
        Command::CollectionMake {
            name,
            parent,
            query,
            sort,
        } => value(
            &client
                .make_collection(NewCollection {
                    name,
                    parent: parent.map(CollectionId),
                    smart: query.map(|query| SmartQuery { query, sort }),
                })
                .await?,
        ),
        Command::Collection { id } => value(&client.collection(CollectionId(id)).await?),
        Command::CollectionChange { id, body } => {
            let change: CollectionChange = json_arg(&body)?;
            value(&client.change_collection(CollectionId(id), change).await?)
        }
        Command::CollectionDelete { id } => done(client.delete_collection(CollectionId(id)).await),
        Command::CollectionItems {
            id,
            offset,
            limit,
            sort,
            until,
            utc_offset,
        } => value(
            &client
                .collection_items(
                    CollectionId(id),
                    CollectionItemsQuery {
                        offset,
                        limit,
                        sort: sort.map(|sort| sort.to_string()),
                        until,
                        utc_offset,
                    },
                )
                .await?,
        ),
        Command::CollectionItemsChange { id, body } => {
            let change: CollectionItemsChange = json_arg(&body)?;
            done(
                client
                    .change_collection_items(CollectionId(id), change)
                    .await,
            )
        }
        Command::Fields => value(&client.fields().await?),
        Command::FieldDefine {
            key,
            name,
            r#type,
            choice,
        } => value(
            &client
                .define_field(NewField {
                    key,
                    name,
                    r#type: r#type.into(),
                    choices: choice,
                })
                .await?,
        ),
        Command::FieldChange { id, body } => {
            let change: FieldChange = json_arg(&body)?;
            value(&client.change_field(FieldId(id), change).await?)
        }
        Command::FieldDelete { id } => done(client.delete_field(FieldId(id)).await),
        Command::ItemFields { id, body } => {
            let change: ItemFieldsChange = json_arg(&body)?;
            done(client.change_item_fields(id, change).await)
        }
        Command::Search {
            query,
            scope,
            utc_offset,
            sort,
            offset,
            limit,
            until,
        } => value(
            &client
                .search(SearchQuery {
                    q: query,
                    scope,
                    utc_offset,
                    sort: sort.map(|sort| sort.to_string()),
                    offset,
                    limit,
                    until,
                })
                .await?,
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

fn upload_id(text: &str) -> Result<UploadId, Failure> {
    UploadId::parse(text).ok_or_else(|| Failure::Usage(format!("{text:?} is not an upload ID")))
}

/// Makes the upload of `file` unless `resume` names one, and sends it, writing the
/// progress to stderr.
async fn send_file(
    client: &ApiClient,
    file: &std::path::Path,
    resume: Option<String>,
) -> Result<UploadId, Failure> {
    let source = FileSource::open(file)
        .map_err(|error| Failure::Usage(format!("cannot read {}: {error}", file.display())))?;
    let uploader = Uploader::new(client.clone());
    let id = match resume {
        Some(text) => upload_id(&text)?,
        None => {
            let metadata = UploadMetadata {
                filename: source.file_name(),
                filetype: None,
            };
            let id = uploader.create(&source, &metadata).await?;
            // So that `--resume` has it if the send fails.
            eprintln!("{}: upload {id}", file.display());
            id
        }
    };
    uploader
        .send(&id, &source, &|progress| {
            eprintln!(
                "{}: {} of {} bytes",
                file.display(),
                progress.sent,
                progress.length
            )
        })
        .await?;
    Ok(id)
}

/// A tag as the command line names it: a number is its ID, anything else a name or alias.
fn tag_choice(text: String) -> TagChoice {
    match text.parse::<i64>() {
        Ok(id) => TagChoice::Id(TagId(id)),
        Err(_) => TagChoice::Name(text),
    }
}

/// A call with no body to print.
fn done(result: Result<(), ClientError>) -> Result<Value, Failure> {
    result?;
    Ok(json!({"done": true}))
}

fn print_output(output: &Value) {
    println!(
        "{}",
        serde_json::to_string_pretty(output).expect("a value prints")
    );
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    match execute(cli) {
        Ok(output) => {
            if !output.is_null() {
                print_output(&output);
            }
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
            Failure::Upload(error) => error.to_string(),
        })?;
        return events(&core, client);
    }
    let result = core
        .block_on(run(cli.command, context))
        .map_err(|e| ClientError::from(e).to_string())?;
    result.map_err(|failure| match failure {
        Failure::Usage(message) => message,
        Failure::Client(error) => error.to_string(),
        Failure::Upload(error) => error.to_string(),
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
    fn commit_takes_uploads_tags_and_collections() {
        let cli = Cli::try_parse_from([
            "hoard-dev",
            "commit",
            "a1",
            "b2",
            "--tag",
            "Cats",
            "--tag",
            "7",
            "--collection",
            "3",
            "--time-zone",
            "Europe/Berlin",
        ])
        .unwrap();
        match cli.command {
            Command::Commit {
                uploads,
                tags,
                collections,
                time_zone,
            } => assert_eq!(
                (uploads, tags, collections, time_zone),
                (
                    vec!["a1".into(), "b2".into()],
                    vec!["Cats".into(), "7".into()],
                    vec![3],
                    Some("Europe/Berlin".into())
                )
            ),
            _ => panic!("not a commit"),
        }
        assert!(Cli::try_parse_from(["hoard-dev", "commit"]).is_err());
    }

    #[test]
    fn the_upload_commands_parse() {
        let parse = |args: &[&str]| {
            let mut all = vec!["hoard-dev"];
            all.extend(args);
            Cli::try_parse_from(all)
        };
        assert!(matches!(
            parse(&["upload-options"]).unwrap().command,
            Command::UploadOptions
        ));
        match parse(&["upload", "a.jpg", "--resume", "ab12"])
            .unwrap()
            .command
        {
            Command::Upload { file, resume } => {
                assert_eq!(
                    (file, resume),
                    (PathBuf::from("a.jpg"), Some("ab12".into()))
                )
            }
            _ => panic!("not an upload"),
        }
        match parse(&["upload", "a.jpg"]).unwrap().command {
            Command::Upload { resume, .. } => assert_eq!(resume, None),
            _ => panic!("not an upload"),
        }
        assert!(parse(&["upload"]).is_err());
        match parse(&["upload-state", "ab12"]).unwrap().command {
            Command::UploadState { id } => assert_eq!(id, "ab12"),
            _ => panic!("not an upload-state"),
        }
        assert!(parse(&["upload-state"]).is_err());
        match parse(&["upload-cancel", "ab12"]).unwrap().command {
            Command::UploadCancel { id } => assert_eq!(id, "ab12"),
            _ => panic!("not an upload-cancel"),
        }
        assert!(parse(&["upload-cancel"]).is_err());
    }

    #[test]
    fn add_takes_files_tags_collections_and_a_time_zone() {
        let cli = Cli::try_parse_from([
            "hoard-dev",
            "add",
            "a.jpg",
            "b.jpg",
            "--tag",
            "Cats",
            "--collection",
            "3",
            "--time-zone",
            "Europe/Berlin",
        ])
        .unwrap();
        match cli.command {
            Command::Add {
                files,
                tags,
                collections,
                time_zone,
            } => assert_eq!(
                (files, tags, collections, time_zone),
                (
                    vec![PathBuf::from("a.jpg"), PathBuf::from("b.jpg")],
                    vec!["Cats".into()],
                    vec![3],
                    Some("Europe/Berlin".into())
                )
            ),
            _ => panic!("not an add"),
        }
        assert!(Cli::try_parse_from(["hoard-dev", "add"]).is_err());
    }

    #[test]
    fn a_search_reads_its_scope_and_a_negative_offset() {
        let cli = Cli::try_parse_from([
            "hoard-dev",
            "search",
            "a b",
            "--scope",
            "tag:3",
            "--utc-offset",
            "-60",
        ])
        .unwrap();
        match cli.command {
            Command::Search {
                query,
                scope,
                utc_offset,
                ..
            } => assert_eq!(
                (query.as_str(), scope, utc_offset),
                ("a b", SearchScope::Tag(TagId(3)), -60)
            ),
            _ => panic!("not a search"),
        }
        assert!(Cli::try_parse_from(["hoard-dev", "search", "--scope", "bogus"]).is_err());
        let cli = Cli::try_parse_from(["hoard-dev", "search", "-is:inbox"]).unwrap();
        assert!(matches!(cli.command, Command::Search { query, .. } if query == "-is:inbox"));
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
