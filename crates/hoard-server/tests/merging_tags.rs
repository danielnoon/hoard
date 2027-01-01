//! Merging tags into another over HTTP: the items, names and children that go over, what
//! is refused, who may, and what is told.

mod support;

use hoard_api::{ItemId, Role, SELECTION_IDS};
use hyper::Method;
use serde_json::{Value, json};
use support::{ItemSpec, Reply, TestServer};

const TAGS: &str = "/api/tags";
const MERGE: &str = "/api/tags/merge";

fn assert_error(reply: &Reply, status: u16, code: &str) {
    assert_eq!(reply.status, status, "{reply:?}");
    assert_eq!(reply.json()["code"], code, "{reply:?}");
}

/// Makes a tag, with `aliases`.
async fn make(server: &TestServer, name: &str, parent: Option<i64>, aliases: &[&str]) -> i64 {
    let body = json!({"name": name, "parent": parent});
    let reply = server.send(Method::POST, TAGS, body).await;
    assert_eq!(reply.status, 201, "{reply:?}");
    let id = reply.json()["id"].as_i64().unwrap();
    let body = json!({"add_aliases": aliases});
    let reply = server
        .send(Method::PATCH, &format!("{TAGS}/{id}"), body)
        .await;
    assert_eq!(reply.status, 200, "{reply:?}");
    id
}

/// An item changed last at 5 by nobody, that carries each of `tags`, added at the moment
/// and by the user given.
async fn tagged(server: &TestServer, spec: ItemSpec, tags: &[(i64, i64, i64)]) -> ItemId {
    let id = server.add_item(spec).await;
    let bytes = || rusqlite::types::Value::from(id.as_bytes().to_vec());
    server
        .sql(
            "UPDATE items SET changed_at = 5, changed_by = NULL WHERE id = ?1",
            vec![bytes()],
        )
        .await;
    for (tag, at, by) in tags {
        server
            .sql(
                "INSERT INTO item_tags (tag_id, item_id, added_at, added_by) \
                 VALUES (?1, ?2, ?3, ?4)",
                vec![(*tag).into(), bytes(), (*at).into(), (*by).into()],
            )
            .await;
    }
    id
}

/// The pairs of an item: tag, when it was added, and by whom.
async fn pairs(server: &TestServer, item: ItemId) -> Vec<(i64, i64, i64)> {
    server
        .state()
        .database
        .read(move |connection| {
            connection
                .prepare(
                    "SELECT tag_id, added_at, added_by FROM item_tags \
                     WHERE item_id = ?1 ORDER BY tag_id",
                )?
                .query_map([item.as_bytes().as_slice()], |row| {
                    Ok((row.get(0)?, row.get(1)?, row.get(2)?))
                })?
                .collect::<Result<_, rusqlite::Error>>()
        })
        .await
        .unwrap()
}

/// When an item was last changed, and by whom.
async fn changed(server: &TestServer, item: ItemId) -> (i64, Option<i64>) {
    server
        .state()
        .database
        .read(move |connection| {
            connection.query_row(
                "SELECT changed_at, changed_by FROM items WHERE id = ?1",
                [item.as_bytes().as_slice()],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
        })
        .await
        .unwrap()
}

/// Every tag, name, pair and item's change, as one text, to show that nothing changed.
async fn everything(server: &TestServer) -> String {
    server
        .state()
        .database
        .read(|connection| {
            connection.query_row(
                "SELECT (SELECT group_concat(id || '<' || coalesce(parent_id, '')) FROM tags) \
                     || '; ' || (SELECT group_concat(name || '=' || tag_id || alias) FROM tag_names) \
                     || '; ' || (SELECT group_concat(tag_id || hex(item_id) || added_at) FROM item_tags) \
                     || '; ' || (SELECT group_concat(changed_at) FROM items)",
                [],
                |row| row.get(0),
            )
        })
        .await
        .unwrap()
}

/// Merges as the owner; the tag answered. No row is left that names a tag that is gone.
async fn merge(server: &TestServer, tags: &[i64], into: i64) -> Value {
    let body = json!({"tags": tags, "into": into});
    let reply = server.send(Method::POST, MERGE, body).await;
    assert_eq!(reply.status, 200, "{reply:?}");
    whole(server).await;
    let read = server.get(&format!("{TAGS}/{into}")).await;
    assert_eq!(reply.json(), read.json());
    reply.json()
}

async fn whole(server: &TestServer) {
    let broken = "SELECT count(*) FROM pragma_foreign_key_check";
    assert_eq!(server.sql_integer(broken).await, 0);
}

fn sorted(aliases: &Value) -> Vec<&str> {
    let mut aliases: Vec<&str> = aliases
        .as_array()
        .unwrap()
        .iter()
        .map(|alias| alias.as_str().unwrap())
        .collect();
    aliases.sort_unstable();
    aliases
}

#[tokio::test]
async fn every_item_that_carried_a_merged_tag_carries_the_one_merged_into() {
    let server = TestServer::start().await;
    let other = server.pair("Editor", Role::Editor).await.user.id;
    let into = make(&server, "into", None, &[]).await;
    let a = make(&server, "a", None, &[]).await;
    let b = make(&server, "b", None, &[]).await;
    let aside = make(&server, "aside", None, &[]).await;

    let lone = tagged(
        &server,
        ItemSpec::titled("lone"),
        &[(a, 30, other), (aside, 7, 1)],
    )
    .await;
    // `into`'s own pair stays, though the merged one is older.
    let had = tagged(
        &server,
        ItemSpec::titled("had"),
        &[(into, 50, 1), (a, 10, other)],
    )
    .await;
    // The earliest, though its tag is named first and has the greater ID.
    let both = tagged(
        &server,
        ItemSpec::titled("both"),
        &[(a, 40, 1), (b, 20, other)],
    )
    .await;
    let trashed = ItemSpec::titled("trashed").trashed_at(1);
    let trashed = tagged(&server, trashed, &[(a, 1, 1)]).await;
    let processing = ItemSpec::titled("processing").processing();
    let processing = tagged(&server, processing, &[(b, 2, 1)]).await;
    // The owner's device does not show sensitive items.
    let hidden = ItemSpec::titled("hidden").sensitive();
    let hidden = tagged(&server, hidden, &[(a, 3, 1)]).await;
    let untouched = tagged(
        &server,
        ItemSpec::titled("untouched"),
        &[(into, 4, 1), (aside, 4, 1)],
    )
    .await;

    let answer = merge(&server, &[b, a, b], into).await;
    assert_eq!(answer["id"], into);
    // As the caller sees it: four that are ready, untrashed and not sensitive.
    assert_eq!(answer["own_item_count"], 4);

    for (item, expected) in [
        (lone, vec![(into, 30, other), (aside, 7, 1)]),
        (had, vec![(into, 50, 1)]),
        (both, vec![(into, 20, other)]),
        (trashed, vec![(into, 1, 1)]),
        (processing, vec![(into, 2, 1)]),
        (hidden, vec![(into, 3, 1)]),
    ] {
        assert_eq!(pairs(&server, item).await, expected);
        let (at, by) = changed(&server, item).await;
        assert!(at > 5);
        assert_eq!(by, Some(1));
    }
    assert_eq!(
        pairs(&server, untouched).await,
        [(into, 4, 1), (aside, 4, 1)]
    );
    assert_eq!(changed(&server, untouched).await, (5, None));
}

#[tokio::test]
async fn names_and_children_go_to_the_tag_merged_into() {
    let server = TestServer::start().await;
    let top = make(&server, "top", None, &[]).await;
    let into = make(&server, "Into", Some(top), &["Target"]).await;
    let own = make(&server, "own", Some(into), &[]).await;
    let a = make(&server, "Élan", None, &["ÉLANS", "Verve"]).await;
    let child = make(&server, "child", Some(a), &[]).await;
    let deep = make(&server, "deep", Some(child), &[]).await;
    let b = make(&server, "B", Some(top), &[]).await;

    let answer = merge(&server, &[a, b], into).await;
    assert_eq!(answer["name"], "Into");
    assert_eq!(answer["parent"], top);
    assert_eq!(
        sorted(&answer["aliases"]),
        ["B", "Target", "Verve", "ÉLANS", "Élan"]
    );
    assert_eq!(answer["child_count"], 2);
    for (tag, parent) in [(own, into), (child, into), (deep, child)] {
        let found = server.get(&format!("{TAGS}/{tag}")).await.json();
        assert_eq!(found["parent"], parent);
    }
    for gone in [a, b] {
        assert_error(
            &server.get(&format!("{TAGS}/{gone}")).await,
            404,
            "not_found",
        );
    }
}

#[tokio::test]
async fn tags_beneath_one_another_and_beneath_the_target_merge_in_one_request() {
    let server = TestServer::start().await;
    let into = make(&server, "into", None, &[]).await;
    let under = make(&server, "under", Some(into), &[]).await;
    let between = make(&server, "between", Some(under), &[]).await;
    let lower = make(&server, "lower", Some(between), &[]).await;
    let leaf = make(&server, "leaf", Some(lower), &[]).await;
    let a = make(&server, "a", None, &[]).await;
    let b = make(&server, "b", Some(a), &[]).await;
    let c = make(&server, "c", Some(b), &[]).await;

    let answer = merge(&server, &[lower, a, under, b, a], into).await;
    assert_eq!(sorted(&answer["aliases"]), ["a", "b", "lower", "under"]);
    assert_eq!(server.sql_integer("SELECT count(*) FROM tags").await, 4);
    for stays in [between, leaf, c] {
        let found = server.get(&format!("{TAGS}/{stays}")).await.json();
        assert_eq!(found["parent"], into);
    }
}

#[tokio::test]
async fn a_smart_collection_that_names_a_merged_tag_finds_what_the_target_does() {
    let server = TestServer::start().await;
    let into = make(&server, "into", None, &[]).await;
    let old = make(&server, "Old name", None, &["older"]).await;
    let child = make(&server, "child", Some(old), &[]).await;
    tagged(&server, ItemSpec::titled("a"), &[(into, 1, 1)]).await;
    tagged(&server, ItemSpec::titled("b"), &[(old, 1, 1)]).await;
    tagged(&server, ItemSpec::titled("c"), &[(child, 1, 1)]).await;
    let queries = ["into", "\"Old name\"", "older"];
    let mut made = Vec::new();
    for (name, query) in ["0", "1", "2"].into_iter().zip(queries) {
        let body = json!({"name": name, "smart": {"query": query}});
        let reply = server.send(Method::POST, "/api/collections", body).await;
        assert_eq!(reply.status, 201, "{reply:?}");
        made.push((reply.json()["id"].as_i64().unwrap(), query));
    }

    merge(&server, &[old], into).await;
    let mut found = Vec::new();
    for (id, query) in made {
        let path = format!("/api/collections/{id}");
        let collection = server.get(&path).await.json();
        assert_eq!(collection["query"], query);
        assert_eq!(collection["item_count"], 3);
        let reply = server.get(&format!("{path}/items")).await;
        assert_eq!(reply.status, 200, "{reply:?}");
        found.push(reply.json()["items"].clone());
    }
    assert_eq!(found[0].as_array().unwrap().len(), 3);
    assert!(found.iter().all(|items| *items == found[0]));
}

#[tokio::test]
async fn a_refused_merge_applies_nothing_and_naming_no_tags_changes_nothing() {
    let server = TestServer::start().await;
    let a = make(&server, "a", None, &["alias"]).await;
    let b = make(&server, "b", Some(a), &[]).await;
    let into = make(&server, "into", Some(b), &[]).await;
    let c = make(&server, "c", None, &[]).await;
    tagged(&server, ItemSpec::titled("one"), &[(a, 1, 1), (c, 1, 1)]).await;
    let before = everything(&server).await;
    let mut stream = server.events(None).await;
    let many = vec![c; SELECTION_IDS + 1];
    for body in [
        json!({"tags": [c, into], "into": into}),
        // Its parent, and one further up.
        json!({"tags": [c, b], "into": into}),
        json!({"tags": [c, a], "into": into}),
        json!({"tags": many, "into": into}),
        json!({"tags": [c], "into": into, "other": 1}),
        json!({"tags": [c]}),
        json!({"into": into}),
    ] {
        let reply = server.send(Method::POST, MERGE, body).await;
        assert_error(&reply, 400, "invalid_request");
    }
    for body in [
        json!({"tags": [c, 999], "into": into}),
        json!({"tags": [c], "into": 999}),
        json!({"tags": [], "into": 999}),
    ] {
        let reply = server.send(Method::POST, MERGE, body).await;
        assert_error(&reply, 404, "not_found");
    }
    let answer = merge(&server, &[], into).await;
    assert_eq!(answer["id"], into);
    assert_eq!(everything(&server).await, before);
    stream.quiet(&server).await;

    // The most a request may name.
    merge(&server, &many[1..], into).await;
    assert_eq!(server.sql_integer("SELECT count(*) FROM tags").await, 3);
}

#[tokio::test]
async fn a_merge_needs_the_capability_and_tells_of_the_items_it_changed() {
    let server = TestServer::start().await;
    for (path, body) in [
        ("/api/users/1", json!({"sensitive_granted": true})),
        ("/api/me/device", json!({"shows_sensitive": true})),
    ] {
        let reply = server.send(Method::PATCH, path, body).await;
        assert_eq!(reply.status, 200, "{reply:?}");
    }
    // Does not show sensitive items, which it merges all the same.
    let admin = server.pair("Admin", Role::Admin).await;
    let into = make(&server, "into", None, &[]).await;
    let a = make(&server, "a", None, &[]).await;
    let idle = make(&server, "idle", None, &[]).await;
    let inbox = tagged(&server, ItemSpec::titled("i"), &[(a, 1, 1), (into, 1, 1)]).await;
    let trashed = ItemSpec::titled("t").trashed_at(1);
    let trashed = tagged(&server, trashed, &[(a, 1, 1)]).await;
    let hidden = ItemSpec::titled("s").sensitive().triaged();
    let hidden = tagged(&server, hidden, &[(a, 1, 1)]).await;
    tagged(&server, ItemSpec::titled("p").processing(), &[(a, 1, 1)]).await;
    tagged(&server, ItemSpec::titled("own"), &[(into, 1, 1)]).await;
    let device = admin.device.id;
    let told = json!({"type": "tags_changed", "device": device});
    let before = everything(&server).await;
    let mut stream = server.events(None).await;

    for (name, role) in [("Viewer", Role::Viewer), ("Editor", Role::Editor)] {
        let paired = server.pair(name, role).await;
        let body = json!({"tags": [a], "into": into});
        let reply = server
            .device(&paired)
            .send(Method::POST, MERGE, Some(body))
            .await;
        assert_error(&reply, 403, "forbidden");
    }
    assert_eq!(everything(&server).await, before);
    stream.quiet(&server).await;

    let merge_as_admin = async |tag: i64| {
        let body = json!({"tags": [tag], "into": into});
        let reply = server
            .device(&admin)
            .send(Method::POST, MERGE, Some(body))
            .await;
        assert_eq!(reply.status, 200, "{reply:?}");
        reply.json()
    };
    // The admin sees the one in the Inbox and the one that carried `into` alone.
    assert_eq!(merge_as_admin(a).await["own_item_count"], 2);
    whole(&server).await;
    assert_eq!(changed(&server, hidden).await.1, Some(admin.user.id));
    assert_eq!(stream.data().await, told);
    let mut notice = stream.data().await;
    let named = notice["items"].as_array_mut().unwrap();
    named.sort_by_key(Value::to_string);
    let mut expected = [json!(inbox), json!(trashed)];
    expected.sort_by_key(Value::to_string);
    assert_eq!(
        notice,
        json!({"type": "items_changed", "items": expected,
               "places": ["all", "inbox", "trash"], "device": device})
    );
    assert_eq!(
        stream.data().await,
        json!({"type": "items_changed", "items": [hidden], "places": ["all"], "device": device})
    );

    // A tag no item carries tells of tags alone.
    merge_as_admin(idle).await;
    assert_eq!(stream.data().await, told);
    stream.quiet(&server).await;
}

#[tokio::test]
async fn a_merge_over_more_than_500_items_names_none() {
    let server = TestServer::start().await;
    let into = make(&server, "into", None, &[]).await;
    let big = make(&server, "big", None, &[]).await;
    server
        .sql(
            "WITH RECURSIVE s(n) AS (SELECT 1 UNION ALL SELECT n + 1 FROM s WHERE n < 501) \
             INSERT INTO items (id, inbox, sensitive, added_at, changed_at) \
             SELECT unhex(printf('%032x', n)), 0, 0, n, n FROM s",
            vec![],
        )
        .await;
    server
        .sql(
            "INSERT INTO item_tags (tag_id, item_id, added_at) SELECT ?1, id, 0 FROM items",
            vec![big.into()],
        )
        .await;
    let mut stream = server.events(None).await;
    assert_eq!(merge(&server, &[big], into).await["own_item_count"], 501);
    let told = stream.data().await;
    assert_eq!(told["type"], "tags_changed");
    assert_eq!(
        stream.data().await,
        json!({"type": "items_changed", "items": [], "many": true, "places": ["all"],
               "device": told["device"]})
    );
    stream.quiet(&server).await;
}
