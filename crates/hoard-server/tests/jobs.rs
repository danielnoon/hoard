//! The server recovers the jobs its last run left when it opens a library. What recovery
//! does with each job is tested in `jobs::tests`; this shows `Server::open` runs it.

mod support;

use std::time::Duration;

use hoard_api::{JobHappened, ServerEvent};
use hoard_server::db::{self, Database};
use hoard_server::events::Next;
use hoard_server::{ServeOptions, Server};
use rusqlite::OptionalExtension;
use support::Scratch;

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
    let seen = tokio::time::timeout(Duration::from_secs(20), reconcile)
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
