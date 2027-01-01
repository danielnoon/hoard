//! The lists of tags a tree and a chooser are drawn from (docs/design/core.md, "Tags").

use std::collections::HashSet;
use std::future::Future;
use std::pin::pin;
use std::sync::{Arc, Mutex};
use std::task::Poll;

use hoard_api::{ServerEvent, TagId, TagSummary, TagsQuery};
use tokio::sync::Notify;

use super::{PAGE, ShellError, ShellModel};
use crate::api::{ApiClient, ClientError};
use crate::events::{Connection, EventStream, Subscription, Update};
use crate::grid::{GridFailure, PathStep};
use crate::listener::ListenerError;
use crate::runtime::Task;

/// A tag as a list shows it.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct TagRow {
    pub id: i64,
    pub name: String,
    pub aliases: Vec<String>,
    /// Items carrying it or a tag beneath it.
    pub item_count: u64,
    pub has_children: bool,
    /// From the top level, for a search's results; empty in a list of children.
    pub path: Vec<PathStep>,
    /// The alias a search matched, when the name did not.
    pub matched_alias: Option<String>,
}

impl From<TagSummary> for TagRow {
    fn from(tag: TagSummary) -> Self {
        TagRow {
            id: tag.id.0,
            name: tag.name,
            aliases: tag.aliases,
            item_count: tag.item_count,
            has_children: tag.child_count > 0,
            path: (tag.path.into_iter())
                .map(|step| PathStep {
                    id: step.id.0,
                    name: step.name,
                })
                .collect(),
            matched_alias: tag.alias,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum TagListState {
    /// The rows were never read, and are being.
    Reading,
    Ready,
    /// The last read failed. The rows are as they were, but for `Gone`, which has none.
    Failed {
        reason: GridFailure,
    },
}

/// Told after each change of a list's state or rows. Called on a core thread, one call at
/// a time, never with a lock of the list held.
#[uniffi::export(foreign)]
pub trait TagListListener: Send + Sync {
    /// The state or the rows changed.
    fn on_change(&self, state: TagListState) -> Result<(), ListenerError>;
}

/// What a list holds.
enum Of {
    /// The children of a tag, or the top level.
    Children(Option<TagId>),
    /// The tags a text finds anywhere.
    Search(String),
}

struct Shown {
    state: TagListState,
    rows: Vec<TagRow>,
}

struct Inner {
    shown: Mutex<Shown>,
    /// Holds one `reload` until the task takes it.
    reload: Notify,
}

/// A list of tags, read whole and read again when the library's tags change, until it is
/// dropped.
#[derive(uniffi::Object)]
pub struct TagList {
    _task: Task,
    inner: Arc<Inner>,
}

#[uniffi::export]
impl TagList {
    pub fn state(&self) -> TagListState {
        self.inner
            .shown
            .lock()
            .expect("tag list lock")
            .state
            .clone()
    }

    pub fn rows(&self) -> Vec<TagRow> {
        self.inner.shown.lock().expect("tag list lock").rows.clone()
    }

    /// Reads the list again.
    pub fn reload(&self) {
        self.inner.reload.notify_one();
    }
}

#[uniffi::export]
impl ShellModel {
    /// The children of the tag `parent`, or the top level, in the library the shell shows
    /// now. Its counts are as of the last read.
    pub fn tag_list(
        &self,
        parent: Option<i64>,
        listener: Arc<dyn TagListListener>,
    ) -> Result<Arc<TagList>, ShellError> {
        self.list_of(Of::Children(parent.map(TagId)), listener)
    }

    /// The tags `text` finds anywhere in the tree, by name or alias.
    pub fn tag_search(
        &self,
        text: String,
        listener: Arc<dyn TagListListener>,
    ) -> Result<Arc<TagList>, ShellError> {
        self.list_of(Of::Search(text), listener)
    }
}

impl ShellModel {
    fn list_of(
        &self,
        of: Of,
        listener: Arc<dyn TagListListener>,
    ) -> Result<Arc<TagList>, ShellError> {
        let (key, client) = self.library().map_err(|_| ShellError::NoLibrary)?;
        let core = &self.inner.core;
        let (stream, updates) = (self.inner.shared.streams).subscribe(core, key, client.clone());
        let inner = Arc::new(Inner {
            shown: Mutex::new(Shown {
                state: TagListState::Reading,
                rows: Vec::new(),
            }),
            reload: Notify::new(),
        });
        let reader = Reader {
            inner: inner.clone(),
            client,
            of,
            listener: Some(listener),
        };
        Ok(Arc::new(TagList {
            _task: core.spawn(reader.follow(stream, updates)),
            inner,
        }))
    }
}

/// What the list's task woke for.
enum Step {
    /// An update, or the end of the stream.
    Update(Option<Update>),
    Reload,
    /// Nothing is ready (when asked not to wait).
    Idle,
}

/// The next update or `reload`; with `wait` false, only what is ready now. Not tokio's
/// `select!`, which the Android build leaves out.
async fn step(updates: &mut Option<Subscription>, reload: &Notify, wait: bool) -> Step {
    let mut next = pin!(async {
        match updates {
            Some(updates) => updates.next().await,
            None => std::future::pending().await,
        }
    });
    let mut reloaded = pin!(reload.notified());
    std::future::poll_fn(|cx| {
        if let Poll::Ready(update) = next.as_mut().poll(cx) {
            return Poll::Ready(Step::Update(update));
        }
        if reloaded.as_mut().poll(cx).is_ready() {
            return Poll::Ready(Step::Reload);
        }
        if wait {
            Poll::Pending
        } else {
            Poll::Ready(Step::Idle)
        }
    })
    .await
}

/// Whether `update` may have changed a list. The counts are of the items this device sees,
/// so a change of the user counts; a change of items does not, and `reload` brings the
/// counts.
fn asks_for_a_read(update: &Update) -> bool {
    matches!(
        update,
        Update::Connection(Connection::Connected)
            | Update::Event(
                ServerEvent::Reset
                    | ServerEvent::TagsChanged { .. }
                    | ServerEvent::MeChanged { .. }
            )
    )
}

/// What a list's task holds.
struct Reader {
    inner: Arc<Inner>,
    client: ApiClient,
    of: Of,
    /// Dropped when it returns an error.
    listener: Option<Arc<dyn TagListListener>>,
}

impl Reader {
    /// Reads the list, and again when it may have changed, holding the stream until dropped.
    /// Every update that is ready is taken before anything is read, so that a burst of
    /// notices costs one read in flight and one after it.
    async fn follow(mut self, _stream: Arc<EventStream>, updates: Subscription) {
        let mut updates = Some(updates);
        let mut wanted = true;
        let mut read_once = false;
        loop {
            match step(&mut updates, &self.inner.reload, !wanted).await {
                // The stream ended, for good: `reload` still works.
                Step::Update(None) => updates = None,
                Step::Update(Some(update)) => wanted |= asks_for_a_read(&update),
                Step::Reload => wanted = true,
                Step::Idle => {
                    wanted = false;
                    if !read_once {
                        self.show(TagListState::Reading, None);
                    }
                    match self.read().await {
                        Ok(rows) => {
                            read_once = true;
                            self.show(TagListState::Ready, Some(rows));
                        }
                        Err(error) => {
                            let reason = GridFailure::from(error);
                            let rows = (reason == GridFailure::Gone).then(Vec::new);
                            self.show(TagListState::Failed { reason }, rows);
                        }
                    }
                }
            }
        }
    }

    /// Every tag of the list, in the library's order, a page at a time on one snapshot.
    async fn read(&self) -> Result<Vec<TagRow>, ClientError> {
        let (parent, text) = match &self.of {
            Of::Children(parent) => (*parent, None),
            Of::Search(text) => (None, Some(text)),
        };
        let mut rows = Vec::new();
        let mut seen = HashSet::new();
        let (mut offset, mut until) = (0, None);
        loop {
            let query = TagsQuery {
                parent,
                text: text.cloned(),
                offset,
                limit: PAGE,
                until,
            };
            let range = match self.client.tags(query).await {
                // A text the library refuses, as one too long, is no tag's name.
                Err(ClientError::Refused { status: 400, .. }) if text.is_some() => {
                    return Ok(Vec::new());
                }
                answer => answer?,
            };
            until = range.until;
            let got = range.tags.len();
            offset += got as u32;
            // A tag a shift of positions shows twice is kept once.
            let new = range.tags.into_iter().filter(|tag| seen.insert(tag.id));
            rows.extend(new.map(TagRow::from));
            if got == 0 || u64::from(offset) >= range.total {
                return Ok(rows);
            }
        }
    }

    /// Sets the state, and the rows if given; a change of either is told.
    fn show(&mut self, state: TagListState, rows: Option<Vec<TagRow>>) {
        {
            let mut shown = self.inner.shown.lock().expect("tag list lock");
            let same_rows = rows.as_ref().is_none_or(|rows| *rows == shown.rows);
            if shown.state == state && same_rows {
                return;
            }
            shown.state = state.clone();
            if let Some(rows) = rows {
                shown.rows = rows;
            }
        }
        if let Some(listener) = &self.listener
            && listener.on_change(state).is_err()
        {
            self.listener = None;
        }
    }
}
