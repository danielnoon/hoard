//! A change of 100,000 items in a library of a million, an edit of a tag or a field over as
//! many, their filing from one collection into another, what they have in common, the
//! request to delete as many of its Trash for good, ranges of 10,000 IDs, and the tag
//! manager's lists and a deletion and merges of a tag as many carry, measured by
//! hand through the API, from the request sent to its whole answer read. Run it in
//! release mode, with the scratch library on a disk rather than in memory, which a commit
//! waits for:
//!
//! ```text
//! TMPDIR=<a folder on a disk> cargo test --release -p hoard-server \
//!     --test selection_at_scale -- --ignored --nocapture --test-threads 1
//! ```
//!
//! The library is `grid_at_scale.rs`'s, with a tag on every tenth item; the deletion's
//! has its Trash in place of that library's: every tenth item. The tag manager's has
//! 10,000 top-level tags, two on each item, and is measured at 100,000 items too.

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

/// A library of `items` items, those `trashed` holds for in the Trash, served to a
/// caller who sees sensitive items.
async fn filled(items: i64, trashed: &'static str) -> TestServer {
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
                     (SELECT 1 UNION ALL SELECT n + 1 FROM s WHERE n < {items}) SELECT n FROM s;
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
    println!("filled {items} items in {:?}", started.elapsed());

    server
}

#[tokio::test]
#[ignore = "fills a library with a million items; run by hand"]
async fn a_change_of_100_000_of_a_million_items() {
    let server = filled(ITEMS, "n % 50 = 1").await;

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
    let server = filled(ITEMS, "n % 50 = 1").await;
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

/// The items are in one collection, in the opposite order of their dates, and filed out of
/// it into another that holds as many others, a gap apart: at its end, before its first item
/// and before its last, where there is no room for them.
#[tokio::test]
#[ignore = "fills a library with a million items; run by hand"]
async fn a_filing_of_100_000_of_a_million_items() {
    let server = filled(ITEMS, "n % 50 = 1").await;
    for sql in [
        "INSERT INTO collections (id, name, folded, position, smart, created_at) \
         VALUES (1, 'from', 'from', 1024, 0, 0), (2, 'into', 'into', 2048, 0, 0)",
        "INSERT INTO collection_items (collection_id, item_id, position, added_at) \
         SELECT 1, id, 1024 * (2000000 - (added_at - 1700000000000) / 60000), 0 \
         FROM items WHERE id IN (SELECT item_id FROM item_tags WHERE tag_id = 1)",
        "INSERT INTO collection_items (collection_id, item_id, position, added_at) \
         SELECT 2, id, 1024 * ((added_at - 1700000000000) / 600000 + 1), 0 \
         FROM items WHERE (added_at - 1700000000000) / 60000 % 10 = 6",
    ] {
        server.sql(sql, vec![]).await;
    }
    let (first, last): (String, String) = server
        .state()
        .database
        .read(|connection| {
            let end = |direction| {
                let sql = format!(
                    "SELECT hex(item_id) FROM collection_items WHERE collection_id = 2 \
                     ORDER BY position {direction} LIMIT 1"
                );
                connection.query_row(&sql, [], |row| row.get::<_, String>(0))
            };
            Ok::<_, rusqlite::Error>((end("ASC")?, end("DESC")?))
        })
        .await
        .unwrap();
    // A renumbering of the others is not undone with the filing.
    let spaced = "UPDATE collection_items SET position = 1024 * \
                  ((SELECT added_at - 1700000000000 FROM items WHERE id = item_id) / 600000 + 1) \
                  WHERE collection_id = 2";
    let from = json!({"collection": 1});
    let all = |within: Value| json!({"all": {"in": within, "until": i64::MAX}});
    let items = json!({"items": every_tenth()});
    for (name, of, order) in [
        ("items, ordered by All", &items, json!({"place": "all"})),
        ("items, ordered by the collection", &items, from.clone()),
        ("all, the collection's", &all(from), Value::Null),
        ("all, a tag's", &all(json!({"tag": 1})), Value::Null),
    ] {
        for before in [None, Some(&first), Some(&last)] {
            let mut file = json!({"into": 2, "out_of": 1});
            if let Some(before) = before {
                file["before"] = json!(before);
            }
            if !order.is_null() {
                file["order"] = json!({"in": order});
            }
            let (mut filed, mut unfiled) = (Vec::new(), Vec::new());
            let (mut undone, mut put) = (Vec::new(), Vec::new());
            for _ in 0..RUNS {
                if before == Some(&last) {
                    server.sql(spaced, vec![]).await;
                }
                let (took, answer) = edit(&server, json!({"of": of, "file": file})).await;
                filed.push(took);
                // Those renumbered before the last are, with these, too many to send back.
                match before {
                    Some(item) if *item == last => assert_eq!(answer["moved"], Value::Null),
                    Some(_) => assert_eq!(answer["moved"], json!([])),
                    None => assert!(answer.get("moved").is_none()),
                }
                let undo = json!({"refile": {
                    "take": {"collection": 2, "items": answer["added"]},
                    "put": [{"collection": 1, "was": answer["taken"]}],
                }});
                undone.push(edit(&server, undo).await.0);
                let body = json!({"of": of, "unfile": {"out_of": 1}});
                let (took, answer) = edit(&server, body).await;
                unfiled.push(took);
                let undo = json!({"put": [{"collection": 1, "was": answer["taken"]}]});
                put.push(edit(&server, json!({"refile": undo})).await.0);
            }
            println!(
                "{name}, before {before:?}: file with out_of: {}",
                shown(filed)
            );
            println!("  its undo, refile with put and take: {}", shown(undone));
            println!("  unfile: {}", shown(unfiled));
            println!("  its undo, refile with put: {}", shown(put));
        }
    }

    // A reorder of them all, whose undo moves 100,000 positions.
    let (mut moved, mut undone) = (Vec::new(), Vec::new());
    for _ in 0..RUNS {
        let body = json!({"move": {"items": every_tenth(), "before": null}});
        let started = Instant::now();
        let reply = server
            .send(Method::PATCH, "/api/collections/1/items", body)
            .await;
        moved.push(started.elapsed());
        let was = reply.json()["moved"].clone();
        assert_eq!(was.as_array().unwrap().len(), CHANGED);
        let undo = json!({"refile": {"put": [{"collection": 1, "was": was}]}});
        undone.push(edit(&server, undo).await.0);
    }
    println!("a reorder of all of a collection: {}", shown(moved));
    println!("  its undo, refile with put: {}", shown(undone));

    // One item before the last, with no room between that and the one before it.
    server.sql(spaced, vec![]).await;
    server
        .sql(
            "UPDATE collection_items SET position = 1024 * 100000 - 1 \
             WHERE collection_id = 2 AND position = 1024 * 99999",
            vec![],
        )
        .await;
    let (mut moved, mut undone) = (Vec::new(), Vec::new());
    for _ in 0..RUNS {
        let body = json!({"move": {"items": [first], "before": last}});
        let started = Instant::now();
        let reply = server
            .send(Method::PATCH, "/api/collections/2/items", body)
            .await;
        moved.push(started.elapsed());
        assert_eq!(reply.status, 200, "{reply:?}");
        let was = reply.json()["moved"].clone();
        let changed = was.as_array().unwrap().len();
        assert!((2..10).contains(&changed), "{changed} changed");
        let undo = json!({"refile": {"put": [{"collection": 2, "was": was}]}});
        let started = Instant::now();
        let reply = server.send(Method::PATCH, "/api/items", undo).await;
        undone.push(started.elapsed());
        assert_eq!(reply.json()["count"], changed);
    }
    println!("one item into a used-up gap: {}", shown(moved));
    println!("  its undo, refile with put: {}", shown(undone));
    server.stop().await;
}

#[tokio::test]
#[ignore = "fills a library with a million items; run by hand"]
async fn a_deletion_of_100_000_of_a_million_items() {
    let server = filled(ITEMS, "n % 10 = 5").await;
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

/// The tags of the tag manager's library, all at the top level.
const TAGS: i64 = 10_000;

/// [`filled`] with [`TAGS`] tags in place of its one, two on each item.
async fn tagged(items: i64) -> TestServer {
    let server = filled(items, "0").await;
    let started = Instant::now();
    server
        .state()
        .database
        .write(move |tx| {
            tx.execute_batch(&format!(
                "DELETE FROM tags;
                 CREATE TEMP TABLE seq AS WITH RECURSIVE s(n) AS \
                     (SELECT 1 UNION ALL SELECT n + 1 FROM s WHERE n < {TAGS}) SELECT n FROM s;
                 INSERT INTO tags (id, created_at) SELECT n, 0 FROM seq;
                 INSERT INTO tag_names (folded, name, tag_id, alias) \
                     SELECT printf('tag %05d', n), printf('tag %05d', n), n, 0 FROM seq;
                 DROP TABLE seq;
                 INSERT INTO item_tags (item_id, tag_id, added_at) \
                     SELECT id, 1 + added_at / 60000 % {TAGS}, 0 FROM items;
                 INSERT INTO item_tags (item_id, tag_id, added_at) \
                     SELECT id, 1 + (added_at / 60000 + {TAGS} / 2) % {TAGS}, 0 FROM items;"
            ))
        })
        .await
        .unwrap();
    assert_eq!(
        server.sql_integer("SELECT count(*) FROM item_tags").await,
        items * 2
    );
    println!("tagged in {:?}", started.elapsed());
    server
}

/// The top level read whole in ranges of 500, then a range of 100 of a text that matches
/// every tag and of one that matches one.
async fn measure_tag_lists(server: &TestServer) {
    let mut whole = Vec::new();
    for _ in 0..RUNS {
        let started = Instant::now();
        let mut read = 0;
        let mut until = String::new();
        while read < TAGS {
            let reply = server
                .get(&format!("/api/tags?offset={read}&limit=500{until}"))
                .await;
            assert_eq!(reply.status, 200, "{reply:?}");
            let range = reply.json();
            read += range["tags"].as_array().unwrap().len() as i64;
            until = format!("&until={}", range["until"]);
        }
        whole.push(started.elapsed());
        assert_eq!(read, TAGS);
    }
    println!("the top level of {TAGS} tags: {}", shown(whole));
    for (text, matches) in [("tag", TAGS), ("00012", 1)] {
        let mut times = Vec::new();
        for _ in 0..RUNS {
            let started = Instant::now();
            let reply = server
                .get(&format!("/api/tags?text={text}&limit=100"))
                .await;
            times.push(started.elapsed());
            assert_eq!(reply.status, 200, "{reply:?}");
            assert_eq!(reply.json()["total"], matches);
        }
        println!("text range `{text}` ({matches} matches): {}", shown(times));
    }
}

#[tokio::test]
#[ignore = "fills a library with a hundred thousand items; run by hand"]
async fn the_tag_lists_of_100_000_items() {
    let server = tagged(100_000).await;
    measure_tag_lists(&server).await;
    server.stop().await;
}

/// Makes the tag `tag` and has the [`CHANGED`] items for which `holds` is true carry it,
/// added in no order of theirs.
async fn carried(server: &TestServer, tag: i64, holds: &str) {
    server
        .sql(
            "INSERT INTO tags (id, created_at) VALUES (?1, 0)",
            vec![tag.into()],
        )
        .await;
    server
        .sql(
            "INSERT INTO tag_names (folded, name, tag_id, alias) \
             VALUES ('carried ' || ?1, 'carried ' || ?1, ?1, 0)",
            vec![tag.into()],
        )
        .await;
    server
        .sql(
            &format!(
                "INSERT INTO item_tags (item_id, tag_id, added_at) \
                 SELECT id, ?1, abs(random() % 1000000) FROM items WHERE {holds}"
            ),
            vec![tag.into()],
        )
        .await;
}

async fn carriers(server: &TestServer, tag: i64) -> i64 {
    server
        .sql_integer(&format!(
            "SELECT count(*) FROM item_tags WHERE tag_id = {tag}"
        ))
        .await
}

/// Deletes the tag; how long it took.
async fn delete_tag(server: &TestServer, tag: i64) -> Duration {
    let started = Instant::now();
    let reply = server
        .send(Method::POST, "/api/tags/delete", json!({"tags": [tag]}))
        .await;
    let took = started.elapsed();
    assert_eq!(reply.status, 204, "{reply:?}");
    took
}

#[tokio::test]
#[ignore = "fills a library with a million items; run by hand"]
async fn the_tag_lists_a_deletion_and_merges_of_a_million_items() {
    let server = tagged(ITEMS).await;
    measure_tag_lists(&server).await;

    let tenth = "added_at / 60000 % 10 = 5";
    let mut tags = TAGS + 1..;
    let mut times = Vec::new();
    for _ in 0..RUNS {
        let tag = tags.next().unwrap();
        carried(&server, tag, tenth).await;
        assert_eq!(carriers(&server, tag).await, CHANGED as i64);
        times.push(delete_tag(&server, tag).await);
    }
    println!(
        "deleting a tag {CHANGED} of {ITEMS} items carry: {}",
        shown(times)
    );

    // Half of the items of the second carry the tag merged into it as well.
    for (name, holds, before, after) in [
        ("none carries", "0", 0, CHANGED),
        (
            "as many carry, half of them the same",
            "added_at / 60000 % 20 IN (5, 6)",
            CHANGED,
            CHANGED * 3 / 2,
        ),
    ] {
        let mut times = Vec::new();
        for _ in 0..RUNS {
            let (tag, into) = (tags.next().unwrap(), tags.next().unwrap());
            carried(&server, tag, tenth).await;
            carried(&server, into, holds).await;
            assert_eq!(carriers(&server, tag).await, CHANGED as i64);
            assert_eq!(carriers(&server, into).await, before as i64);
            let body = json!({"tags": [tag], "into": into});
            let started = Instant::now();
            let reply = server.send(Method::POST, "/api/tags/merge", body).await;
            times.push(started.elapsed());
            assert_eq!(reply.status, 200, "{reply:?}");
            assert_eq!(carriers(&server, into).await, after as i64);
            delete_tag(&server, into).await;
        }
        println!(
            "merging a tag {CHANGED} of {ITEMS} items carry into one {name}: {}",
            shown(times)
        );
    }
    server.stop().await;
}
