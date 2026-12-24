//! The HTTP API, spoken over the local socket.

mod support;

use hyper::Method;
use serde_json::json;
use support::TestServer;

#[tokio::test]
async fn server_info_reports_the_api_version() {
    let server = TestServer::start().await;
    let reply = server.get("/api/server-info").await;
    assert_eq!(reply.status, 200);
    assert_eq!(reply.header("content-type"), Some("application/json"));
    let library_id = server
        .state()
        .database
        .read(hoard_server::library::identity)
        .await
        .unwrap()
        .id;
    assert_eq!(library_id.len(), 32);
    assert_eq!(
        reply.json(),
        json!({
            "api_version": hoard_api::API_VERSION,
            "server_version": env!("CARGO_PKG_VERSION"),
            "library_name": hoard_server::library::name(),
            "library_id": library_id,
        })
    );
    server.stop().await;
}

/// The error shape: status, content type, and a body with a code and a message.
fn assert_error(reply: &support::Reply, status: u16, code: &str) {
    assert_eq!(reply.status, status, "{reply:?}");
    assert_eq!(reply.header("content-type"), Some("application/json"));
    let body = reply.json();
    assert_eq!(body["code"], code, "{body}");
    assert!(body["message"].is_string(), "{body}");
    assert_eq!(body.as_object().unwrap().len(), 2, "{body}");
}

#[tokio::test]
async fn an_unknown_path_under_the_api_is_not_found() {
    let server = TestServer::start().await;
    assert_error(&server.get("/api/nothing-here").await, 404, "not_found");
}

#[tokio::test]
async fn a_path_outside_the_api_is_not_found() {
    let server = TestServer::start().await;
    assert_error(&server.get("/").await, 404, "not_found");
    assert_error(&server.get("/server-info").await, 404, "not_found");
}

#[tokio::test]
async fn a_wrong_method_is_not_allowed_and_says_which_are() {
    let server = TestServer::start().await;
    let reply = server.request(Method::DELETE, "/api/server-info").await;
    assert_error(&reply, 405, "method_not_allowed");
    let allow = reply
        .header("allow")
        .expect("a 405 names the allowed methods");
    assert!(allow.contains("GET"), "{allow}");
}
