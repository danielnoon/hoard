//! The server recovers the jobs its last run left when it opens a library. What recovery
//! does with each job is tested in `jobs::tests`; this shows `Server::open` runs it.

mod support;

use std::time::Duration;

use hoard_api::{JobHappened, ServerEvent};
use hoard_server::db::{self, Database};
use hoard_server::events::Next;
use hoard_server::{ServeOptions, Server};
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
    })
    .await
    .unwrap();
    drop(server);

    let database = Database::open(&library.join(db::FILE)).unwrap();
    let (state, error): (String, String) = database
        .read(|connection| {
            connection.query_row("SELECT state, last_error FROM jobs", [], |row| {
                Ok((row.get(0)?, row.get(1)?))
            })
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
