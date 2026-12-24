//! The network listener: served over TCP, opened and closed by an admin through the
//! API, and reporting where it can be reached (docs/design/server.md).

mod support;

use std::net::Ipv4Addr;

use hoard_api::Role;
use hyper::Method;
use serde_json::{Value, json};
use support::{HANG, Reply, TestServer};

fn assert_error(reply: &Reply, status: u16, code: &str) {
    assert_eq!(reply.status, status, "{reply:?}");
    assert_eq!(reply.json()["code"], code, "{reply:?}");
}

fn off() -> Value {
    json!({"on": false, "addresses": []})
}

/// Whether a new TCP connection to `port` on loopback is accepted.
async fn accepts(port: u16) -> bool {
    tokio::net::TcpStream::connect(("127.0.0.1", port))
        .await
        .is_ok()
}

#[tokio::test]
async fn a_tcp_connection_from_loopback_is_a_network_peer() {
    let server = TestServer::sharing().await;
    let reply = server.tcp(None).get("/api/me").await;
    assert_error(&reply, 401, "unauthenticated");
    assert_eq!(reply.header("www-authenticate"), Some("Bearer"));

    let sam = server.pair("Sam", Role::Editor).await;
    let reply = server.tcp(Some(&sam.token)).get("/api/me").await;
    assert_eq!(reply.status, 200, "{reply:?}");
    assert_eq!(reply.json()["device"]["id"], sam.device.id);
    assert_eq!(reply.json()["user"]["id"], sam.user.id);
    server.stop().await;
}

#[tokio::test]
async fn server_info_gives_the_library_name_over_tcp_and_the_socket() {
    let server = TestServer::sharing().await;
    let name = hoard_server::library::name();
    let reply = server.tcp(None).get("/api/server-info").await;
    assert_eq!(reply.status, 200, "{reply:?}");
    assert_eq!(reply.json()["library_name"], name);
    let reply = server.get("/api/server-info").await;
    assert_eq!(reply.json()["library_name"], name);
    server.stop().await;
}

#[tokio::test]
async fn a_local_only_server_is_not_sharing() {
    let server = TestServer::start().await;
    let reply = server.get("/api/sharing").await;
    assert_eq!(reply.status, 200, "{reply:?}");
    assert_eq!(reply.json(), off());
    server.stop().await;
}

#[tokio::test]
async fn an_open_listener_reports_its_addresses_on_the_port_bound() {
    // Not `TestServer::sharing`, which fixes the addresses this test is about.
    let server = TestServer::start_with(false, 0).await;
    let port = server.port();
    assert_ne!(port, 0);
    let reply = server.get("/api/sharing").await;
    assert_eq!(reply.status, 200, "{reply:?}");
    let sharing = reply.json();
    assert_eq!(sharing["on"], true);
    for address in sharing["addresses"].as_array().unwrap() {
        let address = address.as_str().unwrap();
        let ip = address
            .strip_prefix("http://")
            .and_then(|rest| rest.strip_suffix(&format!(":{port}")))
            .unwrap_or_else(|| panic!("{address} is not http://<ip>:{port}"));
        let ip: Ipv4Addr = ip.parse().unwrap();
        assert!(!ip.is_loopback() && !ip.is_unspecified(), "{address}");
    }
    server.stop().await;
}

#[tokio::test]
async fn me_gives_the_listeners_addresses_while_it_is_open() {
    let server = TestServer::sharing().await;
    // Two, in an order of their own, so that all are given and as they are.
    let addresses = vec![
        format!("http://127.0.0.1:{}", server.port()),
        "http://10.0.0.1:1".to_owned(),
    ];
    server.state().sharing.fix_addresses(addresses.clone());
    assert_eq!(
        server.get("/api/sharing").await.json()["addresses"],
        json!(addresses)
    );
    let vic = server.pair("Vic", Role::Viewer).await;
    let me = server.tcp(Some(&vic.token)).get("/api/me").await;
    assert_eq!(me.status, 200, "{me:?}");
    assert_eq!(me.json()["addresses"], json!(addresses));
    assert_eq!(
        server.get("/api/me").await.json()["addresses"],
        json!(addresses)
    );

    let reply = server
        .send(Method::PUT, "/api/sharing", json!({"on": false}))
        .await;
    assert_eq!(reply.status, 200, "{reply:?}");
    assert_eq!(server.get("/api/me").await.json()["addresses"], json!([]));
    server.stop().await;
}

#[tokio::test]
async fn put_opens_and_closes_the_listener() {
    let server = TestServer::start().await;
    let on = server
        .send(Method::PUT, "/api/sharing", json!({"on": true}))
        .await;
    assert_eq!(on.status, 200, "{on:?}");
    assert_eq!(on.json()["on"], true);
    let port = server.port();
    assert_ne!(port, 0);
    assert_eq!(server.tcp(None).get("/api/server-info").await.status, 200);

    // Already on: nothing changes.
    let again = server
        .send(Method::PUT, "/api/sharing", json!({"on": true}))
        .await;
    assert_eq!(again.status, 200, "{again:?}");
    assert_eq!(again.json(), on.json());
    assert_eq!(server.port(), port);

    let reply = server
        .send(Method::PUT, "/api/sharing", json!({"on": false}))
        .await;
    assert_eq!(reply.status, 200, "{reply:?}");
    assert_eq!(reply.json(), off());
    assert!(!accepts(port).await, "the listener is still open");
    assert_eq!(server.get("/api/sharing").await.json(), off());

    // Already off: nothing changes.
    let reply = server
        .send(Method::PUT, "/api/sharing", json!({"on": false}))
        .await;
    assert_eq!(reply.status, 200, "{reply:?}");
    assert_eq!(reply.json(), off());

    let reply = server
        .send(Method::PUT, "/api/sharing", json!({"on": true}))
        .await;
    assert_eq!(reply.status, 200, "{reply:?}");
    assert_eq!(server.port(), port, "on again binds the same port");
    assert_eq!(server.tcp(None).get("/api/server-info").await.status, 200);
    server.stop().await;
}

#[tokio::test]
async fn a_port_in_use_is_refused_and_sharing_stays_off() {
    let taken = std::net::TcpListener::bind((Ipv4Addr::UNSPECIFIED, 0)).unwrap();
    let port = taken.local_addr().unwrap().port();
    let server = TestServer::start_with(true, port).await;
    let reply = server
        .send(Method::PUT, "/api/sharing", json!({"on": true}))
        .await;
    assert_error(&reply, 409, "port_in_use");
    assert!(
        reply.json()["message"]
            .as_str()
            .unwrap()
            .contains(&port.to_string()),
        "{reply:?}"
    );
    assert_eq!(server.get("/api/sharing").await.json(), off());
    server.stop().await;
}

#[tokio::test]
async fn closing_over_tcp_is_answered_on_that_connection() {
    let server = TestServer::sharing().await;
    let port = server.port();
    let ada = server.pair("Ada", Role::Admin).await;
    // Closing does not wait on its own connection: one that did would be cut, with this
    // answer unsent, at the drain deadline.
    let reply = tokio::time::timeout(
        HANG,
        server
            .tcp(Some(&ada.token))
            .send(Method::PUT, "/api/sharing", Some(json!({"on": false}))),
    )
    .await
    .expect("the server answered");
    assert_eq!(reply.status, 200, "{reply:?}");
    assert_eq!(reply.json(), off());
    assert!(!accepts(port).await, "the listener is still open");

    let reply = server
        .send(Method::PUT, "/api/sharing", json!({"on": true}))
        .await;
    assert_eq!(reply.status, 200, "{reply:?}");
    let reply = server.tcp(Some(&ada.token)).get("/api/sharing").await;
    assert_eq!(reply.status, 200, "{reply:?}");
    assert_eq!(reply.json()["on"], true);
    server.stop().await;
}

#[tokio::test]
async fn sharing_is_an_admins() {
    let server = TestServer::sharing().await;
    let sam = server.pair("Sam", Role::Editor).await;
    let ada = server.pair("Ada", Role::Admin).await;
    let off = Some(json!({"on": false}));

    assert_error(
        &server.tcp(None).get("/api/sharing").await,
        401,
        "unauthenticated",
    );
    assert_error(
        &server
            .tcp(None)
            .send(Method::PUT, "/api/sharing", off.clone())
            .await,
        401,
        "unauthenticated",
    );
    assert_error(
        &server.tcp(Some(&sam.token)).get("/api/sharing").await,
        403,
        "forbidden",
    );
    assert_error(
        &server
            .tcp(Some(&sam.token))
            .send(Method::PUT, "/api/sharing", off.clone())
            .await,
        403,
        "forbidden",
    );
    assert_error(
        &server
            .tcp(Some(&ada.token))
            .send(
                Method::PUT,
                "/api/sharing",
                Some(json!({"on": false, "port": 80})),
            )
            .await,
        400,
        "invalid_request",
    );
    let reply = server.tcp(Some(&ada.token)).get("/api/sharing").await;
    assert_eq!(reply.status, 200, "{reply:?}");
    assert_eq!(reply.json()["on"], true, "a refused request changed it");
    server.stop().await;
}

#[tokio::test]
async fn closing_sharing_ends_its_event_streams_at_once() {
    let server = TestServer::sharing().await;
    let sam = server.pair("Sam", Role::Viewer).await;
    let mut stream = server.tcp(Some(&sam.token)).events(None).await;
    assert_eq!(stream.status, 200);
    stream.quiet(&server).await;
    // Paused only while no TCP is waited on: the clock would jump past a limit if the
    // kernel delivered something a moment late.
    tokio::time::pause();
    let closed = tokio::time::Instant::now();
    let reply = server
        .send(Method::PUT, "/api/sharing", json!({"on": false}))
        .await;
    assert_eq!(reply.status, 200, "{reply:?}");
    // Stopping waits for the closed listener's connections.
    server.stop().await;
    // A test against the drain deadline, on the paused clock: the stream was not left to it.
    assert!(closed.elapsed() < hoard_server::DRAIN_DEADLINE);
    tokio::time::resume();
    stream.ends().await;
}

#[tokio::test]
async fn a_change_of_the_switch_is_announced_to_every_stream() {
    let server = TestServer::start().await;
    let sam = server.pair("Sam", Role::Viewer).await;
    let mut owner = server.events(None).await;
    let mut sams = server.device(&sam).events(None).await;
    let local = server.get("/api/me").await.json()["device"]["id"].clone();
    let told = json!({"type": "sharing_changed", "device": local});

    for on in [true, false] {
        let reply = server
            .send(Method::PUT, "/api/sharing", json!({"on": on}))
            .await;
        assert_eq!(reply.status, 200, "{reply:?}");
        assert_eq!(reply.json()["on"], on);
        for stream in [&mut owner, &mut sams] {
            assert_eq!(stream.data().await, told);
        }
        // Asking for the state it is in changes nothing, and announces nothing.
        let again = server
            .send(Method::PUT, "/api/sharing", json!({"on": on}))
            .await;
        assert_eq!(again.status, 200, "{again:?}");
        owner.quiet(&server).await;
        sams.quiet(&server).await;
    }
    server.stop().await;
}

#[tokio::test]
async fn a_refused_change_of_the_switch_announces_nothing() {
    let taken = std::net::TcpListener::bind((Ipv4Addr::UNSPECIFIED, 0)).unwrap();
    let port = taken.local_addr().unwrap().port();
    let server = TestServer::start_with(true, port).await;
    let mut owner = server.events(None).await;
    let reply = server
        .send(Method::PUT, "/api/sharing", json!({"on": true}))
        .await;
    assert_error(&reply, 409, "port_in_use");
    owner.quiet(&server).await;
    server.stop().await;
}

#[tokio::test]
async fn changes_of_the_switch_at_once_are_each_announced_once() {
    let server = TestServer::start().await;
    let mut owner = server.events(None).await;
    let local = server.get("/api/me").await.json()["device"]["id"].clone();
    let told = json!({"type": "sharing_changed", "device": local});

    // On and off at once, from closed: on then off is two changes; off then on, one.
    for _ in 0..5 {
        let (on, off) = tokio::join!(
            server.send(Method::PUT, "/api/sharing", json!({"on": true})),
            server.send(Method::PUT, "/api/sharing", json!({"on": false})),
        );
        assert_eq!((on.status, off.status), (200, 200), "{on:?} {off:?}");
        let now_on = server.get("/api/sharing").await.json()["on"] == true;
        for _ in 0..(if now_on { 1 } else { 2 }) {
            assert_eq!(owner.data().await, told);
        }
        owner.quiet(&server).await;
        if now_on {
            let reply = server
                .send(Method::PUT, "/api/sharing", json!({"on": false}))
                .await;
            assert_eq!(reply.status, 200, "{reply:?}");
            assert_eq!(owner.data().await, told);
        }
    }

    // Two opens at once are one change.
    let (first, second) = tokio::join!(
        server.send(Method::PUT, "/api/sharing", json!({"on": true})),
        server.send(Method::PUT, "/api/sharing", json!({"on": true})),
    );
    assert_eq!((first.status, second.status), (200, 200));
    assert_eq!(owner.data().await, told);
    owner.quiet(&server).await;
    server.stop().await;
}
