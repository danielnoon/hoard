//! The grid view-model: a place's children and items, loaded by position with the ones
//! on screen first, in an order kept per place on the device (docs/design/interaction.md,
//! "Grids"; docs/design/core.md, "Bindings").
//!
//! A grid is made for one library and place and does not follow a switch. Reads are
//! spawned on the core's runtime as they are wanted, at most two pages at a time, and
//! each answer carries the generation it was asked in, so one made before a reload or a
//! new order is dropped. The grid subscribes to the library's shared event stream and
//! reads again, or says the place may have changed, as [`data::react`] decides.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, Weak};

use hoard_api::{
    CollectionId, CollectionItemsQuery, CollectionsMove, CollectionsQuery, ErrorCode, Field,
    GridQuery, ItemId, JobHappened, Place as ApiPlace, SearchQuery, SearchScope, ServerEvent, Sort,
    TagId, TagsQuery,
};
use tokio::sync::{Notify, watch};

use crate::api::{ApiClient, ClientError, GridPlace};
use crate::events::{Connection, EventStream, Update};
use crate::libraries::Shared;
use crate::listener::{ListenerError, Listeners};
use crate::query::{QueryState, TextUnits};
use crate::route::Passed;
use crate::runtime::{Core, Task};
use crate::shell::{
    self, CollectionError, Filed, FilingError, Moved, PURGE, Place, ShellCollectionKind,
};
use crate::states::{self, SelectionChanged, StateError, answer_of};
use crate::viewer::ItemViewer;

mod data;
mod departed;
mod placing;
mod records;
mod search;
mod selection;
mod summary;

use data::{Data, Forget, Job, ListKind, Notice, PAGE, Reaction, react_to_reset, same_tiles};
use placing::{Ended, refused, unarranged};
pub use records::{
    ChildKind, EmptyKind, GridChild, GridError, GridFailure, GridItem, GridOrder, GridSearch,
    GridState, GridStatus, Held, ItemKind, PathStep, RecentSearch, Run, SearchAnswer, SearchView,
    SelectedSensitive, Selecting, SelectionSize, SelectionState, SelectionSummary,
    SelectionSummaryState, SortField, SortKind, SortValue, Step, SummaryField, Thumbnails, Tile,
};
use search::{MAX_QUERY, SearchJob, SearchOutcome, SearchRead};
pub use selection::Selected;
use selection::{AskedOf, RangeEnd, RangeRead, RangeReader};

/// Told the state when it is first watched and after each change. Called on a core
/// thread, one call at a time, never with a lock of the view-model held. A state may be
/// skipped when changes come quickly, but an older one never follows a newer. The tiles
/// are read with [`GridModel::tiles`] when `tiles_version` has risen.
#[uniffi::export(foreign)]
pub trait GridListener: Send + Sync {
    fn on_change(&self, state: GridState) -> Result<(), ListenerError>;
}

pub(crate) struct Inner {
    pub(crate) core: Arc<Core>,
    pub(crate) shared: Arc<Shared>,
    pub(crate) client: ApiClient,
    /// The library's id and the device it is used as.
    pub(crate) library: String,
    pub(crate) device: i64,
    utc_offset: i32,
    /// What positions in a query text count, as the app's strings do.
    units: TextUnits,
    data: Mutex<Data>,
    listeners: Listeners<dyn GridListener>,
    /// Wakes the notifier.
    wake: Notify,
    /// The model was dropped: no answer is kept and no read is started.
    stopped: AtomicBool,
    /// The version of the state, sent whenever it changes, and when a read fails: what a
    /// viewer follows.
    changes: watch::Sender<u64>,
    /// Counts the viewers opened, for their ids.
    next_viewer: AtomicU64,
}

/// What a viewer sees of a grid.
pub(crate) struct Peek {
    pub place: Place,
    /// `None` until known.
    pub children: Option<u64>,
    pub items: Option<u64>,
    /// Why the grid's first read failed.
    pub failure: Option<GridFailure>,
    /// The tile asked for, `Waiting` while it is not loaded; `None` while the children's
    /// count is not known.
    pub tile: Option<Tile>,
    /// The tile the grid will hold for the item once its last viewer is dropped.
    pub tile_after: Option<u64>,
    /// Why the read of the page holding the tile failed, until asked for again.
    pub tile_failure: Option<GridFailure>,
}

/// What a read of a page answered.
struct Answer {
    total: u64,
    until: Option<i64>,
    tiles: Vec<Tile>,
    /// The order in force and the place's default, for a list of items.
    orders: Option<(String, String)>,
    /// In the Trash, for someone who may empty it: it holds items they do not see.
    unseen: Option<bool>,
    /// A smart collection's query, by which these items were read.
    query: Option<String>,
}

impl Answer {
    /// Gives the tiles' requests the address now in use: another may have been chosen
    /// since they were made. Called with the grid's lock held, as [`Data::readdress`] is,
    /// so that no tile is missed by both.
    fn readdress(&mut self, client: &ApiClient) {
        for tile in &mut self.tiles {
            tile.readdress(client);
        }
    }
}

/// What a read of a collection or tag answered.
struct Info {
    name: String,
    path: Vec<PathStep>,
    kind: Option<ShellCollectionKind>,
    /// A smart collection's saved query.
    saved_query: Option<String>,
}

impl Inner {
    /// Changes the data, brings the state up to date with it, announces a change and
    /// reads what is now wanted.
    fn mutate<R>(self: &Arc<Self>, change: impl FnOnce(&mut Data) -> R) -> R {
        let (result, search) = {
            let mut data = self.data.lock().expect("grid lock");
            data.sees_sensitive = self.sees_sensitive();
            let before = data.state.clone();
            let result = change(&mut data);
            let search = data.read_again();
            data.follow_up();
            if data.state != before {
                data.version += 1;
                self.wake.notify_one();
                self.changes.send_replace(data.version);
            } else if data.nudge {
                self.changes.send_replace(data.version);
            }
            data.nudge = false;
            (result, search)
        };
        self.spawn_search(search);
        self.pump();
        result
    }

    /// Starts the reads the data wants.
    fn pump(self: &Arc<Self>) {
        if self.stopped.load(Ordering::SeqCst) {
            return;
        }
        let (generation, jobs, sort, range, summary) = {
            let mut data = self.data.lock().expect("grid lock");
            let jobs = data.plan();
            (
                data.generation,
                jobs,
                data.read_sort().as_ref().map(ToString::to_string),
                data.next_range(),
                data.next_summary(),
            )
        };
        for job in jobs {
            let inner = self.clone();
            let sort = sort.clone();
            self.core
                .spawn_detached(async move { inner.run(generation, job, sort).await });
        }
        if let Some(range) = range {
            let inner = self.clone();
            self.core
                .spawn_detached(async move { inner.run_range(range).await });
        }
        if let Some(read) = summary {
            self.core.spawn_detached(self.clone().run_summary(read));
        }
    }

    fn is_stopped(&self) -> bool {
        self.stopped.load(Ordering::SeqCst)
    }

    async fn run(self: Arc<Self>, generation: u64, job: Job, sort: Option<String>) {
        if self.stopped.load(Ordering::SeqCst) {
            return;
        }
        match job {
            Job::Info => {
                let info = self.read_info().await;
                if self.stopped.load(Ordering::SeqCst) {
                    return;
                }
                let forget = self.mutate(|data| {
                    if data.generation != generation {
                        return None;
                    }
                    data.info_answered(info)
                });
                self.forget(forget);
            }
            Job::Fields => {
                let fields = self.client.fields().await;
                if self.stopped.load(Ordering::SeqCst) {
                    return;
                }
                self.mutate(|data| {
                    if data.generation != generation {
                        return;
                    }
                    data.fields_answered(fields);
                });
            }
            Job::Page {
                list,
                page,
                until,
                offset,
                limit,
                departures,
            } => {
                let mut answer = self.read_page(list, (offset, limit), until, sort).await;
                if self.stopped.load(Ordering::SeqCst) {
                    return;
                }
                let forget = self.mutate(|data| {
                    if let Ok(answer) = &mut answer {
                        answer.readdress(&self.client);
                    }
                    data.answered((generation, departures), list, page, answer)
                });
                self.forget(forget);
            }
        }
    }

    /// Forgets what an answer said to of the kept order. Never under the grid's lock:
    /// the save writes a file. A failed save leaves the order, to be met again.
    fn forget(&self, forget: Option<Forget>) {
        let Some(forget) = forget else {
            return;
        };
        let only = match &forget {
            Forget::Order(order) => Some(order.as_str()),
            Forget::Any => None,
        };
        let _ = self
            .shared
            .kept
            .forget_order(&self.library, self.place(), only);
    }

    async fn read_info(&self) -> Result<Info, ClientError> {
        match self.place() {
            Place::Collection { id } => {
                let collection = self.client.collection(CollectionId(id)).await?;
                Ok(Info {
                    name: collection.name,
                    path: collection
                        .path
                        .into_iter()
                        .map(|step| PathStep {
                            id: step.id.0,
                            name: step.name,
                        })
                        .collect(),
                    kind: Some(collection.kind.into()),
                    saved_query: collection.query,
                })
            }
            Place::Tag { id } => {
                let tag = self.client.tag(TagId(id)).await?;
                Ok(Info {
                    name: tag.name,
                    path: tag
                        .path
                        .into_iter()
                        .map(|step| PathStep {
                            id: step.id.0,
                            name: step.name,
                        })
                        .collect(),
                    kind: None,
                    saved_query: None,
                })
            }
            _ => Err(ClientError::Internal {
                detail: "a place with nothing to read".to_owned(),
            }),
        }
    }

    /// Whether what is told of `library` is this grid's to hear.
    fn follows(&self, library: &(String, i64)) -> bool {
        !self.stopped.load(Ordering::SeqCst)
            && (library.0.as_str(), library.1) == (self.library.as_str(), self.device)
    }

    /// Whether the library shows this device sensitive items, as far as is known.
    fn sees_sensitive(&self) -> bool {
        (self.shared).sees_sensitive(&self.library, self.device)
    }

    fn place(&self) -> Place {
        self.data.lock().expect("grid lock").place()
    }

    /// What a viewer needs of the grid: the counts, why it failed if it did, and the
    /// tile at `position` among its items.
    pub(crate) fn peek(&self, position: Option<u64>) -> Peek {
        let data = self.data.lock().expect("grid lock");
        let children = data.state.children_count;
        Peek {
            place: data.state.place,
            children,
            items: data.state.item_count,
            failure: data.failure.clone(),
            tile: position
                .zip(children)
                .map(|(position, children)| data.tile_at(children + position)),
            tile_after: position.and_then(|position| data.tile_after(position)),
            tile_failure: position
                .and_then(|position| data.items.failed.get(&((position / PAGE) as u32)).cloned()),
        }
    }

    /// Counts a viewer in: while one is open on the grid, a notice made by this device
    /// does not reload it. The id is for `want` and `close_viewer`.
    pub(crate) fn open_viewer(self: &Arc<Self>) -> u64 {
        let id = self.next_viewer.fetch_add(1, Ordering::SeqCst);
        self.data.lock().expect("grid lock").viewers.insert(id);
        id
    }

    /// Counts a viewer out and forgets the tile it wanted; after the last, the grid
    /// catches up with what this device took out of it.
    pub(crate) fn close_viewer(self: &Arc<Self>, viewer: u64) {
        self.mutate(|data| data.close_viewer(viewer));
    }

    /// Asks for the tile at `tile` to be read for `viewer`, besides the ones shown and
    /// those other viewers want; `None` asks for nothing. A failed page is asked for
    /// again by [`Inner::retry_viewers`].
    pub(crate) fn want(self: &Arc<Self>, viewer: u64, tile: Option<u64>) {
        self.mutate(|data| match tile {
            Some(tile) => {
                if data.viewing.insert(viewer, tile) != Some(tile) {
                    data.children.failed.clear();
                    data.items.failed.clear();
                }
            }
            None => {
                data.viewing.remove(&viewer);
            }
        });
    }

    /// Lets the pages that failed be asked for again.
    pub(crate) fn retry_viewers(self: &Arc<Self>) {
        self.mutate(|data| {
            data.children.failed.clear();
            data.items.failed.clear();
        });
    }

    /// The state's versions, as they rise.
    pub(crate) fn changes(&self) -> watch::Receiver<u64> {
        self.changes.subscribe()
    }

    /// Reads the grid again, as [`GridModel::reload`] does.
    pub(crate) fn reload(self: &Arc<Self>) {
        let job = self.mutate(Data::reload);
        self.spawn_search(job);
    }

    async fn read_page(
        &self,
        list: ListKind,
        (offset, limit): (u32, u32),
        until: Option<i64>,
        sort: Option<String>,
    ) -> Result<Answer, ClientError> {
        let grid_query = |sort| GridQuery {
            offset,
            limit: Some(limit),
            sort,
            until,
            only: None,
        };
        let client = &self.client;
        let reading = self.data.lock().expect("grid lock").reading.clone();
        if let (ListKind::Items, Some(read)) = (list, reading) {
            let range = client
                .search(SearchQuery {
                    q: read.q,
                    scope: read.scope,
                    utc_offset: self.utc_offset.clamp(-1080, 1080),
                    sort,
                    offset,
                    limit: Some(limit),
                    until,
                    only: None,
                })
                .await?;
            return items_answer(range, client);
        }
        match (list, self.place()) {
            (ListKind::Items, place @ (Place::All | Place::Inbox | Place::Trash)) => {
                let place = match place {
                    Place::All => GridPlace::All,
                    Place::Inbox => GridPlace::Inbox,
                    _ => GridPlace::Trash,
                };
                items_answer(client.grid(place, grid_query(sort)).await?, client)
            }
            (ListKind::Items, Place::Tag { id }) => {
                items_answer(client.tag_items(TagId(id), grid_query(sort)).await?, client)
            }
            (ListKind::Items, Place::Collection { id }) => items_answer(
                client
                    .collection_items(
                        CollectionId(id),
                        CollectionItemsQuery {
                            offset,
                            limit: Some(limit),
                            sort,
                            until,
                            utc_offset: self.utc_offset.clamp(-1080, 1080),
                            only: None,
                        },
                    )
                    .await?,
                client,
            ),
            (ListKind::Children, place @ (Place::Collections | Place::Collection { .. })) => {
                let range = client
                    .collections(CollectionsQuery {
                        parent: match place {
                            Place::Collection { id } => Some(CollectionId(id)),
                            _ => None,
                        },
                        offset,
                        limit,
                        until,
                    })
                    .await?;
                Ok(Answer {
                    total: range.total,
                    until: range.until,
                    tiles: range
                        .collections
                        .into_iter()
                        .map(|c| Tile::Child {
                            child: GridChild {
                                id: c.id.0,
                                name: c.name,
                                kind: c.kind.into(),
                                item_count: c.item_count,
                            },
                        })
                        .collect(),
                    orders: None,
                    unseen: None,
                    query: None,
                })
            }
            (ListKind::Children, place @ (Place::Tags | Place::Tag { .. })) => {
                let range = client
                    .tags(TagsQuery {
                        parent: match place {
                            Place::Tag { id } => Some(TagId(id)),
                            _ => None,
                        },
                        text: None,
                        offset,
                        limit,
                        until,
                    })
                    .await?;
                Ok(Answer {
                    total: range.total,
                    until: range.until,
                    tiles: range
                        .tags
                        .into_iter()
                        .map(|t| Tile::Child {
                            child: GridChild {
                                id: t.id.0,
                                name: t.name,
                                kind: ChildKind::Tag,
                                item_count: Some(t.item_count),
                            },
                        })
                        .collect(),
                    orders: None,
                    unseen: None,
                    query: None,
                })
            }
            _ => Err(ClientError::Internal {
                detail: "a list the place does not have".to_owned(),
            }),
        }
    }

    /// What reads the items of a range, in this grid's place.
    fn reader(&self, place: Place) -> RangeReader {
        RangeReader {
            client: self.client.clone(),
            place,
            utc_offset: self.utc_offset.clamp(-1080, 1080),
        }
    }

    /// Reads the items of a range of the selection, for as long as something waits for it.
    async fn run_range(self: Arc<Self>, range: Weak<RangeRead>) {
        let stopped = || self.stopped.load(Ordering::SeqCst);
        let end = self.reader(self.place()).read(&range, stopped).await;
        if !stopped() {
            self.mutate(|data| data.range_read(&range, end));
        }
    }

    /// A command over what was selected has read a range itself, or given it up.
    fn range_settled(self: &Arc<Self>, read: &Arc<RangeRead>, end: RangeEnd) {
        if !self.stopped.load(Ordering::SeqCst) {
            self.mutate(|data| data.range_ended(read, end));
        }
    }

    /// Takes a reorder of the grid's items by hand: the loaded ones at `moved`, in order,
    /// are shown at `target`, where that is known, and those `items` gives are sent. Called
    /// with the grid's lock held, so that reorders are sent in the order they are shown.
    fn reorder(
        self: &Arc<Self>,
        data: &mut Data,
        (moved, target): (&[u64], Option<u64>),
        (collection, to): (i64, shell::MoveItems),
        items: impl Future<Output = Result<Vec<ItemId>, StateError>> + Send + 'static,
    ) -> states::Answer<Filed, FilingError> {
        let mut taken = self.take_reorder(data, ListKind::Items, moved, target);
        let library = (self.library.clone(), self.device);
        let (states, client) = (self.shared.states.clone(), self.client.clone());
        let told = library.clone();
        self.shared
            .states
            .take_over(&self.core, library, async move {
                let done = match items.await {
                    Ok(items) => {
                        let sent = shell::reorder(&states, told, client, collection, items, to);
                        let done = sent.await;
                        taken.end = match &done {
                            Err(FilingError::NoAnswer { .. }) => Ended::NoAnswer,
                            _ => Ended::Answered,
                        };
                        done
                    }
                    Err(error) => {
                        taken.end = Ended::NotSent;
                        Err(error.into())
                    }
                };
                // Before the call is answered.
                drop(taken);
                done
            })
    }

    /// Shows a reorder of the tiles of `kind`, and gives what tells the grid how it ended.
    fn take_reorder(
        self: &Arc<Self>,
        data: &mut Data,
        kind: ListKind,
        moved: &[u64],
        target: Option<u64>,
    ) -> Reorder {
        data.reorder_taken(kind, moved, target);
        Reorder {
            grid: Arc::downgrade(self),
            kind,
            end: Ended::Failed,
        }
    }

    fn place_items(
        self: &Arc<Self>,
        of: Arc<Selected>,
        before: Option<u64>,
        out_of: Option<i64>,
    ) -> Result<states::Answer<Filed, FilingError>, FilingError> {
        let library = (self.library.clone(), self.device);
        self.mutate(|data| {
            let into = data.placeable()?;
            let before = before.map(|at| data.item_at(at)).transpose()?;
            if of.library().0 != library {
                return Err(refused("the selection is of another library"));
            }
            if of.is_everything() {
                return Err(refused("everything is selected"));
            }
            if out_of == Some(into) {
                return Err(refused("it is the collection they are put in"));
            }
            if of.too_many() {
                return Err(FilingError::TooMany);
            }
            let item = before.map(|(_, item)| item);
            if of.made_in(data.place()) {
                if out_of.is_some() {
                    return Err(refused("the items are of this collection"));
                }
                let moved = data.loaded_of(|item| of.names(item));
                let target = before.map(|(at, _)| at).or(data.items.total);
                let to = shell::MoveItems::Before(item);
                let items = async move { of.items().await };
                return Ok(self.reorder(data, (&moved, target), (into, to), items));
            }
            let (states, client) = (self.shared.states.clone(), self.client.clone());
            let (told, grid) = (library.clone(), Arc::downgrade(self));
            let taken = self
                .shared
                .states
                .take_over(&self.core, library, async move {
                    let done = shell::file_before(&states, told, client, &of, into, out_of, item);
                    let done = done.await;
                    if matches!(done, Err(FilingError::NoAnswer { .. }))
                        && let Some(grid) = grid.upgrade()
                    {
                        // The library may have made it, which only its own order shows.
                        grid.mutate(|data| data.state.may_have_changed |= data.shows_own_order());
                    }
                    done
                });
            Ok(taken)
        })
    }

    fn step_items(
        self: &Arc<Self>,
        position: u64,
        step: Step,
    ) -> Result<states::Answer<Filed, FilingError>, FilingError> {
        let place = self.place();
        self.mutate(|data| {
            let collection = data.placeable()?;
            if data.selecting() == Selecting::Collections {
                return Err(refused("collections are selected"));
            }
            if data.selects_everything() {
                return Err(refused("everything is selected"));
            }
            let to = (collection, shell::MoveItems::Step(step));
            let Some(names) = data.selected() else {
                let (at, item) = data.item_at(position)?;
                let target = data.step_target(ListKind::Items, &[at], true, step);
                let items = std::future::ready(Ok(vec![item]));
                return Ok(self.reorder(data, (&[at], target), to, items));
            };
            let of = Selected::new(names, self, place);
            if of.too_many() {
                return Err(FilingError::TooMany);
            }
            let moved = data.loaded_of(|item| of.names(item));
            let target = data.step_target(
                ListKind::Items,
                &moved,
                of.known() == Some(moved.len()),
                step,
            );
            let items = async move { of.items().await };
            Ok(self.reorder(data, (&moved, target), to, items))
        })
    }

    /// Takes a move of the place's child collections, by the rules of `reorder`: the
    /// loaded ones at `moved`, in order, are shown at `target`, and `request` is sent.
    fn arrange(
        self: &Arc<Self>,
        data: &mut Data,
        (moved, target): (&[u64], Option<u64>),
        request: CollectionsMove,
    ) -> states::Answer<Moved, CollectionError> {
        let mut taken = self.take_reorder(data, ListKind::Children, moved, target);
        let library = (self.library.clone(), self.device);
        let (made, client) = (library.clone(), self.client.clone());
        self.shared
            .states
            .take_over(&self.core, library, async move {
                let done = shell::move_many(&client, request).await;
                taken.end = match &done {
                    Err(CollectionError::NoAnswer { .. }) => Ended::NoAnswer,
                    // Nothing changed, as far as the library says.
                    Ok(was) if was.is_empty() => Ended::Answered,
                    // Those brought from elsewhere show with the reload.
                    _ => Ended::Reload,
                };
                // Before the call is answered.
                drop(taken);
                done.map(|was| Moved::new(made, client, was))
            })
    }

    fn place_children(
        self: &Arc<Self>,
        collections: Vec<i64>,
        before: Option<u64>,
    ) -> Result<states::Answer<Moved, CollectionError>, CollectionError> {
        self.mutate(|data| {
            let parent = data.arrangeable()?;
            let sibling = before.map(|at| data.child_at(at)).transpose()?;
            let moved = data.loaded_children(&collections);
            let target = before.or(data.children.total);
            let request = CollectionsMove {
                collections: Some(collections.into_iter().map(CollectionId).collect()),
                parent: Some(parent.map(CollectionId)),
                before: sibling.map(CollectionId),
                keep: true,
                ..CollectionsMove::default()
            };
            Ok(self.arrange(data, (&moved, target), request))
        })
    }

    fn step_children(
        self: &Arc<Self>,
        position: u64,
        step: Step,
    ) -> Result<states::Answer<Moved, CollectionError>, CollectionError> {
        self.mutate(|data| {
            let parent = data.arrangeable()?;
            let (collections, moved) = match data.selecting() {
                Selecting::Items => return Err(unarranged("items are selected")),
                Selecting::Collections if data.is_asking_for_collections() => {
                    return Err(unarranged("tiles to be selected are still being read"));
                }
                Selecting::Collections => {
                    let selected = data.selected_collections();
                    let moved = data.loaded_children(&selected);
                    (selected, moved)
                }
                Selecting::Nothing => (vec![data.child_at(position)?], vec![position]),
            };
            let all = moved.len() == collections.len();
            let target = data.step_target(ListKind::Children, &moved, all, step);
            let request = CollectionsMove {
                collections: Some(collections.into_iter().map(CollectionId).collect()),
                parent: Some(parent.map(CollectionId)),
                keep: true,
                to: Some(step.into()),
                ..CollectionsMove::default()
            };
            Ok(self.arrange(data, (&moved, target), request))
        })
    }

    /// Reads the search set again from its first read, apart from the generation; what
    /// is on screen stays until it answers. Nothing is read where its text is not good.
    fn start_search(self: &Arc<Self>) {
        let job = self.mutate(Data::begin_search_read);
        self.spawn_search(job);
    }

    fn spawn_search(self: &Arc<Self>, job: Option<SearchJob>) {
        if let Some(job) = job {
            let inner = self.clone();
            self.core
                .spawn_detached(async move { inner.run_search(job).await });
        }
    }

    async fn run_search(self: Arc<Self>, job: SearchJob) {
        let seq = job.seq;
        let sent = RecentSearch {
            text: job.text.clone(),
            place: job.place,
            everywhere: job.everywhere,
        };
        let (mut outcome, learned) = self.search_first(job).await;
        // A text the library refused is no search to come back to, whatever was done
        // since: it is dropped even where the grid is gone, and before the state says it
        // was refused, so that the list is right when it does.
        let refused = matches!(outcome, SearchOutcome::Check(_));
        if refused {
            self.drop_search(&sent);
        }
        if self.stopped.load(Ordering::SeqCst) {
            return;
        }
        self.mutate(|data| {
            if let Some((kind, saved)) = learned {
                data.learn_collection(kind, saved);
            }
            if let SearchOutcome::Found(_, answer) = &mut outcome {
                answer.readdress(&self.client);
            }
            data.search_answered(seq, outcome);
        });
        // Again, for a `keep_search` that saved in between.
        if refused {
            self.drop_search(&sent);
        }
    }

    /// Drops a search the library refused from the recent ones. A failed save leaves it
    /// there.
    fn drop_search(&self, search: &RecentSearch) {
        let _ = self.shared.kept.drop_search(&self.library, search);
    }

    /// The first page of a search, with the query and scope it is read with.
    async fn search_first(
        &self,
        job: SearchJob,
    ) -> (SearchOutcome, Option<(ShellCollectionKind, Option<String>)>) {
        let mut learned = None;
        let outcome = self.search_page(job, &mut learned).await;
        (outcome, learned)
    }

    /// As [`Inner::search_first`]; `learned` is what had to be read of the place.
    async fn search_page(
        &self,
        job: SearchJob,
        learned: &mut Option<(ShellCollectionKind, Option<String>)>,
    ) -> SearchOutcome {
        let SearchJob {
            place,
            text,
            everywhere,
            scoped,
            sort,
            kind,
            saved,
            ..
        } = job;
        let mut composed = None;
        let scope = match place {
            Place::Inbox if !everywhere => SearchScope::Inbox,
            Place::Tag { id } if !everywhere => SearchScope::Tag(TagId(id)),
            Place::Collection { id } if !everywhere => {
                let (kind, saved) = match kind {
                    Some(kind) => (kind, saved),
                    None => match self.client.collection(CollectionId(id)).await {
                        Ok(collection) => {
                            let kind: ShellCollectionKind = collection.kind.into();
                            *learned = Some((kind, collection.query.clone()));
                            (kind, collection.query)
                        }
                        Err(error) => return SearchOutcome::Failed(error.into()),
                    },
                };
                if kind == ShellCollectionKind::Smart {
                    // The server has no scope for a smart collection: its saved query
                    // is part of the query sent.
                    composed = Some(search::compose(&saved.unwrap_or_default(), &text));
                    SearchScope::All
                } else {
                    SearchScope::Collection(CollectionId(id))
                }
            }
            _ => SearchScope::All,
        };
        let q = composed
            .as_ref()
            .map_or_else(|| text.clone(), |c| c.q.clone());
        if q.len() > MAX_QUERY {
            return SearchOutcome::Check(search::too_long(self.units, &text));
        }
        let query = SearchQuery {
            q: q.clone(),
            scope,
            utc_offset: self.utc_offset.clamp(-1080, 1080),
            sort: Some(sort.to_string()),
            offset: 0,
            limit: Some(PAGE as u32),
            until: None,
            only: None,
        };
        match self.client.search(query).await {
            Ok(range) => match items_answer(range, &self.client) {
                Ok(answer) => SearchOutcome::Found(
                    SearchRead {
                        q,
                        scope,
                        scoped,
                        sort,
                    },
                    answer,
                ),
                Err(error) => SearchOutcome::Failed(error.into()),
            },
            Err(error) => {
                if let ClientError::Refused {
                    code: ErrorCode::InvalidQuery,
                    mistakes,
                    ..
                } = &error
                {
                    match search::refusal(self.units, &text, composed.as_ref(), mistakes) {
                        Some(Ok(check)) => return SearchOutcome::Check(check),
                        Some(Err(failure)) => return SearchOutcome::Failed(failure),
                        None => {}
                    }
                }
                SearchOutcome::Failed(error.into())
            }
        }
    }

    /// Tells the listeners, one call at a time, for as long as the model lives.
    async fn announce(self: Arc<Self>) {
        loop {
            self.wake.notified().await;
            let (version, state) = {
                let data = self.data.lock().expect("grid lock");
                (data.version, data.state.clone())
            };
            self.listeners
                .notify(version, |listener| listener.on_change(state.clone()));
        }
    }

    /// What a notice of changed items asks, done.
    fn items_changed(self: &Arc<Self>, items: &[ItemId], places: &[ApiPlace], device: Option<i64>) {
        self.mutate(|data| {
            // In whichever place: one picked by hand may have left the grid's.
            data.summary_stale();
            data.items_changed(items, places, device, self.device);
        });
    }

    /// What a notice that names no items asks, done.
    fn notice_changed(self: &Arc<Self>, notice: Notice, device: Option<i64>) {
        self.mutate(|data| {
            match notice {
                // The account says which items this device sees.
                Notice::Tags | Notice::Me => data.summary_stale(),
                Notice::Fields => data.summary_fields_stale(),
                Notice::Collections => {}
            }
            let reaction = data.react_to_notice(notice, device, self.device);
            data.note_notice_during_search(notice, device, self.device);
            data.apply(reaction, None);
        });
    }
}

/// A reorder by hand that is out, which tells its grid how it ended when it is dropped.
struct Reorder {
    grid: Weak<Inner>,
    kind: ListKind,
    end: Ended,
}

impl Drop for Reorder {
    fn drop(&mut self) {
        if let Some(grid) = self.grid.upgrade() {
            // It may be unwinding already: a second panic would end the app.
            let _ = catch_unwind(AssertUnwindSafe(|| {
                grid.mutate(|data| data.reorder_ended(self.kind, self.end));
            }));
        }
    }
}

impl states::Observer for Inner {
    fn taken(self: Arc<Self>, library: &(String, i64), item: ItemId, change: states::Change) {
        if self.follows(library) {
            let mut data = self.data.lock().expect("grid lock");
            data.sees_sensitive = self.sees_sensitive();
            data.command_taken(item, change);
        }
    }

    fn selection_answered(
        self: Arc<Self>,
        library: &(String, i64),
        change: states::Change,
        result: &Result<SelectionChanged, StateError>,
    ) {
        if self.follows(library) {
            self.mutate(|data| data.selection_answered(change, result));
        }
    }

    fn selection_edited(self: Arc<Self>, library: &(String, i64), done: Option<&SelectionChanged>) {
        if self.follows(library) {
            self.mutate(|data| data.selection_edited(done));
        }
    }

    fn item_edited(self: Arc<Self>, library: &(String, i64)) {
        if self.follows(library) {
            self.mutate(Data::summary_edited);
        }
    }

    fn answered(
        self: Arc<Self>,
        library: &(String, i64),
        item: ItemId,
        change: states::Change,
        result: &Result<(), StateError>,
    ) {
        if self.follows(library) {
            self.mutate(|data| data.command_answered(item, change, result));
        }
    }
}

impl Data {
    /// The event stream says it is `Connected`.
    fn connected(&mut self) {
        self.connects += 1;
    }

    /// Reads again what got no answer, once the stream has been heard to be `Connected`
    /// since that read began: a place that has shown nothing, or a search's first read,
    /// which is returned to be made. A read still out waits for its answer, and one that
    /// failed for another reason is left.
    fn read_again(&mut self) -> Option<SearchJob> {
        if self.failure != Some(GridFailure::NoAnswer) {
            return None;
        }
        if self.failure_is_search {
            let good = (self.state.search.as_ref())
                .is_some_and(|view| view.check.state == QueryState::Good);
            if good && self.connects != self.connects_at_search {
                return self.begin_search_read();
            }
        } else if !self.answered && self.connects != self.connects_at_read {
            self.begin_generation(true);
        }
        None
    }

    /// Begins the reload that waited for the first reads, once they have answered or
    /// failed, and brings the state up to date: what follows every change.
    fn follow_up(&mut self) {
        if self.reload_pending && !self.learning() && !self.placing.waits() {
            self.begin_generation_keeping_failure(true);
        }
        self.derive();
    }

    /// Asks for the pages to be read again with the same snapshot. A page whose read is
    /// already out may have been read before this change, so it is read once more after
    /// that read answers.
    fn ask_refresh(&mut self, pages: impl IntoIterator<Item = u32>) {
        for page in pages {
            if self.items.in_flight.contains(&page) {
                self.refresh_again.insert(page);
            } else {
                self.refresh.insert(page);
            }
        }
    }

    /// Does what a reaction to a notice asks; `holding` is the pages the notice's items
    /// are loaded in, if all are.
    fn apply(&mut self, reaction: Reaction, holding: Option<std::collections::BTreeSet<u32>>) {
        match reaction {
            Reaction::Ignore => {}
            // With a viewer open nothing moves: this device's change is met as another's.
            Reaction::ReloadNow if !self.viewers.is_empty() => {
                self.state.may_have_changed = true;
            }
            // Nor while a reorder by hand is out, whose end reads the grid again.
            Reaction::ReloadNow if self.placing.waits() => self.reload_pending = true,
            // While the first reads are out, one more reload waits for them.
            Reaction::ReloadNow if self.learning() => self.reload_pending = true,
            Reaction::ReloadNow => self.begin_generation_keeping_failure(true),
            Reaction::RefreshLoaded => {
                if let Some(pages) = holding {
                    self.ask_refresh(pages);
                }
            }
            Reaction::MayHaveChanged => self.state.may_have_changed = true,
        }
    }

    /// Takes the answer of this generation's read of the place.
    fn info_answered(&mut self, info: Result<Info, ClientError>) -> Option<Forget> {
        self.info = data::Step::Done;
        match info {
            Ok(info) => {
                self.state.name = Some(info.name);
                self.state.path = info.path;
                if let Some(kind) = info.kind {
                    self.learn_collection(kind, info.saved_query);
                }
                self.note_everything();
                None
            }
            Err(error) => {
                let forget = self.gone(&error);
                self.place_stale = true;
                self.failure = Some(error.into());
                forget
            }
        }
    }

    /// Takes the answer of this generation's read of the fields. The built-in keys stay
    /// if they could not be read.
    fn fields_answered(&mut self, fields: Result<Vec<Field>, ClientError>) {
        self.fields = data::Step::Done;
        match fields {
            Ok(fields) => self.state.sortable = records::sortable(&fields),
            Err(_) => self.place_stale = true,
        }
    }

    /// Takes the order the app set and reads in it: the lists alone while what is held
    /// of the place and the fields is known to be right, else everything. A generation
    /// also clears a failure, a reload waiting and `may_have_changed`, which only
    /// reading everything again earns.
    fn install_order(&mut self, order: GridOrder) {
        self.requested = Some(Sort::from(order.clone()));
        self.just_set = true;
        self.state.order = Some(order);
        if self.failure.is_none()
            && !self.reload_pending
            && !self.state.may_have_changed
            && !self.place_stale
        {
            self.begin_generation_keeping_place(false);
        } else {
            self.begin_generation(false);
        }
    }

    /// What `error`, of a read of the place or a list of it, says of the place's kept
    /// order: a collection or tag that is not found is gone.
    fn gone(&self, error: &ClientError) -> Option<Forget> {
        let gone = matches!(
            error,
            ClientError::Refused {
                status: 404,
                code: ErrorCode::NotFound,
                ..
            }
        );
        (gone
            && self.reading.is_none()
            && matches!(self.place(), Place::Collection { .. } | Place::Tag { .. }))
        .then_some(Forget::Any)
    }

    /// Where `error` refuses the kept order the items' first read asked for, drops it
    /// and reads everything again in the place's default order. An order just set is
    /// left: its refusal is the app's to hear.
    fn drop_refused_order(&mut self, error: &ClientError) -> Option<Forget> {
        let refused = matches!(
            error,
            ClientError::Refused {
                status: 400,
                code: ErrorCode::InvalidRequest,
                ..
            }
        );
        if !refused || self.reading.is_some() || self.just_set {
            return None;
        }
        let order = self.requested.take()?;
        self.state.order = None;
        // A reload the app asked for goes on in the new generation.
        let refreshing = self.state.refreshing;
        self.begin_generation_keeping_failure(false);
        self.state.refreshing = refreshing;
        Some(Forget::Order(order.to_string()))
    }

    /// Takes the answer of a read of a page, unless it was asked in an earlier
    /// generation, or its items would be laid off their places: `asked` is the
    /// generation and the count of departures it was asked for at.
    fn answered(
        &mut self,
        asked: (u64, u64),
        kind: ListKind,
        page: u32,
        answer: Result<Answer, ClientError>,
    ) -> Option<Forget> {
        if self.generation != asked.0 {
            self.orphans = self.orphans.saturating_sub(1);
            return None;
        }
        self.list_mut(kind).in_flight.remove(&page);
        // A page of children of this generation is read again for its counts alone. With
        // its answer, whatever that is, it has been, unless items changed meanwhile.
        let again = kind == ListKind::Children && self.children_again.remove(&page);
        let recounting = kind == ListKind::Children
            && !self.placing.waits()
            && self.children.pages.get_mut(&page).is_some_and(|held| {
                held.fresh = held.placed && !again;
                held.placed
            });
        // A page to read again that was evicted meanwhile is read as any other.
        let watched = !self.viewers.is_empty();
        let loaded = kind == ListKind::Items && self.items.pages.contains_key(&page);
        let asked_again = kind == ListKind::Items && self.refresh.remove(&page);
        let refreshing = asked_again && loaded;
        // A page evicted meanwhile is not loaded, and is not read again; under a viewer it
        // may be where an item that departed is back.
        if kind == ListKind::Items && self.refresh_again.remove(&page) && (loaded || watched) {
            self.refresh.insert(page);
        }
        if self.placing.waits() {
            // Asked for before a reorder by hand: read again once that is answered.
            if refreshing {
                self.refresh.insert(page);
            }
            return None;
        }
        let answer = match answer {
            Ok(answer) => answer,
            Err(error) => {
                if kind == ListKind::Items
                    && !self.items.learned
                    && let Some(forget) = self.drop_refused_order(&error)
                {
                    return Some(forget);
                }
                let forget = self.gone(&error);
                // The read that learns the count fails the grid; a later one leaves its
                // tiles waiting.
                if self.list_mut(kind).learned {
                    if refreshing || recounting {
                        // The change it was to read is not shown.
                        self.state.may_have_changed = true;
                    } else {
                        self.list_mut(kind).failed.insert(page, error.into());
                        self.nudge = true;
                    }
                } else {
                    self.failure = Some(error.into());
                }
                return forget;
            }
        };
        let first_read = !self.list_mut(kind).learned;
        if kind == ListKind::Items {
            // Asked for again: at once where it was asked for at another offset, or shows
            // that the departed are elsewhere, and in doubt after the next answer to a
            // command.
            let misplaced = asked.1 != self.departures;
            if misplaced || self.in_doubt(answer.total) || self.regroup(&answer) {
                if refreshing || (asked_again && watched) {
                    self.refresh.insert(page);
                }
                if asked.1 == self.departures {
                    self.held.insert(page);
                }
                return None;
            }
        }
        if kind == ListKind::Items && self.reading.is_none() {
            self.just_set = false;
        }
        if kind == ListKind::Items {
            self.state.unseen = answer.unseen == Some(true);
        }
        if kind == ListKind::Items && !first_read && watched {
            self.range_answered(page, answer);
            return None;
        }
        // The count the library is to answer.
        let expected = match kind {
            ListKind::Children => self.children.total,
            ListKind::Items => self.library_total(),
        };
        let mut changed = false;
        if first_read
            && kind == ListKind::Children
            && expected.is_some_and(|expected| expected != answer.total)
        {
            // Those asked for since the generation began were of another list.
            self.give_up_children();
        }
        if first_read {
            let departed = match kind {
                ListKind::Children => 0,
                ListKind::Items => self.departed.len() as u64,
            };
            let list = self.list_mut(kind);
            list.learned = true;
            list.until = answer.until;
            list.total = Some(answer.total + departed);
            if let Some((sort, default)) = &answer.orders {
                let parse = |text: &str| text.parse::<Sort>().ok().map(GridOrder::from);
                if let Some(order) = parse(sort) {
                    self.state.order = Some(order);
                }
                self.state.default_order = parse(default);
            }
            if kind == ListKind::Items {
                self.asked_of = Some(AskedOf {
                    search: self.reading.clone(),
                    sort: (answer.orders.as_ref()).map(|(sort, _)| sort.clone()),
                    until: answer.until,
                    query: answer.query,
                });
                self.note_everything();
            }
            changed |= self.drop_stale(kind);
        } else if expected != Some(answer.total) {
            // The place changed under the snapshot: what is on screen stays.
            self.state.may_have_changed = true;
            self.list_mut(kind).shifted = true;
        }
        let tiles = match kind {
            ListKind::Children => answer.tiles,
            ListKind::Items => self.lay(page, answer.tiles),
        };
        if (refreshing || recounting) && !first_read {
            // A refreshed page changes in place only if nothing moved.
            let same = self.list_mut(kind).pages.get(&page).is_some_and(|old| {
                same_tiles(&old.tiles, &tiles) && expected == Some(answer.total)
            });
            if same {
                changed |= self.store(kind, page, tiles);
            } else {
                self.state.may_have_changed = true;
            }
        } else if tiles.is_empty() {
            self.list_mut(kind).failed.insert(
                page,
                GridFailure::Failed {
                    detail: "the page had no tiles".to_owned(),
                },
            );
            self.nudge = true;
        } else {
            if kind == ListKind::Items {
                self.note_read(page, first_read || expected == Some(answer.total));
            }
            changed |= self.store(kind, page, tiles);
        }
        if kind == ListKind::Items {
            changed |= self.evict();
        }
        if again && let Some(loaded) = self.children.pages.get_mut(&page) {
            loaded.fresh = false;
        }
        if changed {
            self.state.tiles_version += 1;
        }
        None
    }
}

fn items_answer(range: hoard_api::GridRange, client: &ApiClient) -> Result<Answer, ClientError> {
    Ok(Answer {
        total: range.total,
        until: range.until,
        unseen: range.unseen,
        query: range.query,
        tiles: range
            .items
            .into_iter()
            .map(|item| Tile::Item {
                item: GridItem::from_api(item, client),
            })
            .collect(),
        orders: Some((range.sort, range.default_sort)),
    })
}

/// Reads the shared event stream for as long as the grid lives, holding its share of it.
async fn follow_events(
    inner: Arc<Inner>,
    stream: Arc<EventStream>,
    mut updates: crate::events::Subscription,
) {
    while let Some(update) = updates.next().await {
        match update {
            Update::Event(ServerEvent::ItemsChanged {
                items,
                places,
                device,
                ..
            }) => inner.items_changed(&items, &places, device),
            Update::Event(ServerEvent::TagsChanged { device }) => {
                inner.notice_changed(Notice::Tags, device)
            }
            Update::Event(ServerEvent::CollectionsChanged { device }) => {
                inner.notice_changed(Notice::Collections, device)
            }
            Update::Event(ServerEvent::FieldsChanged { device }) => {
                inner.notice_changed(Notice::Fields, device)
            }
            Update::Event(ServerEvent::MeChanged { device }) => {
                inner.notice_changed(Notice::Me, device)
            }
            Update::Event(ServerEvent::Job { kind, happened, .. })
                if kind == PURGE
                    && matches!(
                        happened,
                        JobHappened::Succeeded | JobHappened::Failed { .. }
                    ) =>
            {
                inner.mutate(Data::purge_ended)
            }
            Update::Connection(Connection::Connected) => inner.mutate(Data::connected),
            Update::Event(ServerEvent::Reset) => inner.mutate(|data| {
                data.summary_fields_stale();
                if react_to_reset() == Reaction::MayHaveChanged {
                    data.state.may_have_changed = true;
                }
            }),
            _ => {}
        }
    }
    // The stream ended for good; keep the share until the grid goes.
    let _keep = stream;
    std::future::pending::<()>().await;
}

/// Gives the thumbnails held the address in use, with the token, as one is chosen, and
/// takes the token off them as it falls out of use.
async fn follow_address(inner: Arc<Inner>, mut chosen: watch::Receiver<Option<Passed>>) {
    while chosen.changed().await.is_ok() {
        inner.mutate(|data| data.readdress(&inner.client));
    }
}

/// The grid view-model of one place.
#[derive(uniffi::Object)]
pub struct GridModel {
    // Stop the tasks when the model is dropped, before the runtime goes.
    _announcer: Task,
    _events: Task,
    _address: Option<Task>,
    inner: Arc<Inner>,
}

impl GridModel {
    pub(crate) fn new(
        core: Arc<Core>,
        shared: Arc<Shared>,
        library: String,
        device: i64,
        client: ApiClient,
        place: Place,
        // Where the device is, and the unit of the positions in a query text.
        (utc_offset, units): (i32, TextUnits),
    ) -> Arc<GridModel> {
        let requested = shared
            .kept
            .order(&library, place)
            .and_then(|text| text.parse::<Sort>().ok());
        let (stream, updates) =
            shared
                .streams
                .subscribe(&core, (library.clone(), device), client.clone());
        let inner = Arc::new(Inner {
            core: core.clone(),
            shared,
            client,
            library,
            device,
            utc_offset,
            units,
            data: Mutex::new(Data::new(place, requested)),
            listeners: Listeners::default(),
            wake: Notify::new(),
            stopped: AtomicBool::new(false),
            changes: watch::channel(0).0,
            next_viewer: AtomicU64::new(1),
        });
        // Before any viewer of it: a viewer told of an answer finds the grid told too.
        let observer: Weak<Inner> = Arc::downgrade(&inner);
        inner.shared.states.observe(observer);
        let announcer = core.spawn(inner.clone().announce());
        let events = core.spawn(follow_events(inner.clone(), stream, updates));
        // Watched before a tile is read, so that no later choice is missed.
        let address = inner
            .client
            .watch_address()
            .map(|chosen| core.spawn(follow_address(inner.clone(), chosen)));
        inner.pump();
        Arc::new(GridModel {
            _announcer: announcer,
            _events: events,
            _address: address,
            inner,
        })
    }
}

fn saving(error: std::io::Error) -> GridError {
    GridError::Failed {
        detail: format!("what the device keeps could not be saved: {error}"),
    }
}

impl Drop for GridModel {
    fn drop(&mut self) {
        self.inner.stopped.store(true, Ordering::SeqCst);
    }
}

#[uniffi::export]
impl GridModel {
    pub fn state(&self) -> GridState {
        self.inner.data.lock().expect("grid lock").state.clone()
    }

    /// Calls `listener` with the current state, then with each change. The id stops it.
    pub fn watch(&self, listener: Arc<dyn GridListener>) -> u64 {
        let id = self.inner.listeners.add(listener);
        self.inner.wake.notify_one();
        id
    }

    pub fn unwatch(&self, id: u64) {
        self.inner.listeners.remove(id);
    }

    /// Says which tiles are on screen: `count` of them from position `first`. Tiles are
    /// one space, the children first and then the items. The pages they are in are read
    /// first, then those beside.
    pub fn show(&self, first: u64, count: u64) {
        self.inner.mutate(|data| {
            data.shown = Some((first, count));
            data.children.failed.clear();
            data.items.failed.clear();
        });
    }

    /// The tiles from position `first`, at most `count`, from what is loaded: `Waiting`
    /// where not, and fewer than `count` past the end.
    pub fn tiles(&self, first: u64, count: u64) -> Vec<Tile> {
        self.inner
            .data
            .lock()
            .expect("grid lock")
            .tiles(first, count)
    }

    /// A viewer of the item at `tile`, a position in the one space the tiles are; a tile
    /// that is a child or past the end opens at the item nearest after it. The viewer
    /// follows this grid, which it asks to read the tiles it needs: keep the model for
    /// as long as the viewer is used.
    pub fn open(&self, tile: u64) -> Arc<ItemViewer> {
        ItemViewer::over(self.inner.clone(), tile)
    }

    /// Orders the grid, keeps the order for this place on this device, and reads again
    /// in it.
    pub fn set_order(&self, order: GridOrder) -> Result<(), GridError> {
        let (place, searching) = {
            let data = self.inner.data.lock().expect("grid lock");
            let state = &data.state;
            let offered = match &order {
                GridOrder::Collection => state.own_order,
                GridOrder::Trashed { .. } => state.trashed_order,
                GridOrder::Field { key, .. } => state
                    .sortable
                    .iter()
                    .any(|field| field.key.eq_ignore_ascii_case(key)),
                GridOrder::Random { .. } => true,
            };
            if !offered {
                return Err(GridError::OrderNotOffered);
            }
            (state.place, state.search.is_some())
        };
        let sort = Sort::from(order.clone());
        if searching {
            // A search's order lasts for that search and is kept nowhere.
            self.inner.mutate(|data| data.search_order = Some(sort));
            self.inner.start_search();
            return Ok(());
        }
        self.inner
            .shared
            .kept
            .keep_order(&self.inner.library, place, &sort.to_string())
            .map_err(saving)?;
        self.inner.mutate(|data| data.install_order(order));
        Ok(())
    }

    /// Reads the place or the search, the fields and the shown tiles again, and clears
    /// `may_have_changed`. What is on screen stays until its new tile answers.
    pub fn reload(&self) {
        // A search whose first read failed or is out has no results of its own to read
        // again: its first read is made again.
        self.inner.reload();
    }

    /// Shows the items a query matches in place of the place's own, or with `None` the
    /// place again, in its kept order. The query is checked at once: while it is
    /// `Incomplete` or `Wrong` (see the state's `search`) the last good result stays on
    /// screen. A good one is run in the place and everything beneath it, or with
    /// `everywhere` the whole library, and its results replace what is shown when they
    /// answer; one set later drops the answer to an older one. The results are flat,
    /// newest added first until `set_order`.
    pub fn set_search(&self, search: Option<GridSearch>) -> Result<(), GridError> {
        self.inner
            .mutate(|data| data.set_search(search, self.inner.units))?;
        self.inner.start_search();
        Ok(())
    }

    /// Begins selecting, with nothing selected. Changes nothing while a selection is.
    pub fn begin_selecting(&self) {
        self.inner.mutate(Data::begin_selecting);
    }

    /// Ends it, and forgets what was selected.
    pub fn end_selecting(&self) {
        self.inner.mutate(Data::end_selecting);
    }

    /// Selects the tiles from `first` to `last`, or takes them out, beginning a selection
    /// if there is none. Positions are the grid's own; folder tiles among them are passed
    /// over. The items of tiles that are not loaded are read. Changes nothing while
    /// collections are selected.
    pub fn select(&self, first: u64, last: u64, selected: bool) {
        self.inner.mutate(|data| data.select(first, last, selected));
    }

    /// Selects the tile if it is not selected, and takes it out if it is. Taking out the
    /// last one ends the selection.
    pub fn toggle(&self, position: u64) {
        self.inner.mutate(|data| data.toggle(position));
    }

    /// Selects every collection among the children while collections are selected, or while
    /// nothing is in a place that has children and no items; otherwise every item in the
    /// result. Only begins selecting while it is not known yet which.
    pub fn select_all(&self) {
        self.inner.mutate(Data::select_all);
    }

    /// The selected positions among `count` from `first`, as runs in order, from what the
    /// grid holds.
    pub fn selected_in(&self, first: u64, count: u64) -> Vec<Run> {
        let data = self.inner.data.lock().expect("grid lock");
        data.selected_in(first, count)
    }

    /// As `select`, over the folder tiles of a place's child collections; the items among the
    /// positions are passed over. Those not loaded are read. At most
    /// `hoard_api::SELECTION_IDS` are selected, the first of them. Changes nothing while items
    /// are selected, where the children are tags, and in a search.
    pub fn select_children(&self, first: u64, last: u64, selected: bool) {
        (self.inner).mutate(|data| data.select_children(first, last, selected));
    }

    /// Selects the folder tile if it is not selected, and takes it out if it is, as
    /// `select_children` does.
    pub fn toggle_child(&self, position: u64) {
        self.inner.mutate(|data| data.toggle_child(position));
    }

    /// The positions of the selected folder tiles among `count` from `first`, as runs in
    /// order, from what the grid holds.
    pub fn selected_children_in(&self, first: u64, count: u64) -> Vec<Run> {
        let data = self.inner.data.lock().expect("grid lock");
        data.selected_children_in(first, count)
    }

    /// The collections selected, in the grid's order. While the selection's `reading` is true
    /// they are those known so far, some of which may be there no more: act on them once it
    /// is false.
    pub fn selected_collections(&self) -> Vec<i64> {
        let data = self.inner.data.lock().expect("grid lock");
        data.selected_collections()
    }

    /// The items selected, as they stand, to act on. `None` with none selected.
    pub fn selected(&self) -> Option<Arc<Selected>> {
        let names = self.inner.data.lock().expect("grid lock").selected()?;
        let place = self.inner.place();
        Some(Arc::new(Selected::new(names, &self.inner, place)))
    }

    /// In a regular collection's grid, in its own order and with no search, puts the items
    /// of `of` before the item at `before`, or at the end. A selection of this grid is
    /// moved there, side by side, in the order it has: the loaded tiles show it at the call,
    /// and go back where the library does not make it. One made elsewhere is filed there,
    /// with `out_of` taken out of that collection too; those of its items already in this
    /// collection stay where they are. `Refused` anywhere else, and for "everything".
    pub async fn place_items(
        &self,
        of: Arc<Selected>,
        before: Option<u64>,
        out_of: Option<i64>,
    ) -> Result<Arc<Filed>, FilingError> {
        let wait = self.inner.place_items(of, before, out_of)?;
        Ok(Arc::new(answer_of(wait).await?))
    }

    /// Moves the selected items, or with none selected the item at `position`, one step in
    /// the collection's own order, as `place_items` does. A step with nowhere to go changes
    /// nothing. `Refused` while collections are selected.
    pub async fn step_items(&self, position: u64, step: Step) -> Result<(), FilingError> {
        let wait = self.inner.step_items(position, step)?;
        answer_of(wait).await.map(|_| ())
    }

    /// In the grid of the top level of collections or of a regular collection, with no
    /// search, puts the child collections `collections` before the one at `before`, or at
    /// the end, and brings in those that are elsewhere. The loaded tiles of those here show
    /// it at the call, and go back where the library does not make it. `Refused` anywhere
    /// else.
    pub async fn place_children(
        &self,
        collections: Vec<i64>,
        before: Option<u64>,
    ) -> Result<Arc<Moved>, CollectionError> {
        let wait = self.inner.place_children(collections, before)?;
        Ok(Arc::new(answer_of(wait).await?))
    }

    /// Moves the selected collections, side by side, or with none selected the child
    /// collection at `position`, one step among their siblings, as `place_children` does. A
    /// step with nowhere to go changes nothing. `Refused` while items are selected, and while
    /// tiles that `select_children` or `select_all` asked for are still being read.
    pub async fn step_children(&self, position: u64, step: Step) -> Result<(), CollectionError> {
        let wait = self.inner.step_children(position, step)?;
        answer_of(wait).await.map(|_| ())
    }

    /// Keeps `SelectionState::summary` current while `keep` is true: an app asks while it
    /// shows the details of the selection. It ends with the selection.
    pub fn summarise_selection(&self, keep: bool) {
        self.inner.mutate(|data| data.summarise_selection(keep));
    }

    /// Reads a summary that failed again, and with it the ranges whose read failed.
    pub fn retry_summary(&self) {
        self.inner.mutate(Data::retry_summary);
    }

    /// Adds the search set to the library's recent searches, if its text is good and
    /// not blank. Saved at once.
    pub fn keep_search(&self) -> Result<(), GridError> {
        let recent = {
            let data = self.inner.data.lock().expect("grid lock");
            data.state.search.as_ref().and_then(|view| {
                (view.check.state == QueryState::Good && !view.text.trim().is_empty()).then(|| {
                    RecentSearch {
                        text: view.text.clone(),
                        place: data.state.place,
                        everywhere: view.everywhere,
                    }
                })
            })
        };
        let Some(recent) = recent else {
            return Ok(());
        };
        self.inner
            .shared
            .kept
            .keep_search(&self.inner.library, &recent)
            .map_err(saving)?;
        // The save is made without the lock, so a refusal may have come in between and
        // found nothing to drop.
        let refused = self
            .inner
            .data
            .lock()
            .expect("grid lock")
            .search_since_refused(&recent);
        if refused {
            self.inner.drop_search(&recent);
        }
        Ok(())
    }

    /// The library's recent searches, newest first, at most ten.
    pub fn recent_searches(&self) -> Vec<RecentSearch> {
        self.inner.shared.kept.recent_searches(&self.inner.library)
    }

    /// Empties the library's recent searches.
    pub fn forget_searches(&self) -> Result<(), GridError> {
        self.inner
            .shared
            .kept
            .forget_searches(&self.inner.library)
            .map_err(saving)
    }
}

#[cfg(test)]
mod tests;
