use std::sync::Arc;

use hoard_api::{API_VERSION, ErrorCode, ItemId, ServerInfo, TagId};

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
        library_id: "ab".repeat(16),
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
async fn asking_for_a_proof_never_sends_the_token() {
    let (server, client) = client_for(vec![json_route(
        "/api/prove",
        200,
        r#"{"library_id":"ab","proof":"cd"}"#,
    )])
    .await;
    let answer = client
        .prove(hoard_api::ProveRequest {
            device: 7,
            challenge: "11".repeat(32),
        })
        .await
        .unwrap();
    assert_eq!(
        (answer.library_id.as_str(), answer.proof.as_str()),
        ("ab", "cd")
    );
    let request = &server.requests()[0];
    assert_eq!(request.method, "POST");
    assert!(request.header_values("authorization").next().is_none());
    assert!(!format!("{request:?}").contains("sekrit"), "{request:?}");
    assert_eq!(
        request.body,
        format!(r#"{{"device":7,"challenge":"{}"}}"#, "11".repeat(32)).as_bytes()
    );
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
            collection: None,
            tag: None,
        }
    );
}

#[tokio::test]
async fn a_tags_refusal_carries_who_has_the_name_and_what_uses_it() {
    let taken = r#"{"code":"name_taken","message":"m","taken_by":{"id":3,"name":"Cats","alias":null,"path":[]},"refused":"cats"}"#;
    let used =
        r#"{"code":"tags_in_use","message":"m","in_use":{"items":2,"more":true,"children":1}}"#;
    let (_server, client) = client_for(vec![
        json_route("/api/me", 409, taken),
        json_route("/api/server-info", 409, used),
    ])
    .await;
    let tag_of = |error| match error {
        ClientError::Refused { tag, .. } => tag.map(|tag| *tag),
        other => panic!("{other:?}"),
    };
    assert_eq!(
        tag_of(client.me().await.unwrap_err()),
        Some(TagRefusal::Taken {
            by: TakenBy {
                id: TagId(3),
                name: "Cats".into(),
                alias: None,
                path: vec![],
            },
            refused: "cats".into(),
        })
    );
    assert_eq!(
        tag_of(client.server_info().await.unwrap_err()),
        Some(TagRefusal::InUse(TagsInUse {
            items: 2,
            more: true,
            children: 1,
        }))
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
            collection: None,
            tag: None,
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
        r#"{"total":0,"offset":5,"sort":"added:asc","default_sort":"added:desc","until":null,"items":[]}"#,
    )])
    .await;
    client
        .grid(
            GridPlace::Inbox,
            hoard_api::GridQuery {
                offset: 5,
                limit: Some(20),
                sort: Some("added:asc".into()),
                until: None,
                only: None,
            },
        )
        .await
        .unwrap();
    assert_eq!(
        server.requests()[0].target,
        "/api/places/inbox/items?offset=5&limit=20&sort=added%3Aasc"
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
        ApiClient::paired(http.clone(), "http://h:1".into(), "abc", &store).unwrap_err(),
        ClientError::NotPaired
    );
    store.set(pairing::token_key("abc"), "tok".into()).unwrap();
    let client = ApiClient::paired(http, "http://h:1/".into(), "abc", &store).unwrap();
    assert_eq!(client.base(), "http://h:1");
    assert!(matches!(
        client.server,
        Server::Fixed { token: Some(token), .. } if token.as_str() == "tok"
    ));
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

#[test]
fn a_file_request_is_a_get_with_the_token_and_sends_nothing() {
    let item = ItemId::new_v7(1, [0; 10]);
    let paired = ApiClient::with_token(
        Arc::new(MemoryHttpClient::new()),
        "http://h:1/".into(),
        DeviceToken::new("sekrit-token".into()),
    );
    let request = paired.file_request(item, "abc123");
    assert_eq!(request.method, HttpMethod::Get);
    assert_eq!(
        request.url,
        format!("http://h:1/api/items/{item}/files/abc123")
    );
    assert_eq!(
        request.headers,
        [HttpHeader::new("authorization", "Bearer sekrit-token")]
    );
    assert!(request.body.is_empty());

    let local = ApiClient::local(Arc::new(MemoryHttpClient::new()));
    let request = local.file_request(item, "abc123");
    assert_eq!(
        request.url,
        format!("http://localhost/api/items/{item}/files/abc123")
    );
    assert!(request.headers.is_empty());
}

#[test]
fn a_thumbnail_request_names_its_size_in_pixels() {
    let item = ItemId::new_v7(1, [0; 10]);
    let paired = ApiClient::with_token(
        Arc::new(MemoryHttpClient::new()),
        "http://h:1".into(),
        DeviceToken::new("sekrit-token".into()),
    );
    for (size, pixels) in [(ThumbnailSize::Small, 256), (ThumbnailSize::Large, 512)] {
        let request = paired.thumbnail_request(item, "abc123", size);
        assert_eq!(request.method, HttpMethod::Get);
        assert_eq!(
            request.url,
            format!("http://h:1/api/items/{item}/files/abc123/thumbnails/{pixels}")
        );
        assert_eq!(
            request.headers,
            [HttpHeader::new("authorization", "Bearer sekrit-token")]
        );
    }
    let local = ApiClient::local(Arc::new(MemoryHttpClient::new()));
    let request = local.thumbnail_request(item, "abc123", ThumbnailSize::Small);
    assert!(request.url.starts_with("http://localhost/api/items/"));
    assert!(request.headers.is_empty());
}

#[tokio::test]
async fn deleting_an_item_sends_a_delete_with_no_body() {
    let id = ItemId::new_v7(1, [0; 10]);
    let path = format!("/api/items/{id}");
    let (server, client) = client_for(vec![json_route(&path, 204, "")]).await;
    client.delete_item(id).await.unwrap();
    let request = &server.requests()[0];
    assert_eq!(request.method, "DELETE");
    assert!(request.body.is_empty());
    assert!(request.header_values("content-type").next().is_none());
}

#[tokio::test]
async fn deleting_a_selection_posts_it_and_decodes_the_job() {
    let (server, client) =
        client_for(vec![json_route("/api/trash/delete", 202, r#"{"job":8}"#)]).await;
    let of = hoard_api::Selection::Items(vec![]);
    let deletion = hoard_api::ItemsDeletion { of };
    assert_eq!(client.delete_items(deletion).await.unwrap().job, 8);
    let request = &server.requests()[0];
    assert_eq!(request.method, "POST");
    assert_eq!(request.body, br#"{"of":{"items":[]}}"#);
}

#[tokio::test]
async fn emptying_the_trash_posts_with_no_body_and_decodes_the_job() {
    let (server, client) =
        client_for(vec![json_route("/api/trash/empty", 202, r#"{"job":7}"#)]).await;
    assert_eq!(client.empty_trash().await.unwrap().job, 7);
    let request = &server.requests()[0];
    assert_eq!(request.method, "POST");
    assert!(request.body.is_empty());
    assert!(request.header_values("content-type").next().is_none());
}

#[tokio::test]
async fn the_processing_count_is_read_with_a_get() {
    let (server, client) = client_for(vec![json_route(
        "/api/items/processing",
        200,
        r#"{"count":3}"#,
    )])
    .await;
    assert_eq!(client.processing_items().await.unwrap().count, 3);
    let request = &server.requests()[0];
    assert_eq!(request.method, "GET");
    assert!(request.body.is_empty());
}
