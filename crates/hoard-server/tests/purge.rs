//! Emptying the Trash: `POST /api/trash/empty` and the `purge` job it enqueues; deleting
//! one item in it: `DELETE /api/items/{id}` (docs/design/server.md, "Trash"); and the
//! `reconcile` job opening a library enqueues (docs/design/server.md, "Jobs"). What a
//! batch deletes and which blobs go with it is tested in `purge`'s unit tests.

mod support;

use std::time::Duration;

use hoard_api::{ItemId, Kind, Role};
use hoard_server::blobs::BlobId;
use hoard_server::events::{Next, Subscription};
use hoard_server::items::{self, NewItem, NewVersion};
use hoard_server::thumbnails::Size;
use hoard_server::{ServeOptions, Server};
use hyper::Method;
use serde_json::{Value, json};
use support::{HANG, ItemSpec, Paired, Reply, Scratch, TestServer};

/// How long a test waits for a job.
const JOB_WAIT: Duration = HANG;

const EMPTY: &str = "/api/trash/empty";

/// Asks to empty the Trash over the socket, as the owner, and returns the job's ID.
async fn empty(server: &TestServer) -> i64 {
    let reply = server.request(Method::POST, EMPTY).await;
    assert_eq!(reply.status, 202, "{reply:?}");
    reply.json()["job"].as_i64().expect("the job's ID")
}

/// Waits until no job is left, which is when each has succeeded; a failed one fails the
/// test.
async fn settled(server: &TestServer) {
    let waiting = async {
        loop {
            let failed = server
                .sql_integer("SELECT count(*) FROM jobs WHERE state = 'failed'")
                .await;
            assert_eq!(failed, 0, "a job failed");
            if server.sql_integer("SELECT count(*) FROM jobs").await == 0 {
                return;
            }
            #[allow(
                clippy::disallowed_methods,
                reason = "a poll: nothing announces that the jobs finished; JOB_WAIT bounds it"
            )]
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    };
    tokio::time::timeout(JOB_WAIT, waiting)
        .await
        .expect("the jobs finished");
}

/// The hub's events until the job `id` has succeeded: each `items_changed` with whether
/// it is hidden, and whether the job started.
async fn until_done(
    events: &mut hoard_server::events::Subscription,
    id: i64,
) -> Vec<(Value, bool)> {
    let mut notices = Vec::new();
    let reading = async {
        loop {
            let Some(Next::Event(published)) = events.next().await else {
                continue;
            };
            let event = serde_json::to_value(&published.event).unwrap();
            match event["type"].as_str().unwrap() {
                "items_changed" => notices.push((event, published.hidden)),
                "job" if event["job"] == id => {
                    assert_eq!(event["kind"], "purge", "{event}");
                    let state = &event["happened"]["state"];
                    assert_ne!(state, "failed", "{event}");
                    if state == "succeeded" {
                        return;
                    }
                }
                _ => {}
            }
        }
    };
    tokio::time::timeout(JOB_WAIT, reading)
        .await
        .expect("the purge succeeded");
    notices
}

#[tokio::test]
async fn emptying_the_trash_needs_empty_trash_and_answers_its_job() {
    let server = TestServer::start().await;
    let admin = server.pair("Ann", Role::Admin).await;
    let editor = server.pair("Ed", Role::Editor).await;

    let reply = server.device(&admin).send(Method::POST, EMPTY, None).await;
    assert_eq!(reply.status, 202, "{reply:?}");
    let answer = reply.json();
    assert!(answer["job"].is_i64(), "{answer}");
    assert_eq!(answer.as_object().unwrap().len(), 1, "{answer}");
    // Over the socket, the owner.
    empty(&server).await;

    let reply = server.device(&editor).send(Method::POST, EMPTY, None).await;
    assert_eq!(reply.status, 403, "{reply:?}");
    assert_eq!(reply.json()["code"], "forbidden");
    let reply = server.network(None).send(Method::POST, EMPTY, None).await;
    assert_eq!(reply.status, 401, "{reply:?}");
    assert_eq!(reply.json()["code"], "unauthenticated");
}

#[tokio::test]
async fn the_job_is_enqueued_with_the_request_and_names_the_device_that_asked() {
    let server = TestServer::start().await;
    let admin = server.pair("Ann", Role::Admin).await;
    // The gate held, the job waits, so its row can be read.
    let pin = server.state().blobs.pin().await;
    let before = hoard_server::accounts::now();
    let reply = server.device(&admin).send(Method::POST, EMPTY, None).await;
    let after = hoard_server::accounts::now();
    let job = reply.json()["job"].as_i64().unwrap();
    let payload = server
        .state()
        .database
        .read(move |connection| {
            connection.query_row(
                "SELECT kind, payload FROM jobs WHERE id = ?1",
                [job],
                |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)),
            )
        })
        .await
        .unwrap();
    assert_eq!(payload.0, "purge");
    let payload: Value = serde_json::from_str(&payload.1).unwrap();
    assert_eq!(payload["device"], admin.device.id);
    let until = payload["until"].as_i64().unwrap();
    assert!(before <= until && until <= after, "{payload}");
    drop(pin);
    settled(&server).await;
}

#[tokio::test]
async fn the_trash_as_it_was_asked_is_emptied_and_the_rest_kept() {
    let server = TestServer::start().await;
    let trashed = server
        .add_item(ItemSpec::titled("trashed").trashed_at(1))
        .await;
    let restored = server
        .add_item(ItemSpec::titled("restored").trashed_at(2))
        .await;
    let later = server.add_item(ItemSpec::titled("later")).await;
    let kept = server.add_item(ItemSpec::titled("kept")).await;

    // The purge waits at the gate while the Trash changes after the request.
    let pin = server.state().blobs.pin().await;
    empty(&server).await;
    // Restored through the API, and trashed one millisecond after the purge's `until`,
    // which the test writes itself.
    let until = server
        .sql_integer("SELECT json_extract(payload, '$.until') FROM jobs WHERE kind = 'purge'")
        .await;
    let reply = server
        .send(
            Method::PATCH,
            &format!("/api/items/{restored}"),
            json!({"trashed": false}),
        )
        .await;
    assert_eq!(reply.status, 204, "{reply:?}");
    server.trash_item_at(later, until + 1).await;
    drop(pin);
    settled(&server).await;

    assert_eq!(
        server.get(&format!("/api/items/{trashed}")).await.status,
        404
    );
    for id in [restored, later, kept] {
        assert_eq!(
            server.get(&format!("/api/items/{id}")).await.status,
            200,
            "{id}"
        );
    }
    assert_eq!(server.sql_integer("SELECT count(*) FROM blobs").await, 3);
}

#[tokio::test]
async fn each_batch_is_announced_with_the_device_that_asked_sensitive_items_apart() {
    let server = TestServer::start().await;
    let admin = server.pair("Ann", Role::Admin).await;
    let plain = server.add_item(ItemSpec::default().trashed_at(1)).await;
    let sensitive = server
        .add_item(ItemSpec::default().sensitive().trashed_at(2))
        .await;
    let mut stream = server.device(&admin).events(None).await;
    let mut hub = server.hub().subscribe(None);

    let reply = server.device(&admin).send(Method::POST, EMPTY, None).await;
    assert_eq!(reply.status, 202, "{reply:?}");
    let job = reply.json()["job"].as_i64().unwrap();
    let notice = |id: hoard_api::ItemId| {
        json!({
            "type": "items_changed", "items": [id.to_string()], "places": ["trash"],
            "device": admin.device.id,
        })
    };
    assert_eq!(
        until_done(&mut hub, job).await,
        vec![(notice(plain), false), (notice(sensitive), true)]
    );

    // The admin's stream does not show sensitive items: it carries the plain notice only.
    let mut seen = Vec::new();
    loop {
        let event = stream.data().await;
        if event["type"] == "job"
            && event["job"] == job
            && event["happened"]["state"] == "succeeded"
        {
            break;
        }
        if event["type"] == "items_changed" {
            seen.push(event);
        }
    }
    stream.quiet(&server).await;
    assert_eq!(seen, vec![notice(plain)]);
}

/// The gate, in the order it is there for: a commit pins the store, adopts bytes the
/// store already holds for an item in the Trash, the Trash is emptied, then the commit
/// writes its item and lets go. The purge waits, and the blob it would have removed is
/// named again by then.
#[tokio::test]
async fn a_blob_a_commit_adopts_again_is_not_removed_under_it() {
    let server = TestServer::start().await;
    let bytes = b"named again while the Trash is emptied";
    let blob = BlobId::of(bytes);
    let old = server
        .add_item(
            ItemSpec::default()
                .bytes(bytes, Some("text/plain"))
                .trashed_at(1),
        )
        .await;
    let state = server.state().clone();
    let mut hub = server.hub().subscribe(None);

    let pin = state.blobs.pin().await;
    let file = server.library().join("arrived");
    std::fs::write(&file, bytes).unwrap();
    let stored = state.blobs.adopt(&file).await.unwrap();
    assert_eq!(stored.id, blob);

    let job = empty(&server).await;
    // The purge has started, and is waiting at the gate.
    let started = async {
        loop {
            if let Some(Next::Event(published)) = hub.next().await {
                let event = serde_json::to_value(&published.event).unwrap();
                if event["type"] == "job"
                    && event["job"] == job
                    && event["happened"]["state"] == "started"
                {
                    return;
                }
            }
        }
    };
    tokio::time::timeout(JOB_WAIT, started)
        .await
        .expect("the purge started");
    tokio::time::timeout(
        JOB_WAIT,
        state
            .blobs
            .waiting()
            .wait_for(|waiting| waiting.removals == 1),
    )
    .await
    .expect("the purge is counted waiting at the gate")
    .unwrap();
    assert_eq!(
        server
            .sql_integer("SELECT count(*) FROM jobs WHERE kind = 'purge'")
            .await,
        1,
        "the purge is waiting"
    );

    let new = state
        .database
        .write(move |tx| {
            let owner = hoard_server::accounts::users::owner(tx)?;
            Ok::<_, rusqlite::Error>(
                items::create(
                    tx,
                    &NewItem {
                        pages: vec![NewVersion {
                            blob: stored,
                            file_name: None,
                            media_type: Some("text/plain".into()),
                            kind: Kind::Image,
                        }],
                        attachments: vec![],
                    },
                    owner.id,
                )
                .unwrap(),
            )
        })
        .await
        .unwrap();
    drop(pin);
    settled(&server).await;

    assert_eq!(server.get(&format!("/api/items/{old}")).await.status, 404);
    assert!(state.blobs.local_path(&blob).is_some());
    assert_eq!(server.sql_integer("SELECT count(*) FROM blobs").await, 1);
    let reply = server.get(&format!("/api/items/{new}/files/{blob}")).await;
    assert_eq!(reply.status, 200, "{reply:?}");
    assert_eq!(reply.body.as_ref(), bytes);
}

// Deleting one item.

fn path_of(item: ItemId) -> String {
    format!("/api/items/{item}")
}

/// Asks to delete `item` for good over the socket, as the owner.
async fn delete(server: &TestServer, item: ItemId) -> Reply {
    server.request(Method::DELETE, &path_of(item)).await
}

/// Asks the same in a task of its own, in process, as `paired`'s device.
fn delete_in_task(
    server: &TestServer,
    paired: &Paired,
    item: ItemId,
) -> tokio::task::JoinHandle<Reply> {
    let device = server.device(paired);
    tokio::spawn(async move { device.send(Method::DELETE, &path_of(item), None).await })
}

/// The answer of a request in a task.
async fn answer(request: tokio::task::JoinHandle<Reply>) -> Reply {
    tokio::time::timeout(HANG, request)
        .await
        .expect("the request was answered")
        .unwrap()
}

/// Waits until `count` removals are waiting at the store's gate, which a pin holds.
async fn removals_waiting(server: &TestServer, count: usize) {
    tokio::time::timeout(
        HANG,
        server
            .state()
            .blobs
            .waiting()
            .wait_for(|waiting| waiting.removals == count),
    )
    .await
    .expect("the removals are counted waiting at the gate")
    .unwrap();
}

/// Each `items_changed` published until now, with whether it is hidden: what comes
/// before a sentinel published now.
async fn notices(server: &TestServer, hub: &mut Subscription) -> Vec<(Value, bool)> {
    let sentinel = server.publish_sentinel();
    let mut seen = Vec::new();
    let reading = async {
        loop {
            let Some(Next::Event(published)) = hub.next().await else {
                continue;
            };
            let event = serde_json::to_value(&published.event).unwrap();
            if event["type"] != "items_changed" {
                continue;
            }
            if event["items"] == json!([sentinel]) {
                return;
            }
            seen.push((event, published.hidden));
        }
    };
    tokio::time::timeout(HANG, reading)
        .await
        .expect("the sentinel came");
    seen
}

/// The notice that `item` left the Trash for good, by `device`.
fn gone(item: ItemId, device: i64) -> Value {
    json!({
        "type": "items_changed", "items": [item.to_string()], "places": ["trash"],
        "device": device,
    })
}

fn write_thumbnails(server: &TestServer, blob: &BlobId) {
    for size in Size::ALL {
        server.write_thumbnail(blob, size, b"thumb");
    }
}

/// Whether the blob's file, small thumbnail and large thumbnail are there.
fn has_files(server: &TestServer, blob: &BlobId) -> [bool; 3] {
    let state = server.state();
    [
        state.blobs.local_path(blob).is_some(),
        state.thumbnails.path(blob, Size::Small).is_some(),
        state.thumbnails.path(blob, Size::Large).is_some(),
    ]
}

/// Lets the user see sensitive items, on this device of theirs.
async fn let_see_sensitive(server: &TestServer, paired: &Paired) {
    let path = format!("/api/users/{}", paired.user.id);
    let reply = server
        .send(Method::PATCH, &path, json!({"sensitive_granted": true}))
        .await;
    assert_eq!(reply.status, 200, "{reply:?}");
    let reply = server
        .device(paired)
        .send(
            Method::PATCH,
            "/api/me/device",
            Some(json!({"shows_sensitive": true})),
        )
        .await;
    assert_eq!(reply.status, 200, "{reply:?}");
}

#[tokio::test]
async fn deleting_a_trashed_item_removes_it_and_the_files_nothing_else_refers_to() {
    let server = TestServer::start().await;
    let (only, shared) = (b"only its own".as_slice(), b"shared".as_slice());
    let item = server
        .add_item(
            ItemSpec::default()
                .bytes(only, None)
                .attachment(shared, None)
                .trashed_at(1),
        )
        .await;
    let other = server
        .add_item(ItemSpec::default().bytes(shared, None))
        .await;
    let (only, shared) = (BlobId::of(only), BlobId::of(shared));
    write_thumbnails(&server, &only);
    write_thumbnails(&server, &shared);

    let reply = delete(&server, item).await;
    assert_eq!(reply.status, 204, "{reply:?}");
    assert!(reply.body.is_empty(), "{reply:?}");
    assert_eq!(has_files(&server, &only), [false; 3]);
    assert_eq!(has_files(&server, &shared), [true; 3]);
    let reply = server.get(&path_of(item)).await;
    assert_eq!(reply.status, 404, "{reply:?}");
    assert_eq!(server.get(&path_of(other)).await.status, 200);
    assert_eq!(server.sql_integer("SELECT count(*) FROM blobs").await, 1);

    // Gone, it is not found again.
    let reply = delete(&server, item).await;
    assert_eq!(reply.status, 404, "{reply:?}");
    assert_eq!(reply.json()["code"], "not_found");
}

#[tokio::test]
async fn an_item_that_is_not_in_the_trash_is_not_deleted() {
    let server = TestServer::start().await;
    let bytes = b"not in the Trash";
    let item = server
        .add_item(ItemSpec::default().bytes(bytes, None))
        .await;
    write_thumbnails(&server, &BlobId::of(bytes));
    let mut hub = server.hub().subscribe(None);

    let reply = delete(&server, item).await;
    assert_eq!(reply.status, 409, "{reply:?}");
    assert_eq!(reply.json()["code"], "not_trashed");
    assert_eq!(server.get(&path_of(item)).await.status, 200);
    assert_eq!(server.sql_integer("SELECT count(*) FROM blobs").await, 1);
    assert_eq!(has_files(&server, &BlobId::of(bytes)), [true; 3]);
    assert_eq!(notices(&server, &mut hub).await, vec![]);
}

#[tokio::test]
async fn an_item_that_is_not_there_or_is_hidden_from_the_caller_is_not_found() {
    let server = TestServer::start().await;
    let admin = server.pair("Ann", Role::Admin).await;
    let hidden = server
        .add_item(ItemSpec::default().sensitive().trashed_at(1))
        .await;
    // Hidden and not in the Trash: not found too, which says nothing of it.
    let untrashed = server.add_item(ItemSpec::default().sensitive()).await;
    for item in [ItemId::new_v7(1, [7; 10]), hidden, untrashed] {
        let reply = answer(delete_in_task(&server, &admin, item)).await;
        assert_eq!(reply.status, 404, "{reply:?}");
        assert_eq!(reply.json()["code"], "not_found");
    }
    assert_eq!(server.sql_integer("SELECT count(*) FROM items").await, 2);

    let_see_sensitive(&server, &admin).await;
    let mut hub = server.hub().subscribe(None);
    let reply = answer(delete_in_task(&server, &admin, hidden)).await;
    assert_eq!(reply.status, 204, "{reply:?}");
    assert_eq!(server.sql_integer("SELECT count(*) FROM items").await, 1);
    // Told only to those who see sensitive items.
    assert_eq!(
        notices(&server, &mut hub).await,
        vec![(gone(hidden, admin.device.id), true)]
    );
}

#[tokio::test]
async fn deleting_an_item_needs_empty_trash() {
    let server = TestServer::start().await;
    let editor = server.pair("Ed", Role::Editor).await;
    let bytes = b"kept from an editor";
    let item = server
        .add_item(ItemSpec::default().bytes(bytes, None).trashed_at(1))
        .await;

    let reply = answer(delete_in_task(&server, &editor, item)).await;
    assert_eq!(reply.status, 403, "{reply:?}");
    assert_eq!(reply.json()["code"], "forbidden");
    let reply = server
        .network(None)
        .send(Method::DELETE, &path_of(item), None)
        .await;
    assert_eq!(reply.status, 401, "{reply:?}");
    assert_eq!(reply.json()["code"], "unauthenticated");

    assert_eq!(server.get(&path_of(item)).await.status, 200);
    assert!(
        server
            .state()
            .blobs
            .local_path(&BlobId::of(bytes))
            .is_some()
    );
}

#[tokio::test]
async fn a_deleted_item_is_announced_once_with_the_device_that_asked() {
    let server = TestServer::start().await;
    let admin = server.pair("Ann", Role::Admin).await;
    let ready = server.add_item(ItemSpec::default().trashed_at(1)).await;
    let processing = server
        .add_item(ItemSpec::default().processing().trashed_at(2))
        .await;
    let mut hub = server.hub().subscribe(None);
    for item in [ready, processing] {
        let reply = answer(delete_in_task(&server, &admin, item)).await;
        assert_eq!(reply.status, 204, "{reply:?}");
    }
    assert_eq!(
        notices(&server, &mut hub).await,
        vec![
            (gone(ready, admin.device.id), false),
            (gone(processing, admin.device.id), false),
        ]
    );
    assert_eq!(server.sql_integer("SELECT count(*) FROM items").await, 0);
}

/// As `a_blob_a_commit_adopts_again_is_not_removed_under_it`, for one item.
#[tokio::test]
async fn a_blob_a_commit_adopts_again_is_not_removed_by_a_delete_that_waits() {
    let server = TestServer::start().await;
    let admin = server.pair("Ann", Role::Admin).await;
    let bytes = b"named again while its item is deleted";
    let blob = BlobId::of(bytes);
    let old = server
        .add_item(ItemSpec::default().bytes(bytes, None).trashed_at(1))
        .await;
    write_thumbnails(&server, &blob);
    let state = server.state().clone();

    let pin = state.blobs.pin().await;
    let file = server.library().join("arrived");
    std::fs::write(&file, bytes).unwrap();
    let stored = state.blobs.adopt(&file).await.unwrap();
    assert_eq!(stored.id, blob);
    let request = delete_in_task(&server, &admin, old);
    removals_waiting(&server, 1).await;
    state
        .database
        .write(move |tx| {
            let owner = hoard_server::accounts::users::owner(tx)?;
            let new = NewItem {
                pages: vec![NewVersion {
                    blob: stored,
                    file_name: None,
                    media_type: None,
                    kind: Kind::Image,
                }],
                attachments: vec![],
            };
            Ok::<_, rusqlite::Error>(items::create(tx, &new, owner.id).unwrap())
        })
        .await
        .unwrap();
    drop(pin);

    let reply = answer(request).await;
    assert_eq!(reply.status, 204, "{reply:?}");
    assert_eq!(server.get(&path_of(old)).await.status, 404);
    assert_eq!(has_files(&server, &blob), [true; 3]);
    assert_eq!(server.sql_integer("SELECT count(*) FROM blobs").await, 1);
}

#[tokio::test]
async fn an_item_restored_while_its_delete_waits_is_kept() {
    let server = TestServer::start().await;
    let admin = server.pair("Ann", Role::Admin).await;
    let bytes = b"restored in time";
    let item = server
        .add_item(ItemSpec::default().bytes(bytes, None).trashed_at(1))
        .await;

    let pin = server.state().blobs.pin().await;
    let request = delete_in_task(&server, &admin, item);
    removals_waiting(&server, 1).await;
    let reply = server
        .send(Method::PATCH, &path_of(item), json!({"trashed": false}))
        .await;
    assert_eq!(reply.status, 204, "{reply:?}");
    drop(pin);

    let reply = answer(request).await;
    assert_eq!(reply.status, 409, "{reply:?}");
    assert_eq!(reply.json()["code"], "not_trashed");
    assert_eq!(server.get(&path_of(item)).await.status, 200);
    assert!(
        server
            .state()
            .blobs
            .local_path(&BlobId::of(bytes))
            .is_some()
    );
}

#[tokio::test]
async fn an_item_a_purge_took_first_is_not_found_and_named_once() {
    let server = TestServer::start().await;
    let admin = server.pair("Ann", Role::Admin).await;
    let item = server.add_item(ItemSpec::default().trashed_at(1)).await;
    let mut hub = server.hub().subscribe(None);

    // The gate serves in the order asked: the purge, then the delete.
    let pin = server.state().blobs.pin().await;
    let reply = server.device(&admin).send(Method::POST, EMPTY, None).await;
    assert_eq!(reply.status, 202, "{reply:?}");
    removals_waiting(&server, 1).await;
    let request = delete_in_task(&server, &admin, item);
    removals_waiting(&server, 2).await;
    drop(pin);

    let reply = answer(request).await;
    assert_eq!(reply.status, 404, "{reply:?}");
    assert_eq!(reply.json()["code"], "not_found");
    settled(&server).await;
    assert_eq!(
        notices(&server, &mut hub).await,
        vec![(gone(item, admin.device.id), false)]
    );
}

#[tokio::test]
async fn a_delete_whose_request_is_dropped_still_finishes() {
    let server = TestServer::start().await;
    let admin = server.pair("Ann", Role::Admin).await;
    let bytes = b"deleted for no one";
    let blob = BlobId::of(bytes);
    let item = server
        .add_item(ItemSpec::default().bytes(bytes, None).trashed_at(1))
        .await;
    write_thumbnails(&server, &blob);
    let mut hub = server.hub().subscribe(None);

    let pin = server.state().blobs.pin().await;
    let request = delete_in_task(&server, &admin, item);
    removals_waiting(&server, 1).await;
    request.abort();
    assert!(request.await.unwrap_err().is_cancelled());
    // The request is gone; its work waits on, and a stopping server waits for it.
    assert_eq!(server.state().in_flight.count(), 1);
    assert_eq!(server.state().blobs.waiting().borrow().removals, 1);
    drop(pin);
    tokio::time::timeout(HANG, server.state().in_flight.wait_empty())
        .await
        .expect("the delete finished");

    assert_eq!(server.get(&path_of(item)).await.status, 404);
    assert_eq!(has_files(&server, &blob), [false; 3]);
    assert_eq!(
        notices(&server, &mut hub).await,
        vec![(gone(item, admin.device.id), false)]
    );
}

#[tokio::test]
async fn an_item_whose_file_cannot_be_removed_is_deleted_all_the_same() {
    let server = TestServer::start().await;
    let admin = server.pair("Ann", Role::Admin).await;
    let bytes = b"stuck";
    let blob = BlobId::of(bytes);
    let item = server
        .add_item(ItemSpec::default().bytes(bytes, None).trashed_at(1))
        .await;
    write_thumbnails(&server, &blob);
    // A directory in the file's place cannot be removed as a file, by any user.
    let file = server.state().blobs.local_path(&blob).unwrap();
    std::fs::remove_file(&file).unwrap();
    std::fs::create_dir(&file).unwrap();
    let mut hub = server.hub().subscribe(None);

    let reply = answer(delete_in_task(&server, &admin, item)).await;
    assert_eq!(reply.status, 204, "{reply:?}");
    assert!(file.is_dir(), "the removal failed");
    // The rest is still removed.
    assert_eq!(has_files(&server, &blob), [false; 3]);
    assert_eq!(server.get(&path_of(item)).await.status, 404);
    assert_eq!(server.sql_integer("SELECT count(*) FROM blobs").await, 0);
    assert_eq!(
        notices(&server, &mut hub).await,
        vec![(gone(item, admin.device.id), false)]
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn opening_a_library_enqueues_one_reconcile() {
    let scratch = Scratch::new();
    let options = ServeOptions {
        library: scratch.path().join("library"),
        socket: None,
        local_only: true,
        port: 0,
        fixed_addresses: None,
    };
    let queued = |server: &Server| {
        let database = server.state().database;
        async move {
            database
                .read(|connection| {
                    connection.query_row(
                        "SELECT count(*) FROM jobs WHERE kind = 'reconcile' AND state = 'queued'",
                        [],
                        |row| row.get::<_, i64>(0),
                    )
                })
                .await
                .unwrap()
        }
    };
    let server = Server::open(&options).await.unwrap();
    assert_eq!(queued(&server).await, 1);
    drop(server);
    // Still queued from the last run: not a second.
    let server = Server::open(&options).await.unwrap();
    assert_eq!(queued(&server).await, 1);
    drop(server);

    // A running server works it.
    let server = TestServer::start().await;
    assert_eq!(
        server
            .sql_integer("SELECT count(*) FROM jobs WHERE kind = 'reconcile'")
            .await,
        0
    );
}
