//! The grid view-model, against a real `hoard-server`.

use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use hoard_api::{
    CollectionId, CollectionItemsChange, FieldType, FieldValue, GridQuery, InviteRequest,
    ItemFieldSet, ItemFieldsChange, ItemId, ItemStateChange, ItemTagsChange, NewCollection,
    NewField, NewTag, Role, SmartQuery, TagChoice,
};
use hoard_core::api::{ApiClient, GridPlace, ThumbnailSize};
use hoard_core::grid::{
    EmptyKind, GridFailure, GridListener, GridModel, GridOrder, GridState, GridStatus, ItemKind,
    SortKind, SortValue, Tile,
};
use hoard_core::grid::{GridError, GridSearch, SearchAnswer};
use hoard_core::http::HttpMethod;
use hoard_core::http::testing::{At, GatedClient, HANG};
use hoard_core::libraries::HoardCore;
use hoard_core::listener::ListenerError;
use hoard_core::query::{MistakeKind, QueryState, TextUnits};
use hoard_core::secrets::MemorySecretStore;
use hoard_core::shell::{Place, ShellCollectionKind};

mod support;
use support::scratch::Scratch;
use support::{Counting, Harness};

const SOON: Duration = HANG;

struct Desktop {
    core: Arc<HoardCore>,
    open: Arc<std::sync::atomic::AtomicUsize>,
    urls: Arc<Mutex<Vec<String>>>,
    /// Holds the bundled client's requests and logs them.
    gate: Arc<GatedClient>,
    fail_once: Arc<Mutex<Option<String>>>,
    /// The streams opened and let go, in order, with the test's markers.
    events: Arc<Mutex<Vec<String>>>,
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
    let secrets = Arc::new(MemorySecretStore::new());
    let tap = Counting::new(&harness.socket);
    let (open, urls) = (tap.open.clone(), tap.urls.clone());
    let (gate, events) = (tap.gate.clone(), tap.events.clone());
    let fail_once = tap.fail_once.clone();
    let core = core_in(&dir, harness, &secrets, Some(tap)).await;
    Desktop {
        core,
        open,
        urls,
        gate,
        fail_once,
        events,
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
        #[allow(
            clippy::disallowed_methods,
            reason = "a poll: nothing announces the grid's state; the deadline above bounds it"
        )]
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
        #[allow(
            clippy::disallowed_methods,
            reason = "a poll: nothing announces that the tiles loaded; the deadline above bounds it"
        )]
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

    let top = desktop
        .core
        .grid(Place::Collections, 0, TextUnits::Utf8)
        .unwrap();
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
    let tag = desktop
        .core
        .grid(Place::Tag { id: parent.0 }, 0, TextUnits::Utf8)
        .unwrap();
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
    let leaf = desktop
        .core
        .grid(Place::Tag { id: cat.0 }, 0, TextUnits::Utf8)
        .unwrap();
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
    assert_eq!(kind("source"), SortKind::Text);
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
        #[allow(
            clippy::disallowed_methods,
            reason = "a poll: nothing announces that the tiles came in order; the deadline above bounds it"
        )]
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
        #[allow(
            clippy::disallowed_methods,
            reason = "a poll: nothing announces that the second grid's tiles loaded; SOON bounds it"
        )]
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

/// The requests the bundled client sent, each as `METHOD path`, not counting the opening
/// of the event stream.
fn sent(desktop: &Desktop) -> Vec<String> {
    let mut log = desktop.gate.log();
    log.retain(|request| request != "GET /api/events");
    log
}

/// Waits until the event stream is open. The server subscribes the stream before it
/// answers the head (`hoard-server/src/api/events.rs`), and `Counting` counts an open
/// only after the head, so an open stream is a subscribed one.
async fn wait_for_stream(desktop: &Desktop) {
    let deadline = tokio::time::Instant::now() + SOON;
    while desktop.open.load(Ordering::SeqCst) == 0 {
        assert!(
            tokio::time::Instant::now() < deadline,
            "the stream did not open"
        );
        #[allow(
            clippy::disallowed_methods,
            reason = "a poll: nothing announces that the stream opened; SOON bounds it"
        )]
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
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
        #[allow(
            clippy::disallowed_methods,
            reason = "a poll: nothing announces that the tile changed; SOON bounds it"
        )]
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert!(!grid.state().may_have_changed);
}

/// A grid of All with its first item's tile loaded, a grid of `place`, and a client of
/// another device, over a library with one item; the stream is open.
struct Notices {
    harness: Harness,
    desktop: Desktop,
    item: ItemId,
    all: Arc<GridModel>,
    other: Arc<GridModel>,
    admin: ApiClient,
    // The other device's core, for grids of its own.
    ada: Arc<HoardCore>,
}

async fn notices(place: Place) -> Notices {
    let harness = Harness::start().await;
    let item = harness.add_item().await;
    let desktop = desktop(&harness).await;
    let (ada, admin) = paired(&harness, "Ada", Role::Admin).await;
    let all = desktop.core.grid(Place::All, 0, TextUnits::Utf8).unwrap();
    let other = desktop.core.grid(place, 0, TextUnits::Utf8).unwrap();
    ready(&all).await;
    ready(&other).await;
    all.show(0, 1);
    loaded(&all, 0, 1).await;
    wait_for_stream(&desktop).await;
    Notices {
        harness,
        desktop,
        item,
        all,
        other,
        admin,
        ada,
    }
}

impl Notices {
    /// Shows that the grid of All took no notice of what another device did before:
    /// another device's change to its item, which it follows in place, comes after any
    /// notice it would have met, and a notice taken would still stand.
    async fn all_was_not_touched(&self, text: &str) {
        let version = self.all.state().tiles_version;
        title(&self.admin, self.item, text).await;
        until(&self.all, "a new tile version", |s| {
            s.tiles_version > version
        })
        .await;
        assert!(!self.all.state().may_have_changed);
    }

    /// How many reads of `place`'s items the bundled client has sent.
    fn reads_of(&self, place: &str) -> usize {
        let prefix = format!("GET /api/places/{place}/items");
        sent(&self.desktop)
            .iter()
            .filter(|request| request.starts_with(&prefix))
            .count()
    }

    /// Waits until the bundled client has sent `count` reads of `place`'s items.
    async fn was_read(&self, place: &str, count: usize) {
        let deadline = tokio::time::Instant::now() + SOON;
        loop {
            let reads = self.reads_of(place);
            if reads >= count {
                return;
            }
            assert!(
                tokio::time::Instant::now() < deadline,
                "{reads} reads of {place}, not {count}"
            );
            #[allow(
                clippy::disallowed_methods,
                reason = "a poll: nothing announces a request; SOON bounds it"
            )]
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }
}

#[tokio::test]
async fn a_tag_another_device_made_may_have_changed_the_tag_grids_and_this_devices_reloads_them() {
    let notices = notices(Place::Tags).await;
    notices
        .admin
        .make_tag(NewTag {
            name: "a".into(),
            parent: None,
        })
        .await
        .unwrap();
    until(&notices.other, "may_have_changed", |s| s.may_have_changed).await;
    notices.all_was_not_touched("Sentinel").await;

    notices
        .harness
        .owner()
        .make_tag(NewTag {
            name: "b".into(),
            parent: None,
        })
        .await
        .unwrap();
    let state = until(&notices.other, "both tags", |s| s.children_count == Some(2)).await;
    assert!(!state.may_have_changed);
}

#[tokio::test]
async fn a_collection_another_device_made_may_have_changed_the_collection_grids_and_this_devices_reloads_them()
 {
    let notices = notices(Place::Collections).await;
    make(&notices.admin, "a", None).await;
    until(&notices.other, "may_have_changed", |s| s.may_have_changed).await;
    notices.all_was_not_touched("Sentinel").await;

    make(&notices.harness.owner(), "b", None).await;
    let state = until(&notices.other, "both collections", |s| {
        s.children_count == Some(2)
    })
    .await;
    assert!(!state.may_have_changed);
}

#[tokio::test]
async fn the_counts_of_folder_tiles_follow_what_another_device_files_and_tags() {
    let harness = Harness::start().await;
    let owner = harness.owner();
    let item = harness.add_item().await;
    // A collection and a tag, each with a child; the item is in the outer ones.
    let outer = make(&owner, "Outer", None).await;
    let inner = make(&owner, "Inner", Some(outer)).await;
    add_to(&owner, outer, vec![item]).await;
    let tag = async |name: &str, parent| {
        let new = NewTag {
            name: name.into(),
            parent,
        };
        owner.make_tag(new).await.unwrap().id
    };
    let wide = tag("wide", None).await;
    let narrow = tag("narrow", Some(wide)).await;
    tag_item(&owner, item, wide).await;
    let desktop = desktop(&harness).await;
    let (_ada, admin) = paired(&harness, "Ada", Role::Admin).await;
    let grids = [
        (Place::Collections, 1),
        (Place::Collection { id: outer }, 0),
        (Place::Tags, 1),
        (Place::Tag { id: wide.0 }, 0),
    ]
    .map(|(place, before)| {
        let grid = desktop.core.grid(place, 0, TextUnits::Utf8).unwrap();
        (place, before, grid)
    });
    let child_count = |grid: &GridModel| match &grid.tiles(0, 1)[..] {
        [Tile::Child { child }] => child.item_count,
        _ => None,
    };
    for (place, before, grid) in &grids {
        ready(grid).await;
        grid.show(0, 2);
        loaded(grid, 0, 1).await;
        assert_eq!(child_count(grid), Some(*before), "{place:?}");
    }
    wait_for_stream(&desktop).await;

    // Into the children, and a second item into the outer ones.
    let second = harness.add_item().await;
    add_to(&admin, inner, vec![item]).await;
    tag_item(&admin, item, narrow).await;
    let counts = async |of: [usize; 2], count: u64| {
        for (place, _, grid) in of.map(|at| &grids[at]) {
            until(grid, "the count", |_| child_count(grid) == Some(count)).await;
            assert!(!grid.state().may_have_changed, "{place:?}");
        }
    };
    counts([1, 3], 1).await;
    add_to(&admin, outer, vec![second]).await;
    tag_item(&admin, second, wide).await;
    counts([0, 2], 2).await;
}

#[tokio::test]
async fn a_field_another_device_defined_may_have_changed_every_grid_and_this_devices_reloads_them()
{
    let notices = notices(Place::Inbox).await;
    let define = |key: &str| NewField {
        key: key.into(),
        name: key.to_uppercase(),
        r#type: FieldType::Text,
        choices: vec![],
    };
    notices.admin.define_field(define("mood")).await.unwrap();
    until(&notices.all, "may_have_changed", |s| s.may_have_changed).await;
    until(&notices.other, "may_have_changed", |s| s.may_have_changed).await;

    notices
        .harness
        .owner()
        .define_field(define("mode"))
        .await
        .unwrap();
    // The reload reads the fields again, with the new key among the orders offered.
    let state = until(&notices.all, "the new key", |s| {
        !s.may_have_changed && s.sortable.iter().any(|field| field.key == "mode")
    })
    .await;
    assert!(state.sortable.iter().any(|field| field.key == "mood"));
}

#[tokio::test]
async fn a_change_to_this_users_account_reloads_every_grid_when_this_device_made_it() {
    let notices = notices(Place::Trash).await;
    let owner = notices.harness.owner();
    let (all, trash) = (notices.reads_of("all"), notices.reads_of("trash"));
    // The sensitive switch of the owner's device, made as this device: the notice says
    // this device made it.
    owner
        .change_this_device(hoard_api::DeviceChange {
            shows_sensitive: Some(true),
            ..Default::default()
        })
        .await
        .unwrap();
    notices.was_read("all", all + 1).await;
    notices.was_read("trash", trash + 1).await;
}

#[tokio::test]
async fn a_change_to_this_users_account_made_on_another_device_may_have_changed_every_grid() {
    let notices = notices(Place::Trash).await;
    // Ada's own grids, on her device; the owner changes her account from theirs.
    let all = notices.ada.grid(Place::All, 0, TextUnits::Utf8).unwrap();
    let trash = notices.ada.grid(Place::Trash, 0, TextUnits::Utf8).unwrap();
    ready(&all).await;
    ready(&trash).await;
    let ada = notices
        .harness
        .owner()
        .users()
        .await
        .unwrap()
        .into_iter()
        .find(|user| user.name == "Ada")
        .unwrap();
    // Her stream may not be open yet, and a notice before it opens is not carried: the
    // change is made again until a grid has met one.
    let deadline = tokio::time::Instant::now() + SOON;
    let mut name = 0;
    while !(all.state().may_have_changed && trash.state().may_have_changed) {
        assert!(
            tokio::time::Instant::now() < deadline,
            "no grid of Ada's was told"
        );
        name += 1;
        notices
            .harness
            .owner()
            .change_user(
                ada.id,
                hoard_api::UserChange {
                    name: Some(format!("Ada {name}")),
                    ..Default::default()
                },
            )
            .await
            .unwrap();
        #[allow(
            clippy::disallowed_methods,
            reason = "a poll: nothing announces that the stream opened; the deadline above bounds it"
        )]
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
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

fn failed_for_want_of_an_answer(state: &GridState) -> bool {
    matches!(
        state.status,
        GridStatus::Failed {
            reason: GridFailure::NoAnswer,
            ..
        }
    )
}

#[tokio::test]
async fn a_grid_whose_first_read_got_no_answer_is_read_again_once_the_library_is_reached() {
    let mut harness = Harness::local_only(0).await;
    harness.add_item().await;
    let desktop = desktop(&harness).await;
    harness.pause().await;
    let grid = desktop.core.grid(Place::All, 0, TextUnits::Utf8).unwrap();
    until(&grid, "no answer", failed_for_want_of_an_answer).await;
    harness.resume().await;
    let state = ready(&grid).await;
    assert_eq!(state.item_count, Some(1));
}

#[tokio::test]
async fn a_search_whose_first_answer_got_none_is_read_again_once_the_library_is_reached() {
    let mut harness = Harness::local_only(0).await;
    let found = titled(&harness, "heron").await;
    titled(&harness, "egret").await;
    let desktop = desktop(&harness).await;
    let grid = desktop.core.grid(Place::All, 0, TextUnits::Utf8).unwrap();
    ready(&grid).await;
    wait_for_stream(&desktop).await;
    harness.pause().await;
    grid.set_search(search("title:heron", false)).unwrap();
    until(&grid, "no answer", failed_for_want_of_an_answer).await;
    harness.resume().await;
    shows(&grid, &[found]).await;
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
    // The stream's share of `one` is dropped later, on the core's runtime, so a marker
    // would not order after it. Sentinel: an item announced on the stream after the drop,
    // and the other grid noticing it (`may_have_changed`). It arrives over the stream, so the stream is still
    // open, and the log holds the one open and no release. Then a marker, so that the
    // release the last drop causes is told to come after it.
    drop(one);
    harness.add_item_announced().await;
    until(&two, "the change noticed", |s| s.may_have_changed).await;
    assert_eq!(*desktop.events.lock().unwrap(), ["open"]);
    desktop.events.lock().unwrap().push("marker".into());
    drop(two);
    let deadline = tokio::time::Instant::now() + SOON;
    while desktop.open.load(Ordering::SeqCst) != 0 {
        assert!(
            tokio::time::Instant::now() < deadline,
            "the stream stayed open"
        );
        #[allow(
            clippy::disallowed_methods,
            reason = "a poll: nothing announces that the stream closed; SOON bounds it"
        )]
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert_eq!(
        *desktop.events.lock().unwrap(),
        ["open", "marker", "release"]
    );
}

#[tokio::test]
async fn a_grid_dropped_with_a_read_out_starts_no_read_when_it_answers() {
    let harness = Harness::local_only(0).await;
    harness.add_item().await;
    let desktop = desktop(&harness).await;
    // The answer to the grid's read of the fields is held.
    let fields = desktop
        .gate
        .hold(HttpMethod::Get, "/api/fields", At::Answer);
    let grid = desktop.core.grid(Place::All, 0, TextUnits::Utf8).unwrap();
    fields.reached(1).await;
    // The first page is read once the fields answer.
    drop(grid);
    fields.open();
    fields.passed(1).await;
    // What is guaranteed: the drop set `stopped` before the answer was let go, and `run`
    // checks it after the answer and before starting anything, with no await between
    // (`grid/mod.rs`), so no request can follow the held answer. What is not: the request
    // below is the test's own, not the grid's task, so it is not ordered after a request
    // that task might still send; it is a look through the same client that makes a stray
    // request likely to show, not a proof.
    ApiClient::local(desktop.gate.clone())
        .fields()
        .await
        .unwrap();
    let log = sent(&desktop);
    let held = log.iter().position(|r| r == "GET /api/fields").unwrap();
    assert_eq!(
        log[held..],
        ["GET /api/fields", "GET /api/fields"],
        "{log:?}"
    );
}

#[tokio::test]
async fn a_grid_holding_an_item_already_moved_reloads_at_the_commands_answer() {
    let harness = Harness::local_only(0).await;
    let owner = harness.owner();
    let (first, second) = (harness.add_item().await, harness.add_item().await);
    let desktop = desktop(&harness).await;
    // No notice reaches the grid.
    let _opens = desktop.gate.hold_opens();
    let grid = desktop.core.grid(Place::All, 0, TextUnits::Utf8).unwrap();
    ready(&grid).await;
    grid.show(0, 2);
    loaded(&grid, 0, 2).await;
    let shell = desktop.core.shell();

    let trashed = ItemStateChange {
        trashed: Some(true),
        ..Default::default()
    };
    owner.change_item(first, trashed.clone()).await.unwrap();
    assert_eq!(shell.move_to_trash(first.to_string()).await, Ok(()));
    let state = until(&grid, "one item", |s| s.item_count == Some(1)).await;
    assert!(!state.may_have_changed);
    assert_eq!(item_id(&loaded(&grid, 0, 1).await[0]), second.to_string());

    // And one that is no more: the answer is that it is gone.
    owner.change_item(second, trashed).await.unwrap();
    owner.delete_item(second).await.unwrap();
    assert_eq!(
        shell.move_to_trash(second.to_string()).await,
        Err(hoard_core::shell::StateError::Gone)
    );
    until(&grid, "no item", |s| s.item_count == Some(0)).await;
}

// Search.

fn search(text: &str, everywhere: bool) -> Option<GridSearch> {
    Some(GridSearch {
        text: text.into(),
        everywhere,
    })
}

/// Adds an item titled `title`; its id is later than every id made before it.
async fn titled(harness: &Harness, title_text: &str) -> ItemId {
    let id = harness.add_item().await;
    title(&harness.owner(), id, title_text).await;
    id
}

async fn tag_item(owner: &ApiClient, item: ItemId, tag: hoard_api::TagId) {
    owner
        .change_item_tags(
            item,
            ItemTagsChange {
                add: vec![TagChoice::Id(tag)],
                remove: vec![],
            },
        )
        .await
        .unwrap();
}

async fn add_to(owner: &ApiClient, collection: i64, items: Vec<ItemId>) {
    owner
        .change_collection_items(
            CollectionId(collection),
            CollectionItemsChange {
                add: items,
                ..Default::default()
            },
        )
        .await
        .unwrap();
}

/// Waits until the grid shows exactly `expected`, in order, flat, and returns its state.
async fn shows(grid: &GridModel, expected: &[ItemId]) -> GridState {
    let ids: Vec<String> = expected.iter().map(ToString::to_string).collect();
    let deadline = tokio::time::Instant::now() + SOON;
    loop {
        let state = grid.state();
        grid.show(0, ids.len() as u64 + 2);
        let tiles = grid.tiles(0, ids.len() as u64 + 2);
        let found: Vec<String> = tiles
            .iter()
            .filter_map(|tile| match tile {
                Tile::Item { item } => Some(item.id.clone()),
                _ => None,
            })
            .collect();
        if state.children_count == Some(0)
            && state.item_count == Some(ids.len() as u64)
            && found == ids
            && tiles.len() == ids.len()
        {
            return state;
        }
        assert!(
            tokio::time::Instant::now() < deadline,
            "not showing {ids:?}; {found:?} in {state:?}"
        );
        #[allow(
            clippy::disallowed_methods,
            reason = "a poll: nothing announces that the grid shows the ids; the deadline above bounds it"
        )]
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

#[tokio::test]
async fn a_search_is_flat_newest_first_and_scoped_to_the_place_or_the_whole_library() {
    let harness = Harness::local_only(0).await;
    let owner = harness.owner();
    let in_hands = titled(&harness, "red in hands").await;
    let blue = titled(&harness, "blue in hands").await;
    let in_left = titled(&harness, "red in left").await;
    let elsewhere = titled(&harness, "red elsewhere").await;
    let hands = make(&owner, "Hands", None).await;
    let left = make(&owner, "Left", Some(hands)).await;
    add_to(&owner, hands, vec![in_hands, blue]).await;
    add_to(&owner, left, vec![in_left]).await;
    let tag = owner
        .make_tag(NewTag {
            name: "cats".into(),
            parent: None,
        })
        .await
        .unwrap()
        .id;
    tag_item(&owner, in_hands, tag).await;
    tag_item(&owner, elsewhere, tag).await;
    // Only `elsewhere` leaves the Inbox.
    owner
        .change_item(
            elsewhere,
            ItemStateChange {
                inbox: Some(false),
                ..Default::default()
            },
        )
        .await
        .unwrap();
    let desktop = desktop(&harness).await;

    // A collection: the items in it and beneath it.
    let grid = desktop
        .core
        .grid(Place::Collection { id: hands }, 0, TextUnits::Utf8)
        .unwrap();
    let state = ready(&grid).await;
    assert!(state.searchable && state.scoped_search);
    assert_eq!(state.children_count, Some(1));
    grid.set_search(search("title:red", false)).unwrap();
    let state = shows(&grid, &[in_left, in_hands]).await;
    assert_eq!(state.status, GridStatus::Ready);
    let view = state.search.unwrap();
    assert_eq!((view.text.as_str(), view.everywhere), ("title:red", false));
    assert_eq!(view.check.state, QueryState::Good);
    assert!(!state.own_order);
    assert_eq!(
        state.order,
        Some(GridOrder::Field {
            key: "added".into(),
            descending: true
        })
    );
    grid.set_search(search("title:red", true)).unwrap();
    shows(&grid, &[elsewhere, in_left, in_hands]).await;

    // A tag, and the Inbox.
    let tagged = desktop
        .core
        .grid(Place::Tag { id: tag.0 }, 0, TextUnits::Utf8)
        .unwrap();
    ready(&tagged).await;
    tagged.set_search(search("title:red", false)).unwrap();
    shows(&tagged, &[elsewhere, in_hands]).await;
    tagged.set_search(search("title:hands", true)).unwrap();
    shows(&tagged, &[blue, in_hands]).await;
    let inbox = desktop.core.grid(Place::Inbox, 0, TextUnits::Utf8).unwrap();
    ready(&inbox).await;
    assert!(inbox.state().scoped_search);
    inbox.set_search(search("title:red", false)).unwrap();
    shows(&inbox, &[in_left, in_hands]).await;
    inbox.set_search(search("title:red", true)).unwrap();
    shows(&inbox, &[elsewhere, in_left, in_hands]).await;

    // Everywhere in All and at the top levels, with no switch.
    for place in [Place::All, Place::Collections, Place::Tags] {
        let grid = desktop.core.grid(place, 0, TextUnits::Utf8).unwrap();
        let state = ready(&grid).await;
        assert!(state.searchable && !state.scoped_search, "{place:?}");
        grid.set_search(search("title:red", false)).unwrap();
        let state = shows(&grid, &[elsewhere, in_left, in_hands]).await;
        assert!(state.search.unwrap().everywhere, "{place:?}");
    }
}

#[tokio::test]
async fn a_search_in_a_smart_collection_finds_what_matches_both_queries() {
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
    let red_cat = titled(&harness, "red cat").await;
    let red = titled(&harness, "red thing").await;
    let cat = titled(&harness, "blue cat").await;
    tag_item(&owner, red_cat, tag).await;
    tag_item(&owner, cat, tag).await;
    let smart = owner
        .make_collection(NewCollection {
            name: "Cats".into(),
            parent: None,
            smart: Some(SmartQuery {
                query: "cats".into(),
                sort: None,
            }),
        })
        .await
        .unwrap()
        .id
        .0;
    let desktop = desktop(&harness).await;
    // Positions are UTF-16 code units here.
    let grid = desktop
        .core
        .grid(Place::Collection { id: smart }, 0, TextUnits::Utf16)
        .unwrap();
    ready(&grid).await;
    grid.set_search(search("title:red", false)).unwrap();
    shows(&grid, &[red_cat]).await;
    // A blank text adds nothing to the saved query.
    grid.set_search(search("  ", false)).unwrap();
    shows(&grid, &[cat, red_cat]).await;
    // Everywhere is the typed text alone.
    grid.set_search(search("title:red", true)).unwrap();
    shows(&grid, &[red, red_cat]).await;
    grid.set_search(search("title:red", false)).unwrap();
    shows(&grid, &[red_cat]).await;

    // A mistake against the library, in the typed text's own units.
    grid.set_search(search("title:é nokey:x", false)).unwrap();
    let state = until(&grid, "a wrong query", |s| {
        s.search
            .as_ref()
            .is_some_and(|v| v.check.state == QueryState::Wrong)
    })
    .await;
    let mistakes = state.search.unwrap().check.mistakes;
    assert_eq!(mistakes.len(), 1);
    assert_eq!(mistakes[0].reason, MistakeKind::UnknownKey);
    assert_eq!((mistakes[0].span.start, mistakes[0].span.end), (8, 15));
    // The last good result stays.
    shows(&grid, &[red_cat]).await;

    // A query that is over the server's bound only with the saved one.
    let long = "title:red ".repeat(409);
    grid.set_search(search(&long, false)).unwrap();
    let state = until(&grid, "a long query", |s| {
        s.search.as_ref().is_some_and(|v| {
            v.check
                .mistakes
                .iter()
                .any(|m| m.reason == MistakeKind::TooLong)
        })
    })
    .await;
    let check = state.search.unwrap().check;
    assert_eq!(check.state, QueryState::Wrong);
    assert_eq!(check.mistakes[0].span.end, long.len() as u32);
    shows(&grid, &[red_cat]).await;
}

#[tokio::test]
async fn the_trash_offers_no_search() {
    let harness = Harness::local_only(0).await;
    let desktop = desktop(&harness).await;
    let grid = desktop.core.grid(Place::Trash, 0, TextUnits::Utf8).unwrap();
    let state = ready(&grid).await;
    assert!(!state.searchable);
    assert_eq!(
        grid.set_search(search("title:red", false)),
        Err(GridError::SearchNotOffered)
    );
    assert_eq!(grid.state().search, None);
    assert_eq!(grid.set_search(None), Ok(()));
}

#[tokio::test]
async fn an_incomplete_or_wrong_query_leaves_the_last_good_result_as_it_was() {
    let harness = Harness::local_only(0).await;
    let red_a = titled(&harness, "red a").await;
    let red_b = titled(&harness, "red b").await;
    titled(&harness, "blue").await;
    let desktop = desktop(&harness).await;
    let grid = desktop.core.grid(Place::All, 0, TextUnits::Utf8).unwrap();
    ready(&grid).await;
    grid.set_search(search("title:red", false)).unwrap();
    let before = shows(&grid, &[red_b, red_a]).await;

    grid.set_search(search("\"red", false)).unwrap();
    let state = grid.state();
    let check = state.search.clone().unwrap().check;
    assert_eq!(check.state, QueryState::Incomplete);
    assert_eq!(check.mistakes[0].reason, MistakeKind::UnterminatedString);
    assert_eq!(
        (state.item_count, state.children_count, state.tiles_version),
        (
            before.item_count,
            before.children_count,
            before.tiles_version
        )
    );

    // The server refuses this one.
    grid.set_search(search("rating:>x", false)).unwrap();
    let state = until(&grid, "a wrong query", |s| {
        s.search
            .as_ref()
            .is_some_and(|v| v.check.state == QueryState::Wrong)
    })
    .await;
    assert_eq!(
        state.search.unwrap().check.mistakes[0].reason,
        MistakeKind::NotAValue
    );
    let after = shows(&grid, &[red_b, red_a]).await;
    assert_eq!(after.tiles_version, before.tiles_version);

    // A good one again.
    grid.set_search(search("title:blue", false)).unwrap();
    until(&grid, "the new result", |s| {
        s.search.as_ref().is_some_and(|v| {
            v.check.state == QueryState::Good && s.tiles_version > before.tiles_version
        })
    })
    .await;
}

#[tokio::test]
async fn a_search_with_no_matches_is_empty_and_says_whether_it_was_scoped() {
    let harness = Harness::local_only(0).await;
    let owner = harness.owner();
    let item = titled(&harness, "red").await;
    let hands = make(&owner, "Hands", None).await;
    add_to(&owner, hands, vec![item]).await;
    let desktop = desktop(&harness).await;
    let grid = desktop
        .core
        .grid(Place::Collection { id: hands }, 0, TextUnits::Utf8)
        .unwrap();
    ready(&grid).await;
    grid.set_search(search("title:zzz", false)).unwrap();
    let state = until(&grid, "no matches", |s| {
        matches!(
            s.status,
            GridStatus::Empty {
                kind: EmptyKind::NoMatches { .. }
            }
        )
    })
    .await;
    assert_eq!(
        state.status,
        GridStatus::Empty {
            kind: EmptyKind::NoMatches { scoped: true }
        }
    );
    assert_eq!((state.item_count, state.children_count), (Some(0), Some(0)));
    grid.set_search(search("title:zzz", true)).unwrap();
    until(&grid, "no matches everywhere", |s| {
        s.status
            == GridStatus::Empty {
                kind: EmptyKind::NoMatches { scoped: false },
            }
    })
    .await;
    // And a search that finds something again is not empty.
    grid.set_search(search("title:red", false)).unwrap();
    shows(&grid, &[item]).await;
}

#[tokio::test]
async fn a_searchs_order_lasts_for_the_search_and_ending_it_shows_the_place_in_its_kept_order() {
    let harness = Harness::local_only(0).await;
    let owner = harness.owner();
    let a = titled(&harness, "red a").await;
    let c = titled(&harness, "red c").await;
    let b = titled(&harness, "red b").await;
    let hands = make(&owner, "Hands", None).await;
    let inner = make(&owner, "Inner", Some(hands)).await;
    add_to(&owner, hands, vec![a, c, b]).await;
    let desktop = desktop(&harness).await;
    let grid = desktop
        .core
        .grid(Place::Collection { id: hands }, 0, TextUnits::Utf8)
        .unwrap();
    ready(&grid).await;
    let by_title = |descending| GridOrder::Field {
        key: "title".into(),
        descending,
    };
    grid.set_order(by_title(true)).unwrap();
    let kept = std::fs::read_to_string(desktop.dir.path().join("device/kept.json")).unwrap();

    grid.set_search(search("title:red", false)).unwrap();
    shows(&grid, &[b, c, a]).await;
    assert!(!grid.state().own_order && !grid.state().trashed_order);
    assert_eq!(
        grid.set_order(GridOrder::Collection),
        Err(GridError::OrderNotOffered)
    );
    assert_eq!(
        grid.set_order(GridOrder::Trashed { descending: false }),
        Err(GridError::OrderNotOffered)
    );
    grid.set_order(by_title(false)).unwrap();
    let state = until(&grid, "the new order", |s| s.order == Some(by_title(false))).await;
    assert_eq!(state.order, Some(by_title(false)));
    shows(&grid, &[a, b, c]).await;
    grid.set_order(GridOrder::Random { seed: 3 }).unwrap();
    until(&grid, "random", |s| {
        s.order == Some(GridOrder::Random { seed: 3 })
    })
    .await;
    // Nothing of it was kept.
    let now = std::fs::read_to_string(desktop.dir.path().join("device/kept.json")).unwrap();
    assert_eq!(now, kept);

    // A new search starts newest added first again.
    grid.set_search(None).unwrap();
    assert_eq!(grid.state().search, None);
    let state = until(&grid, "the place again", |s| {
        s.children_count == Some(1)
            && s.order == Some(by_title(true))
            && s.status == GridStatus::Ready
    })
    .await;
    assert!(state.own_order);
    grid.show(0, 4);
    let tiles = loaded(&grid, 0, 4).await;
    assert!(matches!(&tiles[0], Tile::Child { child } if child.id == inner));
    assert_eq!(
        tiles[1..].iter().map(item_id).collect::<Vec<_>>(),
        [c, b, a].map(|id| id.to_string())
    );
    grid.set_search(search("title:red", false)).unwrap();
    shows(&grid, &[b, c, a]).await;
    assert_eq!(
        grid.state().order,
        Some(GridOrder::Field {
            key: "added".into(),
            descending: true
        })
    );
}

#[tokio::test]
async fn recent_searches_are_kept_per_library_newest_first_ten_at_most_and_each_text_once() {
    let harness = Harness::local_only(0).await;
    let owner = harness.owner();
    let item = titled(&harness, "red").await;
    let hands = make(&owner, "Hands", None).await;
    add_to(&owner, hands, vec![item]).await;
    let desktop = desktop(&harness).await;
    let all = desktop.core.grid(Place::All, 0, TextUnits::Utf8).unwrap();
    ready(&all).await;
    assert!(all.recent_searches().is_empty());
    // Nothing is kept with no search, or one that is not good.
    all.keep_search().unwrap();
    all.set_search(search("\"red", false)).unwrap();
    all.keep_search().unwrap();
    assert!(all.recent_searches().is_empty());

    for n in 0..11 {
        all.set_search(search(&format!("title:red{n}"), false))
            .unwrap();
        all.keep_search().unwrap();
    }
    let hands_grid = desktop
        .core
        .grid(Place::Collection { id: hands }, 0, TextUnits::Utf8)
        .unwrap();
    ready(&hands_grid).await;
    hands_grid.set_search(search("title:red4", false)).unwrap();
    hands_grid.keep_search().unwrap();
    // Read by any grid of the library.
    let recent = all.recent_searches();
    assert_eq!(recent, hands_grid.recent_searches());
    assert_eq!(recent.len(), 10);
    assert_eq!(recent[0].text, "title:red4");
    assert_eq!(recent[0].place, Place::Collection { id: hands });
    assert!(!recent[0].everywhere);
    assert_eq!(recent[1].text, "title:red10");
    assert_eq!(recent[1].place, Place::All);
    assert!(recent[1].everywhere);
    assert_eq!(recent.iter().filter(|r| r.text == "title:red4").count(), 1);
    assert_eq!(recent[9].text, "title:red1");

    // After a new core on the same store.
    drop((all, hands_grid));
    let again = core_in(
        &desktop.dir,
        &harness,
        &desktop.secrets,
        Some(Counting::new(&harness.socket)),
    )
    .await;
    let grid = again.grid(Place::Inbox, 0, TextUnits::Utf8).unwrap();
    assert_eq!(grid.recent_searches(), recent);
    grid.forget_searches().unwrap();
    assert!(grid.recent_searches().is_empty());
    let third = core_in(
        &desktop.dir,
        &harness,
        &desktop.secrets,
        Some(Counting::new(&harness.socket)),
    )
    .await;
    assert!(
        third
            .grid(Place::All, 0, TextUnits::Utf8)
            .unwrap()
            .recent_searches()
            .is_empty()
    );
}

#[tokio::test]
async fn another_librarys_recent_searches_are_its_own() {
    let harness = Harness::local_only(0).await;
    let other = Harness::start().await;
    titled(&harness, "red").await;
    let desktop = desktop(&harness).await;
    let first = desktop.core.grid(Place::All, 0, TextUnits::Utf8).unwrap();
    ready(&first).await;
    first.set_search(search("title:red", false)).unwrap();
    first.keep_search().unwrap();
    let first_id = desktop.core.state().active.unwrap();

    let link = other
        .owner()
        .invite(InviteRequest {
            name: "Phone".into(),
            role: Role::Editor,
        })
        .await
        .unwrap()
        .link;
    desktop.core.pair(link, "Laptop".into()).await.unwrap();
    assert_ne!(desktop.core.state().active.unwrap(), first_id);
    let second = desktop.core.grid(Place::All, 0, TextUnits::Utf8).unwrap();
    assert!(second.recent_searches().is_empty());
    second.set_search(search("title:blue", false)).unwrap();
    second.keep_search().unwrap();
    assert_eq!(second.recent_searches().len(), 1);
    assert_eq!(first.recent_searches().len(), 1);
    assert_eq!(first.recent_searches()[0].text, "title:red");
    other.stop().await;
}

#[tokio::test]
async fn a_smart_collection_with_no_saved_query_searches_the_typed_text_alone() {
    let harness = Harness::local_only(0).await;
    let owner = harness.owner();
    let red = titled(&harness, "red").await;
    titled(&harness, "blue").await;
    let smart = owner
        .make_collection(NewCollection {
            name: "Everything".into(),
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
    let grid = desktop
        .core
        .grid(Place::Collection { id: smart }, 0, TextUnits::Utf8)
        .unwrap();
    ready(&grid).await;
    grid.set_search(search("title:red", false)).unwrap();
    shows(&grid, &[red]).await;
    grid.set_search(search("title:red nokey:x", false)).unwrap();
    let state = until(&grid, "a wrong query", |s| {
        s.search
            .as_ref()
            .is_some_and(|v| v.check.state == QueryState::Wrong)
    })
    .await;
    let span = state.search.unwrap().check.mistakes[0].span;
    assert_eq!((span.start, span.end), (10, 17));
}

#[tokio::test]
async fn a_search_over_a_place_already_read_costs_one_request_and_is_empty_at_once() {
    let harness = Harness::local_only(0).await;
    let owner = harness.owner();
    let item = titled(&harness, "red").await;
    let hands = make(&owner, "Hands", None).await;
    add_to(&owner, hands, vec![item]).await;
    let desktop = desktop(&harness).await;
    let grid = desktop
        .core
        .grid(Place::Collection { id: hands }, 0, TextUnits::Utf8)
        .unwrap();
    ready(&grid).await;
    grid.show(0, 4);
    loaded(&grid, 0, 1).await;
    let before = sent(&desktop).len();
    grid.set_search(search("title:none", false)).unwrap();
    let state = until(&grid, "no matches", |s| {
        matches!(
            s.status,
            GridStatus::Empty {
                kind: EmptyKind::NoMatches { .. }
            }
        )
    })
    .await;
    assert_eq!(state.item_count, Some(0));
    // Not a proof, a look: the request below is the test's own, so it is not ordered after
    // a request the grid's task might send once the state is told (`pump` spawns the
    // reads after the change that announces it). What the search is known to send is
    // before that state; a further read would be seen here only if it was quicker than
    // this round trip.
    ApiClient::local(desktop.gate.clone())
        .fields()
        .await
        .unwrap();
    let urls = sent(&desktop)[before..].to_vec();
    assert_eq!(urls.len(), 2, "{urls:?}");
    assert!(urls[0].starts_with("GET /api/search"), "{urls:?}");
}

// A kept order the place refuses, and what is forgotten.

fn kept(desktop: &Desktop) -> String {
    std::fs::read_to_string(desktop.dir.path().join("device/kept.json")).unwrap_or_default()
}

/// Waits until `kept.json` satisfies `ok`: it is written after the state that brings it.
async fn until_kept(desktop: &Desktop, what: &str, ok: impl Fn(&str) -> bool) {
    let deadline = tokio::time::Instant::now() + SOON;
    loop {
        let text = kept(desktop);
        if ok(&text) {
            return;
        }
        assert!(
            tokio::time::Instant::now() < deadline,
            "kept.json has no {what}: {text}"
        );
        #[allow(
            clippy::disallowed_methods,
            reason = "a poll: nothing announces a save; the deadline above bounds it"
        )]
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

/// Notes each state that says the grid failed.
#[derive(Default)]
struct Failures(Mutex<Vec<GridStatus>>);

impl GridListener for Failures {
    fn on_change(&self, state: GridState) -> Result<(), ListenerError> {
        if matches!(state.status, GridStatus::Failed { .. }) {
            self.0.lock().unwrap().push(state.status);
        }
        Ok(())
    }
}

async fn text_field(owner: &ApiClient, key: &str) -> hoard_api::FieldId {
    owner
        .define_field(NewField {
            key: key.into(),
            name: key.into(),
            r#type: FieldType::Text,
            choices: vec![],
        })
        .await
        .unwrap()
        .id
}

fn by(key: &str) -> GridOrder {
    GridOrder::Field {
        key: key.into(),
        descending: false,
    }
}

/// Another core on the store of `desktop`.
async fn restarted(desktop: &Desktop, harness: &Harness) -> Arc<HoardCore> {
    core_in(
        &desktop.dir,
        harness,
        &desktop.secrets,
        Some(Counting::new(&harness.socket)),
    )
    .await
}

/// Waits until the grid shows its items in the order `order`, and returns the tiles.
async fn in_order(grid: &GridModel, order: &GridOrder, count: u64) -> Vec<Tile> {
    until(grid, "the order", |s| {
        s.status == GridStatus::Ready && s.order.as_ref() == Some(order)
    })
    .await;
    grid.show(0, count);
    loaded(grid, 0, count).await
}

fn newest_first() -> GridOrder {
    GridOrder::Field {
        key: "added".into(),
        descending: true,
    }
}

#[tokio::test]
async fn a_kept_order_on_a_deleted_field_falls_back_to_the_default_and_is_forgotten() {
    let harness = Harness::local_only(0).await;
    let owner = harness.owner();
    let (one, two) = (harness.add_item().await, harness.add_item().await);
    let field = text_field(&owner, "mood").await;
    let desktop = desktop(&harness).await;
    let grid = desktop.core.grid(Place::All, 0, TextUnits::Utf8).unwrap();
    ready(&grid).await;
    grid.set_order(by("mood")).unwrap();
    ready(&grid).await;
    grid.show(0, 2);
    loaded(&grid, 0, 2).await;
    assert!(kept(&desktop).contains("mood"));
    drop(grid);
    owner.delete_field(field).await.unwrap();

    let core = restarted(&desktop, &harness).await;
    let grid = core.grid(Place::All, 0, TextUnits::Utf8).unwrap();
    assert_eq!(grid.state().order, Some(by("mood")));
    let failures = Arc::new(Failures::default());
    grid.watch(failures.clone());
    let tiles = in_order(&grid, &newest_first(), 2).await;
    assert_eq!(
        tiles.iter().map(item_id).collect::<Vec<_>>(),
        [two, one].map(|id| id.to_string())
    );
    assert!(failures.0.lock().unwrap().is_empty());
    until_kept(&desktop, "no order", |text| !text.contains("mood")).await;
    let core = restarted(&desktop, &harness).await;
    let grid = core.grid(Place::All, 0, TextUnits::Utf8).unwrap();
    assert_eq!(grid.state().order, None);
}

#[tokio::test]
async fn an_order_that_worked_falls_back_when_it_is_refused_later() {
    let harness = Harness::local_only(0).await;
    let owner = harness.owner();
    harness.add_item().await;
    let field = text_field(&owner, "mood").await;
    let desktop = desktop(&harness).await;
    let grid = desktop.core.grid(Place::All, 0, TextUnits::Utf8).unwrap();
    ready(&grid).await;
    grid.set_order(by("mood")).unwrap();
    in_order(&grid, &by("mood"), 1).await;
    owner.delete_field(field).await.unwrap();
    grid.reload();
    in_order(&grid, &newest_first(), 1).await;
    until_kept(&desktop, "no order", |text| !text.contains("mood")).await;
}

#[tokio::test]
async fn a_collection_that_is_smart_with_the_collections_order_kept_shows_its_own_default() {
    let harness = Harness::local_only(0).await;
    let owner = harness.owner();
    harness.add_item().await;
    let regular = make(&owner, "Regular", None).await;
    let smart = owner
        .make_collection(NewCollection {
            name: "Everything".into(),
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
    let grid = desktop
        .core
        .grid(Place::Collection { id: regular }, 0, TextUnits::Utf8)
        .unwrap();
    ready(&grid).await;
    grid.set_order(GridOrder::Collection).unwrap();
    drop(grid);
    // No request makes a regular collection smart, so the file says it of the smart one.
    let path = desktop.dir.path().join("device/kept.json");
    let text = kept(&desktop).replace(
        &format!("collection:{regular}\""),
        &format!("collection:{smart}\""),
    );
    std::fs::write(&path, text).unwrap();

    let core = restarted(&desktop, &harness).await;
    let grid = core
        .grid(Place::Collection { id: smart }, 0, TextUnits::Utf8)
        .unwrap();
    assert_eq!(grid.state().order, Some(GridOrder::Collection));
    let failures = Arc::new(Failures::default());
    grid.watch(failures.clone());
    in_order(&grid, &newest_first(), 1).await;
    assert!(failures.0.lock().unwrap().is_empty());
    until_kept(&desktop, "no order", |text| {
        !text.contains(&format!("collection:{smart}"))
    })
    .await;
}

#[tokio::test]
async fn a_kept_order_stays_while_the_server_is_down() {
    let mut harness = Harness::local_only(0).await;
    harness.add_item().await;
    let desktop = desktop(&harness).await;
    let grid = desktop.core.grid(Place::All, 0, TextUnits::Utf8).unwrap();
    ready(&grid).await;
    grid.set_order(by("title")).unwrap();
    drop(grid);
    harness.pause().await;
    let grid = desktop.core.grid(Place::All, 0, TextUnits::Utf8).unwrap();
    until(&grid, "a failure", |s| {
        matches!(s.status, GridStatus::Failed { .. })
    })
    .await;
    assert_eq!(grid.state().order, Some(by("title")));
    assert!(kept(&desktop).contains("title:asc"));
}

#[tokio::test]
async fn an_order_just_set_and_refused_fails_the_grid() {
    let harness = Harness::local_only(0).await;
    let owner = harness.owner();
    harness.add_item().await;
    let field = text_field(&owner, "mood").await;
    let desktop = desktop(&harness).await;
    let grid = desktop.core.grid(Place::All, 0, TextUnits::Utf8).unwrap();
    until(&grid, "the field offered", |s| {
        s.status == GridStatus::Ready && s.sortable.iter().any(|f| f.key == "mood")
    })
    .await;
    wait_for_stream(&desktop).await;
    // The deletion's notice has this device's grid read the fields again. That read is
    // held until the order is set: once it answered, the order would not be offered.
    let fields = desktop.gate.hold(HttpMethod::Get, "/api/fields", At::Send);
    owner.delete_field(field).await.unwrap();
    fields.reached(1).await;
    grid.set_order(by("mood")).unwrap();
    fields.open();
    let state = until(&grid, "a failure", |s| {
        matches!(s.status, GridStatus::Failed { .. })
    })
    .await;
    assert!(matches!(
        state.status,
        GridStatus::Failed {
            reason: GridFailure::Refused { status: 400, .. },
            ..
        }
    ));
    assert!(kept(&desktop).contains("mood"));
}

#[tokio::test]
async fn a_collection_found_gone_has_its_order_forgotten_and_keeps_its_recent_searches() {
    let harness = Harness::local_only(0).await;
    let owner = harness.owner();
    let doomed = make(&owner, "Doomed", None).await;
    let desktop = desktop(&harness).await;
    let grid = desktop
        .core
        .grid(Place::Collection { id: doomed }, 0, TextUnits::Utf8)
        .unwrap();
    ready(&grid).await;
    grid.set_order(by("title")).unwrap();
    grid.set_search(search("title:red", false)).unwrap();
    grid.keep_search().unwrap();
    grid.set_search(None).unwrap();
    ready(&grid).await;
    assert!(kept(&desktop).contains("title:asc"));

    owner.delete_collection(CollectionId(doomed)).await.unwrap();
    grid.reload();
    until(&grid, "gone", |s| {
        matches!(
            s.status,
            GridStatus::Failed {
                reason: GridFailure::Gone,
                ..
            }
        )
    })
    .await;
    until_kept(&desktop, "no order", |text| !text.contains("title:asc")).await;
    assert_eq!(grid.recent_searches()[0].text, "title:red");
}

#[tokio::test]
async fn a_new_order_reads_the_lists_alone_unless_the_grid_failed_or_may_have_changed() {
    let mut harness = Harness::local_only(0).await;
    let owner = harness.owner();
    let item = harness.add_item().await;
    let hands = make(&owner, "Hands", None).await;
    add_to(&owner, hands, vec![item]).await;
    let desktop = desktop(&harness).await;
    let grid = desktop
        .core
        .grid(Place::Collection { id: hands }, 0, TextUnits::Utf8)
        .unwrap();
    ready(&grid).await;
    wait_for_stream(&desktop).await;
    let info = format!("GET /api/collections/{hands}");
    let reads = |from: usize, what: &str| {
        sent(&desktop)[from..]
            .iter()
            .filter(|request| *request == what)
            .count()
    };

    let before = sent(&desktop).len();
    grid.set_order(by("title")).unwrap();
    in_order(&grid, &by("title"), 1).await;
    assert_eq!(reads(before, &info), 0, "{:?}", sent(&desktop));
    assert_eq!(reads(before, "GET /api/fields"), 0, "{:?}", sent(&desktop));

    // Another device adds an item: the grid may have changed.
    harness.add_item_announced().await;
    until(&grid, "may_have_changed", |s| s.may_have_changed).await;
    let before = sent(&desktop).len();
    grid.set_order(by("size")).unwrap();
    in_order(&grid, &by("size"), 1).await;
    assert_eq!(reads(before, &info), 1, "{:?}", sent(&desktop));
    assert_eq!(reads(before, "GET /api/fields"), 1, "{:?}", sent(&desktop));

    harness.pause().await;
    grid.reload();
    until(&grid, "a failure", |s| {
        matches!(s.status, GridStatus::Failed { .. })
    })
    .await;
    harness.resume().await;
    let before = sent(&desktop).len();
    grid.set_order(by("title")).unwrap();
    in_order(&grid, &by("title"), 1).await;
    assert_eq!(reads(before, &info), 1, "{:?}", sent(&desktop));
    assert_eq!(reads(before, "GET /api/fields"), 1, "{:?}", sent(&desktop));
}

#[tokio::test]
async fn a_search_kept_at_once_and_then_refused_is_dropped() {
    let harness = Harness::local_only(0).await;
    harness.add_item().await;
    let desktop = desktop(&harness).await;
    let grid = desktop.core.grid(Place::All, 0, TextUnits::Utf8).unwrap();
    ready(&grid).await;
    let gate = desktop.gate.hold(HttpMethod::Get, "/api/search", At::Send);
    grid.set_search(search("rating:>x", false)).unwrap();
    grid.keep_search().unwrap();
    assert_eq!(grid.recent_searches()[0].text, "rating:>x");
    gate.open();
    until(&grid, "a wrong query", |s| {
        s.search
            .as_ref()
            .is_some_and(|v| v.check.state == QueryState::Wrong)
    })
    .await;
    until_kept(&desktop, "no search", |text| !text.contains("rating:>x")).await;
    assert!(grid.recent_searches().is_empty());
}

#[tokio::test]
async fn a_search_kept_whose_read_got_no_answer_stays() {
    let mut harness = Harness::local_only(0).await;
    harness.add_item().await;
    let desktop = desktop(&harness).await;
    let grid = desktop.core.grid(Place::All, 0, TextUnits::Utf8).unwrap();
    ready(&grid).await;
    harness.pause().await;
    grid.set_search(search("title:red", false)).unwrap();
    grid.keep_search().unwrap();
    until(&grid, "a failure", |s| {
        matches!(s.status, GridStatus::Failed { .. })
    })
    .await;
    assert_eq!(grid.recent_searches()[0].text, "title:red");
}

/// Waits until the recent searches of `grid`'s library satisfy `ok`.
async fn until_recent(grid: &GridModel, what: &str, ok: impl Fn(&[String]) -> bool) {
    let deadline = tokio::time::Instant::now() + SOON;
    loop {
        let texts: Vec<String> = grid.recent_searches().into_iter().map(|s| s.text).collect();
        if ok(&texts) {
            return;
        }
        assert!(
            tokio::time::Instant::now() < deadline,
            "no recent searches with {what}: {texts:?}"
        );
        #[allow(
            clippy::disallowed_methods,
            reason = "a poll: nothing announces the recent searches; the deadline above bounds it"
        )]
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

#[tokio::test]
async fn a_new_order_after_the_fields_could_not_be_read_reads_them_again() {
    let harness = Harness::local_only(0).await;
    let owner = harness.owner();
    harness.add_item().await;
    text_field(&owner, "mood").await;
    let desktop = desktop(&harness).await;
    *desktop.fail_once.lock().unwrap() = Some("/api/fields".into());
    let grid = desktop.core.grid(Place::All, 0, TextUnits::Utf8).unwrap();
    let state = ready(&grid).await;
    assert!(!state.sortable.iter().any(|f| f.key == "mood"));
    grid.set_order(by("title")).unwrap();
    until(&grid, "the field offered", |s| {
        s.sortable.iter().any(|f| f.key == "mood")
    })
    .await;
}

#[tokio::test]
async fn a_search_refused_after_it_was_left_is_dropped_from_the_recent_ones() {
    let harness = Harness::local_only(0).await;
    harness.add_item().await;
    let desktop = desktop(&harness).await;
    let grid = desktop.core.grid(Place::All, 0, TextUnits::Utf8).unwrap();
    ready(&grid).await;
    let gate = desktop.gate.hold(HttpMethod::Get, "/api/search", At::Send);
    grid.set_search(search("rating:>x", false)).unwrap();
    grid.keep_search().unwrap();
    gate.reached(1).await;
    grid.set_search(None).unwrap();
    gate.open();
    until_recent(&grid, "none", <[String]>::is_empty).await;
}

#[tokio::test]
async fn a_search_refused_after_its_grid_is_gone_is_dropped_from_the_recent_ones() {
    let harness = Harness::local_only(0).await;
    harness.add_item().await;
    let desktop = desktop(&harness).await;
    let grid = desktop.core.grid(Place::All, 0, TextUnits::Utf8).unwrap();
    ready(&grid).await;
    let other = desktop.core.grid(Place::Inbox, 0, TextUnits::Utf8).unwrap();
    let gate = desktop.gate.hold(HttpMethod::Get, "/api/search", At::Send);
    grid.set_search(search("rating:>x", false)).unwrap();
    grid.keep_search().unwrap();
    gate.reached(1).await;
    drop(grid);
    gate.open();
    until_recent(&other, "none", <[String]>::is_empty).await;
}

#[tokio::test]
async fn a_search_too_long_to_send_that_was_kept_is_dropped() {
    let harness = Harness::local_only(0).await;
    let owner = harness.owner();
    let smart = owner
        .make_collection(NewCollection {
            name: "Everything".into(),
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
    // Held until the search is kept: it waits for the collection to be read.
    let path = format!("/api/collections/{smart}");
    let gate = desktop.gate.hold(HttpMethod::Get, &path, At::Send);
    let grid = desktop
        .core
        .grid(Place::Collection { id: smart }, 0, TextUnits::Utf8)
        .unwrap();
    grid.set_search(search(&"a".repeat(4097), false)).unwrap();
    grid.keep_search().unwrap();
    assert_eq!(grid.recent_searches().len(), 1);
    gate.open();
    until_recent(&grid, "none", <[String]>::is_empty).await;
}

/// Keeps an order on a field of All, deletes the field, and returns a core that starts
/// in that order.
async fn with_a_stale_order(desktop: &Desktop, harness: &Harness) -> Arc<HoardCore> {
    let owner = harness.owner();
    let field = text_field(&owner, "mood").await;
    let grid = desktop.core.grid(Place::All, 0, TextUnits::Utf8).unwrap();
    ready(&grid).await;
    until(&grid, "the field offered", |s| {
        s.sortable.iter().any(|f| f.key == "mood")
    })
    .await;
    grid.set_order(by("mood")).unwrap();
    // Gone before the field is, so that it does not meet the refusal itself.
    drop(grid);
    owner.delete_field(field).await.unwrap();
    restarted(desktop, harness).await
}

#[tokio::test]
async fn a_searchs_failure_stays_when_the_places_order_is_refused_under_it() {
    let harness = Harness::local_only(0).await;
    harness.add_item().await;
    let desktop = desktop(&harness).await;
    with_a_stale_order(&desktop, &harness).await;

    let tap = Counting::new(&harness.socket);
    let (gate, fail_once) = (tap.gate.clone(), tap.fail_once.clone());
    // The stream never opens: a search that got no answer is read again as it connects.
    gate.hold_opens();
    let core = core_in(&desktop.dir, &harness, &desktop.secrets, Some(tap)).await;
    let items = gate.hold(HttpMethod::Get, "/api/places/all/items", At::Send);
    let grid = core.grid(Place::All, 0, TextUnits::Utf8).unwrap();
    items.reached(1).await;
    *fail_once.lock().unwrap() = Some("/api/search".into());
    grid.set_search(search("title:red", false)).unwrap();
    until(&grid, "a failed search", |s| {
        matches!(s.status, GridStatus::Failed { .. })
    })
    .await;
    items.open();
    // The refusal has been met once the kept order is forgotten.
    let deadline = tokio::time::Instant::now() + SOON;
    while kept(&desktop).contains("mood") {
        assert!(tokio::time::Instant::now() < deadline, "not forgotten");
        #[allow(
            clippy::disallowed_methods,
            reason = "a poll: nothing announces a save; the deadline above bounds it"
        )]
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    let state = grid.state();
    assert!(
        matches!(state.status, GridStatus::Failed { .. }),
        "{state:?}"
    );
    assert_eq!(state.search.unwrap().answer, SearchAnswer::Failed);
    grid.set_search(None).unwrap();
    in_order(&grid, &newest_first(), 1).await;
}

#[tokio::test]
async fn an_order_another_grid_kept_while_the_refused_read_was_out_stays() {
    let harness = Harness::local_only(0).await;
    harness.add_item().await;
    let desktop = desktop(&harness).await;
    with_a_stale_order(&desktop, &harness).await;
    let tap = Counting::new(&harness.socket);
    let gate = tap.gate.clone();
    let core = core_in(&desktop.dir, &harness, &desktop.secrets, Some(tap)).await;
    let items = gate.hold(HttpMethod::Get, "/api/places/all/items", At::Send);
    let first = core.grid(Place::All, 0, TextUnits::Utf8).unwrap();
    assert_eq!(first.state().order, Some(by("mood")));
    items.reached(1).await;
    let second = core.grid(Place::All, 0, TextUnits::Utf8).unwrap();
    second.set_order(by("title")).unwrap();
    items.open();
    in_order(&first, &newest_first(), 1).await;
    // The fallback's save began before the reads it started could answer; reading the
    // recent searches takes the same lock, so it waits for a save still being written.
    // Not a proof, a look: nothing announces the save.
    first.recent_searches();
    assert!(kept(&desktop).contains("title:asc"), "{}", kept(&desktop));
}

#[tokio::test]
async fn a_tag_found_gone_has_its_order_forgotten() {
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
    let desktop = desktop(&harness).await;
    let grid = desktop
        .core
        .grid(Place::Tag { id: tag.0 }, 0, TextUnits::Utf8)
        .unwrap();
    ready(&grid).await;
    grid.set_order(by("title")).unwrap();
    assert!(kept(&desktop).contains("title:asc"));
    owner.delete_tag(tag).await.unwrap();
    grid.reload();
    until(&grid, "gone", |s| {
        matches!(
            s.status,
            GridStatus::Failed {
                reason: GridFailure::Gone,
                ..
            }
        )
    })
    .await;
    until_kept(&desktop, "no order", |text| !text.contains("title:asc")).await;
}
