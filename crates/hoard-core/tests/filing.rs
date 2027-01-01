//! Filing into collections from the shell, against a real `hoard-server`.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use hoard_api::{
    CollectionChange, CollectionId, CollectionItemsChange, CollectionsDelete, InviteRequest,
    ItemId, ItemStateChange, NewCollection, NewTag, Role, Selection, SelectionChange, SmartQuery,
    TagChoice,
};
use hoard_core::api::ApiClient;
use hoard_core::grid::{GridModel, GridOrder, GridSearch, GridState, GridStatus, Selected, Tile};
use hoard_core::http::HttpMethod;
use hoard_core::http::testing::{At, GatedClient, HANG};
use hoard_core::libraries::HoardCore;
use hoard_core::query::TextUnits;
use hoard_core::secrets::MemorySecretStore;
use hoard_core::shell::{Filed, Filing, FilingError, Place, StateChange};

mod support;
use support::scratch::Scratch;
use support::{Counting, Harness};

/// The item numbered `n` of those [`filled`] makes.
fn id(n: u64) -> ItemId {
    ItemId::from_bytes(u128::from(n).to_be_bytes())
}

/// A server whose library holds `count` items: `n` from 1 was added at `n`, and is titled so
/// that the order by title is another than by ID.
async fn filled(harness: Harness, count: u64) -> Harness {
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
    _dir: Scratch,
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
    let (urls, bodies) = (tap.urls.clone(), tap.bodies.clone());
    let (gate, fail_once) = (tap.gate.clone(), tap.fail_once.clone());
    Desktop {
        core: core_in(&dir, harness, Some(tap)).await,
        urls,
        bodies,
        gate,
        fail_once,
        _dir: dir,
    }
}

/// How many changes over a selection were sent.
fn changes_sent(desktop: &Desktop) -> usize {
    let urls = desktop.urls.lock().unwrap();
    urls.iter().filter(|url| *url == "PATCH /api/items").count()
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

/// The IDs of the items of the grid, all loaded, in its order.
fn shown_ids(grid: &GridModel) -> Vec<ItemId> {
    let state = grid.state();
    let total = state.children_count.unwrap_or(0) + state.item_count.unwrap_or(0);
    let tiles = grid.tiles(0, total);
    let ids = tiles.iter().filter_map(|tile| match tile {
        Tile::Item { item } => item.id.parse().ok(),
        _ => None,
    });
    ids.collect()
}

/// Opens the grid of `place` and waits until it is loaded.
async fn grid_of(desktop: &Desktop, place: Place) -> Arc<GridModel> {
    let grid = desktop.core.grid(place, 0, TextUnits::Utf8).unwrap();
    ready(&grid).await;
    loaded(&grid).await;
    grid
}

async fn loaded(grid: &GridModel) {
    let state = grid.state();
    let total = state.children_count.unwrap_or(0) + state.item_count.unwrap_or(0);
    grid.show(0, total.max(1));
    until("the tiles are loaded", || {
        !grid.tiles(0, total).contains(&Tile::Waiting)
    })
    .await;
}

/// Selects the items at the positions `at`, among the items, one by one.
fn pick(grid: &GridModel, at: &[usize]) -> Vec<ItemId> {
    grid.end_selecting();
    let folders = grid.state().children_count.unwrap_or(0);
    let ids = shown_ids(grid);
    for at in at {
        grid.toggle(folders + *at as u64);
    }
    at.iter().map(|at| ids[*at]).collect()
}

fn selected(grid: &GridModel, items: &[u64]) -> Arc<Selected> {
    let ids = shown_ids(grid);
    let at: Vec<usize> = items
        .iter()
        .map(|n| ids.iter().position(|i| *i == id(*n)).expect("it is shown"))
        .collect();
    pick(grid, &at);
    grid.selected().expect("a selection")
}

fn new_collection(name: &str) -> NewCollection {
    NewCollection {
        name: name.into(),
        parent: None,
        smart: None,
    }
}

async fn collection(owner: &ApiClient, name: &str, items: &[u64]) -> CollectionId {
    let made = owner
        .make_collection(new_collection(name))
        .await
        .unwrap()
        .id;
    if !items.is_empty() {
        let add = CollectionItemsChange {
            add: items.iter().map(|n| id(*n)).collect(),
            ..Default::default()
        };
        owner.change_collection_items(made, add).await.unwrap();
    }
    made
}

async fn delete(owner: &ApiClient, collection: CollectionId) {
    let request = CollectionsDelete {
        collections: vec![collection],
    };
    owner.delete_collections(request).await.unwrap();
}

async fn smart(owner: &ApiClient, name: &str, sort: &str) -> CollectionId {
    let smart = NewCollection {
        smart: Some(SmartQuery {
            query: "title:red".into(),
            sort: Some(sort.into()),
        }),
        ..new_collection(name)
    };
    owner.make_collection(smart).await.unwrap().id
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

/// Polls the command once, which takes it, and gives what waits for its answer.
async fn taken<T: Send + 'static>(
    command: impl Future<Output = T> + Send + 'static,
) -> std::pin::Pin<Box<dyn Future<Output = T> + Send>> {
    let mut command = Box::pin(command);
    let first = std::future::poll_fn(|cx| std::task::Poll::Ready(command.as_mut().poll(cx)));
    assert!(first.await.is_pending(), "it is answered already");
    command
}

fn summary(filed: Result<Arc<Filed>, FilingError>) -> (u64, bool) {
    let filed = filed.expect("it is filed");
    (filed.count(), filed.can_undo())
}

#[tokio::test]
async fn add_files_in_the_order_the_grid_shows_and_passes_over_what_is_there() {
    const COUNT: u64 = 12;
    let harness = filled(Harness::local_only(0).await, COUNT).await;
    let owner = harness.owner();
    let tag = owner
        .make_tag(NewTag {
            name: "sketch".into(),
            parent: None,
        })
        .await
        .unwrap()
        .id;
    let tagged = SelectionChange {
        of: Some(Selection::Items((1..=COUNT).map(id).collect())),
        add_tag: Some(TagChoice::Id(tag)),
        ..Default::default()
    };
    owner.change_items(tagged).await.unwrap();
    let red = smart(&owner, "Red", "title:desc").await;
    let desktop = desktop(&harness).await;
    let shell = desktop.core.shell();
    let by_title = {
        let mut ids: Vec<u64> = (1..=COUNT).collect();
        ids.sort_by_key(|n| (n * 7919) % 100_003);
        ids.into_iter().map(id).collect::<Vec<_>>()
    };

    let kinds = ["All by title", "a tag", "a smart collection", "a search"];
    for (n, kind) in kinds.into_iter().enumerate() {
        let place = match n {
            1 => Place::Tag { id: tag.0 },
            2 => Place::Collection { id: red.0 },
            _ => Place::All,
        };
        let grid = grid_of(&desktop, place).await;
        if n == 0 {
            let order = GridOrder::Field {
                key: "title".into(),
                descending: false,
            };
            grid.set_order(order).unwrap();
            until("the order by title is shown", || {
                shown_ids(&grid) == by_title
            })
            .await;
        }
        if n == 3 {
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
            loaded(&grid).await;
        }
        let shown = shown_ids(&grid);
        assert_eq!(shown.len() as u64, COUNT, "{kind}");

        // One of the picked is there already.
        let picked = pick(&grid, &[7, 2, 9, 0, 4]);
        let there = shown[4];
        let there_n = u128::from_be_bytes(*there.as_bytes()) as u64;
        let into = collection(&owner, &format!("Into {n}"), &[there_n]).await;
        let into_grid = grid_of(&desktop, Place::Collection { id: into.0 }).await;
        let filing = Filing::Add { into: into.0 };
        let done = shell.file_selected(grid.selected().unwrap(), filing).await;
        assert_eq!(summary(done), (4, true), "{kind}");
        let mut expected = vec![there];
        expected.extend(shown.iter().filter(|i| picked.contains(i) && **i != there));
        assert_eq!(ids_of(&harness, into).await, expected, "{kind}");
        // The selection stays, and the collection's grid reloads in place.
        assert_eq!(grid.state().selection.unwrap().count, 5, "{kind}");
        until("the collection's grid has them", || {
            into_grid.state().item_count == Some(5)
        })
        .await;

        // Everything, in the same order.
        let all = collection(&owner, &format!("All {n}"), &[there_n]).await;
        grid.end_selecting();
        grid.select_all();
        let filing = Filing::Add { into: all.0 };
        let done = shell.file_selected(grid.selected().unwrap(), filing).await;
        assert_eq!(summary(done), (COUNT - 1, true), "{kind}");
        let mut expected = vec![there];
        expected.extend(shown.iter().filter(|i| **i != there));
        assert_eq!(ids_of(&harness, all).await, expected, "{kind}");
    }
    harness.stop().await;
}

#[tokio::test]
async fn move_and_remove_change_both_collections_and_an_undo_restores_them_exactly() {
    const COUNT: u64 = 10;
    let harness = filled(Harness::local_only(0).await, COUNT).await;
    let owner = harness.owner();
    // In an order of their own.
    let from = collection(&owner, "From", &[5, 1, 8, 3, 6, 2]).await;
    let into = collection(&owner, "Into", &[9, 3]).await;
    let desktop = desktop(&harness).await;
    let shell = desktop.core.shell();
    let from_grid = grid_of(&desktop, Place::Collection { id: from.0 }).await;
    let into_grid = grid_of(&desktop, Place::Collection { id: into.0 }).await;
    let before = (members(&harness, from).await, members(&harness, into).await);
    let of = selected(&from_grid, &[1, 3, 6]);
    let version = from_grid.state().selection.unwrap().version;

    // Added: the one there before stays, after the undo too.
    let add = Filing::Add { into: into.0 };
    let done = shell.file_selected(of.clone(), add).await.unwrap();
    assert_eq!(done.count(), 2);
    assert_eq!(ids_of(&harness, into).await, [9, 3, 1, 6].map(id));
    assert_eq!(ids_of(&harness, from).await.len(), 6);
    assert_eq!(shell.undo_filing(done).await, Ok(2));
    assert_eq!(
        (members(&harness, from).await, members(&harness, into).await),
        before
    );

    // Moved: added where it was not, and taken out of the other.
    let out_of = Filing::Move {
        into: into.0,
        out_of: from.0,
    };
    let done = shell.file_selected(of.clone(), out_of).await.unwrap();
    // Two added, three taken out: three items changed.
    assert_eq!(done.count(), 3);
    assert_eq!(ids_of(&harness, into).await, [9, 3, 1, 6].map(id));
    assert_eq!(ids_of(&harness, from).await, [5, 8, 2].map(id));
    let selection = from_grid.state().selection.unwrap();
    assert_eq!((selection.count, selection.version), (3, version));
    until("the grids reload", || {
        from_grid.state().item_count == Some(3) && into_grid.state().item_count == Some(4)
    })
    .await;
    assert_eq!(shell.undo_filing(done).await, Ok(3));
    assert_eq!(
        (members(&harness, from).await, members(&harness, into).await),
        before
    );
    until("the grids reload after the undo", || {
        from_grid.state().item_count == Some(6) && into_grid.state().item_count == Some(2)
    })
    .await;

    let remove = Filing::Remove { out_of: from.0 };
    let done = shell.file_selected(of.clone(), remove).await.unwrap();
    assert_eq!(done.count(), 3);
    assert_eq!(ids_of(&harness, from).await, [5, 8, 2].map(id));
    let selection = from_grid.state().selection.unwrap();
    assert_eq!((selection.count, selection.version), (3, version));
    assert_eq!(shell.undo_filing(done).await, Ok(3));
    assert_eq!(
        (members(&harness, from).await, members(&harness, into).await),
        before
    );

    // One that changed nothing has nothing to put back, and sends nothing.
    let same = Filing::Add { into: from.0 };
    let done = shell.file_selected(of, same).await.unwrap();
    assert_eq!((done.count(), done.can_undo()), (0, true));
    let sent = changes_sent(&desktop);
    assert_eq!(shell.undo_filing(done).await, Ok(0));
    assert_eq!(changes_sent(&desktop), sent);
    harness.stop().await;
}

#[tokio::test]
async fn one_item_is_filed_each_way_and_one_that_is_no_more_is_passed_over() {
    let harness = filled(Harness::local_only(0).await, 3).await;
    let owner = harness.owner();
    let from = collection(&owner, "From", &[1, 2]).await;
    let into = collection(&owner, "Into", &[]).await;
    let desktop = desktop(&harness).await;
    let shell = desktop.core.shell();
    let file = |n: u64, filing| shell.file_item(id(n).to_string(), filing);

    let done = file(3, Filing::Add { into: from.0 }).await.unwrap();
    assert_eq!(done.count(), 1);
    assert_eq!(ids_of(&harness, from).await, [1, 2, 3].map(id));
    assert_eq!(shell.undo_filing(done).await, Ok(1));
    assert_eq!(ids_of(&harness, from).await, [1, 2].map(id));

    let moving = Filing::Move {
        into: into.0,
        out_of: from.0,
    };
    let done = file(1, moving).await.unwrap();
    assert_eq!(done.count(), 1);
    assert_eq!(ids_of(&harness, from).await, [2].map(id));
    assert_eq!(ids_of(&harness, into).await, [1].map(id));
    assert_eq!(shell.undo_filing(done).await, Ok(1));
    assert_eq!(ids_of(&harness, from).await, [1, 2].map(id));
    assert_eq!(ids_of(&harness, into).await, Vec::<ItemId>::new());

    let remove = Filing::Remove { out_of: from.0 };
    let done = file(1, remove).await.unwrap();
    assert_eq!(done.count(), 1);
    assert_eq!(ids_of(&harness, from).await, [2].map(id));
    assert_eq!(shell.undo_filing(done).await, Ok(1));
    assert_eq!(ids_of(&harness, from).await, [1, 2].map(id));

    // Deleted for good on another device.
    let trashed = ItemStateChange {
        trashed: Some(true),
        ..Default::default()
    };
    owner.change_item(id(3), trashed).await.unwrap();
    owner.empty_trash().await.unwrap();
    let deadline = tokio::time::Instant::now() + HANG;
    while owner.item(id(3)).await.is_ok() {
        assert!(tokio::time::Instant::now() < deadline, "not deleted");
        #[allow(
            clippy::disallowed_methods,
            reason = "a poll: nothing announces the purge here; HANG bounds it"
        )]
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    let done = file(3, Filing::Add { into: into.0 }).await.unwrap();
    assert_eq!((done.count(), done.can_undo()), (0, true));

    let sent = changes_sent(&desktop);
    let bad = shell
        .file_item("not an id".into(), Filing::Add { into: into.0 })
        .await;
    assert_eq!(bad.err(), Some(FilingError::Gone));
    assert_eq!(changes_sent(&desktop), sent);
    harness.stop().await;
}

#[tokio::test]
async fn a_filing_that_cannot_be_made_says_why_and_changes_nothing() {
    let harness = filled(Harness::start().await, 3).await;
    let owner = harness.owner();
    let from = collection(&owner, "From", &[1, 2]).await;
    let into = collection(&owner, "Into", &[]).await;
    let red = smart(&owner, "Red", "added:asc").await;
    let desktop = desktop(&harness).await;
    let shell = desktop.core.shell();
    let file = |filing| shell.file_item(id(1).to_string(), filing);
    let before = members(&harness, from).await;

    let gone = collection(&owner, "Gone", &[]).await;
    delete(&owner, gone).await;
    for filing in [
        Filing::Add { into: gone.0 },
        Filing::Move {
            into: into.0,
            out_of: gone.0,
        },
        Filing::Remove { out_of: gone.0 },
    ] {
        assert_eq!(file(filing).await.err(), Some(FilingError::CollectionGone));
    }
    // The undo of a filing into one that is no more.
    let doomed = collection(&owner, "Doomed", &[]).await;
    let done = file(Filing::Add { into: doomed.0 }).await.unwrap();
    delete(&owner, doomed).await;
    assert_eq!(
        shell.undo_filing(done).await,
        Err(FilingError::CollectionGone)
    );

    for filing in [
        Filing::Add { into: red.0 },
        Filing::Move {
            into: into.0,
            out_of: red.0,
        },
        Filing::Remove { out_of: red.0 },
    ] {
        let refused = file(filing).await.err();
        assert!(
            matches!(refused, Some(FilingError::Refused { .. })),
            "{filing:?}: {refused:?}"
        );
    }

    *desktop.fail_once.lock().unwrap() = Some("PATCH /api/items".into());
    let lost = file(Filing::Add { into: into.0 }).await.err();
    assert!(
        matches!(lost, Some(FilingError::NoAnswer { .. })),
        "{lost:?}"
    );

    let grid = desktop
        .core
        .grid(Place::Collection { id: red.0 }, 0, TextUnits::Utf8)
        .unwrap();
    ready(&grid).await;
    grid.select_all();
    let of = grid.selected().unwrap();
    let other = CollectionChange {
        query: Some("title:blue".into()),
        ..Default::default()
    };
    owner.change_collection(red, other).await.unwrap();
    let changed = shell.file_selected(of, Filing::Add { into: into.0 }).await;
    assert_eq!(changed.err(), Some(FilingError::ResultChanged));

    assert_eq!(members(&harness, from).await, before);
    assert_eq!(ids_of(&harness, into).await, Vec::<ItemId>::new());

    // A viewer's role.
    let dir = Scratch::new();
    let viewer_core = core_in(&dir, &harness, None).await;
    let invite = InviteRequest {
        name: "Ada".into(),
        role: Role::Viewer,
    };
    let link = owner.invite(invite).await.unwrap().link;
    viewer_core.pair(link, "Phone".into()).await.unwrap();
    let of_viewer = viewer_core
        .shell()
        .file_item(id(1).to_string(), Filing::Add { into: into.0 })
        .await;
    assert_eq!(of_viewer.err(), Some(FilingError::NotAllowed));
    assert_eq!(ids_of(&harness, into).await, Vec::<ItemId>::new());
    harness.stop().await;
}

#[tokio::test]
async fn too_many_are_not_filed() {
    const COUNT: u64 = 100_002;
    let harness = filled(Harness::local_only(0).await, COUNT).await;
    let owner = harness.owner();
    let into = collection(&owner, "Into", &[]).await;
    let desktop = desktop(&harness).await;
    let shell = desktop.core.shell();
    let _opens = desktop.gate.hold_opens();
    let grid = desktop.core.grid(Place::All, 0, TextUnits::Utf8).unwrap();
    ready(&grid).await;
    grid.show(0, 20);
    until("the first tiles are loaded", || {
        !grid.tiles(0, 20).contains(&Tile::Waiting)
    })
    .await;
    let held = desktop
        .gate
        .hold(HttpMethod::Get, "/api/places/all/items", At::Send);
    grid.select(0, COUNT - 2, true);
    let filing = Filing::Add { into: into.0 };
    let many = shell.file_selected(grid.selected().unwrap(), filing).await;
    assert_eq!(many.err(), Some(FilingError::TooMany));
    assert_eq!(changes_sent(&desktop), 0);
    held.open();
    harness.stop().await;
}

#[tokio::test]
async fn a_filing_is_sent_after_the_commands_taken_before_it_and_in_order() {
    let harness = filled(Harness::local_only(0).await, 4).await;
    let owner = harness.owner();
    let into = collection(&owner, "Into", &[]).await;
    let desktop = desktop(&harness).await;
    let shell = desktop.core.shell();
    let grid = grid_of(&desktop, Place::All).await;
    let add = Filing::Add { into: into.0 };
    let earlier = shell.file_item(id(1).to_string(), add).await.unwrap();
    let sent = desktop.bodies.lock().unwrap().len();

    let held = desktop.gate.hold(HttpMethod::Patch, "/api/items", At::Send);
    let change = taken({
        let (shell, of) = (shell.clone(), selected(&grid, &[2]));
        async move { shell.change_selected(of, StateChange::MarkTriaged).await }
    })
    .await;
    held.reached(1).await;
    let filing = taken({
        let shell = shell.clone();
        async move { shell.file_item(id(3).to_string(), add).await }
    })
    .await;
    let undo = taken({
        let shell = shell.clone();
        async move { shell.undo_filing(earlier).await }
    })
    .await;
    // By the answer to a request made now, one sent out of its order would have been.
    desktop.core.active_client().unwrap().me().await.unwrap();
    assert_eq!(changes_sent(&desktop), 2);
    held.open();
    change.await.unwrap();
    filing.await.unwrap();
    assert_eq!(undo.await, Ok(1));
    let bodies = desktop.bodies.lock().unwrap()[sent..].to_vec();
    let kinds: Vec<_> = (bodies.iter())
        .filter(|body| body.starts_with("PATCH /api/items "))
        .map(|body| {
            ["inbox", "refile", "file"]
                .into_iter()
                .find(|k| body.contains(&format!("\"{k}\":")))
        })
        .collect();
    assert_eq!(kinds, [Some("inbox"), Some("file"), Some("refile")]);
    assert_eq!(ids_of(&harness, into).await, [3].map(id));
    harness.stop().await;
}

/// Files the items 1 and 3, picked in the grid of `place`, into a new collection once
/// `stale` has left that grid unreadable, and undoes it.
async fn filed_though_the_grid_is_stale(
    harness: &Harness,
    desktop: &Desktop,
    place: Place,
    stale: impl Future<Output = ()>,
) {
    let owner = harness.owner();
    let into = collection(&owner, "Into", &[2]).await;
    let before = members(harness, into).await;
    let shell = desktop.core.shell();
    let grid = grid_of(desktop, place).await;
    let of = selected(&grid, &[3, 1]);
    stale.await;
    let done = shell.file_selected(of, Filing::Add { into: into.0 }).await;
    let done = done.expect("it is filed");
    assert_eq!(done.count(), 2);
    assert_eq!(ids_of(harness, into).await, [2, 1, 3].map(id));
    assert_eq!(shell.undo_filing(done).await, Ok(2));
    assert_eq!(members(harness, into).await, before);
}

#[tokio::test]
async fn a_selection_picked_in_a_tag_deleted_since_is_filed() {
    let harness = filled(Harness::local_only(0).await, 3).await;
    let owner = harness.owner();
    let tag = owner
        .make_tag(NewTag {
            name: "sketch".into(),
            parent: None,
        })
        .await
        .unwrap()
        .id;
    let tagged = SelectionChange {
        of: Some(Selection::Items((1..=3).map(id).collect())),
        add_tag: Some(TagChoice::Id(tag)),
        ..Default::default()
    };
    owner.change_items(tagged).await.unwrap();
    let desktop = desktop(&harness).await;
    let stale = async { owner.delete_tag(tag).await.unwrap() };
    let place = Place::Tag { id: tag.0 };
    filed_though_the_grid_is_stale(&harness, &desktop, place, stale).await;
    harness.stop().await;
}

#[tokio::test]
async fn a_selection_picked_in_a_smart_collection_of_another_query_since_is_filed() {
    let harness = filled(Harness::local_only(0).await, 3).await;
    let owner = harness.owner();
    let red = smart(&owner, "Red", "title:desc").await;
    let desktop = desktop(&harness).await;
    let stale = async {
        let other = CollectionChange {
            query: Some("title:blue".into()),
            ..Default::default()
        };
        owner.change_collection(red, other).await.unwrap();
    };
    let place = Place::Collection { id: red.0 };
    filed_though_the_grid_is_stale(&harness, &desktop, place, stale).await;
    harness.stop().await;
}

#[tokio::test]
async fn the_grid_of_a_collection_filed_into_or_put_back_in_reloads_at_the_answer() {
    let harness = filled(Harness::local_only(0).await, 4).await;
    let owner = harness.owner();
    let from = collection(&owner, "From", &[1, 2]).await;
    let into = collection(&owner, "Into", &[3]).await;
    let desktop = desktop(&harness).await;
    let shell = desktop.core.shell();
    // No notice comes.
    let _opens = desktop.gate.hold_opens();
    let into_grid = grid_of(&desktop, Place::Collection { id: into.0 }).await;
    let add = Filing::Add { into: into.0 };
    let done = shell.file_item(id(4).to_string(), add).await.unwrap();
    assert_eq!(done.count(), 1);
    until("the collection filed into has it", || {
        into_grid.state().item_count == Some(2)
    })
    .await;

    let remove = Filing::Remove { out_of: from.0 };
    let done = shell.file_item(id(1).to_string(), remove).await.unwrap();
    // Opened after, so that it holds none of the items the undo names.
    let from_grid = grid_of(&desktop, Place::Collection { id: from.0 }).await;
    assert_eq!(from_grid.state().item_count, Some(1));
    assert_eq!(shell.undo_filing(done).await, Ok(1));
    until("the collection put back in has it", || {
        from_grid.state().item_count == Some(2)
    })
    .await;
    harness.stop().await;
}

#[tokio::test]
async fn a_filing_waits_for_a_range_that_is_still_being_read() {
    let harness = filled(Harness::local_only(0).await, 600).await;
    let owner = harness.owner();
    let into = collection(&owner, "Into", &[]).await;
    let desktop = desktop(&harness).await;
    let shell = desktop.core.shell();
    let grid = desktop.core.grid(Place::All, 0, TextUnits::Utf8).unwrap();
    ready(&grid).await;
    grid.show(0, 20);
    until("the first tiles are loaded", || {
        !grid.tiles(0, 20).contains(&Tile::Waiting)
    })
    .await;
    let held = desktop
        .gate
        .hold(HttpMethod::Get, "/api/places/all/items", At::Send);
    grid.select(300, 349, true);
    held.reached(1).await;
    let of = grid.selected().unwrap();
    let filing = taken({
        let shell = shell.clone();
        async move { shell.file_selected(of, Filing::Add { into: into.0 }).await }
    })
    .await;
    // By the answer to a request made now, one sent without the range would have been.
    desktop.core.active_client().unwrap().me().await.unwrap();
    assert_eq!(changes_sent(&desktop), 0);
    held.open();
    assert_eq!(summary(filing.await), (50, true));
    assert_eq!(ids_of(&harness, into).await.len(), 50);
    harness.stop().await;
}
