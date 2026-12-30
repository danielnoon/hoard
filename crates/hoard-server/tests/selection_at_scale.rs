//! A change of 100,000 items in a library of a million, and ranges of 10,000 IDs, measured
//! by hand through the API, from the request sent to its whole answer read. Run it in
//! release mode, with the scratch library on a disk rather than in memory, which a commit
//! waits for:
//!
//! ```text
//! TMPDIR=<a folder on a disk> cargo test --release -p hoard-server \
//!     --test selection_at_scale -- --ignored --nocapture
//! ```
//!
//! The library is `grid_at_scale.rs`'s, with a tag on every tenth item.

mod support;

use std::time::{Duration, Instant};

use hoard_api::ItemId;
use hyper::Method;
use serde_json::{Value, json};
use support::TestServer;

const ITEMS: i64 = 1_000_000;
const CHANGED: usize = 100_000;
const RUNS: usize = 5;

fn shown(mut times: Vec<Duration>) -> String {
    let all = format!("{times:?}");
    times.sort();
    format!("median {:?} of {all}", times[times.len() / 2])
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

#[tokio::test]
#[ignore = "fills a library with a million items; run by hand"]
async fn a_change_of_100_000_of_a_million_items() {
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
        .write(|tx| {
            tx.execute_batch(&format!(
                "CREATE TEMP TABLE seq AS WITH RECURSIVE s(n) AS \
                     (SELECT 1 UNION ALL SELECT n + 1 FROM s WHERE n < {ITEMS}) SELECT n FROM s;
                 INSERT INTO blobs (id, size) SELECT printf('b3:%064x', n), 1000 FROM seq;
                 INSERT INTO items (id, inbox, sensitive, trashed_at, added_at, changed_at)
                     SELECT unhex(printf('%032x', n)), n % 10 < 3, n % 20 = 0,
                            CASE WHEN n % 50 = 1 THEN 1700000000000 + n * 60000 + 1 END,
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

    // Every tenth item, so that they lie all over the library: none is trashed.
    let ids: Vec<ItemId> = (0..CHANGED as u128)
        .map(|n| ItemId::from_bytes((n * 10 + 5).to_be_bytes()))
        .collect();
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
