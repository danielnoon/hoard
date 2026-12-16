//! The viewer view-model, against a real `hoard-server`.

use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use hoard_api::{
    CollectionId, CollectionItemsChange, FieldType, FieldValue, InviteRequest, ItemFieldSet,
    ItemFieldsChange, ItemId, ItemStateChange, ItemTagsChange, Kind, NewCollection, NewField,
    NewTag, Role, TagChoice,
};
use hoard_core::api::ApiClient;
use hoard_core::grid::{GridFailure, GridModel, GridStatus, ItemKind, Tile};
use hoard_core::libraries::HoardCore;
use hoard_core::query::TextUnits;
use hoard_core::secrets::MemorySecretStore;
use hoard_core::shell::Place;
use hoard_core::viewer::{DetailsValue, ItemViewer, ViewerState, ViewerStatus};

mod support;
use support::scratch::Scratch;
use support::{Counting, Harness};

const SOON: Duration = Duration::from_secs(5);

struct Desktop {
    core: Arc<HoardCore>,
    open: Arc<std::sync::atomic::AtomicUsize>,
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
        _urls: urls,
        _dir: dir,
    }
}

/// A core paired as a new user with `role`; its client is for that user's device.
async fn paired(harness: &Harness, name: &str, role: Role) -> ApiClient {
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
    std::mem::forget((dir, core));
    client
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
        value("artist").value,
        DetailsValue::Text {
            value: "Ann".into()
        }
    );
    assert_eq!(
        value("source").value,
        DetailsValue::Url {
            value: "https://example.org/a".into()
        }
    );
    assert_eq!(value("rating").value, DetailsValue::Rating { value: 4 });
    assert_eq!(value("date").value, DetailsValue::Date { ms: 1_000 });
    let DetailsValue::Moment { by, .. } = value("added").value else {
        panic!("a moment")
    };
    assert!(by.is_some());
    let DetailsValue::Moment { by, .. } = value("changed").value else {
        panic!("a moment")
    };
    assert_eq!(by.as_deref(), Some("Ada"));
    let weight = value("weight");
    assert_eq!(weight.name.as_deref(), Some("Weight"));
    assert_eq!(weight.value, DetailsValue::Number { value: 2.5 });
    assert_eq!(
        value("mood").value,
        DetailsValue::Choice {
            name: "Calm".into()
        }
    );
    assert_eq!(value("seen").value, DetailsValue::YesNo { value: true });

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
async fn an_item_changed_elsewhere_is_read_again_in_place_and_one_trashed_is_gone() {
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
    let state = until(&viewer, "gone", |s| s.status == ViewerStatus::Gone).await;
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
async fn nothing_moves_under_an_open_viewer_and_gone_is_undone_by_a_restore() {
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

    // This device's own change: the grid does not reload, it may have changed.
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
    let state = until(&viewer, "gone", |s| s.status == ViewerStatus::Gone).await;
    assert_eq!(state.position, Some(1));
    assert_eq!(current(&state), image.to_string());
    assert!(grid.state().may_have_changed);
    assert_eq!(grid.state().item_count, Some(3));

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
    until(&viewer, "gone again", |s| s.status == ViewerStatus::Gone).await;
    viewer.next();
    let state = until(&viewer, "the video", |s| {
        s.item.as_ref().is_some_and(|i| i.id == video.to_string())
            && s.status == ViewerStatus::Ready
    })
    .await;
    assert_eq!(state.position, Some(2));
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
