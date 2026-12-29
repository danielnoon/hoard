//! A smart collection's query follows what it names (issue #212): a renamed or moved tag,
//! collection, field key or choice is rewritten in the stored text, so the query finds
//! what it found before.

mod support;

use hoard_api::ItemId;
use hyper::Method;
use serde_json::{Value, json};
use support::{EventStream, ItemSpec, TestServer};

async fn write(server: &TestServer, method: Method, path: &str, body: Value) -> Value {
    let reply = server.send(method, path, body).await;
    assert!((200..300).contains(&reply.status), "{path}: {reply:?}");
    if reply.status == 204 {
        Value::Null
    } else {
        reply.json()
    }
}

async fn patch(server: &TestServer, path: &str, body: Value) {
    write(server, Method::PATCH, path, body).await;
}

async fn make(server: &TestServer, path: &str, body: Value) -> i64 {
    write(server, Method::POST, path, body).await["id"]
        .as_i64()
        .unwrap()
}

async fn tag(server: &TestServer, name: &str) -> i64 {
    make(server, "/api/tags", json!({"name": name})).await
}

async fn folder(server: &TestServer, name: &str, parent: Option<i64>) -> i64 {
    make(
        server,
        "/api/collections",
        json!({"name": name, "parent": parent}),
    )
    .await
}

async fn smart(server: &TestServer, name: &str, query: &str) -> i64 {
    make(
        server,
        "/api/collections",
        json!({"name": name, "smart": {"query": query}}),
    )
    .await
}

/// An item titled `title` carrying `tags`.
async fn tagged(server: &TestServer, title: &str, tags: &[&str]) -> ItemId {
    let id = server.add_item(ItemSpec::titled(title)).await;
    if !tags.is_empty() {
        patch(
            server,
            &format!("/api/items/{id}/tags"),
            json!({"add": tags}),
        )
        .await;
    }
    id
}

async fn file(server: &TestServer, collection: i64, item: ItemId) {
    patch(
        server,
        &format!("/api/collections/{collection}/items"),
        json!({"add": [item]}),
    )
    .await;
}

async fn set(server: &TestServer, item: ItemId, key: &str, value: &str) {
    patch(
        server,
        &format!("/api/items/{item}/fields"),
        json!({"set": [{"key": key, "value": value}]}),
    )
    .await;
}

/// A single-choice field, with the IDs of its choices in order.
async fn choice_field(server: &TestServer, key: &str, choices: &[&str]) -> (i64, Vec<i64>) {
    let field = write(
        server,
        Method::POST,
        "/api/fields",
        json!({"key": key, "name": key, "type": "choice", "choices": choices}),
    )
    .await;
    let ids = field["choices"]
        .as_array()
        .unwrap()
        .iter()
        .map(|choice| choice["id"].as_i64().unwrap())
        .collect();
    (field["id"].as_i64().unwrap(), ids)
}

/// The smart collection's stored query, and the titles its grid answers, sorted.
async fn read(server: &TestServer, collection: i64) -> (String, Vec<String>) {
    let kept = server
        .get(&format!("/api/collections/{collection}"))
        .await
        .json();
    let reply = server
        .get(&format!("/api/collections/{collection}/items?limit=500"))
        .await;
    assert_eq!(reply.status, 200, "{kept}: {reply:?}");
    let mut titles: Vec<String> = reply.json()["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|item| item["title"].as_str().unwrap().to_owned())
        .collect();
    titles.sort();
    (kept["query"].as_str().unwrap().to_owned(), titles)
}

async fn query(server: &TestServer, collection: i64) -> String {
    server
        .get(&format!("/api/collections/{collection}"))
        .await
        .json()["query"]
        .as_str()
        .unwrap()
        .to_owned()
}

fn owned(titles: &[&str]) -> Vec<String> {
    titles.iter().map(|title| (*title).to_owned()).collect()
}

/// Asserts that the collection's query is now `text` and still finds `titles`.
#[track_caller]
fn assert_follows(found: (String, Vec<String>), text: &str, titles: &[&str]) {
    assert_eq!(found, (text.to_owned(), owned(titles)));
}

#[tokio::test]
async fn a_renamed_tag_is_followed_byte_for_byte() {
    let server = TestServer::start().await;
    let cat = tag(&server, "cat").await;
    tag(&server, "dog").await;
    tagged(&server, "one", &["cat"]).await;
    tagged(&server, "two", &["dog"]).await;
    let c = smart(&server, "S", "  ( cat  or title:zz )   -dog").await;
    assert_eq!(read(&server, c).await.1, owned(&["one"]));
    patch(
        &server,
        &format!("/api/tags/{cat}"),
        json!({"name": "feline"}),
    )
    .await;
    assert_follows(
        read(&server, c).await,
        "  ( feline  or title:zz )   -dog",
        &["one"],
    );
}

#[tokio::test]
async fn a_removed_alias_in_a_query_becomes_the_tags_name() {
    let server = TestServer::start().await;
    let cat = tag(&server, "cat").await;
    patch(
        &server,
        &format!("/api/tags/{cat}"),
        json!({"add_aliases": ["kitty"]}),
    )
    .await;
    tagged(&server, "one", &["cat"]).await;
    let c = smart(&server, "S", "Kitty").await;
    patch(
        &server,
        &format!("/api/tags/{cat}"),
        json!({"remove_aliases": ["kitty"]}),
    )
    .await;
    assert_follows(read(&server, c).await, "cat", &["one"]);
}

#[tokio::test]
async fn a_renamed_collection_and_one_above_it_are_followed() {
    let server = TestServer::start().await;
    let a = folder(&server, "a", None).await;
    let b = folder(&server, "b", Some(a)).await;
    let item = tagged(&server, "one", &[]).await;
    file(&server, b, item).await;
    let c = smart(&server, "S", "in:A/b").await;
    patch(
        &server,
        &format!("/api/collections/{b}"),
        json!({"name": "bee"}),
    )
    .await;
    assert_follows(read(&server, c).await, "in:a/bee", &["one"]);
    patch(
        &server,
        &format!("/api/collections/{a}"),
        json!({"name": "ay ay"}),
    )
    .await;
    assert_follows(read(&server, c).await, "in:\"ay ay/bee\"", &["one"]);
}

#[tokio::test]
async fn a_moved_collection_is_followed() {
    let server = TestServer::start().await;
    let a = folder(&server, "a", None).await;
    let b = folder(&server, "b", None).await;
    let inner = folder(&server, "inner", Some(a)).await;
    let item = tagged(&server, "one", &[]).await;
    file(&server, inner, item).await;
    let c = smart(&server, "S", "in:a/inner").await;
    patch(
        &server,
        &format!("/api/collections/{inner}"),
        json!({"parent": b}),
    )
    .await;
    assert_follows(read(&server, c).await, "in:b/inner", &["one"]);
    patch(
        &server,
        &format!("/api/collections/{inner}"),
        json!({"parent": null}),
    )
    .await;
    assert_follows(read(&server, c).await, "in:inner", &["one"]);
}

#[tokio::test]
async fn a_changed_field_key_is_followed() {
    let server = TestServer::start().await;
    let (field, _) = choice_field(&server, "mood", &["calm"]).await;
    let item = tagged(&server, "one", &[]).await;
    set(&server, item, "mood", "calm").await;
    let c = smart(&server, "S", "Mood:calm -mood:\"\"").await;
    patch(
        &server,
        &format!("/api/fields/{field}"),
        json!({"key": "feel"}),
    )
    .await;
    assert_follows(read(&server, c).await, "feel:calm -feel:\"\"", &["one"]);
}

#[tokio::test]
async fn a_renamed_choice_is_followed() {
    let server = TestServer::start().await;
    let (field, ids) = choice_field(&server, "mood", &["calm", "wild"]).await;
    let item = tagged(&server, "one", &[]).await;
    set(&server, item, "mood", "calm").await;
    let c = smart(&server, "S", "mood:calm,wild").await;
    patch(
        &server,
        &format!("/api/fields/{field}"),
        json!({"rename_choices": [{"id": ids[0], "name": "serene"}]}),
    )
    .await;
    assert_follows(read(&server, c).await, "mood:serene,wild", &["one"]);
}

#[tokio::test]
async fn a_name_that_still_finds_the_same_thing_is_left_as_typed() {
    let server = TestServer::start().await;
    let cat = tag(&server, "cat").await;
    patch(
        &server,
        &format!("/api/tags/{cat}"),
        json!({"add_aliases": ["kitty"]}),
    )
    .await;
    let a = folder(&server, "a", None).await;
    let (field, ids) = choice_field(&server, "mood", &["calm"]).await;
    let c = smart(&server, "S", "KITTY in:A mood:CALM").await;
    patch(
        &server,
        &format!("/api/tags/{cat}"),
        json!({"name": "feline"}),
    )
    .await;
    patch(
        &server,
        &format!("/api/collections/{a}"),
        json!({"name": "A"}),
    )
    .await;
    patch(
        &server,
        &format!("/api/fields/{field}"),
        json!({"key": "MOOD", "rename_choices": [{"id": ids[0], "name": "Calm"}]}),
    )
    .await;
    assert_eq!(query(&server, c).await, "KITTY in:A mood:CALM");
}

#[tokio::test]
async fn a_new_name_is_quoted_where_it_needs_it_and_negation_keeps_its_meaning() {
    let server = TestServer::start().await;
    let cat = tag(&server, "cat").await;
    let (field, ids) = choice_field(&server, "mood", &["calm", "happy", "sad"]).await;
    let calm = tagged(&server, "calm", &[]).await;
    set(&server, calm, "mood", "calm").await;
    let happy = tagged(&server, "happy", &["cat"]).await;
    set(&server, happy, "mood", "happy").await;
    let sad = tagged(&server, "sad", &[]).await;
    set(&server, sad, "mood", "sad").await;

    let c = smart(&server, "S", "-cat mood:calm,happy").await;
    let d = smart(&server, "T", "-mood:calm,happy").await;
    patch(
        &server,
        &format!("/api/tags/{cat}"),
        json!({"name": "big cat"}),
    )
    .await;
    patch(
        &server,
        &format!("/api/fields/{field}"),
        json!({"rename_choices": [{"id": ids[0], "name": "very, calm"}]}),
    )
    .await;
    assert_follows(
        read(&server, c).await,
        "-\"big cat\" (mood:\"very, calm\" or mood:happy)",
        &["calm"],
    );
    assert_follows(
        read(&server, d).await,
        "-(mood:\"very, calm\" or mood:happy)",
        &["sad"],
    );
    // A range's dots would be read as one too.
    let e = smart(&server, "U", "mood:sad").await;
    patch(
        &server,
        &format!("/api/fields/{field}"),
        json!({"rename_choices": [{"id": ids[2], "name": "so..so"}]}),
    )
    .await;
    assert_follows(read(&server, e).await, "mood:\"so..so\"", &["sad"]);
}

#[tokio::test]
async fn a_quoted_name_that_no_longer_needs_quotes_does_not_run_into_its_neighbour() {
    let server = TestServer::start().await;
    let cat = tag(&server, "big cat").await;
    tag(&server, "dog").await;
    tagged(&server, "one", &["big cat", "dog"]).await;
    let c = smart(&server, "S", "\"big cat\"dog").await;
    patch(
        &server,
        &format!("/api/tags/{cat}"),
        json!({"name": "puma"}),
    )
    .await;
    assert_follows(read(&server, c).await, "\"puma\"dog", &["one"]);
}

#[tokio::test]
async fn swapped_names_leave_each_query_finding_what_it_found() {
    let server = TestServer::start().await;
    let x = tag(&server, "x").await;
    let y = tag(&server, "y").await;
    tagged(&server, "one", &["x"]).await;
    let by_tag = smart(&server, "S", "x -y").await;
    patch(&server, &format!("/api/tags/{x}"), json!({"name": "tmp"})).await;
    patch(&server, &format!("/api/tags/{y}"), json!({"name": "x"})).await;
    patch(&server, &format!("/api/tags/{x}"), json!({"name": "y"})).await;
    assert_follows(read(&server, by_tag).await, "y -x", &["one"]);

    let (field, ids) = choice_field(&server, "mood", &["a", "b"]).await;
    let item = tagged(&server, "two", &[]).await;
    set(&server, item, "mood", "a").await;
    let by_choice = smart(&server, "T", "mood:a -mood:b").await;
    patch(
        &server,
        &format!("/api/fields/{field}"),
        json!({"rename_choices": [{"id": ids[0], "name": "b"}, {"id": ids[1], "name": "a"}]}),
    )
    .await;
    assert_follows(read(&server, by_choice).await, "mood:b -mood:a", &["two"]);
}

#[tokio::test]
async fn a_query_with_a_mistake_keeps_it_and_its_other_names_are_followed() {
    let server = TestServer::start().await;
    let cat = tag(&server, "cat").await;
    let gone = tag(&server, "gone").await;
    let c = smart(&server, "S", "cat gone").await;
    write(
        &server,
        Method::DELETE,
        &format!("/api/tags/{gone}"),
        json!(null),
    )
    .await;
    patch(
        &server,
        &format!("/api/tags/{cat}"),
        json!({"name": "feline"}),
    )
    .await;
    assert_eq!(query(&server, c).await, "feline gone");
    // The mistaken name starts to find the renamed tag: it is still kept as typed.
    patch(
        &server,
        &format!("/api/tags/{cat}"),
        json!({"name": "gone"}),
    )
    .await;
    assert_eq!(query(&server, c).await, "gone gone");
}

#[tokio::test]
async fn a_query_that_would_grow_too_long_is_left_as_it_was() {
    let server = TestServer::start().await;
    let cat = tag(&server, "c").await;
    let long = format!("c title:{}", "x".repeat(4096 - "c title:".len()));
    let c = smart(&server, "S", &long).await;
    patch(&server, &format!("/api/tags/{cat}"), json!({"name": "cat"})).await;
    assert_eq!(query(&server, c).await, long);
}

#[tokio::test]
async fn a_query_given_with_a_new_name_is_stored() {
    let server = TestServer::start().await;
    tag(&server, "cat").await;
    tag(&server, "dog").await;
    let c = smart(&server, "S", "cat").await;
    patch(
        &server,
        &format!("/api/collections/{c}"),
        json!({"name": "New", "query": "dog"}),
    )
    .await;
    assert_eq!(query(&server, c).await, "dog");
}

#[tokio::test]
async fn a_list_is_rewritten_whole_with_its_new_key_and_of_paths_too() {
    let server = TestServer::start().await;
    let (field, ids) = choice_field(&server, "mood", &["calm", "wild"]).await;
    let calm = tagged(&server, "calm", &[]).await;
    set(&server, calm, "mood", "calm").await;
    let a = folder(&server, "a", None).await;
    let b = folder(&server, "b", None).await;
    file(&server, a, calm).await;
    let other = tagged(&server, "other", &[]).await;
    file(&server, b, other).await;
    let c = smart(&server, "S", "mood:calm,wild").await;
    let e = smart(&server, "U", "in:a,B").await;
    patch(
        &server,
        &format!("/api/fields/{field}"),
        json!({"key": "feel", "rename_choices": [{"id": ids[1], "name": "so wild"}]}),
    )
    .await;
    assert_follows(
        read(&server, c).await,
        "(feel:calm or feel:\"so wild\")",
        &["calm"],
    );
    patch(
        &server,
        &format!("/api/collections/{b}"),
        json!({"name": "b,c"}),
    )
    .await;
    assert_follows(
        read(&server, e).await,
        "(in:a or in:\"b,c\")",
        &["calm", "other"],
    );
}

#[tokio::test]
async fn a_value_left_in_a_rewritten_list_is_quoted_when_it_needs_it_alone() {
    let server = TestServer::start().await;
    let (field, ids) = choice_field(&server, "mood", &["calm", ">x"]).await;
    let calm = tagged(&server, "calm", &[]).await;
    set(&server, calm, "mood", "calm").await;
    let other = tagged(&server, "other", &[]).await;
    set(&server, other, "mood", ">x").await;
    let a = folder(&server, "a", None).await;
    let b = folder(&server, "<b", None).await;
    file(&server, a, calm).await;
    file(&server, b, other).await;
    let c = smart(&server, "S", "mood:calm,>x").await;
    let d = smart(&server, "T", "in:a,<b").await;
    patch(
        &server,
        &format!("/api/fields/{field}"),
        json!({"rename_choices": [{"id": ids[0], "name": "very calm"}]}),
    )
    .await;
    assert_follows(
        read(&server, c).await,
        "(mood:\"very calm\" or mood:\">x\")",
        &["calm", "other"],
    );
    patch(
        &server,
        &format!("/api/collections/{a}"),
        json!({"name": "very a"}),
    )
    .await;
    assert_follows(
        read(&server, d).await,
        "(in:\"very a\" or in:\"<b\")",
        &["calm", "other"],
    );
}

#[tokio::test]
async fn a_rewrite_that_would_nest_too_deep_is_not_stored() {
    let server = TestServer::start().await;
    let (field, ids) = choice_field(&server, "mood", &["calm", "wild"]).await;
    let deep = format!("{}mood:calm,wild{}", "(".repeat(32), ")".repeat(32));
    let c = smart(&server, "S", &deep).await;
    patch(
        &server,
        &format!("/api/fields/{field}"),
        json!({"rename_choices": [{"id": ids[0], "name": "very calm"}]}),
    )
    .await;
    assert_eq!(query(&server, c).await, deep);
}

#[tokio::test]
async fn a_tag_renamed_to_one_of_its_own_aliases_is_followed() {
    let server = TestServer::start().await;
    let cat = tag(&server, "cat").await;
    patch(
        &server,
        &format!("/api/tags/{cat}"),
        json!({"add_aliases": ["kitty"]}),
    )
    .await;
    tagged(&server, "one", &["cat"]).await;
    let c = smart(&server, "S", "cat").await;
    patch(
        &server,
        &format!("/api/tags/{cat}"),
        json!({"name": "kitty"}),
    )
    .await;
    assert_follows(read(&server, c).await, "kitty", &["one"]);
}

#[tokio::test]
async fn a_choice_removed_in_the_request_that_renames_another_stays() {
    let server = TestServer::start().await;
    let (field, ids) = choice_field(&server, "mood", &["calm", "wild"]).await;
    let c = smart(&server, "S", "mood:calm or mood:wild").await;
    patch(
        &server,
        &format!("/api/fields/{field}"),
        json!({"remove_choices": [ids[1]], "rename_choices": [{"id": ids[0], "name": "serene"}]}),
    )
    .await;
    assert_eq!(query(&server, c).await, "mood:serene or mood:wild");
}

#[tokio::test]
async fn a_type_changed_in_the_request_that_renames_leaves_the_choices_named() {
    let server = TestServer::start().await;
    let (field, ids) = choice_field(&server, "mood", &["calm"]).await;
    let c = smart(&server, "S", "mood:calm").await;
    patch(
        &server,
        &format!("/api/fields/{field}"),
        json!({"key": "feel", "type": "text", "rename_choices": [{"id": ids[0], "name": "serene"}]}),
    )
    .await;
    assert_eq!(query(&server, c).await, "feel:calm");
}

async fn next_type(stream: &mut EventStream) -> String {
    stream.data().await["type"].as_str().unwrap().to_owned()
}

#[tokio::test]
async fn a_rewrite_is_announced_after_the_changes_own_notice_and_only_then() {
    let server = TestServer::start().await;
    let cat = tag(&server, "cat").await;
    let other = tag(&server, "other").await;
    let a = folder(&server, "a", None).await;
    let (field, ids) = choice_field(&server, "mood", &["calm"]).await;
    smart(&server, "S", "cat mood:calm in:a").await;
    let mut events = server.events(None).await;

    patch(
        &server,
        &format!("/api/tags/{cat}"),
        json!({"name": "feline"}),
    )
    .await;
    assert_eq!(next_type(&mut events).await, "tags_changed");
    assert_eq!(next_type(&mut events).await, "collections_changed");
    patch(
        &server,
        &format!("/api/tags/{other}"),
        json!({"name": "another"}),
    )
    .await;
    assert_eq!(next_type(&mut events).await, "tags_changed");
    patch(
        &server,
        &format!("/api/fields/{field}"),
        json!({"name": "Mood"}),
    )
    .await;
    assert_eq!(next_type(&mut events).await, "fields_changed");
    patch(
        &server,
        &format!("/api/fields/{field}"),
        json!({"rename_choices": [{"id": ids[0], "name": "serene"}]}),
    )
    .await;
    assert_eq!(next_type(&mut events).await, "fields_changed");
    assert_eq!(next_type(&mut events).await, "collections_changed");
    patch(
        &server,
        &format!("/api/collections/{a}"),
        json!({"name": "b"}),
    )
    .await;
    assert_eq!(next_type(&mut events).await, "collections_changed");
    events.quiet(&server).await;
}
