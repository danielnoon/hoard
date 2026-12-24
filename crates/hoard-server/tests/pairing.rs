//! Pairing: invites, add-a-device codes, and what a new device does with them.

mod support;

use hoard_api::Role;
use hyper::Method;
use serde_json::{Value, json};
use support::{HANG, Reply, TestServer};

fn assert_error(reply: &Reply, status: u16, code: &str) {
    assert_eq!(reply.status, status, "{reply:?}");
    assert_eq!(reply.json()["code"], code, "{reply:?}");
}

async fn invite(server: &TestServer, name: &str, role: &str) -> Value {
    let reply = server
        .send(
            Method::POST,
            "/api/invites",
            json!({"name": name, "role": role}),
        )
        .await;
    assert_eq!(reply.status, 200, "{reply:?}");
    reply.json()
}

async fn read(server: &TestServer, code: &str) -> Reply {
    server
        .tcp(None)
        .send(Method::POST, "/api/codes/read", Some(json!({"code": code})))
        .await
}

async fn use_code(server: &TestServer, code: &str, device: &str) -> Reply {
    server
        .tcp(None)
        .send(
            Method::POST,
            "/api/codes/use",
            Some(json!({"code": code, "device_name": device})),
        )
        .await
}

fn percent_decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            out.push(u8::from_str_radix(&text[i + 1..i + 3], 16).unwrap());
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).unwrap()
}

#[tokio::test]
async fn an_invite_pairs_a_new_user_end_to_end() {
    let server = TestServer::sharing().await;
    let made = invite(&server, "Sam", "editor").await;
    let code = made["code"].as_str().unwrap();
    assert_eq!(code.len(), 32);
    assert!(
        code.bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    );
    let at = format!("http://127.0.0.1:{}", server.port());
    let link = made["link"].as_str().unwrap();
    let rest = link.strip_prefix("hoard://pair?to=").expect(link);
    let (encoded_at, link_code) = rest.split_once("&code=").expect(link);
    assert_eq!(percent_decode(encoded_at), at);
    assert!(
        !encoded_at.contains(':') && !encoded_at.contains('/'),
        "{link}"
    );
    assert_eq!(link_code, code);
    let lifetime = made["expires_at"].as_i64().unwrap() - hoard_server::accounts::now();
    assert!((86_390_000..=86_400_000).contains(&lifetime), "{lifetime}");

    // Reading gives the code's contents and leaves it usable.
    for _ in 0..2 {
        let reply = read(&server, code).await;
        assert_eq!(reply.status, 200, "{reply:?}");
        let contents = reply.json();
        assert_eq!(contents["kind"], "invite");
        assert_eq!(contents["library_name"], hoard_server::library::name());
        assert_eq!(contents["user_name"], "Sam");
        assert_eq!(contents["role"], "editor");
        assert_eq!(contents["expires_at"], made["expires_at"]);
    }

    let reply = use_code(&server, code, "Phone").await;
    assert_eq!(reply.status, 200, "{reply:?}");
    let paired = reply.json();
    assert_eq!(paired["user"]["name"], "Sam");
    assert_eq!(paired["user"]["role"], "editor");
    assert_eq!(paired["device"]["name"], "Phone");
    assert_eq!(paired["library_name"], hoard_server::library::name());
    let token = paired["token"].as_str().unwrap();
    let me = server.tcp(Some(token)).get("/api/me").await;
    assert_eq!(me.status, 200, "{me:?}");
    assert_eq!(me.json()["user"]["id"], paired["user"]["id"]);
    assert_eq!(me.json()["device"]["id"], paired["device"]["id"]);

    assert_error(&use_code(&server, code, "Tablet").await, 410, "code_used");
    assert_error(&read(&server, code).await, 410, "code_used");
    server.stop().await;
}

/// A link's keys and decoded values, in order.
fn link_parts(link: &str) -> Vec<(String, String)> {
    link.strip_prefix("hoard://pair?")
        .expect(link)
        .split('&')
        .map(|part| part.split_once('=').expect(link))
        .map(|(key, value)| (key.to_owned(), percent_decode(value)))
        .collect()
}

#[tokio::test]
async fn a_link_names_every_address_the_listener_reports_in_its_order() {
    let server = TestServer::sharing().await;
    let addresses = ["http://100.64.0.1:4673", "http://10.0.0.1:4673"].map(str::to_owned);
    server.state().sharing.fix_addresses(addresses.to_vec());
    let device = server
        .send(Method::POST, "/api/me/codes", json!(null))
        .await
        .json();
    for made in [invite(&server, "Sam", "editor").await, device] {
        let [first, second] = addresses.clone();
        assert_eq!(
            link_parts(made["link"].as_str().unwrap()),
            [
                ("to".to_owned(), first),
                ("to".to_owned(), second),
                ("code".to_owned(), made["code"].as_str().unwrap().to_owned()),
            ]
        );
    }
    server.stop().await;
}

#[tokio::test]
async fn making_an_invite_is_an_admins_and_needs_the_listener_open() {
    let server = TestServer::sharing().await;
    let sam = server.pair("Sam", Role::Editor).await;
    let ada = server.pair("Ada", Role::Admin).await;
    let body = Some(json!({"name": "Alex", "role": "viewer"}));
    assert_error(
        &server
            .tcp(None)
            .send(Method::POST, "/api/invites", body.clone())
            .await,
        401,
        "unauthenticated",
    );
    assert_error(
        &server
            .tcp(Some(&sam.token))
            .send(Method::POST, "/api/invites", body.clone())
            .await,
        403,
        "forbidden",
    );
    let reply = server
        .tcp(Some(&ada.token))
        .send(Method::POST, "/api/invites", body)
        .await;
    assert_eq!(reply.status, 200, "{reply:?}");

    // A name another user has, any case; an invalid name or role.
    for (body, status, code) in [
        (json!({"name": "sam", "role": "viewer"}), 409, "name_taken"),
        (
            json!({"name": "  ", "role": "viewer"}),
            400,
            "invalid_request",
        ),
        (
            json!({"name": "Zed", "role": "curator"}),
            400,
            "invalid_request",
        ),
        (json!({"name": "Zed"}), 400, "invalid_request"),
        (
            json!({"name": "Zed", "role": "viewer", "x": 1}),
            400,
            "invalid_request",
        ),
    ] {
        assert_error(
            &server
                .send(Method::POST, "/api/invites", body.clone())
                .await,
            status,
            code,
        );
    }

    server
        .send(Method::PUT, "/api/sharing", json!({"on": false}))
        .await;
    assert_error(
        &server
            .send(
                Method::POST,
                "/api/invites",
                json!({"name": "Zed", "role": "viewer"}),
            )
            .await,
        409,
        "not_sharing",
    );
    server.stop().await;
}

#[tokio::test]
async fn a_device_code_adds_a_device_to_the_asking_user() {
    let server = TestServer::sharing().await;
    let sam = server.pair("Sam", Role::Viewer).await;
    assert_error(
        &server
            .tcp(None)
            .send(Method::POST, "/api/me/codes", None)
            .await,
        401,
        "unauthenticated",
    );
    let reply = server
        .tcp(Some(&sam.token))
        .send(Method::POST, "/api/me/codes", None)
        .await;
    assert_eq!(reply.status, 200, "{reply:?}");
    let made = reply.json();
    let lifetime = made["expires_at"].as_i64().unwrap() - hoard_server::accounts::now();
    assert!((590_000..=600_000).contains(&lifetime), "{lifetime}");

    let contents = read(&server, made["code"].as_str().unwrap()).await.json();
    assert_eq!(contents["kind"], "device");
    assert_eq!(contents["user_name"], "Sam");
    assert_eq!(contents["role"], "viewer");

    let paired = use_code(&server, made["code"].as_str().unwrap(), "Tablet")
        .await
        .json();
    assert_eq!(paired["user"]["id"], sam.user.id);
    assert_eq!(paired["device"]["name"], "Tablet");
    let devices = server
        .tcp(Some(&sam.token))
        .get("/api/devices")
        .await
        .json();
    assert_eq!(devices.as_array().unwrap().len(), 2, "{devices}");

    // The owner asks over the socket.
    let reply = server
        .send(Method::POST, "/api/me/codes", json!(null))
        .await;
    assert_eq!(reply.status, 200, "{reply:?}");
    let owner_code = reply.json();
    let contents = read(&server, owner_code["code"].as_str().unwrap())
        .await
        .json();
    assert_eq!(contents["role"], "admin");

    server
        .send(Method::PUT, "/api/sharing", json!({"on": false}))
        .await;
    assert_error(
        &server
            .send(Method::POST, "/api/me/codes", json!(null))
            .await,
        409,
        "not_sharing",
    );
    server.stop().await;
}

#[tokio::test]
async fn bad_expired_unknown_and_used_codes_are_refused_by_read_and_use() {
    let server = TestServer::sharing().await;
    let used = invite(&server, "Sam", "viewer").await;
    use_code(&server, used["code"].as_str().unwrap(), "Phone").await;
    let expired = invite(&server, "Alex", "viewer").await;
    server
        .backdate_code(expired["id"].as_i64().unwrap(), 1)
        .await;
    for (code, status, name) in [
        (used["code"].as_str().unwrap(), 410, "code_used"),
        (expired["code"].as_str().unwrap(), 410, "code_expired"),
        (&"0".repeat(32), 404, "not_found"),
        ("", 400, "invalid_request"),
        (&"0".repeat(31), 400, "invalid_request"),
        (&"g".repeat(32), 400, "invalid_request"),
        (&"0".repeat(33), 400, "invalid_request"),
    ] {
        assert_error(&read(&server, code).await, status, name);
        assert_error(&use_code(&server, code, "Phone").await, status, name);
    }
    server.stop().await;
}

#[tokio::test]
async fn an_invalid_device_name_leaves_the_code_unused() {
    let server = TestServer::sharing().await;
    let made = invite(&server, "Sam", "viewer").await;
    let code = made["code"].as_str().unwrap();
    for name in ["", "  ", "a\nb"] {
        assert_error(&use_code(&server, code, name).await, 400, "invalid_request");
    }
    let state = server
        .get(&format!("/api/codes/{}", made["id"]))
        .await
        .json();
    assert_eq!(state["state"], "waiting");
    assert_eq!(use_code(&server, code, "Phone").await.status, 200);
    server.stop().await;
}

#[tokio::test]
async fn concurrent_uses_of_one_code_end_in_exactly_one_success() {
    let server = TestServer::sharing().await;
    let made = invite(&server, "Sam", "viewer").await;
    let code = made["code"].as_str().unwrap().to_owned();
    let port = server.port();
    let mut tasks = Vec::new();
    for i in 0..12 {
        let code = code.clone();
        tasks.push(tokio::spawn(async move {
            let tcp = support::Tcp {
                port,
                authorization: None,
            };
            tcp.send(
                Method::POST,
                "/api/codes/use",
                Some(json!({"code": code, "device_name": format!("Phone {i}")})),
            )
            .await
        }));
    }
    let mut ok = 0;
    for task in tasks {
        let reply = task.await.unwrap();
        match reply.status {
            200 => ok += 1,
            410 => assert_eq!(reply.json()["code"], "code_used", "{reply:?}"),
            other => panic!("{other}: {reply:?}"),
        }
    }
    assert_eq!(ok, 1);
    let users = server.get("/api/users").await.json();
    assert_eq!(users.as_array().unwrap().len(), 2, "{users}");
    server.stop().await;
}

#[tokio::test]
async fn an_invite_whose_name_was_taken_since_is_refused_and_stays_unused() {
    let server = TestServer::sharing().await;
    let made = invite(&server, "Sam", "viewer").await;
    let code = made["code"].as_str().unwrap();
    let taken = server.pair("SAM", Role::Viewer).await;
    assert_error(&use_code(&server, code, "Phone").await, 409, "name_taken");
    let users = server.get("/api/users").await.json();
    assert_eq!(users.as_array().unwrap().len(), 2, "{users}");
    let state = server
        .get(&format!("/api/codes/{}", made["id"]))
        .await
        .json();
    assert_eq!(state["state"], "waiting");
    // Once the name is free again, the code works.
    let reply = server
        .send(
            Method::DELETE,
            &format!("/api/users/{}", taken.user.id),
            json!(null),
        )
        .await;
    assert_eq!(reply.status, 204, "{reply:?}");
    assert_eq!(use_code(&server, code, "Phone").await.status, 200);
    server.stop().await;
}

#[tokio::test]
async fn the_maker_asks_for_a_codes_state() {
    let server = TestServer::sharing().await;
    let made = invite(&server, "Sam", "viewer").await;
    let path = format!("/api/codes/{}", made["id"]);
    let state = server.get(&path).await.json();
    assert_eq!(state["kind"], "invite");
    assert_eq!(state["state"], "waiting");
    assert_eq!(state["expires_at"], made["expires_at"]);
    assert_eq!(state["used_at"], Value::Null);

    use_code(&server, made["code"].as_str().unwrap(), "Sam's phone").await;
    let state = server.get(&path).await.json();
    assert_eq!(state["state"], "used");
    assert_eq!(state["used_by"], "Sam's phone");
    assert!(state["used_at"].as_i64().unwrap() > 0);

    let expired = invite(&server, "Alex", "viewer").await;
    server
        .backdate_code(expired["id"].as_i64().unwrap(), 1)
        .await;
    let state = server
        .get(&format!("/api/codes/{}", expired["id"]))
        .await
        .json();
    assert_eq!(state["state"], "expired");

    // Another user's code, and an unknown id, are not found; no token is 401.
    let ada = server.pair("Ada", Role::Admin).await;
    assert_error(
        &server.tcp(Some(&ada.token)).get(&path).await,
        404,
        "not_found",
    );
    assert_error(&server.get("/api/codes/999").await, 404, "not_found");
    assert_error(&server.tcp(None).get(&path).await, 401, "unauthenticated");
    server.stop().await;
}

#[tokio::test]
async fn a_used_code_shows_its_device_after_the_device_is_revoked() {
    let server = TestServer::sharing().await;
    let sam = server.pair("Sam", Role::Viewer).await;
    let made = server
        .tcp(Some(&sam.token))
        .send(Method::POST, "/api/me/codes", None)
        .await
        .json();
    let paired = use_code(&server, made["code"].as_str().unwrap(), "Tablet")
        .await
        .json();
    let reply = server
        .tcp(Some(&sam.token))
        .send(
            Method::DELETE,
            &format!("/api/devices/{}", paired["device"]["id"]),
            None,
        )
        .await;
    assert_eq!(reply.status, 204, "{reply:?}");
    let state = server
        .tcp(Some(&sam.token))
        .get(&format!("/api/codes/{}", made["id"]))
        .await
        .json();
    assert_eq!(state["used_by"], "Tablet");
    server.stop().await;
}

#[tokio::test]
async fn withdrawing_a_code_makes_it_unknown() {
    let server = TestServer::sharing().await;
    let made = invite(&server, "Sam", "viewer").await;
    let code = made["code"].as_str().unwrap();
    let path = format!("/api/codes/{}", made["id"]);
    let ada = server.pair("Ada", Role::Admin).await;
    assert_error(
        &server
            .tcp(Some(&ada.token))
            .send(Method::DELETE, &path, None)
            .await,
        404,
        "not_found",
    );
    assert_eq!(read(&server, code).await.status, 200, "still there");
    let reply = server.request(Method::DELETE, &path).await;
    assert_eq!(reply.status, 204, "{reply:?}");
    assert_error(&read(&server, code).await, 404, "not_found");
    assert_error(&use_code(&server, code, "Phone").await, 404, "not_found");
    assert_error(&server.get(&path).await, 404, "not_found");
    server.stop().await;
}

#[tokio::test]
async fn no_route_takes_a_code_in_its_path() {
    let server = TestServer::sharing().await;
    let made = invite(&server, "Sam", "viewer").await;
    let code = made["code"].as_str().unwrap();
    for path in [
        format!("/api/codes/{code}"),
        format!("/api/codes/{code}/use"),
        format!("/api/pair/{code}"),
    ] {
        for method in [Method::GET, Method::POST, Method::DELETE] {
            let reply = server.tcp(None).send(method.clone(), &path, None).await;
            assert!(
                [400, 401, 404, 405].contains(&reply.status),
                "{method} {path}: {reply:?}"
            );
        }
    }
    assert_eq!(read(&server, code).await.status, 200, "still unused");
    server.stop().await;
}

#[tokio::test]
async fn opening_the_library_prunes_old_pairing_codes_and_keeps_recent_ones() {
    use hoard_server::accounts::codes::{self, PRUNE_AFTER_MS};

    let scratch = support::Scratch::new();
    let options = hoard_server::ServeOptions {
        library: scratch.path().join("library"),
        socket: None,
        local_only: true,
        port: 0,
        fixed_addresses: None,
    };
    let server = hoard_server::Server::open(&options).await.unwrap();
    let state = server.state();
    let now = hoard_server::accounts::now();

    let (old_expired, old_used, recent_expired, recent_used) = state
        .database
        .write(move |tx| {
            let owner = hoard_server::accounts::users::owner(tx)?.id;
            let (old_expired, _) = codes::make_for_device(tx, owner, now)?;
            tx.execute(
                "UPDATE pairing_codes SET expires_at = ?1 WHERE id = ?2",
                rusqlite::params![now - PRUNE_AFTER_MS - 60_000, old_expired.id],
            )?;
            let (old_used, old_used_code) = codes::make_for_device(tx, owner, now)?;
            codes::use_code(tx, &old_used_code, "Old Phone", now)?;
            tx.execute(
                "UPDATE pairing_codes SET expires_at = ?1 WHERE id = ?2",
                rusqlite::params![now - PRUNE_AFTER_MS - 60_000, old_used.id],
            )?;
            let (recent_expired, _) = codes::make_for_device(tx, owner, now)?;
            tx.execute(
                "UPDATE pairing_codes SET expires_at = ?1 WHERE id = ?2",
                rusqlite::params![now - 60_000, recent_expired.id],
            )?;
            let (recent_used, recent_used_code) = codes::make_for_device(tx, owner, now)?;
            codes::use_code(tx, &recent_used_code, "Recent Phone", now)?;
            tx.execute(
                "UPDATE pairing_codes SET expires_at = ?1 WHERE id = ?2",
                rusqlite::params![now - 60_000, recent_used.id],
            )?;
            Ok::<_, hoard_server::accounts::Error>((
                old_expired.id,
                old_used.id,
                recent_expired.id,
                recent_used.id,
            ))
        })
        .await
        .unwrap();
    drop(state);
    server.run(async {}).await.unwrap();

    // Reopening prunes the codes past 24 hours since expiry and keeps the recent ones.
    let server = hoard_server::Server::open(&options).await.unwrap();
    let remaining: Vec<i64> = server
        .state()
        .database
        .read(|connection| {
            let mut statement = connection.prepare("SELECT id FROM pairing_codes ORDER BY id")?;
            statement
                .query_map([], |row| row.get(0))?
                .collect::<rusqlite::Result<Vec<_>>>()
        })
        .await
        .unwrap();
    assert!(!remaining.contains(&old_expired), "{remaining:?}");
    assert!(!remaining.contains(&old_used), "{remaining:?}");
    assert!(remaining.contains(&recent_expired), "{remaining:?}");
    assert!(remaining.contains(&recent_used), "{remaining:?}");
    server.run(async {}).await.unwrap();
}

#[tokio::test(start_paused = true)]
async fn the_hourly_sweep_prunes_old_pairing_codes() {
    use hoard_server::accounts::codes::PRUNE_AFTER_MS;

    // Run setup with real time so the initial reconcile does not auto-advance the sweep timer.
    tokio::time::resume();
    let server = TestServer::sharing().await;
    let old = invite(&server, "Old", "viewer").await;
    let old_id = old["id"].as_i64().unwrap();
    let recent = invite(&server, "Recent", "viewer").await;
    let recent_id = recent["id"].as_i64().unwrap();

    let now = hoard_server::accounts::now();
    server
        .backdate_code(old_id, now - PRUNE_AFTER_MS - 60_000)
        .await;
    server.backdate_code(recent_id, now - 60_000).await;
    assert_eq!(
        server.get(&format!("/api/codes/{old_id}")).await.status,
        200
    );

    tokio::time::pause();
    tokio::time::advance(hoard_server::SWEEP_EVERY).await;
    tokio::task::yield_now().await;
    tokio::time::resume();

    let deadline = std::time::Instant::now() + HANG;
    loop {
        if server.get(&format!("/api/codes/{old_id}")).await.status == 404 {
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "the hourly sweep did not prune the old pairing code"
        );
        #[allow(
            clippy::disallowed_methods,
            reason = "a poll: nothing announces the hourly sweep; the deadline above bounds it"
        )]
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    assert_eq!(
        server.get(&format!("/api/codes/{recent_id}")).await.status,
        200
    );
    server.stop().await;
}
