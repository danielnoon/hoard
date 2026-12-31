//! A grid's selection, against a real `hoard-server`.

use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use hoard_api::{
    CollectionItemsChange, DeviceChange, Everything, InviteRequest, ItemId, ItemStateChange,
    NewCollection, NewTag, Role, Selection, SelectionChange, SmartQuery, UserChange, Within,
};
use hoard_core::api::{ApiClient, GridPlace};
use hoard_core::grid::{
    GridModel, GridOrder, GridSearch, GridState, GridStatus, Run, Selected, SelectedSensitive,
    SelectionSize, SelectionState, Tile,
};
use hoard_core::http::HttpMethod;
use hoard_core::http::testing::{At, GatedClient, HANG};
use hoard_core::libraries::HoardCore;
use hoard_core::query::TextUnits;
use hoard_core::secrets::MemorySecretStore;
use hoard_core::shell::Place;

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
    *desktop.fail_once.lock().unwrap() = Some(ALL.into());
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
    let everything = || Selection::Items((1..=COUNT).map(id).collect());
    let new = |name: &str| NewCollection {
        name: name.into(),
        parent: None,
        smart: None,
    };
    let collection = owner.make_collection(new("Hands")).await.unwrap().id;
    // In an order of its own, the oldest first.
    let add = CollectionItemsChange {
        add: (1..=COUNT).map(id).collect(),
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
        of: Some(everything()),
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
    let outside = id(COUNT + 1);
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
        of: Some(everything()),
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
