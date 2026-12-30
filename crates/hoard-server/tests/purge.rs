//! Emptying the Trash: `POST /api/trash/empty` and the `purge` job it enqueues; deleting
//! one item in it: `DELETE /api/items/{id}` (docs/design/server.md, "Trash"); and the
//! `reconcile` job opening a library enqueues (docs/design/server.md, "Jobs"). What a
//! batch deletes and which blobs go with it is tested in `purge`'s unit tests.

mod support;

use std::time::Duration;

use hoard_api::{ItemId, JobHappened, Kind, Role, SELECTION_IDS, ServerEvent};
use hoard_server::blobs::BlobId;
use hoard_server::events::{Next, Subscription};
use hoard_server::items::{self, NewItem, NewVersion};
use hoard_server::thumbnails::Size;
use hoard_server::uploads::{UploadId, rows};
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
            let published = match events.next().await {
                Some(Next::Event(published)) => published,
                Some(Next::AccountsChanged) => continue,
                None => panic!("the hub ended before the purge succeeded"),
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
            let published = match hub.next().await {
                Some(Next::Event(published)) => published,
                Some(Next::AccountsChanged) => continue,
                None => panic!("the hub ended before the purge started"),
            };
            let event = serde_json::to_value(&published.event).unwrap();
            if event["type"] == "job"
                && event["job"] == job
                && event["happened"]["state"] == "started"
            {
                return;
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
            let published = match hub.next().await {
                Some(Next::Event(published)) => published,
                Some(Next::AccountsChanged) => continue,
                None => panic!("the hub ended before the sentinel came"),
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
    let job = reply.json()["job"].as_i64().unwrap();
    removals_waiting(&server, 1).await;
    let request = delete_in_task(&server, &admin, item);
    removals_waiting(&server, 2).await;
    drop(pin);

    let reply = answer(request).await;
    assert_eq!(reply.status, 404, "{reply:?}");
    assert_eq!(reply.json()["code"], "not_found");
    // The purge's notices, then whatever came after its end.
    let mut seen = until_done(&mut hub, job).await;
    seen.extend(notices(&server, &mut hub).await);
    assert_eq!(seen, vec![(gone(item, admin.device.id), false)]);
}

#[tokio::test]
async fn of_two_deletes_of_one_item_one_deletes_it_and_the_other_finds_nothing() {
    let server = TestServer::start().await;
    let admin = server.pair("Ann", Role::Admin).await;
    let item = server.add_item(ItemSpec::default().trashed_at(1)).await;
    let mut hub = server.hub().subscribe(None);

    let pin = server.state().blobs.pin().await;
    let requests = [
        delete_in_task(&server, &admin, item),
        delete_in_task(&server, &admin, item),
    ];
    removals_waiting(&server, 2).await;
    drop(pin);

    let mut statuses = Vec::new();
    for request in requests {
        let reply = answer(request).await;
        if reply.status == 404 {
            assert_eq!(reply.json()["code"], "not_found");
        }
        statuses.push(reply.status);
    }
    statuses.sort();
    assert_eq!(statuses, [204, 404]);
    assert_eq!(
        notices(&server, &mut hub).await,
        vec![(gone(item, admin.device.id), false)]
    );
}

#[tokio::test]
async fn a_blob_an_adopted_upload_names_is_kept_when_its_item_is_deleted() {
    let server = TestServer::start().await;
    let bytes = b"adopted, and not yet committed";
    let blob = BlobId::of(bytes);
    let item = server
        .add_item(ItemSpec::default().bytes(bytes, None).trashed_at(1))
        .await;
    write_thumbnails(&server, &blob);
    let upload = UploadId::generate().unwrap();
    server
        .state()
        .database
        .write(move |tx| {
            let owner = hoard_server::accounts::users::owner(tx)?;
            let now = hoard_server::accounts::now();
            rows::insert(tx, &upload, owner.id, bytes.len() as i64, "", now)?;
            rows::set_blob(tx, &upload, &blob)
        })
        .await
        .unwrap();

    let reply = delete(&server, item).await;
    assert_eq!(reply.status, 204, "{reply:?}");
    assert_eq!(server.get(&path_of(item)).await.status, 404);
    assert_eq!(server.sql_integer("SELECT count(*) FROM blobs").await, 1);
    assert_eq!(has_files(&server, &blob), [true; 3]);
}

/// The server is this test's own, not a [`TestServer`], whose library goes with it: the
/// library is opened again once the server has stopped.
#[tokio::test]
async fn a_stopping_server_waits_for_a_delete_in_progress() {
    let scratch = Scratch::new();
    let library = scratch.path().join("library");
    let server = Server::open(&ServeOptions {
        library: library.clone(),
        socket: None,
        local_only: true,
        port: 0,
        fixed_addresses: None,
    })
    .await
    .unwrap();
    let state = server.state();
    let mut hub = state.events.subscribe(None);
    let (stop, stopped) = tokio::sync::oneshot::channel::<()>();
    let running = tokio::spawn(server.run_draining_for(
        async {
            let _ = stopped.await;
        },
        // Long past any hang bound: the stop must end with the delete, not at the deadline.
        Duration::from_secs(3600),
    ));
    // The reconcile at the start takes the gate too, so it ends first.
    let reconciled = async {
        loop {
            let published = match hub.next().await {
                Some(Next::Event(published)) => published,
                Some(Next::AccountsChanged) => continue,
                None => panic!("the hub ended before the reconcile did"),
            };
            if let ServerEvent::Job { kind, happened, .. } = published.event
                && kind == "reconcile"
                && matches!(
                    happened,
                    JobHappened::Succeeded | JobHappened::Failed { .. }
                )
            {
                return;
            }
        }
    };
    tokio::time::timeout(HANG, reconciled)
        .await
        .expect("the reconcile at the start finished");

    let bytes = b"deleted while the server stops";
    let blob = BlobId::of(bytes);
    let pin = state.blobs.pin().await;
    let file = library.join("arrived");
    std::fs::write(&file, bytes).unwrap();
    let stored = state.blobs.adopt(&file).await.unwrap();
    let item = state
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
            let item = items::create(tx, &new, owner.id).unwrap();
            items::make_ready(tx, item)?;
            tx.execute("UPDATE items SET trashed_at = 1", [])?;
            Ok::<_, rusqlite::Error>(item)
        })
        .await
        .unwrap();

    // In process, so that no connection holds the stop back: only the delete's task does.
    let mut request = hyper::Request::delete(path_of(item))
        .header(hyper::header::HOST, "localhost")
        .body(axum::body::Body::empty())
        .unwrap();
    request
        .extensions_mut()
        .insert(axum::extract::ConnectInfo(hoard_server::auth::Peer::Local));
    let router = hoard_server::api::router(state.clone());
    let request = tokio::spawn(tower::ServiceExt::oneshot(router, request));
    let mut waiting = state.blobs.waiting();
    tokio::time::timeout(HANG, waiting.wait_for(|waiting| waiting.removals == 1))
        .await
        .expect("the delete is waiting at the gate")
        .unwrap();

    let mut draining = state.in_flight.draining();
    stop.send(()).unwrap();
    tokio::time::timeout(HANG, draining.wait_for(|draining| *draining))
        .await
        .expect("the server is waiting for the tasks in flight")
        .unwrap();
    assert_eq!(state.in_flight.count(), 1, "the delete is waited for");
    assert!(!running.is_finished());
    drop(pin);
    tokio::time::timeout(HANG, running)
        .await
        .expect("the server stopped once the item was deleted")
        .unwrap()
        .unwrap();
    let response = request.await.unwrap().unwrap();
    assert_eq!(response.status(), 204);

    drop(state);
    let database = hoard_server::db::Database::open(&library.join(hoard_server::db::FILE)).unwrap();
    let items = database
        .read(|connection| {
            connection.query_row("SELECT count(*) FROM items", [], |row| row.get::<_, i64>(0))
        })
        .await
        .unwrap();
    assert_eq!(items, 0);
    database.close().await;
    let blobs = hoard_server::blobs::BlobStore::open(&library).unwrap();
    assert!(blobs.local_path(&blob).is_none());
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

// Deleting a selection.

const DELETE_SELECTION: &str = "/api/trash/delete";

/// Asks to delete the selection `of` as `by`; the job's ID.
async fn delete_selection(server: &TestServer, by: &Paired, of: Value) -> i64 {
    let reply = server
        .device(by)
        .send(Method::POST, DELETE_SELECTION, Some(json!({"of": of})))
        .await;
    assert_eq!(reply.status, 202, "{reply:?}");
    let answer = reply.json();
    assert_eq!(answer.as_object().unwrap().len(), 1, "{answer}");
    answer["job"].as_i64().expect("the job's ID")
}

/// Every item of the library.
async fn left(server: &TestServer) -> std::collections::BTreeSet<ItemId> {
    server
        .state()
        .database
        .read(|connection| {
            connection
                .prepare("SELECT id FROM items")?
                .query_map([], |row| Ok(ItemId::from_bytes(row.get(0)?)))?
                .collect::<rusqlite::Result<_>>()
        })
        .await
        .unwrap()
}

/// No row about a job that succeeded stays.
async fn nothing_kept(server: &TestServer) {
    settled(server).await;
    for table in ["jobs", "purge_items"] {
        let count = server
            .sql_integer(&format!("SELECT count(*) FROM {table}"))
            .await;
        assert_eq!(count, 0, "{table}");
    }
}

#[tokio::test]
async fn deleting_named_items_deletes_those_in_the_trash_that_the_caller_sees() {
    let server = TestServer::start().await;
    let admin = server.pair("Ann", Role::Admin).await;
    let (only, shared) = (b"only its own".as_slice(), b"shared".as_slice());
    let named = server
        .add_item(
            ItemSpec::default()
                .bytes(only, None)
                .attachment(shared, None)
                .trashed_at(1),
        )
        .await;
    let processing = server
        .add_item(ItemSpec::default().processing().trashed_at(2))
        .await;
    let untrashed = server.add_item(ItemSpec::default()).await;
    let hidden = server
        .add_item(ItemSpec::default().sensitive().trashed_at(3))
        .await;
    let unnamed = server.add_item(ItemSpec::default().trashed_at(4)).await;
    let other = server
        .add_item(ItemSpec::default().bytes(shared, None))
        .await;
    let (only, shared) = (BlobId::of(only), BlobId::of(shared));
    write_thumbnails(&server, &only);
    write_thumbnails(&server, &shared);
    let mut hub = server.hub().subscribe(None);

    let none = ItemId::new_v7(1, [7; 10]);
    let of = json!({"items": [named, processing, untrashed, hidden, none]});
    let job = delete_selection(&server, &admin, of).await;
    until_done(&mut hub, job).await;

    assert_eq!(
        left(&server).await,
        [untrashed, hidden, unnamed, other].into()
    );
    assert_eq!(has_files(&server, &only), [false; 3]);
    assert_eq!(has_files(&server, &shared), [true; 3]);
    nothing_kept(&server).await;
}

#[tokio::test]
async fn deleting_all_of_the_trash_leaves_out_what_the_caller_does_not_see_or_except_or_later() {
    let server = TestServer::start().await;
    let admin = server.pair("Ann", Role::Admin).await;
    let trashed = server.add_item(ItemSpec::default().trashed_at(10)).await;
    let excepted = server.add_item(ItemSpec::default().trashed_at(20)).await;
    let later = server.add_item(ItemSpec::default().trashed_at(31)).await;
    let hidden = server
        .add_item(ItemSpec::default().sensitive().trashed_at(5))
        .await;
    let kept = server.add_item(ItemSpec::default()).await;
    let mut hub = server.hub().subscribe(None);

    let of = json!({"all": {"in": {"place": "trash"}, "until": 30, "except": [excepted]}});
    let job = delete_selection(&server, &admin, of.clone()).await;
    until_done(&mut hub, job).await;
    assert_eq!(left(&server).await, [excepted, later, hidden, kept].into());
    assert!(!left(&server).await.contains(&trashed));
    nothing_kept(&server).await;

    // A selection that names nothing still enqueues a job, which ends at once.
    let job = delete_selection(&server, &admin, of).await;
    assert_eq!(until_done(&mut hub, job).await, vec![]);
    let job = delete_selection(&server, &admin, json!({"items": []})).await;
    assert_eq!(until_done(&mut hub, job).await, vec![]);
    assert_eq!(left(&server).await, [excepted, later, hidden, kept].into());
    nothing_kept(&server).await;
}

#[tokio::test]
async fn an_item_restored_or_trashed_again_before_its_batch_is_kept() {
    let server = TestServer::start().await;
    let admin = server.pair("Ann", Role::Admin).await;
    let gone = server.add_item(ItemSpec::default().trashed_at(1)).await;
    let restored = server.add_item(ItemSpec::default().trashed_at(2)).await;
    let again = server.add_item(ItemSpec::default().trashed_at(3)).await;
    let mut hub = server.hub().subscribe(None);

    // The job waits at the gate while the Trash changes after the request.
    let pin = server.state().blobs.pin().await;
    let of = json!({"items": [gone, restored, again]});
    let job = delete_selection(&server, &admin, of).await;
    removals_waiting(&server, 1).await;
    for item in [restored, again] {
        let reply = server
            .send(Method::PATCH, &path_of(item), json!({"trashed": false}))
            .await;
        assert_eq!(reply.status, 204, "{reply:?}");
    }
    let until = server
        .sql_integer("SELECT json_extract(payload, '$.until') FROM jobs WHERE kind = 'purge'")
        .await;
    server.trash_item_at(again, until + 1).await;
    drop(pin);
    until_done(&mut hub, job).await;

    assert_eq!(left(&server).await, [restored, again].into());
    nothing_kept(&server).await;
}

#[tokio::test]
async fn a_deletion_is_told_as_an_emptying_is() {
    let server = TestServer::start().await;
    let admin = server.pair("Ann", Role::Admin).await;
    let_see_sensitive(&server, &admin).await;
    let plain = server.add_item(ItemSpec::default().trashed_at(1)).await;
    let sensitive = server
        .add_item(ItemSpec::default().sensitive().trashed_at(2))
        .await;
    let processing = server
        .add_item(ItemSpec::default().processing().trashed_at(3))
        .await;
    let mut stream = server.device(&admin).events(None).await;

    let of = json!({"items": [plain, sensitive, processing]});
    let job = delete_selection(&server, &admin, of).await;
    let mut notices = Vec::new();
    let mut progress = Vec::new();
    loop {
        let event = stream.data().await;
        if event["type"] == "job" && event["job"] == job {
            assert_eq!(event["kind"], "purge", "{event}");
            match event["happened"]["state"].as_str().unwrap() {
                "succeeded" => break,
                "progress" => progress.push((
                    event["happened"]["done"].as_u64().unwrap(),
                    event["happened"]["total"].as_u64().unwrap(),
                )),
                state => assert_eq!(state, "started", "{event}"),
            }
        } else if event["type"] == "items_changed" {
            notices.push(event);
        }
    }
    let notice = |items: &[ItemId]| {
        let items: Vec<_> = items.iter().map(ItemId::to_string).collect();
        json!({
            "type": "items_changed", "items": items, "places": ["trash"],
            "device": admin.device.id,
        })
    };
    assert_eq!(
        notices,
        vec![notice(&[plain, processing]), notice(&[sensitive])]
    );
    assert_eq!(progress, vec![(1, 1)]);
    nothing_kept(&server).await;
}

#[tokio::test]
async fn a_purge_job_an_older_server_enqueued_still_runs() {
    let server = TestServer::start().await;
    let item = server.add_item(ItemSpec::default().trashed_at(1)).await;
    let mut hub = server.hub().subscribe(None);
    server
        .sql(
            "INSERT INTO jobs (id, kind, payload, run_at, enqueued_at) \
             VALUES (1000, 'purge', '{\"until\":100,\"device\":null}', 0, 0)",
            vec![],
        )
        .await;
    until_done(&mut hub, 1000).await;
    assert!(!left(&server).await.contains(&item));
    nothing_kept(&server).await;
}

#[tokio::test]
async fn what_a_deletion_refuses_enqueues_and_deletes_nothing() {
    let server = TestServer::start().await;
    let admin = server.pair("Ann", Role::Admin).await;
    let editor = server.pair("Ed", Role::Editor).await;
    let item = server.add_item(ItemSpec::default().trashed_at(1)).await;
    let all = |within: Value| json!({"all": {"in": within, "until": 5_000}});
    let too_many = vec![item; SELECTION_IDS + 1];

    for (of, code) in [
        (all(json!({"place": "all"})), "invalid_request"),
        (all(json!({"place": "inbox"})), "invalid_request"),
        (all(json!({"place": "somewhere"})), "invalid_request"),
        (all(json!({"tag": 999})), "invalid_request"),
        (all(json!({"collection": 999})), "invalid_request"),
        (all(json!({"search": {"q": ""}})), "invalid_request"),
        (
            json!({"all": {"in": {"place": "trash"}}}),
            "invalid_request",
        ),
        (
            json!({"all": {"in": {"place": "trash"}, "until": 5_000, "x": 1}}),
            "invalid_request",
        ),
        (
            json!({"all": {"in": {"place": "trash"}, "until": 5_000, "sort": "collection"}}),
            "invalid_request",
        ),
        (
            json!({"all": {"in": {"place": "trash"}, "until": 5_000, "except": too_many}}),
            "invalid_request",
        ),
        (json!({"items": too_many}), "invalid_request"),
        (json!({"items": [item], "x": 1}), "invalid_request"),
    ] {
        let body = json!({"of": of});
        let shown: String = body.to_string().chars().take(200).collect();
        let reply = server
            .device(&admin)
            .send(Method::POST, DELETE_SELECTION, Some(body))
            .await;
        assert_eq!(reply.status, 400, "{shown}: {reply:?}");
        assert_eq!(reply.json()["code"], code, "{shown}");
    }
    for body in [json!({}), json!({"of": {"items": [item]}, "trashed": true})] {
        let reply = server
            .device(&admin)
            .send(Method::POST, DELETE_SELECTION, Some(body.clone()))
            .await;
        assert_eq!(reply.status, 400, "{body}: {reply:?}");
        assert_eq!(reply.json()["code"], "invalid_request", "{body}");
    }
    let body = json!({"of": {"items": [item]}});
    let reply = server
        .device(&editor)
        .send(Method::POST, DELETE_SELECTION, Some(body.clone()))
        .await;
    assert_eq!(reply.status, 403, "{reply:?}");
    assert_eq!(reply.json()["code"], "forbidden");
    let reply = server
        .network(None)
        .send(Method::POST, DELETE_SELECTION, Some(body))
        .await;
    assert_eq!(reply.status, 401, "{reply:?}");

    assert_eq!(server.sql_integer("SELECT count(*) FROM jobs").await, 0);
    assert_eq!(left(&server).await, [item].into());
}

/// The route takes the body of a selection, which is larger than axum's default.
#[tokio::test]
async fn a_body_of_as_many_ids_as_a_selection_names_is_taken() {
    let server = TestServer::start().await;
    let admin = server.pair("Ann", Role::Admin).await;
    let item = server.add_item(ItemSpec::default().trashed_at(1)).await;
    let mut ids: Vec<ItemId> = (1..SELECTION_IDS as u64)
        .map(|n| ItemId::new_v7(n, [7; 10]))
        .collect();
    ids.push(item);
    let mut hub = server.hub().subscribe(None);
    let job = delete_selection(&server, &admin, json!({"items": ids})).await;
    until_done(&mut hub, job).await;
    assert!(left(&server).await.is_empty());
    nothing_kept(&server).await;
}

#[tokio::test]
async fn deleting_all_of_the_trash_leaves_processing_items_and_takes_sensitive_ones_seen() {
    let server = TestServer::start().await;
    let admin = server.pair("Ann", Role::Admin).await;
    let_see_sensitive(&server, &admin).await;
    server.add_item(ItemSpec::default().trashed_at(1)).await;
    server
        .add_item(ItemSpec::default().sensitive().trashed_at(2))
        .await;
    let processing = server
        .add_item(ItemSpec::default().processing().trashed_at(3))
        .await;
    let mut hub = server.hub().subscribe(None);

    let of = json!({"all": {"in": {"place": "trash"}, "until": i64::MAX}});
    let job = delete_selection(&server, &admin, of).await;
    until_done(&mut hub, job).await;

    assert_eq!(left(&server).await, [processing].into());
    nothing_kept(&server).await;
}
