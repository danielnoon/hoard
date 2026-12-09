//! The server recovers the jobs its last run left when it opens a library. What recovery
//! does with each job is tested in `jobs::tests`; this shows `Server::open` runs it.

mod support;

use hoard_server::db::{self, Database};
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
