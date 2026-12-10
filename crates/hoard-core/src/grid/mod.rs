//! The grid view-model: a place's children and items, loaded by position with the ones
//! on screen first, in an order kept per place on the device (docs/design/interaction.md,
//! "Grids"; docs/design/core.md, "Bindings").
//!
//! A grid is made for one library and place and does not follow a switch. Reads are
//! spawned on the core's runtime as they are wanted, at most two pages at a time, and
//! each answer carries the generation it was asked in, so one made before a reload or a
//! new order is dropped. The grid subscribes to the library's shared event stream and
//! reads again, or says the place may have changed, as [`data::react`] decides.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use hoard_api::{
    CollectionId, CollectionItemsQuery, CollectionsQuery, GridQuery, ItemId, Place as ApiPlace,
    ServerEvent, Sort, TagId, TagsQuery,
};
use tokio::sync::Notify;

use crate::api::{ApiClient, ClientError, GridPlace};
use crate::events::{EventStream, Update};
use crate::libraries::Shared;
use crate::listener::{ListenerError, Listeners};
use crate::runtime::{Core, Task};
use crate::shell::{Place, ShellCollectionKind};

mod data;
mod records;

use data::{Data, Job, ListKind, PAGE, Reaction, Step, react, react_to_reset, same_items};
pub use records::{
    ChildKind, EmptyKind, GridChild, GridError, GridFailure, GridItem, GridOrder, GridState,
    GridStatus, ItemKind, PathStep, SortField, SortKind, SortValue, Thumbnails, Tile,
};

/// Told the state when it is first watched and after each change. Called on a core
/// thread, one call at a time, never with a lock of the view-model held. A state may be
/// skipped when changes come quickly, but an older one never follows a newer. The tiles
/// are read with [`GridModel::tiles`] when `tiles_version` has risen.
#[uniffi::export(foreign)]
pub trait GridListener: Send + Sync {
    fn on_change(&self, state: GridState) -> Result<(), ListenerError>;
}

struct Inner {
    core: Arc<Core>,
    shared: Arc<Shared>,
    client: ApiClient,
    /// The library's id and the device it is used as.
    library: String,
    device: i64,
    utc_offset: i32,
    data: Mutex<Data>,
    listeners: Listeners<dyn GridListener>,
    /// Wakes the notifier.
    wake: Notify,
    /// The model was dropped: no answer is kept and no read is started.
    stopped: AtomicBool,
}

/// What a read of a page answered.
struct Answer {
    total: u64,
    until: Option<i64>,
    offset: u64,
    tiles: Vec<Tile>,
    /// The order in force and the place's default, for a list of items.
    orders: Option<(String, String)>,
}

/// What a read of a collection or tag answered.
struct Info {
    name: String,
    path: Vec<PathStep>,
    kind: Option<ShellCollectionKind>,
}

impl Inner {
    /// Changes the data, brings the state up to date with it, announces a change and
    /// reads what is now wanted.
    fn mutate<R>(self: &Arc<Self>, change: impl FnOnce(&mut Data) -> R) -> R {
        let result = {
            let mut data = self.data.lock().expect("grid lock");
            let before = data.state.clone();
            let result = change(&mut data);
            if data.reload_pending && !data.learning() {
                data.begin_generation(true);
            }
            data.derive();
            if data.state != before {
                data.version += 1;
                self.wake.notify_one();
            }
            result
        };
        self.pump();
        result
    }

    /// Starts the reads the data wants.
    fn pump(self: &Arc<Self>) {
        if self.stopped.load(Ordering::SeqCst) {
            return;
        }
        let (generation, jobs, sort) = {
            let mut data = self.data.lock().expect("grid lock");
            let jobs = data.plan();
            (
                data.generation,
                jobs,
                data.requested.as_ref().map(ToString::to_string),
            )
        };
        for job in jobs {
            let inner = self.clone();
            let sort = sort.clone();
            self.core
                .spawn_detached(async move { inner.run(generation, job, sort).await });
        }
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
                self.mutate(|data| {
                    if data.generation != generation {
                        return;
                    }
                    data.info = Step::Done;
                    match info {
                        Ok(info) => {
                            data.state.name = Some(info.name);
                            data.state.path = info.path;
                            if let Some(kind) = info.kind {
                                data.state.collection_kind = Some(kind);
                                if kind == ShellCollectionKind::Smart {
                                    data.has_children = false;
                                    data.children = Default::default();
                                }
                            }
                        }
                        Err(error) => data.failure = Some(error.into()),
                    }
                });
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
                    data.fields = Step::Done;
                    // The built-in keys stay if the fields could not be read.
                    if let Ok(fields) = fields {
                        data.state.sortable = records::sortable(&fields);
                    }
                });
            }
            Job::Page { list, page, until } => {
                let answer = self.read_page(list, page, until, sort).await;
                if self.stopped.load(Ordering::SeqCst) {
                    return;
                }
                self.mutate(|data| data.answered(generation, list, page, answer));
            }
        }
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
                })
            }
            _ => Err(ClientError::Internal {
                detail: "a place with nothing to read".to_owned(),
            }),
        }
    }

    fn place(&self) -> Place {
        self.data.lock().expect("grid lock").place()
    }

    async fn read_page(
        &self,
        list: ListKind,
        page: u32,
        until: Option<i64>,
        sort: Option<String>,
    ) -> Result<Answer, ClientError> {
        let (offset, limit) = (page * PAGE as u32, PAGE as u32);
        let grid_query = |sort| GridQuery {
            offset,
            limit,
            sort,
            until,
        };
        let client = &self.client;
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
                            limit,
                            sort,
                            until,
                            utc_offset: self.utc_offset.clamp(-1080, 1080),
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
                    offset: u64::from(range.offset),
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
                })
            }
            (ListKind::Children, place @ (Place::Tags | Place::Tag { .. })) => {
                let range = client
                    .tags(TagsQuery {
                        parent: match place {
                            Place::Tag { id } => Some(TagId(id)),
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
                    offset: u64::from(range.offset),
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
                })
            }
            _ => Err(ClientError::Internal {
                detail: "a list the place does not have".to_owned(),
            }),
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
            let holding = data.pages_holding(items);
            match react(data.place(), places, device, self.device, holding.is_some()) {
                Reaction::Ignore => {}
                // While the first reads are out, one more reload waits for them.
                Reaction::ReloadNow if data.learning() => data.reload_pending = true,
                Reaction::ReloadNow => data.begin_generation(true),
                Reaction::RefreshLoaded => {
                    if let Some(pages) = holding {
                        data.refresh.extend(pages);
                    }
                }
                Reaction::MayHaveChanged => data.state.may_have_changed = true,
            }
        });
    }
}

impl Data {
    /// Takes the answer of a read of a page, unless it was asked in an earlier
    /// generation.
    fn answered(
        &mut self,
        generation: u64,
        kind: ListKind,
        page: u32,
        answer: Result<Answer, ClientError>,
    ) {
        if self.generation != generation {
            self.orphans = self.orphans.saturating_sub(1);
            return;
        }
        self.list_mut(kind).in_flight.remove(&page);
        let refreshing = kind == ListKind::Items && self.refresh.remove(&page);
        let answer = match answer {
            Ok(answer) => answer,
            Err(error) => {
                // The read that learns the count fails the grid; a later one leaves its
                // tiles waiting.
                if self.list_mut(kind).learned {
                    if !refreshing {
                        self.list_mut(kind).failed.insert(page);
                    }
                } else {
                    self.failure = Some(error.into());
                }
                return;
            }
        };
        let mut changed = false;
        let first_read = !self.list_mut(kind).learned;
        if first_read {
            let list = self.list_mut(kind);
            list.learned = true;
            list.until = answer.until;
            list.total = Some(answer.total);
            if let Some((sort, default)) = &answer.orders {
                let parse = |text: &str| text.parse::<Sort>().ok().map(GridOrder::from);
                if let Some(order) = parse(sort) {
                    self.state.order = Some(order);
                }
                self.state.default_order = parse(default);
            }
            changed |= self.drop_stale(kind);
        } else if self.list_mut(kind).total != Some(answer.total) {
            // The place changed under the snapshot: what is on screen stays.
            self.state.may_have_changed = true;
        }
        let page = (answer.offset / PAGE) as u32;
        if refreshing && !first_read {
            // A refreshed page changes in place only if nothing moved.
            let same = self.items.pages.get(&page).is_some_and(|old| {
                same_items(&old.tiles, &answer.tiles) && self.items.total == Some(answer.total)
            });
            if same {
                changed |= self.store(kind, page, answer.tiles);
            } else {
                self.state.may_have_changed = true;
            }
        } else if answer.tiles.is_empty() {
            self.list_mut(kind).failed.insert(page);
        } else {
            changed |= self.store(kind, page, answer.tiles);
        }
        if kind == ListKind::Items {
            changed |= self.evict();
        }
        if changed {
            self.state.tiles_version += 1;
        }
    }
}

fn items_answer(range: hoard_api::GridRange, client: &ApiClient) -> Result<Answer, ClientError> {
    Ok(Answer {
        total: range.total,
        until: range.until,
        offset: u64::from(range.offset),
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
            }) => inner.items_changed(&items, &places, device),
            Update::Event(ServerEvent::Reset) => inner.mutate(|data| {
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

/// The grid view-model of one place.
#[derive(uniffi::Object)]
pub struct GridModel {
    // Stop the tasks when the model is dropped, before the runtime goes.
    _announcer: Task,
    _events: Task,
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
        utc_offset: i32,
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
            data: Mutex::new(Data::new(place, requested)),
            listeners: Listeners::default(),
            wake: Notify::new(),
            stopped: AtomicBool::new(false),
        });
        let announcer = core.spawn(inner.clone().announce());
        let events = core.spawn(follow_events(inner.clone(), stream, updates));
        inner.pump();
        Arc::new(GridModel {
            _announcer: announcer,
            _events: events,
            inner,
        })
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

    /// Orders the grid, keeps the order for this place on this device, and reads again
    /// in it.
    pub fn set_order(&self, order: GridOrder) -> Result<(), GridError> {
        let place = {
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
            state.place
        };
        let sort = Sort::from(order.clone());
        self.inner
            .shared
            .kept
            .keep_order(&self.inner.library, place, &sort.to_string())
            .map_err(|error| GridError::Failed {
                detail: format!("what the device keeps could not be saved: {error}"),
            })?;
        self.inner.mutate(|data| {
            data.requested = Some(sort);
            data.state.order = Some(order);
            data.begin_generation(false);
        });
        Ok(())
    }

    /// Reads the place, the fields and the shown tiles again, and clears
    /// `may_have_changed`. What is on screen stays until its new tile answers.
    pub fn reload(&self) {
        self.inner.mutate(|data| data.begin_generation(true));
    }
}
