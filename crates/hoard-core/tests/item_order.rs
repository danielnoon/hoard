//! A regular collection's items put in another order by hand, in its grid, against a real
//! `hoard-server`.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use hoard_api::{
    CollectionId, CollectionItemsChange, ItemId, NewCollection, SELECTION_IDS, SmartQuery,
};
use hoard_core::api::ApiClient;
use hoard_core::grid::{
    GridListener, GridModel, GridOrder, GridSearch, GridState, GridStatus, Run, Selected,
    SelectionSummaryState, Step, Tile,
};
use hoard_core::http::HttpMethod;
use hoard_core::http::testing::{At, GatedClient, HANG, RequestGate};
use hoard_core::libraries::HoardCore;
use hoard_core::listener::ListenerError;
use hoard_core::query::TextUnits;
use hoard_core::secrets::MemorySecretStore;
use hoard_core::shell::{Filed, FilingError, Place};

mod support;
use support::scratch::Scratch;
use support::{Counting, Harness};

/// The item numbered `n` of those [`filled`] makes.
fn id(n: u64) -> ItemId {
    ItemId::from_bytes(u128::from(n).to_be_bytes())
}

/// A server whose library holds `count` items: `n` from 1 was added at `n`, and is titled so
/// that the order by title is another than by ID.
async fn filled(count: u64) -> Harness {
    let harness = Harness::local_only(0).await;
    (harness.state.database)
        .write(move |tx| {
            tx.execute(
                "WITH RECURSIVE seq(n) AS (SELECT 1 UNION ALL SELECT n + 1 FROM seq WHERE n < ?1)
                 INSERT INTO items (id, inbox, title, added_at, changed_at)
                 SELECT unhex(printf('%032x', n)), 1, printf('red %06d', (n * 7919) % 100003), n, n
                 FROM seq",
                [count as i64],
            )
        })
        .await
        .expect("the library is filled");
    harness
}

struct Desktop {
    core: Arc<HoardCore>,
    urls: Arc<Mutex<Vec<String>>>,
    bodies: Arc<Mutex<Vec<String>>>,
    gate: Arc<GatedClient>,
    fail_once: Arc<Mutex<Option<String>>>,
    lose_once: Arc<Mutex<Option<String>>>,
    hold_events: Arc<Mutex<Option<Arc<RequestGate>>>>,
    _dir: Scratch,
}

/// A core with `harness` as its bundled library.
async fn desktop(harness: &Harness) -> Desktop {
    let dir = Scratch::new();
    let tap = Counting::new(&harness.socket);
    let (urls, bodies, gate) = (tap.urls.clone(), tap.bodies.clone(), tap.gate.clone());
    let (fail_once, lose_once) = (tap.fail_once.clone(), tap.lose_once.clone());
    let hold_events = tap.hold_events.clone();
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
        urls,
        bodies,
        gate,
        fail_once,
        lose_once,
        hold_events,
        _dir: dir,
    }
}

fn items_path(collection: CollectionId) -> String {
    format!("/api/collections/{}/items", collection.0)
}

impl Desktop {
    /// Holds the reorders of `collection` before they are sent.
    fn hold_reorders(&self, collection: CollectionId) -> Arc<RequestGate> {
        let path = items_path(collection);
        self.gate.hold(HttpMethod::Patch, &path, At::Send)
    }

    /// The next reorder of `collection` is not sent, and gets no answer.
    fn fail_reorder(&self, collection: CollectionId) {
        let request = format!("PATCH {}", items_path(collection));
        *self.fail_once.lock().unwrap() = Some(request);
    }

    /// The next reorder of `collection` is made, and gets no answer.
    fn lose_reorder(&self, collection: CollectionId) {
        let request = format!("PATCH {}", items_path(collection));
        *self.lose_once.lock().unwrap() = Some(request);
    }

    /// How many pages of the collection's items were asked for.
    fn pages_read(&self, collection: CollectionId) -> usize {
        let read = format!("GET {}?", items_path(collection));
        let urls = self.urls.lock().unwrap();
        urls.iter().filter(|url| url.starts_with(&read)).count()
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

/// The items loaded, with their positions among the items.
fn loaded(grid: &GridModel) -> Vec<(usize, ItemId)> {
    let state = grid.state();
    let folders = state.children_count.unwrap_or(0);
    let tiles = grid.tiles(folders, state.item_count.unwrap_or(0));
    let items = tiles
        .iter()
        .enumerate()
        .filter_map(|(at, tile)| match tile {
            Tile::Item { item } => Some((at, item.id.parse().ok()?)),
            _ => None,
        });
    items.collect()
}

fn shown(grid: &GridModel) -> Vec<ItemId> {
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

async fn grid_in(desktop: &Desktop, collection: CollectionId) -> Arc<GridModel> {
    grid_of(desktop, Place::Collection { id: collection.0 }).await
}

/// Selects the `items`, one by one.
fn pick(grid: &GridModel, items: &[u64]) -> Arc<Selected> {
    grid.end_selecting();
    let folders = grid.state().children_count.unwrap_or(0);
    let shown = shown(grid);
    for n in items {
        let at = shown.iter().position(|item| *item == id(*n));
        grid.toggle(folders + at.expect("it is shown") as u64);
    }
    grid.selected().expect("a selection")
}

/// The items selected by their positions, as an app draws them.
fn drawn(grid: &GridModel) -> Vec<ItemId> {
    let folders = grid.state().children_count.unwrap_or(0);
    let runs: Vec<Run> = grid.selected_in(0, u64::from(u32::MAX));
    let at = |at: usize| {
        let at = folders + at as u64;
        runs.iter()
            .any(|run| (run.first..run.first + run.count).contains(&at))
    };
    let loaded = loaded(grid).into_iter();
    loaded
        .filter(|(n, _)| at(*n))
        .map(|(_, item)| item)
        .collect()
}

async fn make(owner: &ApiClient, new: NewCollection) -> CollectionId {
    owner.make_collection(new).await.unwrap().id
}

fn named(name: &str) -> NewCollection {
    NewCollection {
        name: name.into(),
        parent: None,
        smart: None,
    }
}

async fn collection(
    owner: &ApiClient,
    name: &str,
    items: impl IntoIterator<Item = u64>,
) -> CollectionId {
    let made = make(owner, named(name)).await;
    let add = CollectionItemsChange {
        add: items.into_iter().map(id).collect(),
        ..Default::default()
    };
    owner.change_collection_items(made, add).await.unwrap();
    made
}

/// The items of `collection` and their positions, in its order.
async fn members(harness: &Harness, collection: CollectionId) -> Vec<(ItemId, i64)> {
    (harness.state.database)
        .write(move |tx| {
            tx.prepare(
                "SELECT item_id, position FROM collection_items WHERE collection_id = ?1
                 ORDER BY position, item_id",
            )?
            .query_map([collection.0], |row| {
                let bytes: [u8; 16] = row.get(0)?;
                Ok((ItemId::from_bytes(bytes), row.get::<_, i64>(1)?))
            })?
            .collect::<Result<Vec<_>, _>>()
        })
        .await
        .expect("the members are read")
}

async fn ids_of(harness: &Harness, collection: CollectionId) -> Vec<ItemId> {
    let members = members(harness, collection).await;
    members.into_iter().map(|(item, _)| item).collect()
}

/// Leaves no room between the items of `collection`.
async fn close_gaps(harness: &Harness, collection: CollectionId) {
    (harness.state.database)
        .write(move |tx| {
            tx.execute(
                "UPDATE collection_items SET position = (SELECT count(*) FROM collection_items AS c
                 WHERE c.collection_id = ?1 AND c.position < collection_items.position)
                 WHERE collection_id = ?1",
                [collection.0],
            )
        })
        .await
        .expect("the positions are written");
}

type Waiting<T> = std::pin::Pin<Box<dyn Future<Output = T> + Send>>;

/// Polls the command once, which takes it, and gives what waits for its answer.
async fn taken<T: Send + 'static>(command: impl Future<Output = T> + Send + 'static) -> Waiting<T> {
    let mut command = Box::pin(command);
    let first = std::future::poll_fn(|cx| std::task::Poll::Ready(command.as_mut().poll(cx)));
    assert!(first.await.is_pending(), "it is answered already");
    command
}

type Placed = Result<Arc<Filed>, FilingError>;

async fn placing(
    grid: &Arc<GridModel>,
    of: &Arc<Selected>,
    before: Option<u64>,
) -> Waiting<Placed> {
    let (grid, of) = (grid.clone(), of.clone());
    taken(async move { grid.place_items(of, before, None).await }).await
}

async fn stepping(
    grid: &Arc<GridModel>,
    position: u64,
    step: Step,
) -> Waiting<Result<(), FilingError>> {
    let grid = grid.clone();
    taken(async move { grid.step_items(position, step).await }).await
}

fn ids(items: impl IntoIterator<Item = u64>) -> Vec<ItemId> {
    items.into_iter().map(id).collect()
}

/// The items 1 to `count`, with `moved` side by side before `before`, or at the end.
fn with_moved(count: u64, moved: &[u64], before: Option<u64>) -> Vec<ItemId> {
    let mut order: Vec<u64> = (1..=count).filter(|n| !moved.contains(n)).collect();
    let at = before.map(|before| order.iter().position(|n| *n == before).unwrap());
    let at = at.unwrap_or(order.len());
    order.splice(at..at, moved.iter().copied());
    ids(order)
}

/// Notes each order a grid shows whenever it says that something changed.
struct Orders {
    grid: Arc<GridModel>,
    seen: Mutex<Vec<Vec<(usize, ItemId)>>>,
}

impl GridListener for Orders {
    fn on_change(&self, _: GridState) -> Result<(), ListenerError> {
        self.seen.lock().unwrap().push(loaded(&self.grid));
        Ok(())
    }
}

#[tokio::test]
async fn a_selection_is_moved_at_the_call_and_undone_exactly() {
    const COUNT: u64 = 250;
    let harness = filled(COUNT).await;
    let owner = harness.owner();
    let hands = collection(&owner, "Hands", 1..=COUNT).await;
    let desktop = desktop(&harness).await;
    let shell = desktop.core.shell();
    let grid = grid_in(&desktop, hands).await;
    let other = grid_in(&desktop, hands).await;
    let before = members(&harness, hands).await;
    let start = ids(1..=COUNT);
    let held = desktop.hold_reorders(hands);

    // To the middle, backwards and forwards at once; to the end; before one of them, which
    // is before the next that is not; and picked in another grid of the collection.
    type Move<'a> = (&'a Arc<GridModel>, &'a [u64], Option<u64>, Option<u64>);
    let moves: [Move; 5] = [
        (&grid, &[3, 120, 240], Some(100), Some(101)),
        (&grid, &[3, 120], None, None),
        (&grid, &[7, 8, 60], Some(6), Some(9)),
        (&grid, &[1, 250], Some(0), Some(2)),
        (&other, &[10, 20], Some(1), Some(2)),
    ];
    for (n, (from, picked, at, before_item)) in moves.into_iter().enumerate() {
        // Picked in another order than they have.
        let picked_last_first: Vec<u64> = picked.iter().rev().copied().collect();
        let of = pick(from, &picked_last_first);
        let expected = with_moved(COUNT, picked, before_item);
        let placed = placing(&grid, &of, at).await;
        held.reached(n + 1).await;
        assert_eq!(shown(&grid), expected, "move {n}, at the call");
        assert_eq!(grid.state().item_count, Some(COUNT));
        assert_eq!(ids_of(&harness, hands).await, start, "it is held");
        held.release();
        let filed = placed.await.expect("it is made");
        assert_eq!(ids_of(&harness, hands).await, expected, "move {n}");
        assert_eq!(filed.count(), picked.len() as u64);
        assert_eq!(shown(&grid), expected, "move {n}, after the answer");
        assert_eq!(drawn(from).len(), picked.len(), "still selected");

        assert!(filed.can_undo());
        assert!(shell.undo_filing(filed).await.is_ok());
        assert_eq!(members(&harness, hands).await, before, "undone {n}");
        until("the grids follow the undo", || {
            [&grid, &other].iter().all(|grid| shown(grid) == start)
        })
        .await;
    }
    harness.stop().await;
}

#[tokio::test]
async fn a_renumbering_is_undone_and_not_counted() {
    let harness = filled(12).await;
    let owner = harness.owner();
    let hands = collection(&owner, "Hands", 1..=8).await;
    let from = collection(&owner, "From", [9, 10, 2, 11]).await;
    close_gaps(&harness, hands).await;
    let desktop = desktop(&harness).await;
    let shell = desktop.core.shell();
    let grid = grid_in(&desktop, hands).await;
    let before = (
        members(&harness, hands).await,
        members(&harness, from).await,
    );

    let of = pick(&grid, &[6, 8]);
    let filed = grid.place_items(of, Some(3), None).await.unwrap();
    assert_eq!(ids_of(&harness, hands).await, ids([1, 2, 3, 6, 8, 4, 5, 7]));
    let now = members(&harness, hands).await;
    let renumbered = (before.0.iter()).filter(|was| !now.contains(was)).count();
    assert!(renumbered > 2, "others made room: {now:?}");
    assert_eq!(filed.count(), 2);
    shell.undo_filing(filed).await.unwrap();
    assert_eq!(members(&harness, hands).await, before.0);
    until("the grid follows", || shown(&grid) == ids(1..=8)).await;

    // Filed from elsewhere, where there is no room either.
    let from_grid = grid_in(&desktop, from).await;
    let of = pick(&from_grid, &[2, 10, 11]);
    let filed = grid.place_items(of, Some(3), Some(from.0)).await.unwrap();
    assert_eq!(
        ids_of(&harness, hands).await,
        ids([1, 2, 3, 10, 11, 4, 5, 6, 7, 8])
    );
    assert_eq!(ids_of(&harness, from).await, ids([9]));
    assert_eq!(filed.count(), 3, "two added, and one taken out alone");
    shell.undo_filing(filed).await.unwrap();
    let after = (
        members(&harness, hands).await,
        members(&harness, from).await,
    );
    assert_eq!(after, before);
    harness.stop().await;
}

#[tokio::test]
async fn a_selection_made_elsewhere_is_filed_in_its_grids_order_in_one_request() {
    let harness = filled(12).await;
    let owner = harness.owner();
    let hands = collection(&owner, "Hands", [1, 2, 3, 4]).await;
    let from = collection(&owner, "From", [12, 7, 3, 9]).await;
    let desktop = desktop(&harness).await;
    let shell = desktop.core.shell();
    let grid = grid_in(&desktop, hands).await;
    let before = (
        members(&harness, hands).await,
        members(&harness, from).await,
    );

    // By title, which is another order than any of the IDs.
    let all = grid_of(&desktop, Place::All).await;
    let by_title = GridOrder::Field {
        key: "title".into(),
        descending: true,
    };
    all.set_order(by_title).unwrap();
    let mut titled: Vec<u64> = (1..=12).collect();
    titled.sort_by_key(|n| std::cmp::Reverse((n * 7919) % 100_003));
    until("the order by title is shown", || {
        shown(&all) == ids(titled.clone())
    })
    .await;
    let of = pick(&all, &[5, 6, 7, 3]);
    let sent = desktop.changes_sent();
    let filed = grid.place_items(of, Some(1), None).await.unwrap();
    assert_eq!(desktop.changes_sent(), sent + 1);
    let added = titled.iter().copied().filter(|n| [5, 6, 7].contains(n));
    let expected: Vec<u64> = [1].into_iter().chain(added).chain([2, 3, 4]).collect();
    assert_eq!(ids_of(&harness, hands).await, ids(expected.clone()));
    assert_eq!(filed.count(), 3, "the one here stays where it is");
    until("the grid has them", || {
        shown(&grid) == ids(expected.clone())
    })
    .await;
    shell.undo_filing(filed).await.unwrap();
    assert_eq!(members(&harness, hands).await, before.0);
    until("the grid follows", || shown(&grid) == ids(1..=4)).await;

    // Out of the other collection too, at the end.
    let from_grid = grid_in(&desktop, from).await;
    let of = pick(&from_grid, &[9, 3, 12]);
    let sent = desktop.changes_sent();
    let filed = grid.place_items(of, None, Some(from.0)).await.unwrap();
    assert_eq!(desktop.changes_sent(), sent + 1);
    assert_eq!(ids_of(&harness, hands).await, ids([1, 2, 3, 4, 12, 9]));
    assert_eq!(ids_of(&harness, from).await, ids([7]));
    assert_eq!(filed.count(), 3);
    shell.undo_filing(filed).await.unwrap();
    let after = (
        members(&harness, hands).await,
        members(&harness, from).await,
    );
    assert_eq!(after, before);
    harness.stop().await;
}

#[tokio::test]
async fn a_step_moves_the_selected_or_the_one_at_the_position() {
    let harness = filled(8).await;
    let owner = harness.owner();
    let hands = collection(&owner, "Hands", 1..=8).await;
    let desktop = desktop(&harness).await;
    let grid = grid_in(&desktop, hands).await;
    let held = desktop.hold_reorders(hands);
    let steps: [(&[u64], Step, [u64; 8]); 8] = [
        (&[], Step::Later, [1, 2, 4, 3, 5, 6, 7, 8]),
        (&[], Step::Earlier, [1, 4, 2, 3, 5, 6, 7, 8]),
        (&[], Step::ToEnd, [1, 4, 3, 5, 6, 7, 8, 2]),
        (&[], Step::ToStart, [3, 1, 4, 5, 6, 7, 8, 2]),
        (&[4, 7], Step::Earlier, [3, 4, 7, 1, 5, 6, 8, 2]),
        (&[4, 6], Step::Later, [3, 7, 1, 5, 8, 4, 6, 2]),
        (&[4, 5], Step::ToStart, [5, 4, 3, 7, 1, 8, 6, 2]),
        (&[3, 8], Step::ToEnd, [5, 4, 7, 1, 6, 2, 3, 8]),
    ];
    for (n, (picked, step, expected)) in steps.into_iter().enumerate() {
        grid.end_selecting();
        if !picked.is_empty() {
            pick(&grid, picked);
        }
        // With a selection the position says nothing.
        let stepped = stepping(&grid, 2, step).await;
        held.reached(n + 1).await;
        assert_eq!(shown(&grid), ids(expected), "step {n}, at the call");
        held.release();
        assert_eq!(stepped.await, Ok(()));
        assert_eq!(ids_of(&harness, hands).await, ids(expected), "step {n}");
        assert_eq!(shown(&grid), ids(expected), "step {n}, after the answer");
    }
    harness.stop().await;
}

#[tokio::test]
async fn steps_given_while_one_is_out_show_no_older_order_and_reload_once() {
    // With no notice, only the answers tell of the changes.
    for notices in [false, true] {
        let harness = filled(20).await;
        let hands = collection(&harness.owner(), "Hands", 1..=20).await;
        let desktop = desktop(&harness).await;
        let _opens = (!notices).then(|| desktop.gate.hold_opens());
        let grid = grid_in(&desktop, hands).await;
        let start = shown(&grid);
        let held = desktop.gate.hold(
            HttpMethod::Patch,
            &items_path(hands),
            if notices { At::Answer } else { At::Send },
        );
        pick(&grid, &[5, 9]);
        let read = desktop.pages_read(hands);
        let steps = [Step::Later, Step::Earlier, Step::Earlier, Step::ToEnd];
        let steps = [&steps[..], &[Step::Earlier, Step::Earlier]].concat();
        let mut out = Vec::new();
        for step in &steps {
            out.push(stepping(&grid, 0, *step).await);
        }
        let expected = shown(&grid);
        assert_ne!(expected, start);
        let orders = Arc::new(Orders {
            grid: grid.clone(),
            seen: Mutex::default(),
        });
        let watched = grid.watch(orders.clone());
        for (n, stepped) in out.into_iter().enumerate() {
            held.reached(n + 1).await;
            assert_eq!(shown(&grid), expected, "before answer {n}");
            assert_eq!(desktop.pages_read(hands), read, "nothing is read meanwhile");
            held.release();
            assert_eq!(stepped.await, Ok(()));
        }
        held.open();
        assert_eq!(ids_of(&harness, hands).await, expected);
        until("the grid is read again", || {
            desktop.pages_read(hands) > read
        })
        .await;
        desktop.settled().await;
        if !notices {
            assert_eq!(desktop.pages_read(hands), read + 1, "once");
        }
        grid.unwatch(watched);
        for seen in orders.seen.lock().unwrap().iter() {
            let seen: Vec<ItemId> = seen.iter().map(|(_, item)| *item).collect();
            assert_eq!(seen, expected, "an older order was shown");
        }
        assert_eq!(shown(&grid), expected);
        harness.stop().await;
    }
}

#[tokio::test]
async fn a_step_with_nowhere_to_go_changes_and_reloads_nothing() {
    let harness = filled(6).await;
    let owner = harness.owner();
    let hands = collection(&owner, "Hands", 1..=6).await;
    let desktop = desktop(&harness).await;
    let _opens = desktop.gate.hold_opens();
    let grid = grid_in(&desktop, hands).await;
    let before = members(&harness, hands).await;
    let (read, state) = (desktop.pages_read(hands), grid.state());
    for (position, step) in [
        (0, Step::Earlier),
        (0, Step::ToStart),
        (5, Step::Later),
        (5, Step::ToEnd),
    ] {
        assert_eq!(grid.step_items(position, step).await, Ok(()), "{step:?}");
    }
    // Though they are apart.
    pick(&grid, &[1, 6]);
    for step in [Step::Earlier, Step::Later] {
        assert_eq!(grid.step_items(0, step).await, Ok(()), "{step:?}");
    }
    grid.end_selecting();
    // Nor does a place they have already.
    let of_one = pick(&grid, &[3]);
    let filed = grid.place_items(of_one, Some(3), None).await.unwrap();
    assert_eq!((filed.count(), filed.can_undo()), (0, true));
    assert_eq!(desktop.core.shell().undo_filing(filed).await, Ok(0));
    grid.end_selecting();
    desktop.settled().await;
    assert_eq!(members(&harness, hands).await, before);
    assert_eq!(desktop.pages_read(hands), read);
    assert_eq!(grid.state(), state);
    harness.stop().await;
}

#[tokio::test]
async fn a_refusal_reloads_the_grid() {
    let harness = filled(6).await;
    let owner = harness.owner();
    let hands = collection(&owner, "Hands", 1..=6).await;
    let desktop = desktop(&harness).await;
    let _opens = desktop.gate.hold_opens();
    let grid = grid_in(&desktop, hands).await;
    // The item to go before is taken out elsewhere, which the grid is not told.
    let remove = CollectionItemsChange {
        remove: vec![id(5)],
        ..Default::default()
    };
    owner.change_collection_items(hands, remove).await.unwrap();
    let of = pick(&grid, &[1]);
    let held = desktop.hold_reorders(hands);
    let placed = placing(&grid, &of, Some(4)).await;
    assert_eq!(shown(&grid), ids([2, 3, 4, 1, 5, 6]));
    held.open();
    let refused = placed.await.err();
    assert!(
        matches!(refused, Some(FilingError::Refused { .. })),
        "{refused:?}"
    );
    until("the grid is as the library has it", || {
        shown(&grid) == ids([1, 2, 3, 4, 6])
    })
    .await;
    assert_eq!(drawn(&grid), ids([1]));
    harness.stop().await;
}

#[tokio::test]
async fn with_no_answer_the_tiles_go_back_or_the_grid_follows_its_notice() {
    let harness = filled(6).await;
    let owner = harness.owner();
    let hands = collection(&owner, "Hands", 1..=6).await;
    let desktop = desktop(&harness).await;
    // A read of the same path is not the one that fails.
    desktop.fail_reorder(hands);
    let grid = grid_in(&desktop, hands).await;
    let tiles = grid.tiles(0, 6);
    let read = desktop.pages_read(hands);
    let of = pick(&grid, &[1]);
    let lost = grid.place_items(of.clone(), Some(4), None).await.err();
    assert!(
        matches!(lost, Some(FilingError::NoAnswer { .. })),
        "{lost:?}"
    );
    let state = grid.state();
    assert!(state.may_have_changed);
    assert_eq!(state.status, GridStatus::Ready);
    assert_eq!(grid.tiles(0, 6), tiles);
    assert_eq!(drawn(&grid), ids([1]));
    desktop.settled().await;
    assert_eq!(desktop.pages_read(hands), read, "nothing is read");

    // A filing at a place says so too.
    let from = grid_of(&desktop, Place::All).await;
    grid.reload();
    until("the grid is read", || !grid.state().refreshing).await;
    *desktop.fail_once.lock().unwrap() = Some("PATCH /api/items".into());
    let lost = grid.place_items(pick(&from, &[1]), Some(4), None).await;
    assert!(matches!(lost.err(), Some(FilingError::NoAnswer { .. })));
    assert!(grid.state().may_have_changed);

    // Made all the same: the notice says so, before the loss is known or after.
    let answers = (desktop.gate).hold(HttpMethod::Patch, &items_path(hands), At::Answer);
    desktop.lose_reorder(hands);
    let mut notices = harness.notices();
    let placed = placing(&grid, &of, Some(4)).await;
    assert_eq!(support::next_change(&mut notices).await, [id(1)]);
    answers.open();
    let lost = placed.await.err();
    assert!(
        matches!(lost, Some(FilingError::NoAnswer { .. })),
        "{lost:?}"
    );
    let made = ids([2, 3, 4, 1, 5, 6]);
    assert_eq!(ids_of(&harness, hands).await, made);
    until("the grid reloads", || {
        shown(&grid) == made && !grid.state().may_have_changed
    })
    .await;
    harness.stop().await;
}

#[tokio::test]
async fn where_no_order_can_be_changed_it_is_refused_and_nothing_is_sent_or_moved() {
    let harness = filled(6).await;
    let owner = harness.owner();
    let hands = collection(&owner, "Hands", 1..=6).await;
    let other = collection(&owner, "Other", [1, 2]).await;
    let inside = NewCollection {
        parent: Some(hands),
        ..named("Inside")
    };
    make(&owner, inside).await;
    let red = NewCollection {
        smart: Some(SmartQuery {
            query: "title:red".into(),
            sort: Some("added:asc".into()),
        }),
        ..named("Red")
    };
    let red = make(&owner, red).await;
    let desktop = desktop(&harness).await;
    let grid = grid_in(&desktop, hands).await;
    assert_eq!(grid.state().children_count, Some(1));
    let elsewhere = grid_in(&desktop, other).await;
    let sent = desktop.changes_sent();

    let is_refused = |placed: Placed, stepped, what: &str| {
        for error in [placed.err(), Result::err(stepped)] {
            assert!(
                matches!(error, Some(FilingError::Refused { .. })),
                "{what}: {error:?}"
            );
        }
    };
    async fn both(
        grid: &GridModel,
        of: &Arc<Selected>,
        at: u64,
    ) -> (Placed, Result<(), FilingError>) {
        let placed = grid.place_items(of.clone(), Some(at), None).await;
        (placed, grid.step_items(at, Step::Later).await)
    }
    for (place, what) in [
        (Place::All, "another place"),
        (Place::Collection { id: red.0 }, "a smart collection"),
    ] {
        let grid = grid_of(&desktop, place).await;
        let tiles = grid.tiles(0, 6);
        let of = pick(&grid, &[3]);
        let (placed, stepped) = both(&grid, &of, 1).await;
        is_refused(placed, stepped, what);
        assert_eq!(grid.tiles(0, 6), tiles, "{what}");
    }

    // A folder, a position past the end, and what this grid's own cannot name.
    let tiles = grid.tiles(0, 7);
    let of = pick(&grid, &[3]);
    grid.end_selecting();
    for (at, what) in [(0, "a folder"), (7, "past the end")] {
        let (placed, stepped) = both(&grid, &of, at).await;
        is_refused(placed, stepped, what);
    }
    let of_other = pick(&elsewhere, &[1]);
    for (of, out_of) in [(&of, hands), (&of_other, hands), (&of, other)] {
        let placed = grid.place_items(of.clone(), Some(2), Some(out_of.0)).await;
        is_refused(
            placed,
            Err(FilingError::Refused { detail: "".into() }),
            "out of",
        );
    }
    // Everything, of this grid and of another.
    elsewhere.select_all();
    let placed = grid.place_items(elsewhere.selected().unwrap(), None, None);
    let placed = placed.await;
    grid.select_all();
    let stepped = grid.step_items(1, Step::Later).await;
    is_refused(placed, stepped, "everything");
    let placed = grid.place_items(grid.selected().unwrap(), None, None).await;
    assert!(matches!(placed.err(), Some(FilingError::Refused { .. })));
    grid.end_selecting();
    assert_eq!(grid.tiles(0, 7), tiles);

    let search = GridSearch {
        text: "title:red".into(),
        everywhere: false,
    };
    grid.set_search(Some(search)).unwrap();
    let (placed, stepped) = both(&grid, &of, 2).await;
    is_refused(placed, stepped, "a search");
    grid.set_search(None).unwrap();
    let by_title = GridOrder::Field {
        key: "title".into(),
        descending: false,
    };
    grid.set_order(by_title.clone()).unwrap();
    until("the order by title is shown", || {
        let state = grid.state();
        state.order == Some(by_title.clone()) && loaded(&grid).len() == 6
    })
    .await;
    let (placed, stepped) = both(&grid, &of, 2).await;
    is_refused(placed, stepped, "another order");

    desktop.settled().await;
    assert_eq!(desktop.changes_sent(), sent);
    assert_eq!(ids_of(&harness, hands).await, ids(1..=6));
    harness.stop().await;
}

#[tokio::test]
async fn too_many_are_not_moved_and_a_tile_not_loaded_is_refused() {
    const COUNT: u64 = SELECTION_IDS as u64 + 2;
    let harness = filled(COUNT).await;
    let owner = harness.owner();
    let hands = collection(&owner, "Hands", []).await;
    (harness.state.database)
        .write(move |tx| {
            tx.execute(
                "INSERT INTO collection_items (collection_id, item_id, position, added_at, added_by)
                 SELECT ?1, id, added_at * 1024, added_at, (SELECT min(id) FROM users) FROM items",
                [hands.0],
            )
        })
        .await
        .expect("the collection is filled");
    let desktop = desktop(&harness).await;
    let _opens = desktop.gate.hold_opens();
    let place = Place::Collection { id: hands.0 };
    let grid = desktop.core.grid(place, 0, TextUnits::Utf8).unwrap();
    grid.show(0, 20);
    until("the first tiles are loaded", || loaded(&grid).len() >= 100).await;
    until("the grid is Ready", || {
        grid.state().status == GridStatus::Ready
    })
    .await;
    let refused = grid.step_items(50_000, Step::Later).await;
    assert!(matches!(refused, Err(FilingError::Refused { .. })));

    let held = (desktop.gate).hold(HttpMethod::Get, &items_path(hands), At::Send);
    grid.select(0, COUNT - 2, true);
    let of = grid.selected().unwrap();
    let sent = desktop.changes_sent();
    let many = grid.place_items(of, None, None).await;
    assert_eq!(many.err(), Some(FilingError::TooMany));
    let many = grid.step_items(0, Step::ToEnd).await;
    assert_eq!(many, Err(FilingError::TooMany));
    desktop.settled().await;
    assert_eq!(desktop.changes_sent(), sent);
    held.open();
    harness.stop().await;
}

#[tokio::test]
async fn pages_asked_for_before_a_reorder_do_not_overwrite_it_and_the_selection_stays() {
    const COUNT: u64 = 1000;
    let harness = filled(COUNT).await;
    let owner = harness.owner();
    let hands = collection(&owner, "Hands", 1..=COUNT).await;
    let desktop = desktop(&harness).await;
    let place = Place::Collection { id: hands.0 };
    let grid = desktop.core.grid(place, 0, TextUnits::Utf8).unwrap();
    grid.show(0, 20);
    until("the first pages are loaded", || loaded(&grid).len() == 200).await;
    until("the grid is Ready", || {
        grid.state().status == GridStatus::Ready
    })
    .await;
    // Their answers have come back, of the order before.
    let answers = (desktop.gate).hold(HttpMethod::Get, &items_path(hands), At::Answer);
    grid.show(520, 20);
    answers.reached(2).await;

    let reorders = desktop.hold_reorders(hands);
    grid.select(2, 2, true);
    grid.select(5, 6, true);
    let of = grid.selected().unwrap();
    let selection = || {
        let selection = grid.state().selection.unwrap();
        (selection.count, selection.reading, selection.range_lost)
    };
    let placed = placing(&grid, &of, Some(150)).await;
    let expected = with_moved(COUNT, &[3, 6, 7], Some(151));
    let orders = Arc::new(Orders {
        grid: grid.clone(),
        seen: Mutex::default(),
    });
    let watched = grid.watch(orders.clone());
    assert_eq!(loaded(&grid).len(), 200);
    assert_eq!(drawn(&grid), ids([3, 6, 7]));
    assert_eq!(selection(), (3, false, false));
    let read = desktop.pages_read(hands);
    answers.open();
    answers.passed(2).await;
    desktop.settled().await;
    assert_eq!(desktop.pages_read(hands), read, "nothing is read meanwhile");
    reorders.reached(1).await;
    reorders.open();
    assert_eq!(placed.await.unwrap().count(), 3);

    until("the pages on screen are read", || {
        let tiles = grid.tiles(520, 20);
        tiles.len() == 20 && !tiles.contains(&Tile::Waiting)
    })
    .await;
    grid.show(140, 20);
    until("those of the selected too", || {
        !grid.tiles(140, 20).contains(&Tile::Waiting)
    })
    .await;
    assert_eq!(drawn(&grid), ids([3, 6, 7]));
    let runs = grid.selected_in(0, COUNT);
    assert_eq!(
        runs,
        [Run {
            first: 147,
            count: 3
        }]
    );
    assert_eq!(selection(), (3, false, false));
    grid.unwatch(watched);
    for seen in orders.seen.lock().unwrap().iter() {
        for (at, item) in seen {
            assert_eq!(*item, expected[*at], "position {at}");
        }
    }
    harness.stop().await;
}

fn by_title() -> GridOrder {
    GridOrder::Field {
        key: "title".into(),
        descending: false,
    }
}

/// The items 1 to `count` by their titles.
fn titled(count: u64) -> Vec<ItemId> {
    let mut titled: Vec<u64> = (1..=count).collect();
    titled.sort_by_key(|n| (n * 7919) % 100_003);
    ids(titled)
}

fn is_no_answer(placed: Placed) {
    let error = placed.err();
    assert!(
        matches!(error, Some(FilingError::NoAnswer { .. })),
        "{error:?}"
    );
}

#[tokio::test]
async fn a_notice_that_comes_after_the_loss_is_known_reloads_the_grid() {
    let harness = filled(6).await;
    let hands = collection(&harness.owner(), "Hands", 1..=6).await;
    let desktop = desktop(&harness).await;
    let grid = grid_in(&desktop, hands).await;
    let of = pick(&grid, &[1]);
    let events = RequestGate::new();
    *desktop.hold_events.lock().unwrap() = Some(events.clone());
    desktop.lose_reorder(hands);
    is_no_answer(grid.place_items(of, Some(4), None).await);
    let made = ids([2, 3, 4, 1, 5, 6]);
    assert_eq!(ids_of(&harness, hands).await, made);
    assert_eq!(shown(&grid), ids(1..=6), "put back");
    assert!(grid.state().may_have_changed);

    *desktop.hold_events.lock().unwrap() = None;
    events.open();
    until("the grid reloads", || {
        shown(&grid) == made && !grid.state().may_have_changed
    })
    .await;
    harness.stop().await;
}

#[tokio::test]
async fn a_reorder_never_sent_goes_back_and_the_grid_has_not_changed() {
    let harness = filled(600).await;
    let hands = collection(&harness.owner(), "Hands", 1..=600).await;
    let desktop = desktop(&harness).await;
    let _opens = desktop.gate.hold_opens();
    let place = Place::Collection { id: hands.0 };
    let grid = desktop.core.grid(place, 0, TextUnits::Utf8).unwrap();
    grid.show(0, 20);
    until("the first pages are loaded", || {
        grid.state().status == GridStatus::Ready && loaded(&grid).len() == 200
    })
    .await;
    let before = loaded(&grid);
    // A range of the selection cannot be read, when it is made nor when it is acted on.
    let fail = || {
        let request = format!("GET {}", items_path(hands));
        *desktop.fail_once.lock().unwrap() = Some(request);
    };
    fail();
    grid.select(5, 5, true);
    grid.select(300, 349, true);
    until("the range is not read", || {
        !grid.state().selection.unwrap().reading
    })
    .await;
    fail();
    let sent = desktop.changes_sent();
    let of = grid.selected().unwrap();
    is_no_answer(grid.place_items(of, Some(9), None).await);
    assert_eq!(desktop.changes_sent(), sent);
    assert_eq!(loaded(&grid), before);
    assert!(!grid.state().may_have_changed);
    harness.stop().await;
}

#[tokio::test]
async fn a_filing_with_no_answer_says_nothing_of_a_grid_in_another_order() {
    let harness = filled(6).await;
    let hands = collection(&harness.owner(), "Hands", 1..=4).await;
    let desktop = desktop(&harness).await;
    let _opens = desktop.gate.hold_opens();
    let grid = grid_in(&desktop, hands).await;
    let all = grid_of(&desktop, Place::All).await;
    let of = pick(&all, &[5]);
    let held = desktop.gate.hold(HttpMethod::Patch, "/api/items", At::Send);
    *desktop.lose_once.lock().unwrap() = Some("PATCH /api/items".into());
    let placed = placing(&grid, &of, Some(1)).await;
    held.reached(1).await;
    grid.set_order(by_title()).unwrap();
    until("the order by title is shown", || shown(&grid) == titled(4)).await;
    held.open();
    is_no_answer(placed.await);
    assert!(!grid.state().may_have_changed);
    harness.stop().await;
}

#[tokio::test]
async fn under_a_viewer_what_a_reorder_shows_or_takes_back_waits_for_it_to_close() {
    let harness = filled(6).await;
    let hands = collection(&harness.owner(), "Hands", 1..=6).await;
    let desktop = desktop(&harness).await;
    // Only the answers tell of the changes.
    let _opens = desktop.gate.hold_opens();
    let grid = grid_in(&desktop, hands).await;
    let held = desktop.hold_reorders(hands);

    // Opened and closed while it is out.
    let stepped = stepping(&grid, 0, Step::ToEnd).await;
    held.reached(1).await;
    let made = ids([2, 3, 4, 5, 6, 1]);
    let read = desktop.pages_read(hands);
    drop(grid.open(0));
    desktop.settled().await;
    assert_eq!(shown(&grid), made);
    assert_eq!(desktop.pages_read(hands), read);
    held.release();
    assert_eq!(stepped.await, Ok(()));
    until("the grid is read again", || {
        desktop.pages_read(hands) == read + 1 && !grid.state().refreshing
    })
    .await;
    assert_eq!(shown(&grid), made);

    // Answered while it is open. A new grid, so that no read is out.
    drop(grid);
    let grid = grid_in(&desktop, hands).await;
    let read = desktop.pages_read(hands);
    let stepped = stepping(&grid, 5, Step::ToStart).await;
    held.reached(2).await;
    let viewer = grid.open(0);
    held.release();
    assert_eq!(stepped.await, Ok(()));
    desktop.settled().await;
    assert_eq!(shown(&grid), ids(1..=6));
    assert_eq!(desktop.pages_read(hands), read, "not under it");
    drop(viewer);
    until("the grid is read again", || {
        desktop.pages_read(hands) == read + 1
    })
    .await;

    // One answered and one lost while it is open.
    drop(grid);
    let grid = grid_in(&desktop, hands).await;
    let stepped = stepping(&grid, 0, Step::ToEnd).await;
    held.reached(3).await;
    let viewer = grid.open(0);
    desktop.lose_reorder(hands);
    // This one is past the point where it is lost; the next is not.
    let lost = stepping(&grid, 0, Step::Later).await;
    held.release();
    assert_eq!(stepped.await, Ok(()));
    held.release();
    assert!(matches!(lost.await, Err(FilingError::NoAnswer { .. })));
    assert_eq!(shown(&grid), made, "nothing moves");
    drop(viewer);
    let last = ids_of(&harness, hands).await;
    until("the grid is as the library has it", || shown(&grid) == last).await;

    // Taken under it: shown once it closes.
    drop(grid);
    let grid = grid_in(&desktop, hands).await;
    let viewer = grid.open(0);
    let before = shown(&grid);
    let stepped = stepping(&grid, 0, Step::ToEnd).await;
    held.release();
    assert_eq!(stepped.await, Ok(()));
    assert_eq!(shown(&grid), before);
    drop(viewer);
    let last = ids_of(&harness, hands).await;
    assert_ne!(last, before);
    until("the grid catches up", || shown(&grid) == last).await;
    harness.stop().await;
}

#[tokio::test]
async fn a_reorder_lost_under_a_viewer_is_put_back_once_it_closes() {
    let harness = filled(6).await;
    let hands = collection(&harness.owner(), "Hands", 1..=6).await;
    let desktop = desktop(&harness).await;
    let _opens = desktop.gate.hold_opens();
    let grid = grid_in(&desktop, hands).await;
    let held = desktop.hold_reorders(hands);
    desktop.lose_reorder(hands);
    let stepped = stepping(&grid, 0, Step::ToEnd).await;
    held.reached(1).await;
    let viewer = grid.open(0);
    held.open();
    assert!(matches!(stepped.await, Err(FilingError::NoAnswer { .. })));
    assert_eq!(shown(&grid), ids([2, 3, 4, 5, 6, 1]), "nothing moves");
    assert!(grid.state().may_have_changed);
    drop(viewer);
    assert_eq!(shown(&grid), ids(1..=6));
    assert!(grid.state().may_have_changed);
    harness.stop().await;
}

#[tokio::test]
async fn a_reload_an_order_and_a_search_by_the_app_do_not_wait_for_a_reorder() {
    let harness = filled(6).await;
    let hands = collection(&harness.owner(), "Hands", 1..=6).await;
    let desktop = desktop(&harness).await;
    let _opens = desktop.gate.hold_opens();
    let grid = grid_in(&desktop, hands).await;
    let held = desktop.hold_reorders(hands);

    let stepped = stepping(&grid, 0, Step::ToEnd).await;
    held.reached(1).await;
    grid.reload();
    until("the library's order is read", || shown(&grid) == ids(1..=6)).await;
    held.release();
    assert_eq!(stepped.await, Ok(()));
    let made = ids([2, 3, 4, 5, 6, 1]);
    until("the grid is read again", || shown(&grid) == made).await;

    let stepped = stepping(&grid, 5, Step::ToStart).await;
    held.reached(2).await;
    grid.set_order(by_title()).unwrap();
    until("the order by title is shown", || shown(&grid) == titled(6)).await;
    held.release();
    assert_eq!(stepped.await, Ok(()));
    desktop.settled().await;
    assert_eq!(shown(&grid), titled(6));
    grid.set_order(GridOrder::Collection).unwrap();
    until("its own order is read", || shown(&grid) == ids(1..=6)).await;

    let stepped = stepping(&grid, 0, Step::ToEnd).await;
    held.reached(3).await;
    let search = GridSearch {
        text: "title:red".into(),
        everywhere: false,
    };
    grid.set_search(Some(search)).unwrap();
    // The newest added first.
    let found = ids((1..=6).rev());
    until("the results are shown", || shown(&grid) == found).await;
    held.release();
    assert_eq!(stepped.await, Ok(()));
    desktop.settled().await;
    assert_eq!(shown(&grid), found);
    grid.set_search(None).unwrap();
    until("the place is read again", || shown(&grid) == made).await;
    harness.stop().await;
}

#[tokio::test]
async fn a_reorder_does_not_read_the_selections_summary_again() {
    let harness = filled(6).await;
    let owner = harness.owner();
    let hands = collection(&owner, "Hands", 1..=6).await;
    let desktop = desktop(&harness).await;
    // A notice that names a selected item has it read again, whatever it is of.
    let _opens = desktop.gate.hold_opens();
    let grid = grid_in(&desktop, hands).await;
    let of = pick(&grid, &[1, 2]);
    grid.summarise_selection(true);
    let summary = || grid.state().selection.unwrap().summary;
    until("the summary is read", || {
        matches!(summary(), SelectionSummaryState::Ready { .. })
    })
    .await;
    let summaries = || {
        let urls = desktop.urls.lock().unwrap();
        let read = urls.iter().filter(|url| *url == "POST /api/items/summary");
        read.count()
    };
    assert_eq!(summaries(), 1);
    assert!(grid.place_items(of.clone(), None, None).await.is_ok());
    until("the grid is read again", || !grid.state().refreshing).await;
    desktop.settled().await;
    assert_eq!(summaries(), 1);

    // Nor where it is refused.
    let remove = CollectionItemsChange {
        remove: vec![id(5)],
        ..Default::default()
    };
    owner.change_collection_items(hands, remove).await.unwrap();
    let at = shown(&grid).iter().position(|item| *item == id(5));
    let refused = grid.place_items(of, Some(at.unwrap() as u64), None).await;
    assert!(matches!(refused.err(), Some(FilingError::Refused { .. })));
    desktop.settled().await;
    assert_eq!(summaries(), 1);
    harness.stop().await;
}
