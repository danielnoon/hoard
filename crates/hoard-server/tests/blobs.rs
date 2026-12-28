//! The blob store, opened by the server with its library.

mod support;

use std::fs;

use hoard_server::blobs::{BlobId, BlobStore};
use hoard_server::{ServeOptions, Server, StartError};
use support::{Scratch, TestServer};

fn options(library: std::path::PathBuf) -> ServeOptions {
    ServeOptions {
        library,
        socket: None,
        local_only: true,
        port: 0,
        fixed_addresses: None,
    }
}

#[tokio::test]
async fn a_new_library_has_its_blob_folders() {
    let server = TestServer::start().await;
    let blobs = server.library().join("blobs");
    assert!(blobs.join("tmp").is_dir());
    assert!(blobs.join("b3").join("00").is_dir());
    assert!(blobs.join("b3").join("ff").is_dir());
}

#[tokio::test]
async fn starting_clears_writes_a_crash_left_half_done() {
    let scratch = Scratch::new();
    let library = scratch.path().join("library");
    let server = Server::open(&options(library.clone())).await.unwrap();
    drop(server);
    let stale = library.join("blobs/tmp/7");
    fs::write(&stale, b"cut off").unwrap();

    let server = Server::open(&options(library)).await.unwrap();
    assert!(!stale.exists());
    drop(server);
}

#[tokio::test]
async fn a_second_server_leaves_the_first_ones_writes_alone() {
    // A server that fails to take the library's lock must not open the blob store: the
    // files in `tmp` belong to the server that holds it.
    let scratch = Scratch::new();
    let library = scratch.path().join("library");
    let first = Server::open(&options(library.clone())).await.unwrap();
    let in_progress = library.join("blobs/tmp/0");
    fs::write(&in_progress, b"being written").unwrap();

    let error = Server::open(&options(library)).await.unwrap_err();
    assert!(matches!(error, StartError::Library(_)), "{error}");
    assert!(in_progress.exists());
    drop(first);
}

#[tokio::test]
async fn the_store_is_open_before_the_socket_is() {
    // A socket that cannot be made stops the server after the blob store opened and
    // before anything could be served.
    let scratch = Scratch::new();
    let library = scratch.path().join("library");
    let error = Server::open(&ServeOptions {
        library: library.clone(),
        socket: Some(scratch.path().join("no-such-folder").join("s.sock")),
        local_only: true,
        port: 0,
        fixed_addresses: None,
    })
    .await
    .unwrap_err();
    assert!(matches!(error, StartError::Endpoint(_)), "{error}");
    assert!(library.join("blobs/b3/00").is_dir());
}

#[tokio::test]
async fn hashing_moves_nothing_and_placing_stores_the_file() {
    let scratch = Scratch::new();
    let store = BlobStore::open(scratch.path()).unwrap();
    let source = scratch.path().join("upload");
    fs::write(&source, b"hashed, then placed").unwrap();
    let permissions = fs::metadata(&source).unwrap().permissions();
    let id = BlobId::of(b"hashed, then placed");

    // Needs no pin: a removal is held meanwhile.
    let removal = store.removal().await;
    let hashed = store.hash(&source).await.unwrap();
    drop(removal);
    assert_eq!(fs::read(&source).unwrap(), b"hashed, then placed");
    assert_eq!(fs::metadata(&source).unwrap().permissions(), permissions);
    assert_eq!(store.local_path(&id), None);

    let _pin = store.pin().await;
    let stored = store.place(hashed).await.unwrap();
    assert_eq!((stored.id, stored.size), (id, 19));
    assert!(!source.exists());
    let path = store.local_path(&id).expect("the blob is stored");
    assert_eq!(fs::read(path).unwrap(), b"hashed, then placed");
}
