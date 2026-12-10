//! The grid view-model, against a real `hoard-server`.

use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use hoard_api::{
    CollectionId, CollectionItemsChange, FieldType, FieldValue, GridQuery, InviteRequest,
    ItemFieldSet, ItemFieldsChange, ItemId, NewCollection, NewField, NewTag, Role, SmartQuery,
};
use hoard_core::api::{ApiClient, GridPlace, ThumbnailSize};
use hoard_core::grid::{
    EmptyKind, GridFailure, GridModel, GridOrder, GridState, GridStatus, ItemKind, SortKind,
    SortValue, Tile,
};
use hoard_core::libraries::HoardCore;
use hoard_core::query::{MistakeKind, QueryState, TextUnits};
use hoard_core::secrets::MemorySecretStore;
use hoard_core::shell::{Place, ShellCollectionKind};

mod support;
use support::scratch::Scratch;
use support::{Counting, Harness};

const SOON: Duration = Duration::from_secs(5);

struct Desktop {
    core: Arc<HoardCore>,
    open: Arc<std::sync::atomic::AtomicUsize>,
    urls: Arc<Mutex<Vec<String>>>,
    secrets: Arc<MemorySecretStore>,
    dir: Scratch,
}

async fn core_in(
    dir: &Scratch,
    harness: &Harness,
    secrets: &Arc<MemorySecretStore>,
    bundled: Option<Counting>,
) -> Arc<HoardCore> {
    let (store, tcp, secrets) = (dir.path().join("device"), harness.tcp(), secrets.clone());
    tokio::task::spawn_blocking(move || {
        HoardCore::new(
            tcp,
            secrets,
            store.to_string_lossy().into_owned(),
            bundled.map(|tap| Arc::new(tap) as _),
        )
        .expect("a core starts")
    })
    .await
    .unwrap()
}

/// A core with `harness` as its bundled library.
async fn desktop(harness: &Harness) -> Desktop {
    let dir = Scratch::new();
    let secrets = Arc::new(MemorySecretStore::new());
    let tap = Counting::new(&harness.socket);
    let (open, urls) = (tap.open.clone(), tap.urls.clone());
    let core = core_in(&dir, harness, &secrets, Some(tap)).await;
    Desktop {
        core,
        open,
        urls,
        secrets,
        dir,
    }
}

/// A core paired as a new user with `role`; its client is for that user's device.
async fn paired(harness: &Harness, name: &str, role: Role) -> (Arc<HoardCore>, ApiClient) {
    let dir = Scratch::new();
    let secrets = Arc::new(MemorySecretStore::new());
    let core = core_in(&dir, harness, &secrets, None).await;
    let link = harness
        .owner()
        .invite(InviteRequest {
            name: name.into(),
            role,
        })
        .await
        .unwrap()
        .link;
    core.pair(link, "Phone".into()).await.unwrap();
    let client = core.active_client().unwrap();
    // The directories live as long as the test.
    std::mem::forget(dir);
    (core, client)
}

/// Waits until the grid's state satisfies `ok`.
async fn until(grid: &GridModel, what: &str, ok: impl Fn(&GridState) -> bool) -> GridState {
    let deadline = tokio::time::Instant::now() + SOON;
    loop {
        let state = grid.state();
        if ok(&state) {
            return state;
        }
        assert!(
            tokio::time::Instant::now() < deadline,
            "no state with {what}; the last was {state:?}"
        );
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

async fn ready(grid: &GridModel) -> GridState {
    until(grid, "Ready or Empty", |s| {
        matches!(s.status, GridStatus::Ready | GridStatus::Empty { .. })
    })
    .await
}

/// Waits until the tiles `first..first + count` are all loaded, and returns them.
async fn loaded(grid: &GridModel, first: u64, count: u64) -> Vec<Tile> {
    let deadline = tokio::time::Instant::now() + SOON;
    loop {
        let tiles = grid.tiles(first, count);
        if tiles.len() as u64 == count && !tiles.contains(&Tile::Waiting) {
            return tiles;
        }
        assert!(
            tokio::time::Instant::now() < deadline,
            "tiles not loaded: {tiles:?}"
        );
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

fn item_id(tile: &Tile) -> String {
    match tile {
        Tile::Item { item } => item.id.clone(),
        other => panic!("not an item: {other:?}"),
    }
}

fn item_title(tile: &Tile) -> Option<String> {
    match tile {
        Tile::Item { item } => item.title.clone(),
        other => panic!("not an item: {other:?}"),
    }
}

async fn make(owner: &ApiClient, name: &str, parent: Option<i64>) -> i64 {
    owner
        .make_collection(NewCollection {
            name: name.into(),
            parent: parent.map(CollectionId),
            smart: None,
        })
        .await
        .unwrap()
        .id
        .0
}

async fn title(client: &ApiClient, item: ItemId, text: &str) {
    client
        .change_item_fields(
            item,
            ItemFieldsChange {
                set: vec![ItemFieldSet {
                    key: "title".into(),
                    value: FieldValue::Text(text.into()),
                }],
                clear: vec![],
            },
        )
        .await
        .unwrap();
}

fn query() -> GridQuery {
    GridQuery {
        offset: 0,
        limit: 500,
        sort: None,
        until: None,
    }
}

#[tokio::test]
async fn all_of_three_items_gives_them_newest_first_with_their_thumbnails() {
    let harness = Harness::local_only(0).await;
    let owner = harness.owner();
    let mut added = Vec::new();
    for _ in 0..3 {
        added.push(harness.add_item().await);
        tokio::time::sleep(Duration::from_millis(3)).await;
    }
    let desktop = desktop(&harness).await;
    let grid = desktop.core.grid(Place::All, 0, TextUnits::Utf8).unwrap();
    assert_eq!(grid.state().status, GridStatus::Loading);
    let state = ready(&grid).await;
    assert_eq!(state.status, GridStatus::Ready);
    assert_eq!((state.item_count, state.children_count), (Some(3), Some(0)));
    assert_eq!(state.name, None);

    grid.show(0, 3);
    let tiles = loaded(&grid, 0, 3).await;
    let expected: Vec<String> = added.iter().rev().map(ToString::to_string).collect();
    assert_eq!(tiles.iter().map(item_id).collect::<Vec<_>>(), expected);

    let range = owner.grid(GridPlace::All, query()).await.unwrap();
    for (tile, api) in tiles.iter().zip(&range.items) {
        let Tile::Item { item } = tile else {
            panic!("an item")
        };
        assert_eq!(item.id, api.id.to_string());
        assert_eq!(item.kind, ItemKind::Image);
        assert_eq!(item.title.as_deref(), Some("file.png"));
        assert_eq!(item.page_count, 1);
        assert_eq!(item.duration_ms, None);
        let blob = api.file.as_deref().unwrap();
        let thumbnails = item.thumbnail.clone().unwrap();
        assert_eq!(
            thumbnails.small,
            owner.thumbnail_request(api.id, blob, ThumbnailSize::Small)
        );
        assert_eq!(
            thumbnails.large,
            owner.thumbnail_request(api.id, blob, ThumbnailSize::Large)
        );
        assert!(thumbnails.small.url.ends_with("/thumbnails/256"));
        assert!(thumbnails.large.url.ends_with("/thumbnails/512"));
        let Some(FieldValue::Integer(added)) = api.sort_value else {
            panic!("an added date")
        };
        assert_eq!(item.sort_value, Some(SortValue::Integer { value: added }));
    }
}

#[tokio::test]
async fn the_range_holding_the_first_shown_position_is_asked_for_first() {
    let harness = Harness::local_only(0).await;
    for _ in 0..250 {
        harness.add_item().await;
    }
    let desktop = desktop(&harness).await;
    let grid = desktop.core.grid(Place::All, 0, TextUnits::Utf8).unwrap();
    grid.show(200, 20);
    let tiles = loaded(&grid, 200, 20).await;
    assert_eq!(tiles.len(), 20);

    let urls = desktop.urls.lock().unwrap().clone();
    let first = urls
        .iter()
        .find(|url| url.starts_with("GET /api/places/all/items"))
        .unwrap();
    assert!(
        first.contains("offset=200") && first.contains("limit=100"),
        "{first}"
    );
    // The page before is read as well; page 0 is not, and is waiting.
    loaded(&grid, 100, 5).await;
    assert_eq!(grid.tiles(0, 2), vec![Tile::Waiting; 2]);
    // Past the end there are no tiles.
    assert_eq!(grid.tiles(240, 20).len(), 10);
    assert!(grid.tiles(250, 20).is_empty());
    assert_eq!(grid.state().item_count, Some(250));
}

#[tokio::test]
async fn a_collection_gives_its_children_then_its_items_and_a_tag_likewise() {
    let harness = Harness::local_only(0).await;
    let owner = harness.owner();
    let (one, two) = (harness.add_item().await, harness.add_item().await);
    let hands = make(&owner, "Hands", None).await;
    let left = make(&owner, "Left", Some(hands)).await;
    let right = make(&owner, "Right", Some(hands)).await;
    owner
        .change_collection_items(
            CollectionId(hands),
            CollectionItemsChange {
                add: vec![two, one],
                ..Default::default()
            },
        )
        .await
        .unwrap();
    let desktop = desktop(&harness).await;

    let grid = desktop
        .core
        .grid(Place::Collection { id: hands }, 0, TextUnits::Utf8)
        .unwrap();
    let state = ready(&grid).await;
    assert_eq!(state.name.as_deref(), Some("Hands"));
    assert_eq!(state.collection_kind, Some(ShellCollectionKind::Regular));
    assert!(state.path.is_empty());
    assert_eq!((state.children_count, state.item_count), (Some(2), Some(2)));
    grid.show(0, 4);
    let tiles = loaded(&grid, 0, 4).await;
    let Tile::Child { child } = &tiles[0] else {
        panic!("a child")
    };
    assert_eq!((child.id, child.name.as_str()), (left, "Left"));
    assert_eq!(child.item_count, Some(0));
    assert_eq!(format!("{:?}", child.kind), "Regular");
    let Tile::Child { child } = &tiles[1] else {
        panic!("a child")
    };
    assert_eq!(child.id, right);
    // The collection's own order: the order they were added in.
    assert_eq!(item_id(&tiles[2]), two.to_string());
    assert_eq!(item_id(&tiles[3]), one.to_string());
    assert_eq!(state.order, Some(GridOrder::Collection));
    assert_eq!(state.default_order, Some(GridOrder::Collection));

    let nested = desktop
        .core
        .grid(Place::Collection { id: left }, 0, TextUnits::Utf8)
        .unwrap();
    let state = ready(&nested).await;
    assert_eq!(state.name.as_deref(), Some("Left"));
    assert_eq!(
        state
            .path
            .iter()
            .map(|s| (s.id, s.name.as_str()))
            .collect::<Vec<_>>(),
        vec![(hands, "Hands")]
    );

    let top = desktop.core.grid(Place::Collections, 0, TextUnits::Utf8).unwrap();
    let state = ready(&top).await;
    assert_eq!((state.children_count, state.item_count), (Some(1), Some(0)));
    top.show(0, 5);
    assert_eq!(loaded(&top, 0, 1).await.len(), 1);

    // Tags.
    let parent = owner
        .make_tag(NewTag {
            name: "Animals".into(),
            parent: None,
        })
        .await
        .unwrap()
        .id;
    let cat = owner
        .make_tag(NewTag {
            name: "Cats".into(),
            parent: Some(parent),
        })
        .await
        .unwrap()
        .id;
    let tag = desktop.core.grid(Place::Tag { id: parent.0 }, 0, TextUnits::Utf8).unwrap();
    let state = ready(&tag).await;
    assert_eq!(state.name.as_deref(), Some("Animals"));
    assert_eq!((state.children_count, state.item_count), (Some(1), Some(0)));
    assert_eq!(state.status, GridStatus::Ready);
    tag.show(0, 3);
    let tiles = loaded(&tag, 0, 1).await;
    let Tile::Child { child } = &tiles[0] else {
        panic!("a child")
    };
    assert_eq!((child.id, child.name.as_str()), (cat.0, "Cats"));
    assert_eq!(format!("{:?}", child.kind), "Tag");
    let leaf = desktop.core.grid(Place::Tag { id: cat.0 }, 0, TextUnits::Utf8).unwrap();
    let state = until(&leaf, "a path", |s| !s.path.is_empty()).await;
    assert_eq!(state.path[0].name, "Animals");
    let tags = desktop.core.grid(Place::Tags, 0, TextUnits::Utf8).unwrap();
    let state = ready(&tags).await;
    assert_eq!((state.children_count, state.item_count), (Some(1), Some(0)));
}

#[tokio::test]
async fn the_orders_offered_are_every_key_and_custom_field_and_own_and_trashed_in_their_places() {
    let harness = Harness::local_only(0).await;
    let owner = harness.owner();
    owner
        .define_field(NewField {
            key: "mood".into(),
            name: "Mood".into(),
            r#type: FieldType::Choice,
            choices: vec!["Calm".into()],
        })
        .await
        .unwrap();
    let regular = make(&owner, "Regular", None).await;
    let smart = owner
        .make_collection(NewCollection {
            name: "Smart".into(),
            parent: None,
            smart: Some(SmartQuery {
                query: String::new(),
                sort: None,
            }),
        })
        .await
        .unwrap()
        .id
        .0;
    let desktop = desktop(&harness).await;

    let all = desktop.core.grid(Place::All, 0, TextUnits::Utf8).unwrap();
    let state = ready(&all).await;
    let keys: Vec<&str> = state.sortable.iter().map(|f| f.key.as_str()).collect();
    let mut expected = hoard_api::BUILT_IN_KEYS.to_vec();
    expected.push("mood");
    assert_eq!(keys, expected);
    let kind = |key: &str| state.sortable.iter().find(|f| f.key == key).unwrap().kind;
    assert_eq!(kind("title"), SortKind::Text);
    assert_eq!(kind("added"), SortKind::Date);
    assert_eq!(kind("size"), SortKind::Size);
    assert_eq!(kind("mood"), SortKind::Choice);
    assert_eq!(state.sortable.last().unwrap().name.as_deref(), Some("Mood"));
    assert!(!state.own_order && !state.trashed_order);

    let own = |place| {
        let core = desktop.core.clone();
        async move {
            let grid = core.grid(place, 0, TextUnits::Utf8).unwrap();
            let state = ready(&grid).await;
            (state.own_order, state.trashed_order)
        }
    };
    assert_eq!(own(Place::Collection { id: regular }).await, (true, false));
    assert_eq!(own(Place::Collection { id: smart }).await, (false, false));
    assert_eq!(own(Place::Trash).await, (false, true));
    assert_eq!(own(Place::Inbox).await, (false, false));
}

#[tokio::test]
async fn an_order_is_kept_for_its_place_and_only_offered_where_it_applies() {
    let harness = Harness::local_only(0).await;
    let owner = harness.owner();
    let mut ids = Vec::new();
    for name in ["b", "a", "c"] {
        let id = harness.add_item().await;
        title(&owner, id, name).await;
        ids.push(id);
        tokio::time::sleep(Duration::from_millis(3)).await;
    }
    let desktop = desktop(&harness).await;
    let grid = desktop.core.grid(Place::All, 0, TextUnits::Utf8).unwrap();
    ready(&grid).await;
    grid.show(0, 3);
    let titles = |tiles: Vec<Tile>| tiles.iter().map(item_title).collect::<Vec<_>>();
    assert_eq!(
        titles(loaded(&grid, 0, 3).await),
        vec![Some("c".into()), Some("a".into()), Some("b".into())]
    );
    assert_eq!(
        grid.state().order,
        Some(GridOrder::Field {
            key: "added".into(),
            descending: true
        })
    );

    let by_title = GridOrder::Field {
        key: "TITLE".into(),
        descending: false,
    };
    grid.set_order(by_title.clone()).unwrap();
    let want = vec![Some("a".into()), Some("b".into()), Some("c".into())];
    let deadline = tokio::time::Instant::now() + SOON;
    loop {
        let tiles = grid.tiles(0, 3);
        if !tiles.contains(&Tile::Waiting) && titles(tiles.clone()) == want {
            break;
        }
        assert!(
            tokio::time::Instant::now() < deadline,
            "not in order: {tiles:?}"
        );
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    // The server spells the key as it does.
    until(&grid, "the server's spelling", |s| {
        s.order
            == Some(GridOrder::Field {
                key: "title".into(),
                descending: false,
            })
    })
    .await;

    // Another core on the same store directory starts in that order; another place
    // keeps its own.
    let again = core_in(
        &desktop.dir,
        &harness,
        &desktop.secrets,
        Some(Counting::new(&harness.socket)),
    )
    .await;
    let restarted = again.grid(Place::All, 0, TextUnits::Utf8).unwrap();
    assert_eq!(restarted.state().order, Some(by_title.clone()));
    restarted.show(0, 3);
    assert_eq!(titles(loaded(&restarted, 0, 3).await), want);
    let inbox = again.grid(Place::Inbox, 0, TextUnits::Utf8).unwrap();
    let state = ready(&inbox).await;
    assert_eq!(
        state.order,
        Some(GridOrder::Field {
            key: "added".into(),
            descending: true
        })
    );

    // Orders that the place does not offer.
    assert_eq!(
        grid.set_order(GridOrder::Collection),
        Err(hoard_core::grid::GridError::OrderNotOffered)
    );
    assert_eq!(
        grid.set_order(GridOrder::Trashed { descending: true }),
        Err(hoard_core::grid::GridError::OrderNotOffered)
    );
    assert_eq!(
        grid.set_order(GridOrder::Field {
            key: "nothing".into(),
            descending: false
        }),
        Err(hoard_core::grid::GridError::OrderNotOffered)
    );
    let trash = again.grid(Place::Trash, 0, TextUnits::Utf8).unwrap();
    ready(&trash).await;
    trash
        .set_order(GridOrder::Trashed { descending: false })
        .unwrap();

    // A random order is the same in two grids.
    grid.set_order(GridOrder::Random { seed: 5 }).unwrap();
    let a = desktop.core.grid(Place::All, 0, TextUnits::Utf8).unwrap();
    assert_eq!(a.state().order, Some(GridOrder::Random { seed: 5 }));
    a.show(0, 3);
    let b = again.grid(Place::All, 0, TextUnits::Utf8).unwrap();
    b.set_order(GridOrder::Random { seed: 5 }).unwrap();
    b.show(0, 3);
    let tiles_a = loaded(&a, 0, 3).await;
    let deadline = tokio::time::Instant::now() + SOON;
    loop {
        let tiles_b = b.tiles(0, 3);
        if !tiles_b.contains(&Tile::Waiting) {
            assert_eq!(
                tiles_a.iter().map(item_id).collect::<Vec<_>>(),
                tiles_b.iter().map(item_id).collect::<Vec<_>>()
            );
            break;
        }
        assert!(tokio::time::Instant::now() < deadline);
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

#[tokio::test]
async fn a_smart_collection_starts_in_its_saved_sort_and_fails_once_its_query_is_wrong() {
    let harness = Harness::local_only(0).await;
    let owner = harness.owner();
    let tag = owner
        .make_tag(NewTag {
            name: "cats".into(),
            parent: None,
        })
        .await
        .unwrap()
        .id;
    let smart = owner
        .make_collection(NewCollection {
            name: "Cats".into(),
            parent: None,
            smart: Some(SmartQuery {
                query: "cats".into(),
                sort: Some("title:asc".into()),
            }),
        })
        .await
        .unwrap()
        .id
        .0;
    let desktop = desktop(&harness).await;
    let grid = desktop
        .core
        .grid(Place::Collection { id: smart }, 60, TextUnits::Utf8)
        .unwrap();
    let state = ready(&grid).await;
    let saved = Some(GridOrder::Field {
        key: "title".into(),
        descending: false,
    });
    assert_eq!(state.order, saved);
    assert_eq!(state.default_order, saved);
    assert_eq!(state.children_count, Some(0));
    assert_eq!(state.collection_kind, Some(ShellCollectionKind::Smart));
    assert!(!state.own_order);
    assert_eq!(
        grid.set_order(GridOrder::Collection),
        Err(hoard_core::grid::GridError::OrderNotOffered)
    );

    owner.delete_tag(tag).await.unwrap();
    grid.reload();
    let state = until(&grid, "a failure", |s| {
        matches!(s.status, GridStatus::Failed { .. })
    })
    .await;
    assert_eq!(
        state.status,
        GridStatus::Failed {
            reason: GridFailure::SavedQueryWrong,
            can_retry: false
        }
    );
}

#[tokio::test]
async fn an_item_another_device_added_may_have_changed_the_grid_until_it_reloads() {
    let harness = Harness::local_only(0).await;
    for _ in 0..3 {
        harness.add_item().await;
    }
    let desktop = desktop(&harness).await;
    let grid = desktop.core.grid(Place::All, 0, TextUnits::Utf8).unwrap();
    ready(&grid).await;
    wait_for_stream(&desktop).await;

    harness.add_item_announced().await;
    let state = until(&grid, "may_have_changed", |s| s.may_have_changed).await;
    assert_eq!(state.item_count, Some(3));
    grid.reload();
    assert!(!grid.state().may_have_changed);
    let state = until(&grid, "four items", |s| s.item_count == Some(4)).await;
    assert!(!state.may_have_changed);
}

/// Waits until the event stream is open, and a moment for the server to register it.
async fn wait_for_stream(desktop: &Desktop) {
    let deadline = tokio::time::Instant::now() + SOON;
    while desktop.open.load(Ordering::SeqCst) == 0 {
        assert!(
            tokio::time::Instant::now() < deadline,
            "the stream did not open"
        );
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    tokio::time::sleep(Duration::from_millis(200)).await;
}

#[tokio::test]
async fn an_item_this_device_added_reloads_the_grid_at_once() {
    let harness = Harness::local_only(0).await;
    let owner = harness.owner();
    for _ in 0..3 {
        harness.add_item().await;
    }
    let desktop = desktop(&harness).await;
    let grid = desktop.core.grid(Place::All, 0, TextUnits::Utf8).unwrap();
    ready(&grid).await;
    wait_for_stream(&desktop).await;

    let id = harness.add_item().await;
    let device = owner.me().await.unwrap().device.id;
    harness
        .state
        .events
        .items_changed(hoard_server::events::ItemsChange {
            items: vec![id],
            places: vec![hoard_api::Place::All, hoard_api::Place::Inbox],
            device: Some(device),
            hidden: false,
        });
    let state = until(&grid, "four items", |s| s.item_count == Some(4)).await;
    assert!(!state.may_have_changed);
}

#[tokio::test]
async fn another_devices_change_to_an_item_on_screen_updates_its_tile_in_place() {
    let harness = Harness::start().await;
    let first = harness.add_item().await;
    harness.add_item().await;
    let desktop = desktop(&harness).await;
    let (_editor, client) = paired(&harness, "Ada", Role::Editor).await;
    let grid = desktop.core.grid(Place::All, 0, TextUnits::Utf8).unwrap();
    ready(&grid).await;
    grid.show(0, 2);
    let tiles = loaded(&grid, 0, 2).await;
    assert_eq!(item_title(&tiles[1]).as_deref(), Some("file.png"));
    let version = grid.state().tiles_version;
    wait_for_stream(&desktop).await;

    title(&client, first, "Renamed").await;
    let state = until(&grid, "a new tile version", |s| s.tiles_version > version).await;
    assert!(!state.may_have_changed);
    let deadline = tokio::time::Instant::now() + SOON;
    while item_title(&grid.tiles(1, 1)[0]).as_deref() != Some("Renamed") {
        assert!(
            tokio::time::Instant::now() < deadline,
            "the tile did not change"
        );
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert!(!grid.state().may_have_changed);
}

#[tokio::test]
async fn a_place_that_is_gone_fails_for_good_and_a_server_that_is_down_may_be_tried_again() {
    let mut harness = Harness::local_only(0).await;
    let owner = harness.owner();
    let doomed = make(&owner, "Doomed", None).await;
    let desktop = desktop(&harness).await;
    let grid = desktop
        .core
        .grid(Place::Collection { id: doomed }, 0, TextUnits::Utf8)
        .unwrap();
    ready(&grid).await;
    owner.delete_collection(CollectionId(doomed)).await.unwrap();
    grid.reload();
    let state = until(&grid, "a failure", |s| {
        matches!(s.status, GridStatus::Failed { .. })
    })
    .await;
    assert_eq!(
        state.status,
        GridStatus::Failed {
            reason: GridFailure::Gone,
            can_retry: false
        }
    );

    harness.pause().await;
    let grid = desktop.core.grid(Place::All, 0, TextUnits::Utf8).unwrap();
    let state = until(&grid, "a failure", |s| {
        matches!(s.status, GridStatus::Failed { .. })
    })
    .await;
    assert_eq!(
        state.status,
        GridStatus::Failed {
            reason: GridFailure::NoAnswer,
            can_retry: true
        }
    );
    harness.resume().await;
    grid.reload();
    assert_eq!(
        until(&grid, "ready", |s| s.status == GridStatus::Ready
            || matches!(s.status, GridStatus::Empty { .. }))
        .await
        .status,
        GridStatus::Empty {
            kind: EmptyKind::Library
        }
    );
}

#[tokio::test]
async fn nothing_in_all_is_an_empty_library_and_nothing_in_the_inbox_an_empty_place() {
    let harness = Harness::local_only(0).await;
    let desktop = desktop(&harness).await;
    let all = desktop.core.grid(Place::All, 0, TextUnits::Utf8).unwrap();
    assert_eq!(
        ready(&all).await.status,
        GridStatus::Empty {
            kind: EmptyKind::Library
        }
    );
    let inbox = desktop.core.grid(Place::Inbox, 0, TextUnits::Utf8).unwrap();
    assert_eq!(
        ready(&inbox).await.status,
        GridStatus::Empty {
            kind: EmptyKind::Place
        }
    );
    assert!(all.tiles(0, 10).is_empty());
}

#[tokio::test]
async fn two_grids_of_a_library_share_one_event_stream_closed_with_the_last() {
    let harness = Harness::local_only(0).await;
    let desktop = desktop(&harness).await;
    let one = desktop.core.grid(Place::All, 0, TextUnits::Utf8).unwrap();
    let two = desktop.core.grid(Place::Inbox, 0, TextUnits::Utf8).unwrap();
    ready(&one).await;
    ready(&two).await;
    wait_for_stream(&desktop).await;
    assert_eq!(desktop.open.load(Ordering::SeqCst), 1);
    drop(one);
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert_eq!(desktop.open.load(Ordering::SeqCst), 1);
    drop(two);
    let deadline = tokio::time::Instant::now() + SOON;
    while desktop.open.load(Ordering::SeqCst) != 0 {
        assert!(
            tokio::time::Instant::now() < deadline,
            "the stream stayed open"
        );
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

#[tokio::test]
async fn a_grid_dropped_with_a_read_out_starts_no_read_when_it_answers() {
    let harness = Harness::local_only(0).await;
    harness.add_item().await;
    let desktop = desktop(&harness).await;
    let grid = desktop.core.grid(Place::All, 0, TextUnits::Utf8).unwrap();
    // The fields are being read; the first page is read once they answer.
    drop(grid);
    tokio::time::sleep(Duration::from_millis(500)).await;
    let urls = desktop.urls.lock().unwrap().clone();
    assert!(
        !urls.iter().any(|url| url.contains("/api/places/all/items")),
        "{urls:?}"
    );
}
