//! Proving the library: `POST /api/prove`, which a device asks before it sends its token
//! (docs/design/auth.md, "Proving the library").

mod support;

use axum::body::Body;
use hoard_api::Role;
use hoard_server::{ServeOptions, Server, api};
use http_body_util::BodyExt;
use hyper::{Method, Request};
use serde_json::{Value, json};
use support::{Reply, Scratch, TestServer};
use tower::ServiceExt;

async fn ask(server: &TestServer, body: Value) -> Reply {
    server
        .tcp(None)
        .send(Method::POST, "/api/prove", Some(body))
        .await
}

/// The answer's `library_id` and `proof`, which are all it holds.
fn parts(answer: &Value) -> (String, String) {
    let fields = answer.as_object().unwrap();
    assert_eq!(fields.len(), 2, "{answer}");
    let text = |name: &str| fields[name].as_str().unwrap().to_owned();
    let (library_id, proof) = (text("library_id"), text("proof"));
    for (text, length) in [(&library_id, 32), (&proof, 64)] {
        assert_eq!(text.len(), length, "{answer}");
        assert!(
            text.bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)),
            "{answer}"
        );
    }
    (library_id, proof)
}

/// Asks with no credential, over TCP, and gives the answer's proof.
async fn prove(server: &TestServer, device: i64, challenge: &str) -> String {
    let reply = ask(server, json!({"device": device, "challenge": challenge})).await;
    assert_eq!(reply.status, 200, "{reply:?}");
    assert_eq!(reply.header("content-type"), Some("application/json"));
    let (library_id, proof) = parts(&reply.json());
    let info = server.get("/api/server-info").await.json();
    assert_eq!(info["library_id"], library_id);
    proof
}

fn bytes(hex: &str) -> Vec<u8> {
    (0..hex.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap())
        .collect()
}

/// The proof under `key`, worked out here from the rule and not with the server's code.
fn keyed(key: &[u8; 32], challenge: &str) -> String {
    let input = [b"hoard library proof v1".as_slice(), &bytes(challenge)].concat();
    blake3::keyed_hash(key, &input).to_hex().to_string()
}

/// What a device computes from its token.
fn expected(token: &str, challenge: &str) -> String {
    keyed(blake3::hash(&bytes(token)).as_bytes(), challenge)
}

#[tokio::test]
async fn a_paired_device_gets_the_proof_its_token_gives() {
    let server = TestServer::sharing().await;
    let sam = server.pair("Sam", Role::Viewer).await;
    let ada = server.pair("Ada", Role::Admin).await;
    let (one, two) = ("0f".repeat(32), "a1".repeat(32));
    let mut proofs = Vec::new();
    for (device, challenge) in [(&sam, &one), (&sam, &two), (&ada, &one)] {
        let proof = prove(&server, device.device.id, challenge).await;
        assert_eq!(proof, expected(&device.token, challenge));
        proofs.push(proof);
    }
    assert_ne!(proofs[0], proofs[1], "two challenges");
    assert_ne!(proofs[0], proofs[2], "two devices");
    // Read in either case, as a token is.
    assert_eq!(
        prove(&server, sam.device.id, &one.to_uppercase()).await,
        proofs[0]
    );
    server.stop().await;
}

#[tokio::test]
async fn a_device_the_library_does_not_know_gets_a_proof_that_matches_for_no_one() {
    let server = TestServer::sharing().await;
    let sam = server.pair("Sam", Role::Viewer).await;
    let challenge = "0f".repeat(32);
    let removed = sam.device.id;
    let old = prove(&server, removed, &challenge).await;
    let reply = server
        .device(&sam)
        .send(Method::DELETE, &format!("/api/devices/{removed}"), None)
        .await;
    assert_eq!(reply.status, 204, "{reply:?}");
    let local = server.get("/api/me").await.json()["device"]["id"]
        .as_i64()
        .unwrap();
    let library_id = server.get("/api/server-info").await.json()["library_id"]
        .as_str()
        .unwrap()
        .to_owned();

    let mut proofs = Vec::new();
    for device in [removed, local, 999_999, 0, -1] {
        // `prove` checks the status and the shape, as for a device that is known.
        let proof = prove(&server, device, &challenge).await;
        assert_eq!(prove(&server, device, &challenge).await, proof, "{device}");
        assert_ne!(proof, prove(&server, device, &"a1".repeat(32)).await);
        assert_ne!(proof, old, "{device}");
        for known in guessable_keys(device, &challenge, &library_id) {
            assert_ne!(proof, keyed(&known, &challenge), "{device}");
        }
        proofs.push(proof);
    }
    let count = proofs.len();
    proofs.sort();
    proofs.dedup();
    assert_eq!(proofs.len(), count, "each ID has its own");
    server.stop().await;
}

/// Keys anyone could make from what the request and the answer hold.
fn guessable_keys(device: i64, challenge: &str, library_id: &str) -> Vec<[u8; 32]> {
    let mut padded = [0; 32];
    padded[..8].copy_from_slice(&device.to_le_bytes());
    let mut id = [0; 32];
    id[..16].copy_from_slice(&bytes(library_id));
    let mut keys = vec![
        [0; 32],
        padded,
        id,
        library_id.as_bytes().try_into().unwrap(),
        bytes(challenge).try_into().unwrap(),
    ];
    for input in [
        Vec::new(),
        device.to_le_bytes().to_vec(),
        device.to_be_bytes().to_vec(),
        device.to_string().into_bytes(),
        library_id.as_bytes().to_vec(),
        bytes(library_id),
        bytes(challenge),
        challenge.as_bytes().to_vec(),
    ] {
        keys.push(*blake3::hash(&input).as_bytes());
        // As the server makes a stranger's key, were its secret one of these.
        for secret in [[0; 32], id, bytes(challenge).try_into().unwrap()] {
            keys.push(*blake3::keyed_hash(&secret, &input).as_bytes());
        }
    }
    keys
}

#[tokio::test]
async fn a_restart_changes_only_what_an_unknown_device_gets() {
    let scratch = Scratch::new();
    let challenge = "0f".repeat(32);
    let options = ServeOptions {
        library: scratch.path().join("library"),
        socket: None,
        local_only: true,
        port: 0,
        fixed_addresses: None,
    };
    let mut known = None;
    let mut runs = Vec::new();
    for _ in 0..2 {
        let server = Server::open(&options).await.unwrap();
        let state = server.state();
        let device = match known {
            Some(device) => device,
            None => {
                state
                    .database
                    .write(|tx| {
                        let owner = hoard_server::accounts::users::owner(tx)?;
                        hoard_server::accounts::devices::create(tx, owner.id, "Phone")
                    })
                    .await
                    .unwrap()
                    .0
                    .id
            }
        };
        known = Some(device);
        let mut answers = Vec::new();
        for device in [device, 999_999] {
            let body = json!({"device": device, "challenge": challenge});
            let request = Request::post("/api/prove")
                .header("content-type", "application/json")
                .body(Body::from(body.to_string()))
                .unwrap();
            let response = api::router(state.clone()).oneshot(request).await.unwrap();
            assert_eq!(response.status(), 200);
            let body = response.into_body().collect().await.unwrap().to_bytes();
            answers.push(parts(&serde_json::from_slice(&body).unwrap()));
        }
        let request = Request::get("/api/server-info")
            .body(Body::empty())
            .unwrap();
        let response = api::router(state.clone()).oneshot(request).await.unwrap();
        let body = response.into_body().collect().await.unwrap().to_bytes();
        let info: Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(info["library_id"], answers[0].0);
        assert_eq!(answers[0].0, server.identity().id);
        runs.push(answers);
        state.database.close().await;
    }
    assert_eq!(runs[0][0], runs[1][0], "the ID and a paired device's proof");
    assert_ne!(runs[0][1].1, runs[1][1].1, "an unknown device's proof");
}

#[tokio::test]
async fn the_served_router_and_the_state_share_one_secret() {
    let server = TestServer::sharing().await;
    let body = json!({"device": 999_999, "challenge": "0f".repeat(32)});
    let served = ask(&server, body.clone()).await;
    let in_process = server
        .network(None)
        .send(Method::POST, "/api/prove", Some(body))
        .await;
    assert_eq!(served.json(), in_process.json());
    server.stop().await;
}

#[tokio::test]
async fn what_does_not_parse_is_an_invalid_request() {
    let server = TestServer::sharing().await;
    let good = "0f".repeat(32);
    for body in [
        json!({"device": 1, "challenge": ""}),
        json!({"device": 1, "challenge": good[..62]}),
        json!({"device": 1, "challenge": format!("{good}0f")}),
        json!({"device": 1, "challenge": "g".repeat(64)}),
        json!({"device": 1}),
        json!({"challenge": good}),
        json!({"device": "1", "challenge": good}),
        json!({"device": 1, "challenge": good, "token": "x"}),
    ] {
        let reply = ask(&server, body.clone()).await;
        assert_eq!(reply.status, 400, "{body}: {reply:?}");
        assert_eq!(reply.json()["code"], "invalid_request", "{body}");
    }
    server.stop().await;
}

#[tokio::test]
async fn proving_does_not_mark_the_device_as_seen() {
    let server = TestServer::sharing().await;
    let sam = server.pair("Sam", Role::Viewer).await;
    let ada = server.pair("Ada", Role::Viewer).await;
    let challenge = "0f".repeat(32);
    prove(&server, sam.device.id, &challenge).await;
    // Nor does one that carries the token by mistake.
    let body = json!({"device": sam.device.id, "challenge": challenge});
    let reply = server
        .device(&sam)
        .send(Method::POST, "/api/prove", Some(body))
        .await;
    assert_eq!(reply.status, 200, "{reply:?}");
    // The boundary marks a device beside its request. Once a later request's mark is
    // written, by the one writer, one of the proof's would have been too.
    let before = hoard_server::accounts::now();
    let me = server.device(&ada).get("/api/me").await.json();
    let seen = me["device"]["last_seen_at"].as_i64().unwrap();
    assert!(seen >= before);
    server.seen_at(ada.device.id, seen).await;
    assert_eq!(server.last_seen(sam.device.id).await, None);
    server.stop().await;
}

#[test]
fn proving_needs_no_credential_in_the_document() {
    let document = serde_json::to_value(api::openapi()).unwrap();
    let operation = &document["paths"]["/api/prove"]["post"];
    assert_eq!(operation["operationId"], "prove");
    assert_eq!(operation["security"], json!([{}]), "{operation}");
}
