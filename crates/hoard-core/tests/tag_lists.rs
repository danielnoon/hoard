//! The lists of tags a tree and a chooser are drawn from, against a real `hoard-server`.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use hoard_api::{
    DeviceChange, ItemId, ItemStateChange, ItemTagsChange, NewCollection, NewTag, TagChange,
    TagChoice, TagId, TagsMove,
};
use hoard_core::grid::{GridFailure, PathStep};
use hoard_core::http::HttpMethod;
use hoard_core::http::testing::{At, GatedClient, HANG};
use hoard_core::libraries::HoardCore;
use hoard_core::listener::ListenerError;
use hoard_core::secrets::MemorySecretStore;
use hoard_core::shell::{
    ShellConnection, ShellError, ShellListener, ShellState, TagList, TagListListener, TagListState,
    TagRow,
};
use tokio::sync::watch;

mod support;
use support::scratch::Scratch;
use support::{Counting, Harness};

struct Desktop {
    core: Arc<HoardCore>,
    urls: Arc<Mutex<Vec<String>>>,
    gate: Arc<GatedClient>,
    fail_once: Arc<Mutex<Option<String>>>,
    reject_once: Arc<Mutex<Option<String>>>,
    open: Arc<std::sync::atomic::AtomicUsize>,
    _dir: Scratch,
}

/// A core with `harness` as its bundled library, or with none.
async fn core_of(harness: &Harness, bundled: bool) -> Desktop {
    let dir = Scratch::new();
    let tap = Counting::new(&harness.socket);
    let (urls, gate) = (tap.urls.clone(), tap.gate.clone());
    let (fail_once, open) = (tap.fail_once.clone(), tap.open.clone());
    let reject_once = tap.reject_once.clone();
    let (store, tcp) = (dir.path().join("device"), harness.tcp());
    let core = tokio::task::spawn_blocking(move || {
        HoardCore::new(
            tcp,
            Arc::new(MemorySecretStore::new()),
            store.to_string_lossy().into_owned(),
            bundled.then(|| Arc::new(tap) as _),
            None,
        )
        .expect("a core starts")
    });
    Desktop {
        core: core.await.unwrap(),
        urls,
        gate,
        fail_once,
        reject_once,
        open,
        _dir: dir,
    }
}

/// What a view-model told, and a count of the calls to wait on.
struct Told<T> {
    states: Mutex<Vec<T>>,
    calls: watch::Sender<usize>,
}

impl<T: Clone> Told<T> {
    fn new() -> Arc<Told<T>> {
        Arc::new(Told {
            states: Mutex::new(Vec::new()),
            calls: watch::channel(0).0,
        })
    }

    fn tell(&self, state: T) {
        self.states.lock().unwrap().push(state);
        self.calls.send_modify(|calls| *calls += 1);
    }

    fn states(&self) -> Vec<T> {
        self.states.lock().unwrap().clone()
    }

    /// Waits until `ok`, asked again after each call.
    async fn until(&self, what: &str, ok: impl Fn(&[T]) -> bool) {
        let mut calls = self.calls.subscribe();
        while !ok(&self.states()) {
            let called = tokio::time::timeout(HANG, calls.changed()).await;
            assert!(called.is_ok(), "never: {what}");
        }
    }
}

impl ShellListener for Told<ShellState> {
    fn on_change(&self, state: ShellState) -> Result<(), ListenerError> {
        self.tell(state);
        Ok(())
    }
}

impl TagListListener for Told<TagListState> {
    fn on_change(&self, state: TagListState) -> Result<(), ListenerError> {
        self.tell(state);
        Ok(())
    }
}

struct Listed {
    list: Arc<TagList>,
    told: Arc<Told<TagListState>>,
}

impl Listed {
    /// Waits until the list has told a state and `ok` holds of it.
    async fn until(&self, what: &str, ok: impl Fn(&TagList) -> bool) {
        self.told
            .until(what, |told| !told.is_empty() && ok(&self.list))
            .await;
    }

    /// Waits until the state last told is `state`.
    async fn last_told(&self, state: TagListState) {
        self.told
            .until(&format!("{state:?} told"), |told| {
                told.last() == Some(&state)
            })
            .await;
    }

    async fn ready(&self) {
        self.last_told(TagListState::Ready).await;
    }

    async fn failed(&self, reason: GridFailure) {
        self.last_told(TagListState::Failed { reason }).await;
    }

    fn names(&self) -> Vec<String> {
        self.list.rows().into_iter().map(|row| row.name).collect()
    }

    async fn named(&self, names: &[&str]) {
        self.until(&format!("the rows {names:?}"), |list| {
            list.rows().iter().map(|row| &row.name).eq(names)
        })
        .await;
    }
}

impl Desktop {
    fn list(&self, parent: Option<TagId>) -> Listed {
        let told = Told::new();
        let parent = parent.map(|id| id.0);
        let list = self.core.shell().tag_list(parent, told.clone()).unwrap();
        Listed { list, told }
    }

    fn search(&self, text: &str) -> Listed {
        let told = Told::new();
        let shell = self.core.shell();
        let list = shell.tag_search(text.into(), told.clone()).unwrap();
        Listed { list, told }
    }

    /// The ranges of tags asked for, each with its query.
    fn reads(&self) -> Vec<String> {
        let urls = self.urls.lock().unwrap();
        let reads = urls.iter().filter(|url| url.starts_with("GET /api/tags?"));
        reads.cloned().collect()
    }

    /// Whatever was to be sent by now was: a request made now is answered.
    async fn settled(&self) {
        self.core.active_client().unwrap().me().await.unwrap();
    }

    /// Watches the shell until the library's event stream is connected.
    async fn connected(&self) -> Arc<Told<ShellState>> {
        let told = Told::<ShellState>::new();
        self.core.shell().watch(told.clone());
        told.until("connected", |told| {
            told.last()
                .is_some_and(|s| s.connection == ShellConnection::Connected)
        })
        .await;
        told
    }
}

/// Waits until every notice the library has sent so far has reached the core's
/// subscribers: a collection made now is in the shell's state.
async fn delivered(harness: &Harness, shell: &Told<ShellState>) {
    static MADE: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let n = MADE.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    let new = NewCollection {
        name: format!("witness {n}"),
        parent: None,
        smart: None,
    };
    let made = harness.owner().make_collection(new).await.unwrap().id.0;
    shell
        .until("the witness", |told| {
            let last = told.last().and_then(|s| s.collections.as_ref());
            last.is_some_and(|all| all.iter().any(|c| c.id == made))
        })
        .await;
}

async fn make(harness: &Harness, name: &str, parent: Option<TagId>) -> TagId {
    let new = NewTag {
        name: name.into(),
        parent,
    };
    harness.owner().make_tag(new).await.unwrap().id
}

async fn alias(harness: &Harness, tag: TagId, alias: &str) {
    let change = TagChange {
        add_aliases: vec![alias.into()],
        ..TagChange::default()
    };
    harness.owner().change_tag(tag, change).await.unwrap();
}

/// Makes tags in the database, which announces nothing.
async fn make_silently(harness: &Harness, names: Vec<String>) {
    (harness.state.database)
        .write(move |tx| {
            for name in names {
                hoard_server::tags::create(tx, &name, None, 0)?;
            }
            Ok::<_, hoard_server::tags::Error>(())
        })
        .await
        .expect("the tags are made");
}

/// Adds an item carrying `tag`.
async fn tag_an_item(harness: &Harness, tag: TagId) -> ItemId {
    let item = harness.add_item().await;
    let change = ItemTagsChange {
        add: vec![TagChoice::Id(tag)],
        remove: vec![],
    };
    let owner = harness.owner();
    owner.change_item_tags(item, change).await.unwrap();
    item
}

fn row(id: TagId, name: &str) -> TagRow {
    TagRow {
        id: id.0,
        name: name.into(),
        aliases: vec![],
        item_count: 0,
        has_children: false,
        path: vec![],
        matched_alias: None,
    }
}

fn step(id: TagId, name: &str) -> PathStep {
    PathStep {
        id: id.0,
        name: name.into(),
    }
}

#[tokio::test]
async fn the_top_level_and_a_tags_children_are_listed_in_the_librarys_order() {
    let harness = Harness::local_only(0).await;
    let birds = make(&harness, "birds", None).await;
    let animals = make(&harness, "Animals", None).await;
    alias(&harness, animals, "Fauna").await;
    let dogs = make(&harness, "Dogs", Some(animals)).await;
    let cats = make(&harness, "cats", Some(animals)).await;
    tag_an_item(&harness, cats).await;
    let desktop = core_of(&harness, true).await;

    let top = desktop.list(None);
    top.ready().await;
    let mut first = row(animals, "Animals");
    first.aliases = vec!["Fauna".into()];
    first.item_count = 1;
    first.has_children = true;
    assert_eq!(top.list.rows(), [first, row(birds, "birds")]);

    let children = desktop.list(Some(animals));
    children.ready().await;
    let mut tagged = row(cats, "cats");
    tagged.item_count = 1;
    assert_eq!(children.list.rows(), [tagged, row(dogs, "Dogs")]);
    harness.stop().await;
}

#[tokio::test]
async fn a_long_list_is_read_whole_before_it_is_ready() {
    let harness = Harness::local_only(0).await;
    let names = (0..501).map(|n| format!("tag {n:03}")).collect();
    make_silently(&harness, names).await;
    let desktop = core_of(&harness, true).await;
    desktop.connected().await;
    let gate = desktop.gate.hold(HttpMethod::Get, "/api/tags", At::Send);

    let top = desktop.list(None);
    gate.reached(1).await;
    gate.release();
    gate.reached(2).await;
    assert_eq!(top.told.states(), []);
    assert_eq!(top.list.state(), TagListState::Reading);
    assert_eq!(top.list.rows(), []);
    gate.release();
    top.ready().await;
    assert_eq!(top.told.states(), [TagListState::Ready]);
    let names = top.names();
    assert_eq!(names.len(), 501);
    assert_eq!((&*names[0], &*names[500]), ("tag 000", "tag 500"));
    let reads = desktop.reads();
    assert_eq!(reads.len(), 2, "{reads:?}");
    assert!(!reads[0].contains("until="), "{reads:?}");
    assert!(reads[1].contains("offset=500"), "{reads:?}");
    assert!(reads[1].contains("until="), "{reads:?}");
    harness.stop().await;
}

#[tokio::test]
async fn a_search_finds_tags_anywhere_by_name_and_by_alias() {
    let harness = Harness::local_only(0).await;
    let animals = make(&harness, "Animals", None).await;
    let cats = make(&harness, "Cats", Some(animals)).await;
    alias(&harness, cats, "Felines").await;
    alias(&harness, cats, "Catkind").await;
    make(&harness, "Dogs", Some(animals)).await;
    let desktop = core_of(&harness, true).await;

    let mut found = row(cats, "Cats");
    found.aliases = vec!["Catkind".into(), "Felines".into()];
    found.path = vec![step(animals, "Animals")];

    let by_name = desktop.search("cat");
    by_name.ready().await;
    assert_eq!(by_name.list.rows(), [found.clone()]);

    let by_alias = desktop.search("fel");
    by_alias.ready().await;
    found.matched_alias = Some("Felines".into());
    assert_eq!(by_alias.list.rows(), [found]);

    let blank = desktop.search("   ");
    blank.ready().await;
    assert_eq!(blank.list.rows(), []);
    harness.stop().await;
}

#[tokio::test]
async fn a_text_too_long_for_a_name_finds_nothing_and_is_not_sent() {
    let harness = Harness::local_only(0).await;
    let desktop = core_of(&harness, true).await;
    // So that the connection asks for no second read.
    desktop.connected().await;

    for text in ["x".repeat(129), "x".repeat(70_000)] {
        let nothing = desktop.search(&text);
        nothing.ready().await;
        assert_eq!(nothing.list.rows(), []);
    }
    assert_eq!(desktop.reads(), Vec::<String>::new());
    // The longest text there is, counted as the server counts it: trimmed.
    let longest = desktop.search(&format!("  {}  ", "é".repeat(128)));
    longest.ready().await;
    assert_eq!(desktop.reads().len(), 1);
    harness.stop().await;
}

#[tokio::test]
async fn a_search_the_library_refuses_has_failed() {
    let harness = Harness::local_only(0).await;
    let desktop = core_of(&harness, true).await;
    // So that the connection asks for no second read.
    desktop.connected().await;
    // As a library too old to search tags answers.
    *desktop.reject_once.lock().unwrap() = Some("GET /api/tags".into());

    let search = desktop.search("cat");
    search.told.until("a state", |told| !told.is_empty()).await;
    assert!(
        matches!(
            search.list.state(),
            TagListState::Failed {
                reason: GridFailure::Refused { status: 400, .. }
            }
        ),
        "{:?}",
        search.list.state()
    );
    harness.stop().await;
}

#[tokio::test]
async fn a_switch_of_the_devices_sensitive_items_reads_a_list_again() {
    let harness = Harness::local_only(0).await;
    let animals = make(&harness, "Animals", None).await;
    let item = tag_an_item(&harness, animals).await;
    let hidden = ItemStateChange {
        sensitive: Some(true),
        ..ItemStateChange::default()
    };
    harness.owner().change_item(item, hidden).await.unwrap();
    let desktop = core_of(&harness, true).await;
    desktop.connected().await;
    let top = desktop.list(None);
    top.ready().await;
    assert_eq!(top.list.rows()[0].item_count, 0);

    let shows = DeviceChange {
        shows_sensitive: Some(true),
        ..DeviceChange::default()
    };
    let client = desktop.core.active_client().unwrap();
    client.change_this_device(shows).await.unwrap();
    top.until("the item counted", |list| list.rows()[0].item_count == 1)
        .await;
    harness.stop().await;
}

#[tokio::test]
async fn a_list_is_read_when_the_stream_first_opens() {
    let harness = Harness::local_only(0).await;
    make(&harness, "Animals", None).await;
    let desktop = core_of(&harness, true).await;
    let opens = desktop.gate.hold_opens();
    *desktop.fail_once.lock().unwrap() = Some("GET /api/tags".into());

    let top = desktop.list(None);
    top.failed(GridFailure::NoAnswer).await;
    opens.open();
    top.named(&["Animals"]).await;
    harness.stop().await;
}

#[tokio::test]
async fn another_clients_changes_reach_a_list() {
    let harness = Harness::local_only(0).await;
    let animals = make(&harness, "Animals", None).await;
    let desktop = core_of(&harness, true).await;
    desktop.connected().await;
    let top = desktop.list(None);
    top.named(&["Animals"]).await;
    let owner = harness.owner();

    let birds = make(&harness, "Birds", None).await;
    top.named(&["Animals", "Birds"]).await;
    let change = TagChange {
        name: Some("Aves".into()),
        ..TagChange::default()
    };
    owner.change_tag(birds, change).await.unwrap();
    top.named(&["Animals", "Aves"]).await;
    let change = TagsMove {
        tags: Some(vec![birds]),
        parent: Some(Some(animals)),
        restore: None,
    };
    owner.move_tags(change).await.unwrap();
    top.named(&["Animals"]).await;
    assert!(top.list.rows()[0].has_children);
    owner.delete_tag(birds).await.unwrap();
    top.until("no children", |list| !list.rows()[0].has_children)
        .await;

    let told = top.told.states();
    assert!(told.iter().all(|s| *s == TagListState::Ready), "{told:?}");
    harness.stop().await;
}

#[tokio::test]
async fn notices_that_come_while_a_read_is_out_cost_one_read_more() {
    let harness = Harness::local_only(0).await;
    make(&harness, "Animals", None).await;
    let desktop = core_of(&harness, true).await;
    let shell = desktop.connected().await;
    let gate = desktop.gate.hold(HttpMethod::Get, "/api/tags", At::Answer);

    let top = desktop.list(None);
    gate.reached(1).await;
    for name in ["Birds", "Cats", "Dogs"] {
        make(&harness, name, None).await;
    }
    delivered(&harness, &shell).await;
    gate.open();
    top.named(&["Animals", "Birds", "Cats", "Dogs"]).await;
    desktop.settled().await;
    assert_eq!(desktop.reads().len(), 2);
    harness.stop().await;
}

#[tokio::test]
async fn tagging_an_item_reads_nothing_and_a_reload_brings_the_count() {
    let harness = Harness::local_only(0).await;
    let animals = make(&harness, "Animals", None).await;
    let desktop = core_of(&harness, true).await;
    let shell = desktop.connected().await;
    let top = desktop.list(None);
    top.ready().await;
    assert_eq!(desktop.reads().len(), 1);

    tag_an_item(&harness, animals).await;
    delivered(&harness, &shell).await;
    top.list.reload();
    top.until("the count", |list| list.rows()[0].item_count == 1)
        .await;
    desktop.settled().await;
    // The reload's read alone: the items' notice asked for none.
    assert_eq!(desktop.reads().len(), 2);
    harness.stop().await;
}

#[tokio::test]
async fn a_failed_read_is_said_and_keeps_the_rows() {
    let harness = Harness::local_only(0).await;
    make(&harness, "Animals", None).await;
    let desktop = core_of(&harness, true).await;
    desktop.connected().await;
    let fail = || *desktop.fail_once.lock().unwrap() = Some("GET /api/tags".into());
    let no_answer = TagListState::Failed {
        reason: GridFailure::NoAnswer,
    };

    fail();
    let top = desktop.list(None);
    top.failed(GridFailure::NoAnswer).await;
    assert_eq!(top.list.rows(), []);
    top.list.reload();
    top.named(&["Animals"]).await;
    top.ready().await;
    assert_eq!(
        top.told.states(),
        [
            no_answer.clone(),
            TagListState::Reading,
            TagListState::Ready
        ]
    );

    fail();
    top.list.reload();
    top.failed(GridFailure::NoAnswer).await;
    assert_eq!(top.names(), ["Animals"]);
    top.list.reload();
    top.ready().await;
    // Over rows there are, no `Reading` between.
    assert_eq!(top.told.states()[3..], [no_answer, TagListState::Ready]);
    harness.stop().await;
}

#[tokio::test]
async fn a_list_whose_parent_is_deleted_is_gone() {
    let harness = Harness::local_only(0).await;
    let animals = make(&harness, "Animals", None).await;
    make(&harness, "Cats", Some(animals)).await;
    let desktop = core_of(&harness, true).await;
    desktop.connected().await;
    let children = desktop.list(Some(animals));
    children.named(&["Cats"]).await;

    harness.owner().delete_tag(animals).await.unwrap();
    children.failed(GridFailure::Gone).await;
    assert_eq!(children.list.rows(), []);
    harness.stop().await;
}

#[tokio::test]
async fn a_list_is_read_again_when_the_stream_connects_again() {
    let mut harness = Harness::local_only(0).await;
    make(&harness, "Animals", None).await;
    let desktop = core_of(&harness, true).await;
    desktop.connected().await;
    let top = desktop.list(None);
    top.named(&["Animals"]).await;

    make_silently(&harness, vec!["Birds".into()]).await;
    harness.pause().await;
    harness.resume().await;
    top.named(&["Animals", "Birds"]).await;
    harness.stop().await;
}

#[tokio::test]
async fn a_dropped_list_lets_go_of_the_stream() {
    use std::sync::atomic::Ordering::SeqCst;
    let harness = Harness::local_only(0).await;
    let desktop = core_of(&harness, true).await;
    let top = desktop.list(None);
    top.ready().await;
    until("the stream is open", || desktop.open.load(SeqCst) == 1).await;

    drop(top);
    until("the stream is let go", || desktop.open.load(SeqCst) == 0).await;
    harness.stop().await;
}

/// Waits until `ok`, which nothing announces.
async fn until(what: &str, ok: impl Fn() -> bool) {
    let deadline = tokio::time::Instant::now() + HANG;
    while !ok() {
        assert!(tokio::time::Instant::now() < deadline, "never: {what}");
        #[allow(
            clippy::disallowed_methods,
            reason = "a poll: nothing announces it; the deadline above bounds it"
        )]
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

#[tokio::test]
async fn with_no_library_there_is_no_list() {
    let harness = Harness::local_only(0).await;
    let desktop = core_of(&harness, false).await;
    let shell = desktop.core.shell();
    let told: Arc<Told<TagListState>> = Told::new();
    let list = shell.tag_list(None, told.clone());
    assert_eq!(list.err(), Some(ShellError::NoLibrary));
    let search = shell.tag_search("cat".into(), told);
    assert_eq!(search.err(), Some(ShellError::NoLibrary));
    harness.stop().await;
}
