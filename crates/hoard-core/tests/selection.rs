//! A grid's selection, against a real `hoard-server`.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use hoard_api::{
    CollectionId, CollectionItemsChange, DeviceChange, Everything, FieldChange, FieldEdit, FieldId,
    FieldType, FieldValue, InviteRequest, ItemFieldSet, ItemFieldsChange, ItemId, ItemStateChange,
    NewCollection, NewField, NewTag, Role, Selection, SelectionChange, SmartQuery, TagChange,
    TagChoice, TagId, UserChange, Within,
};
use hoard_core::api::{ApiClient, GridPlace};
use hoard_core::grid::{
    GridListener, GridModel, GridOrder, GridSearch, GridState, GridStatus, Held, Run, Selected,
    SelectedSensitive, SelectionSize, SelectionState, SelectionSummary, SelectionSummaryState,
    Tile,
};
use hoard_core::http::HttpMethod;
use hoard_core::http::testing::{At, GatedClient, HANG};
use hoard_core::libraries::HoardCore;
use hoard_core::listener::ListenerError;
use hoard_core::query::TextUnits;
use hoard_core::secrets::MemorySecretStore;
use hoard_core::shell::{
    Edited, Place, ShellConnection, ShellListener, ShellModel, ShellState, StateChange, StateError,
    TrashEmptying,
};
use hoard_core::upload_queue::TagToAdd;
use hoard_core::viewer::{
    DetailsValue, EditError, FieldKind, SelectionEdit, ValueProblem, ViewerStatus,
};

mod support;
use support::scratch::Scratch;
use support::{Counting, Harness};

/// The path of All's items, their IDs alone too.
const ALL: &str = "/api/places/all/items";

/// The item numbered `n` of those [`filled`] makes.
fn id(n: u64) -> ItemId {
    ItemId::from_bytes(u128::from(n).to_be_bytes())
}

/// A server whose library holds `count` items, made in its database: `n` from 1 was added
/// at `n`, so that All, newest first, has it at the position `count - n`.
async fn filled(harness: Harness, count: u64) -> Harness {
    (harness.state.database)
        .write(move |tx| {
            tx.execute(
                "WITH RECURSIVE seq(n) AS (SELECT 1 UNION ALL SELECT n + 1 FROM seq WHERE n < ?1)
                 INSERT INTO items (id, inbox, title, added_at, changed_at)
                 SELECT unhex(printf('%032x', n)), 1, 'red', n, n FROM seq",
                [count as i64],
            )
        })
        .await
        .expect("the library is filled");
    harness
}

struct Desktop {
    core: Arc<HoardCore>,
    open: Arc<std::sync::atomic::AtomicUsize>,
    urls: Arc<Mutex<Vec<String>>>,
    gate: Arc<GatedClient>,
    fail_once: Arc<Mutex<Option<String>>>,
    _dir: Scratch,
}

impl Desktop {
    /// How many reads of IDs alone were sent.
    fn reads_of_ids(&self) -> usize {
        let urls = self.urls.lock().unwrap();
        urls.iter().filter(|url| url.contains("only=ids")).count()
    }
}

async fn core_in(dir: &Scratch, harness: &Harness, bundled: Option<Counting>) -> Arc<HoardCore> {
    let (store, tcp) = (dir.path().join("device"), harness.tcp());
    tokio::task::spawn_blocking(move || {
        HoardCore::new(
            tcp,
            Arc::new(MemorySecretStore::new()),
            store.to_string_lossy().into_owned(),
            bundled.map(|tap| Arc::new(tap) as _),
            None,
        )
        .expect("a core starts")
    })
    .await
    .unwrap()
}

/// A core with `harness` as its bundled library.
async fn desktop(harness: &Harness) -> Desktop {
    let dir = Scratch::new();
    let tap = Counting::new(&harness.socket);
    let (open, urls) = (tap.open.clone(), tap.urls.clone());
    let (gate, fail_once) = (tap.gate.clone(), tap.fail_once.clone());
    Desktop {
        core: core_in(&dir, harness, Some(tap)).await,
        open,
        urls,
        gate,
        fail_once,
        _dir: dir,
    }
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

async fn ready(grid: &GridModel) -> GridState {
    until("the grid is Ready or Empty", || {
        let status = grid.state().status;
        matches!(status, GridStatus::Ready | GridStatus::Empty { .. })
    })
    .await;
    grid.state()
}

/// Shows the tiles at `first`, and waits until they and those around them are loaded.
async fn shown(grid: &GridModel, first: u64) {
    grid.show(first, 20);
    let total = grid.state().item_count.expect("it is counted");
    let page = first / 100;
    let (from, to) = (page.saturating_sub(1) * 100, ((page + 2) * 100).min(total));
    until("the tiles are loaded", || {
        !grid.tiles(from, to - from).contains(&Tile::Waiting)
    })
    .await;
}

fn selection(grid: &GridModel) -> SelectionState {
    grid.state().selection.expect("a selection")
}

/// Waits until no range is being read.
async fn read(grid: &GridModel) -> SelectionState {
    until("the ranges are read", || !selection(grid).reading).await;
    selection(grid)
}

fn holds(selected: &Selected, n: u64) -> bool {
    selected.holds(id(n).to_string())
}

async fn all(desktop: &Desktop) -> Arc<GridModel> {
    let grid = desktop.core.grid(Place::All, 0, TextUnits::Utf8).unwrap();
    ready(&grid).await;
    grid
}

/// The places that [`places`] makes.
struct Places {
    tag: TagId,
    collection: CollectionId,
    smart: CollectionId,
}

/// Files the items of [`filled`] in a tag, a regular collection and a smart one, and adds
/// one more, `count + 1`, that only the smart one holds.
async fn places(harness: &Harness, count: u64) -> Places {
    let owner = harness.owner();
    let new = |name: &str| NewCollection {
        name: name.into(),
        parent: None,
        smart: None,
    };
    let collection = owner.make_collection(new("Hands")).await.unwrap().id;
    // In an order of its own, the oldest first.
    let add = CollectionItemsChange {
        add: (1..=count).map(id).collect(),
        ..Default::default()
    };
    (owner.change_collection_items(collection, add).await).unwrap();
    // With a collection in it, whose tile comes before the items'.
    let inside = NewCollection {
        parent: Some(collection),
        ..new("Left")
    };
    owner.make_collection(inside).await.unwrap();
    let tag = NewTag {
        name: "sketch".into(),
        parent: None,
    };
    let tag = owner.make_tag(tag).await.unwrap().id;
    let tagged = SelectionChange {
        of: Some(Selection::Items((1..=count).map(id).collect())),
        add_tag: Some(hoard_api::TagChoice::Id(tag)),
        ..Default::default()
    };
    owner.change_items(tagged).await.unwrap();
    let smart = NewCollection {
        smart: Some(SmartQuery {
            query: "title:red".into(),
            sort: Some("added:asc".into()),
        }),
        ..new("Red")
    };
    let smart = owner.make_collection(smart).await.unwrap().id;
    // Matched by the search as the filed are, and not of the collection.
    let outside = id(count + 1);
    (harness.state.database)
        .write(move |tx| {
            tx.execute(
                "INSERT INTO items (id, inbox, title, added_at, changed_at)
                 VALUES (?1, 0, 'red', 0, 0)",
                [outside.as_bytes().as_slice()],
            )
        })
        .await
        .expect("an item more");
    Places {
        tag,
        collection,
        smart,
    }
}

#[tokio::test]
async fn a_range_longer_than_a_request_is_selected_at_once_and_becomes_its_items() {
    const COUNT: u64 = 20_500;
    let harness = filled(Harness::local_only(0).await, COUNT).await;
    let desktop = desktop(&harness).await;
    let grid = all(&desktop).await;
    shown(&grid, 0).await;
    assert!(grid.selected().is_none());

    let held = desktop.gate.hold(HttpMethod::Get, ALL, At::Send);
    grid.select(5, 20_404, true);
    let state = selection(&grid);
    assert_eq!((state.count, state.reading), (20_400, true));
    assert_eq!(state.size, SelectionSize::Fits);
    let runs = [Run {
        first: 5,
        count: 20_400,
    }];
    assert_eq!(grid.selected_in(0, COUNT), runs);
    held.reached(1).await;
    // The reads that are out are carried through a reload and a new order.
    grid.reload();
    grid.set_order(GridOrder::Random { seed: 3 }).unwrap();
    assert_eq!(selection(&grid).count, 20_400);
    held.open();
    let state = read(&grid).await;
    assert_eq!((state.count, state.range_lost), (20_400, false));
    assert_eq!(desktop.reads_of_ids(), 3);
    let taken = grid.selected().unwrap();
    assert_eq!(taken.count(), 20_400);
    assert!(holds(&taken, COUNT - 5) && holds(&taken, COUNT - 20_404));
    assert!(!holds(&taken, COUNT - 4) && !holds(&taken, COUNT - 20_405));

    // Out of everything, over a viewer opened and closed.
    ready(&grid).await;
    shown(&grid, 0).await;
    grid.select_all();
    assert_eq!(selection(&grid).count, COUNT);
    grid.select(300, 11_299, false);
    assert_eq!(selection(&grid).count, COUNT - 11_000);
    drop(grid.open(2));
    let state = read(&grid).await;
    assert_eq!((state.count, state.range_lost), (COUNT - 11_000, false));
    assert!(state.everything);
    assert!(taken.count() == 20_400 && holds(&taken, COUNT - 5));
    harness.stop().await;
}

#[tokio::test]
async fn a_range_whose_result_moved_before_its_read_is_given_up() {
    let harness = filled(Harness::local_only(0).await, 600).await;
    let owner = harness.owner();
    let desktop = desktop(&harness).await;
    // The grid hears of no change.
    let _opens = desktop.gate.hold_opens();
    let grid = all(&desktop).await;
    shown(&grid, 0).await;
    shown(&grid, 550).await;
    let held = desktop.gate.hold(HttpMethod::Get, ALL, At::Send);
    let trash = async |n| {
        let trashed = ItemStateChange {
            trashed: Some(true),
            ..Default::default()
        };
        owner.change_item(id(n), trashed).await.unwrap();
    };

    // Both ends loaded, and an item between them gone.
    grid.select(10, 560, true);
    held.reached(1).await;
    trash(600 - 300).await;
    held.release();
    let state = read(&grid).await;
    assert!(state.range_lost);
    // The loaded: 0 to 199 and 400 to 599.
    assert_eq!(state.count, 190 + 161);
    let taken = grid.selected().unwrap();
    assert!(holds(&taken, 600 - 10) && !holds(&taken, 600 - 250));
    grid.toggle(0);
    assert!(!selection(&grid).range_lost);

    // An end not loaded: the total tells, though the change is after the range.
    grid.end_selecting();
    grid.select(10, 250, true);
    held.reached(2).await;
    held.open();
    // The grid still counts the item that went.
    let state = read(&grid).await;
    assert!(state.range_lost);
    assert_eq!(state.count, 190);
    harness.stop().await;
}

#[tokio::test]
async fn a_range_that_cannot_be_read_is_held_as_asked() {
    let harness = filled(Harness::local_only(0).await, 600).await;
    let desktop = desktop(&harness).await;
    let grid = all(&desktop).await;
    shown(&grid, 0).await;
    *desktop.fail_once.lock().unwrap() = Some(format!("GET {ALL}"));
    grid.select(300, 399, true);
    let state = read(&grid).await;
    assert_eq!((state.count, state.range_lost), (100, false));
    let runs = [Run {
        first: 300,
        count: 100,
    }];
    assert_eq!(grid.selected_in(0, 600), runs);
    harness.stop().await;
}

#[tokio::test]
async fn a_range_is_read_of_every_kind_of_grid() {
    const COUNT: u64 = 250;
    let harness = filled(Harness::local_only(0).await, COUNT).await;
    let owner = harness.owner();
    let Places {
        tag,
        collection,
        smart,
    } = places(&harness, COUNT).await;
    let outside = id(COUNT + 1);
    let desktop = desktop(&harness).await;

    let reads = async |grid: Arc<GridModel>, folders: u64, at: &dyn Fn(u64) -> u64| {
        grid.select(folders + 210, folders + 219, true);
        assert!(selection(&grid).reading, "they are not loaded");
        let state = read(&grid).await;
        assert_eq!((state.count, state.range_lost), (10, false));
        let taken = grid.selected().unwrap();
        for (position, held) in [(209, false), (210, true), (219, true), (220, false)] {
            assert_eq!(holds(&taken, at(position)), held, "{position}");
        }
    };
    let newest = |position| COUNT - position;
    let grid = |place| desktop.core.grid(place, 0, TextUnits::Utf8).unwrap();
    let inbox = grid(Place::Inbox);
    ready(&inbox).await;
    reads(inbox, 0, &newest).await;
    let of_the_tag = grid(Place::Tag { id: tag.0 });
    ready(&of_the_tag).await;
    reads(of_the_tag, 0, &newest).await;
    let filed = grid(Place::Collection { id: collection.0 });
    ready(&filed).await;
    reads(filed, 1, &|position| position + 1).await;
    // It holds the one outside too, added before them all.
    let matched = grid(Place::Collection { id: smart.0 });
    assert_eq!(ready(&matched).await.item_count, Some(COUNT + 1));
    reads(matched, 0, &|position| position).await;

    let in_place = grid(Place::Collection { id: collection.0 });
    let search = |everywhere| GridSearch {
        text: "title:red".into(),
        everywhere,
    };
    in_place.set_search(Some(search(false))).unwrap();
    until("the search in the place is shown", || {
        let state = in_place.state();
        state.search.is_some_and(|search| search.results_shown) && state.item_count == Some(COUNT)
    })
    .await;
    reads(in_place, 0, &newest).await;

    let ordered = grid(Place::All);
    ready(&ordered).await;
    let oldest_first = GridOrder::Field {
        key: "added".into(),
        descending: false,
    };
    ordered.set_order(oldest_first).unwrap();
    until("the order is shown", || {
        matches!(&ordered.tiles(0, 1)[..], [Tile::Item { item }] if item.id == outside.to_string())
    })
    .await;
    reads(ordered, 0, &|position| position).await;

    let searched = grid(Place::All);
    searched.set_search(Some(search(true))).unwrap();
    until("the search is shown", || {
        let state = searched.state();
        state.search.is_some_and(|search| search.results_shown)
            && state.item_count == Some(COUNT + 1)
    })
    .await;
    reads(searched, 0, &newest).await;

    let trashed = SelectionChange {
        of: Some(Selection::Items((1..=COUNT).map(id).collect())),
        trashed: Some(true),
        ..Default::default()
    };
    owner.change_items(trashed).await.unwrap();
    let trash = grid(Place::Trash);
    assert_eq!(ready(&trash).await.item_count, Some(COUNT));
    let query = hoard_api::GridQuery {
        offset: 0,
        limit: None,
        sort: None,
        until: None,
        only: None,
    };
    let order = owner.grid_ids(GridPlace::Trash, query).await.unwrap().ids;
    let numbered = |position: u64| {
        let id = order[position as usize].as_bytes();
        u128::from_be_bytes(*id) as u64
    };
    reads(trash, 0, &numbered).await;
    harness.stop().await;
}

#[tokio::test]
async fn an_item_this_device_trashes_leaves_and_a_range_answered_later_does_not_bring_it_back() {
    let harness = filled(Harness::local_only(0).await, 600).await;
    let desktop = desktop(&harness).await;
    let grid = all(&desktop).await;
    let shell = desktop.core.shell();
    shown(&grid, 0).await;
    let held = desktop.gate.hold(HttpMethod::Get, ALL, At::Answer);
    grid.select(10, 399, true);
    // The library has answered, and the grid has not heard.
    held.reached(1).await;
    let (loaded, not_loaded) = (600 - 20, 600 - 350);
    for n in [loaded, not_loaded] {
        shell.move_to_trash(id(n).to_string()).await.unwrap();
    }
    held.open();
    let state = read(&grid).await;
    assert_eq!((state.count, state.range_lost), (388, false));
    let taken = grid.selected().unwrap();
    assert!(!holds(&taken, loaded) && !holds(&taken, not_loaded));
    assert!(holds(&taken, 600 - 10) && holds(&taken, 600 - 399));

    // One known by its ID alone.
    let gone = 600 - 300;
    shell.move_to_trash(id(gone).to_string()).await.unwrap();
    assert_eq!(selection(&grid).count, 387);
    assert!(holds(&taken, gone), "what was taken does not change");
    assert!(!holds(&grid.selected().unwrap(), gone));
    harness.stop().await;
}

#[tokio::test]
async fn sensitive_and_unseen_are_what_the_library_answered() {
    let harness = Harness::local_only(0).await;
    let owner = harness.owner();
    let (plain, hidden, trashed) = (
        harness.add_item().await,
        harness.add_item().await,
        harness.add_item().await,
    );
    let change = |sensitive, trashed| ItemStateChange {
        sensitive: Some(sensitive),
        trashed,
        ..Default::default()
    };
    owner.change_item(hidden, change(true, None)).await.unwrap();
    let sensitive = change(true, Some(true));
    owner.change_item(trashed, sensitive).await.unwrap();
    let desktop = desktop(&harness).await;
    let trash = desktop.core.grid(Place::Trash, 0, TextUnits::Utf8).unwrap();
    let state = ready(&trash).await;
    assert_eq!((state.item_count, state.unseen), (Some(0), true));
    let grid = all(&desktop).await;
    assert_eq!(
        (grid.state().item_count, grid.state().unseen),
        (Some(1), false)
    );

    // The owner is let see them, on this device.
    let me = owner.me().await.unwrap().user.id;
    let granted = UserChange {
        sensitive_granted: Some(true),
        ..Default::default()
    };
    owner.change_user(me, granted).await.unwrap();
    let shows = DeviceChange {
        shows_sensitive: Some(true),
        ..Default::default()
    };
    owner.change_this_device(shows).await.unwrap();
    trash.reload();
    until("the Trash hides nothing", || {
        let state = trash.state();
        state.item_count == Some(1) && !state.unseen
    })
    .await;
    grid.reload();
    until("both items", || grid.state().item_count == Some(2)).await;
    shown(&grid, 0).await;
    let told: Vec<(String, bool)> = (grid.tiles(0, 2).into_iter())
        .map(|tile| match tile {
            Tile::Item { item } => (item.id, item.sensitive),
            other => panic!("not an item: {other:?}"),
        })
        .collect();
    let expected = [(hidden.to_string(), true), (plain.to_string(), false)];
    assert_eq!(told, expected);
    grid.toggle(0);
    assert_eq!(selection(&grid).sensitive, SelectedSensitive::All);
    grid.toggle(1);
    assert_eq!(selection(&grid).sensitive, SelectedSensitive::SomeOrUnknown);

    let item = desktop
        .gate
        .hold(HttpMethod::Get, &format!("/{hidden}"), At::Send);
    let viewer = grid.open(0);
    let known = || viewer.state().item.expect("the tile's").sensitive;
    item.reached(1).await;
    assert_eq!(known(), None);
    item.open();
    until("the item is read", || known() == Some(true)).await;
    viewer.next();
    until("the next is read", || {
        let shown = viewer.state().item;
        shown.is_some_and(|item| item.id == plain.to_string() && item.sensitive == Some(false))
    })
    .await;
    harness.stop().await;
}

#[tokio::test]
async fn a_notice_of_many_reloads_this_devices_grids_and_tells_others_and_viewers() {
    // More than a notice names.
    const COUNT: u64 = 600;
    let harness = filled(Harness::start().await, COUNT).await;
    let owner = harness.owner();
    let desktop = desktop(&harness).await;
    let grid = all(&desktop).await;
    let inbox = desktop.core.grid(Place::Inbox, 0, TextUnits::Utf8).unwrap();
    assert_eq!(ready(&inbox).await.item_count, Some(COUNT));
    let link = InviteRequest {
        name: "Ada".into(),
        role: Role::Editor,
    };
    let link = owner.invite(link).await.unwrap().link;
    let dir = Scratch::new();
    let other = core_in(&dir, &harness, None).await;
    other.pair(link, "Phone".into()).await.unwrap();
    let ada = other.active_client().unwrap();
    until("the stream is open", || {
        desktop.open.load(Ordering::SeqCst) > 0
    })
    .await;
    let file_all = async |client: &ApiClient, inbox| {
        let everything = Everything {
            r#in: Within::Place {
                place: hoard_api::Place::All,
            },
            sort: None,
            until: COUNT as i64,
            except: Vec::new(),
        };
        let change = SelectionChange {
            of: Some(Selection::All(everything)),
            inbox: Some(inbox),
            ..Default::default()
        };
        assert_eq!(client.change_items(change).await.unwrap().count, COUNT);
    };

    file_all(&owner, false).await;
    until("the Inbox is read again", || {
        inbox.state().item_count == Some(0)
    })
    .await;
    assert!(!inbox.state().may_have_changed);

    file_all(&ada, true).await;
    for told in [&grid, &inbox] {
        until("another device's is told of", || {
            told.state().may_have_changed
        })
        .await;
    }
    assert_eq!(inbox.state().item_count, Some(0));

    grid.reload();
    until("the pill is gone", || !grid.state().may_have_changed).await;
    let viewer = grid.open(3);
    let in_inbox = || viewer.state().item.and_then(|item| item.in_inbox);
    until("the item is read", || in_inbox() == Some(true)).await;
    file_all(&owner, false).await;
    until("the item is read again", || in_inbox() == Some(false)).await;
    until("the grid is told", || grid.state().may_have_changed).await;
    harness.stop().await;
}

/// Lets the owner see sensitive items, on this device.
async fn sees_sensitive(harness: &Harness) {
    let owner = harness.owner();
    let me = owner.me().await.unwrap().user.id;
    let granted = UserChange {
        sensitive_granted: Some(true),
        ..Default::default()
    };
    owner.change_user(me, granted).await.unwrap();
    let shows = DeviceChange {
        shows_sensitive: Some(true),
        ..Default::default()
    };
    owner.change_this_device(shows).await.unwrap();
}

/// What a change of state changes of an item.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Row {
    inbox: bool,
    sensitive: bool,
    trashed: bool,
}

impl Row {
    fn after(mut self, change: StateChange) -> Row {
        match change {
            StateChange::MoveToTrash => self.trashed = true,
            StateChange::Restore => self.trashed = false,
            StateChange::MarkTriaged => self.inbox = false,
            StateChange::ReturnToInbox => self.inbox = true,
            StateChange::MarkSensitive => self.sensitive = true,
            StateChange::MarkNotSensitive => self.sensitive = false,
        }
        self
    }
}

/// Every item's state, by its number.
async fn rows(harness: &Harness) -> BTreeMap<u64, Row> {
    (harness.state.database)
        .write(|tx| {
            let mut rows =
                tx.prepare("SELECT id, inbox, sensitive, trashed_at IS NOT NULL FROM items")?;
            let rows = rows.query_map([], |row| {
                let id: [u8; 16] = row.get(0)?;
                let state = Row {
                    inbox: row.get(1)?,
                    sensitive: row.get(2)?,
                    trashed: row.get(3)?,
                };
                Ok((u128::from_be_bytes(id) as u64, state))
            })?;
            rows.collect::<Result<_, _>>()
                .map_err(hoard_server::accounts::Error::from)
        })
        .await
        .expect("the items are read")
}

/// Puts every item in `row`, but the first `already` of them as `change` leaves them. No
/// notice tells of it.
async fn put(harness: &Harness, row: Row, already: u64, change: StateChange) {
    (harness.state.database)
        .write(move |tx| {
            for (up_to, row) in [(u64::MAX, row), (already, row.after(change))] {
                tx.execute(
                    "UPDATE items SET inbox = ?1, sensitive = ?2,
                         trashed_at = CASE WHEN ?3 THEN added_at + 1 END
                     WHERE id <= ?4",
                    (
                        row.inbox,
                        row.sensitive,
                        row.trashed,
                        id(up_to).as_bytes().as_slice(),
                    ),
                )?;
            }
            Ok::<_, hoard_server::accounts::Error>(())
        })
        .await
        .expect("the items are put so");
}

/// Adds an item in `row` that every grid would hold, had it been read an hour from now.
async fn add_later(harness: &Harness, n: u64, row: Row, tag: TagId, collection: CollectionId) {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
    let at = now.unwrap().as_millis() as i64 + 3_600_000;
    (harness.state.database)
        .write(move |tx| {
            let id = id(n);
            let id = id.as_bytes().as_slice();
            tx.execute(
                "INSERT INTO items (id, inbox, sensitive, trashed_at, title, added_at, changed_at)
                 VALUES (?1, ?2, ?3, CASE WHEN ?4 THEN ?5 END, 'red', ?5, ?5)",
                (id, row.inbox, row.sensitive, row.trashed, at),
            )?;
            tx.execute(
                "INSERT INTO item_tags (tag_id, item_id, added_at) VALUES (?1, ?2, ?3)",
                (tag.0, id, at),
            )?;
            tx.execute(
                "INSERT INTO collection_items (collection_id, item_id, position, added_at)
                 VALUES (?1, ?2, 1000000, ?3)",
                (collection.0, id, at),
            )?;
            Ok::<_, hoard_server::accounts::Error>(())
        })
        .await
        .expect("an item more");
}

async fn remove(harness: &Harness, n: u64) {
    let delete = "DELETE FROM items WHERE id = ?1";
    (harness.state.database)
        .write(move |tx| tx.execute(delete, [id(n).as_bytes().as_slice()]))
        .await
        .expect("it is removed");
}

#[tokio::test]
async fn each_change_is_of_the_selection_alone_in_every_kind_of_grid_and_undone_exactly() {
    const COUNT: u64 = 130;
    /// How many are as asked before the change, where the grid holds such items.
    const ALREADY: u64 = 3;
    const CHANGES: [StateChange; 6] = [
        StateChange::MoveToTrash,
        StateChange::Restore,
        StateChange::MarkTriaged,
        StateChange::ReturnToInbox,
        StateChange::MarkSensitive,
        StateChange::MarkNotSensitive,
    ];
    let harness = filled(Harness::local_only(0).await, COUNT).await;
    let Places {
        tag,
        collection,
        smart,
    } = places(&harness, COUNT).await;
    sees_sensitive(&harness).await;
    let later = COUNT + 2;
    let desktop = desktop(&harness).await;
    let shell = desktop.core.shell();
    let places = [
        (Place::All, false),
        (Place::Inbox, false),
        (Place::Trash, false),
        (Place::Tag { id: tag.0 }, false),
        (Place::Collection { id: collection.0 }, false),
        (Place::Collection { id: smart.0 }, false),
        (Place::All, true),
    ];
    for (place, search) in places {
        for change in CHANGES {
            for everything in [false, true] {
                let what = format!("{change:?} in {place:?}, {search}, {everything}");
                // In the grid, and not as asked where the grid can hold that.
                let row = Row {
                    inbox: change != StateChange::ReturnToInbox || place == Place::Inbox,
                    sensitive: change == StateChange::MarkNotSensitive,
                    trashed: place == Place::Trash,
                };
                let leaves = match change {
                    StateChange::MoveToTrash => place != Place::Trash,
                    StateChange::Restore => place == Place::Trash,
                    StateChange::MarkTriaged => place == Place::Inbox,
                    _ => false,
                };
                let already = if leaves { 0 } else { ALREADY };
                put(&harness, row, already, change).await;

                let grid = desktop.core.grid(place, 0, TextUnits::Utf8).unwrap();
                ready(&grid).await;
                if search {
                    let search = GridSearch {
                        text: "title:red".into(),
                        everywhere: true,
                    };
                    grid.set_search(Some(search)).unwrap();
                    until("the search is shown", || {
                        let state = grid.state();
                        state.search.is_some_and(|search| search.results_shown)
                    })
                    .await;
                }
                let folders = grid.state().children_count.unwrap_or(0);
                let items = grid.state().item_count.unwrap();
                shown(&grid, folders).await;
                let picked: BTreeSet<u64> = [0, 1, 2, 7, items - 1, items - 2]
                    .into_iter()
                    .map(|at| folders + at)
                    .collect();
                shown(&grid, folders + items - 1).await;
                shown(&grid, folders).await;
                if everything {
                    grid.select_all();
                }
                for at in &picked {
                    grid.select(*at, *at, !everything);
                }
                read(&grid).await;
                let taken = grid.selected().expect(&what);
                add_later(&harness, later, row, tag, collection).await;
                let before = rows(&harness).await;
                // The one filed nowhere is only in the others.
                let filed = matches!(place, Place::Tag { .. })
                    || place == Place::Collection { id: collection.0 };
                let members = if filed { COUNT } else { COUNT + 1 };
                assert_eq!(items, members, "{what}");
                let expected: BTreeMap<u64, Row> = (before.iter())
                    .map(|(n, row)| match *n <= members && holds(&taken, *n) {
                        true => (*n, row.after(change)),
                        false => (*n, *row),
                    })
                    .collect();
                let differ = expected.iter().filter(|(n, row)| before[n] != **row);
                let differ = differ.count() as u64;

                let done = shell.change_selected(taken, change).await.expect(&what);
                assert_eq!(rows(&harness).await, expected, "{what}");
                assert_eq!((done.count(), done.change()), (differ, change), "{what}");
                assert!(done.can_undo());
                assert_eq!(shell.undo(done).await, Ok(differ), "{what}");
                assert_eq!(rows(&harness).await, before, "{what}");
                remove(&harness, later).await;
            }
        }
    }
    harness.stop().await;
}

/// Watches the shell and hears nothing: the tests ask its state.
struct Deaf;

impl ShellListener for Deaf {
    fn on_change(&self, _: ShellState) -> Result<(), ListenerError> {
        Ok(())
    }
}

/// The shell, read and connected.
async fn watched(desktop: &Desktop) -> Arc<ShellModel> {
    let shell = desktop.core.shell();
    shell.watch(Arc::new(Deaf));
    until("the shell is read", || {
        let state = shell.state();
        state.role.is_some() && state.connection == ShellConnection::Connected
    })
    .await;
    shell
}

/// How many changes over a selection were sent.
fn changes_sent(desktop: &Desktop) -> usize {
    let urls = desktop.urls.lock().unwrap();
    urls.iter().filter(|url| *url == "PATCH /api/items").count()
}

/// Polls the command once, which takes it, and gives what waits for its answer.
async fn taken<T: Send + 'static>(
    command: impl Future<Output = T> + Send + 'static,
) -> std::pin::Pin<Box<dyn Future<Output = T> + Send>> {
    let mut command = Box::pin(command);
    let first = std::future::poll_fn(|cx| std::task::Poll::Ready(command.as_mut().poll(cx)));
    assert!(first.await.is_pending(), "it is answered already");
    command
}

fn trashing(
    shell: &Arc<ShellModel>,
    of: Arc<Selected>,
) -> impl Future<Output = Result<u64, StateError>> + Send + 'static {
    let shell = shell.clone();
    async move {
        let done = shell.change_selected(of, StateChange::MoveToTrash).await?;
        Ok(done.count())
    }
}

#[tokio::test]
async fn a_command_waits_for_a_range_though_its_selection_ended() {
    const COUNT: u64 = 600;
    let harness = filled(Harness::local_only(0).await, COUNT).await;
    let desktop = desktop(&harness).await;
    let shell = desktop.core.shell();
    let grid = all(&desktop).await;
    shown(&grid, 0).await;
    let held = desktop.gate.hold(HttpMethod::Get, ALL, At::Send);
    grid.select(300, 349, true);
    held.reached(1).await;
    let selected = grid.selected().unwrap();
    let answer = taken(trashing(&shell, selected)).await;
    grid.end_selecting();
    assert_eq!(changes_sent(&desktop), 0);
    held.open();
    assert_eq!(answer.await, Ok(50));
    assert_eq!(
        desktop.reads_of_ids(),
        1,
        "the grid's read is the command's too"
    );
    assert_eq!(trashed(&harness).await, (251..=300).collect::<Vec<u64>>());
    harness.stop().await;
}

async fn trashed(harness: &Harness) -> Vec<u64> {
    let rows = rows(harness).await.into_iter();
    rows.filter_map(|(n, row)| row.trashed.then_some(n))
        .collect()
}

#[tokio::test]
async fn a_command_whose_grid_is_gone_reads_the_range_itself() {
    let harness = filled(Harness::local_only(0).await, 600).await;
    let desktop = desktop(&harness).await;
    let shell = desktop.core.shell();
    let grid = all(&desktop).await;
    shown(&grid, 0).await;
    let held = desktop.gate.hold(HttpMethod::Get, ALL, At::Send);
    grid.select(300, 349, true);
    held.reached(1).await;
    let answer = taken(trashing(&shell, grid.selected().unwrap())).await;
    drop(grid);
    held.open();
    assert_eq!(answer.await, Ok(50));
    assert_eq!(trashed(&harness).await, (251..=300).collect::<Vec<u64>>());
    harness.stop().await;
}

#[tokio::test]
async fn a_range_that_failed_is_read_once_more_and_then_the_command_is_not_sent() {
    let harness = filled(Harness::local_only(0).await, 600).await;
    let desktop = desktop(&harness).await;
    let shell = desktop.core.shell();
    let grid = all(&desktop).await;
    shown(&grid, 0).await;
    let fail = || *desktop.fail_once.lock().unwrap() = Some(format!("GET {ALL}"));
    fail();
    grid.select(5, 9, true);
    grid.select(300, 349, true);
    assert_eq!(read(&grid).await.count, 55);
    let selected = grid.selected().unwrap();
    fail();
    let answer = trashing(&shell, selected.clone()).await;
    assert!(
        matches!(answer, Err(StateError::NoAnswer { .. })),
        "{answer:?}"
    );
    assert_eq!(changes_sent(&desktop), 0);
    // The grid gave the range up: what was loaded is left to act on.
    let state = selection(&grid);
    assert_eq!((state.count, state.range_lost), (5, true));
    assert_eq!(trashing(&shell, grid.selected().unwrap()).await, Ok(5));
    // What was taken before can be tried again whole; five are in the Trash by now, and
    // so the range is given up as moved.
    assert_eq!(trashing(&shell, selected).await, Ok(0));

    // One that fails and then answers is no failure of the command's.
    let grid = all(&desktop).await;
    shown(&grid, 0).await;
    fail();
    grid.select(300, 349, true);
    read(&grid).await;
    let selected = grid.selected().unwrap();
    assert_eq!(trashing(&shell, selected).await, Ok(50));
    harness.stop().await;
}

#[tokio::test]
async fn a_range_given_up_leaves_what_was_loaded_to_act_on() {
    let harness = filled(Harness::local_only(0).await, 600).await;
    let owner = harness.owner();
    let desktop = desktop(&harness).await;
    let shell = desktop.core.shell();
    let _opens = desktop.gate.hold_opens();
    let grid = all(&desktop).await;
    shown(&grid, 0).await;
    shown(&grid, 550).await;
    let held = desktop.gate.hold(HttpMethod::Get, ALL, At::Send);
    grid.select(10, 560, true);
    held.reached(1).await;
    let answer = taken(trashing(&shell, grid.selected().unwrap())).await;
    let trashed = ItemStateChange {
        trashed: Some(true),
        ..Default::default()
    };
    owner.change_item(id(600 - 300), trashed).await.unwrap();
    held.open();
    // The loaded: 0 to 199 and 400 to 599.
    assert_eq!(answer.await, Ok(190 + 161));
    harness.stop().await;
}

#[tokio::test]
async fn too_many_items_and_a_collection_of_another_query_change_nothing() {
    const COUNT: u64 = 100_002;
    let harness = filled(Harness::local_only(0).await, COUNT).await;
    let owner = harness.owner();
    let query = |text: &str| SmartQuery {
        query: text.into(),
        sort: None,
    };
    let red = NewCollection {
        name: "Red".into(),
        parent: None,
        smart: Some(query("title:red")),
    };
    let red = owner.make_collection(red).await.unwrap().id;
    let desktop = desktop(&harness).await;
    let shell = desktop.core.shell();
    let _opens = desktop.gate.hold_opens();
    let grid = all(&desktop).await;
    shown(&grid, 0).await;
    let held = desktop.gate.hold(HttpMethod::Get, ALL, At::Send);
    grid.select(0, COUNT - 2, true);
    assert_eq!(selection(&grid).size, SelectionSize::TooMany);
    let selected = grid.selected().unwrap();
    let many = trashing(&shell, selected.clone()).await;
    assert_eq!(many, Err(StateError::TooMany));
    let deleted = shell.delete_selected_for_good(selected).await;
    assert_eq!(deleted, Err(StateError::TooMany));
    held.open();
    assert_eq!(changes_sent(&desktop), 0);

    let smart = Place::Collection { id: red.0 };
    let grid = desktop.core.grid(smart, 0, TextUnits::Utf8).unwrap();
    ready(&grid).await;
    grid.select_all();
    let selected = grid.selected().unwrap();
    let other = hoard_api::CollectionChange {
        query: Some("title:blue".into()),
        ..Default::default()
    };
    owner.change_collection(red, other).await.unwrap();
    let answer = trashing(&shell, selected).await;
    assert_eq!(answer, Err(StateError::ResultChanged));
    assert!(trashed(&harness).await.is_empty());

    // More than a request can name are changed, and cannot be undone.
    grid.end_selecting();
    let grid = all(&desktop).await;
    grid.select_all();
    assert_eq!(selection(&grid).size, SelectionSize::BeyondUndo);
    let of = grid.selected().unwrap();
    let done = shell.change_selected(of, StateChange::MarkTriaged).await;
    let done = done.unwrap();
    assert_eq!((done.count(), done.can_undo()), (COUNT, false));
    let sent = changes_sent(&desktop);
    let undone = shell.undo(done).await;
    assert!(
        matches!(undone, Err(StateError::Failed { .. })),
        "{undone:?}"
    );
    assert_eq!(changes_sent(&desktop), sent);
    harness.stop().await;
}

#[tokio::test]
async fn everything_of_a_smart_collection_is_of_the_query_its_items_were_read_by() {
    let harness = filled(Harness::local_only(0).await, 10).await;
    let owner = harness.owner();
    let query = |text: &str| SmartQuery {
        query: text.into(),
        sort: None,
    };
    let red = NewCollection {
        name: "Red".into(),
        parent: None,
        smart: Some(query("title:red")),
    };
    let red = owner.make_collection(red).await.unwrap().id;
    let desktop = desktop(&harness).await;
    let shell = desktop.core.shell();
    // Without the event of the change, by which the grid would read again by itself.
    let _opens = desktop.gate.hold_opens();
    // The items are answered, and the collection is read only after another device has
    // changed its query.
    let path = format!("/api/collections/{}", red.0);
    let held = desktop.gate.hold(HttpMethod::Get, &path, At::Send);
    let place = Place::Collection { id: red.0 };
    let grid = desktop.core.grid(place, 0, TextUnits::Utf8).unwrap();
    // A grid with tiles shown reads its items without waiting for its collection.
    grid.show(0, 20);
    until("the items are counted", || {
        grid.state().item_count.is_some()
    })
    .await;
    held.reached(1).await;
    let other = hoard_api::CollectionChange {
        query: Some("title:blue".into()),
        ..Default::default()
    };
    owner.change_collection(red, other).await.unwrap();
    held.open();
    until("the collection is read", || {
        grid.state().collection_kind.is_some()
    })
    .await;

    grid.select_all();
    let selected = grid.selected().unwrap();
    let answer = trashing(&shell, selected).await;
    assert_eq!(answer, Err(StateError::ResultChanged));
    assert!(trashed(&harness).await.is_empty());
    harness.stop().await;
}

#[tokio::test]
async fn a_grid_shows_the_change_at_its_answer_and_under_a_viewer_catches_up_after_it() {
    const COUNT: u64 = 300;
    let harness = filled(Harness::local_only(0).await, COUNT).await;
    let desktop = desktop(&harness).await;
    let shell = desktop.core.shell();
    // No notice comes.
    let opens = desktop.gate.hold_opens();
    let grid = all(&desktop).await;
    shown(&grid, 0).await;
    grid.select(2, 4, true);
    let of = grid.selected().unwrap();
    let done = shell.change_selected(of, StateChange::MoveToTrash).await;
    let count = |expected: u64| {
        let grid = &grid;
        async move {
            until("the count", || grid.state().item_count == Some(expected)).await;
        }
    };
    count(COUNT - 3).await;
    assert_eq!(shell.undo(done.unwrap()).await, Ok(3));
    // What comes back is in no grid's tiles, so that waits for a notice.
    grid.reload();
    count(COUNT).await;
    grid.end_selecting();

    opens.open();
    until("the stream is open", || {
        desktop.open.load(Ordering::SeqCst) > 0
    })
    .await;
    shown(&grid, 0).await;
    let viewer = grid.open(0);
    grid.select(2, 4, true);
    let of = grid.selected().unwrap();
    let moved = shell.change_selected(of, StateChange::MoveToTrash).await;
    assert_eq!(moved.unwrap().count(), 3);
    // A departed tile is given by no selection, and keeps its place.
    grid.select_all();
    let around = [Run { first: 0, count: 2 }, Run { first: 5, count: 1 }];
    until("the three are found gone", || {
        grid.selected_in(0, 6) == around
    })
    .await;
    assert_eq!(grid.state().item_count, Some(COUNT));
    drop(viewer);
    count(COUNT - 3).await;
    until("the tiles moved up", || {
        matches!(&grid.tiles(2, 1)[..], [Tile::Item { item }] if item.id == id(COUNT - 5).to_string())
    })
    .await;
    harness.stop().await;
}

#[tokio::test]
async fn an_item_marked_sensitive_leaves_unless_the_device_sees_them() {
    const COUNT: u64 = 300;
    let harness = filled(Harness::local_only(0).await, COUNT).await;
    let desktop = desktop(&harness).await;
    let shell = watched(&desktop).await;
    let grid = all(&desktop).await;
    let inbox = desktop.core.grid(Place::Inbox, 0, TextUnits::Utf8).unwrap();
    ready(&inbox).await;
    shown(&grid, 0).await;
    // As the owner is from the start.
    assert!(shell.state().sensitive_granted && !shell.state().shows_sensitive);

    grid.select(1, 3, true);
    let marked = |n: u64, sensitive| shell.set_sensitive(id(n).to_string(), sensitive);
    assert_eq!(marked(COUNT - 2, true).await, Ok(()));
    assert_eq!(selection(&grid).count, 2);
    for grid in [&grid, &inbox] {
        until("it left", || grid.state().item_count == Some(COUNT - 1)).await;
    }

    shown(&grid, 0).await;
    let viewer = grid.open(0);
    until("it is shown", || {
        viewer.state().status == ViewerStatus::Ready
    })
    .await;
    assert_eq!(marked(COUNT, true).await, Ok(()));
    until("it is gone", || viewer.state().status == ViewerStatus::Gone).await;
    // It keeps its place under the viewer.
    assert_eq!(viewer.state().position, Some(0));
    assert_eq!(grid.state().item_count, Some(COUNT - 1));
    grid.select_all();
    assert_eq!(grid.selected_in(0, 3), [Run { first: 1, count: 2 }]);
    drop(viewer);
    until("it left", || grid.state().item_count == Some(COUNT - 2)).await;

    let owner = harness.owner();
    let me = owner.me().await.unwrap().user.id;
    for granted in [false, true] {
        let grant = UserChange {
            sensitive_granted: Some(granted),
            ..Default::default()
        };
        owner.change_user(me, grant).await.unwrap();
        until("the grant", || shell.state().sensitive_granted == granted).await;
    }
    assert!(!shell.state().shows_sensitive);
    assert_eq!(shell.show_sensitive(true).await, Ok(()));
    until("the switch", || shell.state().shows_sensitive).await;
    for grid in [&grid, &inbox] {
        until("both are back", || grid.state().item_count == Some(COUNT)).await;
    }
    until("the count is read", || {
        shell.state().inbox_count == Some(COUNT)
    })
    .await;

    shown(&grid, 0).await;
    let viewer = grid.open(5);
    let known = || viewer.state().item.and_then(|item| item.sensitive);
    until("it is read", || known() == Some(false)).await;
    assert_eq!(marked(COUNT - 5, true).await, Ok(()));
    until("the viewer says so", || known() == Some(true)).await;
    until(
        "the tile does",
        || matches!(&grid.tiles(5, 1)[..], [Tile::Item { item }] if item.sensitive),
    )
    .await;
    assert_eq!(viewer.state().status, ViewerStatus::Ready);
    assert_eq!(grid.state().item_count, Some(COUNT));

    drop(viewer);
    assert_eq!(shell.show_sensitive(false).await, Ok(()));
    until("the switch is off", || !shell.state().shows_sensitive).await;
    until("they are out", || {
        grid.state().item_count == Some(COUNT - 3)
    })
    .await;
    harness.stop().await;
}

#[tokio::test]
async fn a_selection_of_the_trash_is_deleted_for_good_and_the_rest_stays() {
    const COUNT: u64 = 300;
    let harness = filled(Harness::local_only(0).await, COUNT).await;
    let owner = harness.owner();
    // One is sensitive, which this device does not see.
    let sensitive = ItemStateChange {
        sensitive: Some(true),
        trashed: Some(true),
        ..Default::default()
    };
    owner.change_item(id(1), sensitive).await.unwrap();
    let trashed = SelectionChange {
        of: Some(Selection::Items((2..=COUNT).map(id).collect())),
        trashed: Some(true),
        ..Default::default()
    };
    owner.change_items(trashed).await.unwrap();
    let desktop = desktop(&harness).await;
    let shell = watched(&desktop).await;
    let trash = desktop.core.grid(Place::Trash, 0, TextUnits::Utf8).unwrap();
    let state = ready(&trash).await;
    assert_eq!((state.item_count, state.unseen), (Some(COUNT - 1), true));
    until("the stream is open", || {
        desktop.open.load(Ordering::SeqCst) > 0
    })
    .await;

    // The job cannot delete while a blob is pinned.
    let pin = harness.state.blobs.pin().await;
    shown(&trash, 0).await;
    trash.select(0, 9, true);
    let of = trash.selected().unwrap();
    let picked: Vec<u64> = (1..=COUNT).filter(|n| holds(&of, *n)).collect();
    assert_eq!(picked.len(), 10);
    assert_eq!(shell.delete_selected_for_good(of).await, Ok(()));
    assert!(matches!(
        shell.state().emptying,
        TrashEmptying::Running { .. }
    ));
    drop(pin);
    until("it is done", || shell.state().emptying == TrashEmptying::No).await;
    until("they left the grid", || {
        trash.state().item_count == Some(COUNT - 11)
    })
    .await;
    let left: Vec<u64> = rows(&harness).await.into_keys().collect();
    let expected: Vec<u64> = (1..=COUNT).filter(|n| !picked.contains(n)).collect();
    assert_eq!(left, expected);
    harness.stop().await;
}

/// Hides the item `n` in the Trash from a device that does not see sensitive items. No
/// notice tells of it.
async fn hide_in_the_trash(harness: &Harness, n: u64) {
    (harness.state.database)
        .write(move |tx| {
            tx.execute(
                "UPDATE items SET sensitive = 1, trashed_at = 1 WHERE id = ?1",
                [id(n).as_bytes().as_slice()],
            )
        })
        .await
        .expect("it is hidden");
}

#[tokio::test]
async fn the_trash_is_read_again_at_the_end_of_a_purge_that_no_notice_told_of() {
    const COUNT: u64 = 5;
    let harness = filled(Harness::local_only(0).await, COUNT).await;
    let owner = harness.owner();
    // Trashed an hour from now, by the clock, so that no emptying here deletes them: it
    // deletes the hidden alone, of which this device has no notice.
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
    let later = now.unwrap().as_millis() as i64 + 3_600_000;
    (harness.state.database)
        .write(move |tx| tx.execute("UPDATE items SET trashed_at = ?1", [later]))
        .await
        .expect("they are trashed");
    hide_in_the_trash(&harness, 1).await;
    let desktop = desktop(&harness).await;
    let shell = watched(&desktop).await;
    let trash = desktop.core.grid(Place::Trash, 0, TextUnits::Utf8).unwrap();
    let state = ready(&trash).await;
    assert_eq!((state.item_count, state.unseen), (Some(COUNT - 1), true));
    assert_eq!(shell.empty_trash().await, Ok(()));
    until("nothing is hidden", || !trash.state().unseen).await;
    assert_eq!(trash.state().item_count, Some(COUNT - 1));

    // Under an open viewer, once that closes.
    hide_in_the_trash(&harness, 2).await;
    trash.reload();
    until("one is hidden", || trash.state().unseen).await;
    shown(&trash, 0).await;
    let viewer = trash.open(0);
    assert_eq!(shell.empty_trash().await, Ok(()));
    until("it is done", || shell.state().emptying == TrashEmptying::No).await;
    // The notices are met in order, and this one shows.
    let titled = |tile: &Tile| match tile {
        Tile::Item { item } => item.title.as_deref() == Some("met"),
        _ => false,
    };
    let Tile::Item { item } = &trash.tiles(0, 1)[0] else {
        panic!("not an item");
    };
    let title = ItemFieldsChange {
        set: vec![ItemFieldSet {
            key: "title".into(),
            value: FieldValue::Text("met".into()),
        }],
        clear: Vec::new(),
    };
    let shown_first = item.id.parse().unwrap();
    owner.change_item_fields(shown_first, title).await.unwrap();
    until("the notices are met", || titled(&trash.tiles(0, 1)[0])).await;
    let reads = || {
        let urls = desktop.urls.lock().unwrap();
        let first = |url: &&String| url.contains("/places/trash/items") && !url.contains("until=");
        urls.iter().filter(first).count()
    };
    let before = reads();
    drop(viewer);
    until("the grid is read from its start", || reads() > before).await;
    until("nothing is hidden", || !trash.state().unseen).await;
    harness.stop().await;
}

/// The path of the summary of a selection.
const SUMMARY: &str = "/api/items/summary";

/// What [`marked`] gives the items of [`places`].
struct Marks {
    places: Places,
    ink: TagId,
    mood: FieldId,
}

fn text(value: &str) -> FieldValue {
    FieldValue::Text(value.into())
}

async fn set(owner: &ApiClient, items: &[u64], key: &str, value: Option<FieldValue>) {
    let change = SelectionChange {
        of: Some(Selection::Items(items.iter().copied().map(id).collect())),
        field: Some(FieldEdit {
            key: key.into(),
            value,
        }),
        ..Default::default()
    };
    owner.change_items(change).await.unwrap();
}

async fn give(owner: &ApiClient, items: &[u64], tag: TagId) {
    let change = SelectionChange {
        of: Some(Selection::Items(items.iter().copied().map(id).collect())),
        add_tag: Some(TagChoice::Id(tag)),
        ..Default::default()
    };
    owner.change_items(change).await.unwrap();
}

/// Files the items of [`filled`] as [`places`] does. Every one of them, and the one more,
/// has the tag `ink`, under `art`, the rating 4, the source and the mood `calm`; the first
/// two alone have an artist, and none an album.
async fn marked(harness: &Harness, count: u64) -> Marks {
    let owner = harness.owner();
    let places = places(harness, count).await;
    let tag = async |name: &str, parent| {
        let new = NewTag {
            name: name.into(),
            parent,
        };
        owner.make_tag(new).await.unwrap().id
    };
    let art = tag("art", None).await;
    let ink = tag("ink", Some(art)).await;
    let mood = NewField {
        key: "mood".into(),
        name: "Mood".into(),
        r#type: FieldType::Choice,
        choices: vec!["calm".into(), "wild".into()],
    };
    let mood = owner.define_field(mood).await.unwrap().id;
    let all: Vec<u64> = (1..=count + 1).collect();
    give(&owner, &all, ink).await;
    set(&owner, &all, "rating", Some(FieldValue::Integer(4))).await;
    set(&owner, &all, "source", Some(text("example.org/a"))).await;
    set(&owner, &all, "mood", Some(text("calm"))).await;
    set(&owner, &[1, 2], "artist", Some(text("Ann"))).await;
    Marks { places, ink, mood }
}

/// The grid of `place`, or of the search for the items' title in it.
async fn grid_of(desktop: &Desktop, place: Place, search: bool) -> Arc<GridModel> {
    let grid = desktop.core.grid(place, 0, TextUnits::Utf8).unwrap();
    ready(&grid).await;
    if search {
        let search = GridSearch {
            text: "title:red".into(),
            everywhere: true,
        };
        grid.set_search(Some(search)).unwrap();
        until("the search is shown", || {
            let state = grid.state();
            state.search.is_some_and(|search| search.results_shown)
        })
        .await;
    }
    let folders = grid.state().children_count.unwrap_or(0);
    shown(&grid, folders).await;
    grid
}

/// The kinds of grid a selection is made in; true for a search.
fn kinds(places: &Places) -> [(Place, bool); 5] {
    [
        (Place::All, false),
        (Place::Tag { id: places.tag.0 }, false),
        (
            Place::Collection {
                id: places.collection.0,
            },
            false,
        ),
        (Place::Collection { id: places.smart.0 }, false),
        (Place::All, true),
    ]
}

/// The position of the item `n`, which is loaded.
fn at(grid: &GridModel, n: u64) -> u64 {
    let wanted = id(n).to_string();
    let state = grid.state();
    let tiles = grid.tiles(0, state.children_count.unwrap() + state.item_count.unwrap());
    let is = |tile: &Tile| matches!(tile, Tile::Item { item } if item.id == wanted);
    tiles.iter().position(is).expect("it is loaded") as u64
}

/// Selects the items `items`, or with `everything` all but them.
fn pick(grid: &GridModel, items: &[u64], everything: bool) {
    grid.end_selecting();
    if everything {
        grid.select_all();
    }
    for n in items {
        let at = at(grid, *n);
        grid.select(at, at, !everything);
    }
}

fn summary_state(grid: &GridModel) -> SelectionSummaryState {
    selection(grid).summary
}

/// Waits until the summary is `Ready` and `ok`.
async fn summary(
    grid: &GridModel,
    what: &str,
    ok: impl Fn(&SelectionSummary) -> bool,
) -> SelectionSummary {
    let ready = || match summary_state(grid) {
        SelectionSummaryState::Ready { summary } if ok(&summary) => Some(summary),
        _ => None,
    };
    until(what, || ready().is_some()).await;
    ready().expect("it stays so")
}

fn tags(summary: &SelectionSummary) -> Vec<&str> {
    summary.tags.iter().map(|tag| &*tag.name).collect()
}

fn held(summary: &SelectionSummary, key: &str) -> Held {
    let mut fields = summary.fields.iter();
    let field = fields.find(|field| field.key == key).expect(key);
    field.held.clone()
}

fn same_text(value: &str) -> Held {
    Held::Same {
        value: DetailsValue::Text {
            value: value.into(),
        },
    }
}

/// Watches a grid, and keeps each summary its states gave.
#[derive(Default)]
struct Summaries(Mutex<Vec<SelectionSummaryState>>);

impl GridListener for Summaries {
    fn on_change(&self, state: GridState) -> Result<(), ListenerError> {
        let summary = state.selection.map(|selection| selection.summary);
        self.0.lock().unwrap().extend(summary);
        Ok(())
    }
}

#[tokio::test]
async fn a_summary_says_what_the_selected_have_in_common_in_every_kind_of_grid() {
    const COUNT: u64 = 8;
    let harness = filled(Harness::local_only(0).await, COUNT).await;
    let marks = marked(&harness, COUNT).await;
    let desktop = desktop(&harness).await;
    for (place, search) in kinds(&marks.places) {
        let grid = grid_of(&desktop, place, search).await;
        let items = grid.state().item_count.unwrap();
        for everything in [false, true] {
            let what = format!("{place:?}, {search}, {everything}");
            // The two with an artist, or everything but one of them.
            pick(&grid, if everything { &[1] } else { &[1, 2] }, everything);
            assert_eq!(summary_state(&grid), SelectionSummaryState::None, "{what}");
            grid.summarise_selection(true);
            assert_ne!(summary_state(&grid), SelectionSummaryState::None);
            let summary = summary(&grid, &what, |_| true).await;
            let count = if everything { items - 1 } else { 2 };
            assert_eq!(summary.count, count, "{what}");
            // The one that is only in the others has no `sketch`.
            let filed = !everything || items == COUNT;
            let carried: &[&str] = if filed { &["ink", "sketch"] } else { &["ink"] };
            assert_eq!(tags(&summary), carried, "{what}");
            let path: Vec<&str> = (summary.tags[0].path.iter())
                .map(|step| &*step.name)
                .collect();
            assert_eq!(path, ["art"]);
            let artist = match everything {
                true => Held::Mixed,
                false => same_text("Ann"),
            };
            let rating = DetailsValue::Rating { value: 4 };
            let calm = DetailsValue::Choice {
                name: "calm".into(),
            };
            let rows = [
                ("rating", FieldKind::Rating, Held::Same { value: rating }),
                ("artist", FieldKind::Text, artist),
                ("album", FieldKind::Text, Held::None),
                ("source", FieldKind::Text, same_text("example.org/a")),
                ("date", FieldKind::Date, Held::None),
                ("mood", FieldKind::Choice, Held::Same { value: calm }),
            ];
            let answered = summary.fields.iter();
            let answered: Vec<_> = answered
                .map(|field| (&*field.key, field.kind, field.held.clone()))
                .collect();
            assert_eq!(answered, rows, "{what}");
            let (source, mood) = (&summary.fields[3], &summary.fields[5]);
            assert_eq!(source.link.as_deref(), Some("https://example.org/a"));
            assert_eq!(mood.name.as_deref(), Some("Mood"));
            assert_eq!(mood.choices, ["calm", "wild"]);
            grid.summarise_selection(false);
            assert_eq!(summary_state(&grid), SelectionSummaryState::None);
        }
        grid.summarise_selection(true);
        grid.end_selecting();
        grid.select_all();
        assert_eq!(summary_state(&grid), SelectionSummaryState::None);
    }
    harness.stop().await;
}

#[tokio::test]
async fn a_summary_is_read_again_at_every_change_and_stays_shown_meanwhile() {
    const COUNT: u64 = 8;
    let mut harness = filled(Harness::start().await, COUNT).await;
    let marks = marked(&harness, COUNT).await;
    let desktop = desktop(&harness).await;
    let link = InviteRequest {
        name: "Ada".into(),
        role: Role::Admin,
    };
    let link = harness.owner().invite(link).await.unwrap().link;
    let dir = Scratch::new();
    let phone = core_in(&dir, &harness, None).await;
    phone.pair(link, "Phone".into()).await.unwrap();
    let other = phone.active_client().unwrap();
    let shell = desktop.core.shell();
    let grid = grid_of(&desktop, Place::All, false).await;
    until("the stream is open", || {
        desktop.open.load(Ordering::SeqCst) > 0
    })
    .await;
    pick(&grid, &[1, 2], false);
    grid.summarise_selection(true);
    summary(&grid, "the first", |_| true).await;

    grid.toggle(at(&grid, 3));
    assert_eq!(summary_state(&grid), SelectionSummaryState::Reading);
    let three = summary(&grid, "of the three", |summary| summary.count == 3).await;
    assert_eq!(held(&three, "artist"), Held::Mixed);

    let seen = Arc::new(Summaries::default());
    let watch = grid.watch(seen.clone());
    // This device's edit over a selection.
    let edit = SelectionEdit::SetField {
        key: "artist".into(),
        value: DetailsValue::Text { value: "Bo".into() },
    };
    let of = grid.selected().unwrap();
    assert_eq!(shell.edit_selected(of, edit).await.unwrap().count(), 3);
    summary(&grid, "the edit", |now| {
        held(now, "artist") == same_text("Bo")
    })
    .await;
    // Another device's change of an item.
    let album = ItemFieldsChange {
        set: vec![ItemFieldSet {
            key: "album".into(),
            value: text("Tides"),
        }],
        clear: Vec::new(),
    };
    other.change_item_fields(id(2), album).await.unwrap();
    summary(&grid, "another's change", |now| {
        held(now, "album") == Held::Mixed
    })
    .await;
    // A change of the tags.
    let renamed = TagChange {
        name: Some("pen".into()),
        ..Default::default()
    };
    other.change_tag(marks.ink, renamed).await.unwrap();
    summary(&grid, "the tag", |now| tags(now) == ["pen", "sketch"]).await;
    // Of the fields.
    let renamed = FieldChange {
        name: Some("Humour".into()),
        ..Default::default()
    };
    other.change_field(marks.mood, renamed).await.unwrap();
    summary(&grid, "the field", |now| {
        now.fields[5].name.as_deref() == Some("Humour")
    })
    .await;
    // And what no notice tells of, at the reset that follows.
    harness.pause().await;
    harness.resume().await;
    (harness.state.database)
        .write(|tx| tx.execute("UPDATE items SET rating = 5", []))
        .await
        .expect("the ratings are set");
    let five = Held::Same {
        value: DetailsValue::Rating { value: 5 },
    };
    summary(&grid, "the reset", |now| held(now, "rating") == five).await;
    grid.unwatch(watch);
    let seen = std::mem::take(&mut *seen.0.lock().unwrap());
    let ready = |seen: &SelectionSummaryState| matches!(seen, SelectionSummaryState::Ready { .. });
    assert!(seen.iter().all(ready), "{seen:?}");
    harness.stop().await;
}

#[tokio::test]
async fn a_summary_is_read_again_at_a_viewers_edit_and_at_a_reload_of_everything() {
    let harness = filled(Harness::local_only(0).await, 8).await;
    let desktop = desktop(&harness).await;
    // No notice comes.
    let _opens = desktop.gate.hold_opens();
    let grid = all(&desktop).await;
    shown(&grid, 0).await;
    pick(&grid, &[1, 2], false);
    grid.summarise_selection(true);
    summary(&grid, "the first", |now| held(now, "artist") == Held::None).await;
    let viewer = grid.open(at(&grid, 1));
    let ann = DetailsValue::Text {
        value: "Ann".into(),
    };
    let set = viewer.set_field(id(1).to_string(), "artist".into(), ann);
    assert_eq!(set.await, Ok(()));
    summary(&grid, "the viewer's edit", |now| {
        held(now, "artist") == Held::Mixed
    })
    .await;
    drop(viewer);

    pick(&grid, &[], true);
    grid.summarise_selection(true);
    summary(&grid, "of everything", |now| now.count == 8).await;
    remove(&harness, 3).await;
    grid.reload();
    summary(&grid, "the reload", |now| now.count == 7).await;
    harness.stop().await;
}

#[tokio::test]
async fn a_summary_is_read_again_when_the_account_changes() {
    let harness = filled(Harness::local_only(0).await, 8).await;
    sees_sensitive(&harness).await;
    let row = Row {
        inbox: true,
        sensitive: false,
        trashed: false,
    };
    put(&harness, row, 1, StateChange::MarkSensitive).await;
    let desktop = desktop(&harness).await;
    let grid = all(&desktop).await;
    shown(&grid, 0).await;
    until("the stream is open", || {
        desktop.open.load(Ordering::SeqCst) > 0
    })
    .await;
    pick(&grid, &[1, 2], false);
    grid.summarise_selection(true);
    summary(&grid, "of both", |now| now.count == 2).await;
    let hides = DeviceChange {
        shows_sensitive: Some(false),
        ..Default::default()
    };
    harness.owner().change_this_device(hides).await.unwrap();
    summary(&grid, "without the sensitive one", |now| now.count == 1).await;
    harness.stop().await;
}

/// How many summaries were asked for.
fn summaries_sent(desktop: &Desktop) -> usize {
    let urls = desktop.urls.lock().unwrap();
    urls.iter()
        .filter(|url| **url == format!("POST {SUMMARY}"))
        .count()
}

#[tokio::test]
async fn an_answer_from_before_an_edits_is_never_shown() {
    let harness = filled(Harness::local_only(0).await, 8).await;
    let desktop = desktop(&harness).await;
    let shell = desktop.core.shell();
    // No notice comes.
    let _opens = desktop.gate.hold_opens();
    let grid = all(&desktop).await;
    shown(&grid, 0).await;
    let seen = Arc::new(Summaries::default());
    grid.watch(seen.clone());
    let reads = desktop.gate.hold(HttpMethod::Post, SUMMARY, At::Answer);
    grid.select(0, 1, true);
    grid.summarise_selection(true);
    // The library has answered with no tag, and the grid has not heard.
    reads.reached(1).await;
    let edit = SelectionEdit::AddTag {
        tag: TagToAdd::New { name: "ink".into() },
    };
    let done = shell.edit_selected(grid.selected().unwrap(), edit).await;
    assert_eq!(done.unwrap().tag().unwrap().name, "ink");
    // By the answer to another, a read that the first began would have been sent.
    let rate = SelectionEdit::SetField {
        key: "rating".into(),
        value: DetailsValue::Rating { value: 3 },
    };
    let done = shell.edit_selected(grid.selected().unwrap(), rate).await;
    assert_eq!(done.unwrap().count(), 2);
    assert_eq!(summaries_sent(&desktop), 1, "one at a time");
    reads.release();
    reads.reached(2).await;
    assert_eq!(summary_state(&grid), SelectionSummaryState::Reading);
    reads.open();
    summary(&grid, "after the edit", |now| tags(now) == ["ink"]).await;
    let seen = std::mem::take(&mut *seen.0.lock().unwrap());
    let bare = |seen: &SelectionSummaryState| matches!(seen, SelectionSummaryState::Ready { summary } if summary.tags.is_empty());
    assert!(!seen.iter().any(bare), "{seen:?}");
    harness.stop().await;
}

#[tokio::test]
async fn a_summary_that_cannot_be_read_is_failed_until_it_is_tried_again() {
    let harness = filled(Harness::local_only(0).await, 600).await;
    let desktop = desktop(&harness).await;
    let grid = all(&desktop).await;
    shown(&grid, 0).await;
    let failed = SelectionSummaryState::Failed { can_retry: true };
    let fails = |request: &str| *desktop.fail_once.lock().unwrap() = Some(request.into());
    let is_failed = async || until("it failed", || summary_state(&grid) == failed).await;

    grid.select(0, 4, true);
    for path in ["GET /api/fields", &format!("POST {SUMMARY}")] {
        fails(path);
        grid.summarise_selection(true);
        is_failed().await;
        grid.retry_summary();
        assert_eq!(summary_state(&grid), SelectionSummaryState::Reading);
        summary(&grid, path, |now| now.count == 5).await;
        grid.summarise_selection(false);
    }

    grid.summarise_selection(true);
    fails(&format!("GET {ALL}"));
    grid.select(300, 349, true);
    is_failed().await;
    // A range that fails again is still held as asked.
    fails(&format!("GET {ALL}"));
    grid.retry_summary();
    is_failed().await;
    let state = selection(&grid);
    assert_eq!((state.count, state.range_lost), (55, false));
    grid.retry_summary();
    summary(&grid, "with the range", |now| now.count == 55).await;
    harness.stop().await;
}

/// What an edit may change of an item.
#[derive(Debug, Clone, PartialEq)]
struct Marked {
    tags: BTreeSet<TagId>,
    rating: Option<u8>,
    mood: Option<FieldValue>,
}

/// Every item's, of the `count` there are, by its number.
async fn all_marked(owner: &ApiClient, count: u64) -> BTreeMap<u64, Marked> {
    let mut all = BTreeMap::new();
    for n in 1..=count {
        let item = owner.item(id(n)).await.unwrap();
        let mut fields = item.fields.into_iter();
        let marked = Marked {
            tags: item.tags.iter().map(|tag| tag.id).collect(),
            rating: item.rating,
            mood: fields
                .find(|field| field.key == "mood")
                .map(|field| field.value),
        };
        all.insert(n, marked);
    }
    all
}

#[tokio::test]
async fn each_edit_is_of_the_selection_alone_in_every_kind_of_grid_and_undone_exactly() {
    const COUNT: u64 = 8;
    let harness = filled(Harness::local_only(0).await, COUNT).await;
    let marks = marked(&harness, COUNT).await;
    let owner = harness.owner();
    // One that some have, and values that differ.
    let some = NewTag {
        name: "some".into(),
        parent: None,
    };
    let some = owner.make_tag(some).await.unwrap().id;
    give(&owner, &[2, 5], some).await;
    set(&owner, &[3], "rating", Some(FieldValue::Integer(2))).await;
    set(&owner, &[4], "rating", None).await;
    set(&owner, &[3], "mood", Some(text("wild"))).await;
    set(&owner, &[4], "mood", None).await;
    let desktop = desktop(&harness).await;
    let shell = desktop.core.shell();
    let calm = DetailsValue::Choice {
        name: "Calm".into(),
    };
    let key = |key: &str| key.to_owned();
    let edits = [
        SelectionEdit::AddTag {
            tag: TagToAdd::Existing { id: some.0 },
        },
        SelectionEdit::AddTag {
            tag: TagToAdd::New { name: "new".into() },
        },
        SelectionEdit::RemoveTag { tag: marks.ink.0 },
        SelectionEdit::SetField {
            key: key("rating"),
            value: DetailsValue::Rating { value: 4 },
        },
        SelectionEdit::ClearField { key: key("Rating") },
        SelectionEdit::SetField {
            key: key("mood"),
            value: calm,
        },
        SelectionEdit::ClearField { key: key("mood") },
    ];
    for (place, search) in kinds(&marks.places) {
        let grid = grid_of(&desktop, place, search).await;
        let members = grid.state().item_count.unwrap();
        for everything in [false, true] {
            for edit in &edits {
                let what = format!("{edit:?} in {place:?}, {search}, {everything}");
                let picked: &[u64] = if everything { &[1] } else { &[2, 3, 4] };
                pick(&grid, picked, everything);
                let chosen = |n: &u64| *n <= members && picked.contains(n) != everything;
                let before = all_marked(&owner, COUNT + 1).await;
                let state = selection(&grid);
                let of = grid.selected().unwrap();
                let done = shell.edit_selected(of, edit.clone()).await.expect(&what);
                let tag = done.tag();
                let mut expected = before.clone();
                for (_, marked) in expected.iter_mut().filter(|(n, _)| chosen(n)) {
                    match edit {
                        SelectionEdit::AddTag { .. } => {
                            marked.tags.insert(TagId(tag.as_ref().unwrap().id));
                        }
                        SelectionEdit::RemoveTag { tag } => {
                            marked.tags.remove(&TagId(*tag));
                        }
                        SelectionEdit::SetField { key, .. } if key == "mood" => {
                            marked.mood = Some(text("calm"));
                        }
                        SelectionEdit::SetField { .. } => marked.rating = Some(4),
                        SelectionEdit::ClearField { key } if key == "mood" => marked.mood = None,
                        SelectionEdit::ClearField { .. } => marked.rating = None,
                    }
                }
                assert_eq!(all_marked(&owner, COUNT + 1).await, expected, "{what}");
                let differ = expected.iter().filter(|(n, now)| before[n] != **now);
                let differ = differ.count() as u64;
                assert!(differ > 0);
                assert_eq!((done.count(), done.can_undo()), (differ, true), "{what}");
                let tag = tag.map(|tag| (tag.name, tag.path.len()));
                let named = match edit {
                    SelectionEdit::AddTag {
                        tag: TagToAdd::Existing { .. },
                    } => Some(("some".to_owned(), 0)),
                    SelectionEdit::AddTag { .. } => Some(("new".to_owned(), 0)),
                    SelectionEdit::RemoveTag { .. } => Some(("ink".to_owned(), 1)),
                    _ => None,
                };
                assert_eq!(tag, named, "{what}");
                let now = selection(&grid);
                assert_eq!((now.count, now.version), (state.count, state.version));
                assert_eq!(shell.undo_edit(done).await, Ok(differ), "{what}");
                assert_eq!(all_marked(&owner, COUNT + 1).await, before, "{what}");
            }
        }
    }
    harness.stop().await;
}

#[tokio::test]
async fn a_grid_is_read_again_in_place_at_an_edits_answer_and_keeps_what_was_picked() {
    const COUNT: u64 = 30;
    let harness = filled(Harness::local_only(0).await, COUNT).await;
    let places = places(&harness, COUNT).await;
    let desktop = desktop(&harness).await;
    let shell = desktop.core.shell();
    // No notice comes.
    let _opens = desktop.gate.hold_opens();
    let grid = grid_of(&desktop, Place::Tag { id: places.tag.0 }, false).await;
    pick(&grid, &[3, 4, 5], false);
    let edit = SelectionEdit::RemoveTag { tag: places.tag.0 };
    let of = grid.selected().unwrap();
    let done = shell.edit_selected(of, edit).await.unwrap();
    until("they left the grid", || {
        grid.state().item_count == Some(COUNT - 3)
    })
    .await;
    assert_eq!(selection(&grid).count, 3);
    let of = grid.selected().unwrap();
    assert!([3, 4, 5].iter().all(|n| holds(&of, *n)));
    assert_eq!(shell.undo_edit(done).await, Ok(3));
    harness.stop().await;
}

fn editing(
    shell: &Arc<ShellModel>,
    of: Arc<Selected>,
    edit: SelectionEdit,
) -> impl Future<Output = Result<Arc<Edited>, EditError>> + Send + 'static {
    let shell = shell.clone();
    async move { shell.edit_selected(of, edit).await }
}

#[tokio::test]
async fn an_edit_that_cannot_be_made_or_undone_changes_nothing_and_says_why() {
    const COUNT: u64 = 8;
    let harness = filled(Harness::local_only(0).await, COUNT).await;
    let marks = marked(&harness, COUNT).await;
    let owner = harness.owner();
    let desktop = desktop(&harness).await;
    let shell = desktop.core.shell();
    let grid = grid_of(&desktop, Place::All, false).await;
    pick(&grid, &[1, 2, 3], false);
    let selected = grid.selected().unwrap();
    let edited = |edit| editing(&shell, selected.clone(), edit);
    let before = all_marked(&owner, COUNT + 1).await;

    let set_to = |key: &str, value| SelectionEdit::SetField {
        key: key.into(),
        value,
    };
    let words = |value: &str| DetailsValue::Text {
        value: value.into(),
    };
    let choice = |name: &str| DetailsValue::Choice { name: name.into() };
    let named = |name: &str| SelectionEdit::AddTag {
        tag: TagToAdd::New { name: name.into() },
    };
    let clear = |key: &str| SelectionEdit::ClearField { key: key.into() };
    for (edit, problem) in [
        (named("  "), ValueProblem::Empty),
        (named("a\nb"), ValueProblem::ControlCharacter),
        (
            set_to("rating", DetailsValue::Rating { value: 6 }),
            ValueProblem::OutOfRange,
        ),
        (set_to("rating", words("4")), ValueProblem::WrongType),
        (set_to("mood", choice("sad")), ValueProblem::WrongType),
        (set_to("nothing", words("x")), ValueProblem::WrongType),
        (set_to("title", words("x")), ValueProblem::WrongType),
        (clear("description"), ValueProblem::WrongType),
        (clear("added"), ValueProblem::WrongType),
    ] {
        let answer = edited(edit.clone()).await.err();
        assert_eq!(answer, Some(EditError::NotValid { problem }), "{edit:?}");
    }
    assert_eq!(changes_sent(&desktop), 0);
    let refused = |error: Option<EditError>| matches!(error, Some(EditError::Refused { .. }));
    let no_tag = SelectionEdit::RemoveTag { tag: 999 };
    assert!(refused(edited(no_tag).await.err()));
    assert_eq!(all_marked(&owner, COUNT + 1).await, before);

    // What each is undone by is no more.
    let new = edited(named("new")).await.unwrap();
    owner
        .delete_tag(TagId(new.tag().unwrap().id))
        .await
        .unwrap();
    let ink = SelectionEdit::RemoveTag { tag: marks.ink.0 };
    let ink = edited(ink).await.unwrap();
    owner.delete_tag(marks.ink).await.unwrap();
    set(&owner, &[1], "mood", Some(text("wild"))).await;
    let mood = edited(set_to("mood", choice("calm"))).await.unwrap();
    let fields = owner.fields().await.unwrap();
    let wild = fields[0].choices[1].id;
    let without = FieldChange {
        remove_choices: vec![wild],
        ..Default::default()
    };
    owner.change_field(marks.mood, without).await.unwrap();
    let unset = edited(clear("mood")).await.unwrap();
    let before = all_marked(&owner, COUNT + 1).await;
    for of_none in [new, ink, mood] {
        assert!(refused(shell.undo_edit(of_none).await.err()));
        assert_eq!(all_marked(&owner, COUNT + 1).await, before);
    }
    owner.delete_field(marks.mood).await.unwrap();
    assert!(refused(shell.undo_edit(unset).await.err()));

    // One that changed nothing has nothing to put back.
    let same = set_to("rating", DetailsValue::Rating { value: 4 });
    let same = edited(same).await.unwrap();
    assert_eq!(same.count(), 0);
    assert_eq!(shell.undo_edit(same).await, Ok(0));

    let smart = Place::Collection {
        id: marks.places.smart.0,
    };
    let grid = grid_of(&desktop, smart, false).await;
    grid.select_all();
    let of = grid.selected().unwrap();
    let other = hoard_api::CollectionChange {
        query: Some("title:blue".into()),
        ..Default::default()
    };
    (owner.change_collection(marks.places.smart, other).await).unwrap();
    let answer = shell.edit_selected(of, clear("rating")).await.err();
    assert_eq!(answer, Some(EditError::ResultChanged));
    harness.stop().await;
}

#[tokio::test]
async fn an_edit_of_too_many_is_not_sent_and_one_of_more_than_can_be_named_has_no_undo() {
    const COUNT: u64 = 100_002;
    let harness = filled(Harness::local_only(0).await, COUNT).await;
    let desktop = desktop(&harness).await;
    let shell = desktop.core.shell();
    let _opens = desktop.gate.hold_opens();
    let grid = all(&desktop).await;
    shown(&grid, 0).await;
    let held = desktop.gate.hold(HttpMethod::Get, ALL, At::Send);
    grid.select(0, COUNT - 2, true);
    grid.summarise_selection(true);
    let rated = || SelectionEdit::SetField {
        key: "rating".into(),
        value: DetailsValue::Rating { value: 3 },
    };
    let many = shell.edit_selected(grid.selected().unwrap(), rated()).await;
    assert_eq!(many.err(), Some(EditError::TooMany));
    assert_eq!(changes_sent(&desktop), 0);
    assert_eq!(summary_state(&grid), SelectionSummaryState::None);
    held.open();

    grid.select_all();
    let done = shell.edit_selected(grid.selected().unwrap(), rated()).await;
    let done = done.unwrap();
    assert_eq!((done.count(), done.can_undo()), (COUNT, false));
    let sent = changes_sent(&desktop);
    let undone = shell.undo_edit(done).await;
    assert!(
        matches!(undone, Err(EditError::Failed { .. })),
        "{undone:?}"
    );
    assert_eq!(changes_sent(&desktop), sent);
    harness.stop().await;
}

#[tokio::test]
async fn an_edit_over_a_selection_and_a_viewers_are_sent_in_the_order_taken() {
    let harness = filled(Harness::local_only(0).await, 8).await;
    let owner = harness.owner();
    let desktop = desktop(&harness).await;
    let shell = desktop.core.shell();
    let grid = all(&desktop).await;
    shown(&grid, 0).await;
    pick(&grid, &[1, 2], false);
    let selected = grid.selected().unwrap();
    let viewer = grid.open(at(&grid, 1));
    until("the item is read", || {
        viewer.state().status == ViewerStatus::Ready
    })
    .await;
    let edits = desktop.gate.hold(HttpMethod::Patch, "/fields", At::Send);
    let rate = |n: u64, value| {
        let viewer = viewer.clone();
        let value = DetailsValue::Rating { value };
        async move { (viewer.set_field(id(n).to_string(), "rating".into(), value)).await }
    };
    let over = |value| {
        let value = DetailsValue::Rating { value };
        let key = "rating".into();
        editing(
            &shell,
            selected.clone(),
            SelectionEdit::SetField { key, value },
        )
    };
    let first = taken(rate(1, 1)).await;
    let elsewhere = taken(rate(3, 1)).await;
    // Those of two items do not wait for each other.
    edits.reached(2).await;
    let both = taken(over(2)).await;
    let after = taken(rate(1, 3)).await;
    let last = taken(over(4)).await;
    // By the answer to a request made now, one sent out of its order would have been.
    let client = desktop.core.active_client().unwrap();
    client.me().await.unwrap();
    assert_eq!(changes_sent(&desktop), 0);
    edits.release();
    edits.release();
    assert_eq!((first.await, elsewhere.await), (Ok(()), Ok(())));
    // It finds what the first set, and the one after it what it set.
    assert_eq!(both.await.unwrap().count(), 2);
    edits.reached(3).await;
    client.me().await.unwrap();
    assert_eq!(changes_sent(&desktop), 1);
    let rating = async |n| owner.item(id(n)).await.unwrap().rating;
    assert_eq!((rating(1).await, rating(2).await), (Some(2), Some(2)));
    edits.open();
    assert_eq!(after.await, Ok(()));
    let last = last.await.unwrap();
    assert_eq!((rating(1).await, rating(2).await), (Some(4), Some(4)));
    assert_eq!(shell.undo_edit(last).await, Ok(2));
    assert_eq!((rating(1).await, rating(2).await), (Some(3), Some(2)));
    harness.stop().await;
}
