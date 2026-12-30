//! Tags over HTTP: the tree, aliases, tagging items, a tag's items, and who may.

mod support;

use hoard_api::{ItemId, Role};
use hyper::Method;
use serde_json::{Value, json};
use support::{ItemSpec, Paired, Reply, TestServer};

fn assert_error(reply: &Reply, status: u16, code: &str) {
    assert_eq!(reply.status, status, "{reply:?}");
    assert_eq!(reply.json()["code"], code, "{reply:?}");
}

fn item_tags_path(id: ItemId) -> String {
    format!("/api/items/{id}/tags")
}

fn tag_path(id: i64) -> String {
    format!("/api/tags/{id}")
}

/// Makes a tag as the owner and answers its ID.
async fn make(server: &TestServer, name: &str, parent: Option<i64>) -> i64 {
    let body = match parent {
        Some(parent) => json!({"name": name, "parent": parent}),
        None => json!({"name": name}),
    };
    let reply = server.send(Method::POST, "/api/tags", body).await;
    assert_eq!(reply.status, 201, "{reply:?}");
    reply.json()["id"].as_i64().unwrap()
}

async fn tag(server: &TestServer, id: i64) -> Value {
    let reply = server.get(&tag_path(id)).await;
    assert_eq!(reply.status, 200, "{reply:?}");
    reply.json()
}

/// Adds tags to an item as the owner; `add` is a JSON array of IDs and names.
async fn add(server: &TestServer, item: ItemId, add: Value) -> Reply {
    server
        .send(Method::PATCH, &item_tags_path(item), json!({"add": add}))
        .await
}

fn names(tags: &Value) -> Vec<String> {
    tags.as_array()
        .unwrap()
        .iter()
        .map(|tag| tag["name"].as_str().unwrap().to_owned())
        .collect()
}

fn titles(reply: &Reply) -> Vec<String> {
    reply.json()["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|item| item["title"].as_str().unwrap().to_owned())
        .collect()
}

/// The owner sees sensitive items on the local device from here on.
async fn owner_sees_sensitive(server: &TestServer) {
    for (path, body) in [
        ("/api/users/1", json!({"sensitive_granted": true})),
        ("/api/me/device", json!({"shows_sensitive": true})),
    ] {
        let reply = server.send(Method::PATCH, path, body).await;
        assert_eq!(reply.status, 200, "{reply:?}");
    }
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

// Making and reading.

#[tokio::test]
async fn a_tag_is_made_at_the_root_or_under_a_parent() {
    let server = TestServer::start().await;
    let reply = server
        .send(Method::POST, "/api/tags", json!({"name": "  Animals "}))
        .await;
    assert_eq!(reply.status, 201, "{reply:?}");
    let animals = reply.json();
    assert_eq!(animals["name"], "Animals");
    assert_eq!(
        (
            animals["parent"].clone(),
            animals["path"].clone(),
            animals["aliases"].clone(),
            animals["item_count"].clone()
        ),
        (Value::Null, json!([]), json!([]), json!(0))
    );
    let id = animals["id"].as_i64().unwrap();
    let cats = make(&server, "Cats", Some(id)).await;
    let cats = tag(&server, cats).await;
    assert_eq!(cats["parent"], id);
    assert_eq!(cats["path"], json!([{"id": id, "name": "Animals"}]));
}

#[tokio::test]
async fn a_name_any_tag_uses_as_name_or_alias_is_taken_ignoring_unicode_case() {
    let server = TestServer::start().await;
    let elan = make(&server, "Élan", None).await;
    let reply = server
        .send(
            Method::PATCH,
            &tag_path(elan),
            json!({"add_aliases": ["Vitality"]}),
        )
        .await;
    assert_eq!(reply.status, 200, "{reply:?}");
    for name in ["élan", "ÉLAN", " vitality ", "VITALITY"] {
        let reply = server
            .send(Method::POST, "/api/tags", json!({"name": name}))
            .await;
        assert_error(&reply, 409, "name_taken");
    }
    // Under a parent too: the namespace is the library's.
    let reply = server
        .send(
            Method::POST,
            "/api/tags",
            json!({"name": "élan", "parent": elan}),
        )
        .await;
    assert_error(&reply, 409, "name_taken");
}

#[tokio::test]
async fn a_name_is_kept_in_nfc_without_invisible_characters_and_compared_so() {
    let server = TestServer::start().await;
    let id = make(&server, "Poke\u{301}mon", None).await;
    assert_eq!(tag(&server, id).await["name"], "Pok\u{e9}mon");
    for name in ["Pok\u{e9}mon", "Pok\u{e9}\u{200b}mon", "POKE\u{301}MON"] {
        let reply = server
            .send(Method::POST, "/api/tags", json!({"name": name}))
            .await;
        assert_error(&reply, 409, "name_taken");
    }
    let reply = server
        .send(
            Method::POST,
            "/api/tags",
            json!({"name": "\u{200b}\u{feff}"}),
        )
        .await;
    assert_error(&reply, 400, "invalid_request");
}

#[tokio::test]
async fn a_name_that_is_not_valid_or_a_parent_that_is_no_tag_is_refused() {
    let server = TestServer::start().await;
    for body in [
        json!({"name": ""}),
        json!({"name": "   "}),
        json!({"name": "x".repeat(129)}),
        json!({"name": "a\nb"}),
        json!({"name": "tab\there"}),
        json!({"name": "ok", "parent": 999}),
        json!({"name": "ok", "colour": "red"}),
        json!({}),
        json!("name"),
    ] {
        let reply = server.send(Method::POST, "/api/tags", body.clone()).await;
        assert_error(&reply, 400, "invalid_request");
    }
    let reply = server
        .send(Method::POST, "/api/tags", json!({"name": "x".repeat(128)}))
        .await;
    assert_eq!(reply.status, 201, "{reply:?}");
}

#[tokio::test]
async fn a_tag_is_answered_with_its_aliases_path_and_count_and_a_missing_one_is_not_found() {
    let server = TestServer::start().await;
    let a = make(&server, "A", None).await;
    let b = make(&server, "B", Some(a)).await;
    let c = make(&server, "C", Some(b)).await;
    let reply = server
        .send(
            Method::PATCH,
            &tag_path(c),
            json!({"add_aliases": ["zed", "Alpha"]}),
        )
        .await;
    assert_eq!(reply.status, 200, "{reply:?}");
    let x = server.add_item(ItemSpec::titled("x")).await;
    assert_eq!(add(&server, x, json!([c])).await.status, 200);
    let found = tag(&server, c).await;
    assert_eq!(found["name"], "C");
    assert_eq!(found["aliases"], json!(["Alpha", "zed"]));
    assert_eq!(found["parent"], b);
    assert_eq!(
        found["path"],
        json!([{"id": a, "name": "A"}, {"id": b, "name": "B"}])
    );
    assert_eq!(found["item_count"], 1);
    assert_eq!(tag(&server, a).await["item_count"], 1);

    assert_error(&server.get(&tag_path(999)).await, 404, "not_found");
    assert_error(&server.get("/api/tags/nope").await, 400, "invalid_request");
}

#[tokio::test]
async fn top_level_tags_and_children_are_ranges_by_lowercase_name_with_a_snapshot() {
    let server = TestServer::start().await;
    make(&server, "banana", None).await;
    make(&server, "Apple", None).await;
    let cherry = make(&server, "cherry", None).await;
    make(&server, "inner b", Some(cherry)).await;
    make(&server, "Inner a", Some(cherry)).await;

    let top = server.get("/api/tags?limit=2").await;
    assert_eq!(top.status, 200, "{top:?}");
    let body = top.json();
    assert_eq!(names(&body["tags"]), ["Apple", "banana"]);
    assert_eq!(
        (body["total"].clone(), body["offset"].clone()),
        (json!(3), json!(0))
    );
    assert_eq!(body["until"], cherry);
    assert_eq!(body["tags"][0]["aliases"], json!([]));
    assert_eq!(body["tags"][0]["item_count"], 0);

    // A tag made after the first range is left out of the later ones, and of the total.
    make(&server, "Avocado", None).await;
    let rest = server
        .get(&format!("/api/tags?offset=2&limit=10&until={cherry}"))
        .await
        .json();
    assert_eq!(names(&rest["tags"]), ["cherry"]);
    assert_eq!(rest["total"], 3);
    let reload = server.get("/api/tags").await.json();
    assert_eq!(reload["total"], 4);

    let children = server
        .get(&format!("/api/tags?parent={cherry}"))
        .await
        .json();
    assert_eq!(names(&children["tags"]), ["Inner a", "inner b"]);
    let empty = server.get("/api/tags?parent=1").await.json();
    assert_eq!(
        (empty["total"].clone(), empty["until"].clone()),
        (json!(0), Value::Null)
    );
    assert_error(&server.get("/api/tags?parent=999").await, 404, "not_found");
    for query in [
        "limit=0",
        "limit=501",
        "offset=-1",
        "until=soon",
        "parent=x",
        "colour=red",
    ] {
        let reply = server.get(&format!("/api/tags?{query}")).await;
        assert_error(&reply, 400, "invalid_request");
    }
}

#[tokio::test]
async fn an_item_count_is_the_visible_untrashed_items_under_the_tag_each_once() {
    let server = TestServer::start().await;
    let animals = make(&server, "Animals", None).await;
    let cats = make(&server, "Cats", Some(animals)).await;
    let both = server.add_item(ItemSpec::titled("both")).await;
    let plain = server.add_item(ItemSpec::titled("plain")).await;
    let trashed = server
        .add_item(ItemSpec::titled("trashed").trashed_at(9))
        .await;
    let hidden = server
        .add_item(ItemSpec::titled("hidden").sensitive())
        .await;
    // The owner has not opted in to sensitive items yet, and so tags the others only.
    for (item, tags) in [
        (both, json!([animals, cats])),
        (plain, json!([cats])),
        (trashed, json!([cats])),
    ] {
        assert_eq!(add(&server, item, tags).await.status, 200);
    }
    owner_sees_sensitive(&server).await;
    assert_eq!(add(&server, hidden, json!([animals])).await.status, 200);

    assert_eq!(tag(&server, animals).await["item_count"], 3);
    assert_eq!(tag(&server, cats).await["item_count"], 2);
    let listed = server.get("/api/tags").await.json();
    assert_eq!(listed["tags"][0]["item_count"], 3);

    let editor = server.pair("Ed", Role::Editor).await;
    let editor = server.device(&editor);
    assert_eq!(editor.get(&tag_path(animals)).await.json()["item_count"], 2);
    assert_eq!(
        editor.get("/api/tags").await.json()["tags"][0]["item_count"],
        2
    );
}

// A tag's items.

#[tokio::test]
async fn a_tags_items_are_a_grid_of_the_items_carrying_that_tag_itself() {
    let server = TestServer::start().await;
    let animals = make(&server, "Animals", None).await;
    let cats = make(&server, "Cats", Some(animals)).await;
    let a = server.add_item(ItemSpec::titled("a").added_at(10)).await;
    let b = server.add_item(ItemSpec::titled("b").added_at(20)).await;
    let c = server.add_item(ItemSpec::titled("c").added_at(30)).await;
    let gone = server
        .add_item(ItemSpec::titled("gone").added_at(40).trashed_at(50))
        .await;
    let hidden = server
        .add_item(ItemSpec::titled("hidden").added_at(60).sensitive())
        .await;
    for (item, tags) in [
        (a, json!([animals])),
        (b, json!([animals, cats])),
        (c, json!([cats])),
        (gone, json!([animals])),
    ] {
        assert_eq!(add(&server, item, tags).await.status, 200);
    }
    owner_sees_sensitive(&server).await;
    assert_eq!(add(&server, hidden, json!([animals])).await.status, 200);

    let path = format!("/api/tags/{animals}/items");
    let reply = server.get(&path).await;
    assert_eq!(reply.status, 200, "{reply:?}");
    assert_eq!(titles(&reply), ["hidden", "b", "a"]);
    let body = reply.json();
    assert_eq!(body["total"], 3);
    assert_eq!(body["sort"], "added:desc");
    assert_eq!(body["default_sort"], "added:desc");
    assert_eq!(body["until"], 60);
    assert_eq!(body["items"][0]["sort_value"], 60);
    assert_eq!(
        titles(&server.get(&format!("/api/tags/{cats}/items")).await),
        ["c", "b"]
    );

    let oldest = server
        .get(&format!("{path}?sort=added:asc&limit=1&offset=1"))
        .await;
    assert_eq!(titles(&oldest), ["b"]);

    // An item that arrives after the snapshot is left out of the range and the total.
    let later = server
        .add_item(ItemSpec::titled("later").added_at(70))
        .await;
    assert_eq!(add(&server, later, json!([animals])).await.status, 200);
    let kept = server.get(&format!("{path}?until=60")).await.json();
    assert_eq!(kept["total"], 3);
    assert_eq!(server.get(&path).await.json()["total"], 4);

    // Without the sensitive filter lifted, the hidden item is not in it, nor in `until`.
    let editor = server.pair("Ed", Role::Editor).await;
    let reply = server.device(&editor).get(&path).await;
    assert_eq!(titles(&reply), ["later", "b", "a"]);
    assert_eq!(reply.json()["total"], 3);

    assert_error(&server.get("/api/tags/999/items").await, 404, "not_found");
    for query in [
        "limit=0",
        "sort=trashed:desc",
        "sort=collection",
        "sort=random",
        "order=added_newest",
        "colour=red",
    ] {
        assert_error(
            &server.get(&format!("{path}?{query}")).await,
            400,
            "invalid_request",
        );
    }
}

// Tagging an item.

#[tokio::test]
async fn tags_are_added_by_id_or_name_and_removed_by_id_and_the_item_answers_them() {
    let server = TestServer::start().await;
    let cats = make(&server, "Cats", None).await;
    server
        .send(
            Method::PATCH,
            &tag_path(cats),
            json!({"add_aliases": ["Felines"]}),
        )
        .await;
    let dogs = make(&server, "Dogs", None).await;
    let x = server.add_item(ItemSpec::titled("x")).await;

    // An ID, an alias in other case, the same tag by name again, and a new name.
    let reply = add(&server, x, json!([dogs, "FELINES", "cats", "Birds"])).await;
    assert_eq!(reply.status, 200, "{reply:?}");
    assert_eq!(names(&reply.json()), ["Birds", "Cats", "Dogs"]);
    let birds = reply.json()[0]["id"].as_i64().unwrap();
    assert_eq!(tag(&server, birds).await["parent"], Value::Null);

    let item = server.get(&format!("/api/items/{x}")).await.json();
    assert_eq!(names(&item["tags"]), ["Birds", "Cats", "Dogs"]);
    assert_eq!(item["tags"][1]["id"], cats);

    // Adding what it carries and removing what it does not change nothing.
    let reply = server
        .send(
            Method::PATCH,
            &item_tags_path(x),
            json!({"add": [cats], "remove": [birds, 999]}),
        )
        .await;
    assert_eq!(reply.status, 200, "{reply:?}");
    assert_eq!(names(&reply.json()), ["Cats", "Dogs"]);
    let reply = server
        .send(Method::PATCH, &item_tags_path(x), json!({}))
        .await;
    assert_eq!(names(&reply.json()), ["Cats", "Dogs"]);

    // The tag, not the item, gone: an untagged item answers no tags.
    let y = server.add_item(ItemSpec::titled("y")).await;
    let item = server.get(&format!("/api/items/{y}")).await.json();
    assert_eq!(item["tags"], json!([]));
}

#[tokio::test]
async fn a_change_with_one_bad_part_applies_none_of_it() {
    let server = TestServer::start().await;
    let cats = make(&server, "Cats", None).await;
    let x = server.add_item(ItemSpec::titled("x")).await;
    for add in [json!([cats, 999]), json!([cats, "new tag", " "])] {
        let reply = server
            .send(Method::PATCH, &item_tags_path(x), json!({"add": add}))
            .await;
        assert_error(&reply, 400, "invalid_request");
    }
    for body in [
        json!({"add": [true]}),
        json!({"remove": ["Cats"]}),
        json!({"title": "x"}),
    ] {
        let reply = server.send(Method::PATCH, &item_tags_path(x), body).await;
        assert_error(&reply, 400, "invalid_request");
    }
    let item = server.get(&format!("/api/items/{x}")).await.json();
    assert_eq!(item["tags"], json!([]));
    // The name that would have made a tag did not.
    assert_eq!(server.get("/api/tags").await.json()["total"], 1);
}

#[tokio::test]
async fn a_change_of_an_items_tags_sets_its_changed_date_and_one_that_changes_nothing_does_not() {
    let server = TestServer::start().await;
    let cats = make(&server, "Cats", None).await;
    let x = server.add_item(ItemSpec::titled("x").added_at(5)).await;
    let before = server.get(&format!("/api/items/{x}")).await.json();
    let editor = server.pair("Ed", Role::Editor).await;
    let editor = server.device(&editor);
    let reply = editor
        .send(
            Method::PATCH,
            &item_tags_path(x),
            Some(json!({"add": [cats]})),
        )
        .await;
    assert_eq!(reply.status, 200, "{reply:?}");
    let after = server.get(&format!("/api/items/{x}")).await.json();
    assert!(after["changed_at"].as_i64() >= before["changed_at"].as_i64());
    assert_ne!(after["changed_by"], before["changed_by"]);
    assert_eq!(after["changed_by"], 2);

    // Nothing differs: the owner's request leaves the editor's mark.
    let reply = add(&server, x, json!([cats])).await;
    assert_eq!(reply.status, 200, "{reply:?}");
    let again = server.get(&format!("/api/items/{x}")).await.json();
    assert_eq!(
        (again["changed_at"].clone(), again["changed_by"].clone()),
        (after["changed_at"].clone(), after["changed_by"].clone())
    );
}

#[tokio::test]
async fn a_change_of_an_items_tags_is_announced_and_one_that_changes_nothing_is_not() {
    let server = TestServer::start().await;
    let editor = server.pair("Ed", Role::Editor).await;
    let cats = make(&server, "Cats", None).await;
    let x = server.add_item(ItemSpec::titled("x")).await;
    let mut owner = server.events(None).await;
    let tag_as_editor = |body: Value| {
        let editor = server.device(&editor);
        async move {
            let reply = editor
                .send(Method::PATCH, &item_tags_path(x), Some(body))
                .await;
            assert_eq!(reply.status, 200, "{reply:?}");
        }
    };
    tag_as_editor(json!({"add": [cats]})).await;
    let expected = json!({
        "type": "items_changed",
        "items": [x.to_string()],
        "places": ["all", "inbox"],
        "device": editor.device.id,
    });
    assert_eq!(owner.data().await, expected);
    // Nothing differs: nothing is sent, so the next event is the removal's.
    tag_as_editor(json!({"add": [cats], "remove": [999]})).await;
    tag_as_editor(json!({"remove": [cats]})).await;
    assert_eq!(owner.data().await, expected);
    owner.quiet(&server).await;
}

#[tokio::test]
async fn an_item_the_caller_does_not_see_is_not_found_when_its_tags_change() {
    let server = TestServer::start().await;
    let editor = server.pair("Ed", Role::Editor).await;
    let cats = make(&server, "Cats", None).await;
    let hidden = server.add_item(ItemSpec::titled("h").sensitive()).await;
    let missing = ItemId::new_v7(1, [0; 10]);
    let editor_device = server.device(&editor);
    for item in [hidden, missing] {
        for body in [json!({"add": [cats]}), json!({})] {
            let reply = editor_device
                .send(Method::PATCH, &item_tags_path(item), Some(body))
                .await;
            assert_error(&reply, 404, "not_found");
        }
    }
    // Once the editor may see sensitive items, they may tag it.
    let_see_sensitive(&server, &editor).await;
    let reply = editor_device
        .send(
            Method::PATCH,
            &item_tags_path(hidden),
            Some(json!({"add": [cats]})),
        )
        .await;
    assert_eq!(reply.status, 200, "{reply:?}");
    // A trashed item is tagged by one who may triage.
    let trashed = server.add_item(ItemSpec::titled("t").trashed_at(5)).await;
    assert_eq!(add(&server, trashed, json!([cats])).await.status, 200);
}

// Changing and deleting a tag.

#[tokio::test]
async fn a_tag_is_renamed_moved_and_given_aliases_in_one_change() {
    let server = TestServer::start().await;
    let a = make(&server, "A", None).await;
    let b = make(&server, "B", None).await;
    let c = make(&server, "C", Some(a)).await;
    let reply = server
        .send(
            Method::PATCH,
            &tag_path(c),
            json!({"name": "Cee", "parent": b, "add_aliases": ["see", "sea"]}),
        )
        .await;
    assert_eq!(reply.status, 200, "{reply:?}");
    let changed = reply.json();
    assert_eq!(changed["name"], "Cee");
    assert_eq!(changed["parent"], b);
    assert_eq!(changed["aliases"], json!(["sea", "see"]));
    assert_eq!(changed["path"], json!([{"id": b, "name": "B"}]));

    // Absent keeps the parent; null moves to the root; an alias becomes the name.
    let reply = server
        .send(
            Method::PATCH,
            &tag_path(c),
            json!({"name": "SEE", "remove_aliases": ["sea"]}),
        )
        .await;
    let changed = reply.json();
    assert_eq!(
        (
            changed["name"].clone(),
            changed["aliases"].clone(),
            changed["parent"].clone()
        ),
        (json!("SEE"), json!([]), json!(b))
    );
    let reply = server
        .send(Method::PATCH, &tag_path(c), json!({"parent": null}))
        .await;
    assert_eq!(reply.json()["parent"], Value::Null);
    assert_eq!(reply.json()["path"], json!([]));
    let reply = server.send(Method::PATCH, &tag_path(c), json!({})).await;
    assert_eq!(reply.status, 200, "{reply:?}");
    assert_eq!(reply.json()["name"], "SEE");
}

#[tokio::test]
async fn a_change_that_cannot_apply_in_full_applies_none_of_it() {
    let server = TestServer::start().await;
    let a = make(&server, "A", None).await;
    let b = make(&server, "B", Some(a)).await;
    make(&server, "Taken", None).await;
    for (body, status, code) in [
        (
            json!({"name": "New", "add_aliases": ["taken"]}),
            409,
            "name_taken",
        ),
        (json!({"name": "TAKEN"}), 409, "name_taken"),
        (json!({"name": "New", "parent": b}), 400, "invalid_request"),
        (json!({"name": "New", "parent": a}), 400, "invalid_request"),
        (
            json!({"name": "New", "parent": 999}),
            400,
            "invalid_request",
        ),
        (json!({"name": " "}), 400, "invalid_request"),
        (json!({"add_aliases": [""]}), 400, "invalid_request"),
        (json!({"parent": "x"}), 400, "invalid_request"),
        (json!({"colour": 1}), 400, "invalid_request"),
    ] {
        let reply = server.send(Method::PATCH, &tag_path(a), body.clone()).await;
        assert_error(&reply, status, code);
    }
    let unchanged = tag(&server, a).await;
    assert_eq!(
        (
            unchanged["name"].clone(),
            unchanged["parent"].clone(),
            unchanged["aliases"].clone()
        ),
        (json!("A"), Value::Null, json!([]))
    );
    let reply = server
        .send(Method::PATCH, &tag_path(999), json!({"name": "x"}))
        .await;
    assert_error(&reply, 404, "not_found");
}

#[tokio::test]
async fn a_move_changes_which_ancestors_an_item_counts_under_at_once() {
    let server = TestServer::start().await;
    let animals = make(&server, "Animals", None).await;
    let things = make(&server, "Things", None).await;
    let cats = make(&server, "Cats", Some(animals)).await;
    let x = server.add_item(ItemSpec::titled("x")).await;
    assert_eq!(add(&server, x, json!([cats])).await.status, 200);
    assert_eq!(tag(&server, animals).await["item_count"], 1);
    let reply = server
        .send(Method::PATCH, &tag_path(cats), json!({"parent": things}))
        .await;
    assert_eq!(reply.status, 200, "{reply:?}");
    assert_eq!(tag(&server, animals).await["item_count"], 0);
    assert_eq!(tag(&server, things).await["item_count"], 1);
}

#[tokio::test]
async fn deleting_a_tag_removes_it_from_items_and_moves_its_children_up() {
    let server = TestServer::start().await;
    let a = make(&server, "A", None).await;
    let b = make(&server, "B", Some(a)).await;
    let c = make(&server, "C", Some(b)).await;
    let x = server.add_item(ItemSpec::titled("x")).await;
    assert_eq!(add(&server, x, json!([b, c])).await.status, 200);

    let reply = server.request(Method::DELETE, &tag_path(b)).await;
    assert_eq!(reply.status, 204, "{reply:?}");
    assert_error(&server.get(&tag_path(b)).await, 404, "not_found");
    let c_now = tag(&server, c).await;
    assert_eq!(c_now["parent"], a);
    assert_eq!(c_now["path"], json!([{"id": a, "name": "A"}]));
    let item = server.get(&format!("/api/items/{x}")).await.json();
    assert_eq!(names(&item["tags"]), ["C"]);
    // Its name is free again.
    make(&server, "B", None).await;

    let reply = server.request(Method::DELETE, &tag_path(a)).await;
    assert_eq!(reply.status, 204, "{reply:?}");
    assert_eq!(tag(&server, c).await["parent"], Value::Null);
    assert_error(
        &server.request(Method::DELETE, &tag_path(a)).await,
        404,
        "not_found",
    );
}

// Who may.

#[tokio::test]
async fn capabilities_are_required() {
    let server = TestServer::start().await;
    let viewer = server.pair("Vi", Role::Viewer).await;
    let editor = server.pair("Ed", Role::Editor).await;
    let tag_id = make(&server, "Cats", None).await;
    let x = server.add_item(ItemSpec::titled("x")).await;
    let nobody = server.network(None);
    let viewer = server.device(&viewer);
    let editor = server.device(&editor);

    let read = [
        "/api/tags".to_owned(),
        tag_path(tag_id),
        format!("/api/tags/{tag_id}/items"),
    ];
    let writes = [
        (Method::POST, "/api/tags".to_owned(), json!({"name": "New"})),
        (Method::PATCH, tag_path(tag_id), json!({"name": "Felines"})),
        (Method::DELETE, tag_path(tag_id), Value::Null),
        (Method::PATCH, item_tags_path(x), json!({"add": [tag_id]})),
    ];
    let body = |body: &Value| (!body.is_null()).then(|| body.clone());

    for path in &read {
        assert_eq!(nobody.get(path).await.status, 401, "{path}");
        assert_eq!(viewer.get(path).await.status, 200, "{path}");
    }
    for (method, path, json) in &writes {
        let reply = nobody.send(method.clone(), path, body(json)).await;
        assert_eq!(reply.status, 401, "{method} {path}: {reply:?}");
    }

    // A viewer may do none of the writes.
    for (method, path, json) in &writes {
        let reply = viewer.send(method.clone(), path, body(json)).await;
        assert_error(&reply, 403, "forbidden");
    }
    // An editor may tag and make tags, but not rename, move or delete them.
    let reply = editor
        .send(Method::POST, "/api/tags", Some(json!({"name": "New"})))
        .await;
    assert_eq!(reply.status, 201, "{reply:?}");
    let reply = editor
        .send(
            Method::PATCH,
            &item_tags_path(x),
            Some(json!({"add": ["Brand new"]})),
        )
        .await;
    assert_eq!(reply.status, 200, "{reply:?}");
    for (method, path, json) in &writes[1..3] {
        let reply = editor.send(method.clone(), path, body(json)).await;
        assert_error(&reply, 403, "forbidden");
    }
    assert_eq!(tag(&server, tag_id).await["name"], "Cats");
    // The owner, an admin, may.
    let reply = server
        .send(Method::PATCH, &tag_path(tag_id), json!({"name": "Felines"}))
        .await;
    assert_eq!(reply.status, 200, "{reply:?}");
}

// Suggestions.

fn suggest_path(text: &str, limit: Option<u32>) -> String {
    let mut path = format!("/api/tags/suggestions?text={}", text.replace(' ', "%20"));
    if let Some(limit) = limit {
        path.push_str(&format!("&limit={limit}"));
    }
    path
}

async fn suggestions(server: &TestServer, text: &str) -> Value {
    let reply = server.get(&suggest_path(text, None)).await;
    assert_eq!(reply.status, 200, "{reply:?}");
    reply.json()
}

async fn add_alias(server: &TestServer, id: i64, alias: &str) {
    let reply = server
        .send(
            Method::PATCH,
            &tag_path(id),
            json!({"add_aliases": [alias]}),
        )
        .await;
    assert_eq!(reply.status, 200, "{reply:?}");
}

#[tokio::test]
async fn suggestions_match_a_name_or_a_word_in_it_by_its_start_ignoring_case() {
    let server = TestServer::start().await;
    for name in ["panda", "red_panda", "expand", "spandex", "Giant Panda"] {
        make(&server, name, None).await;
    }
    let found = names(&suggestions(&server, "pand").await);
    assert_eq!(found, ["panda", "Giant Panda", "red_panda"]);
    assert_eq!(
        suggestions(&server, "Pand").await,
        suggestions(&server, "pand").await
    );
    assert_eq!(
        suggestions(&server, "PAND").await,
        suggestions(&server, "pand").await
    );
    assert_eq!(suggestions(&server, "xyz").await, json!([]));
}

#[tokio::test]
async fn suggestions_rank_exact_then_name_start_then_later_word_then_names_before_aliases() {
    let server = TestServer::start().await;
    let late = make(&server, "Red Cat", None).await;
    let start = make(&server, "Catalog", None).await;
    let exact = make(&server, "cat", None).await;
    let aliased = make(&server, "Feline", None).await;
    add_alias(&server, aliased, "Cats").await;
    // A tag by its name and by an alias is listed once, by the better.
    let both = make(&server, "Cattle", None).await;
    add_alias(&server, both, "Cat food").await;

    let found = suggestions(&server, "cat").await;
    let ids: Vec<i64> = found
        .as_array()
        .unwrap()
        .iter()
        .map(|tag| tag["id"].as_i64().unwrap())
        .collect();
    // Exact, then names starting with it ("Catalog", "Cattle" by name), then an alias
    // start, then a later word.
    assert_eq!(ids, [exact, start, both, aliased, late]);
    let aliased_entry = &found[3];
    assert_eq!(aliased_entry["name"], "Feline");
    assert_eq!(aliased_entry["alias"], "Cats");
    assert_eq!(aliased_entry["matched"], json!({"start": 0, "end": 3}));
    assert_eq!(found[2]["alias"], Value::Null);
    assert_eq!(found[4]["matched"], json!({"start": 4, "end": 7}));
}

#[tokio::test]
async fn suggestions_order_by_item_count_then_name_and_each_names_parent_count_and_run() {
    let server = TestServer::start().await;
    let animals = make(&server, "Animals", None).await;
    let beta = make(&server, "Pan beta", Some(animals)).await;
    let alpha = make(&server, "Pan alpha", None).await;
    let busy = make(&server, "Pan busy", None).await;
    let item = server.add_item(ItemSpec::titled("x")).await;
    let other = server.add_item(ItemSpec::titled("y")).await;
    assert_eq!(add(&server, item, json!([busy, beta])).await.status, 200);
    assert_eq!(add(&server, other, json!([busy])).await.status, 200);

    let found = suggestions(&server, "pan").await;
    let ids: Vec<i64> = found
        .as_array()
        .unwrap()
        .iter()
        .map(|tag| tag["id"].as_i64().unwrap())
        .collect();
    assert_eq!(ids, [busy, beta, alpha]);
    assert_eq!(found[0]["parent"], Value::Null);
    assert_eq!(found[0]["item_count"], 2);
    assert_eq!(found[1]["item_count"], 1);
    assert_eq!(
        found[1]["parent"],
        json!({"id": animals, "name": "Animals"})
    );
    assert_eq!(found[2]["item_count"], 0);
    assert_eq!(found[2]["matched"], json!({"start": 0, "end": 3}));
}

#[tokio::test]
async fn a_matched_run_is_in_bytes_of_the_shown_name_even_when_folding_changes_its_length() {
    let server = TestServer::start().await;
    make(&server, "Élan vital", None).await;
    make(&server, "Straße", None).await;
    let found = suggestions(&server, "vit").await;
    assert_eq!(found[0]["matched"], json!({"start": 6, "end": 9}));
    let found = suggestions(&server, "élan").await;
    assert_eq!(found[0]["matched"], json!({"start": 0, "end": 5}));
    // "ss" folds from "ß", which is one character of two bytes: the rest of the word.
    let found = suggestions(&server, "stras").await;
    assert_eq!(found[0]["name"], "Straße");
    assert_eq!(found[0]["matched"], json!({"start": 0, "end": 7}));
}

#[tokio::test]
async fn suggestions_ignore_accents_and_mark_the_run_in_the_name_shown() {
    let server = TestServer::start().await;
    make(&server, "Pokémon", None).await;
    make(&server, "\u{130}stanbul", None).await;
    let run = |found: &Value| {
        (
            found[0]["name"].as_str().unwrap().to_owned(),
            found[0]["matched"]["start"].as_u64().unwrap(),
            found[0]["matched"]["end"].as_u64().unwrap(),
        )
    };
    let found = suggestions(&server, "pokemon").await;
    assert_eq!(run(&found), ("Pokémon".to_owned(), 0, 8));
    let found = suggestions(&server, "ist").await;
    assert_eq!(run(&found), ("\u{130}stanbul".to_owned(), 0, 4));
    assert_eq!(suggestions(&server, "mon").await, json!([]));
    assert_eq!(suggestions(&server, "stanbul").await, json!([]));
    // A mark alone is no text.
    assert_eq!(suggestions(&server, "%CC%81").await, json!([]));
}

#[tokio::test]
async fn an_accent_typed_suggests_the_plain_name_and_the_accented_one_comes_first() {
    let server = TestServer::start().await;
    make(&server, "Pokemon", None).await;
    let found = suggestions(&server, "pok%C3%A9mon").await;
    assert_eq!(names(&found), ["Pokemon"]);
    assert_eq!(found[0]["matched"], json!({"start": 0, "end": 7}));
    make(&server, "Pok\u{e9}mon", None).await;
    assert_eq!(
        names(&suggestions(&server, "pok%C3%A9mon").await),
        ["Pok\u{e9}mon", "Pokemon"]
    );
    assert_eq!(
        names(&suggestions(&server, "pokemon").await),
        ["Pokemon", "Pok\u{e9}mon"]
    );
}

#[tokio::test]
async fn a_mark_after_the_typed_letters_is_an_accent_the_text_did_not_type() {
    let server = TestServer::start().await;
    make(&server, "x", None).await;
    let accented_x = make(&server, "x\u{304}", None).await;
    make(&server, "i", None).await;
    let accented_i = make(&server, "\u{130}", None).await;
    let item = server.add_item(ItemSpec::default()).await;
    assert_eq!(
        add(&server, item, json!([accented_x, accented_i]))
            .await
            .status,
        200
    );
    assert_eq!(names(&suggestions(&server, "x").await), ["x", "x\u{304}"]);
    assert_eq!(names(&suggestions(&server, "i").await), ["i", "\u{130}"]);
}

#[tokio::test]
async fn suggestions_take_a_limit_of_1_to_50_and_text_of_up_to_128_characters() {
    let server = TestServer::start().await;
    for n in 0..12 {
        make(&server, &format!("tag{n:02}"), None).await;
    }
    assert_eq!(
        suggestions(&server, "tag").await.as_array().unwrap().len(),
        8
    );
    let reply = server.get(&suggest_path("tag", Some(3))).await;
    assert_eq!(reply.json().as_array().unwrap().len(), 3);
    let reply = server.get(&suggest_path("tag", Some(50))).await;
    assert_eq!(reply.json().as_array().unwrap().len(), 12);
    for limit in [0, 51] {
        let reply = server.get(&suggest_path("tag", Some(limit))).await;
        assert_error(&reply, 400, "invalid_request");
    }
    assert_eq!(suggestions(&server, "").await, json!([]));
    assert_eq!(suggestions(&server, "%20%20").await, json!([]));
    let reply = server.get(&suggest_path(&"a".repeat(128), None)).await;
    assert_eq!(reply.status, 200, "{reply:?}");
    let reply = server.get(&suggest_path(&"a".repeat(129), None)).await;
    assert_error(&reply, 400, "invalid_request");
    let reply = server.get("/api/tags/suggestions").await;
    assert_error(&reply, 400, "invalid_request");
}

#[tokio::test]
async fn a_prefix_ending_in_a_sigma_matches_a_name_with_it_inside_a_word() {
    let server = TestServer::start().await;
    make(&server, "ΒΑΣΙΛΙΑΣ", None).await;
    for text in ["βασ", "ΒΑΣ", "βασιλιας", "βασιλιασ"] {
        let found = suggestions(&server, text).await;
        assert_eq!(names(&found), ["ΒΑΣΙΛΙΑΣ"], "{text}");
        assert_eq!(found[0]["matched"]["start"], 0, "{text}");
    }
    let found = suggestions(&server, "βασ").await;
    assert_eq!(found[0]["matched"], json!({"start": 0, "end": 6}));
}

#[tokio::test]
async fn suggestion_text_is_counted_after_trimming() {
    let server = TestServer::start().await;
    make(&server, "panda", None).await;
    let padded = format!("pan{}", "%20".repeat(200));
    let reply = server
        .get(&format!("/api/tags/suggestions?text={padded}"))
        .await;
    assert_eq!(reply.status, 200, "{reply:?}");
    assert_eq!(names(&reply.json()), ["panda"]);
}

#[tokio::test]
async fn suggestions_need_a_device_and_their_counts_follow_the_sensitive_filter() {
    let server = TestServer::start().await;
    let tag_id = make(&server, "Pan", None).await;
    let shown = server.add_item(ItemSpec::titled("shown")).await;
    let hidden = server
        .add_item(ItemSpec::titled("hidden").sensitive())
        .await;
    assert_eq!(add(&server, shown, json!([tag_id])).await.status, 200);
    owner_sees_sensitive(&server).await;
    assert_eq!(add(&server, hidden, json!([tag_id])).await.status, 200);
    assert_eq!(suggestions(&server, "pan").await[0]["item_count"], 2);

    let viewer = server.pair("Vi", Role::Viewer).await;
    let viewer = server.device(&viewer);
    let reply = viewer.get(&suggest_path("pan", None)).await;
    assert_eq!(reply.status, 200, "{reply:?}");
    assert_eq!(reply.json()[0]["item_count"], 1);
    let nobody = server.network(None);
    assert_eq!(nobody.get(&suggest_path("pan", None)).await.status, 401);
}

// Review fixes.

#[tokio::test]
async fn names_that_differ_only_by_final_sigma_or_sharp_s_are_one_name() {
    let server = TestServer::start().await;
    make(&server, "ΟΔΟΣ", None).await;
    make(&server, "Straße", None).await;
    for name in ["οδος", "οδοσ", "STRASSE", "strasse"] {
        let reply = server
            .send(Method::POST, "/api/tags", json!({"name": name}))
            .await;
        assert_error(&reply, 409, "name_taken");
    }
}

#[tokio::test]
async fn a_missing_item_or_tag_is_not_found_with_a_message_about_it() {
    let server = TestServer::start().await;
    let missing = ItemId::new_v7(1, [0; 10]);
    let reply = server
        .send(Method::PATCH, &item_tags_path(missing), json!({}))
        .await;
    assert_error(&reply, 404, "not_found");
    assert_eq!(reply.json()["message"], "no such item");
    let reply = server.get("/api/tags/999/items").await;
    assert_error(&reply, 404, "not_found");
    assert_eq!(reply.json()["message"], "no such tag");
}

#[tokio::test]
async fn a_tag_write_is_told_to_every_stream_with_its_device_and_a_refused_one_is_not() {
    let server = TestServer::start().await;
    let admin = server.pair("Admin", Role::Admin).await;
    let admin_device = server.device(&admin);
    let mut owner = server.events(None).await;
    let mut other = server.device(&admin).events(None).await;
    let told = json!({"type": "tags_changed", "device": admin.device.id});

    let reply = admin_device
        .send(Method::POST, "/api/tags", Some(json!({"name": "a"})))
        .await;
    assert_eq!(reply.status, 201, "{reply:?}");
    let id = reply.json()["id"].as_i64().unwrap();
    for stream in [&mut owner, &mut other] {
        assert_eq!(stream.data().await, told);
    }
    let reply = admin_device
        .send(Method::PATCH, &tag_path(id), Some(json!({"name": "b"})))
        .await;
    assert_eq!(reply.status, 200, "{reply:?}");
    for stream in [&mut owner, &mut other] {
        assert_eq!(stream.data().await, told);
    }
    let reply = admin_device.send(Method::DELETE, &tag_path(id), None).await;
    assert_eq!(reply.status, 204, "{reply:?}");
    for stream in [&mut owner, &mut other] {
        assert_eq!(stream.data().await, told);
    }

    // The owner's own work, on the local device, is told with that device.
    let kept = make(&server, "kept", None).await;
    let local = server.get("/api/me").await.json()["device"]["id"].clone();
    let by_owner = json!({"type": "tags_changed", "device": local});
    assert_eq!(owner.data().await, by_owner);
    assert_eq!(other.data().await, by_owner);

    let taken = server
        .send(Method::POST, "/api/tags", json!({"name": "kept"}))
        .await;
    assert_error(&taken, 409, "name_taken");
    let missing = server
        .send(Method::PATCH, &tag_path(kept + 100), json!({"name": "x"}))
        .await;
    assert_error(&missing, 404, "not_found");
    let invalid = server
        .send(Method::POST, "/api/tags", json!({"name": ""}))
        .await;
    assert_error(&invalid, 400, "invalid_request");
    let gone = server
        .send(Method::DELETE, &tag_path(kept + 100), json!(null))
        .await;
    assert_error(&gone, 404, "not_found");
    owner.quiet(&server).await;
    other.quiet(&server).await;
}

#[tokio::test]
async fn a_tag_made_through_an_item_is_told_and_tagging_with_a_known_one_is_not() {
    let server = TestServer::start().await;
    let item = server.add_item(ItemSpec::default()).await;
    let mut stream = server.events(None).await;

    let reply = add(&server, item, json!(["Fresh"])).await;
    assert_eq!(reply.status, 200, "{reply:?}");
    let told = stream.data().await;
    assert_eq!(told["type"], "tags_changed", "{told}");
    assert_eq!(stream.data().await["type"], "items_changed");

    let other = server.add_item(ItemSpec::default()).await;
    let reply = add(&server, other, json!(["fresh"])).await;
    assert_eq!(reply.status, 200, "{reply:?}");
    assert_eq!(stream.data().await["type"], "items_changed");
    stream.quiet_apart_from_jobs(&server).await;
}

#[tokio::test]
async fn a_tags_range_says_what_is_sensitive_and_answers_its_ids_alone() {
    let server = TestServer::start().await;
    let cats = make(&server, "cats", None).await;
    for (title, sensitive, at) in [("a", false, 10), ("b", true, 20), ("c", false, 30)] {
        let mut spec = ItemSpec::titled(title).added_at(at);
        spec.sensitive = sensitive;
        let item = server.add_item(spec).await;
        server
            .sql(
                "INSERT INTO item_tags (tag_id, item_id, added_at) VALUES (?1, ?2, 0)",
                vec![
                    cats.into(),
                    rusqlite::types::Value::Blob(item.as_bytes().to_vec()),
                ],
            )
            .await;
    }
    let path = format!("{}/items", tag_path(cats));
    let said = |range: Value| -> Vec<bool> {
        range["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|item| item["sensitive"].as_bool().unwrap())
            .collect()
    };
    assert_eq!(said(server.ids_are_the_ranges(&path).await), [false, false]);
    owner_sees_sensitive(&server).await;
    let range = server.ids_are_the_ranges(&path).await;
    assert!(range.get("unseen").is_none(), "{range}");
    assert_eq!(said(range), [false, true, false]);
    server
        .ids_are_the_ranges(&format!("{path}?sort=title:asc&offset=1&limit=1"))
        .await;
    let reply = server.get(&format!("{path}?only=ids&limit=10001")).await;
    assert_error(&reply, 400, "invalid_request");
}
