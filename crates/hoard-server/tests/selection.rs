//! `PATCH /api/items`, a change over a selection: what it changes and answers, for whom,
//! what it refuses, and what the event streams are told of it.

mod support;

use std::collections::{BTreeMap, BTreeSet};

use hoard_api::{ItemId, Role, SELECTION_IDS};
use hyper::Method;
use serde_json::{Value, json};
use support::{ItemSpec, Paired, Reply, TestServer};

/// An item as the change may alter it: inbox, sensitive, trashed_at, changed_at,
/// changed_by.
type Row = (bool, bool, Option<i64>, i64, Option<i64>);

/// Every item of the library, by its ID.
async fn rows(server: &TestServer) -> BTreeMap<String, Row> {
    server
        .state()
        .database
        .read(|connection| {
            connection
                .prepare(
                    "SELECT id, inbox, sensitive, trashed_at, changed_at, changed_by FROM items",
                )?
                .query_map([], |row| {
                    let id = ItemId::from_bytes(row.get(0)?).to_string();
                    Ok((
                        id,
                        (
                            row.get(1)?,
                            row.get(2)?,
                            row.get(3)?,
                            row.get(4)?,
                            row.get(5)?,
                        ),
                    ))
                })?
                .collect::<rusqlite::Result<_>>()
        })
        .await
        .unwrap()
}

/// The IDs of the items whose rows differ.
fn differing(before: &BTreeMap<String, Row>, after: &BTreeMap<String, Row>) -> BTreeSet<String> {
    assert_eq!(before.len(), after.len());
    before
        .iter()
        .filter(|(id, row)| after[*id] != **row)
        .map(|(id, _)| id.clone())
        .collect()
}

/// Sends the change as `by`.
async fn change(server: &TestServer, by: &Paired, body: Value) -> Reply {
    server
        .device(by)
        .send(Method::PATCH, "/api/items", Some(body))
        .await
}

/// Sends a change that is carried out: the IDs it answers, checked against its count.
async fn changed(server: &TestServer, by: &Paired, body: Value) -> BTreeSet<String> {
    let reply = change(server, by, body).await;
    assert_eq!(reply.status, 200, "{reply:?}");
    let answer = reply.json();
    assert_eq!(answer.as_object().unwrap().len(), 2, "{answer}");
    let ids = strings(&answer["changed"]);
    assert_eq!(answer["count"], ids.len(), "{answer}");
    assert_eq!(answer["changed"].as_array().unwrap().len(), ids.len());
    ids
}

fn strings(ids: &Value) -> BTreeSet<String> {
    ids.as_array()
        .unwrap()
        .iter()
        .map(|id| id.as_str().unwrap().to_owned())
        .collect()
}

fn set(ids: &[ItemId]) -> BTreeSet<String> {
    ids.iter().map(ItemId::to_string).collect()
}

/// An editor who sees sensitive items, and one who does not.
async fn editors(server: &TestServer) -> (Paired, Paired) {
    let seeing = server.pair("Sees", Role::Editor).await;
    let path = format!("/api/users/{}", seeing.user.id);
    let reply = server
        .send(Method::PATCH, &path, json!({"sensitive_granted": true}))
        .await;
    assert_eq!(reply.status, 200, "{reply:?}");
    let reply = server
        .device(&seeing)
        .send(
            Method::PATCH,
            "/api/me/device",
            Some(json!({"shows_sensitive": true})),
        )
        .await;
    assert_eq!(reply.status, 200, "{reply:?}");
    (seeing, server.pair("Blind", Role::Editor).await)
}

/// Makes every item's changed date and changed by ones no change here gives.
async fn unedited(server: &TestServer) {
    server
        .sql("UPDATE items SET changed_at = 1, changed_by = NULL", vec![])
        .await;
}

/// Makes a tag or a collection by `path`; its ID.
async fn made(server: &TestServer, path: &str, body: Value) -> i64 {
    let reply = server.send(Method::POST, path, body).await;
    assert!(matches!(reply.status, 200 | 201), "{reply:?}");
    reply.json()["id"].as_i64().unwrap()
}

#[tokio::test]
async fn a_change_of_named_items_changes_those_that_differ_and_undoes() {
    let server = TestServer::start().await;
    let (seeing, blind) = editors(&server).await;
    for (key, value, same, other) in [
        (
            "inbox",
            false,
            ItemSpec::default().triaged(),
            ItemSpec::default(),
        ),
        (
            "inbox",
            true,
            ItemSpec::default(),
            ItemSpec::default().triaged(),
        ),
        (
            "sensitive",
            true,
            ItemSpec::default().sensitive(),
            ItemSpec::default(),
        ),
        (
            "sensitive",
            false,
            ItemSpec::default(),
            ItemSpec::default().sensitive(),
        ),
        (
            "trashed",
            true,
            ItemSpec::default().trashed_at(5),
            ItemSpec::default(),
        ),
        (
            "trashed",
            false,
            ItemSpec::default(),
            ItemSpec::default().trashed_at(5),
        ),
    ] {
        let what = format!("{key}: {value}");
        let differs = [
            server.add_item(other.clone()).await,
            server.add_item(other.clone()).await,
        ];
        let already = server.add_item(same).await;
        // In the state to change, and not named.
        server.add_item(other.clone()).await;
        let hidden = server.add_item(other.sensitive()).await;
        unedited(&server).await;
        let before = rows(&server).await;

        let gone = ItemId::from_bytes([9; 16]);
        let named = json!([differs[0], already, gone, differs[1], differs[0], hidden]);
        let body = json!({"of": {"items": named}, key: value});
        // What the caller who does not see sensitive items may change of it.
        if key != "sensitive" {
            let answered = changed(&server, &blind, body.clone()).await;
            assert_eq!(answered, set(&differs), "{what}");
            let after = rows(&server).await;
            assert_eq!(differing(&before, &after), answered, "{what}");
            for id in &answered {
                let (inbox, sensitive, trashed_at, changed_at, changed_by) = after[id];
                let now = match key {
                    "inbox" => inbox,
                    _ => trashed_at.is_some(),
                };
                assert_eq!((now, sensitive), (value, false), "{what}");
                assert!(changed_at > 1);
                assert_eq!(changed_by, Some(blind.user.id));
                if key == "trashed" && value {
                    assert_eq!(trashed_at, Some(changed_at));
                }
            }
            let undone = changed(
                &server,
                &blind,
                json!({"of": {"items": answered}, key: !value}),
            )
            .await;
            assert_eq!(undone, answered, "{what}");
        }
        // The caller who sees them reaches the hidden item too, and the undo puts every
        // item back, one that already was as asked left alone.
        let answered = changed(&server, &seeing, body).await;
        let mut expected = set(&differs);
        if key != "sensitive" || !value {
            expected.insert(hidden.to_string());
        }
        assert_eq!(answered, expected, "{what}");
        changed(
            &server,
            &seeing,
            json!({"of": {"items": answered}, key: !value}),
        )
        .await;
        let state = |rows: &BTreeMap<String, Row>| -> Vec<(String, bool, bool, bool)> {
            rows.iter()
                .map(|(id, row)| (id.clone(), row.0, row.1, row.2.is_some()))
                .collect()
        };
        let after = rows(&server).await;
        assert_eq!(state(&after), state(&before), "{what}");
        assert_eq!(
            after[&already.to_string()],
            before[&already.to_string()],
            "{what}"
        );
    }
}

#[tokio::test]
async fn a_caller_who_does_not_see_sensitive_items_cannot_reach_them() {
    let server = TestServer::start().await;
    let (_, blind) = editors(&server).await;
    let plain = server.add_item(ItemSpec::default().added_at(10)).await;
    let hidden = server
        .add_item(ItemSpec::default().sensitive().added_at(10))
        .await;
    unedited(&server).await;
    let before = rows(&server).await;

    // Un-marking by ID, and any change by ID, answers as for an ID that is no item.
    let nothing = json!({"count": 0, "changed": []});
    for body in [
        json!({"sensitive": false}),
        json!({"inbox": false}),
        json!({"trashed": true}),
    ] {
        for id in [hidden, ItemId::from_bytes([9; 16])] {
            let mut body = body.clone();
            body["of"] = json!({"items": [id]});
            let reply = change(&server, &blind, body).await;
            assert_eq!((reply.status, reply.json()), (200, nothing.clone()));
        }
    }
    let everything = json!({"all": {"in": {"place": "all"}, "until": 10}});
    let reply = change(
        &server,
        &blind,
        json!({"of": everything, "sensitive": false}),
    )
    .await;
    assert_eq!(reply.json(), nothing);
    assert_eq!(rows(&server).await, before);

    // Marking works, names what it marked, and cannot be taken back by who marked.
    let marked = changed(
        &server,
        &blind,
        json!({"of": everything, "sensitive": true}),
    )
    .await;
    assert_eq!(marked, set(&[plain]));
    let after = rows(&server).await;
    assert_eq!(differing(&before, &after), marked);
    let reply = change(
        &server,
        &blind,
        json!({"of": {"items": marked}, "sensitive": false}),
    )
    .await;
    assert_eq!(reply.json(), nothing);
    assert_eq!(rows(&server).await, after);
}

/// A library with items in every kind of grid.
struct Filled {
    server: TestServer,
    seeing: Paired,
    blind: Paired,
    tag: i64,
    regular: i64,
    smart: i64,
    items: Vec<ItemId>,
}

/// Gives the item the tag and files it in the collection, as `by`.
async fn organise(server: &TestServer, by: &Paired, tag: i64, collection: i64, item: ItemId) {
    let path = format!("/api/items/{item}/tags");
    let reply = server
        .device(by)
        .send(Method::PATCH, &path, Some(json!({"add": [tag]})))
        .await;
    assert_eq!(reply.status, 200, "{reply:?}");
    let path = format!("/api/collections/{collection}/items");
    let reply = server
        .device(by)
        .send(Method::PATCH, &path, Some(json!({"add": [item]})))
        .await;
    assert_eq!(reply.status, 204, "{reply:?}");
}

async fn filled() -> Filled {
    let server = TestServer::start().await;
    let (seeing, blind) = editors(&server).await;
    let tag = made(&server, "/api/tags", json!({"name": "cat"})).await;
    let regular = made(&server, "/api/collections", json!({"name": "box"})).await;
    let smart = made(
        &server,
        "/api/collections",
        json!({"name": "cats", "smart": {"query": "cat"}}),
    )
    .await;
    let mut items = Vec::new();
    for n in 0..16 {
        let mut spec = ItemSpec::titled(&format!("item {n}")).added_at(100 + n);
        spec.inbox = n % 2 == 0;
        spec.sensitive = n % 5 == 0;
        spec.trashed_at = (n % 4 == 3).then_some(200 + n);
        items.push(server.add_item(spec).await);
    }
    // Filed newest first, so that the collection's order is not that of the dates.
    for item in items.iter().rev().filter(|item| {
        let n = items.iter().position(|other| other == *item).unwrap();
        n % 4 != 3 && n % 3 != 1
    }) {
        organise(&server, &seeing, tag, regular, *item).await;
    }
    Filled {
        server,
        seeing,
        blind,
        tag,
        regular,
        smart,
        items,
    }
}

#[tokio::test]
async fn everything_in_a_grid_is_what_its_range_holds() {
    let Filled {
        server,
        seeing,
        blind,
        tag,
        regular,
        smart,
        ..
    } = filled().await;
    let search = |q: &str, scope: String| {
        (
            format!("/api/search?q={q}&scope={scope}"),
            json!({"search": {"q": q, "scope": scope}}),
        )
    };
    let mut late = 1_000;
    for ((path, within), sorts) in [
        (
            ("/api/places/all/items?".into(), json!({"place": "all"})),
            &["", "title:asc"][..],
        ),
        (
            ("/api/places/inbox/items?".into(), json!({"place": "inbox"})),
            &[""],
        ),
        (
            ("/api/places/trash/items?".into(), json!({"place": "trash"})),
            &["", "title:asc"],
        ),
        (
            (format!("/api/tags/{tag}/items?"), json!({"tag": tag})),
            &[""],
        ),
        (
            (
                format!("/api/collections/{regular}/items?"),
                json!({"collection": regular}),
            ),
            &["", "collection", "title:asc"],
        ),
        (
            (
                format!("/api/collections/{smart}/items?"),
                json!({"collection": smart, "query": "cat"}),
            ),
            &["", "title:asc"],
        ),
        (search("title:item", "all".into()), &["", "title:asc"]),
        (search("title:item", "inbox".into()), &[""]),
        (search("title:item", format!("tag:{tag}")), &[""]),
        (search("title:item", format!("collection:{regular}")), &[""]),
    ] {
        for sort in sorts {
            for by in [&seeing, &blind] {
                let what = format!("{within} by {sort:?} for {}", by.user.name);
                let mut path = format!("{path}&only=ids");
                let mut all = json!({"in": within});
                if !sort.is_empty() {
                    path.push_str(&format!("&sort={sort}"));
                    all["sort"] = json!(sort);
                }
                let range = server.device(by).get(&path).await;
                assert_eq!(range.status, 200, "{what}: {range:?}");
                let range = range.json();
                all["until"] = range["until"].clone();
                let held = strings(&range["ids"]);
                assert!(held.len() > 2, "{what}: {range}");

                // Two that came after the range was read, one of them in the Trash.
                late += 1;
                let item = server
                    .add_item(ItemSpec::titled("item late").added_at(late))
                    .await;
                organise(&server, &seeing, tag, regular, item).await;
                server
                    .add_item(
                        ItemSpec::titled("item late")
                            .added_at(late)
                            .trashed_at(late),
                    )
                    .await;
                unedited(&server).await;
                let before = rows(&server).await;

                // Marking changes the membership of no grid the seeing editor reads.
                let except = held.first().unwrap().clone();
                all["except"] = json!([except, ItemId::from_bytes([9; 16])]);
                let expected: BTreeSet<String> = held
                    .iter()
                    .filter(|id| **id != except && !before[*id].1)
                    .cloned()
                    .collect();
                assert!(!expected.is_empty(), "{what}");
                let answered =
                    changed(&server, by, json!({"of": {"all": all}, "sensitive": true})).await;
                assert_eq!(answered, expected, "{what}");
                assert_eq!(differing(&before, &rows(&server).await), expected, "{what}");

                let undo = json!({"of": {"items": answered}, "sensitive": false});
                assert_eq!(changed(&server, &seeing, undo).await, expected, "{what}");
            }
        }
    }
}

#[tokio::test]
async fn everything_leaves_the_sensitive_items_its_caller_does_not_see() {
    let Filled {
        server,
        seeing,
        blind,
        tag,
        regular,
        smart,
        ..
    } = filled().await;
    // In the state each change below is of, and in every grid named.
    let hidden = server
        .add_item(ItemSpec::titled("item hidden").sensitive().added_at(110))
        .await;
    let plain = server
        .add_item(ItemSpec::titled("item plain").added_at(111))
        .await;
    for item in [hidden, plain] {
        organise(&server, &seeing, tag, regular, item).await;
    }
    for (path, within) in [
        (format!("/api/tags/{tag}/items?"), json!({"tag": tag})),
        (
            format!("/api/collections/{regular}/items?"),
            json!({"collection": regular}),
        ),
        (
            format!("/api/collections/{smart}/items?"),
            json!({"collection": smart, "query": "cat"}),
        ),
        (
            "/api/search?q=title:item".into(),
            json!({"search": {"q": "title:item"}}),
        ),
    ] {
        let path = format!("{path}&only=ids");
        let whole = server.device(&seeing).get(&path).await.json();
        assert!(strings(&whole["ids"]).contains(&hidden.to_string()));
        for (key, value) in [("inbox", false), ("trashed", true)] {
            let what = format!("{key}: {value} in {within}");
            let range = server.device(&blind).get(&path).await.json();
            let before = rows(&server).await;
            let expected: BTreeSet<String> = strings(&range["ids"])
                .into_iter()
                .filter(|id| key == "trashed" || before[id].0)
                .collect();
            assert!(expected.contains(&plain.to_string()), "{what}");
            let all = json!({"in": within, "until": range["until"]});
            let body = json!({"of": {"all": all}, key: value});
            let answered = changed(&server, &blind, body).await;
            let after = rows(&server).await;
            assert_eq!(
                after[&hidden.to_string()],
                before[&hidden.to_string()],
                "{what}"
            );
            assert_eq!(answered, expected, "{what}");
            assert_eq!(differing(&before, &after), expected, "{what}");
            let undo = json!({"of": {"items": answered}, key: !value});
            assert_eq!(changed(&server, &blind, undo).await, expected, "{what}");
        }
    }
}

#[tokio::test]
async fn a_change_that_empties_the_grid_it_names_changes_all_of_it() {
    let Filled { server, seeing, .. } = filled().await;
    for (place, body) in [
        ("inbox", json!({"inbox": false})),
        ("trash", json!({"trashed": false})),
        ("all", json!({"trashed": true})),
    ] {
        let path = format!("/api/places/{place}/items?only=ids");
        let range = server.device(&seeing).get(&path).await.json();
        let mut body = body;
        body["of"] = json!({"all": {"in": {"place": place}, "until": range["until"]}});
        let answered = changed(&server, &seeing, body).await;
        assert_eq!(answered, strings(&range["ids"]), "{place}");
        let range = server.device(&seeing).get(&path).await.json();
        assert_eq!(range["total"], 0, "{place}");
    }
}

#[tokio::test]
async fn a_smart_collection_is_changed_only_by_the_query_it_has() {
    let server = TestServer::start().await;
    let (seeing, _) = editors(&server).await;
    // 23:30 on the 1st in UTC, which is the 2nd an hour to the east.
    let late = server
        .add_item(ItemSpec::default().added_at(1_767_310_200_000))
        .await;
    // Noon on the 2nd in both.
    let noon = server
        .add_item(ItemSpec::default().added_at(1_767_355_200_000))
        .await;
    let query = "added:2026-01-02";
    let smart = made(
        &server,
        "/api/collections",
        json!({"name": "second", "smart": {"query": query}}),
    )
    .await;
    unedited(&server).await;
    let before = rows(&server).await;
    let of = |within: Value| {
        json!({
            "of": {"all": {"in": within, "until": 1_800_000_000_000i64}},
            "inbox": false,
        })
    };
    let reply = change(
        &server,
        &seeing,
        of(json!({"collection": smart, "query": "added:2026-01-01"})),
    )
    .await;
    assert_eq!(reply.status, 409, "{reply:?}");
    assert_eq!(reply.json()["code"], "result_changed");
    assert_eq!(rows(&server).await, before);

    let back = |ids: &BTreeSet<String>| json!({"of": {"items": ids}, "inbox": true});
    for (offset, expected) in [(0, set(&[noon])), (60, set(&[late, noon]))] {
        for within in [
            json!({"collection": smart, "query": query, "utc_offset": offset}),
            json!({"search": {"q": query, "utc_offset": offset}}),
        ] {
            let answered = changed(&server, &seeing, of(within)).await;
            assert_eq!(answered, expected, "{offset}");
            changed(&server, &seeing, back(&answered)).await;
        }
    }
}

#[tokio::test]
async fn what_is_refused_changes_nothing() {
    let Filled {
        server,
        seeing,
        tag,
        regular,
        smart,
        items,
        ..
    } = filled().await;
    let viewer = server.pair("Viewer", Role::Viewer).await;
    // A query that has a mistake by now: the tag it named is gone.
    let dog = made(&server, "/api/tags", json!({"name": "dog"})).await;
    let mistaken = made(
        &server,
        "/api/collections",
        json!({"name": "dogs", "smart": {"query": "dog"}}),
    )
    .await;
    let reply = server
        .request(Method::DELETE, &format!("/api/tags/{dog}"))
        .await;
    assert!(reply.status < 300, "{reply:?}");
    unedited(&server).await;
    let before = rows(&server).await;

    let named = json!({"items": items});
    let all = |within: Value| json!({"all": {"in": within, "until": 5_000}});
    let sorted =
        |within: Value, sort: &str| json!({"all": {"in": within, "until": 5_000, "sort": sort}});
    let too_many = vec![items[0]; SELECTION_IDS + 1];
    for (of, code) in [
        (all(json!({"place": "somewhere"})), "invalid_request"),
        (all(json!({"place": "all", "x": 1})), "invalid_request"),
        (all(json!({"place": "all", "tag": tag})), "invalid_request"),
        (all(json!({"search": {"q": "", "x": 1}})), "invalid_request"),
        (
            all(json!({"search": {"q": "", "scope": format!("collection:{smart}")}})),
            "invalid_request",
        ),
        (
            all(json!({"search": {"q": "", "utc_offset": 5000}})),
            "invalid_request",
        ),
        (
            all(json!({"collection": smart, "query": "cat", "utc_offset": 5000})),
            "invalid_request",
        ),
        (json!({"all": {"in": {"place": "all"}}}), "invalid_request"),
        (
            json!({"all": {"in": {"place": "all"}, "until": 5_000, "x": 1}}),
            "invalid_request",
        ),
        (json!({"items": items, "x": 1}), "invalid_request"),
        (
            sorted(json!({"place": "all"}), "nonsense"),
            "invalid_request",
        ),
        (
            sorted(json!({"place": "all"}), "nokey:asc"),
            "invalid_request",
        ),
        (
            sorted(json!({"place": "all"}), "collection"),
            "invalid_request",
        ),
        (
            sorted(json!({"tag": tag}), "trashed:asc"),
            "invalid_request",
        ),
        (
            sorted(json!({"collection": smart, "query": "cat"}), "collection"),
            "invalid_request",
        ),
        (
            sorted(json!({"search": {"q": ""}}), "trashed:asc"),
            "invalid_request",
        ),
        (all(json!({"collection": smart})), "invalid_request"),
        (
            all(json!({"collection": regular, "query": "cat"})),
            "invalid_request",
        ),
        (json!({"items": too_many}), "invalid_request"),
        (
            json!({"all": {"in": {"place": "all"}, "until": 5_000, "except": too_many}}),
            "invalid_request",
        ),
        (all(json!({"tag": 999})), "not_found"),
        (all(json!({"collection": 999})), "not_found"),
        (all(json!({"collection": 999, "query": "cat"})), "not_found"),
        (
            all(json!({"search": {"q": "", "scope": "tag:999"}})),
            "not_found",
        ),
        (all(json!({"search": {"q": "dog"}})), "invalid_query"),
        (
            all(json!({"collection": mistaken, "query": "dog"})),
            "invalid_query",
        ),
    ] {
        let reply = change(&server, &seeing, json!({"of": of, "trashed": true})).await;
        let shown: String = of.to_string().chars().take(200).collect();
        let status = if code == "not_found" { 404 } else { 400 };
        assert_eq!(reply.status, status, "{shown}: {reply:?}");
        let error = reply.json();
        assert_eq!(error["code"], code, "{shown}: {error}");
        if code == "invalid_query" {
            assert_eq!(error["mistakes"][0]["reason"], "no_such_tag", "{error}");
        }
    }
    for body in [
        json!({"of": named}),
        json!({"of": named, "inbox": false, "trashed": true}),
        json!({"of": named, "inbox": false, "sensitive": true, "trashed": true}),
        json!({"of": named, "inbox": false, "title": "x"}),
        json!({"of": named, "inbox": 1}),
        json!({"inbox": false}),
    ] {
        let reply = change(&server, &seeing, body.clone()).await;
        assert_eq!(reply.status, 400, "{body}: {reply:?}");
        assert_eq!(reply.json()["code"], "invalid_request", "{body}");
    }
    let body = json!({"of": named, "trashed": true});
    let reply = change(&server, &viewer, body.clone()).await;
    assert_eq!(reply.status, 403, "{reply:?}");
    assert_eq!(reply.json()["code"], "forbidden");
    let reply = server
        .network(None)
        .send(Method::PATCH, "/api/items", Some(body))
        .await;
    assert_eq!(reply.status, 401, "{reply:?}");
    assert_eq!(rows(&server).await, before);
}

#[tokio::test]
async fn a_body_of_as_many_ids_as_a_selection_names_is_taken_here_alone() {
    let server = TestServer::start().await;
    let (seeing, _) = editors(&server).await;
    let (first, last) = (
        server.add_item(ItemSpec::default()).await,
        server.add_item(ItemSpec::default()).await,
    );
    let mut ids: Vec<ItemId> = (0..SELECTION_IDS as u64 - 2)
        .map(|n| ItemId::new_v7(n, [7; 10]))
        .collect();
    ids.insert(0, first);
    ids.push(last);
    assert_eq!(ids.len(), SELECTION_IDS);
    let answered = changed(
        &server,
        &seeing,
        json!({"of": {"items": ids}, "inbox": false}),
    )
    .await;
    assert_eq!(answered, set(&[first, last]));
    let all = json!({"in": {"place": "all"}, "until": i64::MAX, "except": ids});
    let body = json!({"of": {"all": all}, "inbox": true});
    assert_eq!(changed(&server, &seeing, body).await, set(&[]));

    // The path's other operation, and an item's own.
    let long = "x".repeat(3 * 1024 * 1024);
    for (method, path, body) in [
        (
            Method::POST,
            "/api/items".to_owned(),
            json!({"uploads": [long]}),
        ),
        (
            Method::PATCH,
            format!("/api/items/{first}"),
            json!({"title": long}),
        ),
    ] {
        let reply = server.device(&seeing).send(method, &path, Some(body)).await;
        assert_eq!(reply.status, 400, "{reply:?}");
        let error = reply.json();
        assert_eq!(error["code"], "invalid_request");
        assert!(
            error["message"].as_str().unwrap().contains("length limit"),
            "{path}: {}",
            error["message"]
        );
    }
}

/// Asserts that `notice` is one of these items, in any order, with these places, made by
/// `by`, and carries nothing else.
fn assert_names(notice: &Value, items: &BTreeSet<String>, places: &[&str], by: &Paired) {
    assert_eq!(strings(&notice["items"]), *items, "{notice}");
    let mut rest = notice.clone();
    rest.as_object_mut().unwrap().remove("items");
    assert_eq!(
        rest,
        json!({"type": "items_changed", "places": places, "device": by.device.id})
    );
}

#[tokio::test]
async fn a_change_is_told_once_with_its_hidden_items_apart() {
    let server = TestServer::start().await;
    let (seeing, blind) = editors(&server).await;
    let plain = [
        server.add_item(ItemSpec::default()).await,
        server.add_item(ItemSpec::default().triaged()).await,
    ];
    let hidden = [
        server.add_item(ItemSpec::default().sensitive()).await,
        server
            .add_item(ItemSpec::default().sensitive().triaged())
            .await,
    ];
    let processing = server.add_item(ItemSpec::default().processing()).await;
    let mut sees = server.device(&seeing).events(None).await;
    let mut does_not = server.device(&blind).events(None).await;
    let every = json!({"items": [plain[0], plain[1], hidden[0], hidden[1], processing]});

    // The processing item is changed, and in no notice.
    let answered = changed(&server, &seeing, json!({"of": every, "trashed": true})).await;
    assert_eq!(answered.len(), 5);
    let places = ["all", "inbox", "trash"];
    assert_names(&sees.data().await, &set(&plain), &places, &seeing);
    assert_names(&sees.data().await, &set(&hidden), &places, &seeing);
    assert_names(&does_not.data().await, &set(&plain), &places, &seeing);

    // A change of nothing, and one of a processing item alone, tell nothing.
    assert!(
        changed(&server, &seeing, json!({"of": every, "trashed": true}))
            .await
            .is_empty()
    );
    let alone = json!({"of": {"items": [processing]}, "sensitive": true});
    assert_eq!(changed(&server, &seeing, alone).await.len(), 1);
    sees.quiet(&server).await;
    does_not.quiet(&server).await;

    // In the Trash, out of the Inbox: the Trash alone.
    let of = json!({"items": [plain[0]]});
    changed(&server, &seeing, json!({"of": of, "inbox": false})).await;
    for stream in [&mut sees, &mut does_not] {
        assert_names(&stream.data().await, &set(&plain[..1]), &["trash"], &seeing);
    }

    // Marked or un-marked, everyone hears of it, in one notice.
    let of = json!({"items": [plain[0]]});
    changed(&server, &seeing, json!({"of": of, "inbox": true})).await;
    changed(&server, &seeing, json!({"of": every, "trashed": false})).await;
    does_not.data().await;
    assert_names(&does_not.data().await, &set(&plain), &places, &seeing);
    sees.data().await;
    sees.data().await;
    sees.data().await;
    changed(&server, &seeing, json!({"of": every, "sensitive": false})).await;
    changed(&server, &blind, json!({"of": every, "sensitive": true})).await;
    let both: BTreeSet<String> = set(&plain).union(&set(&hidden)).cloned().collect();
    for stream in [&mut sees, &mut does_not] {
        let places = ["all", "inbox"];
        assert_names(&stream.data().await, &set(&hidden), &places, &seeing);
        assert_names(&stream.data().await, &both, &places, &blind);
        stream.quiet(&server).await;
    }
}

#[tokio::test]
async fn a_notice_of_more_than_500_items_names_none() {
    let server = TestServer::start().await;
    let (seeing, blind) = editors(&server).await;
    // 501 items not sensitive, then 501 sensitive.
    server
        .sql(
            "WITH RECURSIVE seq(n) AS (SELECT 1 UNION ALL SELECT n + 1 FROM seq WHERE n < 1002) \
             INSERT INTO items (id, inbox, sensitive, added_at, changed_at) \
             SELECT unhex(printf('%032x', n)), 1, n > 501, n, n FROM seq",
            vec![],
        )
        .await;
    let mut sees = server.device(&seeing).events(None).await;
    let mut does_not = server.device(&blind).events(None).await;
    let everything = |until: i64, except: Value| json!({"all": {"in": {"place": "all"}, "until": until, "except": except}});
    let many = json!({
        "type": "items_changed",
        "items": [],
        "many": true,
        "places": ["all", "inbox"],
        "device": seeing.device.id,
    });

    let of = everything(500, json!([]));
    let answered = changed(&server, &seeing, json!({"of": of, "inbox": false})).await;
    assert_eq!(answered.len(), 500);
    for stream in [&mut sees, &mut does_not] {
        assert_names(&stream.data().await, &answered, &["all", "inbox"], &seeing);
    }

    let of = everything(501, json!([]));
    changed(&server, &seeing, json!({"of": of, "inbox": true})).await;
    sees.data().await;
    does_not.data().await;
    let answered = changed(&server, &seeing, json!({"of": of, "inbox": false})).await;
    assert_eq!(answered.len(), 501);
    assert_eq!(sees.data().await, many);
    assert_eq!(does_not.data().await, many);

    // Each notice is judged by its own items: 501 hidden ones, and one that is not.
    let back = json!({"of": {"items": [answered.first().unwrap()]}, "inbox": true});
    changed(&server, &seeing, back).await;
    sees.data().await;
    does_not.data().await;
    let of = everything(1002, json!([]));
    let answered_all = changed(&server, &seeing, json!({"of": of, "inbox": false})).await;
    assert_eq!(answered_all.len(), 502);
    let one = [answered.first().unwrap().clone()].into();
    assert_names(&sees.data().await, &one, &["all", "inbox"], &seeing);
    assert_eq!(sees.data().await, many);
    assert_names(&does_not.data().await, &one, &["all", "inbox"], &seeing);
    sees.quiet(&server).await;
    does_not.quiet(&server).await;
}
