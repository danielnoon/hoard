//! A grid's selection of collections, against a real `hoard-server`.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use hoard_api::{CollectionId, CollectionItemsChange, NewCollection, SmartQuery};
use hoard_core::api::ApiClient;
use hoard_core::grid::{GridModel, GridStatus, Run, Selecting, SelectionState, Step, Tile};
use hoard_core::http::HttpMethod;
use hoard_core::http::testing::{At, GatedClient, HANG, RequestGate};
use hoard_core::libraries::HoardCore;
use hoard_core::query::TextUnits;
use hoard_core::secrets::MemorySecretStore;
use hoard_core::shell::{CollectionError, FilingError, Place, ShellModel};

mod support;
use support::scratch::Scratch;
use support::{Counting, Harness};

const COLLECTIONS: &str = "/api/collections";

struct Desktop {
    core: Arc<HoardCore>,
    bodies: Arc<Mutex<Vec<String>>>,
    gate: Arc<GatedClient>,
    _dir: Scratch,
}

/// A core with `harness` as its bundled library.
async fn desktop(harness: &Harness) -> Desktop {
    let dir = Scratch::new();
    let tap = Counting::new(&harness.socket);
    let (bodies, gate) = (tap.bodies.clone(), tap.gate.clone());
    let (store, tcp) = (dir.path().join("device"), harness.tcp());
    let core = tokio::task::spawn_blocking(move || {
        HoardCore::new(
            tcp,
            Arc::new(MemorySecretStore::new()),
            store.to_string_lossy().into_owned(),
            Some(Arc::new(tap)),
            None,
        )
        .expect("a core starts")
    });
    Desktop {
        core: core.await.unwrap(),
        bodies,
        gate,
        _dir: dir,
    }
}

impl Desktop {
    fn shell(&self) -> Arc<ShellModel> {
        self.core.shell()
    }

    /// Holds the moves and reorders of collections before they are sent.
    fn hold_moves(&self) -> Arc<RequestGate> {
        self.gate.hold(HttpMethod::Patch, COLLECTIONS, At::Send)
    }

    /// How many requests changed anything.
    fn changes_sent(&self) -> usize {
        self.bodies.lock().unwrap().len()
    }

    /// Whatever was to be sent by now was: a request made now is answered.
    async fn settled(&self) {
        self.core.active_client().unwrap().me().await.unwrap();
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

/// The folder tiles loaded, by position and collection.
fn loaded(grid: &GridModel) -> Vec<(usize, i64)> {
    let total = grid.state().children_count.unwrap_or(0);
    let tiles = grid.tiles(0, total);
    let folders = tiles
        .iter()
        .enumerate()
        .filter_map(|(at, tile)| match tile {
            Tile::Child { child } => Some((at, child.id)),
            _ => None,
        });
    folders.collect()
}

fn shown(grid: &GridModel) -> Vec<i64> {
    loaded(grid).into_iter().map(|(_, id)| id).collect()
}

/// Opens the grid of `place` and waits until it is loaded.
async fn grid_of(desktop: &Desktop, place: Place) -> Arc<GridModel> {
    let grid = desktop.core.grid(place, 0, TextUnits::Utf8).unwrap();
    until("the grid is Ready or Empty", || {
        let status = grid.state().status;
        matches!(status, GridStatus::Ready | GridStatus::Empty { .. })
    })
    .await;
    let state = grid.state();
    let total = state.children_count.unwrap_or(0) + state.item_count.unwrap_or(0);
    grid.show(0, total.max(1));
    until("the tiles are loaded", || {
        !grid.tiles(0, total).contains(&Tile::Waiting)
    })
    .await;
    grid
}

type Waiting<T> = std::pin::Pin<Box<dyn Future<Output = T> + Send>>;

/// Polls the command once, which takes it, and gives what waits for its answer.
async fn taken<T: Send + 'static>(command: impl Future<Output = T> + Send + 'static) -> Waiting<T> {
    let mut command = Box::pin(command);
    let first = std::future::poll_fn(|cx| std::task::Poll::Ready(command.as_mut().poll(cx)));
    assert!(first.await.is_pending(), "it is answered already");
    command
}

async fn make(owner: &ApiClient, name: &str, parent: Option<CollectionId>) -> CollectionId {
    let new = NewCollection {
        name: name.into(),
        parent,
        smart: None,
    };
    owner.make_collection(new).await.unwrap().id
}

async fn make_smart(owner: &ApiClient, name: &str) -> CollectionId {
    let new = NewCollection {
        name: name.into(),
        parent: None,
        smart: Some(SmartQuery {
            query: "title:red".into(),
            sort: None,
        }),
    };
    owner.make_collection(new).await.unwrap().id
}

/// The collections in `parent`, in their order.
async fn children(harness: &Harness, parent: CollectionId) -> Vec<i64> {
    (harness.state.database)
        .write(move |tx| {
            tx.prepare("SELECT id FROM collections WHERE parent_id = ?1 ORDER BY position, id")?
                .query_map([parent.0], |row| row.get(0))?
                .collect::<Result<Vec<_>, _>>()
        })
        .await
        .expect("the children are read")
}

/// `home` with `count` collections in it, named by their numbers, and its ID.
async fn crowded(harness: &Harness, count: u64) -> (CollectionId, Vec<i64>) {
    let home = make(&harness.owner(), "Home", None).await;
    (harness.state.database)
        .write(move |tx| {
            tx.execute(
                "WITH RECURSIVE seq(n) AS (SELECT 1 UNION ALL SELECT n + 1 FROM seq WHERE n < ?2)
                 INSERT INTO collections
                     (parent_id, name, folded, position, smart, created_at)
                 SELECT ?1, printf('%04d', n), printf('%04d', n), n * 1024, 0, n FROM seq",
                [home.0, count as i64],
            )
        })
        .await
        .expect("the collections are made");
    let all = children(harness, home).await;
    (home, all)
}

fn run(first: u64, count: u64) -> Run {
    Run { first, count }
}

fn selection(grid: &GridModel) -> SelectionState {
    grid.state().selection.expect("a selection")
}

/// Waits until the folder tiles asked for are read, and the selected are found.
async fn read(grid: &GridModel) -> SelectionState {
    until("the folder tiles are read", || !selection(grid).reading).await;
    selection(grid)
}

async fn stepping(
    grid: &Arc<GridModel>,
    position: u64,
    step: Step,
) -> Waiting<Result<(), CollectionError>> {
    let grid = grid.clone();
    taken(async move { grid.step_children(position, step).await }).await
}

#[tokio::test]
async fn folder_tiles_of_any_kind_are_selected_among_themselves() {
    let harness = Harness::local_only(0).await;
    let owner = harness.owner();
    let hands = make(&owner, "Hands", None).await;
    let red = make_smart(&owner, "Red").await;
    let feet = make(&owner, "Feet", None).await;
    let desktop = desktop(&harness).await;
    let grid = grid_of(&desktop, Place::Collections).await;

    grid.select_children(0, 1, true);
    let state = selection(&grid);
    assert_eq!((state.holds, state.count), (Selecting::Collections, 2));
    grid.toggle_child(2);
    grid.toggle_child(0);
    assert_eq!(grid.selected_children_in(0, 10), [run(1, 2)]);
    assert_eq!(grid.selected_collections(), [red.0, feet.0]);
    assert!(selection(&grid).version > state.version);
    grid.select_all();
    assert_eq!(grid.selected_collections(), [hands.0, red.0, feet.0]);
    assert!(grid.selected().is_none());
    grid.end_selecting();
    assert_eq!(grid.state().selection, None);
    harness.stop().await;
}

#[tokio::test]
async fn folder_tiles_not_loaded_are_read_and_then_selected() {
    let harness = Harness::local_only(0).await;
    let (home, all) = crowded(&harness, 750).await;
    let desktop = desktop(&harness).await;
    let place = Place::Collection { id: home.0 };
    let grid = desktop.core.grid(place, 0, TextUnits::Utf8).unwrap();
    grid.show(0, 20);
    until("the first pages are loaded", || {
        grid.state().status == GridStatus::Ready && loaded(&grid).len() == 200
    })
    .await;

    let held = desktop.gate.hold(HttpMethod::Get, COLLECTIONS, At::Send);
    grid.select_children(150, 620, true);
    grid.select_children(300, 309, false);
    held.reached(2).await;
    let state = selection(&grid);
    assert!(state.reading);
    assert_eq!((state.holds, state.count), (Selecting::Collections, 461));
    let asked = [run(150, 150), run(310, 311)];
    assert_eq!(grid.selected_children_in(0, 1000), asked);
    held.open();
    let state = read(&grid).await;
    assert_eq!((state.count, state.range_lost), (461, false));
    assert_eq!(grid.selected_children_in(0, 1000), asked);
    let expected = [&all[150..300], &all[310..621]].concat();
    assert_eq!(grid.selected_collections(), expected);

    grid.select_all();
    read(&grid).await;
    assert_eq!(grid.selected_collections(), all);
    harness.stop().await;
}

#[tokio::test]
async fn a_selection_loses_those_deleted_or_moved_away_and_no_other() {
    let harness = Harness::local_only(0).await;
    let (home, all) = crowded(&harness, 350).await;
    let other = make(&harness.owner(), "Other", None).await;
    let desktop = desktop(&harness).await;
    let grid = grid_of(&desktop, Place::Collection { id: home.0 }).await;
    grid.select_children(0, 349, true);
    grid.show(0, 20);
    grid.reload();
    let state = read(&grid).await;
    assert_eq!((state.count, state.range_lost), (350, false));
    assert_eq!(grid.selected_collections(), all);

    // By this device, which the grid hears of.
    let shell = desktop.shell();
    shell
        .delete_collections(vec![all[0], all[320]])
        .await
        .unwrap();
    let moved = shell.move_collections(vec![all[150]], Some(other.0), None);
    moved.await.unwrap();
    let mut left = all.clone();
    left.retain(|id| ![all[0], all[320], all[150]].contains(id));
    until("those leave", || grid.selected_collections() == left).await;
    assert_eq!(selection(&grid).count, 347);

    // By another, which shows once the grid is read again.
    let gone = all[200];
    (harness.state.database)
        .write(move |tx| tx.execute("DELETE FROM collections WHERE id = ?1", [gone]))
        .await
        .expect("it is deleted");
    grid.reload();
    left.retain(|id| *id != gone);
    let state = read(&grid).await;
    assert_eq!((state.count, state.range_lost), (346, false));
    assert_eq!(grid.selected_collections(), left);
    assert!(left.contains(&all[349]), "one on a later page stays");
    assert_eq!(grid.selected_children_in(0, 1000), [run(0, 346)]);
    harness.stop().await;
}

#[tokio::test]
async fn a_step_moves_the_selected_side_by_side() {
    let harness = Harness::local_only(0).await;
    let (home, all) = crowded(&harness, 6).await;
    let [a, b, c, d, e, f] = all[..].try_into().unwrap();
    let desktop = desktop(&harness).await;
    let grid = grid_of(&desktop, Place::Collection { id: home.0 }).await;
    grid.toggle_child(2);
    grid.toggle_child(4);
    let held = desktop.hold_moves();
    let steps = [
        (Step::Earlier, [a, c, e, b, d, f]),
        (Step::Later, [a, b, c, e, d, f]),
        (Step::ToEnd, [a, b, d, f, c, e]),
        (Step::ToStart, [c, e, a, b, d, f]),
    ];
    for (n, (step, expected)) in steps.into_iter().enumerate() {
        // Whatever the position.
        let stepped = stepping(&grid, 5, step).await;
        held.reached(n + 1).await;
        assert_eq!(shown(&grid), expected, "{step:?}, at the call");
        held.release();
        assert_eq!(stepped.await, Ok(()));
        assert_eq!(children(&harness, home).await, expected, "{step:?}");
        assert_eq!(grid.selected_collections(), [c, e], "{step:?}");
    }
    held.open();

    // With the first of them first, though they are apart.
    grid.toggle_child(1);
    grid.toggle_child(5);
    assert_eq!(grid.selected_collections(), [c, f]);
    assert_eq!(grid.step_children(0, Step::Earlier).await, Ok(()));
    assert_eq!(shown(&grid), [c, e, a, b, d, f]);
    assert_eq!(children(&harness, home).await, [c, e, a, b, d, f]);
    harness.stop().await;
}

#[tokio::test]
async fn a_step_of_the_other_kind_or_of_tiles_still_read_is_refused() {
    let harness = Harness::local_only(0).await;
    let (home, all) = crowded(&harness, 450).await;
    let item = harness.add_item().await;
    let add = CollectionItemsChange {
        add: vec![item],
        ..Default::default()
    };
    let owner = harness.owner();
    owner.change_collection_items(home, add).await.unwrap();
    let desktop = desktop(&harness).await;
    let place = Place::Collection { id: home.0 };
    let grid = grid_of(&desktop, place).await;
    let sent = desktop.changes_sent();

    grid.select_children(0, 1, true);
    let refused = grid.step_items(450, Step::ToEnd).await;
    assert!(matches!(refused, Err(FilingError::Refused { .. })));
    grid.select_children(0, 1, false);
    grid.toggle(450);
    assert_eq!(selection(&grid).holds, Selecting::Items);
    let refused = grid.step_children(0, Step::Later).await;
    assert!(matches!(refused, Err(CollectionError::Refused { .. })));

    let grid = desktop.core.grid(place, 0, TextUnits::Utf8).unwrap();
    grid.show(0, 20);
    until("the first pages are loaded", || {
        grid.state().status == GridStatus::Ready && loaded(&grid).len() == 200
    })
    .await;
    let held = desktop.gate.hold(HttpMethod::Get, COLLECTIONS, At::Send);
    grid.select_children(100, 420, true);
    let refused = grid.step_children(0, Step::ToEnd).await;
    assert!(matches!(refused, Err(CollectionError::Refused { .. })));
    desktop.settled().await;
    assert_eq!(desktop.changes_sent(), sent, "nothing is sent");
    held.open();
    read(&grid).await;
    assert_eq!(grid.step_children(0, Step::ToStart).await, Ok(()));
    let expected = [&all[100..421], &all[..100], &all[421..]].concat();
    assert_eq!(children(&harness, home).await, expected);
    harness.stop().await;
}

#[tokio::test]
async fn a_step_with_one_not_loaded_is_sent_and_not_shown() {
    for (step, to) in [(Step::Earlier, 4), (Step::Later, 340)] {
        let harness = Harness::local_only(0).await;
        let (home, all) = crowded(&harness, 350).await;
        let desktop = desktop(&harness).await;
        let grid = grid_of(&desktop, Place::Collection { id: home.0 }).await;
        grid.toggle_child(5);
        grid.toggle_child(340);
        grid.show(0, 20);
        // The first page is read again, and those not on screen wait.
        let held = desktop.gate.hold(HttpMethod::Get, COLLECTIONS, At::Send);
        grid.reload();
        held.reached(1).await;
        held.release();
        until("the other pages are dropped", || loaded(&grid).len() == 100).await;
        assert!(selection(&grid).reading, "one is not found yet");

        let tiles = grid.tiles(0, 350);
        let moves = desktop.hold_moves();
        let stepped = stepping(&grid, 0, step).await;
        moves.reached(1).await;
        assert_eq!(grid.tiles(0, 350), tiles, "{step:?}");
        moves.open();
        held.open();
        assert_eq!(stepped.await, Ok(()));
        let mut expected = all.clone();
        expected.retain(|id| ![all[5], all[340]].contains(id));
        expected.splice(to..to, [all[5], all[340]]);
        assert_eq!(children(&harness, home).await, expected, "{step:?}");
        let state = read(&grid).await;
        assert_eq!((state.count, state.range_lost), (2, false));
        until("the grid follows", || {
            grid.selected_children_in(0, 350) == [run(to as u64, 2)]
        })
        .await;
        harness.stop().await;
    }
}
