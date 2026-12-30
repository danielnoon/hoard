//! Positional fetching at 1M items, measured by hand: it is slow to fill and its numbers
//! belong to a machine. Run it in release mode:
//!
//! ```text
//! cargo test --release -p hoard-server --test grid_at_scale -- --ignored --nocapture
//! ```
//!
//! The library is one page and one version per item, about 5 % sensitive, 2 % trashed and
//! 30 % in the Inbox, written straight to the tables with blobs as rows only.

mod support;

use std::time::{Duration, Instant};

use hoard_api::{GridAnswer, GridRange};
use hoard_server::db::Database;
use hoard_server::items::Actor;
use hoard_server::items::grid::{GridRequest, Place, grid};
use support::Scratch;

const ITEMS: i64 = 1_000_000;

fn median(mut times: Vec<Duration>) -> Duration {
    times.sort();
    times[times.len() / 2]
}

/// The items of a range that asked for items.
fn range_of(answer: GridAnswer) -> GridRange {
    match answer {
        GridAnswer::Range(range) => range,
        GridAnswer::Ids(_) => panic!("IDs answered"),
    }
}

#[tokio::test]
#[ignore = "fills a library with a million items; run by hand"]
async fn a_range_of_a_million_items_is_fetched_by_position() {
    let scratch = Scratch::new();
    let database = Database::open(&scratch.path().join("hoard.db")).unwrap();

    let started = Instant::now();
    database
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
                 DROP TABLE seq;"
            ))
        })
        .await
        .unwrap();
    println!("filled {ITEMS} items in {:?}", started.elapsed());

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
    println!("SQLite {version}; {cpu}");

    let actor = Actor {
        user: 1,
        sees_sensitive: false,
    };
    let range = |offset: u32| GridRequest {
        place: Place::All,
        sort: None,
        offset,
        limit: Some(200),
        until: None,
        only: None,
    };
    let first = database
        .read(move |c| grid(c, &range(0), actor))
        .await
        .map(range_of)
        .unwrap();
    let total = u32::try_from(first.total).unwrap();
    println!("All, not seeing sensitive items: {total} items");

    for (name, offset) in [
        ("offset 0", 0),
        ("offset 500000", 500_000),
        ("the last full range", total - 200),
    ] {
        let mut times = Vec::new();
        for _ in 0..5 {
            let started = Instant::now();
            let range = database
                .read(move |c| grid(c, &range(offset), actor))
                .await
                .map(range_of)
                .unwrap();
            times.push(started.elapsed());
            assert_eq!(range.items.len(), 200);
            assert_eq!(range.total, first.total);
        }
        println!("{name}: median {:?} of {times:?}", median(times.clone()));
    }
    database.close().await;
}
