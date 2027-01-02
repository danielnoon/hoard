//! The event hub: what the server tells clients over their event streams
//! (docs/design/server.md, "Events").
//!
//! Every event gets the next number of one sequence, under the lock that appends it to the
//! ring of the last [`BUFFER`] events and sends it to the open streams, so the ring's
//! order, the order streams see and the IDs agree. A stream that resumes is given what the
//! ring holds after the event it saw last, copied under the same lock it subscribes
//! under, so nothing is lost or doubled between the two.

use std::collections::VecDeque;
use std::fmt;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use hoard_api::{ItemId, JobHappened, Place, RefusalReason, ServerEvent};
use tokio::sync::broadcast::{self, error::RecvError};
use tokio::sync::watch;
use tokio::task::JoinHandle;

use crate::jobs;

/// How many events the hub keeps for streams that resume, and how far a stream may fall
/// behind before it misses some.
pub const BUFFER: usize = 1024;

/// How long a stream stays quiet before it carries a comment, so that the client and
/// anything between can tell a quiet stream from a dead one.
pub const KEEP_ALIVE: Duration = Duration::from_secs(15);

/// The most items a notice of a change over a selection names.
pub const MOST_NAMED: usize = 500;

/// The hub. Clones share it.
#[derive(Clone, Debug)]
pub struct Events {
    inner: Arc<Inner>,
}

#[derive(Debug)]
struct Inner {
    /// Chosen at each start, so that an ID from another start is told apart.
    instance: String,
    keep_alive: Duration,
    ring: Mutex<Ring>,
    sender: broadcast::Sender<Published>,
    /// Marked changed whenever a user or device changes.
    accounts: watch::Sender<()>,
    stopping: watch::Sender<bool>,
}

#[derive(Debug, Default)]
struct Ring {
    /// The sequence of the latest event, 0 before the first.
    latest: u64,
    /// The sequence of the latest event the ring has let go, 0 before the first: a
    /// stream that saw one before it may have missed some.
    dropped: u64,
    /// The events kept, which are all but the live-only ones.
    events: VecDeque<Published>,
}

/// An event as the hub publishes it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Published {
    sequence: u64,
    /// `<instance>-<sequence>`, the SSE `id`.
    pub id: String,
    pub event: ServerEvent,
    /// Whether only those who see sensitive items may be sent it.
    pub hidden: bool,
    /// The only user whose streams may be sent it, when it is for one user.
    pub for_user: Option<i64>,
}

/// A change to items, for [`Events::items_changed`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ItemsChange {
    /// The items; none when `many`.
    pub items: Vec<ItemId>,
    /// Whether the change is of more than [`MOST_NAMED`] items, which are not named.
    pub many: bool,
    /// The places the items were in before the change or are in after it.
    pub places: Vec<Place>,
    /// The device that made the change; `None` for the server's own work.
    pub device: Option<i64>,
    /// Whether the items were sensitive before the change and after it; a notice about
    /// items sensitive both before and after goes only to those who see them.
    pub hidden: bool,
}

/// A refused item, for [`Events::item_refused`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Refusal {
    pub item: ItemId,
    pub reason: RefusalReason,
    /// The device that committed the item, or that added the page refused last.
    pub device: Option<i64>,
    /// Whether the item was sensitive: its notice goes only to those who see sensitive
    /// items, as its ready notice would have.
    pub hidden: bool,
}

/// A page refused by itself, for [`Events::page_refused`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PageRefusal {
    pub item: ItemId,
    pub page: i64,
    pub reason: RefusalReason,
    /// The device that added the file.
    pub device: Option<i64>,
    /// Whether the item is sensitive: as [`Refusal::hidden`].
    pub hidden: bool,
}

/// How far an item's conversion has got, for [`Events::converting`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Conversion {
    pub item: ItemId,
    /// The page being converted.
    pub page: i64,
    /// Milliseconds converted, of `total`.
    pub done: u64,
    /// The item's whole length in milliseconds.
    pub total: u64,
    /// Whether the item is sensitive: its progress goes only to those who see sensitive
    /// items, as its ready notice will.
    pub hidden: bool,
}

/// What a job's ending publishes once its write has committed: a change to items, an item
/// refused, or a page of one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Notice {
    Items(ItemsChange),
    Refused(Refusal),
    PageRefused(PageRefusal),
}

/// What a stream is to do next.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Next {
    /// Send this, if whoever holds the stream may see it.
    Event(Published),
    /// A user or device changed: look again at who holds the stream.
    AccountsChanged,
}

impl Events {
    /// A hub with a fresh instance and the [`KEEP_ALIVE`] interval.
    pub fn new() -> Events {
        Events::with_keep_alive(KEEP_ALIVE)
    }

    /// A hub whose streams carry a keep-alive at `interval`; for tests.
    pub fn with_keep_alive(interval: Duration) -> Events {
        let (sender, _) = broadcast::channel(BUFFER);
        Events {
            inner: Arc::new(Inner {
                instance: instance(),
                keep_alive: interval,
                ring: Mutex::default(),
                sender,
                accounts: watch::Sender::new(()),
                stopping: watch::Sender::new(false),
            }),
        }
    }

    /// How long a stream may be quiet before it carries a keep-alive.
    pub fn keep_alive(&self) -> Duration {
        self.inner.keep_alive
    }

    /// Publishes a change to items. Called after the write that made it has committed.
    pub fn items_changed(&self, change: ItemsChange) {
        let ItemsChange {
            items,
            many,
            places,
            device,
            hidden,
        } = change;
        self.publish(
            ServerEvent::ItemsChanged {
                items,
                many,
                places,
                device,
            },
            hidden,
            None,
        );
    }

    /// Publishes that an item was refused, to the streams its ready notice would have
    /// reached. Called after the write that refused it has committed.
    pub fn item_refused(&self, refusal: Refusal) {
        let Refusal {
            item,
            reason,
            device,
            hidden,
        } = refusal;
        self.publish(
            ServerEvent::ItemRefused {
                item,
                reason,
                device,
            },
            hidden,
            None,
        );
    }

    /// Publishes that a page of an item was refused by itself, to the streams that would be
    /// told of its item's refusal. Called after the write that refused it has committed.
    pub fn page_refused(&self, refusal: PageRefusal) {
        let PageRefusal {
            item,
            page,
            reason,
            device,
            hidden,
        } = refusal;
        self.publish(
            ServerEvent::PageRefused {
                item,
                page,
                reason,
                device,
            },
            hidden,
            None,
        );
    }

    /// Publishes how far an item's conversion has got, to the open streams its ready
    /// notice will reach. Live only: the ring does not keep it, so a stream that resumes
    /// is not sent it again, and a conversion's events, one a second, do not turn the
    /// ring over.
    pub fn converting(&self, conversion: Conversion) {
        let Conversion {
            item,
            page,
            done,
            total,
            hidden,
        } = conversion;
        self.send(
            ServerEvent::Converting {
                item,
                page,
                done,
                total,
            },
            hidden,
            None,
            false,
        );
    }

    /// Publishes a job's notice, of any kind.
    pub fn notice(&self, notice: Notice) {
        match notice {
            Notice::Items(change) => self.items_changed(change),
            Notice::Refused(refusal) => self.item_refused(refusal),
            Notice::PageRefused(refusal) => self.page_refused(refusal),
        }
    }

    /// Publishes that a code was used, for the streams of the user who made it only.
    /// Called after the write that used it has committed.
    pub fn code_used(&self, maker: i64, code: i64, used_by: String) {
        self.publish(ServerEvent::CodeUsed { code, used_by }, false, Some(maker));
    }

    /// Publishes that the tag tree changed, for every stream. Called after the write
    /// that made it has committed.
    pub fn tags_changed(&self, device: Option<i64>) {
        self.publish(ServerEvent::TagsChanged { device }, false, None);
    }

    /// Publishes that a collection itself changed, for every stream. Called after the
    /// write that made it has committed.
    pub fn collections_changed(&self, device: Option<i64>) {
        self.publish(ServerEvent::CollectionsChanged { device }, false, None);
    }

    /// Publishes that a field definition changed, for every stream. Called after the
    /// write that made it has committed.
    pub fn fields_changed(&self, device: Option<i64>) {
        self.publish(ServerEvent::FieldsChanged { device }, false, None);
    }

    /// Publishes that a user's own account changed, for the streams of that user only.
    /// Called after the write that made it has committed.
    pub fn me_changed(&self, user: i64, device: Option<i64>) {
        self.publish(ServerEvent::MeChanged { device }, false, Some(user));
    }

    /// Publishes that the network listener was opened or closed, for every stream: it
    /// says only that the switch changed, which anyone may ask. Called once the listener
    /// has opened or closed.
    pub fn sharing_changed(&self, device: Option<i64>) {
        self.publish(ServerEvent::SharingChanged { device }, false, None);
    }

    /// Forwards job events until the sender closes. When this falls behind, the job
    /// events it missed are dropped and logged, and every stream is sent a reset in
    /// their place.
    pub fn forward_jobs(&self, mut jobs: broadcast::Receiver<jobs::Event>) -> JoinHandle<()> {
        let events = self.clone();
        tokio::spawn(async move {
            loop {
                match jobs.recv().await {
                    Ok(event) => events.publish(
                        ServerEvent::Job {
                            job: event.id,
                            kind: event.kind.to_owned(),
                            happened: event.happened.into(),
                        },
                        false,
                        None,
                    ),
                    Err(RecvError::Lagged(missed)) => {
                        tracing::warn!("{missed} job events were not passed on to event streams");
                        events.publish(ServerEvent::Reset, false, None);
                    }
                    Err(RecvError::Closed) => break,
                }
            }
        })
    }

    /// Tells open streams to look again at who holds them.
    pub fn accounts_changed(&self) {
        self.inner.accounts.send_replace(());
    }

    /// Ends every open stream, and every one opened afterwards.
    pub fn stop(&self) {
        self.inner.stopping.send_replace(true);
    }

    /// A stream that saw `last` last: what it should get first, then live events. With
    /// no `last` it starts with live events; with one from another instance, older than
    /// the ring holds, or that does not parse, it starts with [`ServerEvent::Reset`]. The
    /// subscription also holds the latest event's ID as it subscribed
    /// ([`Subscription::latest_id`]).
    pub fn subscribe(&self, last: Option<&str>) -> Subscription {
        let ring = self.ring();
        // Under the lock that publishing holds, so the replay ends where live events
        // begin.
        let receiver = self.inner.sender.subscribe();
        let mut skip_through = 0;
        let pending = match last.map(|last| self.after(&ring, last)) {
            None => VecDeque::new(),
            Some(Some(replay)) => replay,
            Some(None) => {
                skip_through = ring.latest;
                VecDeque::from([self.reset(ring.latest)])
            }
        };
        let latest = self.id(ring.latest);
        drop(ring);
        Subscription {
            events: self.clone(),
            latest,
            pending,
            receiver,
            skip_through,
            accounts: self.inner.accounts.subscribe(),
            stopping: self.inner.stopping.subscribe(),
        }
    }

    /// Numbers `event`, keeps it in the ring and sends it to open streams, all under the
    /// ring's lock.
    fn publish(&self, event: ServerEvent, hidden: bool, for_user: Option<i64>) {
        self.send(event, hidden, for_user, true);
    }

    /// Numbers `event` and sends it to open streams, keeping it in the ring when `keep`,
    /// all under the ring's lock.
    fn send(&self, event: ServerEvent, hidden: bool, for_user: Option<i64>, keep: bool) {
        let mut ring = self.ring();
        ring.latest += 1;
        let published = Published {
            sequence: ring.latest,
            id: self.id(ring.latest),
            event,
            hidden,
            for_user,
        };
        if keep {
            if ring.events.len() == BUFFER
                && let Some(dropped) = ring.events.pop_front()
            {
                ring.dropped = dropped.sequence;
            }
            ring.events.push_back(published.clone());
        }
        // An error means no stream is open.
        let _ = self.inner.sender.send(published);
    }

    /// What the ring holds after `last`, or `None` when that cannot be told: an ID of
    /// another instance, one the ring has dropped or not reached, or not an ID.
    fn after(&self, ring: &Ring, last: &str) -> Option<VecDeque<Published>> {
        let (instance, sequence) = last.rsplit_once('-')?;
        if instance != self.inner.instance || !sequence.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        let sequence: u64 = sequence.parse().ok()?;
        if sequence > ring.latest || sequence < ring.dropped {
            return None;
        }
        Some(
            ring.events
                .iter()
                .filter(|event| event.sequence > sequence)
                .cloned()
                .collect(),
        )
    }

    /// A reset, under the ID of the latest event it covers, so that a stream resumed from
    /// it misses nothing after.
    fn reset(&self, latest: u64) -> Published {
        Published {
            sequence: latest,
            id: self.id(latest),
            event: ServerEvent::Reset,
            hidden: false,
            for_user: None,
        }
    }

    fn id(&self, sequence: u64) -> String {
        format!("{}-{sequence}", self.inner.instance)
    }

    fn ring(&self) -> std::sync::MutexGuard<'_, Ring> {
        // Nothing panics while holding it, and a ring is whole between statements.
        self.inner
            .ring
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }
}

/// 8 random bytes as 16 hex digits. Should the operating system give none, the time
/// stands in: an instance needs to differ from the last start's, not to be secret.
fn instance() -> String {
    let mut bytes = [0u8; 8];
    if getrandom::fill(&mut bytes).is_err() {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        bytes = (nanos as u64).to_be_bytes();
    }
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

impl From<jobs::Happened> for JobHappened {
    fn from(happened: jobs::Happened) -> Self {
        use jobs::Happened;
        match happened {
            Happened::Started { attempt } => JobHappened::Started { attempt },
            Happened::Progress { done, total } => JobHappened::Progress { done, total },
            Happened::Succeeded => JobHappened::Succeeded,
            Happened::Retrying { at, error } => JobHappened::Retrying { at, error },
            Happened::Failed { error } => JobHappened::Failed { error },
            Happened::Requeued => JobHappened::Requeued,
        }
    }
}

impl Default for Events {
    fn default() -> Self {
        Events::new()
    }
}

/// One stream's view of the hub.
pub struct Subscription {
    events: Events,
    /// The latest event's ID when it subscribed: `<instance>-0` before the first.
    latest: String,
    /// Sent before anything live: a replay, or a reset.
    pending: VecDeque<Published>,
    receiver: broadcast::Receiver<Published>,
    /// Live events up to this sequence are covered by a reset already sent.
    skip_through: u64,
    accounts: watch::Receiver<()>,
    stopping: watch::Receiver<bool>,
}

impl fmt::Debug for Subscription {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Subscription")
            .field("pending", &self.pending.len())
            .field("skip_through", &self.skip_through)
            .finish_non_exhaustive()
    }
}

impl Subscription {
    /// The ID of the latest event published before this subscribed, `<instance>-0` when
    /// there was none: a stream resumed from it misses nothing this one gets.
    pub fn latest_id(&self) -> &str {
        &self.latest
    }

    /// What the stream is to do next; `None` once the hub is stopped.
    ///
    /// Stopping comes first, then a change to accounts, so that it applies to the events
    /// already waiting; then the replay or reset, then live events. A stream more than
    /// [`BUFFER`] events behind is given a reset and goes on with the events after it.
    pub async fn next(&mut self) -> Option<Next> {
        loop {
            if *self.stopping.borrow() {
                return None;
            }
            if self.accounts.has_changed().unwrap_or(false) {
                self.accounts.borrow_and_update();
                return Some(Next::AccountsChanged);
            }
            if let Some(published) = self.pending.pop_front() {
                return Some(Next::Event(published));
            }
            tokio::select! {
                biased;
                _ = self.stopping.wait_for(|stopping| *stopping) => return None,
                changed = self.accounts.changed() => {
                    // The hub holds the sender, so this does not fail while it lives.
                    changed.ok()?;
                    self.accounts.mark_changed();
                }
                received = self.receiver.recv() => match received {
                    Ok(published) if published.sequence <= self.skip_through => {}
                    Ok(published) => return Some(Next::Event(published)),
                    Err(RecvError::Lagged(_)) => {
                        let latest = self.events.ring().latest;
                        self.skip_through = latest;
                        self.pending.push_back(self.events.reset(latest));
                    }
                    Err(RecvError::Closed) => return None,
                },
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scratch::HANG;
    use std::sync::atomic::{AtomicU64, Ordering};

    fn change(n: u8) -> ItemsChange {
        ItemsChange {
            items: vec![ItemId::new_v7(u64::from(n), [n; 10])],
            many: false,
            places: vec![Place::All],
            device: Some(i64::from(n)),
            hidden: false,
        }
    }

    /// The event [`change`]`(n)` publishes.
    fn change_event(n: u8) -> ServerEvent {
        let ItemsChange {
            items,
            places,
            device,
            ..
        } = change(n);
        ServerEvent::ItemsChanged {
            items,
            many: false,
            places,
            device,
        }
    }

    /// What `subscription.next()` gives when polled once outside tokio's coop budget.
    async fn polled_once(subscription: &mut Subscription) -> std::task::Poll<Option<Next>> {
        let mut next = Box::pin(tokio::task::unconstrained(subscription.next()));
        std::future::poll_fn(|cx| std::task::Poll::Ready(next.as_mut().poll(cx))).await
    }

    fn item_of(next: Option<Next>) -> (String, ItemId) {
        match next {
            Some(Next::Event(Published {
                id,
                event: ServerEvent::ItemsChanged { items, .. },
                ..
            })) => (id, items[0]),
            other => panic!("not a change to items: {other:?}"),
        }
    }

    fn reset_of(next: Option<Next>) -> String {
        match next {
            Some(Next::Event(Published {
                id,
                event: ServerEvent::Reset,
                hidden: false,
                ..
            })) => id,
            other => panic!("not a reset: {other:?}"),
        }
    }

    /// Publishes a sentinel change and reads `subscription` up to it, which must come
    /// with nothing else before it: the hub delivers in publish order, so whatever the
    /// test ruled out would have come first. Sentinels of earlier calls, still waiting in
    /// `subscription`, are skipped.
    async fn nothing_before_the_sentinel(events: &Events, subscription: &mut Subscription) {
        static MADE: AtomicU64 = AtomicU64::new(0);
        let made = MADE.fetch_add(1, Ordering::Relaxed);
        let is_sentinel =
            |item: &ItemId| item.as_bytes()[..6] == [0; 6] && item.as_bytes()[14..] == [0xee, 0xee];
        let mut random = [0xee; 10];
        random[..8].copy_from_slice(&made.to_be_bytes());
        let own = ItemId::new_v7(0, random);
        events.items_changed(ItemsChange {
            items: vec![own],
            many: false,
            places: vec![Place::All],
            device: None,
            hidden: false,
        });
        loop {
            let next = tokio::time::timeout(HANG, subscription.next())
                .await
                .expect("the sentinel came in time");
            match next {
                Some(Next::Event(Published {
                    event: ServerEvent::ItemsChanged { items, .. },
                    ..
                })) if items.len() == 1 && is_sentinel(&items[0]) => {
                    if items[0] == own {
                        return;
                    }
                }
                other => panic!("the subscription was not quiet: {other:?}"),
            }
        }
    }

    #[tokio::test]
    async fn events_are_numbered_in_order_under_the_instance() {
        let events = Events::new();
        let mut live = events.subscribe(None);
        events.items_changed(change(1));
        events.items_changed(change(2));
        let (first, item) = item_of(live.next().await);
        assert_eq!(item, change(1).items[0]);
        let (second, _) = item_of(live.next().await);
        let (instance, sequence) = first.rsplit_once('-').unwrap();
        assert_eq!(instance.len(), 16);
        assert!(instance.bytes().all(|b| b.is_ascii_hexdigit()));
        assert_eq!(sequence, "1");
        assert_eq!(second, format!("{instance}-2"));
        assert_ne!(Events::new().inner.instance, events.inner.instance);
        nothing_before_the_sentinel(&events, &mut live).await;
    }

    #[tokio::test]
    async fn a_change_carries_what_it_was_given() {
        let events = Events::new();
        let mut live = events.subscribe(None);
        let hidden = ItemsChange {
            places: vec![Place::Inbox, Place::Trash],
            device: None,
            hidden: true,
            ..change(4)
        };
        events.items_changed(hidden.clone());
        let Some(Next::Event(published)) = live.next().await else {
            panic!("no event");
        };
        assert!(published.hidden);
        assert_eq!(
            published.event,
            ServerEvent::ItemsChanged {
                items: hidden.items,
                many: false,
                places: vec![Place::Inbox, Place::Trash],
                device: None,
            }
        );
    }

    #[tokio::test]
    async fn a_refusal_carries_what_it_was_given_and_is_hidden_as_the_item_was() {
        let events = Events::new();
        let mut live = events.subscribe(None);
        for hidden in [false, true] {
            events.notice(Notice::Refused(Refusal {
                item: ItemId::new_v7(1, [hidden as u8; 10]),
                reason: RefusalReason::NotMedia,
                device: Some(3),
                hidden,
            }));
            let Some(Next::Event(published)) = live.next().await else {
                panic!("no event");
            };
            assert_eq!(published.hidden, hidden);
            assert_eq!(published.for_user, None);
            assert_eq!(
                published.event,
                ServerEvent::ItemRefused {
                    item: ItemId::new_v7(1, [hidden as u8; 10]),
                    reason: RefusalReason::NotMedia,
                    device: Some(3),
                }
            );
        }
    }

    #[tokio::test]
    async fn a_conversions_progress_carries_what_it_was_given_and_is_hidden_as_the_item_is() {
        let events = Events::new();
        let mut live = events.subscribe(None);
        for hidden in [false, true] {
            let item = ItemId::new_v7(1, [hidden as u8; 10]);
            events.converting(Conversion {
                item,
                page: 7,
                done: 1_500,
                total: 60_000,
                hidden,
            });
            let Some(Next::Event(published)) = live.next().await else {
                panic!("no event");
            };
            assert_eq!(published.hidden, hidden);
            assert_eq!(published.for_user, None);
            assert_eq!(
                published.event,
                ServerEvent::Converting {
                    item,
                    page: 7,
                    done: 1_500,
                    total: 60_000,
                }
            );
        }
    }

    #[tokio::test]
    async fn a_conversions_progress_is_live_only_and_neither_replayed_nor_turns_the_ring_over() {
        let events = Events::new();
        events.items_changed(change(1));
        let first = events.subscribe(None).latest_id().to_owned();
        let progress = |done| Conversion {
            item: ItemId::new_v7(1, [9; 10]),
            page: 7,
            done,
            total: 60_000,
            hidden: false,
        };
        // More than the ring holds.
        for done in 0..BUFFER as u64 + 10 {
            events.converting(progress(done));
        }
        events.items_changed(change(2));
        // Resumed from before them, a stream is sent the kept change alone, no reset.
        let mut resumed = events.subscribe(Some(&first));
        let Some(Next::Event(published)) = resumed.next().await else {
            panic!("no event");
        };
        assert_eq!(published.event, change_event(2));
        // A live stream is sent them.
        let mut live = events.subscribe(None);
        events.converting(progress(5));
        let Some(Next::Event(published)) = live.next().await else {
            panic!("no event");
        };
        assert!(matches!(
            published.event,
            ServerEvent::Converting { done: 5, .. }
        ));
        // Resumed from a live-only event's ID, nothing is missed.
        let mut after = events.subscribe(Some(&published.id));
        events.items_changed(change(3));
        let Some(Next::Event(next)) = after.next().await else {
            panic!("no event");
        };
        assert_eq!(next.event, change_event(3));
    }

    #[tokio::test]
    async fn a_used_code_is_published_for_its_maker_and_kept_so_in_the_ring() {
        let events = Events::new();
        let mut live = events.subscribe(None);
        events.code_used(7, 3, "Phone".into());
        events.items_changed(change(1));
        let Some(Next::Event(published)) = live.next().await else {
            panic!("no event");
        };
        assert_eq!(published.for_user, Some(7));
        assert!(!published.hidden);
        assert_eq!(
            published.event,
            ServerEvent::CodeUsed {
                code: 3,
                used_by: "Phone".into()
            }
        );
        let mut resumed = events.subscribe(Some(&format!("{}-0", events.inner.instance)));
        let Some(Next::Event(replayed)) = resumed.next().await else {
            panic!("no event");
        };
        assert_eq!(replayed, published);
        let Some(Next::Event(items)) = live.next().await else {
            panic!("no event");
        };
        assert_eq!(items.for_user, None);
    }

    #[tokio::test]
    async fn the_change_notices_go_to_every_stream_and_the_account_one_to_its_user() {
        let events = Events::new();
        let mut live = events.subscribe(None);
        events.tags_changed(Some(1));
        events.collections_changed(None);
        events.fields_changed(Some(2));
        events.me_changed(7, Some(3));
        events.sharing_changed(Some(4));
        for (event, for_user) in [
            (ServerEvent::TagsChanged { device: Some(1) }, None),
            (ServerEvent::CollectionsChanged { device: None }, None),
            (ServerEvent::FieldsChanged { device: Some(2) }, None),
            (ServerEvent::MeChanged { device: Some(3) }, Some(7)),
            (ServerEvent::SharingChanged { device: Some(4) }, None),
        ] {
            let Some(Next::Event(published)) = live.next().await else {
                panic!("no event");
            };
            assert_eq!(published.event, event);
            assert_eq!(published.for_user, for_user);
            assert!(!published.hidden);
        }
        let mut resumed = events.subscribe(Some(&format!("{}-3", events.inner.instance)));
        let Some(Next::Event(replayed)) = resumed.next().await else {
            panic!("no event");
        };
        assert_eq!(replayed.for_user, Some(7));
    }

    #[tokio::test]
    async fn a_stream_without_a_last_event_starts_with_live_events() {
        let events = Events::new();
        events.items_changed(change(1));
        let mut live = events.subscribe(None);
        nothing_before_the_sentinel(&events, &mut live).await;
        events.items_changed(change(2));
        assert_eq!(item_of(live.next().await).1, change(2).items[0]);
    }

    #[tokio::test]
    async fn a_resume_gets_what_came_after_its_last_event_then_live_ones() {
        let events = Events::new();
        let mut first = events.subscribe(None);
        for n in 1..=3 {
            events.items_changed(change(n));
        }
        let (one, _) = item_of(first.next().await);
        let mut resumed = events.subscribe(Some(&one));
        events.items_changed(change(4));
        for n in 2..=4 {
            assert_eq!(item_of(resumed.next().await).1, change(n).items[0]);
        }
        nothing_before_the_sentinel(&events, &mut resumed).await;
        // From the latest event, nothing to replay.
        let (_, _) = item_of(first.next().await);
        let (_, _) = item_of(first.next().await);
        let (four, _) = item_of(first.next().await);
        let mut caught_up = events.subscribe(Some(&four));
        nothing_before_the_sentinel(&events, &mut caught_up).await;
    }

    #[tokio::test]
    async fn a_resume_from_another_start_a_bad_id_or_the_future_gets_a_reset_first() {
        let events = Events::new();
        events.items_changed(change(1));
        events.items_changed(change(2));
        let instance = events.inner.instance.clone();
        for (round, last) in [
            "0123456789abcdef-1".to_owned(),
            "nonsense".to_owned(),
            String::new(),
            format!("{instance}-x"),
            format!("{instance}--1"),
            format!("{instance}-99"),
        ]
        .into_iter()
        .enumerate()
        {
            let mut subscription = events.subscribe(Some(&last));
            // Each round before this one published a sentinel and a change.
            let latest = 2 + 2 * round;
            assert_eq!(
                reset_of(subscription.next().await),
                format!("{instance}-{latest}"),
                "{last}"
            );
            nothing_before_the_sentinel(&events, &mut subscription).await;
            events.items_changed(change(9));
            assert_eq!(item_of(subscription.next().await).1, change(9).items[0]);
        }
    }

    #[tokio::test]
    async fn a_resume_from_before_the_ring_gets_a_reset_and_one_inside_it_a_replay() {
        let events = Events::new();
        let instance = events.inner.instance.clone();
        for n in 0..BUFFER + 2 {
            events.items_changed(change((n % 200) as u8));
        }
        let latest = BUFFER + 2;
        let mut old = events.subscribe(Some(&format!("{instance}-1")));
        assert_eq!(reset_of(old.next().await), format!("{instance}-{latest}"));
        // The ring holds 3 to 1026, so a stream that saw 2 misses nothing. It is read
        // before a sentinel pushes 3 out of the ring.
        let mut oldest = events.subscribe(Some(&format!("{instance}-2")));
        for sequence in 3..=latest {
            let (id, _) = item_of(oldest.next().await);
            assert_eq!(id, format!("{instance}-{sequence}"));
        }
        nothing_before_the_sentinel(&events, &mut old).await;
        nothing_before_the_sentinel(&events, &mut oldest).await;
    }

    #[tokio::test]
    async fn a_resume_before_the_first_event_is_served() {
        let events = Events::new();
        let instance = events.inner.instance.clone();
        let mut subscription = events.subscribe(Some(&format!("{instance}-0")));
        nothing_before_the_sentinel(&events, &mut subscription).await;
        events.items_changed(change(1));
        let mut from_zero = events.subscribe(Some(&format!("{instance}-0")));
        // The sentinel the first subscription was made quiet with comes first.
        let (_, sentinel) = item_of(from_zero.next().await);
        assert_eq!(sentinel.as_bytes()[14..], [0xee, 0xee]);
        assert_eq!(item_of(from_zero.next().await).1, change(1).items[0]);
    }

    #[tokio::test]
    async fn a_stream_that_falls_too_far_behind_gets_a_reset_and_goes_on_live() {
        let events = Events::new();
        let instance = events.inner.instance.clone();
        let mut keeping_up = events.subscribe(None);
        let mut behind = events.subscribe(None);
        for n in 0..BUFFER {
            events.items_changed(change((n % 200) as u8));
        }
        // Exactly the buffer behind still misses nothing.
        for sequence in 1..=BUFFER {
            let (id, _) = item_of(keeping_up.next().await);
            assert_eq!(id, format!("{instance}-{sequence}"));
        }
        events.items_changed(change(1));
        assert_eq!(
            reset_of(behind.next().await),
            format!("{instance}-{}", BUFFER + 1)
        );
        // What it missed is covered by the reset: reading skips what is still queued for
        // it. Polled once, outside tokio's coop budget, it is pending only once the queue
        // is empty, so nothing it had missed comes out, and another notice does not
        // overflow the queue again.
        assert!(polled_once(&mut behind).await.is_pending());
        // It goes on with what comes after.
        events.items_changed(change(2));
        let (id, item) = item_of(behind.next().await);
        assert_eq!(id, format!("{instance}-{}", BUFFER + 2));
        assert_eq!(item, change(2).items[0]);
    }

    #[tokio::test]
    async fn job_events_are_forwarded_until_their_sender_closes() {
        let events = Events::new();
        let mut live = events.subscribe(None);
        let (sender, receiver) = broadcast::channel(16);
        let forwarder = events.forward_jobs(receiver);
        sender
            .send(jobs::Event {
                id: 5,
                kind: "probe",
                happened: jobs::Happened::Started { attempt: 1 },
            })
            .unwrap();
        sender
            .send(jobs::Event {
                id: 5,
                kind: "probe",
                happened: jobs::Happened::Retrying {
                    at: 10,
                    error: "busy".into(),
                },
            })
            .unwrap();
        for happened in [
            JobHappened::Started { attempt: 1 },
            JobHappened::Retrying {
                at: 10,
                error: "busy".into(),
            },
        ] {
            let Some(Next::Event(published)) = live.next().await else {
                panic!("no event");
            };
            assert!(!published.hidden);
            assert_eq!(
                published.event,
                ServerEvent::Job {
                    job: 5,
                    kind: "probe".into(),
                    happened,
                }
            );
        }
        drop(sender);
        tokio::time::timeout(HANG, forwarder)
            .await
            .expect("the forwarder ends with its sender")
            .unwrap();
    }

    #[tokio::test]
    async fn a_job_event_the_forwarder_misses_brings_a_reset() {
        let events = Events::new();
        let instance = events.inner.instance.clone();
        let mut live = events.subscribe(None);
        let (sender, receiver) = broadcast::channel(2);
        let started = |id| jobs::Event {
            id,
            kind: "probe",
            happened: jobs::Happened::Started { attempt: 1 },
        };
        // Four sent before the forwarder reads any, into room for two: it misses two.
        for id in 1..=4 {
            sender.send(started(id)).unwrap();
        }
        let _forwarder = events.forward_jobs(receiver);
        assert_eq!(reset_of(live.next().await), format!("{instance}-1"));
        for job in [3, 4] {
            let Some(Next::Event(published)) = live.next().await else {
                panic!("no event");
            };
            assert_eq!(
                published.event,
                ServerEvent::Job {
                    job,
                    kind: "probe".into(),
                    happened: JobHappened::Started { attempt: 1 },
                }
            );
        }
        nothing_before_the_sentinel(&events, &mut live).await;
    }

    #[tokio::test]
    async fn a_subscription_knows_the_latest_id_and_resuming_from_it_misses_nothing() {
        let events = Events::new();
        let instance = events.inner.instance.clone();
        let empty = events.subscribe(None);
        assert_eq!(empty.latest_id(), format!("{instance}-0"));
        // Sequence 0 on an empty ring is served, with no reset.
        let mut from_zero = events.subscribe(Some(empty.latest_id()));
        events.items_changed(change(1));
        let (one, item) = item_of(from_zero.next().await);
        assert_eq!(one, format!("{instance}-1"));
        assert_eq!(item, change(1).items[0]);

        let opened = events.subscribe(None);
        assert_eq!(opened.latest_id(), one);
        events.items_changed(change(2));
        let mut resumed = events.subscribe(Some(opened.latest_id()));
        assert_eq!(item_of(resumed.next().await).1, change(2).items[0]);
        nothing_before_the_sentinel(&events, &mut resumed).await;
    }

    #[test]
    fn every_job_happening_is_carried() {
        use jobs::Happened;
        for (happened, carried) in [
            (
                Happened::Started { attempt: 2 },
                JobHappened::Started { attempt: 2 },
            ),
            (
                Happened::Progress { done: 1, total: 2 },
                JobHappened::Progress { done: 1, total: 2 },
            ),
            (Happened::Succeeded, JobHappened::Succeeded),
            (
                Happened::Retrying {
                    at: 3,
                    error: "e".into(),
                },
                JobHappened::Retrying {
                    at: 3,
                    error: "e".into(),
                },
            ),
            (
                Happened::Failed { error: "f".into() },
                JobHappened::Failed { error: "f".into() },
            ),
            (Happened::Requeued, JobHappened::Requeued),
        ] {
            assert_eq!(JobHappened::from(happened), carried);
        }
    }

    #[tokio::test]
    async fn a_change_to_accounts_comes_before_events_already_waiting() {
        let events = Events::new();
        let mut live = events.subscribe(None);
        events.items_changed(change(1));
        events.accounts_changed();
        assert_eq!(live.next().await, Some(Next::AccountsChanged));
        assert_eq!(item_of(live.next().await).1, change(1).items[0]);
        nothing_before_the_sentinel(&events, &mut live).await;
        let mut later = events.subscribe(None);
        nothing_before_the_sentinel(&events, &mut later).await;
    }

    #[tokio::test]
    async fn stopping_ends_open_subscriptions_and_later_ones() {
        let events = Events::new();
        let mut waiting = events.subscribe(None);
        let (parked, is_parked) = tokio::sync::oneshot::channel();
        let waiting = tokio::spawn(async move {
            // Polled once, which finds nothing and parks it, then awaited.
            let mut next = Box::pin(waiting.next());
            let first =
                std::future::poll_fn(|cx| std::task::Poll::Ready(next.as_mut().poll(cx))).await;
            assert!(first.is_pending());
            parked.send(()).unwrap();
            next.await
        });
        is_parked.await.unwrap();
        let mut behind = events.subscribe(None);
        events.stop();
        let ended = tokio::time::timeout(HANG, waiting)
            .await
            .expect("a waiting stream ends at once")
            .unwrap();
        assert_eq!(ended, None);
        events.items_changed(change(1));
        assert_eq!(
            behind.next().await,
            None,
            "nothing more is sent once stopped"
        );
        assert_eq!(events.subscribe(None).next().await, None);
        assert_eq!(events.subscribe(Some("nonsense")).next().await, None);
    }
}
