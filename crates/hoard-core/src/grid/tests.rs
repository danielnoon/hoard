//! What a grid's tasks send, over a server that answers from memory: the test can see
//! when a grid has no task left that could send more.

use std::sync::Weak;
use std::time::Duration;

use hoard_api::{CollectionKind, GridItem as ApiItem, Kind};

use super::*;
use crate::http::testing::{At, GatedClient, HANG};
use crate::http::{
    HttpClient, HttpError, HttpMethod, HttpRequest, HttpResponse, HttpResponseHead, OpenResponse,
    StreamTimeouts,
};
use crate::libraries::HoardCore;
use crate::secrets::MemorySecretStore;

/// A library with one collection, 7, which holds one item, and another, 8, of 300, whose
/// IDs alone are answered with one more than was asked for. A search matches nothing, a
/// summary and a reorder of 8 panic, and no event stream ever opens, so that no notice reaches a grid.
struct Server;

#[async_trait::async_trait]
impl HttpClient for Server {
    async fn send(&self, request: HttpRequest, _: Duration) -> Result<HttpResponse, HttpError> {
        let url = request.url.split('?').next().unwrap_or_default();
        let path = url.rsplit_once("/api/").map_or("", |(_, path)| path);
        let range = |items: Vec<ApiItem>| {
            serde_json::json!({
                "total": items.len(), "offset": 0, "sort": "collection",
                "default_sort": "collection", "until": null, "items": items,
            })
        };
        let ids = request.url.contains("only=ids");
        let of_many = |count: usize| {
            let item = |n: usize| ItemId::from_bytes((n as u128).to_be_bytes());
            (0..count).map(item).collect::<Vec<_>>()
        };
        let body = match path {
            "collections/8/items" if request.method == HttpMethod::Patch => panic!("a reorder"),
            "collections/8/items" if ids => serde_json::json!({
                "total": 300, "offset": 250, "until": null, "ids": of_many(11),
            }),
            "collections/8/items" => {
                let mut first = range(of_many(100).into_iter().map(item).collect());
                first["total"] = 300.into();
                first
            }
            "server-info" => serde_json::json!({
                "api_version": hoard_api::API_VERSION, "server_version": "1",
                "library_name": "lounge", "library_id": "ab".repeat(16),
            }),
            "me" => serde_json::json!({
                "user": {"id": 1, "name": "ann", "role": "admin", "sensitive_granted": false,
                    "owner": true, "created_at": 1},
                "device": {"id": 2, "user_id": 1, "name": "Phone", "local": true,
                    "shows_sensitive": false, "created_at": 1, "last_seen_at": null},
                "capabilities": [], "sees_sensitive": false, "addresses": [],
            }),
            "fields" => serde_json::json!([]),
            "collections/7" | "collections/8" => serde_json::json!({
                "id": 7, "name": "Hands", "kind": CollectionKind::Regular, "parent": null,
                "path": [], "item_count": 1, "query": null, "sort": null,
            }),
            "collections" => serde_json::json!({
                "total": 0, "offset": 0, "until": null, "collections": [],
            }),
            "collections/7/items" => range(vec![item(ItemId::new_v7(1, [0; 10]))]),
            "search" => range(Vec::new()),
            "items/summary" => panic!("a summary"),
            _ => return Err(refused()),
        };
        Ok(HttpResponse {
            head: HttpResponseHead {
                status: 200,
                headers: Vec::new(),
            },
            body: body.to_string().into_bytes(),
        })
    }

    async fn open(&self, _: HttpRequest, _: StreamTimeouts) -> Result<OpenResponse, HttpError> {
        std::future::pending().await
    }
}

fn item(id: ItemId) -> ApiItem {
    ApiItem {
        id,
        kind: Kind::Image,
        title: Some("red".into()),
        file_name: None,
        duration_ms: None,
        file: None,
        page_count: 1,
        has_original: false,
        sensitive: false,
        sort_value: None,
    }
}

fn refused() -> HttpError {
    HttpError::Connect {
        detail: "refused".into(),
    }
}

/// A core with [`Server`] as its bundled library, and the gate its requests pass.
async fn core(name: &str) -> (Arc<HoardCore>, Arc<GatedClient>) {
    let gate = GatedClient::new(Arc::new(Server));
    let dir = std::env::temp_dir().join(format!("hoard-core-grid-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let (http, dir) = (gate.clone(), dir.to_string_lossy().into_owned());
    // It reads the library before it returns: off the runtime's threads.
    let core = tokio::task::spawn_blocking(move || {
        HoardCore::new(
            http.clone(),
            Arc::new(MemorySecretStore::new()),
            dir,
            Some(http),
            None,
        )
        .unwrap()
    })
    .await
    .unwrap();
    (core, gate)
}

/// Waits until `ok`, which nothing announces.
async fn until(what: &str, ok: impl Fn() -> bool) {
    tokio::time::timeout(HANG, async {
        while !ok() {
            tokio::task::yield_now().await;
        }
    })
    .await
    .expect(what);
}

/// Waits until the grid's reads are over: what holds its `Inner` is the model and the
/// tasks that tell its state and follow its events.
async fn quiet(inner: &Weak<Inner>) {
    until("a read did not end", || inner.strong_count() == 3).await;
}

#[tokio::test]
async fn a_grid_dropped_with_a_read_out_starts_no_read_when_it_answers() {
    let (core, gate) = core("dropped").await;
    // The answer to the grid's read of the fields is held.
    let fields = gate.hold(HttpMethod::Get, "/api/fields", At::Answer);
    let grid = core.grid(Place::All, 0, TextUnits::Utf8).unwrap();
    fields.reached(1).await;
    // The first page is read once the fields answer.
    let inner = Arc::downgrade(&grid.inner);
    drop(grid);
    fields.open();
    until("the grid stayed", || inner.strong_count() == 0).await;
    let log = gate.log();
    let held = log.iter().position(|r| r == "GET /api/fields").unwrap();
    let after: Vec<_> = log[held + 1..]
        .iter()
        .filter(|r| *r != "GET /api/events")
        .collect();
    assert!(after.is_empty(), "{log:?}");
}

#[tokio::test]
async fn a_search_over_a_place_already_read_costs_one_request_and_is_empty_at_once() {
    let (core, gate) = core("search").await;
    let grid = core
        .grid(Place::Collection { id: 7 }, 0, TextUnits::Utf8)
        .unwrap();
    let inner = Arc::downgrade(&grid.inner);
    grid.show(0, 4);
    until("the item was not read", || {
        matches!(grid.tiles(0, 1)[..], [Tile::Item { .. }])
    })
    .await;
    quiet(&inner).await;
    let before = gate.log().len();

    grid.set_search(Some(GridSearch {
        text: "title:none".into(),
        everywhere: false,
    }))
    .unwrap();
    until("no matches", || {
        matches!(
            grid.state().status,
            GridStatus::Empty {
                kind: EmptyKind::NoMatches { .. }
            }
        )
    })
    .await;
    assert_eq!(grid.state().item_count, Some(0));
    quiet(&inner).await;
    let sent: Vec<_> = gate.log()[before..]
        .iter()
        .filter(|r| *r != "GET /api/events")
        .cloned()
        .collect();
    assert_eq!(sent, ["GET /api/search"]);
}

#[tokio::test]
async fn a_range_answered_with_more_items_than_asked_for_is_given_up() {
    let (core, _gate) = core("more").await;
    let grid = core
        .grid(Place::Collection { id: 8 }, 0, TextUnits::Utf8)
        .unwrap();
    grid.show(0, 4);
    until("the items were not read", || {
        matches!(grid.tiles(0, 1)[..], [Tile::Item { .. }])
    })
    .await;
    grid.select(250, 259, true);
    let selection = || grid.state().selection.expect("a selection");
    until("the range was not read", || !selection().reading).await;
    assert_eq!((selection().count, selection().range_lost), (0, true));
}

#[tokio::test]
async fn a_summary_whose_read_panics_is_failed_and_is_read_again_only_when_asked() {
    let (core, gate) = core("summary").await;
    let grid = core
        .grid(Place::Collection { id: 7 }, 0, TextUnits::Utf8)
        .unwrap();
    let inner = Arc::downgrade(&grid.inner);
    grid.show(0, 4);
    until("the item was not read", || {
        matches!(grid.tiles(0, 1)[..], [Tile::Item { .. }])
    })
    .await;
    grid.select(0, 0, true);
    grid.summarise_selection(true);
    let failed = SelectionSummaryState::Failed { can_retry: true };
    for reads in 1..=2 {
        until("it is not failed", || {
            grid.state().selection.expect("a selection").summary == failed
        })
        .await;
        quiet(&inner).await;
        let log = gate.log();
        let sent = log.iter().filter(|r| *r == "POST /api/items/summary");
        assert_eq!(sent.count(), reads);
        grid.retry_summary();
    }
}

#[tokio::test]
async fn a_reorder_whose_sending_panics_is_failed_and_the_grid_reads_itself_again() {
    let (core, gate) = core("reorder").await;
    let grid = core
        .grid(Place::Collection { id: 8 }, 0, TextUnits::Utf8)
        .unwrap();
    let inner = Arc::downgrade(&grid.inner);
    grid.show(0, 4);
    until("the items were not read", || {
        grid.state().own_order && matches!(grid.tiles(0, 1)[..], [Tile::Item { .. }])
    })
    .await;
    quiet(&inner).await;
    let first = grid.tiles(0, 1);
    let read = |log: Vec<String>| {
        let pages = log.iter().filter(|r| *r == "GET /api/collections/8/items");
        pages.count()
    };
    let before = read(gate.log());
    // The second waits for the first, and is never sent.
    let steps = [
        grid.step_items(0, Step::Later),
        grid.step_items(0, Step::Later),
    ];
    let [one, two] = steps;
    for stepped in <[_; 2]>::from(tokio::join!(one, two)) {
        assert!(matches!(stepped, Err(FilingError::Failed { .. })));
    }
    quiet(&inner).await;
    assert!(read(gate.log()) > before);
    until("the library's order was not shown again", || {
        grid.tiles(0, 1) == first
    })
    .await;
}
