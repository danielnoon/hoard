//! The viewer view-model, against a real `hoard-server`.

use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use hoard_api::{
    CollectionId, CollectionItemsChange, FieldChange, FieldType, FieldValue, GridQuery,
    InviteRequest, ItemFieldSet, ItemFieldsChange, ItemId, ItemStateChange, ItemTagsChange, Kind,
    NewCollection, NewField, NewTag, Role, TagChoice,
};
use hoard_core::api::{ApiClient, GridPlace, ThumbnailSize};
use hoard_core::grid::{
    GridFailure, GridListener, GridModel, GridState, GridStatus, ItemKind, Tile,
};
use hoard_core::http::HttpMethod;
use hoard_core::http::testing::{At, GatedClient, HANG};
use hoard_core::libraries::HoardCore;
use hoard_core::query::TextUnits;
use hoard_core::secrets::MemorySecretStore;
use hoard_core::shell::{Place, ShellModel};
use hoard_core::upload_queue::TagToAdd;
use hoard_core::viewer::{
    DetailsField, DetailsValue, EditError, FieldKind, ItemViewer, ValueProblem, ViewerState,
    ViewerStatus, details_fields,
};

mod support;
use support::scratch::Scratch;
use support::{Counting, Harness, count};

const SOON: Duration = HANG;

struct Desktop {
    core: Arc<HoardCore>,
    open: Arc<std::sync::atomic::AtomicUsize>,
    gate: Arc<GatedClient>,
    requests: Arc<Mutex<Vec<String>>>,
    bodies: Arc<Mutex<Vec<String>>>,
    fail_once: Arc<Mutex<Option<String>>>,
    _urls: Arc<Mutex<Vec<String>>>,
    _dir: Scratch,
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
    let fail_once = tap.fail_once.clone();
    let (gate, requests, bodies) = (tap.gate.clone(), tap.requests.clone(), tap.bodies.clone());
    let core = core_in(&dir, harness, &secrets, Some(tap)).await;
    Desktop {
        core,
        open,
        gate,
        requests,
        bodies,
        fail_once,
        _urls: urls,
        _dir: dir,
    }
}

/// A core paired as a new user with `role`; its client is for that user's device.
async fn paired(harness: &Harness, name: &str, role: Role) -> ApiClient {
    let (core, dir) = paired_core(harness, name, role).await;
    let client = core.active_client().unwrap();
    std::mem::forget((dir, core));
    client
}

/// A core paired as a new user with `role`, and the folder it keeps its store in.
async fn paired_core(harness: &Harness, name: &str, role: Role) -> (Arc<HoardCore>, Scratch) {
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
    (core, dir)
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

/// Waits until the viewer's state satisfies `ok`.
async fn until(viewer: &ItemViewer, what: &str, ok: impl Fn(&ViewerState) -> bool) -> ViewerState {
    let deadline = tokio::time::Instant::now() + SOON;
    loop {
        let state = viewer.state();
        if ok(&state) {
            return state;
        }
        assert!(
            tokio::time::Instant::now() < deadline,
            "no state with {what}; the last was {state:?}"
        );
        #[allow(
            clippy::disallowed_methods,
            reason = "a poll: nothing announces the viewer's state; the deadline above bounds it"
        )]
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

async fn ready(viewer: &ItemViewer) -> ViewerState {
    until(viewer, "Ready", |s| s.status == ViewerStatus::Ready).await
}

async fn grid_ready(grid: &GridModel) {
    let deadline = tokio::time::Instant::now() + SOON;
    while !matches!(grid.state().status, GridStatus::Ready) {
        assert!(tokio::time::Instant::now() < deadline, "grid not ready");
        #[allow(
            clippy::disallowed_methods,
            reason = "a poll: nothing announces that the grid is ready; SOON bounds it"
        )]
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

/// Waits until the tiles `first..first + count` are all loaded, and returns them.
async fn loaded(grid: &GridModel, first: u64, count: u64) -> Vec<Tile> {
    let deadline = tokio::time::Instant::now() + SOON;
    loop {
        let tiles = grid.tiles(first, count);
        if tiles.len() as u64 == count && !tiles.contains(&Tile::Waiting) {
            return tiles;
        }
        assert!(tokio::time::Instant::now() < deadline, "tiles not loaded");
        #[allow(
            clippy::disallowed_methods,
            reason = "a poll: nothing announces that the tiles loaded; SOON bounds it"
        )]
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

fn current(state: &ViewerState) -> String {
    state.item.as_ref().expect("an item").id.clone()
}

/// Three items of different kinds, newest first in All: the audio, the image, the video.
async fn three(harness: &Harness) -> [ItemId; 3] {
    let video = harness
        .add_item_of(Kind::Video, "clip.mp4", Some("video/mp4"))
        .await;
    let image = harness.add_item().await;
    let audio = harness.add_item_of(Kind::Audio, "song.flac", None).await;
    [audio, image, video]
}

async fn set(client: &ApiClient, item: ItemId, key: &str, value: FieldValue) {
    client
        .change_item_fields(
            item,
            ItemFieldsChange {
                set: vec![ItemFieldSet {
                    key: key.into(),
                    value,
                }],
                clear: vec![],
            },
        )
        .await
        .unwrap();
}

#[tokio::test]
async fn opening_a_tile_shows_it_at_once_from_the_grid_then_reads_its_file_and_details() {
    let harness = Harness::local_only(0).await;
    let owner = harness.owner();
    let [_, image, _] = three(&harness).await;
    let desktop = desktop(&harness).await;
    let grid = desktop.core.grid(Place::All, 0, TextUnits::Utf8).unwrap();
    grid_ready(&grid).await;
    grid.show(0, 3);
    let tiles = loaded(&grid, 0, 3).await;
    let Tile::Item { item: tile } = tiles[1].clone() else {
        panic!("an item")
    };

    let viewer = grid.open(1);
    let first = viewer.state();
    let item = first.item.clone().expect("the tile's item at once");
    assert_eq!(
        (&item.id, item.kind, &item.title, &item.thumbnail),
        (&tile.id, tile.kind, &tile.title, &tile.thumbnail)
    );
    assert_eq!(item.id, image.to_string());
    assert_eq!(
        (first.position, first.count, first.tile),
        (Some(1), Some(3), Some(1))
    );
    assert!(first.has_previous && first.has_next);

    let state = ready(&viewer).await;
    let api = owner.item(image).await.unwrap();
    let version = &api.pages[0].versions[0];
    let file = state.item.unwrap().file.expect("a file");
    assert_eq!(file.request, owner.file_request(image, &version.blob));
    assert_eq!(file.media_type, version.media_type);
    assert_eq!(file.type_name.as_deref(), Some("PNG"));
    assert_eq!(
        (file.size, file.width, file.height),
        (version.size, version.width, version.height)
    );
    let details = state.details.expect("details");
    assert_eq!(details.files.pages, 1);
    assert_eq!(details.files.kind, ItemKind::Image);
}

#[tokio::test]
async fn next_previous_and_go_move_through_the_items_across_kinds() {
    let harness = Harness::local_only(0).await;
    let [audio, image, video] = three(&harness).await;
    let desktop = desktop(&harness).await;
    let grid = desktop.core.grid(Place::All, 0, TextUnits::Utf8).unwrap();
    grid_ready(&grid).await;
    grid.show(0, 3);
    loaded(&grid, 0, 3).await;

    let viewer = grid.open(0);
    let state = ready(&viewer).await;
    assert_eq!(current(&state), audio.to_string());
    assert!(!state.has_previous && state.has_next);
    assert_eq!(state.item.as_ref().unwrap().kind, ItemKind::Audio);
    assert_eq!(
        state.item.unwrap().file.unwrap().type_name.as_deref(),
        Some("FLAC")
    );

    viewer.next();
    let state = until(&viewer, "the image", |s| {
        s.item.as_ref().is_some_and(|i| i.id == image.to_string())
    })
    .await;
    assert_eq!((state.position, state.tile), (Some(1), Some(1)));
    assert!(state.has_previous && state.has_next);
    // Between the steps the item is the tile's, with no file yet.
    let state = ready(&viewer).await;
    assert_eq!(state.item.as_ref().unwrap().kind, ItemKind::Image);

    viewer.go(2);
    let state = until(&viewer, "the video ready", |s| {
        s.item.as_ref().is_some_and(|i| i.id == video.to_string())
            && s.status == ViewerStatus::Ready
    })
    .await;
    assert!(state.has_previous && !state.has_next);
    assert_eq!(state.item.unwrap().kind, ItemKind::Video);
    // Past the last stays on it; next does nothing.
    viewer.next();
    viewer.go(10);
    assert_eq!(viewer.state().position, Some(2));

    viewer.previous();
    let state = until(&viewer, "the image again", |s| {
        s.item.as_ref().is_some_and(|i| i.id == image.to_string())
    })
    .await;
    assert_eq!(state.position, Some(1));
    ready(&viewer).await;
}

#[tokio::test]
async fn a_tile_that_is_not_loaded_is_asked_of_the_grid() {
    let harness = Harness::local_only(0).await;
    for _ in 0..250 {
        harness.add_item().await;
    }
    let desktop = desktop(&harness).await;
    let grid = desktop.core.grid(Place::All, 0, TextUnits::Utf8).unwrap();
    // No `show` has covered position 230.
    let viewer = grid.open(230);
    let state = ready(&viewer).await;
    assert_eq!(state.position, Some(230));
    assert_eq!(state.count, Some(250));
    let Tile::Item { item } = loaded(&grid, 230, 1).await.remove(0) else {
        panic!("an item")
    };
    assert_eq!(current(&state), item.id);

    // And a step into a page that is not loaded either.
    viewer.go(5);
    let state = until(&viewer, "position 5 ready", |s| {
        s.position == Some(5) && s.status == ViewerStatus::Ready
    })
    .await;
    let Tile::Item { item } = loaded(&grid, 5, 1).await.remove(0) else {
        panic!("an item")
    };
    assert_eq!(current(&state), item.id);
}

#[tokio::test]
async fn in_a_collection_with_children_positions_count_the_items_only() {
    let harness = Harness::local_only(0).await;
    let owner = harness.owner();
    let make = |name: &'static str, parent: Option<i64>| {
        let owner = owner.clone();
        async move {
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
    };
    let (one, two) = (harness.add_item().await, harness.add_item().await);
    let hands = make("Hands", None).await;
    make("Left", Some(hands)).await;
    make("Right", Some(hands)).await;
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

    // Tile 0 is a child: the viewer opens at the first item, which is tile 2.
    let viewer = grid.open(0);
    let state = until(&viewer, "the first item", |s| s.item.is_some()).await;
    assert_eq!(current(&state), two.to_string());
    assert_eq!(
        (state.position, state.count, state.tile),
        (Some(0), Some(2), Some(2))
    );
    assert!(!state.has_previous && state.has_next);
    viewer.next();
    let state = until(&viewer, "the second item", |s| s.position == Some(1)).await;
    assert_eq!((current(&state), state.tile), (one.to_string(), Some(3)));
    assert!(!state.has_next);
    ready(&viewer).await;
}

#[tokio::test]
async fn the_details_give_what_is_known_of_the_item() {
    let harness = Harness::start().await;
    let owner = harness.owner();
    let id = harness.add_item().await;
    let ada = paired(&harness, "Ada", Role::Editor).await;
    let art = owner
        .make_tag(NewTag {
            name: "art".into(),
            parent: None,
        })
        .await
        .unwrap();
    let ink = owner
        .make_tag(NewTag {
            name: "ink".into(),
            parent: Some(art.id),
        })
        .await
        .unwrap();
    owner
        .change_item_tags(
            id,
            ItemTagsChange {
                add: vec![TagChoice::Id(ink.id)],
                remove: vec![],
            },
        )
        .await
        .unwrap();
    let top = owner
        .make_collection(NewCollection {
            name: "Top".into(),
            parent: None,
            smart: None,
        })
        .await
        .unwrap();
    let inner = owner
        .make_collection(NewCollection {
            name: "Inner".into(),
            parent: Some(top.id),
            smart: None,
        })
        .await
        .unwrap();
    owner
        .change_collection_items(
            inner.id,
            CollectionItemsChange {
                add: vec![id],
                ..Default::default()
            },
        )
        .await
        .unwrap();
    for (key, name, r#type, choices) in [
        ("weight", "Weight", FieldType::Number, vec![]),
        ("mood", "Mood", FieldType::Choice, vec!["Calm".to_owned()]),
        ("seen", "Seen", FieldType::YesNo, vec![]),
    ] {
        owner
            .define_field(NewField {
                key: key.into(),
                name: name.into(),
                r#type,
                choices,
            })
            .await
            .unwrap();
    }
    ada_sets(&ada, id).await;

    let desktop = desktop(&harness).await;
    let viewer = desktop.core.viewer(id.to_string()).unwrap();
    let state = ready(&viewer).await;
    assert_eq!(
        (state.position, state.count, state.tile),
        (None, None, None)
    );
    assert!(!state.has_previous && !state.has_next);
    let details = state.details.expect("details");
    assert_eq!(details.title.as_deref(), Some("A title"));
    assert_eq!(details.description.as_deref(), Some("About it"));
    assert_eq!(details.tags.len(), 1);
    assert_eq!(
        (details.tags[0].id, details.tags[0].name.as_str()),
        (ink.id.0, "ink")
    );
    assert_eq!(
        details.tags[0]
            .path
            .iter()
            .map(|s| (s.id, s.name.as_str()))
            .collect::<Vec<_>>(),
        [(art.id.0, "art")]
    );
    assert_eq!(
        (
            details.collections[0].id,
            details.collections[0].name.as_str()
        ),
        (inner.id.0, "Inner")
    );
    assert_eq!(details.collections[0].path[0].name, "Top");

    let value = |key: &str| {
        details
            .fields
            .iter()
            .find(|f| f.key == key)
            .unwrap_or_else(|| panic!("no field {key}: {:?}", details.fields))
            .clone()
    };
    assert_eq!(
        value("artist").value.unwrap(),
        DetailsValue::Text {
            value: "Ann".into()
        }
    );
    assert_eq!(
        value("album").value.unwrap(),
        DetailsValue::Text {
            value: "Tides".into()
        }
    );
    assert_eq!(
        value("source").value.unwrap(),
        DetailsValue::Text {
            value: "https://example.org/a".into()
        }
    );
    assert_eq!(
        value("source").link.as_deref(),
        Some("https://example.org/a")
    );
    assert_eq!(
        value("rating").value.unwrap(),
        DetailsValue::Rating { value: 4 }
    );
    assert_eq!(
        value("date").value.unwrap(),
        DetailsValue::Date { ms: 1_000 }
    );
    let DetailsValue::Moment { by, .. } = value("added").value.unwrap() else {
        panic!("a moment")
    };
    assert!(by.is_some());
    let DetailsValue::Moment { by, .. } = value("changed").value.unwrap() else {
        panic!("a moment")
    };
    assert_eq!(by.as_deref(), Some("Ada"));
    let weight = value("weight");
    assert_eq!(weight.name.as_deref(), Some("Weight"));
    assert_eq!(weight.value.unwrap(), DetailsValue::Number { value: 2.5 });
    assert_eq!(
        value("mood").value.unwrap(),
        DetailsValue::Choice {
            name: "Calm".into()
        }
    );
    assert_eq!(
        value("seen").value.unwrap(),
        DetailsValue::YesNo { value: true }
    );

    let files = details.files;
    assert_eq!(
        (files.kind, files.type_name.as_deref(), files.pages),
        (ItemKind::Image, Some("PNG"), 1)
    );
    assert_eq!((files.versions, files.attachments), (1, 0));
}

async fn ada_sets(ada: &ApiClient, id: ItemId) {
    let text = |value: &str| FieldValue::Text(value.into());
    for (key, value) in [
        ("title", text("A title")),
        ("description", text("About it")),
        ("artist", text("Ann")),
        ("album", text("Tides")),
        ("source", text("https://example.org/a")),
        ("rating", FieldValue::Integer(4)),
        ("date", FieldValue::Integer(1_000)),
        ("weight", FieldValue::Number(2.5)),
        ("mood", text("Calm")),
        ("seen", FieldValue::Bool(true)),
    ] {
        set(ada, id, key, value).await;
    }
}

#[tokio::test]
async fn an_item_changed_elsewhere_is_read_again_in_place_and_one_trashed_is_in_the_trash() {
    let harness = Harness::start().await;
    let [audio, image, _] = three(&harness).await;
    let desktop = desktop(&harness).await;
    let ada = paired(&harness, "Ada", Role::Editor).await;
    let grid = desktop.core.grid(Place::All, 0, TextUnits::Utf8).unwrap();
    grid_ready(&grid).await;
    grid.show(0, 3);
    loaded(&grid, 0, 3).await;
    let viewer = grid.open(1);
    ready(&viewer).await;
    wait_for_stream(&desktop).await;

    set(&ada, image, "title", FieldValue::Text("Renamed".into())).await;
    let state = until(&viewer, "the new title", |s| {
        s.details
            .as_ref()
            .is_some_and(|d| d.title.as_deref() == Some("Renamed"))
    })
    .await;
    assert_eq!(state.status, ViewerStatus::Ready);
    assert_eq!(current(&state), image.to_string());

    ada.change_item(
        image,
        ItemStateChange {
            trashed: Some(true),
            ..Default::default()
        },
    )
    .await
    .unwrap();
    let state = until(&viewer, "in the Trash", |s| {
        s.status == ViewerStatus::Trashed
    })
    .await;
    assert!(state.has_previous && state.has_next);
    viewer.previous();
    let state = until(&viewer, "the audio", |s| {
        s.item.as_ref().is_some_and(|i| i.id == audio.to_string())
            && s.status == ViewerStatus::Ready
    })
    .await;
    assert_eq!(state.position, Some(0));
}

#[tokio::test]
async fn a_tag_deleted_on_another_device_leaves_the_viewed_items_details() {
    let harness = Harness::start().await;
    let owner = harness.owner();
    let id = harness.add_item().await;
    let ada = paired(&harness, "Ada", Role::Admin).await;
    let art = owner
        .make_tag(NewTag {
            name: "art".into(),
            parent: None,
        })
        .await
        .unwrap();
    owner
        .change_item_tags(
            id,
            ItemTagsChange {
                add: vec![TagChoice::Id(art.id)],
                remove: vec![],
            },
        )
        .await
        .unwrap();
    let desktop = desktop(&harness).await;
    let viewer = desktop.core.viewer(id.to_string()).unwrap();
    let state = until(&viewer, "the tag", |s| {
        s.details.as_ref().is_some_and(|d| d.tags.len() == 1)
    })
    .await;
    assert_eq!(state.status, ViewerStatus::Ready);
    wait_for_stream(&desktop).await;

    ada.delete_tag(art.id).await.unwrap();
    until(&viewer, "no tag", |s| {
        s.details.as_ref().is_some_and(|d| d.tags.is_empty())
    })
    .await;
}

#[tokio::test]
async fn an_item_that_is_no_more_is_gone() {
    let harness = Harness::local_only(0).await;
    let desktop = desktop(&harness).await;
    let viewer = desktop
        .core
        .viewer(ItemId::new_v7(1, [7; 10]).to_string())
        .unwrap();
    until(&viewer, "gone", |s| s.status == ViewerStatus::Gone).await;
    assert!(desktop.core.viewer("not an id".into()).is_err());
}

#[tokio::test]
async fn a_viewer_whose_server_is_stopped_fails_and_reads_again_on_retry() {
    let mut harness = Harness::local_only(0).await;
    let id = harness.add_item().await;
    let desktop = desktop(&harness).await;
    harness.pause().await;
    let viewer = desktop.core.viewer(id.to_string()).unwrap();
    let state = until(&viewer, "a failure", |s| {
        matches!(s.status, ViewerStatus::Failed { .. })
    })
    .await;
    assert_eq!(
        state.status,
        ViewerStatus::Failed {
            reason: GridFailure::NoAnswer,
            can_retry: true
        }
    );
    harness.resume().await;
    viewer.retry();
    let state = ready(&viewer).await;
    assert!(state.item.unwrap().file.is_some());
}

#[tokio::test]
async fn a_failed_read_of_the_viewers_page_fails_it_and_retry_asks_again() {
    let mut harness = Harness::local_only(0).await;
    for _ in 0..250 {
        harness.add_item().await;
    }
    let desktop = desktop(&harness).await;
    let grid = desktop.core.grid(Place::All, 0, TextUnits::Utf8).unwrap();
    grid_ready(&grid).await;
    harness.pause().await;
    let viewer = grid.open(230);
    let state = until(&viewer, "a failure", |s| {
        matches!(s.status, ViewerStatus::Failed { .. })
    })
    .await;
    assert_eq!(
        state.status,
        ViewerStatus::Failed {
            reason: GridFailure::NoAnswer,
            can_retry: true
        }
    );
    harness.resume().await;
    viewer.retry();
    let state = ready(&viewer).await;
    assert_eq!(state.position, Some(230));
}

#[tokio::test]
async fn nothing_moves_under_an_open_viewer_and_a_restore_makes_it_ready_again() {
    let harness = Harness::local_only(0).await;
    let owner = harness.owner();
    let [_, image, video] = three(&harness).await;
    let desktop = desktop(&harness).await;
    let grid = desktop.core.grid(Place::All, 0, TextUnits::Utf8).unwrap();
    grid_ready(&grid).await;
    grid.show(0, 3);
    loaded(&grid, 0, 3).await;
    let viewer = grid.open(1);
    ready(&viewer).await;
    wait_for_stream(&desktop).await;

    // The grid does not reload: the item keeps its place.
    let states = GridStates::of(&grid);
    owner
        .change_item(
            image,
            ItemStateChange {
                trashed: Some(true),
                ..Default::default()
            },
        )
        .await
        .unwrap();
    let state = until(&viewer, "in the Trash", |s| {
        s.status == ViewerStatus::Trashed
    })
    .await;
    assert_eq!(state.position, Some(1));
    assert_eq!(current(&state), image.to_string());
    notices_met(&owner, &grid, 0).await;
    assert_eq!(grid.state().item_count, Some(3));
    assert_eq!(
        tile_id(&grid.tiles(1, 1)[0]),
        Some(image.to_string().as_str())
    );

    // Restored, the item is shown again.
    owner
        .change_item(
            image,
            ItemStateChange {
                trashed: Some(false),
                ..Default::default()
            },
        )
        .await
        .unwrap();
    let state = ready(&viewer).await;
    assert_eq!(current(&state), image.to_string());

    // And after a trash, next() reaches the item that followed.
    owner
        .change_item(
            image,
            ItemStateChange {
                trashed: Some(true),
                ..Default::default()
            },
        )
        .await
        .unwrap();
    until(&viewer, "in the Trash again", |s| {
        s.status == ViewerStatus::Trashed
    })
    .await;
    viewer.next();
    let state = until(&viewer, "the video", |s| {
        s.item.as_ref().is_some_and(|i| i.id == video.to_string())
            && s.status == ViewerStatus::Ready
    })
    .await;
    assert_eq!(state.position, Some(2));
    states.assert_no_pill();
}

#[tokio::test]
async fn a_tile_past_the_end_opens_at_the_last_item_once_the_count_arrives() {
    let harness = Harness::local_only(0).await;
    for _ in 0..3 {
        harness.add_item().await;
    }
    let desktop = desktop(&harness).await;
    let grid = desktop.core.grid(Place::All, 0, TextUnits::Utf8).unwrap();
    let viewer = grid.open(999);
    let state = until(&viewer, "ready", |s| {
        s.status == ViewerStatus::Ready || s.status == ViewerStatus::Gone
    })
    .await;
    assert_eq!(state.status, ViewerStatus::Ready);
    assert_eq!((state.position, state.count), (Some(2), Some(3)));
    let other = grid.open(0);
    other.go(999);
    let state = until(&other, "the last", |s| {
        s.position == Some(2) && s.status == ViewerStatus::Ready
    })
    .await;
    assert!(!state.has_next);
}

// Editing the item (docs/design/core.md, "Editing an item").

/// The field `key` of `state`'s details.
fn field_of(state: &ViewerState, key: &str) -> DetailsField {
    let details = state.details.as_ref().expect("details");
    details
        .fields
        .iter()
        .find(|f| f.key == key)
        .unwrap_or_else(|| panic!("no field {key}: {:?}", details.fields))
        .clone()
}

fn tag_names(state: &ViewerState) -> Vec<String> {
    state
        .details
        .as_ref()
        .map(|d| d.tags.iter().map(|t| t.name.clone()).collect())
        .unwrap_or_default()
}

/// Waits until `ok` holds of the server's item `id`.
async fn until_server(
    client: &ApiClient,
    id: ItemId,
    what: &str,
    ok: impl Fn(&hoard_api::Item) -> bool,
) -> hoard_api::Item {
    let deadline = tokio::time::Instant::now() + SOON;
    loop {
        let item = client.item(id).await.unwrap();
        if ok(&item) {
            return item;
        }
        assert!(
            tokio::time::Instant::now() < deadline,
            "the server's item has no {what}: {item:?}"
        );
        #[allow(
            clippy::disallowed_methods,
            reason = "a poll: nothing announces the server's state; the deadline above bounds it"
        )]
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

/// The value the server has for `key` of the item `id`, as the viewer lists it.
async fn server_value(client: &ApiClient, id: ItemId, key: &str) -> Option<DetailsValue> {
    let item = client.item(id).await.unwrap();
    let fields = client.fields().await.unwrap();
    details_fields(&item, &fields)
        .into_iter()
        .find(|f| f.key == key)
        .unwrap_or_else(|| panic!("no field {key}"))
        .value
}

/// Starts `edit` on its own task, which polls it at once.
fn spawn_edit<F>(
    viewer: &Arc<ItemViewer>,
    edit: impl FnOnce(Arc<ItemViewer>) -> F,
) -> tokio::task::JoinHandle<Result<(), EditError>>
where
    F: std::future::Future<Output = Result<(), EditError>> + Send + 'static,
{
    tokio::spawn(edit(viewer.clone()))
}

fn text(value: &str) -> DetailsValue {
    DetailsValue::Text {
        value: value.into(),
    }
}

async fn define(owner: &ApiClient, key: &str, r#type: FieldType, choices: &[&str]) {
    owner
        .define_field(NewField {
            key: key.into(),
            name: key.to_uppercase(),
            r#type,
            choices: choices.iter().map(|c| (*c).to_owned()).collect(),
        })
        .await
        .unwrap();
}

#[tokio::test]
async fn a_tag_added_shows_after_its_answer_and_one_removed_at_once() {
    let harness = Harness::local_only(0).await;
    let owner = harness.owner();
    let id = harness.add_item().await;
    let art = owner
        .make_tag(NewTag {
            name: "art".into(),
            parent: None,
        })
        .await
        .unwrap();
    let desktop = desktop(&harness).await;
    let viewer = desktop.core.viewer(id.to_string()).unwrap();
    ready(&viewer).await;
    let gate = desktop.gate.hold(
        HttpMethod::Patch,
        &format!("/api/items/{id}/tags"),
        At::Send,
    );

    // A name no tag has makes a tag; it shows with the read after the answer.
    let adding = spawn_edit(&viewer, |v| async move {
        v.add_tag(
            id.to_string(),
            TagToAdd::New {
                name: " ink ".into(),
            },
        )
        .await
    });
    gate.reached(1).await;
    assert!(
        tag_names(&viewer.state()).is_empty(),
        "not before the answer"
    );
    gate.release();
    assert_eq!(adding.await.unwrap(), Ok(()));
    until(&viewer, "the new tag", |s| tag_names(s) == ["ink"]).await;

    gate.release();
    viewer
        .add_tag(id.to_string(), TagToAdd::Existing { id: art.id.0 })
        .await
        .unwrap();
    let state = until(&viewer, "both tags", |s| tag_names(s).len() == 2).await;
    assert!(tag_names(&state).contains(&"art".to_owned()));

    let removing = spawn_edit(&viewer, move |v| async move {
        v.remove_tag(id.to_string(), art.id.0).await
    });
    gate.reached(3).await;
    assert_eq!(tag_names(&viewer.state()), ["ink"], "at once");
    gate.release();
    assert_eq!(removing.await.unwrap(), Ok(()));
    let tags = owner.item(id).await.unwrap().tags;
    assert_eq!(
        tags.iter().map(|t| t.name.as_str()).collect::<Vec<_>>(),
        ["ink"]
    );
}

#[tokio::test]
async fn each_field_set_or_cleared_shows_at_once_and_is_on_the_server_after() {
    let harness = Harness::local_only(0).await;
    let owner = harness.owner();
    let id = harness.add_item().await;
    define(&owner, "note", FieldType::Text, &[]).await;
    define(&owner, "home", FieldType::Url, &[]).await;
    define(&owner, "weight", FieldType::Number, &[]).await;
    define(&owner, "shot", FieldType::Date, &[]).await;
    define(&owner, "seen", FieldType::YesNo, &[]).await;
    define(&owner, "mood", FieldType::Choice, &["Calm", "Wild"]).await;
    let desktop = desktop(&harness).await;
    let viewer = desktop.core.viewer(id.to_string()).unwrap();
    ready(&viewer).await;
    let gate = desktop.gate.hold(
        HttpMethod::Patch,
        &format!("/api/items/{id}/fields"),
        At::Send,
    );
    let url = |value: &str| DetailsValue::Url {
        value: value.into(),
    };
    let mut answered = 0;

    // Each set: the value given, then what the details and the server have.
    let sets = [
        ("artist", text(" Ann "), text("Ann")),
        ("album", text(" Tides "), text("Tides")),
        ("source", text("Scanned artwork"), text("Scanned artwork")),
        (
            "rating",
            DetailsValue::Rating { value: 3 },
            DetailsValue::Rating { value: 3 },
        ),
        (
            "date",
            DetailsValue::Date { ms: 1_000 },
            DetailsValue::Date { ms: 1_000 },
        ),
        ("note", text("hi"), text("hi")),
        ("home", url("example.org/a"), url("https://example.org/a")),
        (
            "weight",
            DetailsValue::Number { value: 2.5 },
            DetailsValue::Number { value: 2.5 },
        ),
        (
            "shot",
            DetailsValue::Date { ms: 77 },
            DetailsValue::Date { ms: 77 },
        ),
        (
            "seen",
            DetailsValue::YesNo { value: true },
            DetailsValue::YesNo { value: true },
        ),
        (
            "mood",
            DetailsValue::Choice {
                name: "wild".into(),
            },
            DetailsValue::Choice {
                name: "Wild".into(),
            },
        ),
    ];
    for (key, value, shown) in sets {
        let setting = spawn_edit(&viewer, move |v| async move {
            v.set_field(id.to_string(), key.into(), value).await
        });
        answered += 1;
        gate.reached(answered).await;
        assert_eq!(
            field_of(&viewer.state(), key).value,
            Some(shown.clone()),
            "{key} at once"
        );
        gate.release();
        assert_eq!(setting.await.unwrap(), Ok(()), "{key}");
        assert_eq!(server_value(&owner, id, key).await, Some(shown), "{key}");
    }

    // The title and the description are keys of the same request; each shows at once,
    // and the item's title follows the details'.
    for key in ["title", "description"] {
        let setting = spawn_edit(&viewer, move |v| async move {
            v.set_field(id.to_string(), key.into(), text(" Words "))
                .await
        });
        answered += 1;
        gate.reached(answered).await;
        let state = viewer.state();
        let details = state.details.unwrap();
        let shown = match key {
            "title" => details.title,
            _ => details.description,
        };
        assert_eq!(shown.as_deref(), Some("Words"), "{key} at once");
        if key == "title" {
            assert_eq!(state.item.unwrap().title.as_deref(), Some("Words"));
        }
        gate.release();
        assert_eq!(setting.await.unwrap(), Ok(()), "{key}");
    }
    let item = owner.item(id).await.unwrap();
    assert_eq!(
        (item.title.as_deref(), item.description.as_deref()),
        (Some("Words"), Some("Words"))
    );

    // Cleared, by `clear_field` or by text that is blank once trimmed.
    for key in [
        "artist", "album", "source", "rating", "date", "note", "home", "weight", "shot", "seen",
        "mood", "title",
    ] {
        let blank = matches!(key, "artist" | "album" | "note" | "home");
        let clearing = spawn_edit(&viewer, move |v| async move {
            match key {
                "home" => v.set_field(id.to_string(), key.into(), url("  ")).await,
                _ if blank => v.set_field(id.to_string(), key.into(), text(" ")).await,
                _ => v.clear_field(id.to_string(), key.into()).await,
            }
        });
        answered += 1;
        gate.reached(answered).await;
        if key == "title" {
            let state = viewer.state();
            assert_eq!(state.details.unwrap().title, None, "at once");
        } else {
            assert_eq!(field_of(&viewer.state(), key).value, None, "{key} at once");
        }
        gate.release();
        assert_eq!(clearing.await.unwrap(), Ok(()), "{key}");
        if key != "title" {
            assert_eq!(server_value(&owner, id, key).await, None, "{key}");
        }
    }
    assert_eq!(owner.item(id).await.unwrap().title, None);
}

#[tokio::test]
async fn nothing_is_sent_for_a_value_the_check_refuses() {
    let harness = Harness::local_only(0).await;
    let id = harness.add_item().await;
    let desktop = desktop(&harness).await;
    let viewer = desktop.core.viewer(id.to_string()).unwrap();
    ready(&viewer).await;
    assert_eq!(
        viewer
            .set_field(
                id.to_string(),
                "rating".into(),
                DetailsValue::Rating { value: 6 }
            )
            .await,
        Err(EditError::NotValid {
            problem: ValueProblem::OutOfRange
        })
    );
    assert_eq!(
        viewer
            .add_tag(id.to_string(), TagToAdd::New { name: "  ".into() })
            .await,
        Err(EditError::NotValid {
            problem: ValueProblem::Empty
        })
    );
    assert_eq!(
        viewer.clear_field(id.to_string(), "added".into()).await,
        Err(EditError::NotValid {
            problem: ValueProblem::WrongType
        })
    );
    let patches = desktop
        .requests
        .lock()
        .unwrap()
        .iter()
        .filter(|r| r.starts_with("PATCH"))
        .count();
    assert_eq!(patches, 0, "nothing was sent");
}

#[tokio::test]
async fn a_tag_name_too_long_is_sent_and_refused_and_one_short_in_nfc_is_kept() {
    let harness = Harness::local_only(0).await;
    let id = harness.add_item().await;
    let desktop = desktop(&harness).await;
    let viewer = desktop.core.viewer(id.to_string()).unwrap();
    ready(&viewer).await;
    let add = |name: String| viewer.add_tag(id.to_string(), TagToAdd::New { name });
    let refused = add("x".repeat(129)).await;
    assert!(
        matches!(refused, Err(EditError::Refused { .. })),
        "{refused:?}"
    );
    // 100 characters typed decomposed are 200, and 100 in NFC.
    assert_eq!(add("e\u{301}".repeat(100)).await, Ok(()));
    let kept = "\u{e9}".repeat(100);
    until(&viewer, "the tag", |s| tag_names(s) == [kept.clone()]).await;
}

#[tokio::test]
async fn edits_of_one_item_go_in_order_and_another_items_do_not_wait_for_them() {
    let harness = Harness::local_only(0).await;
    let owner = harness.owner();
    let (first, second) = (harness.add_item().await, harness.add_item().await);
    let desktop = desktop(&harness).await;
    let viewer = desktop.core.viewer(first.to_string()).unwrap();
    ready(&viewer).await;
    let path = format!("/api/items/{first}/fields");
    let gate = desktop.gate.hold(HttpMethod::Patch, &path, At::Send);

    let one = spawn_edit(&viewer, move |v| async move {
        v.set_field(first.to_string(), "title".into(), text("one"))
            .await
    });
    until(&viewer, "one taken", |s| {
        s.details.as_ref().unwrap().title.as_deref() == Some("one")
    })
    .await;
    let two = spawn_edit(&viewer, move |v| async move {
        v.set_field(first.to_string(), "title".into(), text("two"))
            .await
    });
    until(&viewer, "two taken", |s| {
        s.details.as_ref().unwrap().title.as_deref() == Some("two")
    })
    .await;
    gate.reached(1).await;

    // The first is held: the other item's edit is not.
    viewer
        .set_field(second.to_string(), "title".into(), text("other"))
        .await
        .unwrap();
    assert_eq!(
        owner.item(second).await.unwrap().title.as_deref(),
        Some("other")
    );
    assert_eq!(
        count(&desktop.requests, &format!("PATCH {path}").to_uppercase()),
        1,
        "the second waits for the first"
    );

    gate.open();
    assert_eq!(one.await.unwrap(), Ok(()));
    assert_eq!(two.await.unwrap(), Ok(()));
    let sent: Vec<_> = desktop
        .bodies
        .lock()
        .unwrap()
        .iter()
        .filter(|b| b.starts_with(&format!("PATCH {path}")))
        .cloned()
        .collect();
    assert_eq!(
        sent,
        [
            format!(r#"PATCH {path} {{"set":[{{"key":"title","value":"one"}}]}}"#),
            format!(r#"PATCH {path} {{"set":[{{"key":"title","value":"two"}}]}}"#),
        ]
    );
    assert_eq!(
        owner.item(first).await.unwrap().title.as_deref(),
        Some("two")
    );
}

#[tokio::test]
async fn dropping_the_command_after_its_first_poll_does_not_stop_the_edit() {
    let harness = Harness::local_only(0).await;
    let owner = harness.owner();
    let id = harness.add_item().await;
    let desktop = desktop(&harness).await;
    let viewer = desktop.core.viewer(id.to_string()).unwrap();
    ready(&viewer).await;
    let gate = desktop.gate.hold(
        HttpMethod::Patch,
        &format!("/api/items/{id}/fields"),
        At::Send,
    );
    {
        let mut command =
            std::pin::pin!(viewer.set_field(id.to_string(), "title".into(), text("Kept")));
        std::future::poll_fn(|cx| {
            assert!(command.as_mut().poll(cx).is_pending());
            std::task::Poll::Ready(())
        })
        .await;
    }
    gate.reached(1).await;
    gate.release();
    until_server(&owner, id, "the title", |item| {
        item.title.as_deref() == Some("Kept")
    })
    .await;
}

#[tokio::test]
async fn an_edit_not_answered_holds_its_part_against_a_read() {
    let harness = Harness::start().await;
    let id = harness.add_item().await;
    let ada = paired(&harness, "Ada", Role::Editor).await;
    let desktop = desktop(&harness).await;
    let viewer = desktop.core.viewer(id.to_string()).unwrap();
    ready(&viewer).await;
    wait_for_stream(&desktop).await;
    let gate = desktop.gate.hold(
        HttpMethod::Patch,
        &format!("/api/items/{id}/fields"),
        At::Send,
    );
    let mine = spawn_edit(&viewer, move |v| async move {
        v.set_field(id.to_string(), "title".into(), text("Mine"))
            .await
    });
    gate.reached(1).await;

    // Another device's change to another field, which the viewer reads.
    set(&ada, id, "artist", FieldValue::Text("Bob".into())).await;
    set(&ada, id, "title", FieldValue::Text("Theirs".into())).await;
    let state = until(&viewer, "their artist", |s| {
        field_of(s, "artist").value == Some(text("Bob"))
    })
    .await;
    assert_eq!(
        state.details.unwrap().title.as_deref(),
        Some("Mine"),
        "the pending part as the edit set it"
    );
    gate.release();
    assert_eq!(mine.await.unwrap(), Ok(()));
    let state = until(&viewer, "read after the answer", |s| {
        s.details.as_ref().unwrap().title.as_deref() == Some("Mine")
            && field_of(s, "artist").value == Some(text("Bob"))
    })
    .await;
    assert_eq!(state.status, ViewerStatus::Ready);
}

#[tokio::test]
async fn an_edit_a_viewer_role_may_not_make_is_put_back() {
    let harness = Harness::start().await;
    let id = harness.add_item().await;
    set(
        &harness.owner(),
        id,
        "title",
        FieldValue::Text("Before".into()),
    )
    .await;
    let (core, _dir) = paired_core(&harness, "Ada", Role::Viewer).await;
    let viewer = core.viewer(id.to_string()).unwrap();
    ready(&viewer).await;
    assert_eq!(
        viewer
            .set_field(id.to_string(), "title".into(), text("After"))
            .await,
        Err(EditError::NotAllowed)
    );
    assert_eq!(
        viewer.state().details.unwrap().title.as_deref(),
        Some("Before"),
        "put back"
    );
    assert_eq!(
        viewer.remove_tag(id.to_string(), 1).await,
        Err(EditError::NotAllowed)
    );
}

#[tokio::test]
async fn an_edit_of_an_item_that_is_no_more_is_gone_and_put_back() {
    let harness = Harness::local_only(0).await;
    let owner = harness.owner();
    let id = harness.add_item().await;
    set(&owner, id, "title", FieldValue::Text("Before".into())).await;
    let desktop = desktop(&harness).await;
    // No notice reaches the viewer, which would show the item in the Trash.
    let _opens = desktop.gate.hold_opens();
    let viewer = desktop.core.viewer(id.to_string()).unwrap();
    ready(&viewer).await;
    // Deleted: trashed, then the Trash emptied.
    owner
        .change_item(
            id,
            ItemStateChange {
                trashed: Some(true),
                ..Default::default()
            },
        )
        .await
        .unwrap();
    owner.empty_trash().await.unwrap();
    let deadline = tokio::time::Instant::now() + SOON;
    while owner.item(id).await.is_ok() {
        assert!(tokio::time::Instant::now() < deadline, "not deleted");
        #[allow(
            clippy::disallowed_methods,
            reason = "a poll: nothing announces the purge here; SOON bounds it"
        )]
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert_eq!(
        viewer
            .set_field(id.to_string(), "title".into(), text("After"))
            .await,
        Err(EditError::Gone)
    );
    assert_eq!(
        viewer.state().details.unwrap().title.as_deref(),
        Some("Before"),
        "put back"
    );
    // Text that is no item's id is no item.
    assert_eq!(
        viewer
            .set_field("not an id".into(), "title".into(), text("x"))
            .await,
        Err(EditError::Gone)
    );
}

#[tokio::test]
async fn a_choice_deleted_after_the_fields_were_read_is_refused_and_the_fields_read_again() {
    let harness = Harness::local_only(0).await;
    let owner = harness.owner();
    let id = harness.add_item().await;
    define(&owner, "mood", FieldType::Choice, &["Calm", "Wild"]).await;
    let desktop = desktop(&harness).await;
    // The stream never opens: the viewer hears no `fields_changed`, so only the
    // `Refused` has the fields read again.
    let _opens = desktop.gate.hold_opens();
    let viewer = desktop.core.viewer(id.to_string()).unwrap();
    let state = ready(&viewer).await;
    assert_eq!(field_of(&state, "mood").choices, ["Calm", "Wild"]);

    let field = owner.fields().await.unwrap().remove(0);
    let wild = field.choices[1].id;
    owner
        .change_field(
            field.id,
            FieldChange {
                remove_choices: vec![wild],
                ..Default::default()
            },
        )
        .await
        .unwrap();

    let answer = viewer
        .set_field(
            id.to_string(),
            "mood".into(),
            DetailsValue::Choice {
                name: "Wild".into(),
            },
        )
        .await;
    assert!(
        matches!(answer, Err(EditError::Refused { .. })),
        "{answer:?}"
    );
    assert_eq!(field_of(&viewer.state(), "mood").value, None, "put back");
    let state = until(&viewer, "the choices read again", |s| {
        field_of(s, "mood").choices == ["Calm"]
    })
    .await;
    assert_eq!(field_of(&state, "mood").value, None);
}

#[tokio::test]
async fn a_step_to_another_item_does_not_cancel_an_edit() {
    let harness = Harness::local_only(0).await;
    let owner = harness.owner();
    let [_, image, video] = three(&harness).await;
    let desktop = desktop(&harness).await;
    let grid = desktop.core.grid(Place::All, 0, TextUnits::Utf8).unwrap();
    grid_ready(&grid).await;
    grid.show(0, 3);
    loaded(&grid, 0, 3).await;
    let viewer = grid.open(1);
    ready(&viewer).await;
    let gate = desktop.gate.hold(
        HttpMethod::Patch,
        &format!("/api/items/{image}/fields"),
        At::Send,
    );
    let setting = spawn_edit(&viewer, move |v| async move {
        v.set_field(image.to_string(), "title".into(), text("Kept"))
            .await
    });
    gate.reached(1).await;
    viewer.next();
    let before = until(&viewer, "the video ready", |s| {
        s.item.as_ref().is_some_and(|i| i.id == video.to_string())
            && s.status == ViewerStatus::Ready
    })
    .await;
    gate.release();
    assert_eq!(setting.await.unwrap(), Ok(()));
    assert_eq!(
        owner.item(image).await.unwrap().title.as_deref(),
        Some("Kept")
    );
    assert_eq!(viewer.state().details, before.details, "untouched");
}

#[tokio::test]
async fn an_edit_with_no_active_library_is_no_library() {
    let harness = Harness::start().await;
    let id = harness.add_item().await;
    let (core, _dir) = paired_core(&harness, "Ada", Role::Editor).await;
    let viewer = core.viewer(id.to_string()).unwrap();
    ready(&viewer).await;
    let library = core.state().active.unwrap();
    core.forget(library).await.unwrap();
    assert_eq!(
        viewer
            .set_field(id.to_string(), "title".into(), text("x"))
            .await,
        Err(EditError::NoLibrary)
    );
}

#[tokio::test]
async fn the_details_list_every_field_with_what_an_editor_needs() {
    let harness = Harness::local_only(0).await;
    let owner = harness.owner();
    let id = harness.add_item().await;
    define(&owner, "zeta", FieldType::Url, &[]).await;
    define(&owner, "alpha", FieldType::Choice, &["One", "Two"]).await;
    define(&owner, "mid", FieldType::Text, &[]).await;
    set(&owner, id, "zeta", FieldValue::Text("https://z.org".into())).await;
    set(
        &owner,
        id,
        "source",
        FieldValue::Text("https://x.org".into()),
    )
    .await;
    let desktop = desktop(&harness).await;
    let viewer = desktop.core.viewer(id.to_string()).unwrap();
    let state = ready(&viewer).await;
    let fields = &state.details.as_ref().unwrap().fields;
    let keys: Vec<_> = fields.iter().map(|f| f.key.as_str()).collect();
    // The custom fields in `GET /api/fields`' order.
    let custom: Vec<_> = owner
        .fields()
        .await
        .unwrap()
        .into_iter()
        .map(|f| f.key)
        .collect();
    let mut wanted = vec!["rating", "artist", "album", "source", "date"];
    wanted.extend(custom.iter().map(String::as_str));
    wanted.extend(["added", "changed"]);
    assert_eq!(keys, wanted);
    for field in fields {
        let editable = !matches!(field.key.as_str(), "added" | "changed");
        assert_eq!(field.editable, editable, "{}", field.key);
    }
    assert_eq!(field_of(&state, "rating").value, None);
    assert_eq!(field_of(&state, "mid").value, None);
    let alpha = field_of(&state, "alpha");
    assert_eq!(
        (alpha.kind, alpha.choices.clone()),
        (FieldKind::Choice, vec!["One".to_owned(), "Two".to_owned()])
    );
    let source = field_of(&state, "source");
    assert_eq!(source.kind, FieldKind::Text);
    assert_eq!(source.link.as_deref(), Some("https://x.org"));
    assert_eq!(
        field_of(&state, "zeta").link.as_deref(),
        Some("https://z.org")
    );

    // A source with its scheme left off links with `https://`; plain text does not.
    for (text_set, link) in [
        ("x.org/a", Some("https://x.org/a")),
        ("Scanned artwork", None),
    ] {
        viewer
            .set_field(id.to_string(), "source".into(), text(text_set))
            .await
            .unwrap();
        let state = until(&viewer, "the source read again", |s| {
            field_of(s, "source").value == Some(text(text_set))
        })
        .await;
        assert_eq!(field_of(&state, "source").link.as_deref(), link);
    }
}

#[tokio::test]
async fn the_custom_fields_are_read_again_at_a_fields_changed() {
    let harness = Harness::local_only(0).await;
    let owner = harness.owner();
    let id = harness.add_item().await;
    let desktop = desktop(&harness).await;
    let viewer = desktop.core.viewer(id.to_string()).unwrap();
    ready(&viewer).await;
    wait_for_stream(&desktop).await;
    define(&owner, "extra", FieldType::Number, &[]).await;
    let state = until(&viewer, "the new field", |s| {
        s.details
            .as_ref()
            .is_some_and(|d| d.fields.iter().any(|f| f.key == "extra"))
    })
    .await;
    let extra = field_of(&state, "extra");
    assert_eq!(
        (extra.kind, extra.value, extra.editable),
        (FieldKind::Number, None, true)
    );
}

/// Waits until `ok` holds of the grid.
async fn until_grid(grid: &GridModel, what: &str, ok: impl Fn(&GridModel) -> bool) {
    let deadline = tokio::time::Instant::now() + SOON;
    while !ok(grid) {
        assert!(
            tokio::time::Instant::now() < deadline,
            "the grid has no {what}"
        );
        #[allow(
            clippy::disallowed_methods,
            reason = "a poll: nothing announces the grid's tiles here; SOON bounds it"
        )]
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

/// Whether the grid's tile `tile` is an item titled `title`.
fn tile_titled(grid: &GridModel, tile: u64, title: &str) -> bool {
    match &grid.tiles(tile, 1)[..] {
        [Tile::Item { item }] => item.title.as_deref() == Some(title),
        _ => false,
    }
}

#[tokio::test]
async fn a_grid_under_an_open_viewer_meets_this_devices_own_edit_in_place() {
    let harness = Harness::local_only(0).await;
    let [_, image, _] = three(&harness).await;
    let desktop = desktop(&harness).await;
    let grid = desktop.core.grid(Place::All, 0, TextUnits::Utf8).unwrap();
    grid_ready(&grid).await;
    grid.show(0, 3);
    loaded(&grid, 0, 3).await;
    let viewer = grid.open(1);
    ready(&viewer).await;
    wait_for_stream(&desktop).await;

    viewer
        .set_field(image.to_string(), "title".into(), text("Fresh"))
        .await
        .unwrap();
    until_grid(&grid, "the new title", |g| tile_titled(g, 1, "Fresh")).await;
    assert!(!grid.state().may_have_changed, "refreshed in place");
}

#[tokio::test]
async fn a_tag_made_by_typing_under_an_open_viewer_leaves_a_tag_grid_alone() {
    let harness = Harness::local_only(0).await;
    let owner = harness.owner();
    let id = harness.add_item().await;
    let art = owner
        .make_tag(NewTag {
            name: "art".into(),
            parent: None,
        })
        .await
        .unwrap();
    owner
        .change_item_tags(
            id,
            ItemTagsChange {
                add: vec![TagChoice::Id(art.id)],
                remove: vec![],
            },
        )
        .await
        .unwrap();
    let desktop = desktop(&harness).await;
    // A tag grid: this device's `tags_changed` touches it.
    let grid = desktop
        .core
        .grid(Place::Tag { id: art.id.0 }, 0, TextUnits::Utf8)
        .unwrap();
    grid_ready(&grid).await;
    grid.show(0, 1);
    loaded(&grid, 0, 1).await;
    let viewer = grid.open(0);
    ready(&viewer).await;
    wait_for_stream(&desktop).await;

    viewer
        .add_tag(id.to_string(), TagToAdd::New { name: "new".into() })
        .await
        .unwrap();
    // The notices are met in order: once a later edit shows, the tag's was met.
    viewer
        .set_field(id.to_string(), "title".into(), text("Again"))
        .await
        .unwrap();
    until_grid(&grid, "the later title", |g| tile_titled(g, 0, "Again")).await;
    assert!(!grid.state().may_have_changed);
}

#[tokio::test]
async fn an_own_edit_that_takes_an_item_out_of_the_place_keeps_it_at_its_position() {
    let harness = Harness::local_only(0).await;
    let owner = harness.owner();
    let id = harness.add_item().await;
    let art = owner
        .make_tag(NewTag {
            name: "art".into(),
            parent: None,
        })
        .await
        .unwrap();
    owner
        .change_item_tags(
            id,
            ItemTagsChange {
                add: vec![TagChoice::Id(art.id)],
                remove: vec![],
            },
        )
        .await
        .unwrap();
    let desktop = desktop(&harness).await;
    let grid = desktop
        .core
        .grid(Place::Tag { id: art.id.0 }, 0, TextUnits::Utf8)
        .unwrap();
    grid_ready(&grid).await;
    grid.show(0, 1);
    loaded(&grid, 0, 1).await;
    let viewer = grid.open(0);
    ready(&viewer).await;
    wait_for_stream(&desktop).await;
    let states = GridStates::of(&grid);
    viewer.remove_tag(id.to_string(), art.id.0).await.unwrap();
    // The grid will hold no item once the viewer is dropped, which its state says when the
    // item is found gone.
    let state = until(&viewer, "found gone", |s| s.tile_after.is_none()).await;
    assert_eq!((state.position, state.count), (Some(0), Some(1)));
    assert_eq!(tile_id(&grid.tiles(0, 1)[0]), Some(id.to_string().as_str()));
    states.assert_no_pill();
}

#[tokio::test]
async fn a_read_again_that_failed_is_made_at_retry_once_the_server_is_back() {
    let mut harness = Harness::local_only(0).await;
    let owner = harness.owner();
    let id = harness.add_item().await;
    let desktop = desktop(&harness).await;
    let viewer = desktop.core.viewer(id.to_string()).unwrap();
    ready(&viewer).await;
    wait_for_stream(&desktop).await;
    let path = format!("/api/items/{id}");
    let sent = desktop.gate.hold(HttpMethod::Get, &path, At::Send);
    let answered = desktop.gate.hold(HttpMethod::Get, &path, At::Answer);

    set(&owner, id, "title", FieldValue::Text("Renamed".into())).await;
    sent.reached(1).await;
    let opens = desktop.gate.hold_opens();
    harness.pause().await;
    // The stream tries to open again and is held there for the rest of the test: no
    // event or change of connection reaches the viewer, so only `retry` reads again.
    opens.reached(1).await;
    sent.open();
    // The read's answer is back while the server is stopped: it failed.
    answered.reached(1).await;
    harness.resume().await;
    answered.open();

    // `retry` again in the wait: the viewer may take the failure after a first `retry`.
    let deadline = tokio::time::Instant::now() + SOON;
    loop {
        viewer.retry();
        let state = viewer.state();
        if state.details.unwrap().title.as_deref() == Some("Renamed") {
            assert_eq!(state.status, ViewerStatus::Ready);
            break;
        }
        assert!(tokio::time::Instant::now() < deadline, "not read again");
        #[allow(
            clippy::disallowed_methods,
            reason = "a poll: nothing announces the read; the deadline above bounds it"
        )]
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

#[tokio::test]
async fn a_step_back_to_an_item_with_an_edit_out_keeps_the_pending_part() {
    let harness = Harness::local_only(0).await;
    let [_, image, video] = three(&harness).await;
    let desktop = desktop(&harness).await;
    let grid = desktop.core.grid(Place::All, 0, TextUnits::Utf8).unwrap();
    grid_ready(&grid).await;
    grid.show(0, 3);
    loaded(&grid, 0, 3).await;
    let viewer = grid.open(1);
    ready(&viewer).await;
    let edits = desktop.gate.hold(
        HttpMethod::Patch,
        &format!("/api/items/{image}/fields"),
        At::Send,
    );
    let setting = spawn_edit(&viewer, move |v| async move {
        v.set_field(image.to_string(), "title".into(), text("Pending"))
            .await
    });
    edits.reached(1).await;
    viewer.next();
    until(&viewer, "the video ready", |s| {
        s.item.as_ref().is_some_and(|i| i.id == video.to_string())
            && s.status == ViewerStatus::Ready
    })
    .await;

    let reads = desktop
        .gate
        .hold(HttpMethod::Get, &format!("/api/items/{image}"), At::Send);
    viewer.previous();
    // The tile's item at once, with the title the edit gave it.
    let state = viewer.state();
    let item = state.item.expect("the tile's item");
    assert_eq!(item.id, image.to_string());
    assert_eq!(item.title.as_deref(), Some("Pending"));
    // The read on stepping back holds the pending part.
    reads.reached(1).await;
    reads.open();
    let state = ready(&viewer).await;
    assert_eq!(state.details.unwrap().title.as_deref(), Some("Pending"));
    assert_eq!(state.item.unwrap().title.as_deref(), Some("Pending"));
    edits.open();
    assert_eq!(setting.await.unwrap(), Ok(()));
}

/// Records every state the viewer announces.
#[derive(Default)]
struct Recorder(Mutex<Vec<ViewerState>>);

impl hoard_core::viewer::ViewerListener for Recorder {
    fn on_change(&self, state: ViewerState) -> Result<(), hoard_core::listener::ListenerError> {
        self.0.lock().unwrap().push(state);
        Ok(())
    }
}

#[tokio::test]
async fn a_dropped_viewer_still_sends_the_edit_it_took() {
    let harness = Harness::local_only(0).await;
    let owner = harness.owner();
    let id = harness.add_item().await;
    let desktop = desktop(&harness).await;
    let viewer = desktop.core.viewer(id.to_string()).unwrap();
    ready(&viewer).await;
    let gate = desktop.gate.hold(
        HttpMethod::Patch,
        &format!("/api/items/{id}/fields"),
        At::Send,
    );
    // An app's command holds the viewer while it waits: the app drops its own share.
    let waiting = spawn_edit(&viewer, move |v| async move {
        v.set_field(id.to_string(), "title".into(), text("Waited"))
            .await
    });
    gate.reached(1).await;
    drop(viewer);
    gate.release();
    assert_eq!(waiting.await.unwrap(), Ok(()), "the command answers");

    // And a command dropped after its first poll, then the viewer itself.
    let viewer = desktop.core.viewer(id.to_string()).unwrap();
    ready(&viewer).await;
    {
        let mut command =
            std::pin::pin!(viewer.set_field(id.to_string(), "title".into(), text("Landed")));
        std::future::poll_fn(|cx| {
            assert!(command.as_mut().poll(cx).is_pending());
            std::task::Poll::Ready(())
        })
        .await;
    }
    gate.reached(2).await;
    drop(viewer);
    gate.release();
    until_server(&owner, id, "the title", |item| {
        item.title.as_deref() == Some("Landed")
    })
    .await;
}

#[tokio::test]
async fn a_read_begun_before_an_edits_answer_is_dropped() {
    let harness = Harness::local_only(0).await;
    let owner = harness.owner();
    let id = harness.add_item().await;
    set(&owner, id, "title", FieldValue::Text("Theirs".into())).await;
    let desktop = desktop(&harness).await;
    // No notice reaches the viewer: only its first read and the read after the answer.
    let _opens = desktop.gate.hold_opens();
    let path = format!("/api/items/{id}");
    let sends = desktop.gate.hold(HttpMethod::Get, &path, At::Send);
    let answers = desktop.gate.hold(HttpMethod::Get, &path, At::Answer);
    sends.release();
    let viewer = desktop.core.viewer(id.to_string()).unwrap();
    let recorder = Arc::new(Recorder::default());
    viewer.watch(recorder.clone());
    // The first read has the title of before the edit, and is held with its answer.
    answers.reached(1).await;
    let mine = viewer
        .set_field(id.to_string(), "title".into(), text("Mine"))
        .await;
    assert_eq!(mine, Ok(()));
    // The answer starts a read again, held before it is sent.
    sends.reached(2).await;
    answers.release();
    answers.passed(1).await;
    // Had the first read's answer been taken, the viewer would show it until the read
    // again lands: it is held for now.
    assert_eq!(viewer.state().status, ViewerStatus::Loading);
    sends.open();
    answers.open();
    let state = ready(&viewer).await;
    assert_eq!(state.details.unwrap().title.as_deref(), Some("Mine"));
    let seen = recorder.0.lock().unwrap();
    assert!(
        seen.iter().all(|s| s
            .details
            .as_ref()
            .is_none_or(|d| d.title.as_deref() != Some("Theirs"))),
        "the earlier read's title never showed"
    );
}

#[tokio::test]
async fn when_the_first_of_two_edits_of_a_part_fails_the_seconds_value_stays() {
    let harness = Harness::local_only(0).await;
    let owner = harness.owner();
    let id = harness.add_item().await;
    define(&owner, "mood", FieldType::Choice, &["Calm", "Wild"]).await;
    let desktop = desktop(&harness).await;
    // No notice: the viewer keeps the choices it read.
    let _opens = desktop.gate.hold_opens();
    let viewer = desktop.core.viewer(id.to_string()).unwrap();
    ready(&viewer).await;
    let field = owner.fields().await.unwrap().remove(0);
    owner
        .change_field(
            field.id,
            FieldChange {
                remove_choices: vec![field.choices[1].id],
                ..Default::default()
            },
        )
        .await
        .unwrap();
    let gate = desktop.gate.hold(
        HttpMethod::Patch,
        &format!("/api/items/{id}/fields"),
        At::Send,
    );
    let choice = |name: &str| DetailsValue::Choice { name: name.into() };
    let first = spawn_edit(&viewer, move |v| async move {
        v.set_field(id.to_string(), "mood".into(), choice("Wild"))
            .await
    });
    gate.reached(1).await;
    let second = spawn_edit(&viewer, move |v| async move {
        v.set_field(id.to_string(), "mood".into(), choice("Calm"))
            .await
    });
    until(&viewer, "the second taken", |s| {
        field_of(s, "mood").value == Some(choice("Calm"))
    })
    .await;
    gate.release();
    let answer = first.await.unwrap();
    assert!(
        matches!(answer, Err(EditError::Refused { .. })),
        "{answer:?}"
    );
    gate.reached(2).await;
    assert_eq!(
        field_of(&viewer.state(), "mood").value,
        Some(choice("Calm")),
        "the second edit's value, not the last read's"
    );
    gate.release();
    assert_eq!(second.await.unwrap(), Ok(()));
    assert_eq!(server_value(&owner, id, "mood").await, Some(choice("Calm")));
}

#[tokio::test]
async fn a_tag_added_then_removed_before_the_add_answers_is_not_shown() {
    let harness = Harness::local_only(0).await;
    let owner = harness.owner();
    let id = harness.add_item().await;
    let art = owner
        .make_tag(NewTag {
            name: "art".into(),
            parent: None,
        })
        .await
        .unwrap();
    let desktop = desktop(&harness).await;
    let viewer = desktop.core.viewer(id.to_string()).unwrap();
    let before = ready(&viewer).await;
    let gate = desktop.gate.hold(
        HttpMethod::Patch,
        &format!("/api/items/{id}/tags"),
        At::Send,
    );
    let tag = art.id.0;
    let adding = spawn_edit(&viewer, move |v| async move {
        v.add_tag(id.to_string(), TagToAdd::Existing { id: tag })
            .await
    });
    gate.reached(1).await;
    let removing = spawn_edit(&viewer, move |v| async move {
        v.remove_tag(id.to_string(), tag).await
    });
    gate.release();
    assert_eq!(adding.await.unwrap(), Ok(()));
    // The read after the add's answer has the tag; the removal not yet answered holds
    // it out.
    gate.reached(2).await;
    let changed = field_of(&before, "changed").value;
    let state = until(&viewer, "the read after the add", |s| {
        field_of(s, "changed").value != changed
    })
    .await;
    assert!(tag_names(&state).is_empty(), "{:?}", tag_names(&state));
    gate.release();
    assert_eq!(removing.await.unwrap(), Ok(()));
    assert!(owner.item(id).await.unwrap().tags.is_empty());
    assert!(tag_names(&viewer.state()).is_empty());
}

#[tokio::test]
async fn an_item_opened_by_its_id_has_its_thumbnail_once_read() {
    let harness = Harness::local_only(0).await;
    let owner = harness.owner();
    let id = harness.add_item().await;
    let desktop = desktop(&harness).await;
    let viewer = desktop.core.viewer(id.to_string()).unwrap();
    let thumbnails = ready(&viewer).await.item.unwrap().thumbnail;
    let api = owner.item(id).await.unwrap();
    let blob = &api.pages[0].versions[0].blob;
    let thumbnails = thumbnails.expect("a thumbnail");
    assert_eq!(
        thumbnails.small,
        owner.thumbnail_request(id, blob, ThumbnailSize::Small)
    );
    assert_eq!(
        thumbnails.large,
        owner.thumbnail_request(id, blob, ThumbnailSize::Large)
    );
}

// An item's state (docs/design/core.md, "An item's state").

/// Whether the item shown is in the Inbox and in the Trash, as the state says.
fn state_of(state: &ViewerState) -> (Option<bool>, Option<bool>) {
    let item = state.item.as_ref().expect("an item");
    (item.in_inbox, item.trashed)
}

async fn change(client: &ApiClient, item: ItemId, inbox: Option<bool>, trashed: Option<bool>) {
    client
        .change_item(
            item,
            ItemStateChange {
                inbox,
                trashed,
                ..Default::default()
            },
        )
        .await
        .unwrap();
}

#[tokio::test]
async fn the_items_state_is_unknown_from_the_tile_then_as_read_and_follows_other_devices() {
    let harness = Harness::start().await;
    let id = harness.add_item().await;
    let ada = paired(&harness, "Ada", Role::Editor).await;
    let desktop = desktop(&harness).await;
    let grid = desktop.core.grid(Place::All, 0, TextUnits::Utf8).unwrap();
    grid_ready(&grid).await;
    grid.show(0, 1);
    loaded(&grid, 0, 1).await;
    let read = desktop
        .gate
        .hold(HttpMethod::Get, &format!("/api/items/{id}"), At::Send);
    let viewer = grid.open(0);
    read.reached(1).await;
    assert_eq!(state_of(&viewer.state()), (None, None));
    read.open();
    assert_eq!(state_of(&ready(&viewer).await), (Some(true), Some(false)));
    wait_for_stream(&desktop).await;

    change(&ada, id, Some(false), None).await;
    until(&viewer, "triaged", |s| {
        state_of(s) == (Some(false), Some(false))
    })
    .await;
    change(&ada, id, None, Some(true)).await;
    let state = until(&viewer, "trashed", |s| {
        state_of(s) == (Some(false), Some(true))
    })
    .await;
    assert_eq!(state.status, ViewerStatus::Trashed);
}

#[tokio::test]
async fn an_item_in_the_trash_is_trashed_but_in_the_trashs_grid_and_ready_once_restored() {
    let harness = Harness::start().await;
    let owner = harness.owner();
    let id = harness.add_item().await;
    let desktop = desktop(&harness).await;
    let grid = desktop.core.grid(Place::All, 0, TextUnits::Utf8).unwrap();
    grid_ready(&grid).await;
    grid.show(0, 1);
    loaded(&grid, 0, 1).await;
    let over = grid.open(0);
    let before = ready(&over).await.item.expect("the item");
    assert!(before.thumbnail.is_some());
    wait_for_stream(&desktop).await;
    // A title edit is held, so that it is not answered while the item goes.
    let edits = desktop.gate.hold(
        HttpMethod::Patch,
        &format!("/api/items/{id}/fields"),
        At::Send,
    );
    let naming = spawn_edit(&over, move |v| async move {
        v.set_field(id.to_string(), "title".into(), text("Otter"))
            .await
    });
    edits.reached(1).await;
    change(&owner, id, None, Some(true)).await;

    let trashed = |s: &ViewerState| s.status == ViewerStatus::Trashed;
    let state = until(&over, "in the Trash", trashed).await;
    let item = state.item.clone().expect("the item");
    assert_eq!(item.id, id.to_string());
    assert_eq!(item.kind, before.kind);
    assert_eq!(item.thumbnail, before.thumbnail);
    assert_eq!(item.title.as_deref(), Some("Otter"), "the edit's title");
    assert!(item.file.is_none() && item.cover.is_none() && item.original.is_none());
    assert!(item.subtitles.is_empty());
    assert_eq!(state.details, None);
    assert_eq!(state_of(&state), (Some(true), Some(true)));
    edits.open();
    assert_eq!(naming.await.unwrap(), Ok(()));

    // A viewer of the item alone, opened on it in the Trash.
    let alone = desktop.core.viewer(id.to_string()).unwrap();
    let state = until(&alone, "in the Trash", trashed).await;
    assert_eq!(state.item.unwrap().title.as_deref(), Some("Otter"));
    // Over the Trash's grid it is there with its file.
    let bin = desktop.core.grid(Place::Trash, 0, TextUnits::Utf8).unwrap();
    grid_ready(&bin).await;
    let inside = bin.open(0);
    let state = ready(&inside).await;
    assert_eq!(state_of(&state), (Some(true), Some(true)));
    assert!(state.item.unwrap().file.is_some() && state.details.is_some());

    // To someone who may not triage there is no such item.
    let (core, _dir) = paired_core(&harness, "Ada", Role::Viewer).await;
    let theirs = core.viewer(id.to_string()).unwrap();
    until(&theirs, "gone", |s| s.status == ViewerStatus::Gone).await;

    change(&owner, id, None, Some(false)).await;
    for viewer in [&over, &alone] {
        let state = ready(viewer).await;
        assert_eq!(state_of(&state), (Some(true), Some(false)));
        assert!(state.item.unwrap().file.is_some());
        assert_eq!(state.details.unwrap().title.as_deref(), Some("Otter"));
    }
}

#[tokio::test]
async fn a_viewer_reads_its_item_again_at_a_commands_answer_with_no_notice() {
    let harness = Harness::local_only(0).await;
    let owner = harness.owner();
    let id = harness.add_item().await;
    let desktop = desktop(&harness).await;
    // No notice reaches the viewer.
    let _opens = desktop.gate.hold_opens();
    let viewer = desktop.core.viewer(id.to_string()).unwrap();
    ready(&viewer).await;
    let shell = desktop.core.shell();

    assert_eq!(shell.mark_triaged(id.to_string()).await, Ok(()));
    until(&viewer, "triaged", |s| state_of(s).0 == Some(false)).await;

    // Refused, and read again all the same: the title set meanwhile shows.
    set(&owner, id, "title", FieldValue::Text("Otter".into())).await;
    assert_eq!(
        shell.delete_for_good(id.to_string()).await,
        Err(hoard_core::shell::StateError::NotInTrash)
    );
    until(&viewer, "the title", |s| {
        s.item.as_ref().unwrap().title.as_deref() == Some("Otter")
    })
    .await;

    shell.move_to_trash(id.to_string()).await.unwrap();
    until(&viewer, "in the Trash", |s| {
        s.status == ViewerStatus::Trashed
    })
    .await;
    shell.restore(id.to_string()).await.unwrap();
    ready(&viewer).await;
    shell.move_to_trash(id.to_string()).await.unwrap();
    shell.delete_for_good(id.to_string()).await.unwrap();
    until(&viewer, "gone", |s| s.status == ViewerStatus::Gone).await;
}

#[tokio::test]
async fn a_viewer_over_a_grid_reads_its_item_again_at_a_commands_answer_with_no_notice() {
    let harness = Harness::local_only(0).await;
    let id = harness.add_item().await;
    let desktop = desktop(&harness).await;
    // No notice reaches the grid or the viewer.
    let _opens = desktop.gate.hold_opens();
    let grid = desktop.core.grid(Place::All, 0, TextUnits::Utf8).unwrap();
    let viewer = grid.open(0);
    ready(&viewer).await;
    let shell = desktop.core.shell();
    shell.mark_triaged(id.to_string()).await.unwrap();
    until(&viewer, "triaged", |s| state_of(s).0 == Some(false)).await;
    shell.move_to_trash(id.to_string()).await.unwrap();
    until(&viewer, "in the Trash", |s| {
        s.status == ViewerStatus::Trashed
    })
    .await;
}

#[tokio::test]
async fn a_title_edit_shows_at_once_where_there_are_no_details_and_is_put_back_if_it_fails() {
    let harness = Harness::local_only(0).await;
    let owner = harness.owner();
    let id = harness.add_item().await;
    set(&owner, id, "title", FieldValue::Text("Before".into())).await;
    let desktop = desktop(&harness).await;
    let grid = desktop.core.grid(Place::All, 0, TextUnits::Utf8).unwrap();
    grid_ready(&grid).await;
    grid.show(0, 1);
    loaded(&grid, 0, 1).await;
    let title = |state: &ViewerState| state.item.as_ref().expect("an item").title.clone();
    let path = format!("/api/items/{id}/fields");
    let edits = desktop.gate.hold(HttpMethod::Patch, &path, At::Send);
    let named = |v: Arc<ItemViewer>, name: &'static str| async move {
        v.set_field(id.to_string(), "title".into(), text(name))
            .await
    };

    // An item not read yet.
    let reads = desktop
        .gate
        .hold(HttpMethod::Get, &format!("/api/items/{id}"), At::Send);
    let viewer = grid.open(0);
    reads.reached(1).await;
    let loading = spawn_edit(&viewer, |v| named(v, "Loading"));
    edits.reached(1).await;
    assert_eq!(viewer.state().details, None);
    assert_eq!(title(&viewer.state()).as_deref(), Some("Loading"));
    edits.release();
    assert_eq!(loading.await.unwrap(), Ok(()));
    reads.open();
    ready(&viewer).await;

    // One in the Trash.
    change(&owner, id, None, Some(true)).await;
    let viewer = desktop.core.viewer(id.to_string()).unwrap();
    until(&viewer, "in the Trash", |s| {
        s.status == ViewerStatus::Trashed
    })
    .await;
    let trashed = spawn_edit(&viewer, |v| named(v, "Trashed"));
    edits.reached(2).await;
    assert_eq!(title(&viewer.state()).as_deref(), Some("Trashed"));
    edits.open();
    assert_eq!(trashed.await.unwrap(), Ok(()));

    // And one that fails.
    *desktop.fail_once.lock().unwrap() = Some(format!("PATCH {path}"));
    assert!(matches!(
        named(viewer.clone(), "Failed").await,
        Err(EditError::NoAnswer { .. })
    ));
    until(&viewer, "the title put back", |s| {
        title(s).as_deref() == Some("Trashed")
    })
    .await;
}

// A grid under an open viewer (docs/design/core.md, "An item's state").

/// Records every state the grid announces.
#[derive(Default)]
struct GridStates(Mutex<Vec<GridState>>);

impl GridListener for GridStates {
    fn on_change(&self, state: GridState) -> Result<(), hoard_core::listener::ListenerError> {
        self.0.lock().unwrap().push(state);
        Ok(())
    }
}

impl GridStates {
    fn of(grid: &GridModel) -> Arc<GridStates> {
        let states = Arc::new(GridStates::default());
        grid.watch(states.clone());
        states
    }

    fn assert_no_pill(&self) {
        let states = self.0.lock().unwrap();
        assert!(states.iter().all(|state| !state.may_have_changed));
    }
}

/// The ids of the items the library holds in `place`, in its default order.
async fn held(client: &ApiClient, place: GridPlace) -> Vec<String> {
    let query = GridQuery {
        offset: 0,
        limit: Some(500),
        sort: None,
        until: None,
        only: None,
    };
    let range = client.grid(place, query).await.unwrap();
    range.items.iter().map(|item| item.id.to_string()).collect()
}

fn tile_id(tile: &Tile) -> Option<&str> {
    match tile {
        Tile::Item { item } => Some(&item.id),
        _ => None,
    }
}

/// Waits until the tiles from the first are the items `ids`.
async fn until_holds(grid: &GridModel, ids: &[String]) {
    until_grid(grid, "the library's items", |grid| {
        let tiles = grid.tiles(0, ids.len() as u64 + 1);
        grid.state().item_count == Some(ids.len() as u64)
            && tiles
                .iter()
                .map(tile_id)
                .eq(ids.iter().map(|id| Some(id.as_str())))
    })
    .await;
}

/// Steps to `position` and waits for its item, which must be `id`, and for the item's
/// read.
async fn step_to(viewer: &ItemViewer, position: u64, id: &str) -> ViewerState {
    viewer.go(position);
    let state = until(viewer, "the item at the position", |s| {
        s.position == Some(position) && s.item.is_some() && s.status != ViewerStatus::Loading
    })
    .await;
    assert_eq!(current(&state), id, "at {position}");
    state
}

/// Has every notice sent so far met by the grid, whose tile `tile` is loaded: they are met
/// in order, and the title set here shows with the last.
async fn notices_met(client: &ApiClient, grid: &GridModel, tile: u64) {
    let id = tile_id(&grid.tiles(tile, 1)[0]).unwrap().parse().unwrap();
    let title = format!("met {tile}");
    set(client, id, "title", FieldValue::Text(title.clone())).await;
    until_grid(grid, "the notices met", |g| tile_titled(g, tile, &title)).await;
}

/// 250 items in the library, a grid of `place` with its first tiles read and a viewer at
/// its first item; the ids the grid holds, in order.
struct Run {
    harness: Harness,
    desktop: Desktop,
    shell: Arc<ShellModel>,
    grid: Arc<GridModel>,
    viewer: Arc<ItemViewer>,
    ids: Vec<String>,
}

async fn run_of(place: Place, of: GridPlace) -> Run {
    let harness = Harness::local_only(0).await;
    let owner = harness.owner();
    for _ in 0..250 {
        let id = harness.add_item().await;
        if place == Place::Trash {
            change(&owner, id, None, Some(true)).await;
        }
    }
    run_in(harness, place, of).await
}

/// As [`run_of`], in a library that has its items.
async fn run_in(harness: Harness, place: Place, of: GridPlace) -> Run {
    let ids = held(&harness.owner(), of).await;
    assert_eq!(ids.len(), 250);
    let desktop = desktop(&harness).await;
    let grid = desktop.core.grid(place, 0, TextUnits::Utf8).unwrap();
    grid_ready(&grid).await;
    grid.show(0, 10);
    loaded(&grid, 0, 200).await;
    let viewer = grid.open(0);
    ready(&viewer).await;
    wait_for_stream(&desktop).await;
    let shell = desktop.core.shell();
    Run {
        harness,
        desktop,
        shell,
        grid,
        viewer,
        ids,
    }
}

#[derive(Debug, Clone, Copy)]
enum Act {
    Trash,
    Mark,
    Restore,
    Delete,
}

/// Goes through a grid of `place` with a viewer, doing `acts` in turn to the first items,
/// then drops the viewer.
async fn going_through(place: Place, of: GridPlace, acts: [Act; 4]) {
    let run = run_of(place, of).await;
    let (grid, viewer, ids) = (&run.grid, run.viewer.clone(), &run.ids);
    let states = GridStates::of(grid);
    assert_eq!(
        grid.tiles(200, 1),
        [Tile::Waiting],
        "a page not read before"
    );
    for (position, act) in acts.into_iter().enumerate() {
        step_to(&viewer, position as u64, &ids[position]).await;
        let id = ids[position].clone();
        match act {
            Act::Trash => run.shell.move_to_trash(id).await,
            Act::Mark => run.shell.mark_triaged(id).await,
            Act::Restore => run.shell.restore(id).await,
            Act::Delete => run.shell.delete_for_good(id).await,
        }
        .unwrap();
    }
    for (position, id) in ids.iter().enumerate() {
        let state = step_to(&viewer, position as u64, id).await;
        assert_eq!(state.count, Some(250));
        assert_eq!(state.has_next, position < 249);
    }
    let owner = run.harness.owner();
    notices_met(&owner, grid, 249).await;
    assert_eq!(grid.state().item_count, Some(250));

    drop(run.viewer);
    drop(viewer);
    grid.show(0, 250);
    let left = held(&owner, of).await;
    assert_eq!(left, ids[4..]);
    until_holds(grid, &left).await;
    states.assert_no_pill();
}

#[tokio::test]
async fn items_trashed_on_the_way_through_all_shift_nothing() {
    going_through(Place::All, GridPlace::All, [Act::Trash; 4]).await;
}

#[tokio::test]
async fn items_marked_on_the_way_through_the_inbox_shift_nothing() {
    let acts = [Act::Mark, Act::Trash, Act::Mark, Act::Mark];
    going_through(Place::Inbox, GridPlace::Inbox, acts).await;
}

#[tokio::test]
async fn items_restored_and_deleted_on_the_way_through_the_trash_shift_nothing() {
    let acts = [Act::Restore, Act::Delete, Act::Restore, Act::Delete];
    going_through(Place::Trash, GridPlace::Trash, acts).await;
}

#[tokio::test]
async fn items_untagged_on_the_way_through_a_tag_shift_nothing() {
    let harness = Harness::local_only(0).await;
    let owner = harness.owner();
    let art = NewTag {
        name: "art".into(),
        parent: None,
    };
    let art = owner.make_tag(art).await.unwrap().id;
    for _ in 0..250 {
        let change = ItemTagsChange {
            add: vec![TagChoice::Id(art)],
            remove: vec![],
        };
        let id = harness.add_item().await;
        owner.change_item_tags(id, change).await.unwrap();
    }
    // The tag holds what All holds, in the same order.
    let run = run_in(harness, Place::Tag { id: art.0 }, GridPlace::All).await;
    let (grid, viewer, ids) = (&run.grid, run.viewer.clone(), &run.ids);
    let owner = run.harness.owner();
    let states = GridStates::of(grid);
    assert_eq!(
        grid.tiles(200, 1),
        [Tile::Waiting],
        "a page not read before"
    );
    let untagged = [0, 1, 7, 99, 100, 220];
    for (position, id) in ids.iter().enumerate() {
        let state = step_to(&viewer, position as u64, id).await;
        assert_eq!(state.count, Some(250));
        assert_eq!(state.has_next, position < 249);
        if untagged.contains(&position) {
            viewer.remove_tag(id.clone(), art.0).await.unwrap();
            notices_met(&owner, grid, position as u64 + 1).await;
        }
    }
    // Back through what was read before the last left.
    for position in [221, 220, 101, 100, 99, 98, 7, 0] {
        step_to(&viewer, position as u64, &ids[position]).await;
    }
    assert_eq!(grid.state().item_count, Some(250));

    drop(run.viewer);
    drop(viewer);
    grid.show(0, 250);
    let left: Vec<String> = (ids.iter().enumerate())
        .filter(|(position, _)| !untagged.contains(position))
        .map(|(_, id)| id.clone())
        .collect();
    until_holds(grid, &left).await;
    states.assert_no_pill();
}

#[tokio::test]
async fn a_departed_item_is_stepped_back_to_and_an_undo_puts_it_back_in_the_run() {
    let run = run_of(Place::Inbox, GridPlace::Inbox).await;
    let (shell, viewer, ids) = (&run.shell, &run.viewer, &run.ids);
    let states = GridStates::of(&run.grid);
    shell.move_to_trash(ids[0].clone()).await.unwrap();
    shell.mark_triaged(ids[1].clone()).await.unwrap();
    shell.move_to_trash(ids[2].clone()).await.unwrap();
    shell.delete_for_good(ids[2].clone()).await.unwrap();
    shell.move_to_trash(ids[3].clone()).await.unwrap();
    step_to(viewer, 4, &ids[4]).await;
    for (position, status) in [
        (0, ViewerStatus::Trashed),
        (1, ViewerStatus::Ready),
        (2, ViewerStatus::Gone),
        (3, ViewerStatus::Trashed),
    ] {
        step_to(viewer, position, &ids[position as usize]).await;
        until(viewer, "its status", |s| s.status == status).await;
    }
    assert_eq!(viewer.state().tile_after, Some(0));

    // The undo of three of them, seen by the viewer on the last.
    shell.restore(ids[0].clone()).await.unwrap();
    shell.return_to_inbox(ids[1].clone()).await.unwrap();
    shell.restore(ids[3].clone()).await.unwrap();
    assert_eq!(viewer.state().tile_after, Some(2));
    ready(viewer).await;
    for (position, id) in ids.iter().enumerate() {
        step_to(viewer, position as u64, id).await;
    }
    notices_met(&run.harness.owner(), &run.grid, 249).await;
    states.assert_no_pill();
}

#[tokio::test]
async fn the_grid_reloads_when_its_last_viewer_is_dropped_and_keeps_its_tiles_until_then() {
    let run = run_of(Place::All, GridPlace::All).await;
    let (grid, ids) = (&run.grid, &run.ids);
    let states = GridStates::of(grid);
    let other = grid.open(7);
    ready(&other).await;
    run.shell.move_to_trash(ids[0].clone()).await.unwrap();
    run.shell.move_to_trash(ids[5].clone()).await.unwrap();
    notices_met(&run.harness.owner(), grid, 9).await;
    let reads = run
        .desktop
        .gate
        .hold(HttpMethod::Get, "/api/places/all/items", At::Send);

    // Another viewer is open: the departed stay, as they would not in a reload.
    drop(run.viewer);
    assert_eq!(grid.state().item_count, Some(250));
    assert_eq!(tile_id(&grid.tiles(0, 1)[0]), Some(ids[0].as_str()));

    drop(other);
    let left: Vec<String> = [&ids[1..5], &ids[6..]].concat();
    let shown = |grid: &GridModel| -> Vec<Option<String>> {
        let tiles = grid.tiles(0, 10);
        tiles
            .iter()
            .map(|t| tile_id(t).map(str::to_owned))
            .collect()
    };
    let first: Vec<Option<String>> = left[..10].iter().cloned().map(Some).collect();
    assert_eq!(grid.state().item_count, Some(248));
    assert_eq!(shown(grid), first, "before anything is read");
    // The reload's first read is out, and what is shown stays.
    reads.reached(1).await;
    assert_eq!(shown(grid), first);
    reads.open();
    grid.show(0, 248);
    until_holds(grid, &left).await;
    assert_eq!(held(&run.harness.owner(), GridPlace::All).await, left);
    states.assert_no_pill();
}

#[tokio::test]
async fn the_tile_after_is_the_one_the_grid_then_holds_for_the_item() {
    let harness = Harness::local_only(0).await;
    let owner = harness.owner();
    let mut items = Vec::new();
    for _ in 0..4 {
        items.push(harness.add_item().await);
    }
    let mut made = Vec::new();
    for (name, parent) in [("Hands", None), ("Left", Some(0)), ("Right", Some(0))] {
        let parent = parent.map(|at: usize| made[at]);
        let new = NewCollection {
            name: name.into(),
            parent,
            smart: None,
        };
        made.push(owner.make_collection(new).await.unwrap().id);
    }
    let filed = CollectionItemsChange {
        add: items.clone(),
        ..Default::default()
    };
    owner.change_collection_items(made[0], filed).await.unwrap();
    let desktop = desktop(&harness).await;
    let shell = desktop.core.shell();
    let path = format!("/api/collections/{}/items", made[0].0);
    let reads = desktop.gate.hold(HttpMethod::Get, &path, At::Send);
    let grid = desktop
        .core
        .grid(Place::Collection { id: made[0].0 }, 0, TextUnits::Utf8)
        .unwrap();
    let viewer = grid.open(0);
    reads.reached(1).await;
    assert_eq!(viewer.state().tile_after, None, "the count is not known");
    reads.open();
    let state = ready(&viewer).await;
    assert_eq!((state.tile, state.tile_after), (Some(2), Some(2)));

    let trash = async |at: usize| shell.move_to_trash(items[at].to_string()).await.unwrap();
    let tiles = |at: u64| {
        viewer.go(at);
        let state = viewer.state();
        assert_eq!(state.tile, Some(2 + at), "the run's tile stays");
        state.tile_after
    };
    trash(1).await;
    // Before the departed one, the departed itself, and after it.
    assert_eq!(
        [0, 1, 2, 3].map(tiles),
        [Some(2), Some(3), Some(3), Some(4)]
    );
    trash(3).await;
    assert_eq!(tiles(3), Some(3), "the last departed: the last tile");
    // The grid then holds it.
    assert_eq!(tiles(2), Some(3));
    let again = grid.open(2);
    trash(0).await;
    trash(2).await;
    assert_eq!([0, 1, 2, 3].map(tiles), [None; 4], "no item is left");
    drop(again);
    shell.restore(items[2].to_string()).await.unwrap();
    let after = tiles(2).unwrap();
    drop(viewer);
    until_grid(&grid, "the item at its tile", |grid| {
        let tiles = grid.tiles(after, 1);
        grid.state().item_count == Some(1)
            && tiles.first().and_then(tile_id) == Some(items[2].to_string().as_str())
    })
    .await;

    let one = desktop.core.viewer(items[0].to_string()).unwrap();
    until(&one, "in the Trash", |s| s.status == ViewerStatus::Trashed).await;
    assert_eq!(one.state().tile_after, None);
}

#[tokio::test]
async fn an_item_taken_out_of_a_page_not_read_again_yet_keeps_its_place() {
    let run = run_of(Place::All, GridPlace::All).await;
    let (grid, viewer, ids) = (&run.grid, &run.viewer, &run.ids);
    let states = GridStates::of(grid);
    step_to(viewer, 210, &ids[210]).await;
    loaded(grid, 200, 50).await;
    // The reload's first read lands, and the read of the viewer's page is held.
    let reads = run
        .desktop
        .gate
        .hold(HttpMethod::Get, "/api/places/all/items", At::Send);
    grid.reload();
    reads.reached(1).await;
    reads.release();
    reads.reached(2).await;
    run.shell.move_to_trash(ids[210].clone()).await.unwrap();
    reads.open();
    until(viewer, "in the Trash", |s| {
        s.status == ViewerStatus::Trashed
    })
    .await;
    until_grid(grid, "the reload's end", |g| !g.state().refreshing).await;
    loaded(grid, 200, 50).await;
    let state = viewer.state();
    assert_eq!((state.position, state.count), (Some(210), Some(250)));
    assert_eq!(current(&state), ids[210]);

    viewer.next();
    let state = until(viewer, "an item", |s| s.item.is_some()).await;
    assert_eq!(state.position, Some(211));
    assert_eq!(current(&state), ids[211]);
    for position in 205..250 {
        step_to(viewer, position, &ids[position as usize]).await;
    }
    notices_met(&run.harness.owner(), grid, 249).await;
    states.assert_no_pill();
}

#[tokio::test]
async fn a_reload_under_an_open_viewer_skips_nothing_after_items_were_taken_out() {
    let run = run_of(Place::All, GridPlace::All).await;
    let (grid, viewer, ids) = (&run.grid, &run.viewer, &run.ids);
    let states = GridStates::of(grid);
    for id in &ids[..3] {
        run.shell.move_to_trash(id.clone()).await.unwrap();
    }
    step_to(viewer, 5, &ids[5]).await;
    grid.reload();
    until_grid(grid, "the reload's end", |g| !g.state().refreshing).await;
    let state = viewer.state();
    assert_eq!((state.position, state.count), (Some(5), Some(250)));
    assert_eq!((state.tile, state.tile_after), (Some(5), Some(2)));

    viewer.next();
    let state = until(viewer, "an item", |s| s.item.is_some()).await;
    assert_eq!((state.position, state.count), (Some(6), Some(250)));
    assert_eq!(current(&state), ids[6]);
    for (position, id) in ids.iter().enumerate() {
        step_to(viewer, position as u64, id).await;
    }
    notices_met(&run.harness.owner(), grid, 249).await;
    states.assert_no_pill();
}

#[tokio::test]
async fn stepping_without_waiting_has_two_reads_out_at_most_and_ends_on_the_last_item() {
    let run = run_of(Place::All, GridPlace::All).await;
    let (viewer, ids) = (&run.viewer, &run.ids);
    run.grid.show(0, 250);
    loaded(&run.grid, 0, 250).await;
    let made = || {
        let requests = run.desktop.requests.lock().unwrap();
        let of_an_item = |r: &&String| r.starts_with("GET /API/ITEMS/");
        requests.iter().filter(of_an_item).count()
    };
    let before = made();
    // Every read of an item from now on is held.
    let reads = run.desktop.gate.hold(HttpMethod::Get, "", At::Send);
    for _ in 1..250 {
        viewer.next();
    }
    assert_eq!(viewer.state().position, Some(249));
    assert_eq!(current(&viewer.state()), ids[249]);
    reads.reached(2).await;
    // Only the end of one lets another start, and that is for the item now shown.
    reads.release();
    reads.reached(3).await;
    assert_eq!(made() - before, 3);
    reads.open();
    let state = ready(viewer).await;
    assert_eq!(current(&state), ids[249]);
    assert_eq!(made() - before, 3, "the items stepped over are not read");
}

/// The names of the collections the details list.
fn collection_names(state: &ViewerState) -> Vec<String> {
    let collections = state.details.iter().flat_map(|d| &d.collections);
    collections.map(|c| c.name.clone()).collect()
}

async fn filed_in(owner: &ApiClient, name: &str, item: Option<ItemId>) -> CollectionId {
    let new = NewCollection {
        name: name.into(),
        parent: None,
        smart: None,
    };
    let made = owner.make_collection(new).await.unwrap().id;
    if let Some(item) = item {
        let add = CollectionItemsChange {
            add: vec![item],
            ..Default::default()
        };
        owner.change_collection_items(made, add).await.unwrap();
    }
    made
}

#[tokio::test]
async fn a_collection_filed_into_shows_after_its_answer_and_one_taken_out_of_at_once() {
    let harness = Harness::local_only(0).await;
    let owner = harness.owner();
    let id = harness.add_item().await;
    let old = filed_in(&owner, "Old", Some(id)).await;
    let new = filed_in(&owner, "New", None).await;
    let desktop = desktop(&harness).await;
    // No notice reaches the viewer.
    let _opens = desktop.gate.hold_opens();
    let viewer = desktop.core.viewer(id.to_string()).unwrap();
    ready(&viewer).await;
    assert_eq!(collection_names(&viewer.state()), ["Old"]);

    let path = format!("/api/collections/{}/items", new.0);
    let adding = desktop.gate.hold(HttpMethod::Patch, &path, At::Send);
    let filing = spawn_edit(&viewer, move |v| async move {
        v.file(id.to_string(), new.0).await
    });
    adding.reached(1).await;
    assert_eq!(collection_names(&viewer.state()), ["Old"], "not yet");
    let taking = spawn_edit(&viewer, move |v| async move {
        v.unfile(id.to_string(), old.0).await
    });
    until(&viewer, "the collection gone at once", |s| {
        collection_names(s).is_empty()
    })
    .await;
    adding.open();
    assert_eq!(filing.await.unwrap(), Ok(()));
    assert_eq!(taking.await.unwrap(), Ok(()));
    until(&viewer, "the one filed into", |s| {
        collection_names(s) == ["New"]
    })
    .await;
    // In the order made.
    let sent: Vec<_> = desktop
        .bodies
        .lock()
        .unwrap()
        .iter()
        .filter(|b| b.starts_with("PATCH /api/collections/"))
        .cloned()
        .collect();
    assert_eq!(
        sent,
        [
            format!(r#"PATCH {path} {{"add":["{id}"]}}"#),
            format!(
                r#"PATCH /api/collections/{}/items {{"remove":["{id}"]}}"#,
                old.0
            ),
        ]
    );

    // A collection that is no more.
    let request = hoard_api::CollectionsDelete {
        collections: vec![old],
    };
    owner.delete_collections(request).await.unwrap();
    for refused in [
        viewer.file(id.to_string(), old.0).await,
        viewer.unfile(id.to_string(), old.0).await,
    ] {
        assert!(
            matches!(refused, Err(EditError::Refused { .. })),
            "{refused:?}"
        );
    }
}

#[tokio::test]
async fn an_unfile_a_viewer_role_may_not_make_is_put_back() {
    let harness = Harness::start().await;
    let id = harness.add_item().await;
    let owner = harness.owner();
    let old = filed_in(&owner, "Old", Some(id)).await;
    // A viewer's core over a gate, which the bundled one's is not.
    let dir = Scratch::new();
    let gate = GatedClient::new(harness.tcp());
    let (store, client) = (dir.path().join("device"), gate.clone());
    let core = tokio::task::spawn_blocking(move || {
        let secrets = Arc::new(MemorySecretStore::new());
        let store = store.to_string_lossy().into_owned();
        HoardCore::new(client, secrets, store, None, None).expect("a core starts")
    })
    .await
    .unwrap();
    let invite = InviteRequest {
        name: "Ada".into(),
        role: Role::Viewer,
    };
    let link = owner.invite(invite).await.unwrap().link;
    core.pair(link, "Phone".into()).await.unwrap();
    let viewer = core.viewer(id.to_string()).unwrap();
    ready(&viewer).await;

    let path = format!("/api/collections/{}/items", old.0);
    let held = gate.hold(HttpMethod::Patch, &path, At::Send);
    let taking = spawn_edit(&viewer, move |v| async move {
        v.unfile(id.to_string(), old.0).await
    });
    held.reached(1).await;
    until(&viewer, "the collection gone at once", |s| {
        collection_names(s).is_empty()
    })
    .await;
    held.open();
    assert_eq!(taking.await.unwrap(), Err(EditError::NotAllowed));
    assert_eq!(collection_names(&viewer.state()), ["Old"], "put back");
}

#[tokio::test]
async fn a_filing_given_before_a_step_is_still_sent() {
    let harness = Harness::local_only(0).await;
    let owner = harness.owner();
    let ids = three(&harness).await;
    let (first, second) = (ids[0], ids[1]);
    let old = filed_in(&owner, "Old", Some(first)).await;
    let into = filed_in(&owner, "Into", None).await;
    let desktop = desktop(&harness).await;
    let grid = desktop.core.grid(Place::All, 0, TextUnits::Utf8).unwrap();
    grid_ready(&grid).await;
    loaded(&grid, 0, 3).await;
    let viewer = grid.open(0);
    ready(&viewer).await;
    let path = format!("/api/collections/{}/items", into.0);
    let held = desktop.gate.hold(HttpMethod::Patch, &path, At::Send);
    let filing = spawn_edit(&viewer, move |v| async move {
        v.file(first.to_string(), into.0).await
    });
    held.reached(1).await;
    // Behind the held one, and taken once it shows.
    let taking = spawn_edit(&viewer, move |v| async move {
        v.unfile(first.to_string(), old.0).await
    });
    until(&viewer, "the second taken", |s| {
        collection_names(s).is_empty()
    })
    .await;
    viewer.next();
    until(&viewer, "the next item", |s| {
        current(s) == second.to_string()
    })
    .await;
    held.open();
    assert_eq!(filing.await.unwrap(), Ok(()));
    assert_eq!(taking.await.unwrap(), Ok(()));
    let item = owner.item(first).await.unwrap();
    let collections: Vec<_> = item.collections.iter().map(|c| c.id).collect();
    assert_eq!(collections, [into]);
}
