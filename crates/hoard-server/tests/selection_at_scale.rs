//! A change of 100,000 items in a library of a million, an edit of a tag or a field over as
//! many, what they have in common, the request to delete as many of
//! its Trash for good, and ranges of 10,000 IDs, measured
//! by hand through the API, from the request sent to its whole answer read. Run it in
//! release mode, with the scratch library on a disk rather than in memory, which a commit
//! waits for:
//!
//! ```text
//! TMPDIR=<a folder on a disk> cargo test --release -p hoard-server \
//!     --test selection_at_scale -- --ignored --nocapture --test-threads 1
//! ```
//!
//! The library is `grid_at_scale.rs`'s, with a tag on every tenth item; the deletion's
//! has its Trash in place of that library's: every tenth item.

mod support;

use std::time::{Duration, Instant};

use hoard_api::ItemId;
use hoard_server::events::Next;
use hyper::Method;
use serde_json::{Value, json};
use support::{HANG, TestServer};

const ITEMS: i64 = 1_000_000;
const CHANGED: usize = 100_000;
const RUNS: usize = 5;

fn shown(mut times: Vec<Duration>) -> String {
    let all = format!("{times:?}");
    times.sort();
    format!("median {:?} of {all}", times[times.len() / 2])
}

/// Every tenth item, so that they lie all over the library.
fn every_tenth() -> Vec<ItemId> {
    (0..CHANGED as u128)
        .map(|n| ItemId::from_bytes((n * 10 + 5).to_be_bytes()))
        .collect()
}

/// Sends the change; how long it took and its answer.
async fn change(server: &TestServer, of: &Value, key: &str, value: bool) -> (Duration, Value) {
    let body = json!({"of": of, key: value});
    let started = Instant::now();
    let reply = server.send(Method::PATCH, "/api/items", body).await;
    let took = started.elapsed();
    assert_eq!(reply.status, 200, "{reply:?}");
    (took, reply.json())
}

/// A library of [`ITEMS`] items, those `trashed` holds for in the Trash, served to a
/// caller who sees sensitive items.
async fn filled(trashed: &'static str) -> TestServer {
    let server = TestServer::start().await;
    let reply = server
        .send(
            Method::PATCH,
            "/api/me/device",
            json!({"shows_sensitive": true}),
        )
        .await;
    assert_eq!(reply.status, 200, "{reply:?}");

    let started = Instant::now();
    server
        .state()
        .database
        .write(move |tx| {
            tx.execute_batch(&format!(
                "CREATE TEMP TABLE seq AS WITH RECURSIVE s(n) AS \
                     (SELECT 1 UNION ALL SELECT n + 1 FROM s WHERE n < {ITEMS}) SELECT n FROM s;
                 INSERT INTO blobs (id, size) SELECT printf('b3:%064x', n), 1000 FROM seq;
                 INSERT INTO items (id, inbox, sensitive, trashed_at, added_at, changed_at)
                     SELECT unhex(printf('%032x', n)), n % 10 < 3, n % 20 = 0,
                            CASE WHEN {trashed} THEN 1700000000000 + n * 60000 + 1 END,
                            1700000000000 + n * 60000, 1700000000000 + n * 60000
                     FROM seq;
                 INSERT INTO pages (id, item_id, position)
                     SELECT n, unhex(printf('%032x', n)), 0 FROM seq;
                 INSERT INTO versions (id, page_id, blob_id, is_default, file_name, kind, added_at)
                     SELECT n, n, printf('b3:%064x', n), 1, printf('%d.jpg', n), 'image', 0 FROM seq;
                 INSERT INTO tags (id, created_at) VALUES (1, 0);
                 INSERT INTO tag_names (folded, name, tag_id, alias) VALUES ('t', 't', 1, 0);
                 INSERT INTO item_tags (item_id, tag_id, added_at)
                     SELECT unhex(printf('%032x', n)), 1, 0 FROM seq WHERE n % 10 = 5;
                 DROP TABLE seq;"
            ))
        })
        .await
        .unwrap();
    println!("filled {ITEMS} items in {:?}", started.elapsed());

    server
}

#[tokio::test]
#[ignore = "fills a library with a million items; run by hand"]
async fn a_change_of_100_000_of_a_million_items() {
    let server = filled("n % 50 = 1").await;

    // None of them is trashed.
    let ids = every_tenth();
    // The oldest of All: the untrashed are 49 of every 50.
    let oldest = server
        .sql_integer(&format!(
            "SELECT added_at FROM items WHERE trashed_at IS NULL \
             ORDER BY added_at LIMIT 1 OFFSET {}",
            CHANGED - 1
        ))
        .await;
    let selections = [
        ("items, all over the library", json!({"items": ids})),
        (
            "all, the oldest of All",
            json!({"all": {"in": {"place": "all"}, "until": oldest}}),
        ),
        (
            "all, a tag's, all over the library",
            json!({"all": {"in": {"tag": 1}, "until": i64::MAX}}),
        ),
    ];
    for (name, of) in &selections {
        for (key, value) in [("inbox", false), ("sensitive", true), ("trashed", true)] {
            // Everything selected is first as the change does not ask, so that it changes
            // every item.
            if key != "trashed" {
                change(&server, of, key, !value).await;
            }
            let (mut done, mut undone) = (Vec::new(), Vec::new());
            for _ in 0..RUNS {
                let (took, answer) = change(&server, of, key, value).await;
                assert_eq!(answer["count"], CHANGED);
                done.push(took);
                let undo = json!({"items": answer["changed"]});
                let (took, answer) = change(&server, &undo, key, !value).await;
                assert_eq!(answer["count"], CHANGED);
                undone.push(took);
            }
            println!("{name}, {key}: {value}: {}", shown(done));
            println!("  its undo by items: {}", shown(undone));
        }
    }

    let path = "/api/places/all/items?only=ids&limit=10000";
    let total = server.get(path).await.json()["total"].as_u64().unwrap();
    for (name, offset) in [("start", 0), ("end", total - 10_000)] {
        let mut times = Vec::new();
        for _ in 0..RUNS {
            let started = Instant::now();
            let reply = server.get(&format!("{path}&offset={offset}")).await;
            times.push(started.elapsed());
            assert_eq!(reply.json()["ids"].as_array().unwrap().len(), 10_000);
        }
        println!(
            "10,000 IDs at the {name} of All ({total}): {}",
            shown(times)
        );
    }
    server.stop().await;
}

/// Sends the edit of [`CHANGED`] items; how long it took and its answer.
async fn edit(server: &TestServer, body: Value) -> (Duration, Value) {
    let started = Instant::now();
    let reply = server.send(Method::PATCH, "/api/items", body).await;
    let took = started.elapsed();
    assert_eq!(reply.status, 200, "{reply:?}");
    let answer = reply.json();
    assert_eq!(answer["count"], CHANGED);
    (took, answer)
}

/// The tag on every item of the selection stays; another is given and taken off. A field's
/// 100,000 different values are replaced by one and put back.
#[tokio::test]
#[ignore = "fills a library with a million items; run by hand"]
async fn an_edit_over_100_000_of_a_million_items() {
    let server = filled("n % 50 = 1").await;
    let tenth = "SELECT item_id FROM item_tags WHERE tag_id = 1";
    for sql in [
        "INSERT INTO tags (id, created_at) VALUES (2, 0)".to_owned(),
        "INSERT INTO tag_names (folded, name, tag_id, alias) VALUES ('u', 'u', 2, 0)".into(),
        "INSERT INTO fields (id, key, key_folded, name, name_folded, type, created_at) \
         VALUES (1, 'note', 'note', 'note', 'note', 'text', 0)"
            .into(),
        format!(
            "INSERT INTO item_fields (item_id, field_id, text_value) \
             SELECT id, 1, 'a note on ' || added_at FROM items WHERE id IN ({tenth})"
        ),
        format!(
            "UPDATE items SET artist = 'artist ' || added_at, rating = 3 WHERE id IN ({tenth})"
        ),
    ] {
        server.sql(&sql, vec![]).await;
    }
    let selections = [
        ("items", json!({"items": every_tenth()})),
        (
            "all, a tag's",
            json!({"all": {"in": {"tag": 1}, "until": i64::MAX}}),
        ),
    ];
    for (name, of) in &selections {
        let mut times = Vec::new();
        for _ in 0..RUNS {
            let started = Instant::now();
            let reply = server
                .send(Method::POST, "/api/items/summary", json!({"of": of}))
                .await;
            times.push(started.elapsed());
            let answer = reply.json();
            assert_eq!(answer["count"], CHANGED);
            assert_eq!(answer["tags"], json!([{"id": 1, "name": "t"}]));
            assert_eq!(answer["fields"][0]["value"], 3);
            assert_eq!(answer["fields"][5]["held"], "mixed");
        }
        println!("{name}, summary: {}", shown(times));

        let (mut done, mut undone) = (Vec::new(), Vec::new());
        for _ in 0..RUNS {
            let (took, answer) = edit(&server, json!({"of": of, "add_tag": 2})).await;
            done.push(took);
            let undo = json!({"of": {"items": answer["changed"]}, "remove_tag": 2});
            undone.push(edit(&server, undo).await.0);
        }
        println!("{name}, add_tag: {}", shown(done));
        println!("  its undo, remove_tag by items: {}", shown(undone));

        for key in ["note", "artist"] {
            let (mut done, mut undone) = (Vec::new(), Vec::new());
            for _ in 0..RUNS {
                let field = json!({"key": key, "value": "one for all"});
                let (took, answer) = edit(&server, json!({"of": of, "field": field})).await;
                done.push(took);
                assert_eq!(answer["was"].as_array().unwrap().len(), CHANGED);
                let undo = json!({"restore": {"key": key, "was": answer["was"]}});
                undone.push(edit(&server, undo).await.0);
            }
            println!("{name}, field {key}: {}", shown(done));
            println!("  its undo, restore: {}", shown(undone));
        }
    }
    server.stop().await;
}

#[tokio::test]
#[ignore = "fills a library with a million items; run by hand"]
async fn a_deletion_of_100_000_of_a_million_items() {
    let server = filled("n % 10 = 5").await;
    // The job waits at the store's gate, so that the Trash stays as it is for every run.
    let pin = server.state().blobs.pin().await;
    let selections = [
        ("items", json!({"items": every_tenth()})),
        (
            "all",
            json!({"all": {"in": {"place": "trash"}, "until": i64::MAX}}),
        ),
    ];
    let mut job = 0;
    for (name, of) in &selections {
        let mut times = Vec::new();
        for run in 0..RUNS {
            let body = json!({"of": of});
            let started = Instant::now();
            let reply = server.send(Method::POST, "/api/trash/delete", body).await;
            times.push(started.elapsed());
            assert_eq!(reply.status, 202, "{reply:?}");
            job = reply.json()["job"].as_i64().unwrap();
            let named = server
                .sql_integer(&format!(
                    "SELECT count(*) FROM purge_items WHERE job_id = {job}"
                ))
                .await;
            assert_eq!(named, CHANGED as i64);
            // The last job is kept, to be run below.
            if !(*name == "all" && run == RUNS - 1) {
                server
                    .sql("DELETE FROM jobs WHERE id = ?1", vec![job.into()])
                    .await;
            }
        }
        println!("delete by {name}: {}", shown(times));
    }

    // And the job itself, once, which holds no request.
    let mut events = server.hub().subscribe(None);
    let started = Instant::now();
    drop(pin);
    let waiting = async {
        loop {
            let published = match events.next().await {
                Some(Next::Event(published)) => published,
                Some(Next::AccountsChanged) => continue,
                None => panic!("the hub ended before the job succeeded"),
            };
            let event = serde_json::to_value(&published.event).unwrap();
            if event["type"] == "job" && event["job"] == job {
                let state = &event["happened"]["state"];
                assert_ne!(state, "failed", "{event}");
                if state == "succeeded" {
                    return;
                }
            }
        }
    };
    // The job takes about half of one `HANG` on the owner's desktop.
    tokio::time::timeout(HANG * 10, waiting)
        .await
        .expect("the job succeeded");
    println!("the job over {CHANGED} items: {:?}", started.elapsed());
    assert_eq!(
        server.sql_integer("SELECT count(*) FROM items").await,
        ITEMS - CHANGED as i64
    );
    server.stop().await;
}
