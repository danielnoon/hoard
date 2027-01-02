//! `hoard-dev`, the developer command-line client: each command is one call of the
//! core's API client, printed as JSON. Never shipped.

mod seed;
mod store;

use std::future::Future;
use std::io::Write;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::pin::pin;
use std::process::ExitCode;
use std::sync::Arc;
use std::time::{Duration, Instant};

use clap::{Parser, Subcommand, ValueEnum};
use hoard_api::{
    AddPages, ApiError, CollectionChange, CollectionId, CollectionItemsChange,
    CollectionItemsQuery, CollectionsDelete, CollectionsMove, CollectionsQuery, CommitRequest,
    DeviceChange, ErrorCode, FieldChange, FieldId, FileItems, GridQuery, InviteRequest,
    ItemFieldsChange, ItemId, ItemStateChange, ItemTagsChange, ItemsDeletion, NewCollection,
    NewField, NewTag, ProveRequest, Role, SearchQuery, SearchScope, Selection, SelectionChange,
    ServerEvent, SmartQuery, Sort, SummaryRequest, TagChange, TagChoice, TagId,
    TagSuggestionsQuery, TagsDelete, TagsMerge, TagsMove, TagsQuery, UnfileItems, UserChange,
};
use hoard_core::api::{ApiClient, ClientError, GridPlace, REQUEST_TIMEOUT, ThumbnailSize};
use hoard_core::events::{Connection, EventStream, Subscription, Update};
use hoard_core::http::{
    Body, HttpClient, HttpHeader, HttpRequest, ReqwestHttpClient, StreamTimeouts,
};
use hoard_core::pairing::{self, Unpaired};
use hoard_core::runtime::Core;
use hoard_core::secrets::SecretStore;
use hoard_core::upload_queue::TagToAdd;
use hoard_core::uploads::{FileSource, UploadError, UploadId, UploadMetadata, Uploader};
use hoard_core::viewer::{
    DetailsField, DetailsValue, EditError, FieldKind, ValueProblem, add_tag_change, change_for,
    details_fields, field_kind, remove_tag_change,
};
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
    /// Pairs this machine from a link, keeping the token in the store for every address
    /// the link names, so that --server takes any of them.
    Pair {
        link: String,
        #[arg(long)]
        name: String,
    },
    Me,
    /// Asks the server to prove it is the library of the device with this ID. The token
    /// is not sent.
    Prove {
        #[arg(allow_hyphen_values = true)]
        device: i64,
        /// 64 hex characters.
        challenge: String,
    },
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
        /// The server's default when left out.
        #[arg(long)]
        limit: Option<u32>,
        /// <key>:asc or <key>:desc, random:<seed>, collection or trashed:asc|desc.
        #[arg(long)]
        sort: Option<Sort>,
        #[arg(long)]
        until: Option<i64>,
        /// Prints the range's item IDs alone.
        #[arg(long)]
        ids: bool,
    },
    Item {
        id: ItemId,
    },
    /// Every field of an item as the viewer lists it: its kind, its value, whether it can
    /// be edited, its choices and its link.
    Details {
        id: ItemId,
    },
    /// Edits an item as the viewer does: the core's own check of the value, then the
    /// one-change request; a failure prints the edit's error.
    Edit {
        id: ItemId,
        #[command(subcommand)]
        action: EditAction,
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
    /// Deletes for good an item that is in the Trash.
    ItemDelete {
        id: ItemId,
    },
    /// How many items are still processing, in every place, hidden or not.
    Processing,
    /// Empties the Trash; prints the `purge` job that does it, whose progress `events`
    /// shows.
    EmptyTrash,
    /// Deletes a selection of the Trash for good; BODY is an `ItemsDeletion` as JSON, for
    /// example '{"of":{"items":["<item id>"]}}' or
    /// '{"of":{"all":{"in":{"place":"trash"},"until":<until>}}}'. Prints the `purge` job
    /// that does it.
    TrashDelete {
        body: String,
    },
    /// Downloads an item's file, or a thumbnail of it, into OUTPUT; the status and the
    /// headers that describe the bytes go to standard error.
    File {
        item: ItemId,
        /// The file's blob ID, as the item names it.
        blob: String,
        /// The thumbnail's size in pixels, 256 or 512, instead of the file.
        #[arg(long, value_parser = parse_thumbnail)]
        thumbnail: Option<ThumbnailSize>,
        /// Part of the file: a-b, a- or -n, as in `Range: bytes=`.
        #[arg(long, value_parser = parse_range, allow_hyphen_values = true)]
        range: Option<String>,
        #[arg(long)]
        output: PathBuf,
    },
    /// A range of the top-level tags, or of one tag's children.
    Tags {
        #[arg(long)]
        parent: Option<i64>,
        /// The tags anywhere whose name or alias matches the text.
        #[arg(long)]
        text: Option<String>,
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
    /// Moves several tags, or puts them back; BODY is a `TagsMove` as JSON, for example
    /// '{"tags":[3,4],"parent":null}'.
    TagsMove {
        body: String,
    },
    /// Merges tags into another, for good.
    TagsMerge {
        /// The tag they are merged into.
        #[arg(long)]
        into: i64,
        #[arg(required = true)]
        ids: Vec<i64>,
    },
    /// Deletes several tags.
    TagsDelete {
        /// Delete nothing when one is in use.
        #[arg(long)]
        if_unused: bool,
        #[arg(required = true)]
        ids: Vec<i64>,
    },
    /// A range of the items carrying a tag itself.
    TagItems {
        id: i64,
        #[arg(long, default_value_t = 0)]
        offset: u32,
        /// The server's default when left out.
        #[arg(long)]
        limit: Option<u32>,
        /// <key>:asc or <key>:desc, random:<seed>, collection or trashed:asc|desc.
        #[arg(long)]
        sort: Option<Sort>,
        #[arg(long)]
        until: Option<i64>,
        /// Prints the range's item IDs alone.
        #[arg(long)]
        ids: bool,
    },
    /// Adds tags to an item, each by ID (--add) or by name or alias (--add-name, the tag
    /// made when missing), and removes tags by ID; prints the item's tags after.
    ItemTags {
        id: ItemId,
        /// A tag's ID, once for each.
        #[arg(long)]
        add: Vec<i64>,
        /// A tag's name or alias, once for each; a name of digits is still a name.
        #[arg(long)]
        add_name: Vec<String>,
        #[arg(long)]
        remove: Vec<i64>,
    },
    /// Commits finished uploads into one item, or onto the item that holds the file
    /// already; prints the outcome. A tag is given by ID (--tag) or by name or alias
    /// (--tag-name, made when missing).
    Commit {
        #[arg(required = true)]
        uploads: Vec<String>,
        /// A tag's ID, once for each.
        #[arg(long = "tag")]
        tags: Vec<i64>,
        /// A tag's name or alias, once for each.
        #[arg(long = "tag-name")]
        tag_names: Vec<String>,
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
    /// Progress goes to stderr, at most once a second and at 100 %.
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
    /// each outcome, and each upload's progress to stderr at most once a second and at
    /// 100 %. The first failure stops it.
    Add {
        #[arg(required = true)]
        files: Vec<PathBuf>,
        /// A tag's ID, once for each.
        #[arg(long = "tag")]
        tags: Vec<i64>,
        /// A tag's name or alias, once for each; made when missing.
        #[arg(long = "tag-name")]
        tag_names: Vec<String>,
        #[arg(long = "collection")]
        collections: Vec<i64>,
        #[arg(long)]
        time_zone: Option<String>,
    },
    /// Uploads each file and adds them to an item that exists, as pages at its end in the
    /// order given; prints the pages' IDs, and each upload's progress to stderr as `add`
    /// does.
    AddPages {
        item: ItemId,
        #[arg(required = true)]
        files: Vec<PathBuf>,
        #[arg(long)]
        time_zone: Option<String>,
    },
    /// What became of a page of an item: pending or joined; a refused one is an error with
    /// the reason as its code.
    PageState {
        item: ItemId,
        page: i64,
    },
    /// Adds N generated pictures, each different (512 × 384 BMPs), uploading and
    /// committing them one at a time as `add` does; prints its progress to stderr every
    /// 100. The first failure stops it.
    Fill {
        count: u32,
        /// The first picture's number, so that a filled library can be grown.
        #[arg(long, default_value_t = 0)]
        start: u32,
    },
    /// Fills a library inside a hoard-devel folder with generated pictures, videos, tags
    /// and collections; --reset empties it first. Takes --socket only.
    Seed {
        #[arg(long)]
        reset: bool,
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
    /// Moves several collections, or puts them back; BODY is a `CollectionsMove` as JSON,
    /// for example '{"collections":[3,4],"parent":null}'.
    CollectionsMove {
        body: String,
    },
    /// Deletes several collections, with every collection beneath them.
    CollectionsDelete {
        #[arg(required = true)]
        ids: Vec<i64>,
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
        /// The server's default when left out.
        #[arg(long)]
        limit: Option<u32>,
        /// <key>:asc or <key>:desc, random:<seed>, collection or trashed:asc|desc.
        #[arg(long)]
        sort: Option<Sort>,
        #[arg(long)]
        until: Option<i64>,
        /// Minutes east of UTC, in which a smart collection's dates are read.
        #[arg(long, default_value_t = 0, allow_hyphen_values = true)]
        utc_offset: i32,
        /// Prints the range's item IDs alone.
        #[arg(long)]
        ids: bool,
    },
    /// Changes every item of a selection; BODY is a `SelectionChange` as JSON, for example
    /// '{"of":{"items":["<item id>"]},"inbox":false}' or
    /// '{"of":{"all":{"in":{"place":"trash"},"until":<until>}},"trashed":false}'. Prints
    /// what it changed.
    ItemsChange {
        body: String,
    },
    /// Files items in a regular collection, at its end or before one of its items, and
    /// takes them out of another in the same change. Prints what it changed.
    ItemsFile {
        into: i64,
        #[arg(required = true)]
        items: Vec<ItemId>,
        #[arg(long)]
        out_of: Option<i64>,
        #[arg(long)]
        before: Option<ItemId>,
    },
    /// Takes items out of a regular collection. Prints what it changed.
    ItemsUnfile {
        out_of: i64,
        #[arg(required = true)]
        items: Vec<ItemId>,
    },
    /// Prints what the items of a selection have in common; BODY is a `SummaryRequest` as
    /// JSON, for example '{"of":{"items":["<item id>"]}}'.
    ItemsSummary {
        body: String,
    },
    /// Changes a collection's items; BODY is a `CollectionItemsChange` as JSON, for
    /// example '{"add":["<item id>"],"move":{"items":["<item id>"],"before":null}}'.
    /// Prints what it did.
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
        /// The server's default when left out.
        #[arg(long)]
        limit: Option<u32>,
        #[arg(long)]
        until: Option<i64>,
        /// Prints the range's item IDs alone.
        #[arg(long)]
        ids: bool,
    },
}

#[derive(Subcommand)]
enum EditAction {
    /// Adds a tag by its ID, or by a name, which makes the tag when there is none.
    AddTag {
        /// A tag's ID, or a name.
        tag: String,
    },
    RemoveTag {
        tag: i64,
    },
    /// Sets a field by its key; the value is read by the field's kind: text, a web
    /// address, a number, a rating from 1 to 5, a date in milliseconds, yes or no, or a
    /// choice's name.
    Set {
        key: String,
        #[arg(allow_hyphen_values = true)]
        value: String,
    },
    Clear {
        key: String,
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
    /// The token file's path, from --store or the default; the store is made on first
    /// use, so a socket command needs none.
    store: Option<PathBuf>,
}

impl Context {
    /// The token store, or a failure when there is no path for it.
    fn secrets(&self) -> Result<Arc<FileSecretStore>, Failure> {
        let path = self.store.clone().ok_or_else(|| {
            Failure::Usage("no --store, and neither XDG_CONFIG_HOME nor HOME is set".into())
        })?;
        Ok(Arc::new(FileSecretStore::new(path)))
    }

    /// The HTTP client the global options name, and the API client over it.
    fn clients(&self) -> Result<(Arc<dyn HttpClient>, ApiClient), Failure> {
        match (&self.socket, &self.server) {
            (Some(socket), _) => {
                let http: Arc<dyn HttpClient> = Arc::new(ReqwestHttpClient::unix_socket(socket));
                Ok((http.clone(), ApiClient::local(http)))
            }
            (None, Some(server)) => {
                let http: Arc<dyn HttpClient> = Arc::new(ReqwestHttpClient::new());
                let client = ApiClient::paired(
                    http.clone(),
                    server.clone(),
                    server.trim_end_matches('/'),
                    self.secrets()?.as_ref(),
                )?;
                Ok((http, client))
            }
            (None, None) => Err(Failure::Usage(
                "this command needs --socket <path> or --server <base URL>".into(),
            )),
        }
    }

    /// The client the global options name.
    fn client(&self) -> Result<ApiClient, Failure> {
        self.clients().map(|(_, client)| client)
    }
}

#[derive(Debug)]
enum Failure {
    Usage(String),
    Client(ClientError),
    Upload(UploadError),
    Edit(EditError),
}

impl From<UploadError> for Failure {
    fn from(error: UploadError) -> Failure {
        Failure::Upload(error)
    }
}

impl From<Unpaired> for Failure {
    fn from(unpaired: Unpaired) -> Failure {
        Failure::Client(unpaired.error)
    }
}

impl From<ClientError> for Failure {
    fn from(error: ClientError) -> Failure {
        Failure::Client(error)
    }
}

/// A thumbnail size as the command line writes it.
fn parse_thumbnail(text: &str) -> Result<ThumbnailSize, String> {
    match text {
        "256" => Ok(ThumbnailSize::Small),
        "512" => Ok(ThumbnailSize::Large),
        _ => Err("a thumbnail is 256 or 512".to_owned()),
    }
}

/// A byte range as `Range: bytes=` takes one with a single range: `a-b`, `a-` or `-n`.
fn parse_range(text: &str) -> Result<String, String> {
    let number = |part: &str| part.parse::<u64>().ok();
    let valid = match text.split_once('-') {
        Some(("", n)) => number(n).is_some(),
        Some((a, "")) => number(a).is_some(),
        Some((a, b)) => matches!((number(a), number(b)), (Some(a), Some(b)) if a <= b),
        None => false,
    };
    if valid {
        Ok(text.to_owned())
    } else {
        Err("a range is a-b, a- or -n, in bytes".to_owned())
    }
}

/// An answer as JSON; a failure, not a panic, when it holds a value this build does not
/// know (an `Unknown` variant does not serialize).
fn value(result: &impl Serialize) -> Result<Value, Failure> {
    serde_json::to_value(result).map_err(|e| {
        Failure::Usage(format!(
            "the answer holds a value this build does not know: {e}"
        ))
    })
}

async fn run(command: Command, context: Context) -> Result<Value, Failure> {
    let http: Arc<dyn HttpClient> = Arc::new(ReqwestHttpClient::new());
    match command {
        Command::Look { link } => {
            let look = pairing::look(http, None, &pairing::parse(&link)?).await?;
            Ok(json!({
                "address": look.address,
                "library_id": look.server.library_id,
                "server": look.server,
                "code": look.code,
            }))
        }
        Command::Pair { link, name } => {
            let link = pairing::parse(&link)?;
            let secrets = context.secrets()?;
            let paired = pairing::pair(http, None, &link, name).await?;
            // `--server` names an address, and there is no list of libraries here to find
            // its library in: the token is kept under each address.
            for address in link.addresses() {
                secrets
                    .set(
                        pairing::token_key(address),
                        paired.token.as_str().to_owned(),
                    )
                    .map_err(ClientError::from)?;
            }
            // Never the token.
            Ok(json!({
                "address": paired.address,
                "library_id": paired.library_id,
                "user": value(&paired.user)?,
                "device": value(&paired.device)?,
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
        Command::Prove { device, challenge } => {
            value(&client.prove(ProveRequest { device, challenge }).await?)
        }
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
            ids,
        } => {
            let query = GridQuery {
                offset,
                limit,
                sort: sort.map(|sort| sort.to_string()),
                until,
                only: None,
            };
            if ids {
                value(&client.grid_ids(place.into(), query).await?)
            } else {
                value(&client.grid(place.into(), query).await?)
            }
        }
        Command::ItemDelete { id } => done(client.delete_item(id).await),
        Command::Processing => value(&client.processing_items().await?),
        Command::EmptyTrash => value(&client.empty_trash().await?),
        Command::TrashDelete { body } => {
            let deletion: ItemsDeletion = json_arg(&body)?;
            value(&client.delete_items(deletion).await?)
        }
        Command::Item { id } => value(&client.item(id).await?),
        Command::Details { id } => {
            let item = client.item(id).await?;
            let fields = client.fields().await?;
            let listed = details_fields(&item, &fields);
            Ok(Value::Array(listed.iter().map(field_json).collect()))
        }
        Command::Edit { id, action } => edit(client, id, action).await,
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
            text,
            offset,
            limit,
            until,
        } => value(
            &client
                .tags(TagsQuery {
                    parent: parent.map(TagId),
                    text,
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
        Command::TagsMove { body } => {
            let request: TagsMove = json_arg(&body)?;
            value(&client.move_tags(request).await?)
        }
        Command::TagsMerge { into, ids } => {
            let request = TagsMerge {
                tags: ids.into_iter().map(TagId).collect(),
                into: TagId(into),
            };
            value(&client.merge_tags(request).await?)
        }
        Command::TagsDelete { if_unused, ids } => {
            let tags = ids.into_iter().map(TagId).collect();
            done(client.delete_tags(TagsDelete { tags, if_unused }).await)
        }
        Command::TagItems {
            id,
            offset,
            limit,
            sort,
            until,
            ids,
        } => {
            let query = GridQuery {
                offset,
                limit,
                sort: sort.map(|sort| sort.to_string()),
                until,
                only: None,
            };
            if ids {
                value(&client.tag_item_ids(TagId(id), query).await?)
            } else {
                value(&client.tag_items(TagId(id), query).await?)
            }
        }
        Command::ItemTags {
            id,
            add,
            add_name,
            remove,
        } => {
            let add = tag_choices(add, add_name);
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
            tag_names,
            collections,
            time_zone,
        } => value(
            &client
                .commit(CommitRequest {
                    uploads,
                    tags: tag_choices(tags, tag_names),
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
            tag_names,
            collections,
            time_zone,
        } => {
            let tags = tag_choices(tags, tag_names);
            for file in files {
                let id = send_file(client, &file, None).await?;
                let answer = client
                    .commit(CommitRequest {
                        uploads: vec![id.to_string()],
                        tags: tags.clone(),
                        collections: collections.iter().copied().map(CollectionId).collect(),
                        time_zone: time_zone.clone(),
                    })
                    .await?;
                // Each answer as it comes, so a later failure leaves these shown.
                print_output(&value(&answer)?);
            }
            Ok(Value::Null)
        }
        Command::AddPages {
            item,
            files,
            time_zone,
        } => {
            let mut uploads = Vec::new();
            for file in files {
                uploads.push(send_file(client, &file, None).await?.to_string());
            }
            let request = AddPages { uploads, time_zone };
            value(&client.add_pages(item, request).await?)
        }
        Command::PageState { item, page } => value(&client.page_state(item, page).await?),
        Command::Fill { count, start } => {
            fill(client, count, start).await?;
            Ok(json!({"added": count}))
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
        Command::CollectionsMove { body } => {
            let request: CollectionsMove = json_arg(&body)?;
            value(&client.move_collections(request).await?)
        }
        Command::CollectionsDelete { ids } => {
            let collections = ids.into_iter().map(CollectionId).collect();
            done(
                client
                    .delete_collections(CollectionsDelete { collections })
                    .await,
            )
        }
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
            ids,
        } => {
            let id = CollectionId(id);
            let query = CollectionItemsQuery {
                offset,
                limit,
                sort: sort.map(|sort| sort.to_string()),
                until,
                utc_offset,
                only: None,
            };
            if ids {
                value(&client.collection_item_ids(id, query).await?)
            } else {
                value(&client.collection_items(id, query).await?)
            }
        }
        Command::ItemsChange { body } => {
            let change: SelectionChange = json_arg(&body)?;
            value(&client.change_items(change).await?)
        }
        Command::ItemsFile {
            into,
            items,
            out_of,
            before,
        } => {
            let change = SelectionChange {
                of: Some(Selection::Items(items)),
                file: Some(FileItems {
                    into: CollectionId(into),
                    out_of: out_of.map(CollectionId),
                    before,
                    order: None,
                }),
                ..SelectionChange::default()
            };
            value(&client.change_items(change).await?)
        }
        Command::ItemsUnfile { out_of, items } => {
            let change = SelectionChange {
                of: Some(Selection::Items(items)),
                unfile: Some(UnfileItems {
                    out_of: CollectionId(out_of),
                }),
                ..SelectionChange::default()
            };
            value(&client.change_items(change).await?)
        }
        Command::ItemsSummary { body } => {
            let request: SummaryRequest = json_arg(&body)?;
            value(&client.summarise_items(request).await?)
        }
        Command::CollectionItemsChange { id, body } => {
            let change: CollectionItemsChange = json_arg(&body)?;
            let id = CollectionId(id);
            value(&client.change_collection_items(id, change).await?)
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
            ids,
        } => {
            let query = SearchQuery {
                q: query,
                scope,
                utc_offset,
                sort: sort.map(|sort| sort.to_string()),
                offset,
                limit,
                until,
                only: None,
            };
            if ids {
                value(&client.search_ids(query).await?)
            } else {
                value(&client.search(query).await?)
            }
        }
        Command::Look { .. }
        | Command::Pair { .. }
        | Command::Seed { .. }
        | Command::Events
        | Command::File { .. } => {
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
        Update::Connection(Connection::Ended { error } | Connection::Unpaired { error }) => {
            json!({"connection": "ended", "error": error.to_string()})
        }
    }
}

/// Why `follow` returned.
#[derive(Debug)]
enum Followed {
    /// The stop signal came.
    Stopped,
    /// The server ended the stream.
    Ended(ClientError),
    /// The stream's task stopped with no word from the server.
    Closed,
}

/// Prints each update through `print` until the stream ends or `stop` is ready.
async fn follow(
    updates: &mut Subscription,
    stop: impl Future<Output = ()>,
    print: &mut impl FnMut(&Value),
) -> Followed {
    let mut stop = pin!(stop);
    loop {
        let update = tokio::select! {
            biased;
            () = stop.as_mut() => return Followed::Stopped,
            update = updates.next() => update,
        };
        let Some(update) = update else {
            return Followed::Closed;
        };
        print(&update_line(&update));
        if let Update::Connection(Connection::Ended { error }) = update {
            return Followed::Ended(error);
        }
    }
}

/// Resolves on Ctrl-C; never, if the handler cannot be installed.
async fn ctrl_c() {
    if tokio::signal::ctrl_c().await.is_err() {
        std::future::pending::<()>().await;
    }
}

/// Prints the stream's updates, each as one compact JSON line through `out`, until
/// `stop` is ready, which ends it cleanly with a last line `{"stopped":true}`, or until
/// the stream ends, which is a failure.
fn events(
    core: &Core,
    client: ApiClient,
    stop: impl Future<Output = ()> + Send + 'static,
    mut out: impl FnMut(String) + Send + 'static,
) -> Result<Value, String> {
    let stream = EventStream::start(core, client);
    let mut updates = stream.subscribe();
    let (followed, mut out) = core
        .block_on(async move {
            let followed = follow(&mut updates, stop, &mut |line| out(line.to_string())).await;
            (followed, out)
        })
        .map_err(|e| ClientError::from(e).to_string())?;
    drop(stream);
    match followed {
        Followed::Stopped => {
            out(json!({"stopped": true}).to_string());
            Ok(Value::Null)
        }
        Followed::Ended(error) => Err(format!("the event stream ended: {error}")),
        Followed::Closed => Err("the event stream ended".to_owned()),
    }
}

fn upload_id(text: &str) -> Result<UploadId, Failure> {
    UploadId::parse(text).ok_or_else(|| Failure::Usage(format!("{text:?} is not an upload ID")))
}

/// Decides which progress reports are printed: the first, one a second after the last
/// printed, and the one that ends the upload.
#[derive(Default)]
struct Throttle {
    last: Option<Instant>,
}

impl Throttle {
    fn should_print(&mut self, now: Instant, sent: u64, length: u64) -> bool {
        let due = self
            .last
            .is_none_or(|last| now.saturating_duration_since(last) >= Duration::from_secs(1));
        if due || sent == length {
            self.last = Some(now);
            true
        } else {
            false
        }
    }
}

/// Makes the upload of `file` unless `resume` names one, and sends it, writing the
/// progress to stderr through a [`Throttle`].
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
    let throttle = std::sync::Mutex::new(Throttle::default());
    uploader
        .send(&id, &source, &|progress| {
            let print = throttle.lock().expect("throttle lock").should_print(
                Instant::now(),
                progress.sent,
                progress.length,
            );
            if print {
                eprintln!(
                    "{}: {} of {} bytes",
                    file.display(),
                    progress.sent,
                    progress.length
                )
            }
        })
        .await?;
    Ok(id)
}

/// The numbers of the `count` pictures a fill makes, from `start`.
fn fill_numbers(count: u32, start: u32) -> Result<Range<u32>, Failure> {
    let end = start
        .checked_add(count)
        .ok_or_else(|| Failure::Usage("--start and the count pass 4294967295".into()))?;
    Ok(start..end)
}

/// Uploads and commits `count` generated pictures, numbered from `start`, one at a
/// time, each through a temporary file.
async fn fill(client: &ApiClient, count: u32, start: u32) -> Result<(), Failure> {
    let numbers = fill_numbers(count, start)?;
    let directory = std::env::temp_dir();
    let uploader = Uploader::new(client.clone());
    for index in numbers {
        let name = format!("fill-{index:06}.bmp");
        let path = directory.join(format!("hoard-dev-{}-{name}", std::process::id()));
        std::fs::write(&path, picture(index))
            .map_err(|e| Failure::Usage(format!("{}: {e}", path.display())))?;
        let sent = async {
            let source = FileSource::open(&path)
                .map_err(|e| Failure::Usage(format!("{}: {e}", path.display())))?;
            let metadata = UploadMetadata {
                filename: Some(name),
                filetype: None,
            };
            let id = uploader.create(&source, &metadata).await?;
            uploader.send(&id, &source, &|_| {}).await?;
            Ok::<_, Failure>(id)
        }
        .await;
        let _ = std::fs::remove_file(&path);
        client
            .commit(CommitRequest {
                uploads: vec![sent?.to_string()],
                tags: vec![],
                collections: vec![],
                time_zone: None,
            })
            .await?;
        let done = index - start + 1;
        if done % 100 == 0 || done == count {
            eprintln!("{done}/{count}");
        }
    }
    Ok(())
}

/// The width and height of a generated picture.
const PICTURE: (usize, usize) = (512, 384);

/// The digits 0 to 9, three pixels wide and five high, a row a nibble.
const DIGITS: [[u8; 5]; 10] = [
    [0b111, 0b101, 0b101, 0b101, 0b111],
    [0b010, 0b110, 0b010, 0b010, 0b111],
    [0b111, 0b001, 0b111, 0b100, 0b111],
    [0b111, 0b001, 0b111, 0b001, 0b111],
    [0b101, 0b101, 0b111, 0b001, 0b001],
    [0b111, 0b100, 0b111, 0b001, 0b111],
    [0b111, 0b100, 0b111, 0b101, 0b111],
    [0b111, 0b001, 0b010, 0b010, 0b010],
    [0b111, 0b101, 0b111, 0b101, 0b111],
    [0b111, 0b101, 0b111, 0b001, 0b111],
];

/// Picture `index` as a 24-bit BMP, written by hand: a gradient whose colours come from
/// the index, with the index drawn across it, so that no two are the same.
fn picture(index: u32) -> Vec<u8> {
    let (width, height) = PICTURE;
    let row = width * 3;
    let pixels = row * height;
    let mut bmp = Vec::with_capacity(54 + pixels);
    bmp.extend(b"BM");
    bmp.extend(((54 + pixels) as u32).to_le_bytes());
    bmp.extend([0; 4]);
    bmp.extend(54u32.to_le_bytes());
    bmp.extend(40u32.to_le_bytes());
    bmp.extend((width as i32).to_le_bytes());
    bmp.extend((height as i32).to_le_bytes());
    bmp.extend(1u16.to_le_bytes());
    bmp.extend(24u16.to_le_bytes());
    bmp.extend(0u32.to_le_bytes());
    bmp.extend((pixels as u32).to_le_bytes());
    bmp.extend(2835u32.to_le_bytes());
    bmp.extend(2835u32.to_le_bytes());
    bmp.extend([0; 8]);

    let digits: Vec<usize> = index
        .to_string()
        .bytes()
        .map(|b| (b - b'0') as usize)
        .collect();
    // Each digit's pixel is a square this wide, with one pixel between digits.
    let scale = (width / (digits.len() * 4 + 1)).min(24);
    let (left, top) = (
        (width - (digits.len() * 4 - 1) * scale) / 2,
        (height - 5 * scale) / 2,
    );
    let ink = |x: usize, y: usize| {
        if x < left || y < top || y >= top + 5 * scale {
            return false;
        }
        let (column, line) = ((x - left) / scale, (y - top) / scale);
        let (digit, within) = (column / 4, column % 4);
        within < 3
            && digits
                .get(digit)
                .is_some_and(|d| DIGITS[*d][line] >> (2 - within) & 1 == 1)
    };
    let hue = index.wrapping_mul(2_654_435_761);
    let [r, g, b, _] = hue.to_le_bytes();
    // Rows are stored from the bottom up.
    for y in (0..height).rev() {
        for x in 0..width {
            let pixel = if ink(x, y) {
                [255, 255, 255]
            } else {
                let shade = |base: u8, along: usize, of: usize| {
                    (u32::from(base) / 2 + (along * 127 / of) as u32) as u8
                };
                [
                    shade(b, x, width),
                    shade(g, y, height),
                    shade(r, x + y, width + height),
                ]
            };
            bmp.extend(pixel);
        }
    }
    bmp
}

/// What a download wrote.
#[derive(Debug, PartialEq, Eq)]
struct Downloaded {
    status: u16,
    bytes: u64,
}

/// The most of a failed download's answer that is read for its `ApiError`.
const ERROR_BODY_LIMIT: usize = 64 * 1024;

/// Sends `request` and streams a 200 or 206 body into `output`, reporting the status and
/// the headers that describe the bytes through `report`. Any other status is read, in
/// part, for its `ApiError` and fails as a refusal; `output` is then not made.
async fn download(
    http: &dyn HttpClient,
    request: HttpRequest,
    output: &Path,
    report: &mut (dyn FnMut(String) + Send),
) -> Result<Downloaded, Failure> {
    let timeouts = StreamTimeouts {
        head: REQUEST_TIMEOUT,
        idle: Duration::from_secs(45),
    };
    let opened = http
        .open(request, timeouts)
        .await
        .map_err(ClientError::from)?;
    let status = opened.head.status;
    let mut body = Body::new(opened.body);
    if status != 200 && status != 206 {
        let mut read = Vec::new();
        while read.len() < ERROR_BODY_LIMIT {
            match body.next_chunk().await {
                Ok(Some(chunk)) => read.extend(chunk),
                Ok(None) | Err(_) => break,
            }
        }
        body.release();
        read.truncate(ERROR_BODY_LIMIT);
        let (code, message) = match serde_json::from_slice::<ApiError>(&read) {
            Ok(error) => (error.code, error.message),
            Err(_) => (ErrorCode::Unknown, String::new()),
        };
        return Err(ClientError::Refused {
            status,
            code,
            message,
            mistakes: Vec::new(),
            collection: None,
            tag: None,
        }
        .into());
    }
    let mut line = format!("status: {status}");
    for (label, name) in [
        ("content-type", "content-type"),
        ("content-length", "content-length"),
        ("content-range", "content-range"),
    ] {
        if let Some(value) = opened.head.header_values(name).next() {
            line.push_str(&format!("\n{label}: {value}"));
        }
    }
    report(line);
    let mut file = std::fs::File::create(output)
        .map_err(|e| Failure::Usage(format!("{}: {e}", output.display())))?;
    let mut bytes = 0u64;
    while let Some(chunk) = body.next_chunk().await.map_err(ClientError::from)? {
        file.write_all(&chunk)
            .map_err(|e| Failure::Usage(format!("{}: {e}", output.display())))?;
        bytes += chunk.len() as u64;
    }
    file.flush()
        .map_err(|e| Failure::Usage(format!("{}: {e}", output.display())))?;
    Ok(Downloaded { status, bytes })
}

/// The request `file` sends: the file or its thumbnail, with the range when given.
fn file_command_request(
    client: &ApiClient,
    item: ItemId,
    blob: &str,
    thumbnail: Option<ThumbnailSize>,
    range: Option<&str>,
) -> HttpRequest {
    let mut request = match thumbnail {
        Some(size) => client.thumbnail_request(item, blob, size),
        None => client.file_request(item, blob),
    };
    if let Some(range) = range {
        request
            .headers
            .push(HttpHeader::new("range", format!("bytes={range}")));
    }
    request
}

/// The tags the command line gives: IDs as IDs and names as names, so a name of digits
/// stays a name.
fn tag_choices(ids: Vec<i64>, names: Vec<String>) -> Vec<TagChoice> {
    let ids = ids.into_iter().map(|id| TagChoice::Id(TagId(id)));
    ids.chain(names.into_iter().map(TagChoice::Name)).collect()
}

/// Runs `action` on the item `id` as the viewer's command does: the core's check, then
/// the one-change request.
async fn edit(client: &ApiClient, id: ItemId, action: EditAction) -> Result<Value, Failure> {
    let not_valid = |problem| Failure::Edit(EditError::NotValid { problem });
    let sent = match action {
        EditAction::AddTag { tag } => {
            let tag = match tag.parse() {
                Ok(id) => TagToAdd::Existing { id },
                Err(_) => TagToAdd::New { name: tag },
            };
            let change = add_tag_change(&tag).map_err(not_valid)?;
            client.change_item_tags(id, change).await.map(|_| ())
        }
        EditAction::RemoveTag { tag } => client
            .change_item_tags(id, remove_tag_change(tag))
            .await
            .map(|_| ()),
        EditAction::Set { key, value } => {
            let fields = client.fields().await?;
            let value = typed_value(&key, &value, &fields).map_err(not_valid)?;
            let change = change_for(&key, Some(value), &fields).map_err(not_valid)?;
            client.change_item_fields(id, change).await
        }
        EditAction::Clear { key } => {
            let fields = client.fields().await?;
            let change = change_for(&key, None, &fields).map_err(not_valid)?;
            client.change_item_fields(id, change).await
        }
    };
    sent.map_err(|error| Failure::Edit(error.into()))?;
    Ok(json!({"done": true}))
}

/// `text` as a value of the kind `set_field` takes for `key`.
fn typed_value(
    key: &str,
    text: &str,
    fields: &[hoard_api::Field],
) -> Result<DetailsValue, ValueProblem> {
    let kind = field_kind(key, fields).ok_or(ValueProblem::WrongType)?;
    Ok(match kind {
        FieldKind::Text => DetailsValue::Text {
            value: text.to_owned(),
        },
        FieldKind::Url => DetailsValue::Url {
            value: text.to_owned(),
        },
        FieldKind::Number => DetailsValue::Number {
            value: text.trim().parse().map_err(|_| ValueProblem::NotANumber)?,
        },
        FieldKind::Rating => DetailsValue::Rating {
            value: text.trim().parse().map_err(|_| ValueProblem::OutOfRange)?,
        },
        FieldKind::Date => DetailsValue::Date {
            ms: text.trim().parse().map_err(|_| ValueProblem::WrongType)?,
        },
        FieldKind::YesNo => DetailsValue::YesNo {
            value: match text.trim() {
                "yes" | "true" => true,
                "no" | "false" => false,
                _ => return Err(ValueProblem::WrongType),
            },
        },
        FieldKind::Choice => DetailsValue::Choice {
            name: text.to_owned(),
        },
        FieldKind::Moment => return Err(ValueProblem::WrongType),
    })
}

/// A field as `details` prints it.
fn field_json(field: &DetailsField) -> Value {
    let kind = match field.kind {
        FieldKind::Text => "text",
        FieldKind::Url => "url",
        FieldKind::Number => "number",
        FieldKind::Rating => "rating",
        FieldKind::Date => "date",
        FieldKind::YesNo => "yes_no",
        FieldKind::Choice => "choice",
        FieldKind::Moment => "moment",
    };
    let value = field.value.as_ref().map(|value| match value {
        DetailsValue::Text { value } | DetailsValue::Url { value } => json!(value),
        DetailsValue::Number { value } => json!(value),
        DetailsValue::Rating { value } => json!(value),
        DetailsValue::Date { ms } => json!(ms),
        DetailsValue::YesNo { value } => json!(value),
        DetailsValue::Choice { name } => json!(name),
        DetailsValue::Moment { ms, by } => json!({"ms": ms, "by": by}),
    });
    json!({
        "key": field.key,
        "name": field.name,
        "kind": kind,
        "value": value,
        "editable": field.editable,
        "choices": field.choices,
        "link": field.link,
    })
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
    let context = Context {
        socket: cli.socket,
        server: cli.server,
        store: cli.store.or_else(FileSecretStore::default_path),
    };
    let core = Core::new().map_err(|e| format!("cannot start the runtime: {e}"))?;
    if matches!(cli.command, Command::Events) {
        let client = context.client().map_err(failure_message)?;
        return events(&core, client, ctrl_c(), |line| println!("{line}"));
    }
    if let Command::Seed { reset } = cli.command {
        let socket = seed::check_socket(context.socket.as_deref(), context.server.as_deref())?;
        let http: Arc<dyn HttpClient> = Arc::new(ReqwestHttpClient::unix_socket(&socket));
        let client = ApiClient::local(http);
        // Started before any request, so that a reset misses no event.
        let stream = reset.then(|| EventStream::start(&core, client.clone()));
        let result = core
            .block_on(seed::seed(client, reset, stream))
            .map_err(|e| ClientError::from(e).to_string())?;
        return result.map_err(failure_message);
    }
    if let Command::File {
        item,
        blob,
        thumbnail,
        range,
        output,
    } = cli.command
    {
        let (http, client) = context.clients().map_err(failure_message)?;
        let request = file_command_request(&client, item, &blob, thumbnail, range.as_deref());
        let path = output.clone();
        let written = core
            .block_on(async move {
                download(http.as_ref(), request, &path, &mut |line| {
                    eprintln!("{line}")
                })
                .await
            })
            .map_err(|e| ClientError::from(e).to_string())?
            .map_err(failure_message)?;
        return Ok(json!({"output": output, "bytes": written.bytes}));
    }
    let result = core
        .block_on(run(cli.command, context))
        .map_err(|e| ClientError::from(e).to_string())?;
    result.map_err(failure_message)
}

fn failure_message(failure: Failure) -> String {
    match failure {
        Failure::Usage(message) => message,
        Failure::Client(error) => error.to_string(),
        Failure::Upload(error) => error.to_string(),
        Failure::Edit(error) => error.to_string(),
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn progress_prints_first_then_once_a_second_and_always_at_the_end() {
        use super::Throttle;
        use std::time::{Duration, Instant};
        let start = Instant::now();
        let at = |ms| start + Duration::from_millis(ms);
        let mut throttle = Throttle::default();
        assert!(throttle.should_print(at(0), 0, 100));
        assert!(!throttle.should_print(at(10), 10, 100));
        assert!(!throttle.should_print(at(999), 20, 100));
        assert!(throttle.should_print(at(1000), 30, 100));
        assert!(!throttle.should_print(at(1500), 40, 100));
        // The last one is printed whenever it comes.
        assert!(throttle.should_print(at(1600), 100, 100));
        assert!(!throttle.should_print(at(2000), 50, 100));
        assert!(throttle.should_print(at(2600), 60, 100));
    }

    use clap::CommandFactory;

    use super::*;

    #[test]
    fn the_command_line_is_well_formed() {
        Cli::command().debug_assert();
    }

    #[test]
    fn a_generated_picture_is_a_512_by_384_bmp() {
        let bmp = picture(7);
        let u32_at = |at: usize| u32::from_le_bytes(bmp[at..at + 4].try_into().unwrap());
        let u16_at = |at: usize| u16::from_le_bytes(bmp[at..at + 2].try_into().unwrap());
        assert_eq!(&bmp[..2], b"BM");
        assert_eq!(u32_at(2) as usize, bmp.len());
        assert_eq!(bmp.len(), 54 + 512 * 3 * 384);
        assert_eq!(u32_at(10), 54);
        assert_eq!(u32_at(14), 40);
        assert_eq!((u32_at(18), u32_at(22)), (512, 384));
        assert_eq!((u16_at(26), u16_at(28)), (1, 24));
        assert_eq!(u32_at(30), 0);
    }

    #[test]
    fn no_two_generated_pictures_are_the_same() {
        assert_ne!(picture(0), picture(1));
        assert_ne!(picture(1), picture(10));
        assert_ne!(picture(9_999), picture(10_000));
    }

    #[test]
    fn fill_takes_a_count_and_the_socket() {
        let cli = Cli::try_parse_from(["hoard-dev", "fill", "10000", "--socket", "/l/server.sock"])
            .unwrap();
        assert!(matches!(
            cli.command,
            Command::Fill {
                count: 10_000,
                start: 0
            }
        ));
        assert_eq!(cli.socket, Some(PathBuf::from("/l/server.sock")));
        let cli = Cli::try_parse_from(["hoard-dev", "fill", "10", "--start", "10"]).unwrap();
        assert!(matches!(
            cli.command,
            Command::Fill {
                count: 10,
                start: 10
            }
        ));
    }

    #[test]
    fn a_fill_numbers_its_pictures_from_its_start() {
        assert_eq!(fill_numbers(10, 0).ok(), Some(0..10));
        assert_eq!(fill_numbers(10, 10).ok(), Some(10..20));
        assert!(matches!(
            fill_numbers(2, u32::MAX - 1),
            Err(Failure::Usage(_))
        ));
    }

    #[test]
    fn commit_takes_uploads_tags_and_collections() {
        let cli = Cli::try_parse_from([
            "hoard-dev",
            "commit",
            "a1",
            "b2",
            "--tag-name",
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
                tag_names,
                collections,
                time_zone,
            } => assert_eq!(
                (uploads, tags, tag_names, collections, time_zone),
                (
                    vec!["a1".into(), "b2".into()],
                    vec![7],
                    vec!["Cats".into()],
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
    fn the_page_commands_take_an_item() {
        let id = ItemId::new_v7(1, [7; 10]);
        let text = id.to_string();
        let parse = |args: &[&str]| {
            let args = ["hoard-dev"].iter().chain(args).copied();
            Cli::try_parse_from(args).map(|cli| cli.command)
        };
        match parse(&["add-pages", &text, "a.jpg", "b.jpg", "--time-zone", "UTC"]).unwrap() {
            Command::AddPages {
                item,
                files,
                time_zone,
            } => assert_eq!(
                (item, files, time_zone),
                (
                    id,
                    vec!["a.jpg".into(), "b.jpg".into()],
                    Some("UTC".to_owned())
                )
            ),
            _ => panic!("not add-pages"),
        }
        assert!(parse(&["add-pages", &text]).is_err());
        match parse(&["page-state", &text, "12"]).unwrap() {
            Command::PageState { item, page } => assert_eq!((item, page), (id, 12)),
            _ => panic!("not page-state"),
        }
        assert!(parse(&["page-state", &text]).is_err());
    }

    #[test]
    fn add_takes_files_tags_collections_and_a_time_zone() {
        let cli = Cli::try_parse_from([
            "hoard-dev",
            "add",
            "a.jpg",
            "b.jpg",
            "--tag-name",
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
                tag_names,
                collections,
                time_zone,
                ..
            } => assert_eq!(
                (files, tag_names, collections, time_zone),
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
    fn a_range_is_of_ids_when_asked_and_of_the_servers_limit_when_left_out() {
        for command in [
            &["items", "all"][..],
            &["tag-items", "3"],
            &["collection-items", "3"],
            &["search", "a"],
        ] {
            for (flags, wanted) in [(&[][..], false), (&["--ids"], true)] {
                let args = ["hoard-dev"].iter().chain(command).chain(flags);
                match Cli::try_parse_from(args).unwrap().command {
                    Command::Items { limit, ids, .. }
                    | Command::TagItems { limit, ids, .. }
                    | Command::CollectionItems { limit, ids, .. }
                    | Command::Search { limit, ids, .. } => {
                        assert_eq!((limit, ids), (None, wanted), "{command:?}");
                    }
                    _ => panic!("another command for {command:?}"),
                }
            }
        }
    }

    #[test]
    fn file_takes_a_thumbnail_a_range_and_an_output() {
        let cli = Cli::try_parse_from([
            "hoard-dev",
            "file",
            "0195f3c2-0000-7000-8000-000000000000",
            "abc",
            "--thumbnail",
            "512",
            "--range=-5",
            "--output",
            "out.bin",
        ])
        .unwrap();
        match cli.command {
            Command::File {
                blob,
                thumbnail,
                range,
                output,
                ..
            } => assert_eq!(
                (blob.as_str(), thumbnail, range, output),
                (
                    "abc",
                    Some(ThumbnailSize::Large),
                    Some("-5".into()),
                    PathBuf::from("out.bin")
                )
            ),
            _ => panic!("not a file"),
        }
        let base = [
            "hoard-dev",
            "file",
            "0195f3c2-0000-7000-8000-000000000000",
            "abc",
            "--output",
            "o",
        ];
        assert!(Cli::try_parse_from(base).is_ok());
        for bad in [["--thumbnail", "300"], ["--range", "5-2"], ["--range", "x"]] {
            let mut args = base.to_vec();
            args.extend(bad);
            assert!(Cli::try_parse_from(args).is_err(), "{bad:?}");
        }
        let mut args = base[..5].to_vec();
        args.truncate(4);
        assert!(Cli::try_parse_from(args).is_err(), "output is required");
        for good in ["0-4", "7-", "-3", "5-5"] {
            assert_eq!(parse_range(good).as_deref(), Ok(good));
        }
    }

    #[test]
    fn item_delete_takes_an_item() {
        let id = "0195f3c2-0000-7000-8000-000000000000";
        let cli = Cli::try_parse_from(["hoard-dev", "item-delete", id]).unwrap();
        match cli.command {
            Command::ItemDelete { id: item } => assert_eq!(item.to_string(), id),
            _ => panic!("not item-delete"),
        }
        assert!(Cli::try_parse_from(["hoard-dev", "item-delete"]).is_err());
    }

    #[test]
    fn trash_delete_takes_a_body() {
        let body = r#"{"of":{"items":[]}}"#;
        let cli = Cli::try_parse_from(["hoard-dev", "trash-delete", body]).unwrap();
        assert!(matches!(cli.command, Command::TrashDelete { body: b } if b == body));
        assert!(Cli::try_parse_from(["hoard-dev", "trash-delete"]).is_err());
    }

    #[test]
    fn items_summary_takes_a_body() {
        let body = r#"{"of":{"items":[]}}"#;
        let cli = Cli::try_parse_from(["hoard-dev", "items-summary", body]).unwrap();
        assert!(matches!(cli.command, Command::ItemsSummary { body: b } if b == body));
        assert!(Cli::try_parse_from(["hoard-dev", "items-summary"]).is_err());
    }

    #[test]
    fn items_file_takes_a_collection_and_items() {
        let id = "0195f3c2-0000-7000-8000-000000000000";
        let other = "0195f3c2-0000-7000-8000-000000000001";
        let args = ["hoard-dev", "items-file", "3", id, other];
        let cli = Cli::try_parse_from(args).unwrap();
        match cli.command {
            Command::ItemsFile {
                into,
                items,
                out_of,
                before,
            } => {
                assert_eq!((into, items.len(), out_of, before), (3, 2, None, None));
            }
            _ => panic!("not items-file"),
        }
        let args = [
            "hoard-dev",
            "items-file",
            "3",
            id,
            "--out-of",
            "4",
            "--before",
            other,
        ];
        let cli = Cli::try_parse_from(args).unwrap();
        match cli.command {
            Command::ItemsFile { out_of, before, .. } => {
                assert_eq!(out_of, Some(4));
                assert_eq!(before.unwrap().to_string(), other);
            }
            _ => panic!("not items-file"),
        }
        assert!(Cli::try_parse_from(["hoard-dev", "items-file", "3"]).is_err());
    }

    #[test]
    fn items_unfile_takes_a_collection_and_items() {
        let id = "0195f3c2-0000-7000-8000-000000000000";
        let cli = Cli::try_parse_from(["hoard-dev", "items-unfile", "3", id]).unwrap();
        match cli.command {
            Command::ItemsUnfile { out_of, items } => {
                assert_eq!((out_of, items.len()), (3, 1));
            }
            _ => panic!("not items-unfile"),
        }
        assert!(Cli::try_parse_from(["hoard-dev", "items-unfile", "3"]).is_err());
    }

    #[test]
    fn empty_trash_takes_nothing() {
        let cli = Cli::try_parse_from(["hoard-dev", "empty-trash"]).unwrap();
        assert!(matches!(cli.command, Command::EmptyTrash));
    }

    #[test]
    fn the_file_request_carries_the_range_after_the_token() {
        let client = ApiClient::with_token(
            Arc::new(ReqwestHttpClient::new()),
            "http://h:1".into(),
            hoard_core::api::DeviceToken::new("tok".into()),
        );
        let item = ItemId::new_v7(1, [0; 10]);
        let request = file_command_request(&client, item, "abc", None, Some("0-4"));
        assert_eq!(
            request.url,
            format!("http://h:1/api/items/{item}/files/abc")
        );
        assert_eq!(
            request.headers,
            [
                HttpHeader::new("authorization", "Bearer tok"),
                HttpHeader::new("range", "bytes=0-4")
            ]
        );
        let request = file_command_request(&client, item, "abc", Some(ThumbnailSize::Small), None);
        assert!(request.url.ends_with("/files/abc/thumbnails/256"));
    }

    /// What a test of `download` sees: its result, its reports, the file written and the
    /// `Range` headers the server received.
    type DownloadSeen = (
        Result<Downloaded, String>,
        Vec<String>,
        Option<Vec<u8>>,
        Vec<String>,
    );

    /// Runs `download` against a scripted server answering `route`, and returns what it
    /// gave, what it reported, the file written (if any) and the request the server saw.
    fn download_from(
        route: hoard_core::http::testing::Route,
        name: &str,
        range: Option<&str>,
    ) -> DownloadSeen {
        use hoard_core::http::testing::ScriptedServer;
        let output = std::env::temp_dir().join(format!("hoard-dev-{}-{name}", std::process::id()));
        let _ = std::fs::remove_file(&output);
        let path = output.clone();
        let range = range.map(str::to_owned);
        let core = Core::new().unwrap();
        let (result, reported, ranges) = core
            .block_on(async move {
                let server = ScriptedServer::start(vec![route]).await.unwrap();
                let http = ReqwestHttpClient::new();
                let mut request = HttpRequest::new(
                    hoard_core::http::HttpMethod::Get,
                    server.url("/api/items/x/files/abc"),
                );
                if let Some(range) = range {
                    request
                        .headers
                        .push(HttpHeader::new("range", format!("bytes={range}")));
                }
                let mut reported = Vec::new();
                let result = download(&http, request, &path, &mut |line| reported.push(line))
                    .await
                    .map_err(failure_message);
                let ranges = server.requests()[0]
                    .header_values("range")
                    .map(str::to_owned)
                    .collect::<Vec<_>>();
                (result, reported, ranges)
            })
            .unwrap();
        let written = std::fs::read(&output).ok();
        let _ = std::fs::remove_file(&output);
        (result, reported, written, ranges)
    }

    #[test]
    fn a_206_is_written_and_its_headers_reported() {
        use hoard_core::http::testing::Route;
        let route = Route::new("/api/items/x/files/abc")
            .head(
                206,
                &[
                    ("content-type", "image/png"),
                    ("content-length", "5"),
                    ("content-range", "bytes 0-4/10"),
                ],
            )
            .chunk("hello")
            .finish();
        let (result, reported, written, ranges) = download_from(route, "ok", Some("0-4"));
        assert_eq!(
            result,
            Ok(Downloaded {
                status: 206,
                bytes: 5
            })
        );
        assert_eq!(written.as_deref(), Some(&b"hello"[..]));
        assert_eq!(ranges, ["bytes=0-4"]);
        assert_eq!(
            reported,
            [
                "status: 206\ncontent-type: image/png\ncontent-length: 5\ncontent-range: bytes 0-4/10"
            ]
        );
    }

    #[test]
    fn a_refusal_fails_with_its_code_and_message_and_writes_nothing() {
        use hoard_core::http::testing::Route;
        let body = r#"{"code":"not_found","message":"no such blob"}"#;
        let length = body.len().to_string();
        let route = Route::new("/api/items/x/files/abc")
            .head(
                404,
                &[
                    ("content-type", "application/json"),
                    ("content-length", &length),
                ],
            )
            .chunk(body)
            .finish();
        let (result, reported, written, _) = download_from(route, "refused", None);
        let message = result.unwrap_err();
        assert!(
            message.contains("404")
                && message.contains("NotFound")
                && message.contains("no such blob"),
            "{message}"
        );
        assert!(reported.is_empty());
        assert_eq!(written, None);
    }

    #[test]
    fn edit_sends_the_viewers_one_change_and_nothing_for_a_value_the_check_refuses() {
        use hoard_core::api::DeviceToken;
        use hoard_core::http::testing::{Route, ScriptedServer};
        let id = ItemId::new_v7(1, [7; 10]);
        let fields_path = "/api/fields";
        let edit_path = format!("/api/items/{id}/fields");
        let core = Core::new().unwrap();
        let (done, refused, requests) = core
            .block_on(async move {
                let server = ScriptedServer::start(vec![
                    Route::new(fields_path)
                        .head(
                            200,
                            &[
                                ("content-type", "application/json"),
                                ("content-length", "2"),
                            ],
                        )
                        .chunk("[]")
                        .finish(),
                    Route::new(edit_path.clone())
                        .head(204, &[("content-length", "0")])
                        .finish(),
                ])
                .await
                .unwrap();
                let client = ApiClient::with_token(
                    Arc::new(ReqwestHttpClient::new()),
                    server.url(""),
                    DeviceToken::new("t".into()),
                );
                let set = |value: &str| Command::Edit {
                    id,
                    action: EditAction::Set {
                        key: "rating".into(),
                        value: value.into(),
                    },
                };
                let done = call(set("4"), &client).await.map_err(failure_message);
                let refused = call(set("9"), &client).await.map_err(failure_message);
                (done, refused, server.requests())
            })
            .unwrap();
        assert_eq!(done, Ok(json!({"done": true})));
        assert_eq!(refused, Err("not a valid value: OutOfRange".to_owned()));
        let patches: Vec<_> = requests.iter().filter(|r| r.method == "PATCH").collect();
        assert_eq!(patches.len(), 1, "nothing sent for the refused value");
        assert_eq!(patches[0].path(), format!("/api/items/{id}/fields"));
        assert_eq!(
            String::from_utf8_lossy(&patches[0].body),
            r#"{"set":[{"key":"rating","value":4}]}"#
        );
    }

    #[test]
    fn details_and_edit_take_their_arguments() {
        let id = ItemId::new_v7(1, [7; 10]).to_string();
        let cli = Cli::try_parse_from(["hoard-dev", "edit", &id, "set", "weight", "-2"]).unwrap();
        assert!(matches!(
            cli.command,
            Command::Edit { action: EditAction::Set { key, value }, .. } if key == "weight" && value == "-2"
        ));
        let cli = Cli::try_parse_from(["hoard-dev", "edit", &id, "add-tag", "Cats"]).unwrap();
        assert!(matches!(
            cli.command,
            Command::Edit { action: EditAction::AddTag { tag }, .. } if tag == "Cats"
        ));
        assert!(Cli::try_parse_from(["hoard-dev", "details", &id]).is_ok());
    }

    #[test]
    fn prove_takes_a_device_and_a_challenge() {
        for device in ["7", "-1"] {
            let cli = Cli::try_parse_from(["hoard-dev", "prove", device, "0f"]).unwrap();
            assert!(matches!(
                cli.command,
                Command::Prove { device: id, challenge } if id.to_string() == device && challenge == "0f"
            ));
        }
        assert!(Cli::try_parse_from(["hoard-dev", "prove", "7"]).is_err());
    }

    #[test]
    fn global_options_may_follow_the_command() {
        let cli = Cli::try_parse_from(["hoard-dev", "me", "--server", "http://x:1"]).unwrap();
        assert_eq!(cli.server.as_deref(), Some("http://x:1"));
        assert!(
            Cli::try_parse_from(["hoard-dev", "me", "--socket", "s", "--server", "u"]).is_err()
        );
    }

    #[test]
    fn an_update_prints_as_one_json_line_of_each_kind() {
        let error = ClientError::Http(hoard_core::http::HttpError::ConnectionLost {
            detail: "cut".into(),
        });
        let text = error.to_string();
        let item = hoard_api::ItemId::new_v7(1, [7; 10]);
        let changed = ServerEvent::ItemsChanged {
            items: vec![item],
            many: false,
            places: vec![hoard_api::Place::Inbox],
            device: Some(3),
        };
        assert_eq!(
            update_line(&Update::Event(changed.clone())),
            serde_json::to_value(&changed).unwrap()
        );
        assert_eq!(
            update_line(&Update::Event(ServerEvent::Unknown)),
            json!({"type": "unknown"})
        );
        assert_eq!(
            update_line(&Update::Event(ServerEvent::Reset)),
            serde_json::to_value(ServerEvent::Reset).unwrap()
        );
        assert_eq!(
            update_line(&Update::Connection(Connection::Connecting)),
            json!({"connection": "connecting"})
        );
        assert_eq!(
            update_line(&Update::Connection(Connection::Connected)),
            json!({"connection": "connected"})
        );
        assert_eq!(
            update_line(&Update::Connection(Connection::Retrying {
                error: error.clone(),
                next_attempt_in: Duration::from_millis(1500),
            })),
            json!({"connection": "retrying", "error": text, "next_attempt_in_ms": 1500})
        );
        assert_eq!(
            update_line(&Update::Connection(Connection::Ended { error })),
            json!({"connection": "ended", "error": text})
        );
    }

    /// `events` on an in-memory client with no server to reach (a refused connection,
    /// whatever listens on the real port 80), stopped once it has said that it is
    /// retrying. Returns its result and the lines it printed.
    fn events_until_retrying() -> (Result<Value, String>, Vec<String>) {
        let core = Core::new().unwrap();
        let client = ApiClient::local(Arc::new(hoard_core::http::testing::MemoryHttpClient::new()));
        let (stop, stopped) = tokio::sync::oneshot::channel::<()>();
        let mut stop = Some(stop);
        let lines = Arc::new(std::sync::Mutex::new(Vec::new()));
        let seen = lines.clone();
        let result = events(
            &core,
            client,
            async {
                let _ = stopped.await;
            },
            move |line| {
                // Stop once the stream has said that it is retrying.
                if line.contains("\"retrying\"")
                    && let Some(stop) = stop.take()
                {
                    let _ = stop.send(());
                }
                seen.lock().unwrap().push(line);
            },
        );
        let lines = lines.lock().unwrap().clone();
        (result, lines)
    }

    #[test]
    fn events_stops_cleanly_when_the_stop_comes_and_prints_one_compact_line() {
        let (result, lines) = events_until_retrying();
        assert_eq!(result, Ok(Value::Null));
        // The stream may have said "retrying" before this subscribed, so the first line
        // is connecting or retrying; a further attempt may fail between the stop and its
        // effect, so the lines before the last are only connection lines.
        assert!(
            lines[0] == r#"{"connection":"connecting"}"#
                || lines[0].starts_with(r#"{"connection":"retrying""#),
            "{lines:?}"
        );
        let (last, before) = lines.split_last().unwrap();
        assert!(
            before
                .iter()
                .any(|line| line.starts_with(r#"{"connection":"retrying""#)),
            "{lines:?}"
        );
        assert_eq!(last, r#"{"stopped":true}"#);
        assert!(
            before
                .iter()
                .all(|line| line.starts_with(r#"{"connection":""#)),
            "{lines:?}"
        );
        assert!(lines.iter().all(|line| !line.contains('\n')));
    }

    #[test]
    fn a_tag_of_digits_is_added_by_name_with_the_name_flags() {
        let cli = Cli::try_parse_from([
            "hoard-dev",
            "item-tags",
            "0192f1a0-0000-7000-8000-000000000000",
            "--add",
            "1984",
            "--add-name",
            "1984",
        ])
        .unwrap();
        match cli.command {
            Command::ItemTags { add, add_name, .. } => {
                assert_eq!(
                    tag_choices(add, add_name),
                    vec![TagChoice::Id(TagId(1984)), TagChoice::Name("1984".into())]
                );
            }
            _ => panic!("not item-tags"),
        }
        let cli = Cli::try_parse_from([
            "hoard-dev",
            "add",
            "a.jpg",
            "--tag",
            "1",
            "--tag-name",
            "1984",
        ])
        .unwrap();
        match cli.command {
            Command::Add {
                tags, tag_names, ..
            } => assert_eq!(
                tag_choices(tags, tag_names),
                vec![TagChoice::Id(TagId(1)), TagChoice::Name("1984".into())]
            ),
            _ => panic!("not add"),
        }
        assert!(Cli::try_parse_from(["hoard-dev", "item-tags", "x", "--add", "Cats"]).is_err());
    }

    #[test]
    fn an_unknown_value_in_an_answer_is_a_failure_not_a_panic() {
        let failure = value(&Role::Unknown).unwrap_err();
        let message = failure_message(failure);
        assert!(
            message.contains("the answer holds a value this build does not know"),
            "{message}"
        );
        assert!(value(&vec![Role::Admin, Role::Unknown]).is_err());
        assert!(value(&Role::Admin).is_ok());
    }

    #[test]
    fn a_link_is_looked_at_and_paired_over_the_address_that_answers_and_kept_for_all() {
        use hoard_core::http::testing::{Route, ScriptedServer};
        let route =
            |path: &str, body: &str| Route::new(path).sized(200, body.len()).chunk(body).finish();
        let library_id = "ab".repeat(16);
        let info = format!(
            r#"{{"api_version":{},"server_version":"9","library_name":"lounge","library_id":"{library_id}"}}"#,
            hoard_api::API_VERSION
        );
        let core = Core::new().unwrap();
        let server = core
            .block_on(ScriptedServer::start(vec![
                route("/api/server-info", &info),
                route(
                    "/api/codes/read",
                    r#"{"kind":"device","library_name":"lounge","user_name":"ann","role":"editor","expires_at":1000}"#,
                ),
                route(
                    "/api/codes/use",
                    r#"{"token":"tok","user":{"id":1,"name":"ann","role":"editor","sensitive_granted":false,"owner":false,"created_at":1},"device":{"id":7,"user_id":1,"name":"Phone","local":false,"shows_sensitive":false,"created_at":2,"last_seen_at":null},"library_name":"lounge"}"#,
                ),
            ]))
            .unwrap()
            .unwrap();
        let dir = std::env::temp_dir().join(format!("hoard-dev-pair-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let context = |server: Option<String>| Context {
            socket: None,
            server,
            store: Some(dir.join("tokens.json")),
        };
        let answered = format!("http://127.0.0.1:{}", server.port());
        let link = format!(
            "hoard://pair?to=http%3A%2F%2F127.0.0.1%3A1&to={}&code={}",
            answered.replace(':', "%3A").replace('/', "%2F"),
            "ab".repeat(16)
        );

        let look = Command::Look { link: link.clone() };
        let look = core.block_on(run(look, context(None))).unwrap().unwrap();
        assert_eq!(look["address"], answered);
        assert_eq!(look["library_id"], library_id);
        assert_eq!(look["code"]["user_name"], "ann");

        let name = "Phone".to_owned();
        let pair = core.block_on(run(Command::Pair { link, name }, context(None)));
        let paired = pair.unwrap().unwrap();
        assert_eq!(paired["address"], answered);
        assert!(!paired.to_string().contains("tok"), "{paired}");
        for address in ["http://127.0.0.1:1", &answered, &format!("{answered}/")] {
            assert!(
                context(Some(address.to_owned())).client().is_ok(),
                "{address}"
            );
        }
        assert!(context(Some("http://127.0.0.1:2".into())).client().is_err());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_socket_command_needs_no_token_store() {
        let context = Context {
            socket: Some(PathBuf::from("/nowhere/server.sock")),
            server: None,
            store: None,
        };
        assert!(context.clients().is_ok());
        let failure = context.secrets().expect_err("no store path");
        assert!(failure_message(failure).contains("no --store"));
    }

    #[test]
    fn a_refused_search_prints_its_status_and_code() {
        let failure = Failure::Client(ClientError::Refused {
            status: 400,
            code: ErrorCode::InvalidQuery,
            message: "the query has mistakes".into(),
            mistakes: vec![hoard_api::QueryMistake {
                start: 0,
                end: 1,
                reason: hoard_api::MistakeReason::MissingKey,
                unfinished: false,
            }],
            collection: None,
            tag: None,
        });
        let text = failure_message(failure);
        assert!(
            text.contains("400") && text.contains("InvalidQuery"),
            "{text}"
        );
        assert!(text.contains("MissingKey"), "{text}");
    }
}
