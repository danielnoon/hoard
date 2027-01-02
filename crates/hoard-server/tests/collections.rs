//! Collections over HTTP: the tree, filing and ordering items, a collection's grid, and
//! who may.

mod support;

use hoard_api::{ItemId, Role};
use hyper::Method;
use serde_json::{Value, json};
use support::{ItemSpec, Reply, TestServer};

fn assert_error(reply: &Reply, status: u16, code: &str) {
    assert_eq!(reply.status, status, "{reply:?}");
    assert_eq!(reply.json()["code"], code, "{reply:?}");
}

fn path(id: i64) -> String {
    format!("/api/collections/{id}")
}

fn items_path(id: i64) -> String {
    format!("/api/collections/{id}/items")
}

async fn post(server: &TestServer, body: Value) -> Reply {
    server.send(Method::POST, "/api/collections", body).await
}

/// Makes a regular collection as the owner and answers its ID.
async fn make(server: &TestServer, name: &str, parent: Option<i64>) -> i64 {
    let body = match parent {
        Some(parent) => json!({"name": name, "parent": parent}),
        None => json!({"name": name}),
    };
    let reply = post(server, body).await;
    assert_eq!(reply.status, 201, "{reply:?}");
    reply.json()["id"].as_i64().unwrap()
}

async fn make_smart(server: &TestServer, name: &str, parent: Option<i64>) -> i64 {
    let reply = post(
        server,
        json!({"name": name, "parent": parent, "smart": {"query": "title:cats", "sort": "title:asc"}}),
    )
    .await;
    assert_eq!(reply.status, 201, "{reply:?}");
    reply.json()["id"].as_i64().unwrap()
}

async fn collection(server: &TestServer, id: i64) -> Value {
    let reply = server.get(&path(id)).await;
    assert_eq!(reply.status, 200, "{reply:?}");
    reply.json()
}

async fn patch_items(server: &TestServer, id: i64, body: Value) -> Reply {
    server.send(Method::PATCH, &items_path(id), body).await
}

/// Files items as the owner, in the order given.
async fn file(server: &TestServer, id: i64, items: &[ItemId]) {
    let reply = patch_items(server, id, json!({"add": items})).await;
    assert_eq!(reply.status, 200, "{reply:?}");
}

fn names(range: &Value) -> Vec<&str> {
    range["collections"]
        .as_array()
        .unwrap()
        .iter()
        .map(|collection| collection["name"].as_str().unwrap())
        .collect()
}

async fn children(server: &TestServer, query: &str) -> Value {
    let reply = server.get(&format!("/api/collections{query}")).await;
    assert_eq!(reply.status, 200, "{reply:?}");
    reply.json()
}

fn titles(reply: &Reply) -> Vec<String> {
    assert_eq!(reply.status, 200, "{reply:?}");
    reply.json()["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|item| item["title"].as_str().unwrap().to_owned())
        .collect()
}

async fn grid(server: &TestServer, id: i64, query: &str) -> Vec<String> {
    titles(&server.get(&format!("{}{query}", items_path(id))).await)
}

async fn owner_sees_sensitive(server: &TestServer) {
    for (path, body) in [
        ("/api/users/1", json!({"sensitive_granted": true})),
        ("/api/me/device", json!({"shows_sensitive": true})),
    ] {
        let reply = server.send(Method::PATCH, path, body).await;
        assert_eq!(reply.status, 200, "{reply:?}");
    }
}

async fn item(server: &TestServer, title: &str, at: i64) -> ItemId {
    server.add_item(ItemSpec::titled(title).added_at(at)).await
}

/// Marks an item sensitive, after which the owner does not see it until they turn
/// sensitive items on.
async fn mark_sensitive(server: &TestServer, item: ItemId) {
    let reply = server
        .send(
            Method::PATCH,
            &format!("/api/items/{item}"),
            json!({"sensitive": true}),
        )
        .await;
    assert_eq!(reply.status, 204, "{reply:?}");
}

async fn changed_marks(server: &TestServer, item: ItemId) -> (Value, Value) {
    let item = server.get(&format!("/api/items/{item}")).await.json();
    (item["changed_at"].clone(), item["changed_by"].clone())
}

// Making and reading.

#[tokio::test]
async fn a_collection_is_made_at_the_top_level_or_inside_one_and_a_smart_one_keeps_its_query() {
    let server = TestServer::start().await;
    let reply = post(&server, json!({"name": "  Trips "})).await;
    assert_eq!(reply.status, 201, "{reply:?}");
    let trips = reply.json();
    assert_eq!(trips["name"], "Trips");
    assert_eq!(
        (
            trips["kind"].clone(),
            trips["parent"].clone(),
            trips["path"].clone(),
            trips["item_count"].clone(),
            trips["query"].clone(),
            trips["sort"].clone()
        ),
        (
            json!("regular"),
            Value::Null,
            json!([]),
            json!(0),
            Value::Null,
            Value::Null
        )
    );
    let id = trips["id"].as_i64().unwrap();
    let japan = make(&server, "Japan", Some(id)).await;
    let japan = collection(&server, japan).await;
    assert_eq!(japan["parent"], id);
    assert_eq!(japan["path"], json!([{"id": id, "name": "Trips"}]));

    let smart = make_smart(&server, "Cat pictures", Some(id)).await;
    let smart = collection(&server, smart).await;
    assert_eq!(
        (
            smart["kind"].clone(),
            smart["item_count"].clone(),
            smart["query"].clone(),
            smart["sort"].clone()
        ),
        (
            json!("smart"),
            json!(0),
            json!("title:cats"),
            json!("title:asc")
        )
    );
    // An empty query is stored; the sort is the default when left out.
    let reply = post(&server, json!({"name": "All", "smart": {"query": ""}})).await;
    assert_eq!(reply.status, 201, "{reply:?}");
    assert_eq!(reply.json()["query"], "");
    assert_eq!(reply.json()["sort"], Value::Null);
    assert_error(&server.get("/api/collections/999").await, 404, "not_found");
}

#[tokio::test]
async fn a_bad_new_collection_is_refused() {
    let server = TestServer::start().await;
    let regular = make(&server, "R", None).await;
    let smart = make_smart(&server, "S", None).await;
    make(&server, "Élan", None).await;
    for name in ["élan", " ÉLAN "] {
        assert_error(
            &post(&server, json!({"name": name})).await,
            409,
            "name_taken",
        );
    }
    // The same name is free in another parent.
    make(&server, "Élan", Some(regular)).await;
    assert_error(
        &post(&server, json!({"name": "ÉLAN", "parent": regular})).await,
        409,
        "name_taken",
    );
    let long = "x".repeat(129);
    for body in [
        json!({"name": ""}),
        json!({"name": "  "}),
        json!({"name": long}),
        json!({"name": "a\nb"}),
        json!({"name": "c", "parent": 999}),
        json!({"name": "c", "parent": smart}),
        json!({"name": "c", "smart": {}}),
        json!({"name": "c", "colour": 1}),
        json!({"name": "c", "smart": {"query": "x", "extra": 1}}),
    ] {
        assert_error(&post(&server, body.clone()).await, 400, "invalid_request");
    }
}

#[tokio::test]
async fn collections_are_listed_in_their_manual_order_with_a_snapshot() {
    let server = TestServer::start().await;
    let b = make(&server, "b", None).await;
    make(&server, "a", None).await;
    let smart = make_smart(&server, "c", None).await;
    let inner = make(&server, "inner", Some(b)).await;
    let first = children(&server, "?limit=2").await;
    assert_eq!(
        (names(&first), first["total"].clone()),
        (vec!["b", "a"], json!(3))
    );
    assert_eq!(first["until"], smart);
    assert_eq!(first["offset"], 0);
    let kinds: Vec<_> = first["collections"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| (c["kind"].clone(), c["item_count"].clone()))
        .collect();
    assert_eq!(
        kinds,
        [(json!("regular"), json!(0)), (json!("regular"), json!(0))]
    );

    // Made after the first range: left out of the later range and the total.
    make(&server, "d", None).await;
    let later = children(&server, &format!("?offset=2&until={}", first["until"])).await;
    assert_eq!(
        (names(&later), later["total"].clone()),
        (vec!["c"], json!(3))
    );
    assert_eq!(later["collections"][0]["kind"], "smart");
    assert_eq!(later["collections"][0]["item_count"], 0);
    assert_eq!(children(&server, "").await["total"], 4);

    let under = children(&server, &format!("?parent={b}")).await;
    assert_eq!(
        (names(&under), under["until"].clone()),
        (vec!["inner"], json!(inner))
    );
    let none = children(&server, &format!("?parent={smart}")).await;
    assert_eq!(
        (none["total"].clone(), none["until"].clone()),
        (json!(0), Value::Null)
    );
    assert_error(
        &server.get("/api/collections?parent=999").await,
        404,
        "not_found",
    );
    for query in ["limit=0", "limit=501", "colour=red"] {
        assert_error(
            &server.get(&format!("/api/collections?{query}")).await,
            400,
            "invalid_request",
        );
    }
}

#[tokio::test]
async fn a_collections_count_covers_its_subtree_without_trashed_or_unseen_items() {
    let server = TestServer::start().await;
    let top = make(&server, "Top", None).await;
    let sub = make(&server, "Sub", Some(top)).await;
    make_smart(&server, "Smart", Some(top)).await;
    let both = item(&server, "both", 1).await;
    let plain = item(&server, "plain", 2).await;
    let trashed = server
        .add_item(ItemSpec::titled("trashed").trashed_at(9))
        .await;
    let hidden = item(&server, "hidden", 3).await;
    file(&server, top, &[both, hidden]).await;
    file(&server, sub, &[both, plain, trashed]).await;
    mark_sensitive(&server, hidden).await;

    // The owner does not see sensitive items until they turn them on.
    assert_eq!(collection(&server, top).await["item_count"], 2);
    assert_eq!(collection(&server, sub).await["item_count"], 2);
    let listed = children(&server, &format!("?parent={top}")).await;
    assert_eq!(listed["collections"][0]["item_count"], 2);
    owner_sees_sensitive(&server).await;
    assert_eq!(collection(&server, top).await["item_count"], 3);
    assert_eq!(collection(&server, sub).await["item_count"], 2);
    assert_eq!(
        children(&server, "").await["collections"][0]["item_count"],
        3
    );
}

// Filing items.

#[tokio::test]
async fn items_are_added_removed_and_moved_in_one_change_and_the_item_lists_its_collections() {
    let server = TestServer::start().await;
    let c = make(&server, "Zeta", None).await;
    let other = make(&server, "alpha", None).await;
    let ids = [
        item(&server, "a", 10).await,
        item(&server, "b", 20).await,
        item(&server, "c", 30).await,
        item(&server, "d", 40).await,
    ];
    let [a, b, cc, d] = ids;
    // The order given, not the order added.
    file(&server, c, &[cc, a, d]).await;
    assert_eq!(grid(&server, c, "").await, ["c", "a", "d"]);
    // Adding what is there, and removing what is not, change nothing; repeats count once.
    let reply = patch_items(
        &server,
        c,
        json!({"add": [a, b, b], "remove": [d, d, ItemId::new_v7(1, [0; 10])]}),
    )
    .await;
    // An item that is no item makes the whole change invalid.
    assert_error(&reply, 400, "invalid_request");
    assert_eq!(grid(&server, c, "").await, ["c", "a", "d"]);
    let reply = patch_items(&server, c, json!({"add": [a, b, b], "remove": [d, d]})).await;
    assert_eq!(reply.status, 200, "{reply:?}");
    assert_eq!(grid(&server, c, "").await, ["c", "a", "b"]);
    // Move before another, then to the end.
    let reply = patch_items(&server, c, json!({"move": {"items": [b, cc], "before": a}})).await;
    assert_eq!(reply.status, 200, "{reply:?}");
    assert_eq!(grid(&server, c, "").await, ["b", "c", "a"]);
    let reply = patch_items(&server, c, json!({"move": {"items": [b], "before": null}})).await;
    assert_eq!(reply.status, 200, "{reply:?}");
    assert_eq!(grid(&server, c, "").await, ["c", "a", "b"]);
    // One change: remove, then add, then move.
    let reply = patch_items(
        &server,
        c,
        json!({"remove": [cc], "add": [d], "move": {"items": [d], "before": a}}),
    )
    .await;
    assert_eq!(reply.status, 200, "{reply:?}");
    assert_eq!(grid(&server, c, "").await, ["d", "a", "b"]);

    // The item lists the regular collections it is in, by lowercase name.
    file(&server, other, &[a]).await;
    let listed = server.get(&format!("/api/items/{a}")).await.json();
    assert_eq!(
        listed["collections"],
        json!([{"id": other, "name": "alpha", "path": []}, {"id": c, "name": "Zeta", "path": []}])
    );
    let listed = server.get(&format!("/api/items/{cc}")).await.json();
    assert_eq!(listed["collections"], json!([]));
}

#[tokio::test]
async fn a_change_with_one_bad_part_applies_none_of_it() {
    let server = TestServer::start().await;
    let c = make(&server, "C", None).await;
    let smart = make_smart(&server, "S", None).await;
    let [x, y, z] = [
        item(&server, "x", 1).await,
        item(&server, "y", 2).await,
        item(&server, "z", 3).await,
    ];
    file(&server, c, &[x, y]).await;
    for body in [
        // Moving what is not in it, or before what is not in it or is moved itself.
        json!({"add": [z], "move": {"items": [x, z, ItemId::new_v7(1, [0; 10])]}}),
        json!({"add": [z], "move": {"items": [x], "before": ItemId::new_v7(1, [0; 10])}}),
        json!({"remove": [x], "move": {"items": [x, y], "before": y}}),
        json!({"add": [z], "move": {"items": [y], "before": null, "extra": 1}}),
        json!({"add": ["not an id"]}),
        json!({"colour": 1}),
    ] {
        assert_error(&patch_items(&server, c, body).await, 400, "invalid_request");
        assert_eq!(grid(&server, c, "").await, ["x", "y"]);
    }
    // Moving an item that is in a collection but not this one.
    let other = make(&server, "Other", None).await;
    file(&server, other, &[z]).await;
    let body = json!({"move": {"items": [z]}});
    assert_error(&patch_items(&server, c, body).await, 400, "invalid_request");
    assert_error(
        &patch_items(&server, smart, json!({"add": [x]})).await,
        400,
        "invalid_request",
    );
    assert_error(
        &patch_items(&server, 999, json!({"add": [x]})).await,
        404,
        "not_found",
    );
}

#[tokio::test]
async fn an_item_the_caller_does_not_see_is_as_no_item() {
    let server = TestServer::start().await;
    let editor = server.pair("Ed", Role::Editor).await;
    let c = make(&server, "C", None).await;
    let hidden = server.add_item(ItemSpec::titled("h").sensitive()).await;
    let trashed = server.add_item(ItemSpec::titled("t").trashed_at(5)).await;
    let editor_device = server.device(&editor);
    let add = |item: ItemId| Some(json!({"add": [item]}));
    let reply = editor_device
        .send(Method::PATCH, &items_path(c), add(hidden))
        .await;
    assert_error(&reply, 400, "invalid_request");
    let reply = editor_device
        .send(Method::PATCH, &items_path(c), add(trashed))
        .await;
    assert_eq!(reply.status, 200, "{reply:?}");
    assert_eq!(grid(&server, c, "").await, Vec::<String>::new());
    // The owner, who sees sensitive items once they turn them on, may file it.
    let reply = patch_items(&server, c, json!({"add": [hidden]})).await;
    assert_error(&reply, 400, "invalid_request");
    owner_sees_sensitive(&server).await;
    file(&server, c, &[hidden]).await;
    assert_eq!(grid(&server, c, "").await, ["h"]);
}

#[tokio::test]
async fn adding_and_removing_set_the_changed_date_and_moving_and_no_change_do_not() {
    let server = TestServer::start().await;
    let editor = server.pair("Ed", Role::Editor).await;
    let editor = server.device(&editor);
    let c = make(&server, "C", None).await;
    let [x, y] = [item(&server, "x", 1).await, item(&server, "y", 2).await];
    let before = changed_marks(&server, x).await;
    let reply = editor
        .send(Method::PATCH, &items_path(c), Some(json!({"add": [x, y]})))
        .await;
    assert_eq!(reply.status, 200, "{reply:?}");
    let after = changed_marks(&server, x).await;
    assert_ne!(before.1, after.1);
    assert_eq!(after.1, 2);
    // Moving leaves them; so does a request that changes nothing.
    let reply = patch_items(&server, c, json!({"move": {"items": [y], "before": x}})).await;
    assert_eq!(reply.status, 200, "{reply:?}");
    let reply = patch_items(&server, c, json!({"add": [x], "remove": []})).await;
    assert_eq!(reply.status, 200, "{reply:?}");
    assert_eq!(changed_marks(&server, x).await, after);
    // Removing sets them again, by the owner this time.
    let reply = patch_items(&server, c, json!({"remove": [x]})).await;
    assert_eq!(reply.status, 200, "{reply:?}");
    assert_ne!(changed_marks(&server, x).await.1, after.1);
}

#[tokio::test]
async fn filing_and_moving_are_announced_and_a_change_that_changes_nothing_is_not() {
    let server = TestServer::start().await;
    let editor = server.pair("Ed", Role::Editor).await;
    let c = make(&server, "C", None).await;
    let [x, y] = [item(&server, "x", 1).await, item(&server, "y", 2).await];
    let trashed = server.add_item(ItemSpec::titled("t").trashed_at(5)).await;
    let elsewhere = item(&server, "e", 3).await;
    let mut owner = server.events(None).await;
    let as_editor = |body: Value| {
        let editor = server.device(&editor);
        let path = items_path(c);
        async move {
            let reply = editor.send(Method::PATCH, &path, Some(body)).await;
            assert_eq!(reply.status, 200, "{reply:?}");
        }
    };
    let notice = |items: &[ItemId], places: Value| {
        json!({
            "type": "items_changed",
            "items": items.iter().map(ToString::to_string).collect::<Vec<_>>(),
            "places": places,
            "device": editor.device.id,
        })
    };
    // Filing: the places of the items, from the union of theirs.
    as_editor(json!({"add": [x, y, trashed]})).await;
    assert_eq!(
        owner.data().await,
        notice(&[x, y, trashed], json!(["all", "inbox", "trash"]))
    );
    // Nothing differs: nothing is sent.
    as_editor(json!({"add": [x], "remove": [elsewhere]})).await;
    as_editor(json!({"move": {"items": [x, y], "before": trashed}})).await;
    // Moving is announced for the moved items alone.
    as_editor(json!({"move": {"items": [y], "before": x}})).await;
    assert_eq!(owner.data().await, notice(&[y], json!(["all", "inbox"])));
    as_editor(json!({"remove": [x]})).await;
    assert_eq!(owner.data().await, notice(&[x], json!(["all", "inbox"])));
    owner.quiet(&server).await;
}

#[tokio::test]
async fn filing_sensitive_and_ordinary_items_together_is_two_notices_and_the_sensitive_goes_to_those_who_see_them()
 {
    let server = TestServer::start().await;
    let editor = server.pair("Ed", Role::Editor).await;
    let c = make(&server, "C", None).await;
    let plain = item(&server, "p", 1).await;
    let hidden = server.add_item(ItemSpec::titled("h").sensitive()).await;
    owner_sees_sensitive(&server).await;
    // The editor does not see sensitive items; the owner does.
    let mut owner = server.events(None).await;
    let mut ed = server.device(&editor).events(None).await;
    let reply = patch_items(&server, c, json!({"add": [hidden, plain]})).await;
    assert_eq!(reply.status, 200, "{reply:?}");
    let first = owner.data().await;
    let second = owner.data().await;
    assert_eq!(first["items"], json!([plain.to_string()]));
    assert_eq!(second["items"], json!([hidden.to_string()]));
    assert_eq!(ed.data().await["items"], json!([plain.to_string()]));
    ed.quiet(&server).await;
}

// A collection's grid.

#[tokio::test]
async fn a_collections_grid_is_in_its_own_order_or_by_when_added_with_a_snapshot() {
    let server = TestServer::start().await;
    let c = make(&server, "C", None).await;
    let inner = make(&server, "Inner", Some(c)).await;
    let [a, b, cc, d, e] = [
        item(&server, "a", 10).await,
        item(&server, "b", 20).await,
        item(&server, "c", 30).await,
        item(&server, "d", 40).await,
        item(&server, "e", 50).await,
    ];
    let hidden = item(&server, "h", 60).await;
    let trashed = item(&server, "t", 70).await;
    file(&server, c, &[cc, a, e, hidden, trashed]).await;
    file(&server, inner, &[b, d]).await;
    mark_sensitive(&server, hidden).await;
    let reply = server
        .send(
            Method::PATCH,
            &format!("/api/items/{trashed}"),
            json!({"trashed": true}),
        )
        .await;
    assert_eq!(reply.status, 204, "{reply:?}");

    let reply = server.get(&items_path(c)).await;
    assert_eq!(titles(&reply), ["c", "a", "e"]);
    let body = reply.json();
    assert_eq!(
        (body["sort"].clone(), body["default_sort"].clone()),
        (json!("collection"), json!("collection"))
    );
    assert_eq!(body["total"], 3);
    let positions: Vec<i64> = body["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|item| item["sort_value"].as_i64().unwrap())
        .collect();
    assert!(
        positions.windows(2).all(|pair| pair[0] < pair[1]),
        "{positions:?}"
    );
    assert_eq!(body["until"], positions[2]);
    assert_eq!(grid(&server, c, "?sort=collection").await, ["c", "a", "e"]);
    assert_eq!(grid(&server, c, "?sort=added:desc").await, ["e", "c", "a"]);
    assert_eq!(
        grid(&server, c, "?sort=added:asc&limit=1&offset=1").await,
        ["c"]
    );
    // The collection itself, not what is beneath it.
    assert_eq!(grid(&server, inner, "").await, ["b", "d"]);

    // Filed after the first range: left out of the range and the total.
    let until = body["until"].clone();
    let later = item(&server, "later", 80).await;
    file(&server, c, &[later]).await;
    let kept = server
        .get(&format!("{}?until={until}", items_path(c)))
        .await
        .json();
    assert_eq!(kept["total"], 3);
    assert_eq!(server.get(&items_path(c)).await.json()["total"], 4);
    assert_eq!(
        titles(
            &server
                .get(&format!("{}?until={until}&offset=1", items_path(c)))
                .await
        ),
        ["a", "e"]
    );
    // Moved to the end later: it is after the snapshot too.
    let reply = patch_items(&server, c, json!({"move": {"items": [cc]}})).await;
    assert_eq!(reply.status, 200, "{reply:?}");
    assert_eq!(
        titles(
            &server
                .get(&format!("{}?until={until}", items_path(c)))
                .await
        ),
        ["a", "e"]
    );

    // Sensitive items are left out until the caller sees them.
    owner_sees_sensitive(&server).await;
    assert_eq!(grid(&server, c, "").await, ["a", "e", "h", "later", "c"]);
}

#[tokio::test]
async fn a_collections_grid_refuses_what_it_cannot_serve() {
    let server = TestServer::start().await;
    let c = make(&server, "C", None).await;
    let smart = make_smart(&server, "S", None).await;
    assert_error(&server.get(&items_path(999)).await, 404, "not_found");
    assert_eq!(
        server.get(&items_path(999)).await.json()["message"],
        "no such collection"
    );
    assert_error(
        &server
            .get(&format!("{}?sort=collection", items_path(smart)))
            .await,
        400,
        "invalid_request",
    );
    for query in [
        "limit=0",
        "sort=trashed:desc",
        "sort=random",
        "sort=nope:asc",
        "order=collection",
        "colour=red",
    ] {
        assert_error(
            &server.get(&format!("{}?{query}", items_path(c))).await,
            400,
            "invalid_request",
        );
    }
    // Another place does not offer the collection's order.
    assert_error(
        &server.get("/api/places/all/items?sort=collection").await,
        400,
        "invalid_request",
    );
}

// Changing and deleting a collection.

#[tokio::test]
async fn a_collection_is_renamed_moved_and_reordered_in_one_change() {
    let server = TestServer::start().await;
    let a = make(&server, "A", None).await;
    let b = make(&server, "B", None).await;
    let c = make(&server, "C", Some(a)).await;
    let d = make(&server, "D", Some(b)).await;
    let reply = server
        .send(Method::PATCH, &path(c), json!({"name": "Cee", "parent": b}))
        .await;
    assert_eq!(reply.status, 200, "{reply:?}");
    let changed = reply.json();
    assert_eq!(changed["name"], "Cee");
    assert_eq!(changed["parent"], b);
    assert_eq!(changed["path"], json!([{"id": b, "name": "B"}]));
    assert_eq!(
        names(&children(&server, &format!("?parent={b}")).await),
        ["D", "Cee"]
    );

    // Absent keeps it where it is; `before` reorders; null is the end.
    let reply = server
        .send(Method::PATCH, &path(c), json!({"before": d}))
        .await;
    assert_eq!(reply.status, 200, "{reply:?}");
    assert_eq!(
        names(&children(&server, &format!("?parent={b}")).await),
        ["Cee", "D"]
    );
    let reply = server
        .send(Method::PATCH, &path(c), json!({"before": null}))
        .await;
    assert_eq!(reply.json()["name"], "Cee");
    assert_eq!(
        names(&children(&server, &format!("?parent={b}")).await),
        ["D", "Cee"]
    );
    // Move and place in one change; null moves to the top level.
    let reply = server
        .send(
            Method::PATCH,
            &path(c),
            json!({"parent": null, "before": a}),
        )
        .await;
    assert_eq!(reply.json()["parent"], Value::Null);
    assert_eq!(names(&children(&server, "").await), ["Cee", "A", "B"]);
    let reply = server.send(Method::PATCH, &path(c), json!({})).await;
    assert_eq!(reply.status, 200, "{reply:?}");
    assert_eq!(names(&children(&server, "").await), ["Cee", "A", "B"]);
}

#[tokio::test]
async fn a_smart_collections_query_and_sort_change_and_a_regular_ones_cannot() {
    let server = TestServer::start().await;
    let regular = make(&server, "R", None).await;
    let smart = make_smart(&server, "S", None).await;
    let reply = server
        .send(
            Method::PATCH,
            &path(smart),
            json!({"query": "title:dogs", "sort": null}),
        )
        .await;
    assert_eq!(reply.status, 200, "{reply:?}");
    assert_eq!(
        (reply.json()["query"].clone(), reply.json()["sort"].clone()),
        (json!("title:dogs"), Value::Null)
    );
    let reply = server
        .send(Method::PATCH, &path(smart), json!({"sort": "added:asc"}))
        .await;
    assert_eq!(reply.json()["sort"], "added:asc");
    assert_eq!(reply.json()["query"], "title:dogs");
    for body in [
        json!({"query": "x"}),
        json!({"sort": null}),
        json!({"sort": "x"}),
    ] {
        let reply = server.send(Method::PATCH, &path(regular), body).await;
        assert_error(&reply, 400, "invalid_request");
    }
}

#[tokio::test]
async fn a_change_that_cannot_apply_in_full_applies_none_of_it() {
    let server = TestServer::start().await;
    let a = make(&server, "A", None).await;
    let b = make(&server, "B", Some(a)).await;
    let smart = make_smart(&server, "S", None).await;
    make(&server, "Taken", None).await;
    let sibling = make(&server, "Sibling", Some(a)).await;
    for (body, status, code) in [
        (json!({"name": "TAKEN"}), 409, "name_taken"),
        (json!({"name": "New", "parent": b}), 400, "invalid_request"),
        (json!({"name": "New", "parent": a}), 400, "invalid_request"),
        (
            json!({"name": "New", "parent": 999}),
            400,
            "invalid_request",
        ),
        (
            json!({"name": "New", "parent": smart}),
            400,
            "invalid_request",
        ),
        (json!({"name": "New", "before": b}), 400, "invalid_request"),
        (
            json!({"name": "New", "before": 999}),
            400,
            "invalid_request",
        ),
        (json!({"name": "New", "query": "x"}), 400, "invalid_request"),
        (json!({"name": " "}), 400, "invalid_request"),
        (json!({"parent": "x"}), 400, "invalid_request"),
        (json!({"colour": 1}), 400, "invalid_request"),
    ] {
        let reply = server.send(Method::PATCH, &path(a), body).await;
        assert_error(&reply, status, code);
    }
    // A move to a parent where the name is taken.
    let reply = server
        .send(
            Method::PATCH,
            &path(sibling),
            json!({"name": "B", "parent": null, "before": a}),
        )
        .await;
    assert_eq!(reply.status, 200, "{reply:?}");
    let reply = server
        .send(Method::PATCH, &path(b), json!({"parent": null}))
        .await;
    assert_error(&reply, 409, "name_taken");
    let unchanged = collection(&server, a).await;
    assert_eq!(
        (unchanged["name"].clone(), unchanged["parent"].clone()),
        (json!("A"), Value::Null)
    );
    assert_eq!(collection(&server, b).await["parent"], a);
    let reply = server
        .send(Method::PATCH, &path(999), json!({"name": "x"}))
        .await;
    assert_error(&reply, 404, "not_found");
}

#[tokio::test]
async fn deleting_a_collection_deletes_those_beneath_it_and_keeps_the_items() {
    let server = TestServer::start().await;
    let a = make(&server, "A", None).await;
    let b = make(&server, "B", Some(a)).await;
    let other = make(&server, "Other", None).await;
    let x = item(&server, "x", 1).await;
    let y = item(&server, "y", 2).await;
    file(&server, a, &[x]).await;
    file(&server, b, &[x, y]).await;
    file(&server, other, &[x]).await;
    let marks = changed_marks(&server, x).await;

    let reply = server.request(Method::DELETE, &path(a)).await;
    assert_eq!(reply.status, 204, "{reply:?}");
    for gone in [a, b] {
        assert_error(&server.get(&path(gone)).await, 404, "not_found");
        assert_error(&server.get(&items_path(gone)).await, 404, "not_found");
    }
    assert_eq!(grid(&server, other, "").await, ["x"]);
    assert_eq!(server.get(&format!("/api/items/{y}")).await.status, 200);
    let listed = server.get(&format!("/api/items/{x}")).await.json();
    assert_eq!(
        listed["collections"],
        json!([{"id": other, "name": "Other", "path": []}])
    );
    assert_eq!(changed_marks(&server, x).await, marks);
    // Its name is free again, and it is not given its ID again.
    let again = make(&server, "A", None).await;
    assert!(again > b);
    assert_error(
        &server.request(Method::DELETE, &path(a)).await,
        404,
        "not_found",
    );
}

// Who may.

struct Operations {
    reads: Vec<String>,
    /// Method, path, body, and the lowest role that may.
    writes: Vec<(Method, String, Value, Role)>,
}

fn operations(c: i64, x: ItemId) -> Operations {
    Operations {
        reads: vec!["/api/collections".to_owned(), path(c), items_path(c)],
        writes: vec![
            (
                Method::POST,
                "/api/collections".to_owned(),
                json!({"name": "New"}),
                Role::Editor,
            ),
            (
                Method::PATCH,
                items_path(c),
                json!({"add": [x]}),
                Role::Editor,
            ),
            (
                Method::PATCH,
                path(c),
                json!({"name": "Renamed"}),
                Role::Editor,
            ),
            (Method::DELETE, path(c), Value::Null, Role::Editor),
        ],
    }
}

#[tokio::test]
async fn capabilities_are_required() {
    let server = TestServer::start().await;
    let viewer = server.pair("Vi", Role::Viewer).await;
    let editor = server.pair("Ed", Role::Editor).await;
    let c = make(&server, "C", None).await;
    let x = item(&server, "x", 1).await;
    let nobody = server.network(None);
    let viewer = server.device(&viewer);
    let editor = server.device(&editor);
    let operations = operations(c, x);
    let body = |body: &Value| (!body.is_null()).then(|| body.clone());

    for path in &operations.reads {
        assert_eq!(nobody.get(path).await.status, 401, "{path}");
        assert_eq!(viewer.get(path).await.status, 200, "{path}");
        assert_eq!(editor.get(path).await.status, 200, "{path}");
    }
    for (method, path, json, _) in &operations.writes {
        let reply = nobody.send(method.clone(), path, body(json)).await;
        assert_eq!(reply.status, 401, "{method} {path}: {reply:?}");
        let reply = viewer.send(method.clone(), path, body(json)).await;
        assert_error(&reply, 403, "forbidden");
    }
    // An editor may make, file, rename, move and delete.
    for (method, path, json, _) in &operations.writes {
        let reply = editor.send(method.clone(), path, body(json)).await;
        assert!(
            reply.status == 200 || reply.status == 201 || reply.status == 204,
            "{method} {path}: {reply:?}"
        );
    }
    assert_error(&server.get(&path(c)).await, 404, "not_found");
}

#[tokio::test]
async fn the_capabilities_are_split_as_the_design_has_them() {
    let server = TestServer::start().await;
    let editor = server.pair("Ed", Role::Editor).await;
    let c = make(&server, "C", None).await;
    let x = item(&server, "x", 1).await;
    // Only `edit_items` files, so a role with it and not `arrange_collections` is not
    // among the roles; an editor has both, a viewer neither.
    let me = server.device(&editor).get("/api/me").await.json();
    let capabilities = me["capabilities"].as_array().unwrap();
    for capability in [
        "view",
        "edit_items",
        "create_tags_and_collections",
        "arrange_collections",
    ] {
        assert!(
            capabilities.contains(&json!(capability)),
            "{capability}: {me}"
        );
    }
    let admin = server.get("/api/me").await.json();
    assert!(
        admin["capabilities"]
            .as_array()
            .unwrap()
            .contains(&json!("arrange_collections"))
    );
    let viewer = server.pair("Vi", Role::Viewer).await;
    let me = server.device(&viewer).get("/api/me").await.json();
    assert!(
        !me["capabilities"]
            .as_array()
            .unwrap()
            .contains(&json!("arrange_collections"))
    );
    let reply = patch_items(&server, c, json!({"add": [x]})).await;
    assert_eq!(reply.status, 200, "{reply:?}");
}

#[tokio::test]
async fn a_renumber_does_not_push_unmoved_items_out_of_a_snapshot() {
    let server = TestServer::start().await;
    let c = make(&server, "C", None).await;
    let [a, b, x, y] = [
        item(&server, "a", 1).await,
        item(&server, "b", 2).await,
        item(&server, "x", 3).await,
        item(&server, "y", 4).await,
    ];
    file(&server, c, &[a, b, x]).await;
    for (moved, before) in [(x, a), (b, a)] {
        let body = json!({"move": {"items": [moved], "before": before}});
        assert_eq!(patch_items(&server, c, body).await.status, 200);
    }
    file(&server, c, &[y]).await;
    let first = server.get(&items_path(c)).await;
    assert_eq!(titles(&first), ["x", "b", "a", "y"]);
    let until = first.json()["until"].clone();
    // Swap a and b until the gap between them is used up and a renumber happens.
    for round in 0..30 {
        let (moved, before) = if round % 2 == 0 { (a, b) } else { (b, a) };
        let body = json!({"move": {"items": [moved], "before": before}});
        assert_eq!(patch_items(&server, c, body).await.status, 200);
        let reply = server
            .get(&format!("{}?until={until}", items_path(c)))
            .await;
        assert!(titles(&reply).contains(&"y".to_owned()), "round {round}");
        assert_eq!(reply.json()["total"], 4, "round {round}");
    }
}

#[tokio::test]
async fn a_deep_tree_is_deleted() {
    let server = TestServer::start().await;
    let top = make(&server, "top", None).await;
    let mut parent = top;
    for n in 0..1100 {
        parent = make(&server, &format!("c{n}"), Some(parent)).await;
    }
    let reply = server.request(Method::DELETE, &path(top)).await;
    assert_eq!(reply.status, 204, "{reply:?}");
    assert_error(&server.get(&path(parent)).await, 404, "not_found");
}

// Smart collections.

/// 2026-01-01T00:00:00Z.
const JAN: i64 = 1_767_225_600_000;

async fn tag(server: &TestServer, item: ItemId, name: &str) {
    let reply = server
        .send(
            Method::PATCH,
            &format!("/api/items/{item}/tags"),
            json!({"add": [name]}),
        )
        .await;
    assert_eq!(reply.status, 200, "{reply:?}");
}

async fn make_smart_with(server: &TestServer, name: &str, query: &str) -> i64 {
    let reply = post(server, json!({"name": name, "smart": {"query": query}})).await;
    assert_eq!(reply.status, 201, "{reply:?}");
    reply.json()["id"].as_i64().unwrap()
}

#[tokio::test]
async fn a_smart_collections_items_and_count_are_its_querys_matches() {
    let server = TestServer::start().await;
    let a = server.add_item(ItemSpec::titled("a").added_at(10)).await;
    let b = server.add_item(ItemSpec::titled("b").added_at(20)).await;
    let c = server.add_item(ItemSpec::titled("c").added_at(30)).await;
    tag(&server, a, "cat").await;
    tag(&server, b, "cat").await;
    tag(&server, c, "dog").await;
    let reply = server
        .send(
            Method::PATCH,
            &format!("/api/items/{b}"),
            json!({"sensitive": true}),
        )
        .await;
    assert_eq!(reply.status, 204, "{reply:?}");
    let cats = make_smart_with(&server, "Cats", "cat").await;

    let reply = server.get(&items_path(cats)).await;
    assert_eq!(titles(&reply), ["a"]);
    let range = reply.json();
    assert_eq!(
        (
            range["total"].clone(),
            range["until"].clone(),
            range["sort"].clone()
        ),
        (json!(1), json!(10), json!("added:desc"))
    );
    assert_eq!(range["default_sort"], "added:desc");
    assert_eq!(collection(&server, cats).await["item_count"], 1);
    assert_eq!(
        children(&server, "").await["collections"][0]["item_count"],
        1
    );

    owner_sees_sensitive(&server).await;
    assert_eq!(grid(&server, cats, "").await, ["b", "a"]);
    assert_eq!(grid(&server, cats, "?sort=added:asc").await, ["a", "b"]);
    assert_eq!(grid(&server, cats, "?offset=1&limit=1").await, ["a"]);
    assert_eq!(collection(&server, cats).await["item_count"], 2);
    assert_eq!(
        children(&server, "").await["collections"][0]["item_count"],
        2
    );

    // A stored query's dates are read in the time zone the request gives.
    server
        .add_item(ItemSpec::titled("late").added_at(JAN + 31 * 86_400_000 - 30 * 60_000))
        .await;
    let february = make_smart_with(&server, "February", "added:2026-02").await;
    assert!(grid(&server, february, "").await.is_empty());
    assert_eq!(grid(&server, february, "?utc_offset=60").await, ["late"]);
}

#[tokio::test]
async fn a_smart_collections_range_says_the_query_it_was_read_by_and_no_other_range_does() {
    let server = TestServer::start().await;
    let item = server.add_item(ItemSpec::titled("a").added_at(10)).await;
    tag(&server, item, "cat").await;
    let tag_id = server.get(&format!("/api/items/{item}")).await.json()["tags"][0]["id"]
        .as_i64()
        .unwrap();
    let cats = make_smart_with(&server, "Cats", "cat").await;
    let none = make_smart_with(&server, "None", "title:absent").await;
    let regular = make(&server, "Regular", None).await;
    file(&server, regular, &[item]).await;

    for (id, total, query) in [(cats, 1, "cat"), (none, 0, "title:absent")] {
        let range = server.get(&items_path(id)).await.json();
        assert_eq!(
            (&range["total"], &range["query"]),
            (&json!(total), &json!(query))
        );
    }
    for path in [
        items_path(regular),
        "/api/places/all/items".to_owned(),
        format!("/api/tags/{tag_id}/items"),
        "/api/search?q=cat".to_owned(),
    ] {
        let range = server.get(&path).await;
        assert_eq!(range.status, 200, "{range:?}");
        let range = range.json();
        assert_eq!(range["total"], 1, "{path}");
        assert!(range.get("query").is_none(), "{path}: {range}");
    }
}

#[tokio::test]
async fn a_smart_collection_whose_query_has_mistakes_now_answers_them() {
    let server = TestServer::start().await;
    let item = server.add_item(ItemSpec::titled("a")).await;
    tag(&server, item, "cat").await;
    let cats = make_smart_with(&server, "Cats", "cat").await;
    let tag_id = server.get(&format!("/api/items/{item}")).await.json()["tags"][0]["id"]
        .as_i64()
        .unwrap();
    let reply = server
        .request(Method::DELETE, &format!("/api/tags/{tag_id}"))
        .await;
    assert_eq!(reply.status, 204, "{reply:?}");

    let reply = server.get(&items_path(cats)).await;
    assert_error(&reply, 400, "invalid_query");
    assert_eq!(
        reply.json()["mistakes"],
        json!([{"start": 0, "end": 3, "reason": "no_such_tag", "unfinished": false}])
    );
    assert_eq!(collection(&server, cats).await["item_count"], Value::Null);
    assert_eq!(
        children(&server, "").await["collections"][0]["item_count"],
        Value::Null
    );
}

#[tokio::test]
async fn a_smart_collections_query_is_checked_when_it_is_made_or_changed() {
    let server = TestServer::start().await;
    let reply = post(
        &server,
        json!({"name": "Ghosts", "smart": {"query": "title:x ghost"}}),
    )
    .await;
    assert_error(&reply, 400, "invalid_query");
    assert_eq!(
        reply.json()["mistakes"],
        json!([{"start": 8, "end": 13, "reason": "no_such_tag", "unfinished": false}])
    );
    assert_eq!(children(&server, "").await["total"], 0);

    let smart = make_smart_with(&server, "S", "title:x").await;
    let reply = server
        .send(Method::PATCH, &path(smart), json!({"query": "(title:y"}))
        .await;
    assert_error(&reply, 400, "invalid_query");
    assert_eq!(reply.json()["mistakes"][0]["reason"], "unclosed_group");
    assert_eq!(collection(&server, smart).await["query"], "title:x");
}

#[tokio::test]
async fn a_collections_name_may_not_hold_a_slash() {
    let server = TestServer::start().await;
    assert_error(
        &post(&server, json!({"name": "Reference/Anatomy"})).await,
        400,
        "invalid_request",
    );
    let c = make(&server, "Reference", None).await;
    let reply = server
        .send(Method::PATCH, &path(c), json!({"name": "a/b"}))
        .await;
    assert_error(&reply, 400, "invalid_request");
    assert_eq!(collection(&server, c).await["name"], "Reference");
}

#[tokio::test]
async fn an_older_item_filed_after_a_first_range_is_inside_its_added_order_snapshot() {
    let server = TestServer::start().await;
    let c = make(&server, "C", None).await;
    let old = item(&server, "old", 10).await;
    let new = item(&server, "new", 30).await;
    file(&server, c, &[old, new]).await;
    let first = server
        .get(&format!("{}?sort=added:desc", items_path(c)))
        .await;
    assert_eq!(titles(&first), ["new", "old"]);
    let body = first.json();
    assert_eq!(body["until"], 30);

    let between = item(&server, "between", 20).await;
    let after = item(&server, "after", 40).await;
    file(&server, c, &[between, after]).await;
    let kept = server
        .get(&format!("{}?sort=added:desc&until=30", items_path(c)))
        .await;
    assert_eq!(titles(&kept), ["new", "between", "old"]);
    assert_eq!(kept.json()["total"], 3);
    let reload = server
        .get(&format!("{}?sort=added:desc", items_path(c)))
        .await;
    assert_eq!(titles(&reload), ["after", "new", "between", "old"]);
    assert_eq!(reload.json()["total"], 4);
}

async fn make_field(server: &TestServer, key: &str) -> i64 {
    let reply = server
        .send(
            Method::POST,
            "/api/fields",
            json!({"key": key, "name": key, "type": "number"}),
        )
        .await;
    assert_eq!(reply.status, 201, "{reply:?}");
    reply.json()["id"].as_i64().unwrap()
}

#[tokio::test]
async fn a_smart_collections_sort_is_stored_in_the_librarys_spelling() {
    let server = TestServer::start().await;
    make_field(&server, "Mood").await;
    let reply = post(
        &server,
        json!({"name": "S", "smart": {"query": "title:x", "sort": "MOOD:DESC"}}),
    )
    .await;
    assert_eq!(reply.status, 201, "{reply:?}");
    let id = reply.json()["id"].as_i64().unwrap();
    assert_eq!(collection(&server, id).await["sort"], "Mood:desc");

    let reply = server
        .send(Method::PATCH, &path(id), json!({"sort": "mood:asc"}))
        .await;
    assert_eq!(reply.status, 200, "{reply:?}");
    assert_eq!(collection(&server, id).await["sort"], "Mood:asc");
}

#[tokio::test]
async fn renaming_a_field_key_rewrites_the_saved_sorts_that_name_it() {
    let server = TestServer::start().await;
    let field = make_field(&server, "Mood").await;
    make_field(&server, "Other").await;
    // Added in an order unlike the field's.
    let mut ids = Vec::new();
    for (title, added, mood) in [("low", 10, 1), ("high", 20, 3), ("mid", 30, 2)] {
        let id = item(&server, title, added).await;
        let reply = server
            .send(
                Method::PATCH,
                &format!("/api/items/{id}/fields"),
                json!({"set": [{"key": "Mood", "value": mood}]}),
            )
            .await;
        assert_eq!(reply.status, 204, "{reply:?}");
        ids.push(id);
    }
    let by_mood = post(
        &server,
        json!({"name": "A", "smart": {"query": "", "sort": "mood:desc"}}),
    )
    .await
    .json()["id"]
        .as_i64()
        .unwrap();
    let by_other = post(
        &server,
        json!({"name": "B", "smart": {"query": "title:a", "sort": "Other:asc"}}),
    )
    .await
    .json()["id"]
        .as_i64()
        .unwrap();
    let by_title = make_smart(&server, "C", None).await;

    let reply = server
        .send(
            Method::PATCH,
            &format!("/api/fields/{field}"),
            json!({"key": "Feeling"}),
        )
        .await;
    assert_eq!(reply.status, 200, "{reply:?}");
    assert_eq!(collection(&server, by_mood).await["sort"], "Feeling:desc");
    assert_eq!(collection(&server, by_other).await["sort"], "Other:asc");
    assert_eq!(collection(&server, by_title).await["sort"], "title:asc");
    assert_eq!(grid(&server, by_mood, "").await, ["high", "mid", "low"]);
    let grid = server.get(&items_path(by_mood)).await.json();
    assert_eq!(
        (grid["default_sort"].clone(), grid["sort"].clone()),
        (json!("Feeling:desc"), json!("Feeling:desc"))
    );
}

#[tokio::test]
async fn a_null_sort_clears_the_saved_sort() {
    let server = TestServer::start().await;
    let smart = make_smart(&server, "S", None).await;
    assert_eq!(collection(&server, smart).await["sort"], "title:asc");
    let reply = server
        .send(Method::PATCH, &path(smart), json!({"sort": null}))
        .await;
    assert_eq!(reply.status, 200, "{reply:?}");
    assert_eq!(collection(&server, smart).await["sort"], Value::Null);
}

#[tokio::test]
async fn a_refused_field_change_leaves_the_saved_sorts_alone() {
    let server = TestServer::start().await;
    let mood = make_field(&server, "Mood").await;
    make_field(&server, "Taken").await;
    let smart = post(
        &server,
        json!({"name": "S", "smart": {"query": "", "sort": "Mood:asc"}}),
    )
    .await
    .json()["id"]
        .as_i64()
        .unwrap();
    // The new key is free, but the name another field has is refused.
    let reply = server
        .send(
            Method::PATCH,
            &format!("/api/fields/{mood}"),
            json!({"key": "Feeling", "name": "Taken"}),
        )
        .await;
    assert_error(&reply, 409, "name_taken");
    assert_eq!(collection(&server, smart).await["sort"], "Mood:asc");
}

#[tokio::test]
async fn a_collection_write_is_told_to_every_stream_with_its_device_and_a_refused_one_is_not() {
    let server = TestServer::start().await;
    let admin = server.pair("Admin", Role::Admin).await;
    let admin_device = server.device(&admin);
    let mut owner = server.events(None).await;
    let mut other = server.device(&admin).events(None).await;
    let told = json!({"type": "collections_changed", "device": admin.device.id});

    let reply = admin_device
        .send(Method::POST, "/api/collections", Some(json!({"name": "a"})))
        .await;
    assert_eq!(reply.status, 201, "{reply:?}");
    let id = reply.json()["id"].as_i64().unwrap();
    for stream in [&mut owner, &mut other] {
        assert_eq!(stream.data().await, told);
    }
    let reply = admin_device
        .send(Method::PATCH, &path(id), Some(json!({"name": "b"})))
        .await;
    assert_eq!(reply.status, 200, "{reply:?}");
    for stream in [&mut owner, &mut other] {
        assert_eq!(stream.data().await, told);
    }
    let reply = admin_device.send(Method::DELETE, &path(id), None).await;
    assert_eq!(reply.status, 204, "{reply:?}");
    for stream in [&mut owner, &mut other] {
        assert_eq!(stream.data().await, told);
    }

    let missing = server
        .send(Method::PATCH, &path(id + 100), json!({"name": "x"}))
        .await;
    assert_error(&missing, 404, "not_found");
    let invalid = post(&server, json!({"name": ""})).await;
    assert_error(&invalid, 400, "invalid_request");
    let gone = server
        .send(Method::DELETE, &path(id + 100), json!(null))
        .await;
    assert_error(&gone, 404, "not_found");
    owner.quiet(&server).await;
    other.quiet(&server).await;
}

#[tokio::test]
async fn a_collections_range_says_what_is_sensitive_and_answers_its_ids_alone() {
    let server = TestServer::start().await;
    let regular = make(&server, "R", None).await;
    let smart = make_smart(&server, "S", None).await;
    let items = [
        item(&server, "cats one", 10).await,
        item(&server, "cats two", 20).await,
        item(&server, "cats three", 30).await,
    ];
    file(&server, regular, &items).await;
    mark_sensitive(&server, items[1]).await;
    // The titles of the items of a range that say they are sensitive, and of those that
    // say they are not.
    let said = |range: Value, sensitive: bool| -> Vec<String> {
        let mut titles: Vec<String> = range["items"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|item| item["sensitive"].as_bool().unwrap() == sensitive)
            .map(|item| item["title"].as_str().unwrap().to_owned())
            .collect();
        titles.sort();
        titles
    };
    for id in [regular, smart] {
        let range = server.ids_are_the_ranges(&items_path(id)).await;
        assert!(said(range.clone(), true).is_empty());
        assert_eq!(said(range, false), ["cats one", "cats three"]);
    }
    owner_sees_sensitive(&server).await;
    for id in [regular, smart] {
        let path = items_path(id);
        let range = server.ids_are_the_ranges(&path).await;
        assert!(range.get("unseen").is_none(), "{range}");
        assert_eq!(said(range.clone(), true), ["cats two"]);
        assert_eq!(said(range, false), ["cats one", "cats three"]);
        server
            .ids_are_the_ranges(&format!("{path}?sort=added:asc&offset=1&limit=1"))
            .await;
        let reply = server.get(&format!("{path}?only=ids&limit=10001")).await;
        assert_error(&reply, 400, "invalid_request");
        let reply = server.get(&format!("{path}?limit=501")).await;
        assert_error(&reply, 400, "invalid_request");
    }
}
