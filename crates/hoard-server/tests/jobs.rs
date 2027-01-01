//! The server recovers the jobs its last run left when it opens a library. What recovery
//! does with each job is tested in `jobs::tests`; this shows `Server::open` runs it.

mod support;

use hoard_api::{JobHappened, ServerEvent};
use hoard_server::blobs::BlobId;
use hoard_server::db::{self, Database};
use hoard_server::events::Next;
use hoard_server::{ServeOptions, Server};
use rusqlite::OptionalExtension;
use support::{HANG, Scratch};

#[tokio::test(flavor = "multi_thread")]
async fn opening_a_library_recovers_its_jobs() {
    let scratch = Scratch::new();
    let library = scratch.path().join("library");
    std::fs::create_dir(&library).unwrap();
    let database = Database::open(&library.join(db::FILE)).unwrap();
    // As a crash leaves a job: still running. No kind of that name is registered.
    database
        .write(|tx| {
            tx.execute(
                "INSERT INTO jobs (kind, payload, state, attempts, run_at, enqueued_at)
                 VALUES ('gone', '{}', 'running', 1, 0, 0)",
                [],
            )
        })
        .await
        .unwrap();
    database.close().await;

    let server = Server::open(&ServeOptions {
        library: library.clone(),
        socket: None,
        local_only: true,
        port: 0,
        fixed_addresses: None,
    })
    .await
    .unwrap();
    drop(server);

    let database = Database::open(&library.join(db::FILE)).unwrap();
    let (state, error): (String, String) = database
        .read(|connection| {
            connection.query_row(
                "SELECT state, last_error FROM jobs WHERE kind = 'gone'",
                [],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
        })
        .await
        .unwrap();
    assert_eq!(state, "failed");
    assert!(error.contains("gone"), "{error}");
}

#[tokio::test(flavor = "multi_thread")]
async fn every_event_of_a_job_that_runs_at_the_start_reaches_the_hub() {
    let scratch = Scratch::new();
    // Opening enqueues a reconcile, which on an empty library finishes at once.
    let server = Server::open(&ServeOptions {
        library: scratch.path().join("library"),
        socket: None,
        local_only: true,
        port: 0,
        fixed_addresses: None,
    })
    .await
    .unwrap();
    let mut hub = server.state().events.subscribe(None);
    let (stop, stopped) = tokio::sync::oneshot::channel::<()>();
    let running = tokio::spawn(server.run(async {
        let _ = stopped.await;
    }));
    let reconcile = async {
        let mut seen = Vec::new();
        loop {
            let Some(Next::Event(published)) = hub.next().await else {
                panic!("the hub stopped first");
            };
            if let ServerEvent::Job { kind, happened, .. } = published.event
                && kind == "reconcile"
            {
                let ended = matches!(
                    happened,
                    JobHappened::Succeeded | JobHappened::Failed { .. }
                );
                seen.push(happened);
                if ended {
                    return seen;
                }
            }
        }
    };
    let seen = tokio::time::timeout(HANG, reconcile)
        .await
        .expect("the reconcile's end reaches the hub");
    assert_eq!(seen.first(), Some(&JobHappened::Started { attempt: 1 }));
    assert_eq!(seen.last(), Some(&JobHappened::Succeeded), "{seen:?}");
    stop.send(()).unwrap();
    running.await.unwrap().unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn opening_a_library_ends_the_processing_items_whose_jobs_have_all_ended() {
    let scratch = Scratch::new();
    let library = scratch.path().join("library");
    std::fs::create_dir(&library).unwrap();
    let database = Database::open(&library.join(db::FILE)).unwrap();
    let probe_cut_off = hoard_api::ItemId::new_v7(1, [1; 10]);
    let thumbnails_cut_off = hoard_api::ItemId::new_v7(2, [2; 10]);
    let waiting = hoard_api::ItemId::new_v7(3, [3; 10]);
    database
        .write(move |tx| {
            for item in [probe_cut_off, thumbnails_cut_off, waiting] {
                tx.execute(
                    "INSERT INTO items (id, added_at, changed_at, processing) VALUES (?1, 0, 0, 1)",
                    [item.as_bytes().as_slice()],
                )?;
            }
            // Each cut off by as many crashes as its attempts: the recovery fails it,
            // which ends nothing, so the sweep after it refuses the item whose probe
            // failed and makes ready the one whose thumbnails did.
            for (kind, item) in [("probe", probe_cut_off), ("thumbnails", thumbnails_cut_off)] {
                tx.execute(
                    "INSERT INTO jobs (kind, payload, state, attempts, run_at, enqueued_at)
                     VALUES (?1, ?2, 'running', 5, 0, 0)",
                    [
                        kind.to_owned(),
                        serde_json::json!({ "item": item }).to_string(),
                    ],
                )?;
            }
            tx.execute(
                "INSERT INTO jobs (kind, payload, run_at, enqueued_at)
                 VALUES ('thumbnails', ?1, 0, 0)",
                [serde_json::json!({ "item": waiting }).to_string()],
            )
        })
        .await
        .unwrap();
    database.close().await;

    let server = Server::open(&ServeOptions {
        library: library.clone(),
        socket: None,
        local_only: true,
        port: 0,
        fixed_addresses: None,
    })
    .await
    .unwrap();
    drop(server);

    let database = Database::open(&library.join(db::FILE)).unwrap();
    let processing = |item: hoard_api::ItemId| {
        database.read(move |connection| {
            connection
                .query_row(
                    "SELECT processing FROM items WHERE id = ?1",
                    [item.as_bytes().as_slice()],
                    |row| row.get::<_, bool>(0),
                )
                .optional()
        })
    };
    assert_eq!(processing(thumbnails_cut_off).await.unwrap(), Some(false));
    assert_eq!(processing(waiting).await.unwrap(), Some(true));
    assert_eq!(processing(probe_cut_off).await.unwrap(), None);
    let reason: String = database
        .read(move |connection| {
            connection.query_row(
                "SELECT reason FROM refused_items WHERE item_id = ?1",
                [probe_cut_off.as_bytes().as_slice()],
                |row| row.get(0),
            )
        })
        .await
        .unwrap();
    assert_eq!(reason, "not_convertible");
}

#[tokio::test(flavor = "multi_thread")]
async fn an_item_goes_on_without_the_page_whose_convert_the_server_died_at_too_often() {
    let scratch = Scratch::new();
    let library = scratch.path().join("library");
    std::fs::create_dir(&library).unwrap();
    let database = Database::open(&library.join(db::FILE)).unwrap();
    let item = hoard_api::ItemId::new_v7(1, [1; 10]);
    database
        .write(move |tx| {
            tx.execute(
                "INSERT INTO items (id, added_at, changed_at, processing) VALUES (?1, 0, 0, 1)",
                [item.as_bytes().as_slice()],
            )?;
            // Only the second is still to be converted.
            for (page, convertible) in [(1_u8, false), (2, true), (3, false)] {
                let blob = BlobId::of(&[page]).to_string();
                tx.execute("INSERT INTO blobs (id, size) VALUES (?1, 1)", [&blob])?;
                tx.execute(
                    "INSERT INTO pages (id, item_id, position) VALUES (?1, ?2, ?1 - 1)",
                    (page, item.as_bytes().as_slice()),
                )?;
                tx.execute(
                    "INSERT INTO versions (page_id, blob_id, is_default, kind, added_at, convertible)
                     VALUES (?1, ?2, 1, 'image', 0, ?3)",
                    (page, blob, convertible),
                )?;
            }
            // Cut off by a crash at its last attempt.
            tx.execute(
                "INSERT INTO jobs (kind, payload, state, attempts, run_at, enqueued_at)
                 VALUES ('convert', ?1, 'running', 5, 0, 0)",
                [serde_json::json!({ "item": item, "page": 2, "device": 7 }).to_string()],
            )
        })
        .await
        .unwrap();
    database.close().await;

    let server = Server::open(&ServeOptions {
        library: library.clone(),
        socket: None,
        local_only: true,
        port: 0,
        fixed_addresses: None,
    })
    .await
    .unwrap();
    drop(server);

    let database = Database::open(&library.join(db::FILE)).unwrap();
    let (pages, processing, refused, next) = database
        .read(move |connection| {
            let pages = connection
                .prepare("SELECT id, position FROM pages ORDER BY position")?
                .query_map([], |row| Ok((row.get::<_, i64>(0)?, row.get::<_, i64>(1)?)))?
                .collect::<Result<Vec<_>, _>>()?;
            let processing: bool =
                connection.query_row("SELECT processing FROM items", [], |row| row.get(0))?;
            let refused: (i64, String) =
                connection.query_row("SELECT page_id, reason FROM refused_pages", [], |row| {
                    Ok((row.get(0)?, row.get(1)?))
                })?;
            let next: String = connection.query_row(
                "SELECT payload FROM jobs WHERE kind = 'thumbnails' AND state = 'queued'",
                [],
                |row| row.get(0),
            )?;
            Ok::<_, rusqlite::Error>((pages, processing, refused, next))
        })
        .await
        .unwrap();
    assert_eq!(pages, [(1, 0), (3, 1)]);
    assert!(processing);
    assert_eq!(refused, (2, "not_convertible".to_owned()));
    // The thumbnails of the pages left, whose end makes the item ready.
    let next: serde_json::Value = serde_json::from_str(&next).unwrap();
    assert_eq!(next, serde_json::json!({ "item": item, "device": 7 }));
}

#[tokio::test(flavor = "multi_thread")]
async fn opening_a_library_ends_or_goes_on_with_the_pages_added_to_an_item() {
    let scratch = Scratch::new();
    let library = scratch.path().join("library");
    std::fs::create_dir(&library).unwrap();
    let database = Database::open(&library.join(db::FILE)).unwrap();
    let item = hoard_api::ItemId::new_v7(1, [1; 10]);
    database
        .write(move |tx| {
            tx.execute(
                "INSERT INTO items (id, added_at, changed_at) VALUES (?1, 0, 0)",
                [item.as_bytes().as_slice()],
            )?;
            for page in 1_u8..=5 {
                let blob = BlobId::of(&[page]).to_string();
                tx.execute("INSERT INTO blobs (id, size) VALUES (?1, 1)", [&blob])?;
                tx.execute(
                    "INSERT INTO pages (id, item_id, position, pending) \
                     VALUES (?1, ?2, ?1 - 1, ?1 > 1)",
                    (page, item.as_bytes().as_slice()),
                )?;
                tx.execute(
                    "INSERT INTO versions \
                     (page_id, blob_id, is_default, kind, added_at, convertible) \
                     VALUES (?1, ?2, 1, 'image', 0, ?1 = 3)",
                    (page, blob),
                )?;
            }
            // The server died at each: too often at all but the last.
            for (kind, page, attempts) in [
                ("probe", 2, 5),
                ("convert", 3, 5),
                ("thumbnails", 4, 5),
                ("probe", 5, 1),
            ] {
                let payload = serde_json::json!({ "item": item, "page": page, "added": page });
                tx.execute(
                    "INSERT INTO jobs (kind, payload, state, attempts, run_at, enqueued_at)
                     VALUES (?1, ?2, 'running', ?3, 0, 0)",
                    (kind, payload.to_string(), attempts),
                )?;
            }
            Ok::<_, rusqlite::Error>(())
        })
        .await
        .unwrap();
    database.close().await;

    let server = Server::open(&ServeOptions {
        library: library.clone(),
        socket: None,
        local_only: true,
        port: 0,
        fixed_addresses: None,
    })
    .await
    .unwrap();
    drop(server);

    let database = Database::open(&library.join(db::FILE)).unwrap();
    let (pages, refused, queued) = database
        .read(|connection| {
            let pairs = |sql: &str| {
                connection
                    .prepare(sql)?
                    .query_map([], |row| Ok((row.get::<_, i64>(0)?, row.get::<_, i64>(1)?)))?
                    .collect::<Result<Vec<_>, rusqlite::Error>>()
            };
            let pages = pairs("SELECT id, pending FROM pages ORDER BY position")?;
            let refused = pairs("SELECT page_id, 0 FROM refused_pages ORDER BY page_id")?;
            let queued = pairs(
                "SELECT json_extract(payload, '$.added'), kind = 'probe' FROM jobs \
                 WHERE state = 'queued' AND kind <> 'reconcile'",
            )?;
            Ok::<_, rusqlite::Error>((pages, refused, queued))
        })
        .await
        .unwrap();
    assert_eq!(pages, [(1, 0), (4, 0), (5, 1)]);
    assert_eq!(refused, [(2, 0), (3, 0)]);
    assert_eq!(queued, [(5, 1)]);
}
