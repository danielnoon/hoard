//! Items over HTTP: the grids of All, the Inbox and the Trash, one item, and its state.

mod support;

use hoard_api::{ItemId, Kind, Role};
use hyper::Method;
use serde_json::{Value, json};
use support::{ItemSpec, Paired, Reply, TestServer};

fn assert_error(reply: &Reply, status: u16, code: &str) {
    assert_eq!(reply.status, status, "{reply:?}");
    assert_eq!(reply.json()["code"], code, "{reply:?}");
}

fn titles(reply: &Reply) -> Vec<String> {
    reply.json()["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|item| item["title"].as_str().unwrap().to_owned())
        .collect()
}

fn item_path(id: ItemId) -> String {
    format!("/api/items/{id}")
}

/// Lets `paired` see sensitive items: the grant, then the opt-in on their device.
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

/// The owner, who sees sensitive items on the local device from here on.
async fn owner_sees_sensitive(server: &TestServer) {
    let reply = server
        .send(
            Method::PATCH,
            "/api/users/1",
            json!({"sensitive_granted": true}),
        )
        .await;
    assert_eq!(reply.status, 200, "{reply:?}");
    let reply = server
        .send(
            Method::PATCH,
            "/api/me/device",
            json!({"shows_sensitive": true}),
        )
        .await;
    assert_eq!(reply.status, 200, "{reply:?}");
}

// The places.

#[tokio::test]
async fn each_place_answers_its_items_with_their_total_and_sorts() {
    let server = TestServer::start().await;
    server
        .add_item(ItemSpec::titled("inboxed").added_at(100))
        .await;
    server
        .add_item(ItemSpec::titled("triaged").triaged().added_at(200))
        .await;
    server
        .add_item(ItemSpec::titled("trashed").added_at(300).trashed_at(400))
        .await;

    let all = server.get("/api/places/all/items").await;
    assert_eq!(all.status, 200, "{all:?}");
    assert_eq!(titles(&all), ["triaged", "inboxed"]);
    let body = all.json();
    assert_eq!(body["total"], 2);
    assert_eq!(body["offset"], 0);
    assert_eq!(body["sort"], "added:desc");
    assert_eq!(body["default_sort"], "added:desc");
    assert_eq!(body["until"], 200);

    let inbox = server.get("/api/places/inbox/items").await;
    assert_eq!(
        (titles(&inbox), inbox.json()["total"].clone()),
        (vec!["inboxed".to_owned()], json!(1))
    );

    let trash = server.get("/api/places/trash/items").await;
    assert_eq!(trash.status, 200, "{trash:?}");
    assert_eq!(titles(&trash), ["trashed"]);
    let body = trash.json();
    assert_eq!(body["sort"], "trashed:desc");
    assert_eq!(body["default_sort"], "trashed:desc");
    assert_eq!(
        (body["total"].clone(), body["until"].clone()),
        (json!(1), json!(400))
    );
    assert_eq!(body["items"][0]["sort_value"], 400);
}

#[tokio::test]
async fn a_range_is_by_position_in_the_sort_asked_for() {
    let server = TestServer::start().await;
    for (title, at) in [("a", 1), ("b", 2), ("c", 3), ("d", 4)] {
        server.add_item(ItemSpec::titled(title).added_at(at)).await;
    }
    let reply = server
        .get("/api/places/all/items?offset=1&limit=2&sort=added:asc")
        .await;
    assert_eq!(reply.status, 200, "{reply:?}");
    assert_eq!(titles(&reply), ["b", "c"]);
    assert_eq!(reply.json()["offset"], 1);
    assert_eq!(reply.json()["total"], 4);
    let past = server.get("/api/places/all/items?offset=50").await;
    assert_eq!(
        (titles(&past), past.json()["total"].clone()),
        (vec![], json!(4))
    );
}

#[tokio::test]
async fn a_grid_item_carries_what_a_tile_shows() {
    let server = TestServer::start().await;
    let id = server
        .add_item(ItemSpec {
            title: Some("clip".into()),
            file_name: Some("clip.mp4".into()),
            kind: Kind::Video,
            pages: 2,
            added_at: Some(1234),
            bytes: Some(b"clip".to_vec()),
            ..ItemSpec::default()
        })
        .await;
    let reply = server.get("/api/places/all/items").await;
    assert_eq!(
        reply.json()["items"][0],
        json!({
            "id": id.to_string(),
            "kind": "video",
            "title": "clip",
            "file_name": "clip.mp4",
            "duration_ms": null,
            "file": hoard_server::blobs::BlobId::of(b"clip").to_string(),
            "page_count": 2,
            "has_original": false,
            "sensitive": false,
            "sort_value": 1234,
        })
    );
}

#[tokio::test]
async fn items_that_arrived_after_the_snapshot_are_left_out() {
    let server = TestServer::start().await;
    server.add_item(ItemSpec::titled("a").added_at(10)).await;
    server.add_item(ItemSpec::titled("b").added_at(20)).await;
    let first = server.get("/api/places/all/items?limit=1").await;
    let until = first.json()["until"].as_i64().unwrap();
    assert_eq!(until, 20);
    server.add_item(ItemSpec::titled("c").added_at(30)).await;

    let held = server
        .get(&format!(
            "/api/places/all/items?offset=1&limit=1&until={until}"
        ))
        .await;
    assert_eq!(titles(&held), ["a"]);
    assert_eq!(
        (held.json()["total"].clone(), held.json()["until"].clone()),
        (json!(2), json!(20))
    );
    let reload = server.get("/api/places/all/items").await;
    assert_eq!(
        (
            reload.json()["total"].clone(),
            reload.json()["until"].clone()
        ),
        (json!(3), json!(30))
    );

    // In the Trash, an item that was trashed after the snapshot is the new arrival.
    server.add_item(ItemSpec::titled("x").trashed_at(100)).await;
    let first = server.get("/api/places/trash/items").await;
    let until = first.json()["until"].as_i64().unwrap();
    assert_eq!(until, 100);
    server
        .add_item(ItemSpec::titled("y").added_at(1).trashed_at(200))
        .await;
    let held = server
        .get(&format!("/api/places/trash/items?until={until}"))
        .await;
    assert_eq!(
        (titles(&held), held.json()["total"].clone()),
        (vec!["x".to_owned()], json!(1))
    );
}

// The sensitive filter.

#[tokio::test]
async fn a_user_who_does_not_see_sensitive_items_gets_none() {
    let server = TestServer::start().await;
    let editor = server.pair("Sam", Role::Editor).await;
    server
        .add_item(ItemSpec::titled("plain").added_at(10))
        .await;
    let hidden = server
        .add_item(ItemSpec::titled("hidden").added_at(20).sensitive())
        .await;
    server
        .add_item(
            ItemSpec::titled("hidden in the trash")
                .sensitive()
                .trashed_at(50),
        )
        .await;

    // The owner has not opted in; the editor has not been granted.
    let owner = server.get("/api/places/all/items").await;
    assert_eq!(titles(&owner), ["plain"]);
    assert_eq!(
        (owner.json()["total"].clone(), owner.json()["until"].clone()),
        (json!(1), json!(10))
    );
    let inbox = server.get("/api/places/inbox/items").await;
    assert_eq!(
        (titles(&inbox), inbox.json()["total"].clone()),
        (vec!["plain".to_owned()], json!(1))
    );
    let trash = server.get("/api/places/trash/items").await;
    assert_eq!(
        (trash.json()["total"].clone(), trash.json()["until"].clone()),
        (json!(0), Value::Null)
    );
    assert_error(&server.get(&item_path(hidden)).await, 404, "not_found");
    let editor_view = server.device(&editor).get("/api/places/all/items").await;
    assert_eq!(
        (titles(&editor_view), editor_view.json()["total"].clone()),
        (vec!["plain".to_owned()], json!(1))
    );

    owner_sees_sensitive(&server).await;
    let owner = server.get("/api/places/all/items").await;
    assert_eq!(titles(&owner), ["hidden", "plain"]);
    assert_eq!(
        (owner.json()["total"].clone(), owner.json()["until"].clone()),
        (json!(2), json!(20))
    );
    let trash = server.get("/api/places/trash/items").await;
    assert_eq!(trash.json()["total"], 1);
    assert_eq!(server.get(&item_path(hidden)).await.status, 200);

    let_see_sensitive(&server, &editor).await;
    let editor_view = server.device(&editor).get("/api/places/all/items").await;
    assert_eq!(titles(&editor_view), ["hidden", "plain"]);
    assert_eq!(
        server.device(&editor).get(&item_path(hidden)).await.status,
        200
    );
}

// What a range says of sensitive items, and its IDs alone.

/// Whether each item of a range says it is sensitive, by title.
fn said_sensitive(range: &Value) -> Vec<(String, bool)> {
    range["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|item| {
            (
                item["title"].as_str().unwrap().to_owned(),
                item["sensitive"].as_bool().unwrap(),
            )
        })
        .collect()
}

#[tokio::test]
async fn each_place_says_what_is_sensitive_and_answers_the_ids_of_a_range_alone() {
    let server = TestServer::start().await;
    for (title, at) in [("a", 10), ("b", 20), ("c", 30)] {
        server.add_item(ItemSpec::titled(title).added_at(at)).await;
    }
    server
        .add_item(ItemSpec::titled("hidden").added_at(40).sensitive())
        .await;
    server
        .add_item(ItemSpec::titled("gone").added_at(50).trashed_at(60))
        .await;
    server
        .add_item(ItemSpec::titled("hidden gone").sensitive().trashed_at(70))
        .await;
    for sees in [false, true] {
        if sees {
            owner_sees_sensitive(&server).await;
        }
        for place in ["all", "inbox", "trash"] {
            let path = format!("/api/places/{place}/items");
            for query in ["", "?sort=title:asc&offset=1&limit=2", "?sort=random:7"] {
                let range = server.ids_are_the_ranges(&format!("{path}{query}")).await;
                for (title, sensitive) in said_sensitive(&range) {
                    assert_eq!(sensitive, title.starts_with("hidden"), "{title}");
                    assert!(sees || !sensitive, "{title}");
                }
            }
            let range = server.ids_are_the_ranges(&path).await;
            assert_eq!(said_sensitive(&range).iter().any(|item| item.1), sees);
        }
        // An earlier snapshot holds for the IDs as for the items.
        server
            .ids_are_the_ranges("/api/places/all/items?until=20")
            .await;
    }
}

#[tokio::test]
async fn the_trash_tells_one_who_may_empty_it_that_it_holds_what_they_do_not_see() {
    let server = TestServer::start().await;
    let editor = server.pair("Sam", Role::Editor).await;
    let admin = server.pair("Ada", Role::Admin).await;
    let unseen = |reply: Reply| {
        assert_eq!(reply.status, 200, "{reply:?}");
        reply.json().get("unseen").cloned()
    };
    let trash = "/api/places/trash/items";
    assert_eq!(unseen(server.get(trash).await), Some(json!(false)));
    server
        .add_item(ItemSpec::titled("hidden").sensitive().trashed_at(10))
        .await;
    let seen_by_none = server.get(trash).await;
    assert_eq!(seen_by_none.json()["total"], 0);
    assert_eq!(unseen(seen_by_none), Some(json!(true)));
    // It is not bounded by the snapshot.
    let bounded = server.get(&format!("{trash}?until=1")).await;
    assert_eq!(unseen(bounded), Some(json!(true)));
    assert_eq!(
        unseen(server.device(&admin).get(trash).await),
        Some(json!(true))
    );
    assert_eq!(unseen(server.device(&editor).get(trash).await), None);
    for path in [
        "/api/places/all/items",
        "/api/places/inbox/items",
        "/api/search",
    ] {
        assert_eq!(unseen(server.get(path).await), None, "{path}");
    }
    owner_sees_sensitive(&server).await;
    assert_eq!(unseen(server.get(trash).await), Some(json!(false)));
}

#[tokio::test]
async fn the_limit_of_a_range_depends_on_what_it_asks_for() {
    let server = TestServer::start().await;
    for query in ["limit=500", "only=ids&limit=1", "only=ids&limit=10000"] {
        let reply = server.get(&format!("/api/places/all/items?{query}")).await;
        assert_eq!(reply.status, 200, "{query}: {reply:?}");
    }
    for path in [
        "/api/places/all/items",
        "/api/places/inbox/items",
        "/api/places/trash/items",
        "/api/search",
    ] {
        for query in [
            "limit=0",
            "limit=501",
            "only=ids&limit=0",
            "only=ids&limit=10001",
            "only=names",
            "only=",
        ] {
            let reply = server.get(&format!("{path}?{query}")).await;
            assert_error(&reply, 400, "invalid_request");
        }
    }
}

// One item.

/// Now, in milliseconds since the Unix epoch.
fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis() as i64
}

#[tokio::test]
async fn a_refused_item_is_gone_with_its_reason_to_whoever_could_have_seen_it() {
    let server = TestServer::start().await;
    let viewer = server.pair("Vic", Role::Viewer).await;
    let (plain, hidden, trashed) = (
        ItemId::new_v7(1, [1; 10]),
        ItemId::new_v7(1, [2; 10]),
        ItemId::new_v7(1, [4; 10]),
    );
    for (item, reason, sensitive, in_trash) in [
        (plain, "not_media", 0, 0),
        (hidden, "not_convertible", 1, 0),
        (trashed, "not_media", 0, 1),
    ] {
        server
            .sql(
                "INSERT INTO refused_items (item_id, reason, sensitive, trashed, refused_at) \
                 VALUES (?1, ?2, ?3, ?4, ?5)",
                vec![
                    rusqlite::types::Value::Blob(item.as_bytes().to_vec()),
                    reason.to_owned().into(),
                    sensitive.into(),
                    in_trash.into(),
                    now().into(),
                ],
            )
            .await;
    }
    assert_error(&server.get(&item_path(plain)).await, 410, "not_media");
    // A trashed item is not found to a caller who may not triage, refused or not.
    assert_error(&server.get(&item_path(trashed)).await, 410, "not_media");
    let as_viewer = server.device(&viewer).get(&item_path(trashed)).await;
    assert_error(&as_viewer, 404, "not_found");
    let as_viewer = server.device(&viewer).get(&item_path(plain)).await;
    assert_error(&as_viewer, 410, "not_media");
    assert_error(&server.get(&item_path(hidden)).await, 404, "not_found");
    let never = ItemId::new_v7(1, [3; 10]);
    assert_error(&server.get(&item_path(never)).await, 404, "not_found");
    owner_sees_sensitive(&server).await;
    assert_error(
        &server.get(&item_path(hidden)).await,
        410,
        "not_convertible",
    );
    assert_error(&server.get(&item_path(never)).await, 404, "not_found");
}

#[tokio::test]
async fn a_page_is_pending_then_joined_and_only_for_who_sees_its_item() {
    let server = TestServer::start().await;
    let viewer = server.pair("Vic", Role::Viewer).await;
    let waiting = server.add_item(ItemSpec::default().processing()).await;
    let ready = server.add_item(ItemSpec::default()).await;
    let hidden = server.add_item(ItemSpec::default().sensitive()).await;
    let trashed = server.add_item(ItemSpec::default().trashed_at(5)).await;
    // One page each, made in that order.
    let path = |item: ItemId, page: i64| format!("{}/pages/{page}", item_path(item));
    let reply = server.get(&path(waiting, 1)).await;
    assert_eq!(reply.status, 200, "{reply:?}");
    assert_eq!(reply.json(), json!({"state": "pending"}));
    let as_viewer = server.device(&viewer).get(&path(ready, 2)).await;
    assert_eq!(as_viewer.json(), json!({"state": "joined"}));
    // Another item's page, one no item had, one of an item not seen and of none.
    let never = ItemId::new_v7(1, [3; 10]);
    for (item, page, message) in [
        (ready, 1, "no such page"),
        (ready, 99, "no such page"),
        (hidden, 3, "no such item"),
        (hidden, 99, "no such item"),
        (never, 1, "no such item"),
    ] {
        let reply = server.get(&path(item, page)).await;
        assert_error(&reply, 404, "not_found");
        assert_eq!(reply.json()["message"], message, "{page}");
    }
    assert_eq!(
        server.get(&path(trashed, 4)).await.json(),
        json!({"state": "joined"})
    );
    for page in [4, 99] {
        let as_viewer = server.device(&viewer).get(&path(trashed, page)).await;
        assert_error(&as_viewer, 404, "not_found");
        assert_eq!(as_viewer.json()["message"], "no such item");
    }
    let as_nobody = server.network(None).get(&path(ready, 2)).await;
    assert_error(&as_nobody, 401, "unauthenticated");
    let no_page = server
        .get(&format!("{}/pages/first", item_path(ready)))
        .await;
    assert_error(&no_page, 400, "invalid_request");

    // Deleted for good, the item answers for no page.
    let reply = server.request(Method::DELETE, &item_path(trashed)).await;
    assert_eq!(reply.status, 204, "{reply:?}");
    assert_error(&server.get(&path(trashed, 4)).await, 404, "not_found");
}

#[tokio::test]
async fn an_item_is_answered_with_everything_known_about_it() {
    let server = TestServer::start().await;
    let id = server
        .add_item(ItemSpec {
            title: Some("two pages".into()),
            file_name: Some("a.png".into()),
            pages: 2,
            added_at: Some(500),
            ..ItemSpec::default()
        })
        .await;
    let reply = server.get(&item_path(id)).await;
    assert_eq!(reply.status, 200, "{reply:?}");
    let item = reply.json();
    assert_eq!(item["id"], id.to_string());
    assert_eq!(item["title"], "two pages");
    assert_eq!(
        (item["kind"].clone(), item["page_count"].clone()),
        (json!("image"), json!(2))
    );
    assert_eq!(
        (
            item["inbox"].clone(),
            item["sensitive"].clone(),
            item["trashed_at"].clone(),
            item["added_at"].clone()
        ),
        (json!(true), json!(false), Value::Null, json!(500))
    );
    assert_eq!(item["pages"].as_array().unwrap().len(), 2);
    assert_eq!(
        (&item["pages"][0]["id"], &item["pages"][1]["id"]),
        (&json!(1), &json!(2))
    );
    let version = &item["pages"][1]["versions"][0];
    assert_eq!(version["is_default"], true);
    assert_eq!(version["file_name"], "a.png");
    assert!(
        version["blob"].as_str().unwrap().starts_with("b3:"),
        "{version}"
    );
    assert!(version["size"].as_u64().unwrap() > 0);
    assert_eq!(item["attachments"], json!([]));
}

#[tokio::test]
async fn an_item_names_its_tags_and_collections_with_their_paths_and_its_users() {
    let server = TestServer::start().await;
    let id = server.add_item(ItemSpec::titled("x")).await;
    let id_key = rusqlite::types::Value::Blob(id.as_bytes().to_vec());
    let made = |reply: Reply| {
        assert_eq!(reply.status, 201, "{reply:?}");
        reply.json()["id"].as_i64().unwrap()
    };
    let art = made(
        server
            .send(Method::POST, "/api/tags", json!({"name": "art"}))
            .await,
    );
    let ink = made(
        server
            .send(
                Method::POST,
                "/api/tags",
                json!({"name": "ink", "parent": art}),
            )
            .await,
    );
    let top = made(
        server
            .send(Method::POST, "/api/collections", json!({"name": "Top"}))
            .await,
    );
    let inner = made(
        server
            .send(
                Method::POST,
                "/api/collections",
                json!({"name": "Inner", "parent": top}),
            )
            .await,
    );
    let tagged = server
        .send(
            Method::PATCH,
            &format!("{}/tags", item_path(id)),
            json!({"add": [ink]}),
        )
        .await;
    assert_eq!(tagged.status, 200, "{tagged:?}");
    let filed = server
        .send(
            Method::PATCH,
            &format!("/api/collections/{inner}/items"),
            json!({"add": [id.to_string()]}),
        )
        .await;
    assert_eq!(filed.status, 200, "{filed:?}");
    let editor = server.pair("Edna", Role::Editor).await;
    server
        .sql(
            "UPDATE items SET changed_by = ?2 WHERE id = ?1",
            vec![
                id_key.clone(),
                rusqlite::types::Value::Integer(editor.user.id),
            ],
        )
        .await;

    assert_eq!(
        hoard_api::API_VERSION,
        1,
        "the item's new fields are additive"
    );
    let item = server.get(&item_path(id)).await.json();
    assert_eq!(
        item["tags"],
        json!([{"id": ink, "name": "ink", "path": [{"id": art, "name": "art"}]}])
    );
    assert_eq!(
        item["collections"],
        json!([{"id": inner, "name": "Inner", "path": [{"id": top, "name": "Top"}]}])
    );
    assert!(item["added_by_name"].is_string(), "{item}");
    assert_eq!(item["changed_by_name"], "Edna");

    server
        .sql(
            "UPDATE items SET changed_by = NULL, added_by = NULL WHERE id = ?1",
            vec![id_key],
        )
        .await;
    let item = server.get(&item_path(id)).await.json();
    assert_eq!(item["added_by_name"], Value::Null);
    assert_eq!(item["changed_by_name"], Value::Null);
}

#[tokio::test]
async fn an_item_that_is_not_found_is_not_found() {
    let server = TestServer::start().await;
    let missing = ItemId::new_v7(1, [0; 10]);
    assert_error(&server.get(&item_path(missing)).await, 404, "not_found");
    assert_error(
        &server.get("/api/items/not-an-id").await,
        400,
        "invalid_request",
    );
    assert_error(
        &server
            .send(Method::PATCH, &item_path(missing), json!({"inbox": false}))
            .await,
        404,
        "not_found",
    );
    assert_error(
        &server
            .send(Method::PATCH, &item_path(missing), json!({}))
            .await,
        404,
        "not_found",
    );
}

#[tokio::test]
async fn a_trashed_item_is_found_only_by_one_who_may_triage() {
    let server = TestServer::start().await;
    let viewer = server.pair("Vi", Role::Viewer).await;
    let editor = server.pair("Ed", Role::Editor).await;
    let id = server
        .add_item(ItemSpec::titled("gone").trashed_at(10))
        .await;
    assert_eq!(server.get(&item_path(id)).await.status, 200);
    assert_error(
        &server.device(&viewer).get(&item_path(id)).await,
        404,
        "not_found",
    );
    // An editor's role carries triage.
    assert_eq!(server.device(&editor).get(&item_path(id)).await.status, 200);
}

// State.

#[tokio::test]
async fn a_change_applies_every_field_given_or_none() {
    let server = TestServer::start().await;
    let id = server.add_item(ItemSpec::titled("a")).await;
    let path = item_path(id);
    let patch = |body: Value| server.send(Method::PATCH, &path, body);
    let state = || async {
        let item = server.get(&item_path(id)).await.json();
        (
            item["inbox"].clone(),
            item["sensitive"].clone(),
            item["trashed_at"].is_null(),
        )
    };
    assert_eq!(state().await, (json!(true), json!(false), true));

    let reply = patch(json!({"inbox": false, "sensitive": true})).await;
    assert_eq!(reply.status, 204, "{reply:?}");
    assert!(reply.body.is_empty());
    // The owner does not see sensitive items yet, so the item is gone for them; opt in.
    owner_sees_sensitive(&server).await;
    assert_eq!(state().await, (json!(false), json!(true), true));

    assert_eq!(patch(json!({"trashed": true})).await.status, 204);
    assert_eq!(state().await, (json!(false), json!(true), false));
    assert_eq!(
        patch(json!({"trashed": false, "inbox": true, "sensitive": false}))
            .await
            .status,
        204
    );
    assert_eq!(state().await, (json!(true), json!(false), true));
    assert_eq!(patch(json!({})).await.status, 204);
}

#[tokio::test]
async fn visibility_is_decided_once_so_every_change_given_applies() {
    let server = TestServer::start().await;
    // An editor who does not see sensitive items marks an item sensitive, which hides it
    // from them, and trashes it in the same request; both apply.
    let editor = server.pair("Ed", Role::Editor).await;
    let id = server.add_item(ItemSpec::titled("a")).await;
    let path = item_path(id);
    {
        let trashed = true;
        let reply = server
            .device(&editor)
            .send(
                Method::PATCH,
                &path,
                Some(json!({"inbox": false, "sensitive": true, "trashed": trashed})),
            )
            .await;
        assert_eq!(reply.status, 204, "{reply:?}");
        owner_sees_sensitive(&server).await;
        let item = server.get(&path).await.json();
        assert_eq!(item["sensitive"], true);
        assert_eq!(item["trashed_at"].is_null(), !trashed, "{item}");
        // The editor no longer finds it, so the next round goes through the owner.
        assert_error(
            &server
                .device(&editor)
                .send(Method::PATCH, &path, Some(json!({})))
                .await,
            404,
            "not_found",
        );
    }
}

#[tokio::test]
async fn a_change_that_is_not_valid_is_refused() {
    let server = TestServer::start().await;
    let id = server.add_item(ItemSpec::titled("a")).await;
    for body in [
        json!({"title": "new"}),
        json!({"inbox": "no"}),
        json!({"inbox": null, "colour": 1}),
        json!("inbox"),
    ] {
        let reply = server
            .send(Method::PATCH, &item_path(id), body.clone())
            .await;
        assert_error(&reply, 400, "invalid_request");
    }
}

// Who may.

#[tokio::test]
async fn capabilities_are_required() {
    let server = TestServer::start().await;
    let viewer = server.pair("Vi", Role::Viewer).await;
    let id = server.add_item(ItemSpec::titled("a")).await;
    let item = item_path(id);
    let nobody = server.network(None);

    for path in [
        "/api/places/all/items",
        "/api/places/inbox/items",
        "/api/places/trash/items",
        item.as_str(),
    ] {
        let reply = nobody.get(path).await;
        assert_eq!(reply.status, 401, "{path}: {reply:?}");
    }
    let reply = nobody
        .send(Method::PATCH, &item, Some(json!({"inbox": false})))
        .await;
    assert_eq!(reply.status, 401, "{reply:?}");

    let viewer = server.device(&viewer);
    for path in [
        "/api/places/all/items",
        "/api/places/inbox/items",
        item.as_str(),
    ] {
        let reply = viewer.get(path).await;
        assert_eq!(reply.status, 200, "{path}: {reply:?}");
    }
    assert_error(
        &viewer.get("/api/places/trash/items").await,
        403,
        "forbidden",
    );
    let reply = viewer
        .send(Method::PATCH, &item, Some(json!({"inbox": false})))
        .await;
    assert_error(&reply, 403, "forbidden");
}

// What does not parse.

#[tokio::test]
async fn a_query_that_is_not_valid_is_refused() {
    let server = TestServer::start().await;
    for query in [
        "limit=0",
        "limit=501",
        "limit=many",
        "offset=-1",
        "until=soon",
        "sort=added:desc&sort=added:asc",
        "colour=red",
        "order=added_newest",
        "sort=random",
        "sort=trashed:desc",
        "sort=collection",
        "sort=nope:asc",
    ] {
        let reply = server.get(&format!("/api/places/all/items?{query}")).await;
        assert_error(&reply, 400, "invalid_request");
    }
    assert_error(
        &server.get("/api/places/trash/items?sort=collection").await,
        400,
        "invalid_request",
    );
    assert_eq!(
        server.get("/api/places/all/items?limit=500").await.status,
        200
    );
}

/// Every list and count, each with the IDs it lists or the count it gives.
async fn every_list(server: &TestServer, tag: i64, shelf: i64, smart: i64) -> Vec<(String, Value)> {
    let mut seen = Vec::new();
    for path in [
        "/api/places/all/items".to_owned(),
        "/api/places/inbox/items".into(),
        "/api/places/trash/items".into(),
        format!("/api/tags/{tag}/items"),
        format!("/api/collections/{shelf}/items"),
        format!("/api/collections/{smart}/items"),
        "/api/search".into(),
        "/api/search?scope=inbox".into(),
        format!("/api/search?scope=tag:{tag}"),
        format!("/api/search?scope=collection:{shelf}"),
        "/api/search?q=title:cats".into(),
    ] {
        let reply = server.get(&path).await;
        assert_eq!(reply.status, 200, "{path}: {reply:?}");
        let body = reply.json();
        let ids: Vec<Value> = body["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|item| item["id"].clone())
            .collect();
        seen.push((
            path,
            json!({"items": ids, "total": body["total"], "until": body["until"]}),
        ));
    }
    for path in [
        format!("/api/tags/{tag}"),
        format!("/api/collections/{shelf}"),
    ] {
        let count = server.get(&path).await.json()["item_count"].clone();
        seen.push((path, count));
    }
    let suggested = server.get("/api/tags/suggestions?text=Cat").await.json();
    seen.push(("suggestions".into(), suggested[0]["item_count"].clone()));
    seen
}

#[tokio::test]
async fn a_processing_item_is_in_no_list_or_count_until_it_is_ready() {
    let server = TestServer::start().await;
    let made = |body: Value, path: &'static str| {
        let server = &server;
        async move {
            let reply = server.send(Method::POST, path, body).await;
            assert_eq!(reply.status, 201, "{reply:?}");
            reply.json()["id"].as_i64().unwrap()
        }
    };
    let tag = made(json!({"name": "Cats"}), "/api/tags").await;
    let shelf = made(json!({"name": "Shelf"}), "/api/collections").await;
    let smart = made(
        json!({"name": "Smart", "smart": {"query": "title:cats"}}),
        "/api/collections",
    )
    .await;
    let ready = server.add_item(ItemSpec::titled("cats").added_at(10)).await;
    let ready_trashed = server
        .add_item(ItemSpec::titled("cats").added_at(10).trashed_at(15))
        .await;
    // Added and trashed later than the ready ones, so a snapshot would show them.
    let processing = server
        .add_item(ItemSpec::titled("cats").added_at(20).processing())
        .await;
    let processing_trashed = server
        .add_item(
            ItemSpec::titled("cats")
                .added_at(20)
                .trashed_at(25)
                .processing(),
        )
        .await;
    for item in [ready, processing] {
        let reply = server
            .send(
                Method::PATCH,
                &format!("/api/items/{item}/tags"),
                json!({"add": [tag]}),
            )
            .await;
        assert_eq!(reply.status, 200, "{reply:?}");
        let reply = server
            .send(
                Method::PATCH,
                &format!("/api/collections/{shelf}/items"),
                json!({"add": [item]}),
            )
            .await;
        assert_eq!(reply.status, 200, "{reply:?}");
    }

    let listed = |items: &[ItemId], until: i64| json!({"items": items, "total": items.len(), "until": until});
    let only_ready = every_list(&server, tag, shelf, smart).await;
    // A collection's own order snapshots its greatest position: the first item's, then the
    // second's.
    let expected = [
        listed(&[ready], 10),
        listed(&[ready], 10),
        listed(&[ready_trashed], 15),
        listed(&[ready], 10),
        listed(&[ready], 1024),
        listed(&[ready], 10),
        listed(&[ready], 10),
        listed(&[ready], 10),
        listed(&[ready], 10),
        listed(&[ready], 10),
        listed(&[ready], 10),
        json!(1),
        json!(1),
        json!(1),
    ];
    for ((path, seen), expected) in only_ready.iter().zip(&expected) {
        assert_eq!(seen, expected, "{path}");
    }

    server
        .sql("UPDATE items SET processing = 0", Vec::new())
        .await;
    let all = every_list(&server, tag, shelf, smart).await;
    let expected = [
        listed(&[processing, ready], 20),
        listed(&[processing, ready], 20),
        listed(&[processing_trashed, ready_trashed], 25),
        listed(&[processing, ready], 20),
        listed(&[ready, processing], 2048),
        listed(&[processing, ready], 20),
        listed(&[processing, ready], 20),
        listed(&[processing, ready], 20),
        listed(&[processing, ready], 20),
        listed(&[processing, ready], 20),
        listed(&[processing, ready], 20),
        json!(2),
        json!(2),
        json!(2),
    ];
    for ((path, seen), expected) in all.iter().zip(&expected) {
        assert_eq!(seen, expected, "{path}");
    }
}

#[tokio::test]
async fn an_item_says_whether_it_is_processing() {
    let server = TestServer::start().await;
    let ready = server.add_item(ItemSpec::default()).await;
    let processing = server.add_item(ItemSpec::default().processing()).await;
    assert_eq!(
        server.get(&item_path(ready)).await.json()["processing"],
        false
    );
    assert_eq!(
        server.get(&item_path(processing)).await.json()["processing"],
        true
    );
}

#[tokio::test]
async fn marking_an_item_sensitive_without_seeing_sensitive_items_hides_it_from_the_caller() {
    let server = TestServer::start().await;
    let id = server.add_item(ItemSpec::titled("a")).await;
    let reply = server
        .send(Method::PATCH, &item_path(id), json!({"sensitive": true}))
        .await;
    assert_eq!(reply.status, 204, "{reply:?}");
    assert_error(&server.get(&item_path(id)).await, 404, "not_found");
}

#[tokio::test]
async fn the_processing_count_covers_every_item_still_processing_and_needs_empty_trash() {
    let server = TestServer::start().await;
    let admin = server.pair("Ann", Role::Admin).await;
    let editor = server.pair("Ed", Role::Editor).await;
    let count = |reply: Reply| {
        assert_eq!(reply.status, 200, "{reply:?}");
        let answer = reply.json();
        assert_eq!(answer.as_object().unwrap().len(), 1, "{answer}");
        answer["count"].as_u64().unwrap()
    };
    assert_eq!(count(server.get("/api/items/processing").await), 0);

    server.add_item(ItemSpec::titled("ready")).await;
    let processing = server.add_item(ItemSpec::default().processing()).await;
    let hidden = server.add_item(ItemSpec::default().processing()).await;
    // A sensitive one, which the local device does not show, and a trashed one.
    for (id, change) in [
        (hidden, json!({"sensitive": true})),
        (processing, json!({"trashed": true})),
    ] {
        let reply = server.send(Method::PATCH, &item_path(id), change).await;
        assert_eq!(reply.status, 204, "{reply:?}");
    }
    assert_eq!(count(server.get("/api/items/processing").await), 2);
    assert_eq!(
        count(server.device(&admin).get("/api/items/processing").await),
        2
    );

    server
        .sql("UPDATE items SET processing = 0", Vec::new())
        .await;
    assert_eq!(count(server.get("/api/items/processing").await), 0);

    assert_error(
        &server.device(&editor).get("/api/items/processing").await,
        403,
        "forbidden",
    );
    assert_error(
        &server.network(None).get("/api/items/processing").await,
        401,
        "unauthenticated",
    );
}
