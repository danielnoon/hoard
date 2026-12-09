use std::sync::Arc;

use hoard_api::{API_VERSION, ErrorCode, ItemId, ServerInfo};

use super::*;
use crate::http::testing::{MemoryHttpClient, Route, ScriptedServer};
use crate::secrets::MemorySecretStore;

const JSON: &[(&str, &str)] = &[("content-type", "application/json")];

fn json_route(path: &str, status: u16, body: &str) -> Route {
    let length = body.len().to_string();
    Route::new(path)
        .head(status, &[JSON[0], ("content-length", &length)])
        .chunk(body)
        .finish()
}

async fn client_for(routes: Vec<Route>) -> (ScriptedServer, ApiClient) {
    let server = ScriptedServer::start(routes).await.unwrap();
    let client = ApiClient::with_token(
        Arc::new(MemoryHttpClient::new()),
        server.url("/"),
        DeviceToken::new("sekrit-token".into()),
    );
    (server, client)
}

fn info_body(api_version: u32) -> String {
    serde_json::to_string(&ServerInfo {
        api_version,
        server_version: "9.9.9".into(),
        library_name: "lounge".into(),
    })
    .unwrap()
}

#[tokio::test]
async fn a_success_decodes_and_the_request_carries_the_token() {
    let (server, client) = client_for(vec![json_route(
        "/api/server-info",
        200,
        &info_body(API_VERSION),
    )])
    .await;
    let info = client.server_info().await.unwrap();
    assert_eq!(info.library_name, "lounge");
    let request = &server.requests()[0];
    assert_eq!(request.method, "GET");
    assert_eq!(
        request.header_values("authorization").collect::<Vec<_>>(),
        ["Bearer sekrit-token"]
    );
    assert!(request.header_values("content-type").next().is_none());
}

#[tokio::test]
async fn a_body_goes_out_as_json_and_the_base_has_no_trailing_slash() {
    let (server, client) = client_for(vec![json_route(
        "/api/sharing",
        200,
        r#"{"on":true,"addresses":[]}"#,
    )])
    .await;
    assert!(!client.base().ends_with('/'));
    client.change_sharing(true).await.unwrap();
    let request = &server.requests()[0];
    assert_eq!(request.method, "PUT");
    assert_eq!(
        request.header_values("content-type").collect::<Vec<_>>(),
        ["application/json"]
    );
    assert_eq!(request.body, br#"{"on":true}"#);
}

#[tokio::test]
async fn a_failure_with_an_api_error_body_is_refused_with_its_code() {
    let (_server, client) = client_for(vec![json_route(
        "/api/me",
        403,
        r#"{"code":"forbidden","message":"not yours"}"#,
    )])
    .await;
    assert_eq!(
        client.me().await.unwrap_err(),
        ClientError::Refused {
            status: 403,
            code: ErrorCode::Forbidden,
            message: "not yours".into(),
            mistakes: Vec::new(),
        }
    );
}

#[tokio::test]
async fn an_invalid_query_is_refused_with_its_mistakes() {
    let (_server, client) = client_for(vec![json_route(
        "/api/me",
        400,
        r#"{"code":"invalid_query","message":"bad","mistakes":[{"start":0,"end":3,"reason":"unknown_key","unfinished":false}]}"#,
    )])
    .await;
    match client.me().await.unwrap_err() {
        ClientError::Refused { code, mistakes, .. } => {
            assert_eq!(code, ErrorCode::InvalidQuery);
            assert_eq!(mistakes.len(), 1);
            assert_eq!(mistakes[0].reason, hoard_api::MistakeReason::UnknownKey);
        }
        other => panic!("{other:?}"),
    }
    let shown = client.me().await.unwrap_err().to_string();
    assert!(shown.contains("UnknownKey at 0..3"), "{shown}");
}

#[tokio::test]
async fn a_failure_with_another_body_is_refused_as_unknown_with_its_status() {
    let (_server, client) = client_for(vec![
        Route::new("/api/me").sized(502, 3).chunk("bad").finish(),
    ])
    .await;
    assert_eq!(
        client.me().await.unwrap_err(),
        ClientError::Refused {
            status: 502,
            code: ErrorCode::Unknown,
            message: String::new(),
            mistakes: Vec::new(),
        }
    );
}

#[tokio::test]
async fn a_success_that_does_not_decode_is_a_protocol_error() {
    let (_server, client) = client_for(vec![json_route("/api/me", 200, r#"{"nope":1}"#)]).await;
    assert!(matches!(
        client.me().await.unwrap_err(),
        ClientError::Protocol { .. }
    ));
}

#[tokio::test]
async fn a_success_with_no_body_is_fine_for_a_call_that_returns_nothing() {
    let item = ItemId::new_v7(1, [0; 10]);
    let (server, client) = client_for(vec![
        Route::new(format!("/api/items/{item}"))
            .sized(204, 0)
            .finish(),
    ])
    .await;
    client
        .change_item(item, hoard_api::ItemStateChange::default())
        .await
        .unwrap();
    assert_eq!(server.requests()[0].method, "PATCH");
}

#[tokio::test]
async fn a_grid_query_is_urlencoded_and_leaves_out_what_is_unset() {
    let (server, client) = client_for(vec![json_route(
        "/api/places/inbox/items",
        200,
        r#"{"total":0,"offset":5,"order":"added_newest","orders":[],"until":null,"items":[]}"#,
    )])
    .await;
    client
        .grid(
            GridPlace::Inbox,
            hoard_api::GridQuery {
                offset: 5,
                limit: 20,
                order: Some(hoard_api::Order::AddedOldest),
                until: None,
            },
        )
        .await
        .unwrap();
    assert_eq!(
        server.requests()[0].target,
        "/api/places/inbox/items?offset=5&limit=20&order=added_oldest"
    );
}

#[tokio::test]
async fn a_failed_exchange_is_an_http_error() {
    let client = ApiClient::local(Arc::new(MemoryHttpClient::new()));
    // `http://localhost` with no scripted server on port 80.
    assert!(matches!(
        client.me().await.unwrap_err(),
        ClientError::Http(HttpError::Connect { .. })
    ));
}

#[tokio::test]
async fn the_version_is_checked_both_ways() {
    for (reported, expected) in [
        (
            API_VERSION + 1,
            Err(ClientError::ServerTooNew {
                server_api: API_VERSION + 1,
            }),
        ),
        (
            API_VERSION - 1,
            Err(ClientError::ServerTooOld {
                server_api: API_VERSION - 1,
            }),
        ),
    ] {
        let (_server, client) = client_for(vec![json_route(
            "/api/server-info",
            200,
            &info_body(reported),
        )])
        .await;
        assert_eq!(client.check_version().await, expected);
    }
    let (_server, client) = client_for(vec![json_route(
        "/api/server-info",
        200,
        &info_body(API_VERSION),
    )])
    .await;
    assert_eq!(
        client.check_version().await.unwrap().api_version,
        API_VERSION
    );
}

#[test]
fn paired_reads_the_token_the_pairing_stored() {
    let store = MemorySecretStore::new();
    let http: Arc<dyn HttpClient> = Arc::new(MemoryHttpClient::new());
    assert_eq!(
        ApiClient::paired(http.clone(), "http://h:1".into(), &store).unwrap_err(),
        ClientError::NotPaired
    );
    store
        .set(pairing::token_key("http://h:1"), "tok".into())
        .unwrap();
    let client = ApiClient::paired(http, "http://h:1/".into(), &store).unwrap();
    assert_eq!(client.base(), "http://h:1");
    assert_eq!(client.token.unwrap().as_str(), "tok");
}

#[test]
fn no_debug_form_shows_a_token() {
    let token = DeviceToken::new("sekrit-token".into());
    assert!(!format!("{token:?}").contains("sekrit"));
    let client = ApiClient::with_token(
        Arc::new(MemoryHttpClient::new()),
        "http://h:1".into(),
        token,
    );
    let shown = format!("{client:?}");
    assert!(
        shown.contains("http://h:1") && !shown.contains("sekrit"),
        "{shown}"
    );
}
