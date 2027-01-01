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

use std::collections::{HashMap, VecDeque};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError, Weak};

use hoard_api::{CollectionId, CollectionItemsChange, Field, Item, ItemId, ServerEvent};
use tokio::sync::{Notify, oneshot};

use crate::api::{ApiClient, ClientError};
use crate::events::{EventStream, Update};
use crate::grid::{self, GridFailure, GridItem, Tile};
use crate::libraries::Shared;
use crate::listener::{ListenerError, Listeners};
use crate::route::Passed;
use crate::runtime::{Core, Task};
use crate::states::{self, Place, SelectionChanged, StateError, not_sent};
use crate::upload_queue::TagToAdd;

mod edit;
mod records;
#[cfg(test)]
mod tests;

use edit::{Change, Effect};
pub use edit::{
    EditError, SelectionEdit, ValueProblem, add_tag_change, change_for, check_tag_name, field_kind,
    link_of, remove_tag_change,
};
pub(crate) use records::settable_fields;
pub use records::{
    Details, DetailsCollection, DetailsField, DetailsFiles, DetailsOriginal, DetailsTag,
    DetailsValue, FieldKind, ViewerAttachment, ViewerError, ViewerFile, ViewerItem, ViewerOriginal,
    ViewerState, ViewerStatus, details_fields,
};

/// Told the state when it is first watched and after each change. Called on a core
/// thread, one call at a time, never with a lock of the view-model held. A state may be
/// skipped when changes come quickly, but an older one never follows a newer.
#[uniffi::export(foreign)]
pub trait ViewerListener: Send + Sync {
    fn on_change(&self, state: ViewerState) -> Result<(), ListenerError>;
}

/// The most reads of the item in flight at once.
const READS_OUT: usize = 2;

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

/// Why the item is not shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Absent {
    /// The library has no such item, or the grid has none at all.
    Gone,
    /// It is in the Trash, and the grid is not the Trash.
    Trashed,
}

struct Data {
    state: ViewerState,
    version: u64,
    /// Counts the items moved to; an answer made for an earlier one is dropped.
    step: u64,
    /// Counts the reads of the current item wanted; only the last one's answer is taken,
    /// whether that one has started yet or waits.
    reads: u64,
    /// The last read wanted has not started: [`READS_OUT`] others were out.
    waiting: bool,
    /// The reads started, of any step, that have not ended.
    reads_out: usize,
    target: Target,
    read: ReadStep,
    /// The item changed: read it again, leaving what is shown until it answers.
    reread: bool,
    read_failure: Option<GridFailure>,
    absent: Option<Absent>,
    /// The library's custom fields, once read.
    fields: Option<Vec<Field>>,
    /// The custom fields are to be read again with the next read of the item.
    fields_stale: bool,
    /// A read again that failed is still owed: it is made at the stream's next event and
    /// at `retry()`.
    owed: bool,
    /// The details the last read of an item gave, with the edits answered since laid
    /// over them: what a failed edit puts back.
    base: Option<(ItemId, Details)>,
    /// The edits not yet answered, by item, each item's in the order they were taken.
    /// An item is here while its sender runs.
    pending: HashMap<ItemId, VecDeque<Pending>>,
}

/// An edit taken and not yet answered.
struct Pending {
    effect: Effect,
    change: Change,
    /// Among the library's commands: those over a selection taken before it are sent first.
    place: Place,
    answer: Option<oneshot::Sender<Result<(), EditError>>>,
}

impl Data {
    /// The id of the item the state shows, once known.
    fn shown(&self) -> Option<ItemId> {
        match (&self.state.item, self.target) {
            (_, Target::One(id)) => Some(id),
            (Some(item), _) => item.id.parse().ok(),
            _ => None,
        }
    }

    /// Shows `details` of the item `id`, with its edits not yet answered laid over them,
    /// and the title the item follows.
    fn show_details(&mut self, id: ItemId, mut details: Details) {
        for edit in self.pending.get(&id).into_iter().flatten() {
            edit::apply(&mut details, &edit.effect);
        }
        self.state.details = Some(details);
        self.follow_title();
    }

    /// The item's title follows the details': the file's name when there is none.
    fn follow_title(&mut self) {
        let Some(details) = &self.state.details else {
            return;
        };
        if let Some(item) = &mut self.state.item {
            item.title = details
                .title
                .clone()
                .or_else(|| item.file.as_ref().and_then(|file| file.file_name.clone()));
        }
    }

    /// The title `title` of the item `id`, or what an edit of it not yet answered gives.
    fn title_held(&self, id: ItemId, title: Option<String>) -> Option<String> {
        let edits = self.pending.get(&id).into_iter().flatten();
        edits.fold(title, |title, edit| match &edit.effect {
            Effect::Title(edited) => edited.clone(),
            _ => title,
        })
    }

    /// Shows again the last read of `id`, with the edits not yet answered over it.
    fn show_base(&mut self, id: ItemId) {
        if self.state.details.is_none() {
            return;
        }
        if let Some((read, details)) = &self.base
            && *read == id
        {
            let details = details.clone();
            self.show_details(id, details);
        }
    }

    /// The edits of `id` not yet answered are fewer: where the state shows it, shows its
    /// last read with those left, and asks for a new one.
    fn show_again(&mut self, id: ItemId) {
        if self.shown() == Some(id) {
            self.show_base(id);
            self.reread = true;
        }
    }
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
    /// `None` when they could not be read.
    fields: Option<Vec<Field>>,
}

struct Inner {
    core: Arc<Core>,
    shared: Arc<Shared>,
    /// The library and device the viewer reads.
    key: (String, i64),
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
    /// Once the model is dropped the change is still made, for the edits it carries on
    /// sending, but nothing is announced and no read is started.
    fn update(self: &Arc<Self>, change: impl FnOnce(&mut Data)) {
        let job = {
            let mut data = self.data.lock().expect("viewer lock");
            let before = data.state.clone();
            change(&mut data);
            if self.stopped.load(Ordering::SeqCst) {
                return;
            }
            let job = self.settle(&mut data);
            if data.state != before {
                data.version += 1;
                self.wake.notify_one();
            }
            job
        };
        if let Some(job) = job {
            let out = ReadOut(self.clone());
            self.core.spawn_detached(async move {
                let out = out;
                out.0.run(job).await;
            });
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
            data.state.tile_after = None;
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
                let peek = grid.peek(Some(position));
                data.state.tile_after = peek.tile_after;
                if data.state.item.is_none() && data.absent.is_none() {
                    if counts.items == Some(0) {
                        data.absent = Some(Absent::Gone);
                    } else if let Some(Tile::Item { item }) = peek.tile {
                        let mut shown = from_tile(&item);
                        // The grid may not have been told yet of the address now in use.
                        shown.readdress(&self.client);
                        if let Ok(id) = shown.id.parse() {
                            shown.title = data.title_held(id, shown.title);
                        }
                        data.state.item = Some(shown);
                        data.read = ReadStep::Needed;
                    } else {
                        tile_failure = peek.tile_failure;
                    }
                }
            }
            if data.state.item.is_none() {
                grid_failure = counts.failure.or(tile_failure);
            }
        }
        let shown = data.shown();
        if shown.is_some()
            && (data.reread || (data.absent.is_none() && data.read == ReadStep::Needed))
        {
            if data.read == ReadStep::Needed {
                data.read = ReadStep::Out;
            }
            data.reread = false;
            data.reads += 1;
            data.waiting = true;
        }
        let job = match shown {
            Some(id) if data.waiting && data.reads_out < READS_OUT => {
                data.waiting = false;
                data.reads_out += 1;
                Some(Job {
                    step: data.step,
                    read: data.reads,
                    id,
                    fields: data.fields.clone().filter(|_| !data.fields_stale),
                })
            }
            _ => None,
        };
        data.state.status = if let Some(absent) = data.absent {
            match absent {
                Absent::Gone => ViewerStatus::Gone,
                Absent::Trashed => ViewerStatus::Trashed,
            }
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

    async fn run(self: &Arc<Self>, job: Job) {
        let answer = self.read_item(job.id, job.fields).await;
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
                    data.owed = false;
                    match fields {
                        Some(fields) => {
                            data.fields = Some(fields);
                            data.fields_stale = false;
                        }
                        // Asked for again with the next read of the item.
                        None => data.fields_stale = true,
                    }
                    data.read = ReadStep::Done;
                    data.read_failure = None;
                    let fields = data.fields.clone().unwrap_or_default();
                    let read = records::read(&item, &self.client, &fields);
                    let shown = ViewerItem {
                        id: item.id.to_string(),
                        kind: item.kind.into(),
                        title: None,
                        thumbnail: read.thumbnail,
                        file: read.file,
                        subtitles: read.subtitles,
                        cover: read.cover,
                        original: read.original,
                        in_inbox: Some(item.inbox),
                        trashed: Some(item.trashed_at.is_some()),
                        sensitive: Some(item.sensitive),
                    };
                    if item.trashed_at.is_some() && !trash_ok {
                        let title = data.title_held(item.id, read.details.title);
                        data.absent = Some(Absent::Trashed);
                        data.state.item = Some(ViewerItem {
                            title: title.or_else(|| shown.file.and_then(|file| file.file_name)),
                            file: None,
                            subtitles: Vec::new(),
                            cover: None,
                            original: None,
                            ..shown
                        });
                        data.state.details = None;
                        return;
                    }
                    data.absent = None;
                    data.state.item = Some(shown);
                    data.base = Some((item.id, read.details.clone()));
                    data.show_details(item.id, read.details);
                }
                Err(error) => match GridFailure::from(error) {
                    GridFailure::Gone => data.absent = Some(Absent::Gone),
                    // A change read again that failed leaves what is shown, and is owed.
                    _ if data.read == ReadStep::Done => data.owed = true,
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
        let fields = match known {
            Some(known) if !records::lacks_a_field(&item, &known) => Some(known),
            // If they cannot be read the values are typed from their JSON, and the
            // fields are asked for again with the next read of the item.
            _ => self.client.fields().await.ok(),
        };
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
            data.waiting = false;
            data.read_failure = None;
            data.absent = None;
        });
    }

    /// What a notice of changed items asks, done.
    fn items_changed(self: &Arc<Self>, items: &[ItemId]) {
        self.update(|data| {
            if data.shown().is_some_and(|shown| items.contains(&shown)) {
                data.reread = true;
            }
        });
    }

    /// A change over a selection was answered, `None` where it failed: the item shown is read
    /// again unless the library named the items it changed, and not this one.
    fn selection_changed(self: &Arc<Self>, done: Option<&SelectionChanged>) {
        let named = done.and_then(|done| done.items.as_ref());
        self.update(|data| {
            data.reread |= (data.shown())
                .is_some_and(|shown| named.is_none_or(|items| items.contains(&shown)));
        });
    }

    /// The active library's client, when it is the library this viewer reads.
    fn active_client(&self) -> Option<ApiClient> {
        let active = self.shared.active()?;
        if (active.id.as_str(), active.device_id) != (self.key.0.as_str(), self.key.1) {
            return None;
        }
        active.client
    }

    /// Takes an edit of the item `item`: checks it against the custom fields read, gives
    /// it its place among the item's edits, shows it where the state shows the item and
    /// sees that it is sent. Answers the wait for its answer.
    fn take_edit(
        self: &Arc<Self>,
        item: &str,
        make: impl FnOnce(&[Field]) -> Result<(Effect, Change), ValueProblem>,
    ) -> Result<oneshot::Receiver<Result<(), EditError>>, EditError> {
        let id: ItemId = item.parse().map_err(|_| EditError::Gone)?;
        let fields = self
            .data
            .lock()
            .expect("viewer lock")
            .fields
            .clone()
            .unwrap_or_default();
        let (effect, change) = make(&fields).map_err(|problem| EditError::NotValid { problem })?;
        let client = self.active_client().ok_or(EditError::NoLibrary)?;
        let (answer, wait) = oneshot::channel();
        let mut start = false;
        self.update(|data| {
            // With the lock held, so that the item's edits have their places in their order.
            let place = (self.shared.states).take_place(&self.core, self.key.clone());
            let queue = data.pending.entry(id).or_insert_with(|| {
                start = true;
                VecDeque::new()
            });
            queue.push_back(Pending {
                effect: effect.clone(),
                change,
                place,
                answer: Some(answer),
            });
            // Over the details shown, which hold the earlier edits already.
            if data.shown() == Some(id)
                && let Some(details) = &mut data.state.details
            {
                edit::apply(details, &effect);
                data.follow_title();
            } else if data.shown() == Some(id)
                && let Some(item) = &data.state.item
            {
                // No details for the title to follow: in the Trash, or not read yet.
                let title = data.title_held(id, item.title.clone());
                if let Some(item) = &mut data.state.item {
                    item.title = title;
                }
            }
        });
        if start {
            self.core.spawn_detached(send_edits(Sending {
                inner: self.clone(),
                client,
                id,
                ended: false,
            }));
        }
        Ok(wait)
    }

    /// Takes the answer to the first edit of `id`.
    fn answered(self: &Arc<Self>, id: ItemId, result: Result<(), EditError>) {
        let mut answer = None;
        self.update(|data| {
            let Some(done) = data.pending.get_mut(&id).and_then(VecDeque::pop_front) else {
                return;
            };
            answer = done.answer;
            match &result {
                Ok(()) => {
                    if let Some((read, base)) = &mut data.base
                        && *read == id
                    {
                        edit::apply(base, &done.effect);
                    }
                }
                Err(EditError::Refused { .. }) => data.fields_stale = true,
                Err(_) => {}
            }
            // What failed is put back. The read again starts in this change and counts, so
            // a read begun before the answer is dropped.
            data.show_again(id);
        });
        if let Some(answer) = answer {
            let _ = answer.send(result);
        }
    }
}

impl states::Observer for Inner {
    /// The item shown is read again when a change of its state is answered, whatever the
    /// answer.
    fn answered(
        self: Arc<Self>,
        library: &(String, i64),
        item: ItemId,
        _: states::Change,
        _: &Result<(), StateError>,
    ) {
        if *library == self.key {
            self.items_changed(&[item]);
        }
    }

    /// So it is where the change may have been of it: unless the library named the items it
    /// changed, and not this one.
    fn selection_answered(
        self: Arc<Self>,
        library: &(String, i64),
        _: states::Change,
        result: &Result<SelectionChanged, StateError>,
    ) {
        if *library == self.key {
            self.selection_changed(result.as_ref().ok());
        }
    }

    fn selection_edited(self: Arc<Self>, library: &(String, i64), done: Option<&SelectionChanged>) {
        if *library == self.key {
            self.selection_changed(done);
        }
    }
}

/// A read of the item that is out. Its end, by a panic too, gives its place to the read
/// that waits for one.
struct ReadOut(Arc<Inner>);

impl Drop for ReadOut {
    fn drop(&mut self) {
        // A poisoned lock is left: a panic that leaves this drop would end the app.
        if self.0.data.is_poisoned() {
            return;
        }
        let _ = catch_unwind(AssertUnwindSafe(|| {
            self.0.update(|data| data.reads_out -= 1);
        }));
    }
}

/// The edits of one item while their sender runs. When the sender ends by a panic, or with
/// the core, they go with it: what they showed is put back, their futures are answered
/// `Failed`, and a later edit starts a new sender.
struct Sending {
    inner: Arc<Inner>,
    client: ApiClient,
    id: ItemId,
    /// The sender took its queue out itself; one there now is another sender's.
    ended: bool,
}

impl Drop for Sending {
    fn drop(&mut self) {
        if self.ended {
            return;
        }
        let mut left = None;
        // With a poisoned lock nothing is put back: a panic that leaves this drop would end
        // the app.
        if !self.inner.data.is_poisoned() {
            let _ = catch_unwind(AssertUnwindSafe(|| {
                self.inner.update(|data| {
                    left = data.pending.remove(&self.id);
                    data.show_again(self.id);
                });
            }));
        }
        if left.is_none() {
            // Their places in the library's queue go all the same.
            let data = self.inner.data.lock();
            let mut data = data.unwrap_or_else(PoisonError::into_inner);
            left = data.pending.remove(&self.id);
        }
        // With the lock released: this wakes the futures that wait.
        drop(left);
    }
}

/// Sends the edits of one item one at a time, in the order they were taken, until none is
/// left.
async fn send_edits(mut sending: Sending) {
    let (inner, client, id) = (sending.inner.clone(), sending.client.clone(), sending.id);
    loop {
        let (turn, change) = {
            let mut data = inner.data.lock().expect("viewer lock");
            match data.pending.get_mut(&id).and_then(VecDeque::front_mut) {
                Some(next) => (next.place.turn(), next.change.clone()),
                None => {
                    data.pending.remove(&id);
                    sending.ended = true;
                    return;
                }
            }
        };
        if !turn.await {
            inner.answered(id, Err(not_sent().into()));
            continue;
        }
        let result = match change {
            Change::Tags(change) => (client.change_item_tags(id, change).await)
                .map(|_| ())
                .map_err(EditError::from),
            Change::Fields(change) => {
                (client.change_item_fields(id, change).await).map_err(EditError::from)
            }
            // What is not found is the collection the request names.
            Change::Collection(collection, change) => {
                (client.change_collection_items(collection, change).await)
                    .map(|_| ())
                    .map_err(EditError::over_selection)
            }
        };
        inner.shared.states.item_edited(&inner.key);
        inner.answered(id, result);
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
        in_inbox: None,
        trashed: None,
        sensitive: None,
    }
}

/// Follows the grid's changes for as long as the viewer lives.
async fn follow_grid(inner: Arc<Inner>, mut changes: tokio::sync::watch::Receiver<u64>) {
    while changes.changed().await.is_ok() {
        inner.advance();
    }
    std::future::pending::<()>().await;
}

/// Gives the files shown the address in use, with the token, as one is chosen, and takes
/// the token off them as it falls out of use.
async fn follow_address(
    inner: Arc<Inner>,
    mut chosen: tokio::sync::watch::Receiver<Option<Passed>>,
) {
    while chosen.changed().await.is_ok() {
        inner.update(|data| {
            if let Some(item) = &mut data.state.item {
                item.readdress(&inner.client);
            }
        });
    }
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
            // Of more items than are named, any may be the one shown.
            Update::Event(ServerEvent::ItemsChanged { many: true, .. }) => {
                inner.update(|data| data.reread = true)
            }
            Update::Event(ServerEvent::ItemsChanged { items, .. }) => inner.items_changed(&items),
            // Events were missed, or the custom fields changed: they are read again with
            // the item.
            Update::Event(ServerEvent::Reset | ServerEvent::FieldsChanged { .. }) => {
                inner.update(|data| {
                    data.fields_stale = true;
                    data.reread = true;
                });
            }
            // What the item shows of tags, collections and the user's account changed:
            // the item may have changed.
            Update::Event(
                ServerEvent::TagsChanged { .. }
                | ServerEvent::CollectionsChanged { .. }
                | ServerEvent::MeChanged { .. },
            ) => inner.update(|data| data.reread = true),
            _ => {}
        }
        // A read again that failed is made at the next event.
        inner.update(|data| {
            if data.owed {
                data.reread = true;
            }
        });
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
    _address: Option<Task>,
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
        let (stream, updates) = shared.streams.subscribe(&core, key.clone(), client.clone());
        let (grid, changes) = match grid {
            Some((grid, changes)) => (Some(grid), Some(changes)),
            None => (None, None),
        };
        let inner = Arc::new(Inner {
            core: core.clone(),
            shared: shared.clone(),
            key: key.clone(),
            client,
            viewer: grid.as_ref().map_or(0, |grid| grid.open_viewer()),
            grid,
            data: Mutex::new(Data {
                state: ViewerState {
                    position: None,
                    count: None,
                    tile: None,
                    tile_after: None,
                    has_previous: false,
                    has_next: false,
                    item: None,
                    status: ViewerStatus::Loading,
                    details: None,
                },
                version: 1,
                step: 1,
                reads: 0,
                waiting: false,
                reads_out: 0,
                target,
                read: ReadStep::Needed,
                reread: false,
                read_failure: None,
                absent: None,
                fields: None,
                fields_stale: false,
                owed: false,
                base: None,
                pending: HashMap::new(),
            }),
            listeners: Listeners::default(),
            wake: Notify::new(),
            stopped: AtomicBool::new(false),
        });
        let observer: Weak<Inner> = Arc::downgrade(&inner);
        shared.states.observe(observer);
        let announcer = core.spawn(inner.clone().announce());
        let events = core.spawn(follow_events(inner.clone(), stream, updates));
        let grid_task = changes.map(|changes| core.spawn(follow_grid(inner.clone(), changes)));
        // Watched before the item is read, so that no later choice is missed.
        let address = inner
            .client
            .watch_address()
            .map(|chosen| core.spawn(follow_address(inner.clone(), chosen)));
        inner.advance();
        Arc::new(ItemViewer {
            _address: address,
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
            if data.owed {
                data.reread = true;
            }
        });
    }

    /// Adds a tag to the item `item`: one there is, or by a name, which is the tag of
    /// that name or alias and is made when there is none. Answers once the library has.
    /// The tag shows with the first read that has it, at the latest the one after the
    /// answer.
    pub async fn add_tag(&self, item: String, tag: TagToAdd) -> Result<(), EditError> {
        let wait = self.inner.take_edit(&item, |_| {
            Ok((Effect::Nothing, Change::Tags(add_tag_change(&tag)?)))
        })?;
        states::answer_of(wait).await
    }

    /// Removes the tag `tag` from the item `item`. Answers once the library has.
    pub async fn remove_tag(&self, item: String, tag: i64) -> Result<(), EditError> {
        let wait = self.inner.take_edit(&item, |_| {
            Ok((Effect::RemoveTag(tag), Change::Tags(remove_tag_change(tag))))
        })?;
        states::answer_of(wait).await
    }

    /// Files the item `item` into the regular collection `collection`, at its end. Answers
    /// once the library has. The collection shows with the first read that has it, at the
    /// latest the one after the answer.
    pub async fn file(&self, item: String, collection: i64) -> Result<(), EditError> {
        let id: ItemId = item.parse().map_err(|_| EditError::Gone)?;
        let change = CollectionItemsChange {
            add: vec![id],
            ..CollectionItemsChange::default()
        };
        let change = Change::Collection(CollectionId(collection), change);
        let wait = self
            .inner
            .take_edit(&item, |_| Ok((Effect::Nothing, change)))?;
        states::answer_of(wait).await
    }

    /// Takes the item `item` out of the collection `collection`. Answers once the library
    /// has.
    pub async fn unfile(&self, item: String, collection: i64) -> Result<(), EditError> {
        let id: ItemId = item.parse().map_err(|_| EditError::Gone)?;
        let change = CollectionItemsChange {
            remove: vec![id],
            ..CollectionItemsChange::default()
        };
        let change = Change::Collection(CollectionId(collection), change);
        let wait = self.inner.take_edit(&item, |_| {
            Ok((Effect::RemoveCollection(collection), change))
        })?;
        states::answer_of(wait).await
    }

    /// Sets a field of the item `item` by its key: `title`, `description`, a built-in
    /// field a person sets (`rating`, `artist`, `album`, `source`, `date`) or a custom field.
    /// Text and a web address that are blank once trimmed clear it. Answers once the
    /// library has.
    pub async fn set_field(
        &self,
        item: String,
        key: String,
        value: DetailsValue,
    ) -> Result<(), EditError> {
        let wait = self.inner.take_edit(&item, |fields| {
            let checked = edit::checked(&key, Some(value), fields)?;
            Ok((checked.effect, Change::Fields(checked.change)))
        })?;
        states::answer_of(wait).await
    }

    /// Clears a field of the item `item` by its key, as `set_field` names it. Answers
    /// once the library has.
    pub async fn clear_field(&self, item: String, key: String) -> Result<(), EditError> {
        let wait = self.inner.take_edit(&item, |fields| {
            let checked = edit::checked(&key, None, fields)?;
            Ok((checked.effect, Change::Fields(checked.change)))
        })?;
        states::answer_of(wait).await
    }
}
