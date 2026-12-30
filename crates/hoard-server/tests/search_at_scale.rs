//! Search, tag suggestions, the Trash's field sorts and the tag and collection lists'
//! counts at 10,000 items and above, measured by hand: it is slow to fill and its numbers
//! belong to a machine. Run it in release mode, at the size `HOARD_SCALE_ITEMS` gives
//! (10,000 when it is not set):
//!
//! ```text
//! HOARD_SCALE_ITEMS=100000 cargo test --release -p hoard-server --test search_at_scale -- --ignored --nocapture
//! ```
//!
//! The library is one page and one version per item, 5 % sensitive, 2 % trashed and 30 %
//! in the Inbox, with titles of a few words (one in ten holding an accented one, so the
//! text sort's decomposition is measured), a custom text field on half, one tag per 20
//! items in a tree three deep with two on each item, and one collection per 50 items,
//! regular and smart, written straight to the tables with blobs as rows only. Each figure
//! is the median of five runs.

mod support;

use std::time::{Duration, Instant};

use hoard_api::{SearchScope, Sort};
use hoard_api::{GridAnswer, GridRange};
use hoard_server::collections;
use hoard_server::db::Database;
use hoard_server::items::Actor;
use hoard_server::items::grid::{GridRequest, Place, grid};
use hoard_server::search::{SearchRequest, search};
use hoard_server::tags;
use support::Scratch;

const DEFAULT_ITEMS: i64 = 10_000;

fn median(mut times: Vec<Duration>) -> Duration {
    times.sort();
    times[times.len() / 2]
}

/// Runs `run` five times and prints the median of the times with `name`.
async fn measure<F, T>(name: &str, mut run: F) -> T
where
    F: AsyncFnMut() -> T,
{
    let mut times = Vec::new();
    let mut last = None;
    for _ in 0..5 {
        let started = Instant::now();
        let result = run().await;
        times.push(started.elapsed());
        last = Some(result);
    }
    println!("{name}: median {:?} of {times:?}", median(times.clone()));
    last.expect("five runs")
}

/// The items of a range that asked for items.
fn range_of(answer: GridAnswer) -> GridRange {
    match answer {
        GridAnswer::Range(range) => range,
        GridAnswer::Ids(_) => panic!("IDs answered"),
    }
}

#[tokio::test]
#[ignore = "fills a library with thousands of items; run by hand"]
async fn search_suggestions_the_trash_and_the_lists_at_scale() {
    let items: i64 = std::env::var("HOARD_SCALE_ITEMS")
        .ok()
        .and_then(|text| text.parse().ok())
        .unwrap_or(DEFAULT_ITEMS);
    assert!(items >= 500, "HOARD_SCALE_ITEMS is at least 500");
    let tag_count = items / 20;
    let tag_roots = (tag_count / 10).max(1);
    let tag_middles = (tag_count * 3 / 10).max(1);
    let collection_count = items / 50;
    let collection_roots = (collection_count / 4).max(1);

    let scratch = Scratch::new();
    let database = Database::open(&scratch.path().join("hoard.db")).unwrap();

    let started = Instant::now();
    database
        .write(move |tx| {
            tx.execute_batch(&format!(
                "CREATE TEMP TABLE seq AS WITH RECURSIVE s(n) AS \
                     (SELECT 1 UNION ALL SELECT n + 1 FROM s WHERE n < {items}) SELECT n FROM s;
                 CREATE TEMP TABLE vocab (i INTEGER PRIMARY KEY, w TEXT NOT NULL);
                 INSERT INTO vocab SELECT n - 1, printf('w%02d', n - 1) FROM seq WHERE n <= 60;
                 CREATE TEMP TABLE tag_words (i INTEGER PRIMARY KEY, w TEXT NOT NULL);
                 INSERT INTO tag_words VALUES (0, 'animal'), (1, 'bird'), (2, 'cat'), (3, 'dog'),
                     (4, 'eagle'), (5, 'fish'), (6, 'goat'), (7, 'horse'), (8, 'ibis'),
                     (9, 'jay'), (10, 'kite'), (11, 'lion'), (12, 'mole'), (13, 'newt'),
                     (14, 'otter'), (15, 'panda'), (16, 'quail'), (17, 'raven'), (18, 'seal'),
                     (19, 'toad');

                 INSERT INTO blobs (id, size) SELECT printf('b3:%064x', n), 1000 FROM seq;
                 INSERT INTO fields (id, key, key_folded, name, name_folded, type, created_at)
                     VALUES (1, 'notes', 'notes', 'Notes', 'notes', 'text', 0);
                 INSERT INTO items (id, title, inbox, sensitive, trashed_at, added_at, changed_at)
                     SELECT unhex(printf('%032x', n)),
                            (SELECT w FROM vocab WHERE i = n % 60) || ' '
                                || (SELECT w FROM vocab WHERE i = (n * 7) % 60)
                                || CASE WHEN n % 3 = 0 THEN ' the' ELSE '' END
                                || CASE WHEN n % 1000 = 7 THEN ' zebra' ELSE '' END
                                || CASE WHEN n % 10 = 5 THEN ' Émile' ELSE '' END,
                            n % 10 < 3, n % 20 = 0,
                            CASE WHEN n % 50 = 1 THEN 1700000000000 + n * 60000 + 1 END,
                            1700000000000 + n * 60000, 1700000000000 + n * 60000
                     FROM seq;
                 INSERT INTO pages (id, item_id, position)
                     SELECT n, unhex(printf('%032x', n)), 0 FROM seq;
                 INSERT INTO versions (id, page_id, blob_id, is_default, file_name, kind, added_at)
                     SELECT n, n, printf('b3:%064x', n), 1, printf('%d.jpg', n), 'image', 0 FROM seq;
                 INSERT INTO item_fields (item_id, field_id, text_value)
                     SELECT unhex(printf('%032x', n)), 1,
                            (SELECT w FROM vocab WHERE i = (n * 11) % 60) || ' notes'
                     FROM seq WHERE n % 2 = 0;

                 INSERT INTO tags (id, parent_id, created_at)
                     SELECT n,
                            CASE WHEN n <= {tag_roots} THEN NULL
                                 WHEN n <= {tag_roots} + {tag_middles}
                                     THEN (n % {tag_roots}) + 1
                                 ELSE {tag_roots} + (n % {tag_middles}) + 1 END,
                            0
                     FROM seq WHERE n <= {tag_count};
                 INSERT INTO tag_names (folded, name, tag_id, alias)
                     SELECT printf('%s%d', (SELECT w FROM tag_words WHERE i = n % 20), n),
                            printf('%s%d', (SELECT w FROM tag_words WHERE i = n % 20), n), n, 0
                     FROM seq WHERE n <= {tag_count};
                 INSERT OR IGNORE INTO item_tags (tag_id, item_id, added_at)
                     SELECT (n % {tag_count}) + 1, unhex(printf('%032x', n)), 0 FROM seq;
                 INSERT OR IGNORE INTO item_tags (tag_id, item_id, added_at)
                     SELECT ((n * 7 + 3) % {tag_count}) + 1, unhex(printf('%032x', n)), 0 FROM seq;

                 INSERT INTO collections (id, parent_id, name, folded, position, smart, query, created_at)
                     SELECT n,
                            CASE WHEN n <= {collection_roots} THEN NULL
                                 ELSE ((n - 1) % {collection_roots}) + 1 END,
                            printf('col%d', n), printf('col%d', n), n,
                            n > {collection_roots} AND n % 5 = 0,
                            CASE WHEN n > {collection_roots} AND n % 5 = 0
                                 THEN 'text:' || (SELECT w FROM vocab WHERE i = n % 60) END,
                            0
                     FROM seq WHERE n <= {collection_count};
                 INSERT INTO collection_items (collection_id, item_id, position, added_at)
                     SELECT collections.id, unhex(printf('%032x', n)), n, 0
                     FROM seq JOIN collections ON collections.id = ((n * 2654435761 + 7) % {collection_count}) + 1
                     WHERE collections.smart = 0;
                 DROP TABLE seq;"
            ))
        })
        .await
        .unwrap();
    println!("filled {items} items in {:?}", started.elapsed());

    let (version, cpu): (String, String) = (
        database
            .read(|c| c.query_row("SELECT sqlite_version()", [], |row| row.get(0)))
            .await
            .unwrap(),
        std::fs::read_to_string("/proc/cpuinfo")
            .ok()
            .and_then(|text| {
                text.lines()
                    .find(|line| line.starts_with("model name"))
                    .and_then(|line| line.split_once(':').map(|(_, name)| name.trim().to_owned()))
            })
            .unwrap_or_default(),
    );
    println!("SQLite {version}; {cpu}; {items} items");

    let actor = Actor {
        user: 1,
        sees_sensitive: false,
    };
    let tag_name = |id: i64| {
        database.read(move |c| {
            c.query_row(
                "SELECT name FROM tag_names WHERE tag_id = ?1",
                [id],
                |row| row.get::<_, String>(0),
            )
        })
    };
    let root_tag = tag_name(1).await.unwrap();
    let leaf_tag = tag_name(tag_count).await.unwrap();

    // A search of 200 items.
    let twenty = (0..20)
        .map(|i| format!("title:w{:02}", i * 3))
        .collect::<Vec<_>>()
        .join(" or ");
    let queries = [
        ("an empty query", String::new()),
        ("text: of a common word", "text:the".to_owned()),
        ("text: of a rare word", "text:zebra".to_owned()),
        ("text: of a prefix", "text:w1".to_owned()),
        ("title: contains", "title:w2".to_owned()),
        ("a tag term, a root", root_tag),
        ("a tag term, a leaf", leaf_tag),
        ("an in: term", "in:col1".to_owned()),
        ("a 20-term query", twenty),
    ];
    let sorts = [
        ("added:desc", Sort::added_newest()),
        (
            "title:asc",
            Sort::Field {
                key: "title".into(),
                descending: false,
            },
        ),
    ];
    for (label, query) in &queries {
        for (sort_label, sort) in &sorts {
            let request = SearchRequest {
                query: query.clone(),
                scope: SearchScope::All,
                utc_offset: 0,
                sort: Some(sort.clone()),
                saved_sort: None,
                offset: 0,
                limit: Some(200),
                until: None,
                only: None,
            };
            let range = measure(&format!("search, {label}, {sort_label}"), async || {
                let request = request.clone();
                database
                    .read(move |c| search(c, &request, actor))
                    .await
                    .map(range_of)
                    .unwrap()
            })
            .await;
            if query == "in:col1" {
                assert!(range.total >= 1, "in:col1 matches no item");
            }
            println!(
                "    {} matches, {} items returned",
                range.total,
                range.items.len()
            );
        }
    }

    // A tag suggestion of one and of three letters.
    for text in ["a", "ani"] {
        let found = measure(&format!("tag suggestion of {text:?}"), async || {
            database
                .read(move |c| tags::suggestions(c, text, 10, actor))
                .await
                .unwrap()
        })
        .await;
        println!("    {} suggestions", found.len());
    }

    // The Trash's first range in a field sort, with its count.
    for key in ["title", "added"] {
        let sort: Sort = format!("{key}:asc").parse().unwrap();
        let range = measure(&format!("the Trash, first range, {key}:asc"), async || {
            let request = GridRequest {
                place: Place::Trash,
                sort: Some(sort.clone()),
                offset: 0,
                limit: Some(200),
                until: None,
                only: None,
            };
            database
                .read(move |c| grid(c, &request, actor))
                .await
                .map(range_of)
                .unwrap()
        })
        .await;
        println!(
            "    {} trashed, {} items returned",
            range.total,
            range.items.len()
        );
    }

    // `GET /api/tags` and `GET /api/collections`: a range of 100 with its counts.
    let tag_range = measure("tags, a range of 100 with counts", async || {
        let request = tags::ChildrenRequest {
            parent: None,
            offset: 0,
            limit: 100,
            until: None,
        };
        database
            .read(move |c| tags::children(c, &request, actor))
            .await
            .unwrap()
    })
    .await;
    println!(
        "    {} top-level tags, {} returned",
        tag_range.total,
        tag_range.tags.len()
    );
    let collection_range = measure("collections, a range of 100 with counts", async || {
        let request = collections::ChildrenRequest {
            parent: None,
            offset: 0,
            limit: 100,
            until: None,
        };
        database
            .read(move |c| collections::children(c, &request, actor))
            .await
            .unwrap()
    })
    .await;
    println!(
        "    {} top-level collections, {} returned",
        collection_range.total,
        collection_range.collections.len()
    );
    // The smart collections are below the top level: the first range of the children of
    // the first, which holds several of them.
    let smart_range = measure(
        "collections, a range of 100 of a parent's children with counts",
        async || {
            let request = collections::ChildrenRequest {
                parent: Some(hoard_api::CollectionId(1)),
                offset: 0,
                limit: 100,
                until: None,
            };
            database
                .read(move |c| collections::children(c, &request, actor))
                .await
                .unwrap()
        },
    )
    .await;
    println!(
        "    {} children, {} returned",
        smart_range.total,
        smart_range.collections.len()
    );
    database.close().await;
}
