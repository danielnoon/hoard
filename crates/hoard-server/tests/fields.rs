//! Custom fields over HTTP: defining them, setting items' values, the built-in fields
//! through the same operation, and who may.

mod support;

use hoard_api::{ItemId, Role};
use hyper::Method;
use serde_json::{Value, json};
use support::{ItemSpec, Paired, Reply, TestServer};

fn assert_error(reply: &Reply, status: u16, code: &str) {
    assert_eq!(reply.status, status, "{reply:?}");
    assert_eq!(reply.json()["code"], code, "{reply:?}");
}

fn item_path(id: ItemId) -> String {
    format!("/api/items/{id}")
}

fn item_fields_path(id: ItemId) -> String {
    format!("/api/items/{id}/fields")
}

fn field_path(id: i64) -> String {
    format!("/api/fields/{id}")
}

/// Defines a field as the owner and answers its ID.
async fn define(server: &TestServer, key: &str, kind: &str, choices: &[&str]) -> i64 {
    let mut body = json!({"key": key, "name": key.to_uppercase(), "type": kind});
    if !choices.is_empty() {
        body["choices"] = json!(choices);
    }
    let reply = server.send(Method::POST, "/api/fields", body).await;
    assert_eq!(reply.status, 201, "{reply:?}");
    reply.json()["id"].as_i64().unwrap()
}

async fn field(server: &TestServer, id: i64) -> Value {
    let list = server.get("/api/fields").await.json();
    list.as_array()
        .unwrap()
        .iter()
        .find(|field| field["id"] == id)
        .cloned()
        .unwrap_or(Value::Null)
}

async fn set(server: &TestServer, item: ItemId, key: &str, value: Value) -> Reply {
    server
        .send(
            Method::PATCH,
            &item_fields_path(item),
            json!({"set": [{"key": key, "value": value}]}),
        )
        .await
}

async fn clear(server: &TestServer, item: ItemId, keys: Value) -> Reply {
    server
        .send(
            Method::PATCH,
            &item_fields_path(item),
            json!({"clear": keys}),
        )
        .await
}

async fn item(server: &TestServer, id: ItemId) -> Value {
    let reply = server.get(&item_path(id)).await;
    assert_eq!(reply.status, 200, "{reply:?}");
    reply.json()
}

async fn let_see_sensitive(server: &TestServer, paired: &Paired) {
    let path = format!("/api/users/{}", paired.user.id);
    let reply = server
        .send(Method::PATCH, &path, json!({"sensitive_granted": true}))
        .await;
    assert_eq!(reply.status, 200, "{reply:?}");
    let reply = server
        .device(paired)
        .send(
            Method::PATCH,
            "/api/me/device",
            Some(json!({"shows_sensitive": true})),
        )
        .await;
    assert_eq!(reply.status, 200, "{reply:?}");
}

// Defining and listing.

#[tokio::test]
async fn a_field_is_defined_with_a_key_a_name_and_a_type_and_listed() {
    let server = TestServer::start().await;
    let reply = server
        .send(
            Method::POST,
            "/api/fields",
            json!({"key": "Mood", "name": " Mood of it ", "type": "choice", "choices": ["Happy", " Sad "]}),
        )
        .await;
    assert_eq!(reply.status, 201, "{reply:?}");
    let mood = reply.json();
    assert_eq!(mood["key"], "Mood");
    assert_eq!(mood["name"], "Mood of it");
    assert_eq!(mood["type"], "choice");
    let names: Vec<&str> = mood["choices"]
        .as_array()
        .unwrap()
        .iter()
        .map(|choice| choice["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["Happy", "Sad"]);
    assert!(mood["choices"][0]["id"].is_i64());

    for (key, kind) in [
        ("note", "text"),
        ("score", "number"),
        ("seen", "date"),
        ("link", "url"),
        ("done", "yes_no"),
    ] {
        let id = define(&server, key, kind, &[]).await;
        let listed = field(&server, id).await;
        assert_eq!(
            (
                listed["key"].clone(),
                listed["type"].clone(),
                listed["choices"].clone()
            ),
            (json!(key), json!(kind), json!([]))
        );
    }
    // By name, ignoring case: DONE, LINK, MOOD OF IT, NOTE, SCORE, SEEN.
    let keys: Vec<String> = server
        .get("/api/fields")
        .await
        .json()
        .as_array()
        .unwrap()
        .iter()
        .map(|field| field["key"].as_str().unwrap().to_owned())
        .collect();
    assert_eq!(keys, ["done", "link", "Mood", "note", "score", "seen"]);
}

#[tokio::test]
async fn a_key_the_language_cannot_write_or_that_is_taken_and_a_taken_name_are_refused() {
    let server = TestServer::start().await;
    define(&server, "mood", "text", &[]).await;
    for (body, status, code) in [
        (
            json!({"key": "has space", "name": "N", "type": "text"}),
            400,
            "invalid_request",
        ),
        (
            json!({"key": "-x", "name": "N", "type": "text"}),
            400,
            "invalid_request",
        ),
        (
            json!({"key": "a:b", "name": "N", "type": "text"}),
            400,
            "invalid_request",
        ),
        (
            json!({"key": "", "name": "N", "type": "text"}),
            400,
            "invalid_request",
        ),
        (
            json!({"key": "k".repeat(65), "name": "N", "type": "text"}),
            400,
            "invalid_request",
        ),
        (
            json!({"key": "Title", "name": "N", "type": "text"}),
            400,
            "invalid_request",
        ),
        (
            json!({"key": "added_by", "name": "N", "type": "text"}),
            400,
            "invalid_request",
        ),
        (
            json!({"key": "IS", "name": "N", "type": "text"}),
            400,
            "invalid_request",
        ),
        (
            json!({"key": "text", "name": "N", "type": "text"}),
            400,
            "invalid_request",
        ),
        (
            json!({"key": "MOOD", "name": "N", "type": "text"}),
            409,
            "name_taken",
        ),
        (
            json!({"key": "k", "name": " mood ", "type": "text"}),
            409,
            "name_taken",
        ),
        (
            json!({"key": "k", "name": " ", "type": "text"}),
            400,
            "invalid_request",
        ),
        (
            json!({"key": "k", "name": "N", "type": "choice"}),
            400,
            "invalid_request",
        ),
        (
            json!({"key": "k", "name": "N", "type": "text", "choices": ["a"]}),
            400,
            "invalid_request",
        ),
        (
            json!({"key": "k", "name": "N", "type": "weird"}),
            400,
            "invalid_request",
        ),
        (json!({"key": "k", "name": "N"}), 400, "invalid_request"),
        (
            json!({"key": "k", "name": "N", "type": "text", "colour": 1}),
            400,
            "invalid_request",
        ),
    ] {
        let reply = server.send(Method::POST, "/api/fields", body.clone()).await;
        assert_error(&reply, status, code);
    }
    assert_eq!(
        server
            .get("/api/fields")
            .await
            .json()
            .as_array()
            .unwrap()
            .len(),
        1
    );
}

// Changing and deleting.

#[tokio::test]
async fn a_field_is_renamed_rekeyed_and_its_choices_changed_in_one_change() {
    let server = TestServer::start().await;
    let mood = define(&server, "mood", "choice", &["Happy", "Sad"]).await;
    let x = server.add_item(ItemSpec::titled("x")).await;
    assert_eq!(set(&server, x, "mood", json!("sad")).await.status, 204);
    let choices = field(&server, mood).await["choices"].clone();
    let (happy, sad) = (choices[0]["id"].clone(), choices[1]["id"].clone());

    let reply = server
        .send(
            Method::PATCH,
            &field_path(mood),
            json!({
                "key": "feeling", "name": "Feeling",
                "rename_choices": [{"id": sad, "name": "Blue"}],
                "add_choices": ["Calm"],
                "remove_choices": [happy],
            }),
        )
        .await;
    assert_eq!(reply.status, 200, "{reply:?}");
    let changed = reply.json();
    assert_eq!(
        (changed["key"].clone(), changed["name"].clone()),
        (json!("feeling"), json!("Feeling"))
    );
    let names: Vec<Value> = changed["choices"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["name"].clone())
        .collect();
    assert_eq!(names, [json!("Blue"), json!("Calm")]);
    // The rename follows: the item reads the new name under the new key.
    assert_eq!(
        item(&server, x).await["fields"],
        json!([{"key": "feeling", "value": "Blue"}])
    );
    assert_eq!(set(&server, x, "mood", json!("Blue")).await.status, 400);
}

#[tokio::test]
async fn a_change_that_cannot_apply_in_full_applies_none_of_it() {
    let server = TestServer::start().await;
    let mood = define(&server, "mood", "choice", &["Happy", "Sad"]).await;
    define(&server, "other", "text", &[]).await;
    let x = server.add_item(ItemSpec::titled("x")).await;
    set(&server, x, "mood", json!("Sad")).await;
    let sad = field(&server, mood).await["choices"][1]["id"].clone();
    for (body, status, code) in [
        (
            json!({"name": "Renamed", "remove_choices": [sad]}),
            409,
            "in_use",
        ),
        (
            json!({"name": "Renamed", "key": "OTHER"}),
            409,
            "name_taken",
        ),
        (json!({"name": "OTHER"}), 409, "name_taken"),
        (
            json!({"name": "Renamed", "key": "title"}),
            400,
            "invalid_request",
        ),
        (
            json!({"name": "Renamed", "add_choices": ["happy"]}),
            409,
            "name_taken",
        ),
        (
            json!({"name": "Renamed", "remove_choices": [999]}),
            400,
            "invalid_request",
        ),
        (
            json!({"name": "Renamed", "rename_choices": [{"id": 999, "name": "x"}]}),
            400,
            "invalid_request",
        ),
        (json!({"name": "Renamed", "type": "text"}), 409, "in_use"),
        (json!({"colour": 1}), 400, "invalid_request"),
    ] {
        let reply = server
            .send(Method::PATCH, &field_path(mood), body.clone())
            .await;
        assert_error(&reply, status, code);
    }
    let unchanged = field(&server, mood).await;
    assert_eq!(unchanged["name"], "MOOD");
    assert_eq!(unchanged["choices"].as_array().unwrap().len(), 2);
    let reply = server
        .send(Method::PATCH, &field_path(999), json!({"name": "x"}))
        .await;
    assert_error(&reply, 404, "not_found");
}

#[tokio::test]
async fn a_type_changes_while_no_item_has_a_value_and_not_after() {
    let server = TestServer::start().await;
    let score = define(&server, "score", "text", &[]).await;
    let x = server.add_item(ItemSpec::titled("x")).await;
    assert_eq!(set(&server, x, "score", json!("high")).await.status, 204);
    let to_number = json!({"type": "number"});
    let reply = server
        .send(Method::PATCH, &field_path(score), to_number.clone())
        .await;
    assert_error(&reply, 409, "in_use");
    assert_eq!(clear(&server, x, json!(["score"])).await.status, 204);
    let reply = server
        .send(Method::PATCH, &field_path(score), to_number)
        .await;
    assert_eq!(reply.status, 200, "{reply:?}");
    assert_eq!(reply.json()["type"], "number");
    assert_eq!(set(&server, x, "score", json!(4.5)).await.status, 204);
    assert_eq!(
        item(&server, x).await["fields"],
        json!([{"key": "score", "value": 4.5}])
    );
}

#[tokio::test]
async fn deleting_a_field_deletes_every_items_value_for_it() {
    let server = TestServer::start().await;
    let mood = define(&server, "mood", "choice", &["A"]).await;
    let note = define(&server, "note", "text", &[]).await;
    let x = server.add_item(ItemSpec::titled("x")).await;
    let y = server.add_item(ItemSpec::titled("y")).await;
    for item in [x, y] {
        assert_eq!(set(&server, item, "mood", json!("A")).await.status, 204);
        assert_eq!(set(&server, item, "note", json!("n")).await.status, 204);
    }
    let reply = server.request(Method::DELETE, &field_path(mood)).await;
    assert_eq!(reply.status, 204, "{reply:?}");
    assert_eq!(
        item(&server, x).await["fields"],
        json!([{"key": "note", "value": "n"}])
    );
    assert_eq!(
        server
            .get("/api/fields")
            .await
            .json()
            .as_array()
            .unwrap()
            .len(),
        1
    );
    assert_error(
        &server.request(Method::DELETE, &field_path(mood)).await,
        404,
        "not_found",
    );
    assert_eq!(
        server
            .request(Method::DELETE, &field_path(note))
            .await
            .status,
        204
    );
    assert_eq!(item(&server, y).await["fields"], json!([]));
}

// Editing an item's fields.

#[tokio::test]
async fn a_value_is_checked_against_its_fields_type() {
    let server = TestServer::start().await;
    define(&server, "t", "text", &[]).await;
    define(&server, "n", "number", &[]).await;
    define(&server, "d", "date", &[]).await;
    define(&server, "u", "url", &[]).await;
    define(&server, "c", "choice", &["One", "Two"]).await;
    define(&server, "y", "yes_no", &[]).await;
    let x = server.add_item(ItemSpec::titled("x")).await;
    let reply = server
        .send(
            Method::PATCH,
            &item_fields_path(x),
            json!({"set": [
                {"key": "t", "value": "hello"},
                {"key": "n", "value": 2},
                {"key": "d", "value": 1_700_000_000_000_i64},
                {"key": "u", "value": "https://example.com/x"},
                {"key": "c", "value": "two"},
                {"key": "y", "value": false},
            ]}),
        )
        .await;
    assert_eq!(reply.status, 204, "{reply:?}");
    assert_eq!(
        item(&server, x).await["fields"],
        json!([
            {"key": "c", "value": "Two"},
            {"key": "d", "value": 1_700_000_000_000_i64},
            {"key": "n", "value": 2.0},
            {"key": "t", "value": "hello"},
            {"key": "u", "value": "https://example.com/x"},
            {"key": "y", "value": false},
        ])
    );
    for (key, value) in [
        ("t", json!(1)),
        ("n", json!("2")),
        ("d", json!(1.5)),
        ("d", json!("2020-01-01")),
        ("u", json!("example.com")),
        ("c", json!("Three")),
        ("c", json!(1)),
        ("y", json!("true")),
        ("y", json!(1)),
        ("t", json!(null)),
        ("t", json!([])),
        ("rating", json!(0)),
        ("rating", json!(6)),
        ("rating", json!("3")),
        ("rating", json!(3.5)),
        ("source", json!(5)),
        ("artist", json!(5)),
        ("album", json!(5)),
        ("date", json!("x")),
        ("title", json!(5)),
        ("nope", json!("x")),
        ("added", json!(1)),
        ("size", json!(1)),
        ("kind", json!("image")),
    ] {
        let reply = set(&server, x, key, value.clone()).await;
        assert_error(&reply, 400, "invalid_request");
    }
    // All or none: a good value beside a bad one is not kept.
    let reply = server
        .send(
            Method::PATCH,
            &item_fields_path(x),
            json!({"set": [{"key": "t", "value": "kept?"}, {"key": "n", "value": "bad"}], "clear": ["y"]}),
        )
        .await;
    assert_error(&reply, 400, "invalid_request");
    let fields = item(&server, x).await["fields"].clone();
    assert!(
        fields
            .as_array()
            .unwrap()
            .contains(&json!({"key": "t", "value": "hello"}))
    );
    assert!(
        fields
            .as_array()
            .unwrap()
            .contains(&json!({"key": "y", "value": false}))
    );
    for body in [
        json!({"set": [{"key": "t", "value": "a"}, {"key": "T", "value": "b"}]}),
        json!({"set": [{"key": "t", "value": "a"}], "clear": ["t"]}),
        json!({"clear": ["title", "TITLE"]}),
        json!({"colour": 1}),
        json!({"set": [{"key": "t"}]}),
    ] {
        let reply = server.send(Method::PATCH, &item_fields_path(x), body).await;
        assert_error(&reply, 400, "invalid_request");
    }
}

#[tokio::test]
async fn the_built_in_fields_are_set_and_cleared_through_the_same_operation() {
    let server = TestServer::start().await;
    let x = server.add_item(ItemSpec::titled("x")).await;
    let reply = server
        .send(
            Method::PATCH,
            &item_fields_path(x),
            json!({"set": [
                {"key": "title", "value": "New title"},
                {"key": "description", "value": "About"},
                {"key": "artist", "value": "Someone"},
                {"key": "album", "value": "Some album"},
                {"key": "source", "value": "https://example.com/post/1"},
                {"key": "rating", "value": 5},
                {"key": "date", "value": 1_234_567},
            ]}),
        )
        .await;
    assert_eq!(reply.status, 204, "{reply:?}");
    let got = item(&server, x).await;
    assert_eq!(
        (
            got["title"].clone(),
            got["description"].clone(),
            got["artist"].clone(),
            got["album"].clone(),
            got["source"].clone(),
            got["rating"].clone(),
            got["content_at"].clone(),
            got["fields"].clone()
        ),
        (
            json!("New title"),
            json!("About"),
            json!("Someone"),
            json!("Some album"),
            json!("https://example.com/post/1"),
            json!(5),
            json!(1_234_567),
            json!([])
        )
    );
    let reply = clear(
        &server,
        x,
        json!(["description", "artist", "album", "source", "rating", "date"]),
    )
    .await;
    assert_eq!(reply.status, 204, "{reply:?}");
    assert_eq!(set(&server, x, "title", json!("")).await.status, 204);
    let got = item(&server, x).await;
    for key in [
        "title",
        "description",
        "artist",
        "album",
        "source",
        "rating",
        "content_at",
    ] {
        assert_eq!(got[key], Value::Null, "{key}");
    }
}

#[tokio::test]
async fn a_text_longer_than_its_bound_is_refused_and_the_bound_itself_is_taken() {
    let server = TestServer::start().await;
    define(&server, "note", "text", &[]).await;
    let x = server.add_item(ItemSpec::titled("x")).await;
    for (key, bound) in [
        ("title", 1000),
        ("artist", 1000),
        ("album", 1000),
        ("description", 10_000),
        ("source", 10_000),
        ("note", 10_000),
    ] {
        // Characters, not bytes.
        let longest = "é".repeat(bound);
        assert_eq!(
            set(&server, x, key, json!(longest)).await.status,
            204,
            "{key}"
        );
        let before = item(&server, x).await;
        let body = json!({"set": [
            {"key": "rating", "value": 3},
            {"key": key, "value": format!("{longest}é")},
        ]});
        let reply = server.send(Method::PATCH, &item_fields_path(x), body).await;
        assert_error(&reply, 400, "invalid_request");
        assert_eq!(item(&server, x).await, before, "{key}");
    }
}

#[tokio::test]
async fn a_blank_text_value_clears_a_built_in_or_custom_field() {
    let server = TestServer::start().await;
    define(&server, "note", "text", &[]).await;
    let x = server.add_item(ItemSpec::titled("x")).await;
    for key in ["title", "description", "artist", "album", "source", "note"] {
        assert_eq!(
            set(&server, x, key, json!("kept")).await.status,
            204,
            "{key}"
        );
        assert_eq!(
            set(&server, x, key, json!("  \u{2003} ")).await.status,
            204,
            "{key}"
        );
    }
    let got = item(&server, x).await;
    for key in ["title", "description", "artist", "album", "source"] {
        assert_eq!(got[key], Value::Null, "{key}");
    }
    assert_eq!(got["fields"], json!([]));
}

#[tokio::test]
async fn a_source_is_any_text() {
    let server = TestServer::start().await;
    let x = server.add_item(ItemSpec::titled("x")).await;
    assert_eq!(
        set(&server, x, "source", json!("Scanned artwork"))
            .await
            .status,
        204
    );
    assert_eq!(item(&server, x).await["source"], json!("Scanned artwork"));
    assert_eq!(set(&server, x, "source", json!("")).await.status, 204);
    assert_eq!(item(&server, x).await["source"], Value::Null);
}

#[tokio::test]
async fn an_item_answers_only_the_custom_values_it_has() {
    let server = TestServer::start().await;
    define(&server, "a", "text", &[]).await;
    define(&server, "b", "text", &[]).await;
    let x = server.add_item(ItemSpec::titled("x")).await;
    assert_eq!(item(&server, x).await["fields"], json!([]));
    set(&server, x, "b", json!("v")).await;
    assert_eq!(
        item(&server, x).await["fields"],
        json!([{"key": "b", "value": "v"}])
    );
    // An empty text is no value.
    set(&server, x, "b", json!("")).await;
    assert_eq!(item(&server, x).await["fields"], json!([]));
}

#[tokio::test]
async fn a_field_edit_that_changes_something_sets_changed_and_one_that_does_not_leaves_it() {
    let server = TestServer::start().await;
    define(&server, "t", "text", &[]).await;
    let x = server.add_item(ItemSpec::titled("x").added_at(5)).await;
    let before = item(&server, x).await;
    let editor = server.pair("Ed", Role::Editor).await;
    let editor = server.device(&editor);
    let reply = editor
        .send(
            Method::PATCH,
            &item_fields_path(x),
            Some(json!({"set": [{"key": "t", "value": "a"}]})),
        )
        .await;
    assert_eq!(reply.status, 204, "{reply:?}");
    let after = item(&server, x).await;
    assert!(after["changed_at"].as_i64() >= before["changed_at"].as_i64());
    assert_eq!(after["changed_by"], 2);

    // Nothing differs: the owner's request leaves the editor's mark.
    for body in [
        json!({"set": [{"key": "t", "value": "a"}]}),
        json!({"set": [{"key": "title", "value": "x"}]}),
        json!({"clear": ["description"]}),
        json!({}),
    ] {
        let reply = server.send(Method::PATCH, &item_fields_path(x), body).await;
        assert_eq!(reply.status, 204, "{reply:?}");
    }
    let again = item(&server, x).await;
    assert_eq!(
        (again["changed_at"].clone(), again["changed_by"].clone()),
        (after["changed_at"].clone(), after["changed_by"].clone())
    );
}

#[tokio::test]
async fn a_field_edit_is_announced_and_one_that_changes_nothing_is_not() {
    let server = TestServer::start().await;
    define(&server, "t", "text", &[]).await;
    let editor = server.pair("Ed", Role::Editor).await;
    let x = server.add_item(ItemSpec::titled("x")).await;
    let mut owner = server.events(None).await;
    let edit = |body: Value| {
        let editor = server.device(&editor);
        async move {
            let reply = editor
                .send(Method::PATCH, &item_fields_path(x), Some(body))
                .await;
            assert_eq!(reply.status, 204, "{reply:?}");
        }
    };
    edit(json!({"set": [{"key": "t", "value": "a"}]})).await;
    let expected = json!({
        "type": "items_changed",
        "items": [x.to_string()],
        "places": ["all", "inbox"],
        "device": editor.device.id,
    });
    assert_eq!(owner.data().await, expected);
    // Nothing differs: nothing is sent, so the next event is the built-in edit's.
    edit(json!({"set": [{"key": "t", "value": "a"}]})).await;
    edit(json!({"set": [{"key": "title", "value": "new"}]})).await;
    assert_eq!(owner.data().await, expected);
    owner.quiet(&server).await;
}

#[tokio::test]
async fn an_item_the_caller_does_not_see_is_not_found_for_a_field_edit() {
    let server = TestServer::start().await;
    define(&server, "t", "text", &[]).await;
    let editor = server.pair("Ed", Role::Editor).await;
    let hidden = server.add_item(ItemSpec::titled("h").sensitive()).await;
    let missing = ItemId::new_v7(1, [0; 10]);
    let editor_device = server.device(&editor);
    for item in [hidden, missing] {
        for body in [json!({"set": [{"key": "t", "value": "a"}]}), json!({})] {
            let reply = editor_device
                .send(Method::PATCH, &item_fields_path(item), Some(body))
                .await;
            assert_error(&reply, 404, "not_found");
        }
    }
    let_see_sensitive(&server, &editor).await;
    let reply = editor_device
        .send(
            Method::PATCH,
            &item_fields_path(hidden),
            Some(json!({"set": [{"key": "t", "value": "a"}]})),
        )
        .await;
    assert_eq!(reply.status, 204, "{reply:?}");
    // A trashed item is edited by one who may triage.
    let trashed = server.add_item(ItemSpec::titled("t").trashed_at(5)).await;
    assert_eq!(set(&server, trashed, "t", json!("a")).await.status, 204);
}

// Who may.

#[tokio::test]
async fn capabilities_are_required() {
    let server = TestServer::start().await;
    let viewer = server.pair("Vi", Role::Viewer).await;
    let editor = server.pair("Ed", Role::Editor).await;
    let id = define(&server, "t", "text", &[]).await;
    let x = server.add_item(ItemSpec::titled("x")).await;
    let nobody = server.network(None);
    let viewer = server.device(&viewer);
    let editor = server.device(&editor);
    let body = |body: &Value| (!body.is_null()).then(|| body.clone());

    assert_eq!(nobody.get("/api/fields").await.status, 401);
    assert_eq!(viewer.get("/api/fields").await.status, 200);
    assert_eq!(editor.get("/api/fields").await.status, 200);

    let define_and_change = [
        (
            Method::POST,
            "/api/fields".to_owned(),
            json!({"key": "n", "name": "N", "type": "text"}),
        ),
        (Method::PATCH, field_path(id), json!({"name": "Renamed"})),
        (Method::DELETE, field_path(id), Value::Null),
    ];
    let edit = (
        Method::PATCH,
        item_fields_path(x),
        json!({"set": [{"key": "t", "value": "a"}]}),
    );
    for (method, path, json) in define_and_change.iter().chain([&edit]) {
        let reply = nobody.send(method.clone(), path, body(json)).await;
        assert_eq!(reply.status, 401, "{method} {path}: {reply:?}");
    }
    for (method, path, json) in define_and_change.iter().chain([&edit]) {
        let reply = viewer.send(method.clone(), path, body(json)).await;
        assert_error(&reply, 403, "forbidden");
    }
    // An editor edits items' fields but defines none.
    for (method, path, json) in &define_and_change {
        let reply = editor.send(method.clone(), path, body(json)).await;
        assert_error(&reply, 403, "forbidden");
    }
    let (method, path, json) = &edit;
    let reply = editor.send(method.clone(), path, body(json)).await;
    assert_eq!(reply.status, 204, "{reply:?}");
}

#[tokio::test]
async fn a_request_refuses_members_it_does_not_know_at_any_depth() {
    let server = TestServer::start().await;
    let mood = define(&server, "mood", "choice", &["A"]).await;
    let x = server.add_item(ItemSpec::titled("x")).await;
    let choice = field(&server, mood).await["choices"][0]["id"].clone();
    let reply = server
        .send(
            Method::PATCH,
            &field_path(mood),
            json!({"rename_choices": [{"id": choice, "name": "B", "bogus": 1}]}),
        )
        .await;
    assert_error(&reply, 400, "invalid_request");
    let reply = server
        .send(
            Method::PATCH,
            &item_fields_path(x),
            json!({"set": [{"key": "title", "value": "t", "bogus": 1}]}),
        )
        .await;
    assert_error(&reply, 400, "invalid_request");
    assert_eq!(field(&server, mood).await["choices"][0]["name"], "A");
}

#[tokio::test]
async fn a_choice_field_keeps_a_choice_and_a_number_stays_within_what_a_decimal_holds() {
    let server = TestServer::start().await;
    let mood = define(&server, "mood", "choice", &["A"]).await;
    define(&server, "n", "number", &[]).await;
    let x = server.add_item(ItemSpec::titled("x")).await;
    let only = field(&server, mood).await["choices"][0]["id"].clone();
    let reply = server
        .send(
            Method::PATCH,
            &field_path(mood),
            json!({"remove_choices": [only]}),
        )
        .await;
    assert_error(&reply, 400, "invalid_request");
    assert_eq!(
        set(&server, x, "n", json!(9_007_199_254_740_992_i64))
            .await
            .status,
        204
    );
    assert_error(
        &set(&server, x, "n", json!(9_007_199_254_740_993_i64)).await,
        400,
        "invalid_request",
    );
    assert_error(
        &set(&server, x, "n", json!(-9_007_199_254_740_993_i64)).await,
        400,
        "invalid_request",
    );
}

#[tokio::test]
async fn a_field_write_is_told_to_every_stream_with_its_device_and_a_refused_one_is_not() {
    let server = TestServer::start().await;
    let admin = server.pair("Admin", Role::Admin).await;
    let admin_device = server.device(&admin);
    let mut owner = server.events(None).await;
    let mut other = server.device(&admin).events(None).await;
    let told = json!({"type": "fields_changed", "device": admin.device.id});

    let reply = admin_device
        .send(
            Method::POST,
            "/api/fields",
            Some(json!({"key": "mood", "name": "Mood", "type": "text"})),
        )
        .await;
    assert_eq!(reply.status, 201, "{reply:?}");
    let id = reply.json()["id"].as_i64().unwrap();
    for stream in [&mut owner, &mut other] {
        assert_eq!(stream.data().await, told);
    }
    let reply = admin_device
        .send(
            Method::PATCH,
            &field_path(id),
            Some(json!({"name": "Score"})),
        )
        .await;
    assert_eq!(reply.status, 200, "{reply:?}");
    for stream in [&mut owner, &mut other] {
        assert_eq!(stream.data().await, told);
    }
    let reply = admin_device
        .send(Method::DELETE, &field_path(id), None)
        .await;
    assert_eq!(reply.status, 204, "{reply:?}");
    for stream in [&mut owner, &mut other] {
        assert_eq!(stream.data().await, told);
    }

    let kept = define(&server, "kept", "text", &[]).await;
    assert_eq!(owner.data().await["type"], "fields_changed");
    other.data().await;
    let taken = server
        .send(
            Method::POST,
            "/api/fields",
            json!({"key": "kept", "name": "Again", "type": "text"}),
        )
        .await;
    assert_eq!(taken.status, 409, "{taken:?}");
    let missing = server
        .send(Method::PATCH, &field_path(kept + 100), json!({"name": "x"}))
        .await;
    assert_error(&missing, 404, "not_found");
    let invalid = server
        .send(
            Method::POST,
            "/api/fields",
            json!({"key": "k", "name": "N"}),
        )
        .await;
    assert_error(&invalid, 400, "invalid_request");
    let gone = server
        .send(Method::DELETE, &field_path(kept + 100), json!(null))
        .await;
    assert_error(&gone, 404, "not_found");
    owner.quiet(&server).await;
    other.quiet(&server).await;
}
