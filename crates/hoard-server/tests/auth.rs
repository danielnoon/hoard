//! Who is asking and what they may do: the local socket as the owner, devices by their
//! tokens, capabilities, and managing users and devices (docs/design/auth.md).

mod support;

use hoard_api::Role;
use hyper::Method;
use serde_json::{Value, json};
use support::{HANG, Reply, TestServer};

fn assert_error(reply: &Reply, status: u16, code: &str) {
    assert_eq!(reply.status, status, "{reply:?}");
    assert_eq!(reply.json()["code"], code, "{reply:?}");
}

fn assert_unauthenticated(reply: &Reply) {
    assert_error(reply, 401, "unauthenticated");
    assert_eq!(
        reply.header("www-authenticate"),
        Some("Bearer"),
        "{reply:?}"
    );
}

const EVERY_CAPABILITY: [&str; 12] = [
    "view",
    "edit_items",
    "create_tags_and_collections",
    "arrange_collections",
    "triage",
    "reshape",
    "manage_tags",
    "define_fields",
    "empty_trash",
    "export_import",
    "administer",
    "own_account",
];

// The local socket.

#[tokio::test]
async fn the_local_socket_is_the_owner_on_the_local_device() {
    let server = TestServer::start().await;
    let reply = server.get("/api/me").await;
    assert_eq!(reply.status, 200, "{reply:?}");
    let me = reply.json();
    assert_eq!(me["user"]["name"], "Owner");
    assert_eq!(me["user"]["role"], "admin");
    assert_eq!(me["user"]["owner"], true);
    assert_eq!(me["device"]["local"], true);
    assert_eq!(me["device"]["user_id"], me["user"]["id"]);
    assert_eq!(me["capabilities"], json!(EVERY_CAPABILITY));
    assert_eq!(me["sees_sensitive"], false);
    server.stop().await;
}

#[tokio::test]
async fn the_local_socket_needs_no_token_and_ignores_one() {
    let server = TestServer::start().await;
    // The socket's trust is the operating system's; a header changes nothing.
    let reply = server.get("/api/users").await;
    assert_eq!(reply.status, 200, "{reply:?}");
    let mut local = server.network(Some("not-a-token"));
    local.peer = Some(hoard_server::auth::Peer::Local);
    assert_eq!(local.get("/api/me").await.json()["user"]["owner"], true);
}

// Tokens.

#[tokio::test]
async fn a_paired_device_is_its_user() {
    let server = TestServer::start().await;
    let sam = server.pair("Sam", Role::Editor).await;
    let reply = server.device(&sam).get("/api/me").await;
    assert_eq!(reply.status, 200, "{reply:?}");
    let me = reply.json();
    assert_eq!(me["user"]["id"], sam.user.id);
    assert_eq!(me["user"]["role"], "editor");
    assert_eq!(me["device"]["id"], sam.device.id);
    assert_eq!(me["device"]["local"], false);
    assert_eq!(
        me["capabilities"],
        json!([
            "view",
            "edit_items",
            "create_tags_and_collections",
            "arrange_collections",
            "triage",
            "reshape",
            "own_account"
        ])
    );
}

#[tokio::test]
async fn a_network_request_without_a_token_is_refused() {
    let server = TestServer::start().await;
    assert_unauthenticated(&server.network(None).get("/api/me").await);
}

#[tokio::test]
async fn a_request_no_listener_vouched_for_needs_a_token_too() {
    let server = TestServer::start().await;
    let mut unknown = server.network(None);
    unknown.peer = None;
    assert_unauthenticated(&unknown.get("/api/me").await);
}

#[tokio::test]
async fn a_malformed_credential_is_refused() {
    let server = TestServer::start().await;
    let sam = server.pair("Sam", Role::Admin).await;
    for authorization in [
        "Bearer".to_owned(),
        "Bearer ".to_owned(),
        "Bearer not-a-token".to_owned(),
        format!("Basic {}", sam.token),
        format!("Bearer {}", &sam.token[..63]),
        sam.token.clone(),
    ] {
        let mut client = server.network(None);
        client.authorization = Some(authorization.clone());
        assert_unauthenticated(&client.get("/api/me").await);
    }
}

#[tokio::test]
async fn a_token_no_device_holds_is_refused() {
    let server = TestServer::start().await;
    let token = hoard_server::auth::Token::generate().unwrap().to_string();
    assert_unauthenticated(&server.network(Some(&token)).get("/api/me").await);
}

#[tokio::test]
async fn a_revoked_devices_token_is_refused() {
    let server = TestServer::start().await;
    let sam = server.pair("Sam", Role::Viewer).await;
    let reply = server
        .device(&sam)
        .send(
            Method::DELETE,
            &format!("/api/devices/{}", sam.device.id),
            None,
        )
        .await;
    assert_eq!(reply.status, 204, "{reply:?}");
    assert_unauthenticated(&server.device(&sam).get("/api/me").await);
}

#[tokio::test]
async fn a_removed_users_tokens_are_refused() {
    let server = TestServer::start().await;
    let sam = server.pair("Sam", Role::Viewer).await;
    let reply = server
        .request(Method::DELETE, &format!("/api/users/{}", sam.user.id))
        .await;
    assert_eq!(reply.status, 204, "{reply:?}");
    assert_unauthenticated(&server.device(&sam).get("/api/me").await);
}

#[tokio::test]
async fn server_info_is_public() {
    let server = TestServer::start().await;
    assert_eq!(
        server.network(None).get("/api/server-info").await.status,
        200
    );
    let mut unknown = server.network(Some("nonsense"));
    unknown.peer = None;
    assert_eq!(unknown.get("/api/server-info").await.status, 200);
}

#[tokio::test]
async fn an_unknown_path_is_not_found_before_any_credential_is_asked_for() {
    let server = TestServer::start().await;
    assert_error(
        &server.network(None).get("/api/nothing").await,
        404,
        "not_found",
    );
}

// Capabilities.

#[tokio::test]
async fn an_operation_needs_its_capability() {
    let server = TestServer::start().await;
    let viewer = server.pair("Vic", Role::Viewer).await;
    let editor = server.pair("Eddie", Role::Editor).await;
    let admin = server.pair("Ada", Role::Admin).await;
    assert_error(
        &server.device(&viewer).get("/api/users").await,
        403,
        "forbidden",
    );
    let remove = format!("/api/users/{}", viewer.user.id);
    assert_error(
        &server
            .device(&editor)
            .send(Method::DELETE, &remove, None)
            .await,
        403,
        "forbidden",
    );
    assert_eq!(server.device(&viewer).get("/api/users").await.status, 403);
    assert_eq!(server.device(&admin).get("/api/users").await.status, 200);
    assert_eq!(
        server
            .device(&admin)
            .send(Method::DELETE, &remove, None)
            .await
            .status,
        204
    );
}

#[tokio::test]
async fn head_needs_what_get_does() {
    let server = TestServer::start().await;
    let vic = server.pair("Vic", Role::Viewer).await;
    let ada = server.pair("Ada", Role::Admin).await;
    // A response to HEAD has no body; the status and header say it.
    let reply = server
        .network(None)
        .send(Method::HEAD, "/api/users", None)
        .await;
    assert_eq!(reply.status, 401);
    assert_eq!(reply.header("www-authenticate"), Some("Bearer"));
    assert_eq!(
        server
            .device(&vic)
            .send(Method::HEAD, "/api/users", None)
            .await
            .status,
        403
    );
    assert_eq!(
        server
            .device(&ada)
            .send(Method::HEAD, "/api/users", None)
            .await
            .status,
        200
    );
}

#[tokio::test]
async fn a_method_a_path_does_not_take_is_not_allowed_whoever_asks() {
    let server = TestServer::start().await;
    let reply = server
        .network(None)
        .send(Method::PUT, "/api/users", None)
        .await;
    assert_error(&reply, 405, "method_not_allowed");
}

#[tokio::test]
async fn a_role_change_applies_to_the_next_request() {
    let server = TestServer::start().await;
    let sam = server.pair("Sam", Role::Viewer).await;
    assert_eq!(server.device(&sam).get("/api/users").await.status, 403);
    let reply = server
        .send(
            Method::PATCH,
            &format!("/api/users/{}", sam.user.id),
            json!({"role": "admin"}),
        )
        .await;
    assert_eq!(reply.status, 200, "{reply:?}");
    assert_eq!(server.device(&sam).get("/api/users").await.status, 200);
}

#[tokio::test]
async fn the_document_shows_each_operations_requirement() {
    let document = serde_json::to_value(hoard_server::api::openapi()).unwrap();
    let security = |path: &str, method: &str| document["paths"][path][method]["security"].clone();
    assert_eq!(security("/api/server-info", "get"), json!([{}]));
    assert_eq!(
        security("/api/me", "get"),
        json!([{"device": ["own_account"]}])
    );
    assert_eq!(
        security("/api/users", "get"),
        json!([{"device": ["administer"]}])
    );
    assert_eq!(
        document["components"]["securitySchemes"]["device"]["scheme"],
        "bearer"
    );
}

// Last seen.

#[tokio::test]
async fn a_request_marks_its_device_seen() {
    let server = TestServer::start().await;
    let sam = server.pair("Sam", Role::Viewer).await;
    assert_eq!(sam.device.last_seen_at, None);
    let last_seen = || async {
        server.device(&sam).get("/api/me").await.json()["device"]["last_seen_at"]
            .as_i64()
            .expect("seen")
    };
    let before = now();
    let seen = last_seen().await;
    assert!((before..=now()).contains(&seen), "{before} {seen}");
    server.seen_at(sam.device.id, seen).await;
    // Within the minute, a second request does not write it again.
    assert_eq!(last_seen().await, seen);
    // A minute later, it does.
    let a_minute_ago = now() - hoard_server::accounts::devices::SEEN_EVERY_MS;
    server.backdate_seen(sam.device.id, a_minute_ago).await;
    let refreshed = last_seen().await;
    assert!(refreshed > a_minute_ago, "{a_minute_ago} {refreshed}");
    server.seen_at(sam.device.id, refreshed).await;
    let local = server.get("/api/me").await.json();
    assert!(local["device"]["last_seen_at"].is_i64(), "{local}");
}

#[tokio::test]
async fn a_forbidden_request_still_marks_its_device_seen() {
    let server = TestServer::start().await;
    let vic = server.pair("Vic", Role::Viewer).await;
    assert_eq!(server.device(&vic).get("/api/users").await.status, 403);
    let deadline = std::time::Instant::now() + HANG;
    while std::time::Instant::now() < deadline {
        if server.last_seen(vic.device.id).await.is_some() {
            return;
        }
        #[allow(
            clippy::disallowed_methods,
            reason = "a poll: nothing announces the device's last-seen write; HANG bounds it"
        )]
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    panic!("the device was never marked seen");
}

fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis() as i64
}

// Managing users.

#[tokio::test]
async fn an_admin_lists_users_with_the_owner_first() {
    let server = TestServer::start().await;
    let sam = server.pair("Sam", Role::Editor).await;
    let users = server.get("/api/users").await.json();
    let users = users.as_array().unwrap();
    assert_eq!(users.len(), 2);
    assert_eq!(users[0]["owner"], true);
    assert_eq!(users[1]["id"], sam.user.id);
    assert_eq!(users[1]["name"], "Sam");
    assert_eq!(users[1]["role"], "editor");
    assert_eq!(users[1]["sensitive_granted"], false);
    assert!(users[1]["created_at"].is_i64());
}

#[tokio::test]
async fn an_admin_renames_regrades_and_grants() {
    let server = TestServer::start().await;
    let sam = server.pair("Sam", Role::Viewer).await;
    let path = format!("/api/users/{}", sam.user.id);
    let reply = server
        .send(
            Method::PATCH,
            &path,
            json!({"name": "Samantha", "role": "editor", "sensitive_granted": true}),
        )
        .await;
    assert_eq!(reply.status, 200, "{reply:?}");
    let user = reply.json();
    assert_eq!(user["name"], "Samantha");
    assert_eq!(user["role"], "editor");
    assert_eq!(user["sensitive_granted"], true);
}

#[tokio::test]
async fn a_taken_name_is_refused_ignoring_case() {
    let server = TestServer::start().await;
    let sam = server.pair("Sam", Role::Viewer).await;
    server.pair("Alex", Role::Viewer).await;
    let reply = server
        .send(
            Method::PATCH,
            &format!("/api/users/{}", sam.user.id),
            json!({"name": "ALEX"}),
        )
        .await;
    assert_error(&reply, 409, "name_taken");
}

#[tokio::test]
async fn a_refused_change_changes_nothing() {
    let server = TestServer::start().await;
    let sam = server.pair("Sam", Role::Viewer).await;
    server.pair("Alex", Role::Viewer).await;
    let reply = server
        .send(
            Method::PATCH,
            &format!("/api/users/{}", sam.user.id),
            json!({"role": "admin", "name": "alex"}),
        )
        .await;
    assert_error(&reply, 409, "name_taken");
    assert_eq!(
        server.device(&sam).get("/api/me").await.json()["user"]["role"],
        "viewer"
    );
}

#[tokio::test]
async fn the_owner_cannot_be_removed_or_demoted() {
    let server = TestServer::start().await;
    let owner = server.get("/api/me").await.json()["user"]["id"].clone();
    let path = format!("/api/users/{owner}");
    assert_error(
        &server.request(Method::DELETE, &path).await,
        409,
        "permanent",
    );
    assert_error(
        &server
            .send(Method::PATCH, &path, json!({"role": "viewer"}))
            .await,
        409,
        "permanent",
    );
    let renamed = server
        .send(Method::PATCH, &path, json!({"name": "Dana"}))
        .await;
    assert_eq!(renamed.json()["name"], "Dana");
}

#[tokio::test]
async fn an_unknown_user_is_not_found() {
    let server = TestServer::start().await;
    assert_error(
        &server
            .send(Method::PATCH, "/api/users/999", json!({}))
            .await,
        404,
        "not_found",
    );
    assert_error(
        &server.request(Method::DELETE, "/api/users/999").await,
        404,
        "not_found",
    );
    assert_error(
        &server.get("/api/users/999/devices").await,
        404,
        "not_found",
    );
}

// Devices.

#[tokio::test]
async fn a_user_lists_their_own_devices_only() {
    let server = TestServer::start().await;
    let sam = server.pair("Sam", Role::Viewer).await;
    let tablet = server.pair_another(&sam.user, "Tablet").await;
    server.pair("Alex", Role::Viewer).await;
    let devices = server.device(&sam).get("/api/devices").await.json();
    let ids: Vec<Value> = devices
        .as_array()
        .unwrap()
        .iter()
        .map(|d| d["id"].clone())
        .collect();
    assert_eq!(ids, vec![json!(sam.device.id), json!(tablet.device.id)]);
    let owners = server.get("/api/devices").await.json();
    assert_eq!(owners.as_array().unwrap().len(), 1);
    assert_eq!(owners[0]["local"], true);
}

#[tokio::test]
async fn a_user_revokes_another_of_their_devices_but_not_someone_elses() {
    let server = TestServer::start().await;
    let sam = server.pair("Sam", Role::Admin).await;
    let tablet = server.pair_another(&sam.user, "Tablet").await;
    let alex = server.pair("Alex", Role::Viewer).await;
    let theirs = format!("/api/devices/{}", alex.device.id);
    assert_error(
        &server
            .device(&sam)
            .send(Method::DELETE, &theirs, None)
            .await,
        404,
        "not_found",
    );
    assert_eq!(server.device(&alex).get("/api/me").await.status, 200);
    let mine = format!("/api/devices/{}", tablet.device.id);
    assert_eq!(
        server
            .device(&sam)
            .send(Method::DELETE, &mine, None)
            .await
            .status,
        204
    );
    assert_unauthenticated(&server.device(&tablet).get("/api/me").await);
    assert_eq!(server.device(&sam).get("/api/me").await.status, 200);
}

#[tokio::test]
async fn the_local_device_cannot_be_revoked() {
    let server = TestServer::start().await;
    let me = server.get("/api/me").await.json();
    let local = me["device"]["id"].clone();
    let owner = me["user"]["id"].clone();
    assert_error(
        &server
            .request(Method::DELETE, &format!("/api/devices/{local}"))
            .await,
        409,
        "permanent",
    );
    assert_error(
        &server
            .request(
                Method::DELETE,
                &format!("/api/users/{owner}/devices/{local}"),
            )
            .await,
        409,
        "permanent",
    );
}

#[tokio::test]
async fn an_admin_lists_and_revokes_any_users_devices() {
    let server = TestServer::start().await;
    let sam = server.pair("Sam", Role::Viewer).await;
    let devices = server
        .get(&format!("/api/users/{}/devices", sam.user.id))
        .await
        .json();
    assert_eq!(devices[0]["id"], sam.device.id);
    let path = format!("/api/users/{}/devices/{}", sam.user.id, sam.device.id);
    assert_eq!(server.request(Method::DELETE, &path).await.status, 204);
    assert_unauthenticated(&server.device(&sam).get("/api/me").await);
    // The device has to be that user's.
    let alex = server.pair("Alex", Role::Viewer).await;
    let wrong = format!("/api/users/{}/devices/{}", sam.user.id, alex.device.id);
    assert_error(
        &server.request(Method::DELETE, &wrong).await,
        404,
        "not_found",
    );
}

// Sensitive items.

#[tokio::test]
async fn the_owner_is_granted_sensitive_items_and_sees_them_once_the_device_opts_in() {
    let server = TestServer::start().await;
    let me = server.get("/api/me").await.json();
    assert_eq!(me["user"]["sensitive_granted"], true);
    assert_eq!(me["sees_sensitive"], false);
    let reply = server
        .send(
            Method::PATCH,
            "/api/me/device",
            json!({"shows_sensitive": true}),
        )
        .await;
    assert_eq!(reply.status, 200, "{reply:?}");
    assert_eq!(server.get("/api/me").await.json()["sees_sensitive"], true);
}

#[tokio::test]
async fn sensitive_items_need_the_grant_and_the_opt_in() {
    let server = TestServer::start().await;
    let sam = server.pair("Sam", Role::Viewer).await;
    let sees =
        || async { server.device(&sam).get("/api/me").await.json()["sees_sensitive"].clone() };
    assert_eq!(sees().await, false);
    let reply = server
        .device(&sam)
        .send(
            Method::PATCH,
            "/api/me/device",
            Some(json!({"shows_sensitive": true})),
        )
        .await;
    assert_eq!(reply.status, 200, "{reply:?}");
    assert_eq!(reply.json()["shows_sensitive"], true);
    assert_eq!(sees().await, false, "opted in, not granted");
    let grant = |granted: bool| {
        let path = format!("/api/users/{}", sam.user.id);
        let server = &server;
        async move {
            server
                .send(Method::PATCH, &path, json!({"sensitive_granted": granted}))
                .await
        }
    };
    assert_eq!(grant(true).await.status, 200);
    assert_eq!(sees().await, true);
    // The opt-in is per device.
    let tablet = server.pair_another(&sam.user, "Tablet").await;
    assert_eq!(
        server.device(&tablet).get("/api/me").await.json()["sees_sensitive"],
        false
    );
    assert_eq!(grant(false).await.status, 200);
    assert_eq!(sees().await, false);
}

#[tokio::test]
async fn a_user_renames_this_device() {
    let server = TestServer::start().await;
    let reply = server
        .send(Method::PATCH, "/api/me/device", json!({"name": "  Desk  "}))
        .await;
    assert_eq!(reply.status, 200, "{reply:?}");
    assert_eq!(reply.json()["name"], "Desk");
    assert_eq!(reply.json()["local"], true);
}

#[tokio::test]
async fn a_viewer_may_manage_their_own_account() {
    let server = TestServer::start().await;
    let vic = server.pair("Vic", Role::Viewer).await;
    let client = server.device(&vic);
    assert_eq!(client.get("/api/me").await.status, 200);
    assert_eq!(client.get("/api/devices").await.status, 200);
    let renamed = client
        .send(
            Method::PATCH,
            "/api/me/device",
            Some(json!({"name": "Old phone"})),
        )
        .await;
    assert_eq!(renamed.status, 200, "{renamed:?}");
}

// Requests that do not read.

#[tokio::test]
async fn a_body_or_path_that_does_not_read_is_an_invalid_request() {
    let server = TestServer::start().await;
    let sam = server.pair("Sam", Role::Viewer).await;
    let path = format!("/api/users/{}", sam.user.id);
    for body in [
        json!({"role": "emperor"}),
        json!({"rol": "editor"}),
        json!({"name": 7}),
        json!({"name": "  "}),
        json!({"name": "x".repeat(65)}),
        json!("editor"),
    ] {
        assert_error(
            &server.send(Method::PATCH, &path, body).await,
            400,
            "invalid_request",
        );
    }
    // A role this build does not know reads as unknown, and is refused.
    assert_error(
        &server
            .send(Method::PATCH, &path, json!({"role": "unknown"}))
            .await,
        400,
        "invalid_request",
    );
    assert_error(
        &server.request(Method::PATCH, &path).await,
        400,
        "invalid_request",
    );
    assert_error(
        &server.request(Method::DELETE, "/api/users/sam").await,
        400,
        "invalid_request",
    );
}

#[tokio::test]
async fn credentials_are_checked_before_the_body() {
    let server = TestServer::start().await;
    let reply = server
        .network(None)
        .send(Method::PATCH, "/api/users/1", Some(json!("nonsense")))
        .await;
    assert_unauthenticated(&reply);
}
