//! A collection renamed, moved, reordered and deleted, against a real `hoard-server`.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use hoard_api::{CollectionId, CollectionItemsChange, NewCollection, SmartQuery};
use hoard_core::api::ApiClient;
use hoard_core::grid::{
    GridListener, GridModel, GridSearch, GridState, GridStatus, PathStep, Step, Tile,
};
use hoard_core::http::HttpMethod;
use hoard_core::http::testing::{At, GatedClient, HANG, RequestGate};
use hoard_core::libraries::HoardCore;
use hoard_core::listener::ListenerError;
use hoard_core::query::TextUnits;
use hoard_core::secrets::MemorySecretStore;
use hoard_core::shell::{
    CollectionError, Filing, Moved, NameProblem, Place, ShellCollectionKind, ShellModel,
};

mod support;
use support::scratch::Scratch;
use support::{Counting, Harness};

const COLLECTIONS: &str = "/api/collections";

struct Desktop {
    core: Arc<HoardCore>,
    urls: Arc<Mutex<Vec<String>>>,
    bodies: Arc<Mutex<Vec<String>>>,
    gate: Arc<GatedClient>,
    fail_once: Arc<Mutex<Option<String>>>,
    lose_once: Arc<Mutex<Option<String>>>,
    _dir: Scratch,
}

/// A core with `harness` as its bundled library.
async fn desktop(harness: &Harness) -> Desktop {
    let dir = Scratch::new();
    let tap = Counting::new(&harness.socket);
    let (urls, bodies, gate) = (tap.urls.clone(), tap.bodies.clone(), tap.gate.clone());
    let (fail_once, lose_once) = (tap.fail_once.clone(), tap.lose_once.clone());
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

    /// Holds the changes of `collection` alone before they are sent.
    fn hold_moves_of(&self, collection: CollectionId) -> Arc<RequestGate> {
        let path = format!("{COLLECTIONS}/{}", collection.0);
        self.gate.hold(HttpMethod::Patch, &path, At::Send)
    }

    /// How many ranges of collections were asked for.
    fn ranges_read(&self) -> usize {
        let read = format!("GET {COLLECTIONS}?");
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

async fn grid_in(desktop: &Desktop, collection: CollectionId) -> Arc<GridModel> {
    grid_of(desktop, Place::Collection { id: collection.0 }).await
}

type Waiting<T> = std::pin::Pin<Box<dyn Future<Output = T> + Send>>;

/// Polls the command once, which takes it, and gives what waits for its answer.
async fn taken<T: Send + 'static>(command: impl Future<Output = T> + Send + 'static) -> Waiting<T> {
    let mut command = Box::pin(command);
    let first = std::future::poll_fn(|cx| std::task::Poll::Ready(command.as_mut().poll(cx)));
    assert!(first.await.is_pending(), "it is answered already");
    command
}

type Placed = Result<Arc<Moved>, CollectionError>;

async fn placing(
    grid: &Arc<GridModel>,
    collections: &[CollectionId],
    before: Option<u64>,
) -> Waiting<Placed> {
    let (grid, collections) = (grid.clone(), raw(collections));
    taken(async move { grid.place_children(collections, before).await }).await
}

async fn stepping(
    grid: &Arc<GridModel>,
    position: u64,
    step: Step,
) -> Waiting<Result<(), CollectionError>> {
    let grid = grid.clone();
    taken(async move { grid.step_children(position, step).await }).await
}

fn raw(ids: &[CollectionId]) -> Vec<i64> {
    ids.iter().map(|id| id.0).collect()
}

async fn make(owner: &ApiClient, name: &str, parent: Option<CollectionId>) -> CollectionId {
    let new = NewCollection {
        name: name.into(),
        parent,
        smart: None,
    };
    owner.make_collection(new).await.unwrap().id
}

/// A collection of each of `names`, in `parent`.
async fn make_all<const N: usize>(
    owner: &ApiClient,
    names: [&str; N],
    parent: Option<CollectionId>,
) -> [CollectionId; N] {
    let mut made = [CollectionId(0); N];
    for (id, name) in made.iter_mut().zip(names) {
        *id = make(owner, name, parent).await;
    }
    made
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

/// Every collection with its parent and position, by ID.
async fn tree(harness: &Harness) -> Vec<(i64, Option<i64>, i64)> {
    (harness.state.database)
        .write(|tx| {
            tx.prepare("SELECT id, parent_id, position FROM collections ORDER BY id")?
                .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?
                .collect::<Result<Vec<_>, _>>()
        })
        .await
        .expect("the tree is read")
}

/// The collections in `parent`, in their order.
async fn children(harness: &Harness, parent: Option<CollectionId>) -> Vec<i64> {
    let mut all = tree(harness).await;
    all.retain(|(_, of, _)| *of == parent.map(|parent| parent.0));
    all.sort_by_key(|(id, _, position)| (*position, *id));
    all.into_iter().map(|(id, ..)| id).collect()
}

/// Leaves no room between the collections of `parent`.
async fn close_gaps(harness: &Harness, parent: CollectionId) {
    let order = children(harness, Some(parent)).await;
    (harness.state.database)
        .write(move |tx| {
            for (position, id) in order.into_iter().enumerate() {
                tx.execute(
                    "UPDATE collections SET position = ?2 WHERE id = ?1",
                    [id, position as i64],
                )?;
            }
            Ok::<_, hoard_server::accounts::Error>(())
        })
        .await
        .expect("the positions are written");
}

#[tokio::test]
async fn a_collection_is_read_with_its_path_and_what_is_inside_it() {
    let harness = Harness::local_only(0).await;
    let owner = harness.owner();
    let hands = make(&owner, "Hands", None).await;
    let inside = make(&owner, "Inside", Some(hands)).await;
    let deeper = make(&owner, "Deeper", Some(inside)).await;
    make(&owner, "Deepest", Some(deeper)).await;
    let red = make_smart(&owner, "Red").await;
    let desktop = desktop(&harness).await;
    let shell = desktop.shell();

    let read = shell.collection(inside.0).await.unwrap();
    assert_eq!(
        (read.id, read.name.as_str(), read.kind),
        (inside.0, "Inside", ShellCollectionKind::Regular)
    );
    let above = PathStep {
        id: hands.0,
        name: "Hands".into(),
    };
    assert_eq!(read.path, [above]);
    assert_eq!(read.collections_inside, 2);
    let read = shell.collection(red.0).await.unwrap();
    assert_eq!(
        (read.kind, read.path.len(), read.collections_inside),
        (ShellCollectionKind::Smart, 0, 0)
    );

    owner.delete_collection(inside).await.unwrap();
    for gone in [inside, deeper] {
        assert_eq!(shell.collection(gone.0).await, Err(CollectionError::Gone));
    }
    harness.stop().await;
}

#[tokio::test]
async fn a_rename_takes_a_good_name_and_says_why_it_refuses_another() {
    let harness = Harness::local_only(0).await;
    let owner = harness.owner();
    let [hands, feet] = make_all(&owner, ["Hands", "Feet"], None).await;
    let red = make_smart(&owner, "Red").await;
    let desktop = desktop(&harness).await;
    let shell = desktop.shell();

    for (id, name) in [(hands, " Fingers "), (red, "Crimson")] {
        shell.rename_collection(id.0, name.into()).await.unwrap();
        assert_eq!(owner.collection(id).await.unwrap().name, name.trim());
    }

    let sent = desktop.changes_sent();
    for (name, problem) in [
        ("  ", NameProblem::Empty),
        ("a/b", NameProblem::Slash),
        ("a\nb", NameProblem::ControlCharacter),
    ] {
        let renamed = shell.rename_collection(hands.0, name.into()).await;
        assert_eq!(renamed, Err(CollectionError::InvalidName { problem }));
    }
    assert_eq!(desktop.changes_sent(), sent, "nothing is sent");

    let long = shell.rename_collection(hands.0, "x".repeat(129)).await;
    let problem = NameProblem::TooLong;
    assert_eq!(long, Err(CollectionError::InvalidName { problem }));
    // Invisible, which the core's check lets through and the library refuses as empty.
    let unseen = shell.rename_collection(hands.0, "\u{200B}".into()).await;
    assert!(
        matches!(unseen, Err(CollectionError::Refused { .. })),
        "{unseen:?}"
    );
    let taken = shell.rename_collection(feet.0, " fingers".into()).await;
    let named = Some("fingers".into());
    assert_eq!(taken, Err(CollectionError::NameTaken { named }));
    assert_eq!(owner.collection(feet).await.unwrap().name, "Feet");

    owner.delete_collection(feet).await.unwrap();
    let gone = shell.rename_collection(feet.0, "Toes".into()).await;
    assert_eq!(gone, Err(CollectionError::Gone));
    harness.stop().await;
}

#[tokio::test]
async fn a_move_is_undone_exactly_after_a_renumbering_too() {
    let harness = Harness::local_only(0).await;
    let owner = harness.owner();
    let [hands, feet] = make_all(&owner, ["Hands", "Feet"], None).await;
    let [a, b, c] = make_all(&owner, ["a", "b", "c"], Some(hands)).await;
    let [d, e, f] = make_all(&owner, ["d", "e", "f"], Some(feet)).await;
    close_gaps(&harness, feet).await;
    let desktop = desktop(&harness).await;
    let shell = desktop.shell();
    let before = tree(&harness).await;

    // From different parents into one: at the end, before a sibling, and to the top level.
    type Move<'a> = (
        &'a [CollectionId],
        Option<CollectionId>,
        Option<CollectionId>,
        Vec<CollectionId>,
    );
    let moves: [Move; 4] = [
        (&[b, hands], Some(feet), None, vec![d, e, f, b, hands]),
        (&[c, a], Some(feet), Some(e), vec![d, c, a, e, f]),
        (&[e, a], None, None, vec![hands, feet, e, a]),
        (&[b, f], None, Some(feet), vec![hands, b, f, feet]),
    ];
    for (n, (moved, into, at, expected)) in moves.into_iter().enumerate() {
        let done = shell
            .move_collections(raw(moved), into.map(|id| id.0), at.map(|id| id.0))
            .await
            .unwrap();
        assert_eq!(children(&harness, into).await, raw(&expected), "move {n}");
        if n == 1 {
            let now = tree(&harness).await;
            let changed = before.iter().filter(|was| !now.contains(was)).count();
            assert!(changed > 2, "others made room: {now:?}");
        }
        shell.undo_move(done).await.unwrap();
        assert_eq!(tree(&harness).await, before, "undone {n}");
    }

    // One that changed nothing.
    let done = shell
        .move_collections(vec![c.0], Some(hands.0), None)
        .await
        .unwrap();
    let sent = desktop.changes_sent();
    shell.undo_move(done).await.unwrap();
    assert_eq!(desktop.changes_sent(), sent, "nothing is sent");
    assert_eq!(tree(&harness).await, before);
    harness.stop().await;
}

#[tokio::test]
async fn a_move_that_is_refused_says_why_and_moves_nothing() {
    let harness = Harness::local_only(0).await;
    let owner = harness.owner();
    let [hands, feet] = make_all(&owner, ["Hands", "Feet"], None).await;
    let [left, shoe] = make_all(&owner, ["Left", "Shoe"], Some(hands)).await;
    let [_, sock] = make_all(&owner, ["shoe", "Sock"], Some(feet)).await;
    let gone = make(&owner, "Gone", None).await;
    owner.delete_collection(gone).await.unwrap();
    let red = make_smart(&owner, "Red").await;
    let desktop = desktop(&harness).await;
    let shell = desktop.shell();
    let before = tree(&harness).await;

    let named = Some("Shoe".into());
    let cases = [
        (
            vec![left, shoe],
            Some(feet),
            None,
            CollectionError::NameTaken { named },
        ),
        (vec![sock, gone], Some(hands), None, CollectionError::Gone),
        (vec![sock], Some(gone), None, CollectionError::Gone),
    ];
    for (moved, into, at, expected) in cases {
        let done = shell.move_collections(raw(&moved), into.map(|id| id.0), at);
        assert_eq!(done.await.err(), Some(expected), "{moved:?} into {into:?}");
    }
    for (moved, into) in [(hands, hands), (hands, left), (sock, red)] {
        let done = shell.move_collections(vec![moved.0], Some(into.0), None);
        let error = done.await.err();
        assert!(
            matches!(error, Some(CollectionError::Refused { .. })),
            "{moved:?} into {into:?}: {error:?}"
        );
    }
    assert_eq!(tree(&harness).await, before);
    harness.stop().await;
}

#[tokio::test]
async fn a_name_taken_by_a_move_goes_unnamed_when_it_cannot_be_read() {
    let harness = Harness::local_only(0).await;
    let owner = harness.owner();
    let [hands, feet] = make_all(&owner, ["Hands", "Feet"], None).await;
    let shoe = make(&owner, "Shoe", Some(hands)).await;
    make(&owner, "shoe", Some(feet)).await;
    let desktop = desktop(&harness).await;
    let read = format!("GET {COLLECTIONS}/{}", shoe.0);
    *desktop.fail_once.lock().unwrap() = Some(read);

    let done = desktop
        .shell()
        .move_collections(vec![shoe.0], Some(feet.0), None)
        .await;
    assert_eq!(done.err(), Some(CollectionError::NameTaken { named: None }));
    assert!(desktop.fail_once.lock().unwrap().is_none(), "it was read");
    harness.stop().await;
}

#[tokio::test]
async fn a_move_is_undone_in_the_library_it_was_made_in() {
    let first = Harness::local_only(0).await;
    let second = Harness::start().await;
    let [hands, feet] = make_all(&first.owner(), ["Hands", "Feet"], None).await;
    // The same IDs, which an undo sent here would move.
    make_all(&second.owner(), ["Arms", "Legs"], None).await;
    let desktop = desktop(&first).await;
    let shell = desktop.shell();
    let before = tree(&first).await;
    let moved = shell
        .move_collections(vec![hands.0], Some(feet.0), None)
        .await
        .unwrap();

    let link = second.owner().device_code().await.unwrap().link;
    desktop.core.pair(link, "Phone".into()).await.unwrap();
    let other = tree(&second).await;
    shell.undo_move(moved).await.unwrap();
    assert_eq!(tree(&first).await, before);
    assert_eq!(tree(&second).await, other);
    first.stop().await;
    second.stop().await;
}

#[tokio::test]
async fn a_command_is_sent_though_its_future_is_dropped() {
    let harness = Harness::local_only(0).await;
    let hands = make(&harness.owner(), "Hands", None).await;
    let desktop = desktop(&harness).await;
    let shell = desktop.shell();
    let held = desktop.hold_moves_of(hands);
    let renaming = {
        let shell = shell.clone();
        taken(async move { shell.rename_collection(hands.0, "Feet".into()).await }).await
    };
    drop(renaming);
    held.reached(1).await;
    held.open();
    // A command given after it, which waits its turn.
    assert_eq!(shell.collection(hands.0).await.unwrap().name, "Feet");
    harness.stop().await;
}

#[tokio::test]
async fn a_deletion_takes_what_is_inside_and_leaves_the_items() {
    let harness = Harness::local_only(0).await;
    let owner = harness.owner();
    let [hands, feet, kept] = make_all(&owner, ["Hands", "Feet", "Kept"], None).await;
    let inside = make(&owner, "Inside", Some(hands)).await;
    let item = harness.add_item().await;
    let add = CollectionItemsChange {
        add: vec![item],
        ..Default::default()
    };
    owner.change_collection_items(inside, add).await.unwrap();
    let gone = make(&owner, "Gone", None).await;
    owner.delete_collection(gone).await.unwrap();
    let desktop = desktop(&harness).await;

    desktop
        .shell()
        .delete_collections(raw(&[hands, gone, inside, feet]))
        .await
        .unwrap();
    let left: Vec<i64> = tree(&harness).await.into_iter().map(|c| c.0).collect();
    assert_eq!(left, [kept.0]);
    assert!(owner.item(item).await.is_ok(), "the item stays");
    harness.stop().await;
}

/// The grids of `parent`, two of them.
async fn two_grids(desktop: &Desktop, parent: Option<CollectionId>) -> [Arc<GridModel>; 2] {
    let place = parent.map_or(Place::Collections, |id| Place::Collection { id: id.0 });
    [grid_of(desktop, place).await, grid_of(desktop, place).await]
}

#[tokio::test]
async fn children_are_placed_at_the_call_and_follow_the_library() {
    for top in [false, true] {
        let harness = Harness::local_only(0).await;
        let owner = harness.owner();
        // The top level has `home` among its children, and the other place none of these.
        let home = make(&owner, "Home", None).await;
        let parent = (!top).then_some(home);
        let [a, b, c, d] = make_all(&owner, ["a", "b", "c", "d"], parent).await;
        let other = make(&owner, "Other", None).await;
        let [x, y] = make_all(&owner, ["x", "y"], Some(other)).await;
        let rest: &[CollectionId] = if top { &[other] } else { &[] };
        let first: &[CollectionId] = if top { &[home] } else { &[] };
        let order = |middle: &[CollectionId], last: &[CollectionId]| {
            [first, middle, rest, last].map(raw).concat()
        };
        let desktop = desktop(&harness).await;
        let [grid, second] = two_grids(&desktop, parent).await;
        assert_eq!(shown(&grid), order(&[a, b, c, d], &[]), "top {top}");
        let held = desktop.hold_moves();
        let at = |id: CollectionId| {
            let at = shown(&grid).iter().position(|shown| *shown == id.0);
            at.expect("it is shown") as u64
        };

        // Before one, before one of those moved, to the end, and with one from elsewhere:
        // what is shown at the call, and what the library has once answered.
        type Move<'a> = (&'a [CollectionId], Option<CollectionId>, Vec<i64>, Vec<i64>);
        let moves: [Move; 4] = [
            (
                &[d, b],
                Some(a),
                order(&[b, d, a, c], &[]),
                order(&[b, d, a, c], &[]),
            ),
            (
                &[b, c],
                Some(b),
                order(&[b, c, d, a], &[]),
                order(&[b, c, d, a], &[]),
            ),
            (
                &[b],
                None,
                [first, &[c, d, a], rest, &[b]].map(raw).concat(),
                [first, &[c, d, a], rest, &[b]].map(raw).concat(),
            ),
            (
                &[x, a],
                Some(c),
                [first, &[a, c, d], rest, &[b]].map(raw).concat(),
                [first, &[x, a, c, d], rest, &[b]].map(raw).concat(),
            ),
        ];
        for (n, (moved, before, at_once, made)) in moves.into_iter().enumerate() {
            let before = before.map(at);
            let placed = placing(&grid, moved, before).await;
            held.reached(n + 1).await;
            assert_eq!(shown(&grid), at_once, "top {top}, move {n}, at the call");
            held.release();
            placed.await.expect("it is made");
            assert_eq!(
                children(&harness, parent).await,
                made,
                "top {top}, move {n}"
            );
            until("the grids follow", || {
                shown(&grid) == made && shown(&second) == made
            })
            .await;
        }

        // Only one from elsewhere, and an undo of it.
        let had = tree(&harness).await;
        let placed = placing(&grid, &[y], None).await;
        held.reached(5).await;
        held.release();
        let moved = placed.await.expect("it is made");
        let made = children(&harness, parent).await;
        assert_eq!(made.last(), Some(&y.0));
        until("the grids have it", || {
            shown(&grid) == made && shown(&second) == made
        })
        .await;
        held.open();
        desktop.shell().undo_move(moved).await.unwrap();
        assert_eq!(tree(&harness).await, had);
        harness.stop().await;
    }
}

#[tokio::test]
async fn a_step_moves_the_child_at_the_position() {
    let harness = Harness::local_only(0).await;
    let owner = harness.owner();
    let home = make(&owner, "Home", None).await;
    let [a, b, c, d] = make_all(&owner, ["a", "b", "c", "d"], Some(home)).await;
    let desktop = desktop(&harness).await;
    let grid = grid_in(&desktop, home).await;
    let held = desktop.hold_moves();
    let steps = [
        (0, Step::Later, [b, a, c, d]),
        (2, Step::Earlier, [b, c, a, d]),
        (0, Step::ToEnd, [c, a, d, b]),
        (2, Step::ToStart, [d, c, a, b]),
    ];
    for (n, (position, step, expected)) in steps.into_iter().enumerate() {
        let stepped = stepping(&grid, position, step).await;
        held.reached(n + 1).await;
        assert_eq!(shown(&grid), raw(&expected), "step {n}, at the call");
        held.release();
        assert_eq!(stepped.await, Ok(()));
        let made = children(&harness, Some(home)).await;
        assert_eq!(made, raw(&expected), "step {n}");
        assert_eq!(shown(&grid), made, "step {n}, after the answer");
    }
    // Nowhere to go.
    held.open();
    let tiles = grid.tiles(0, 4);
    for (position, step) in [(0, Step::Earlier), (3, Step::ToEnd)] {
        assert_eq!(grid.step_children(position, step).await, Ok(()), "{step:?}");
    }
    assert_eq!(grid.tiles(0, 4), tiles);
    harness.stop().await;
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
    let all = children(harness, Some(home)).await;
    (home, all)
}

/// Notes each order a grid shows whenever it says that something changed.
struct Orders {
    grid: Arc<GridModel>,
    seen: Mutex<Vec<Vec<(usize, i64)>>>,
}

impl GridListener for Orders {
    fn on_change(&self, _: GridState) -> Result<(), ListenerError> {
        self.seen.lock().unwrap().push(loaded(&self.grid));
        Ok(())
    }
}

#[tokio::test]
async fn pages_of_children_asked_for_before_a_reorder_do_not_overwrite_it() {
    let harness = Harness::local_only(0).await;
    let (home, mut expected) = crowded(&harness, 1000).await;
    let desktop = desktop(&harness).await;
    let place = Place::Collection { id: home.0 };
    let grid = desktop.core.grid(place, 0, TextUnits::Utf8).unwrap();
    grid.show(0, 20);
    until("the first pages are loaded", || loaded(&grid).len() == 200).await;
    until("the grid is Ready", || {
        grid.state().status == GridStatus::Ready
    })
    .await;
    // Their answers have come back, of the order before.
    let answers = desktop.gate.hold(HttpMethod::Get, COLLECTIONS, At::Answer);
    grid.show(520, 20);
    answers.reached(2).await;

    let held = desktop.hold_moves();
    let moved = CollectionId(expected[2]);
    let placed = placing(&grid, &[moved], Some(150)).await;
    expected.remove(2);
    expected.insert(149, moved.0);
    let orders = Arc::new(Orders {
        grid: grid.clone(),
        seen: Mutex::default(),
    });
    let watched = grid.watch(orders.clone());
    let read = desktop.ranges_read();
    // `passed` and `settled` say that the answers are on their way, not that the grid has
    // them: that it drops them is held by the unit test
    // `while_folder_tiles_are_moved_neither_list_is_read_and_an_older_answer_is_dropped`.
    answers.open();
    answers.passed(2).await;
    desktop.settled().await;
    assert_eq!(desktop.ranges_read(), read, "nothing is read meanwhile");
    held.reached(1).await;
    held.open();
    placed.await.expect("it is made");

    until("the pages on screen are read", || {
        let tiles = grid.tiles(520, 20);
        tiles.len() == 20 && !tiles.contains(&Tile::Waiting)
    })
    .await;
    grid.unwatch(watched);
    for seen in orders.seen.lock().unwrap().iter() {
        for (at, id) in seen {
            assert_eq!(*id, expected[*at], "position {at}");
        }
    }
    assert_eq!(children(&harness, Some(home)).await, expected);
    harness.stop().await;
}

#[tokio::test]
async fn steps_given_while_one_is_out_show_no_older_order() {
    let harness = Harness::local_only(0).await;
    let (home, start) = crowded(&harness, 6).await;
    let desktop = desktop(&harness).await;
    let grid = grid_in(&desktop, home).await;
    let held = desktop
        .gate
        .hold(HttpMethod::Patch, COLLECTIONS, At::Answer);
    let read = desktop.ranges_read();
    let mut out = Vec::new();
    for (position, step) in [(0, Step::Later), (1, Step::Later), (2, Step::ToEnd)] {
        out.push(stepping(&grid, position, step).await);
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
        assert_eq!(desktop.ranges_read(), read, "nothing is read meanwhile");
        held.release();
        assert_eq!(stepped.await, Ok(()));
    }
    held.open();
    assert_eq!(children(&harness, Some(home)).await, expected);
    until("the grid is read again", || desktop.ranges_read() > read).await;
    desktop.settled().await;
    grid.unwatch(watched);
    for seen in orders.seen.lock().unwrap().iter() {
        let seen: Vec<i64> = seen.iter().map(|(_, id)| *id).collect();
        assert_eq!(seen, expected, "an older order was shown");
    }
    assert_eq!(shown(&grid), expected);
    harness.stop().await;
}

#[tokio::test]
async fn a_refusal_reloads_the_grid() {
    let harness = Harness::local_only(0).await;
    let (home, start) = crowded(&harness, 4).await;
    let desktop = desktop(&harness).await;
    // Only the answers tell of the changes.
    let _opens = desktop.gate.hold_opens();
    let grid = grid_in(&desktop, home).await;
    // The one to go before is deleted elsewhere, which the grid is not told.
    let gone = CollectionId(start[3]);
    harness.owner().delete_collection(gone).await.unwrap();
    let held = desktop.hold_moves();
    let placed = placing(&grid, &[CollectionId(start[0])], Some(3)).await;
    assert_eq!(shown(&grid), [start[1], start[2], start[0], start[3]]);
    held.open();
    let refused = placed.await.err();
    assert!(
        matches!(refused, Some(CollectionError::Refused { .. })),
        "{refused:?}"
    );
    until("the grid is as the library has it", || {
        shown(&grid) == start[..3]
    })
    .await;

    // And so where no tile was shown moved.
    harness
        .owner()
        .delete_collection(CollectionId(start[2]))
        .await
        .unwrap();
    let refused = grid.place_children(vec![gone.0], None).await.err();
    assert_eq!(refused, Some(CollectionError::Gone));
    until("the grid is read again", || shown(&grid) == start[..2]).await;
    harness.stop().await;
}

#[tokio::test]
async fn with_no_answer_the_tiles_go_back_and_the_grid_may_have_changed() {
    let harness = Harness::local_only(0).await;
    let (home, start) = crowded(&harness, 4).await;
    let desktop = desktop(&harness).await;
    let _opens = desktop.gate.hold_opens();
    let grid = grid_in(&desktop, home).await;
    let tiles = grid.tiles(0, 4);
    let read = desktop.ranges_read();
    *desktop.fail_once.lock().unwrap() = Some(format!("PATCH {COLLECTIONS}"));
    let lost = grid.place_children(vec![start[0]], None).await.err();
    assert!(
        matches!(lost, Some(CollectionError::NoAnswer { .. })),
        "{lost:?}"
    );
    assert!(grid.state().may_have_changed);
    assert_eq!(grid.tiles(0, 4), tiles);
    desktop.settled().await;
    assert_eq!(desktop.ranges_read(), read, "nothing is read");

    // Made all the same, at the top level, which has no order of items.
    let top = grid_of(&desktop, Place::Collections).await;
    let other = make(&harness.owner(), "Other", None).await;
    top.reload();
    until("both are shown", || shown(&top) == [home.0, other.0]).await;
    *desktop.lose_once.lock().unwrap() = Some(format!("PATCH {COLLECTIONS}"));
    let lost = top.step_children(0, Step::Later).await;
    assert!(matches!(lost, Err(CollectionError::NoAnswer { .. })));
    assert_eq!(shown(&top), [home.0, other.0], "put back");
    assert!(top.state().may_have_changed);
    assert_eq!(children(&harness, None).await, [other.0, home.0]);
    harness.stop().await;
}

#[tokio::test]
async fn where_children_cannot_be_reordered_it_is_refused_and_nothing_is_sent_or_moved() {
    let harness = Harness::local_only(0).await;
    let owner = harness.owner();
    let (home, start) = crowded(&harness, 500).await;
    let red = make_smart(&owner, "Red").await;
    let item = harness.add_item().await;
    let add = CollectionItemsChange {
        add: vec![item],
        ..Default::default()
    };
    owner.change_collection_items(home, add).await.unwrap();
    let tag = hoard_api::NewTag {
        name: "tag".into(),
        parent: None,
    };
    let tag = owner.make_tag(tag).await.unwrap().id;
    let desktop = desktop(&harness).await;
    let sent = desktop.changes_sent();

    let refused = async |grid: &GridModel, position: u64, what: &str| {
        let tiles = grid.tiles(0, 600);
        let placed = grid.place_children(vec![start[0]], Some(position)).await;
        let stepped = grid.step_children(position, Step::Later).await;
        for error in [placed.err(), stepped.err()] {
            assert!(
                matches!(error, Some(CollectionError::Refused { .. })),
                "{what}: {error:?}"
            );
        }
        assert_eq!(grid.tiles(0, 600), tiles, "{what}");
    };
    for (place, what) in [
        (Place::All, "every item"),
        (Place::Tags, "tags"),
        (Place::Collection { id: red.0 }, "a smart collection"),
    ] {
        let grid = grid_of(&desktop, place).await;
        refused(&grid, 0, what).await;
    }

    let place = Place::Collection { id: home.0 };
    let grid = desktop.core.grid(place, 0, TextUnits::Utf8).unwrap();
    grid.show(0, 20);
    until("the first tiles are loaded", || {
        grid.state().status == GridStatus::Ready && loaded(&grid).len() == 200
    })
    .await;
    grid.show(490, 20);
    until("the item is loaded", || {
        let tiles = grid.tiles(490, 11);
        tiles.len() == 11 && !tiles.contains(&Tile::Waiting)
    })
    .await;
    let held = desktop.gate.hold(HttpMethod::Get, COLLECTIONS, At::Send);
    refused(&grid, 500, "an item").await;
    refused(&grid, 250, "a tile not loaded").await;
    refused(&grid, 600, "past the end").await;

    held.open();

    // Unfinished, so that nothing is read of it while the tiles are compared.
    let search = GridSearch {
        text: "(".into(),
        everywhere: false,
    };
    for (place, what) in [
        (Place::Collections, "a search at the top level"),
        (Place::Tag { id: tag.0 }, "a search in a tag"),
    ] {
        let grid = grid_of(&desktop, place).await;
        grid.set_search(Some(search.clone())).unwrap();
        refused(&grid, 0, what).await;
    }
    grid.set_search(Some(search)).unwrap();
    refused(&grid, 1, "a search").await;
    let placed = grid.place_children(vec![start[0]], None).await;
    assert!(matches!(placed, Err(CollectionError::Refused { .. })));

    desktop.settled().await;
    assert_eq!(desktop.changes_sent(), sent);
    assert_eq!(children(&harness, Some(home)).await, start);
    harness.stop().await;
}

#[tokio::test]
async fn commands_on_the_library_are_sent_in_the_order_given() {
    let harness = Harness::local_only(0).await;
    let owner = harness.owner();
    let hands = make(&owner, "Hands", None).await;
    let item = harness.add_item().await;
    let desktop = desktop(&harness).await;
    let shell = desktop.shell();
    let held = desktop.gate.hold(HttpMethod::Patch, "/api/items", At::Send);

    let filing = {
        let (shell, item) = (shell.clone(), item.to_string());
        let add = Filing::Add { into: hands.0 };
        taken(async move { shell.file_item(item, add).await }).await
    };
    let deleting = {
        let shell = shell.clone();
        taken(async move { shell.delete_collections(vec![hands.0]).await }).await
    };
    held.reached(1).await;
    desktop.settled().await;
    assert_eq!(desktop.changes_sent(), 1, "the deletion waits its turn");
    held.open();
    assert_eq!(filing.await.expect("it is filed").count(), 1);
    deleting.await.expect("it is deleted");
    assert_eq!(tree(&harness).await, []);
    assert!(owner.item(item).await.is_ok());
    harness.stop().await;
}
