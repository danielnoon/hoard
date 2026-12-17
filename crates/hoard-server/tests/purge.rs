//! Emptying the Trash: `POST /api/trash/empty` and the `purge` job it enqueues; and the
//! `reconcile` job opening a library enqueues (docs/design/server.md, "Jobs"). What a
//! batch deletes and which blobs go with it is tested in `purge`'s unit tests.

mod support;

use std::time::Duration;

use hoard_api::{Kind, Role};
use hoard_server::blobs::BlobId;
use hoard_server::events::Next;
use hoard_server::items::{self, NewItem, NewVersion};
use hoard_server::{ServeOptions, Server};
use hyper::Method;
use serde_json::{Value, json};
use support::{ItemSpec, Scratch, TestServer};

/// How long a test waits for a job.
const JOB_WAIT: Duration = Duration::from_secs(20);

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
