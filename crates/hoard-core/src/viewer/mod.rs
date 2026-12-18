//! The viewer view-model: the current item of a grid, or one item by its id, with where
//! its file loads from and its details (docs/design/interaction.md, "The viewer";
//! docs/design/core.md, "Bindings").
//!
//! Over a grid it follows the grid's items by position: it holds the grid's inner
//! state, not the `GridModel`, reads the tile at its position, and when that is not
//! loaded asks the grid to read it, besides the tiles the app shows. The item's file,
//! attachments and details come from one read of the item. Each step to another item
//! counts, and an answer to an earlier step is dropped. A viewer does not outlive its
//! grid's model: once the app drops that, the grid reads no more.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use hoard_api::{Field, Item, ItemId, ServerEvent};
use tokio::sync::Notify;

use crate::api::{ApiClient, ClientError};
use crate::events::{EventStream, Update};
use crate::grid::{self, GridFailure, GridItem, Tile};
use crate::libraries::Shared;
use crate::listener::{ListenerError, Listeners};
use crate::runtime::{Core, Task};

mod records;
#[cfg(test)]
mod tests;

pub use records::{
    Details, DetailsCollection, DetailsField, DetailsFiles, DetailsOriginal, DetailsTag,
    DetailsValue, ViewerAttachment, ViewerError, ViewerFile, ViewerItem, ViewerOriginal,
    ViewerState, ViewerStatus,
};

/// Told the state when it is first watched and after each change. Called on a core
/// thread, one call at a time, never with a lock of the view-model held. A state may be
/// skipped when changes come quickly, but an older one never follows a newer.
#[uniffi::export(foreign)]
pub trait ViewerListener: Send + Sync {
    fn on_change(&self, state: ViewerState) -> Result<(), ListenerError>;
}

/// Which item the viewer is on.
#[derive(Debug, Clone, Copy)]
enum Target {
    /// Opened at a tile of the grid; the position is known once its children are
    /// counted.
    Tile(u64),
    /// A position among the grid's items.
    Position(u64),
    /// One item, by its id.
    One(ItemId),
}

/// How far the read of the current item is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ReadStep {
    Needed,
    Out,
    Done,
}

struct Data {
    state: ViewerState,
    version: u64,
    /// Counts the items moved to; an answer made for an earlier one is dropped.
    step: u64,
    /// Counts the reads of the current item; only the last one's answer is taken.
    reads: u64,
    target: Target,
    read: ReadStep,
    /// The item changed: read it again, leaving what is shown until it answers.
    reread: bool,
    read_failure: Option<GridFailure>,
    gone: bool,
    /// The library's custom fields, once read.
    fields: Option<Vec<Field>>,
}

/// A read of the current item to start.
struct Job {
    step: u64,
    read: u64,
    id: ItemId,
    fields: Option<Vec<Field>>,
}

/// What a read of an item answered.
struct Answer {
    item: Item,
    fields: Vec<Field>,
}

struct Inner {
    core: Arc<Core>,
    client: ApiClient,
    /// The grid it follows; `None` for one item.
    grid: Option<Arc<grid::Inner>>,
    /// This viewer's id on the grid.
    viewer: u64,
    data: Mutex<Data>,
    listeners: Listeners<dyn ViewerListener>,
    /// Wakes the notifier.
    wake: Notify,
    /// The model was dropped: no answer is kept and no read is started.
    stopped: AtomicBool,
}

impl Inner {
    /// Changes the data, brings the state up to date with it and the grid, announces a
    /// change and starts the read that is wanted.
    fn update(self: &Arc<Self>, change: impl FnOnce(&mut Data)) {
        if self.stopped.load(Ordering::SeqCst) {
            return;
        }
        let job = {
            let mut data = self.data.lock().expect("viewer lock");
            let before = data.state.clone();
            change(&mut data);
            let job = self.settle(&mut data);
            if data.state != before {
                data.version += 1;
                self.wake.notify_one();
            }
            job
        };
        if let Some(job) = job {
            let inner = self.clone();
            self.core
                .spawn_detached(async move { inner.run(job).await });
        }
    }

    fn advance(self: &Arc<Self>) {
        self.update(|_| {});
    }

    /// Brings the state up to date with the grid, finds the item at the position, and
    /// answers the read to start, if any.
    fn settle(&self, data: &mut Data) -> Option<Job> {
        let mut grid_failure = None;
        let mut tile_failure = None;
        if let Some(grid) = &self.grid {
            let counts = grid.peek(None);
            if let (Target::Tile(tile), Some(children)) = (data.target, counts.children) {
                let mut position = tile.saturating_sub(children);
                if let Some(items) = counts.items.filter(|items| *items > 0) {
                    position = position.min(items - 1);
                }
                data.target = Target::Position(position);
            }
            // Past the last item, once the count is known: the last item.
            if let (Target::Position(position), Some(items)) = (data.target, counts.items)
                && items > 0
                && position >= items
            {
                data.target = Target::Position(items - 1);
            }
            data.state.count = counts.items;
            data.state.tile = None;
            if let Target::Position(position) = data.target {
                data.state.position = Some(position);
                data.state.tile = counts.children.map(|children| children + position);
                data.state.has_previous = position > 0;
                data.state.has_next = counts.items.is_some_and(|items| position + 1 < items);
                // The viewer's tile is always wanted, loaded or not: its page's
                // neighbours are read ahead and it is kept from eviction.
                if let Some(tile) = data.state.tile {
                    grid.want(self.viewer, Some(tile));
                }
                if data.state.item.is_none() && !data.gone {
                    if counts.items == Some(0) {
                        data.gone = true;
                    } else {
                        let peek = grid.peek(Some(position));
                        if let Some(Tile::Item { item }) = peek.tile {
                            data.state.item = Some(from_tile(&item));
                            data.read = ReadStep::Needed;
                        } else {
                            tile_failure = peek.tile_failure;
                        }
                    }
                }
            }
            if data.state.item.is_none() {
                grid_failure = counts.failure.or(tile_failure);
            }
        }
        let job_id = match (&data.state.item, data.target) {
            (_, Target::One(id)) => Some(id),
            (Some(item), _) => item.id.parse().ok(),
            _ => None,
        };
        let job = match job_id {
            Some(id) if data.reread || (!data.gone && data.read == ReadStep::Needed) => {
                if data.read == ReadStep::Needed {
                    data.read = ReadStep::Out;
                }
                data.reread = false;
                data.reads += 1;
                Some(Job {
                    step: data.step,
                    read: data.reads,
                    id,
                    fields: data.fields.clone(),
                })
            }
            _ => None,
        };
        data.state.status = if data.gone {
            ViewerStatus::Gone
        } else if let Some(reason) = data.read_failure.clone().or(grid_failure) {
            ViewerStatus::Failed {
                can_retry: reason.can_retry(),
                reason,
            }
        } else if data.read == ReadStep::Done {
            ViewerStatus::Ready
        } else {
            ViewerStatus::Loading
        };
        job
    }

    async fn run(self: Arc<Self>, job: Job) {
        let answer = self.read_item(job.id, job.fields).await;
        if self.stopped.load(Ordering::SeqCst) {
            return;
        }
        let trash_ok = self
            .grid
            .as_ref()
            .is_some_and(|grid| grid.peek(None).place == crate::shell::Place::Trash);
        self.update(|data| {
            if data.step != job.step || data.reads != job.read {
                return;
            }
            match answer {
                Ok(Answer { item, fields }) => {
                    data.fields = Some(fields.clone());
                    if item.trashed_at.is_some() && !trash_ok {
                        data.gone = true;
                        return;
                    }
                    data.gone = false;
                    let read = records::read(&item, &self.client, &fields);
                    let shown = data.state.item.take();
                    data.state.item = Some(ViewerItem {
                        id: item.id.to_string(),
                        kind: item.kind.into(),
                        title: item
                            .title
                            .clone()
                            .or_else(|| read.file.as_ref().and_then(|file| file.file_name.clone())),
                        thumbnail: shown.and_then(|shown| shown.thumbnail),
                        file: read.file,
                        subtitles: read.subtitles,
                        cover: read.cover,
                        original: read.original,
                    });
                    data.state.details = Some(read.details);
                    data.read = ReadStep::Done;
                    data.read_failure = None;
                }
                Err(error) => match GridFailure::from(error) {
                    GridFailure::Gone => data.gone = true,
                    // A change read again that failed leaves what is shown.
                    _ if data.read == ReadStep::Done => {}
                    failure => data.read_failure = Some(failure),
                },
            }
        });
    }

    /// The item, and the custom fields its values are typed by: those read before, or
    /// read again if the item has a value for one they do not have.
    async fn read_item(
        &self,
        id: ItemId,
        known: Option<Vec<Field>>,
    ) -> Result<Answer, ClientError> {
        let item = self.client.item(id).await?;
        let mut fields = known.unwrap_or_default();
        if records::lacks_a_field(&item, &fields) {
            // If they cannot be read the values are typed from their JSON, and the
            // fields are asked for again with the next read of the item.
            if let Ok(read) = self.client.fields().await {
                fields = read;
            }
        }
        Ok(Answer { item, fields })
    }

    /// Tells the listeners, one call at a time, for as long as the model lives.
    async fn announce(self: Arc<Self>) {
        loop {
            self.wake.notified().await;
            let (version, state) = {
                let data = self.data.lock().expect("viewer lock");
                (data.version, data.state.clone())
            };
            self.listeners
                .notify(version, |listener| listener.on_change(state.clone()));
        }
    }

    /// Moves to the item at `position`.
    fn go(self: &Arc<Self>, position: u64) {
        self.update(|data| {
            if self.grid.is_none() {
                return;
            }
            let position = match data.state.count {
                Some(count) if count > 0 => position.min(count - 1),
                Some(_) => return,
                None => position,
            };
            if matches!(data.target, Target::Position(now) if now == position) {
                return;
            }
            data.step += 1;
            data.target = Target::Position(position);
            data.state.item = None;
            data.state.details = None;
            data.read = ReadStep::Needed;
            data.reread = false;
            data.read_failure = None;
            data.gone = false;
        });
    }

    /// What a notice of changed items asks, done.
    fn items_changed(self: &Arc<Self>, items: &[ItemId]) {
        self.update(|data| {
            let current = match (&data.state.item, data.target) {
                (_, Target::One(id)) => Some(id.to_string()),
                (Some(item), _) => Some(item.id.clone()),
                _ => None,
            };
            if current.is_some_and(|current| items.iter().any(|id| id.to_string() == current)) {
                data.reread = true;
            }
        });
    }
}

/// What the grid's tile shows of an item, until its read answers.
fn from_tile(item: &GridItem) -> ViewerItem {
    ViewerItem {
        id: item.id.clone(),
        kind: item.kind,
        title: item.title.clone(),
        thumbnail: item.thumbnail.clone(),
        file: None,
        subtitles: Vec::new(),
        cover: None,
        original: None,
    }
}

/// Follows the grid's changes for as long as the viewer lives.
async fn follow_grid(inner: Arc<Inner>, mut changes: tokio::sync::watch::Receiver<u64>) {
    while changes.changed().await.is_ok() {
        inner.advance();
    }
    std::future::pending::<()>().await;
}

/// Reads the shared event stream for as long as the viewer lives, holding its share of
/// it.
async fn follow_events(
    inner: Arc<Inner>,
    stream: Arc<EventStream>,
    mut updates: crate::events::Subscription,
) {
    while let Some(update) = updates.next().await {
        match update {
            Update::Event(ServerEvent::ItemsChanged { items, .. }) => inner.items_changed(&items),
            // Events were missed, or what the item shows of tags, collections, fields and
            // the user's account changed: the item may have changed.
            Update::Event(
                ServerEvent::Reset
                | ServerEvent::TagsChanged { .. }
                | ServerEvent::CollectionsChanged { .. }
                | ServerEvent::FieldsChanged { .. }
                | ServerEvent::MeChanged { .. },
            ) => inner.update(|data| data.reread = true),
            _ => {}
        }
    }
    let _keep = stream;
    std::future::pending::<()>().await;
}

/// The viewer of one item at a time: the current item of a grid, or one item by its id.
#[derive(uniffi::Object)]
pub struct ItemViewer {
    // Stop the tasks when the model is dropped, before the runtime goes.
    _announcer: Task,
    _events: Task,
    _grid: Option<Task>,
    inner: Arc<Inner>,
}

impl ItemViewer {
    /// A viewer over the grid `grid`, at its tile `tile`.
    pub(crate) fn over(grid: Arc<grid::Inner>, tile: u64) -> Arc<ItemViewer> {
        let changes = grid.changes();
        Self::start(
            grid.core.clone(),
            grid.shared.clone(),
            (grid.library.clone(), grid.device),
            grid.client.clone(),
            Some((grid, changes)),
            Target::Tile(tile),
        )
    }

    /// A viewer of the item `id` alone.
    pub(crate) fn of(
        core: Arc<Core>,
        shared: Arc<Shared>,
        key: (String, i64),
        client: ApiClient,
        id: ItemId,
    ) -> Arc<ItemViewer> {
        Self::start(core, shared, key, client, None, Target::One(id))
    }

    fn start(
        core: Arc<Core>,
        shared: Arc<Shared>,
        key: (String, i64),
        client: ApiClient,
        grid: Option<(Arc<grid::Inner>, tokio::sync::watch::Receiver<u64>)>,
        target: Target,
    ) -> Arc<ItemViewer> {
        let (stream, updates) = shared.streams.subscribe(&core, key, client.clone());
        let (grid, changes) = match grid {
            Some((grid, changes)) => (Some(grid), Some(changes)),
            None => (None, None),
        };
        let inner = Arc::new(Inner {
            core: core.clone(),
            client,
            viewer: grid.as_ref().map_or(0, |grid| grid.open_viewer()),
            grid,
            data: Mutex::new(Data {
                state: ViewerState {
                    position: None,
                    count: None,
                    tile: None,
                    has_previous: false,
                    has_next: false,
                    item: None,
                    status: ViewerStatus::Loading,
                    details: None,
                },
                version: 1,
                step: 1,
                reads: 0,
                target,
                read: ReadStep::Needed,
                reread: false,
                read_failure: None,
                gone: false,
                fields: None,
            }),
            listeners: Listeners::default(),
            wake: Notify::new(),
            stopped: AtomicBool::new(false),
        });
        let announcer = core.spawn(inner.clone().announce());
        let events = core.spawn(follow_events(inner.clone(), stream, updates));
        let grid_task = changes.map(|changes| core.spawn(follow_grid(inner.clone(), changes)));
        inner.advance();
        Arc::new(ItemViewer {
            _announcer: announcer,
            _events: events,
            _grid: grid_task,
            inner,
        })
    }
}

impl Drop for ItemViewer {
    fn drop(&mut self) {
        self.inner.stopped.store(true, Ordering::SeqCst);
        if let Some(grid) = &self.inner.grid {
            grid.close_viewer(self.inner.viewer);
        }
    }
}

#[uniffi::export]
impl ItemViewer {
    pub fn state(&self) -> ViewerState {
        self.inner.data.lock().expect("viewer lock").state.clone()
    }

    /// Calls `listener` with the current state, then with each change. The id stops it.
    pub fn watch(&self, listener: Arc<dyn ViewerListener>) -> u64 {
        let id = self.inner.listeners.add(listener);
        self.inner.wake.notify_one();
        id
    }

    pub fn unwatch(&self, id: u64) {
        self.inner.listeners.remove(id);
    }

    /// Moves to the next item of the grid, if there is one.
    pub fn next(&self) {
        let state = self.state();
        if let (Some(position), true) = (state.position, state.has_next) {
            self.inner.go(position + 1);
        }
    }

    /// Moves to the previous item of the grid, if there is one.
    pub fn previous(&self) {
        let state = self.state();
        if let (Some(position), true) = (state.position, state.has_previous) {
            self.inner.go(position - 1);
        }
    }

    /// Moves to the item at `position` among the grid's items, or the last if there are
    /// fewer. It does nothing for a viewer of one item.
    pub fn go(&self, position: u64) {
        self.inner.go(position);
    }

    /// Reads again what failed, the grid's tiles included.
    pub fn retry(&self) {
        if let Some(grid) = &self.inner.grid {
            if grid.peek(None).failure.is_some() {
                grid.reload();
            }
            grid.retry_viewers();
        }
        self.inner.update(|data| {
            data.read_failure = None;
            if data.read == ReadStep::Out {
                data.read = ReadStep::Needed;
            }
        });
    }
}
