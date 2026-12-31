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
    assert_eq!(reply.status, 200, "{reply:?}");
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

/// The tags each item carries itself, by its ID.
async fn carried(server: &TestServer) -> BTreeMap<String, BTreeSet<i64>> {
    let mut carried: BTreeMap<_, _> = rows(server)
        .await
        .into_keys()
        .map(|id| (id, BTreeSet::new()))
        .collect();
    let pairs: Vec<(String, i64)> = server
        .state()
        .database
        .read(|connection| {
            connection
                .prepare("SELECT item_id, tag_id FROM item_tags")?
                .query_map([], |row| {
                    Ok((ItemId::from_bytes(row.get(0)?).to_string(), row.get(1)?))
                })?
                .collect::<rusqlite::Result<_>>()
        })
        .await
        .unwrap();
    for (item, tag) in pairs {
        carried.get_mut(&item).unwrap().insert(tag);
    }
    carried
}

/// What is stored for the field on each item that has a value, by the item's ID: a column
/// of `items`, or a custom field by its key.
async fn stored(server: &TestServer, key: &str) -> BTreeMap<String, rusqlite::types::Value> {
    let column = match key {
        "date" => "content_at",
        key => key,
    };
    let sql = if ["rating", "artist", "album", "source", "date"].contains(&key) {
        format!("SELECT id, {column} FROM items WHERE {column} IS NOT NULL")
    } else {
        format!(
            "SELECT item_id, coalesce(text_value, number_value, integer_value, choice_id) \
             FROM item_fields WHERE field_id = (SELECT id FROM fields WHERE key = '{key}')"
        )
    };
    server
        .state()
        .database
        .read(move |connection| {
            connection
                .prepare(&sql)?
                .query_map([], |row| {
                    Ok((ItemId::from_bytes(row.get(0)?).to_string(), row.get(1)?))
                })?
                .collect::<rusqlite::Result<_>>()
        })
        .await
        .unwrap()
}

/// Sends an edit that is carried out; its whole answer, `changed` checked against `count`.
async fn edited(server: &TestServer, by: &Paired, body: Value) -> Value {
    let reply = change(server, by, body).await;
    assert_eq!(reply.status, 200, "{reply:?}");
    let answer = reply.json();
    assert_eq!(
        answer["count"],
        strings(&answer["changed"]).len(),
        "{answer}"
    );
    answer
}

/// Sets one item's field through its own operation.
async fn set_field(server: &TestServer, item: ItemId, key: &str, value: &Value) {
    let reply = server
        .send(
            Method::PATCH,
            &format!("/api/items/{item}/fields"),
            json!({"set": [{"key": key, "value": value}]}),
        )
        .await;
    assert_eq!(reply.status, 204, "{key} {value}: {reply:?}");
}

async fn define(server: &TestServer, body: Value) -> i64 {
    made(server, "/api/fields", body).await
}

/// Lets the owner's own device see sensitive items.
async fn owner_sees(server: &TestServer) {
    let reply = server
        .send(
            Method::PATCH,
            "/api/me/device",
            json!({"shows_sensitive": true}),
        )
        .await;
    assert_eq!(reply.status, 200, "{reply:?}");
}

#[tokio::test]
async fn a_tag_is_given_to_the_items_that_lack_it_and_taken_off_those_alone() {
    let server = TestServer::start().await;
    let (seeing, blind) = editors(&server).await;
    let cat = made(&server, "/api/tags", json!({"name": "Cat"})).await;
    let kitten = made(
        &server,
        "/api/tags",
        json!({"name": "Kitten", "parent": cat}),
    )
    .await;
    let reply = server
        .send(
            Method::PATCH,
            &format!("/api/tags/{cat}"),
            json!({"add_aliases": ["Feline"]}),
        )
        .await;
    assert_eq!(reply.status, 200, "{reply:?}");
    let (bare, has, beneath, other) = (
        server.add_item(ItemSpec::default()).await,
        server.add_item(ItemSpec::default()).await,
        server.add_item(ItemSpec::default()).await,
        server.add_item(ItemSpec::default()).await,
    );
    let trashed = server.add_item(ItemSpec::default().trashed_at(5)).await;
    let hidden = server.add_item(ItemSpec::default().sensitive()).await;
    for (item, tag) in [(has, cat), (beneath, kitten)] {
        let of = json!({"items": [item]});
        edited(&server, &seeing, json!({"of": of, "add_tag": tag})).await;
    }
    unedited(&server).await;
    let before = rows(&server).await;
    let tags_before = carried(&server).await;
    let gone = ItemId::from_bytes([9; 16]);
    let of = json!({"items": [bare, has, beneath, trashed, hidden, gone, bare]});

    for choice in [json!(cat), json!(" cAT "), json!("feline")] {
        let answer = edited(&server, &blind, json!({"of": of, "add_tag": choice})).await;
        let given = set(&[bare, beneath, trashed]);
        assert_eq!(strings(&answer["changed"]), given, "{choice}");
        assert_eq!(answer["tag"], json!({"id": cat, "name": "Cat"}));
        assert_eq!(answer.as_object().unwrap().len(), 3, "{answer}");
        let after = rows(&server).await;
        let tags_after = carried(&server).await;
        for id in after.keys() {
            let mut tags = tags_before[id].clone();
            if given.contains(id) {
                tags.insert(cat);
                assert!(after[id].3 > 1);
                assert_eq!(after[id].4, Some(blind.user.id));
            } else {
                assert_eq!(after[id], before[id]);
            }
            assert_eq!(tags_after[id], tags, "{choice}");
        }
        assert_eq!(
            server
                .sql_integer(&format!(
                    "SELECT count(*) FROM item_tags WHERE tag_id = {cat} AND added_at > 1 \
                     AND added_by = {}",
                    blind.user.id
                ))
                .await,
            3
        );
        // Taken off exactly those it was given to, and none beneath it.
        let undo = json!({"of": {"items": answer["changed"]}, "remove_tag": cat});
        assert_eq!(changed(&server, &blind, undo).await, given);
        assert_eq!(carried(&server).await, tags_before);
        unedited(&server).await;
    }

    // Everything named that carries the tag itself loses it, and the rest is as it was.
    let removal = json!({"of": of, "remove_tag": cat});
    assert_eq!(changed(&server, &blind, removal.clone()).await, set(&[has]));
    let after = rows(&server).await;
    assert_eq!(differing(&before, &after), set(&[has]));
    assert_eq!(
        carried(&server).await[&beneath.to_string()],
        [kitten].into()
    );
    assert!(changed(&server, &blind, removal).await.is_empty());
    assert_eq!(rows(&server).await, after);
    assert_eq!(after[&other.to_string()], before[&other.to_string()]);

    // An ID that is no tag.
    let tags_before = carried(&server).await;
    for key in ["add_tag", "remove_tag"] {
        let reply = change(&server, &seeing, json!({"of": of, key: 999})).await;
        assert_eq!(reply.status, 404, "{reply:?}");
        assert_eq!(reply.json()["code"], "not_found");
    }
    for name in ["", "a\tb", &"x".repeat(200)] {
        let reply = change(&server, &seeing, json!({"of": of, "add_tag": name})).await;
        assert_eq!(reply.status, 400, "{reply:?}");
    }
    assert_eq!(carried(&server).await, tags_before);
    assert_eq!(rows(&server).await, after);
}

#[tokio::test]
async fn a_name_no_tag_has_makes_a_tag_which_is_told_before_the_items() {
    let server = TestServer::start().await;
    let (seeing, _) = editors(&server).await;
    let item = server.add_item(ItemSpec::default()).await;
    let processing = server.add_item(ItemSpec::default().processing()).await;
    let mut events = server.device(&seeing).events(None).await;
    let add = json!({"of": {"items": [item, processing]}, "add_tag": " New "});
    let answer = edited(&server, &seeing, add.clone()).await;
    assert_eq!(answer["count"], 2);
    let tag = answer["tag"].clone();
    assert_eq!(tag["name"], "New");
    let made = server.get(&format!("/api/tags/{}", tag["id"])).await.json();
    assert_eq!(made["parent"], Value::Null);
    assert_eq!(
        events.data().await,
        json!({"type": "tags_changed", "device": seeing.device.id})
    );
    let places = ["all", "inbox"];
    assert_names(&events.data().await, &set(&[item]), &places, &seeing);
    // Nothing is told of the same again.
    assert_eq!(edited(&server, &seeing, add).await["count"], 0);
    events.quiet(&server).await;
}

/// Every field an edit over a selection takes, with values that differ, each as an item
/// answers it. The custom fields' keys are their types'.
fn fields() -> Vec<(&'static str, Vec<Value>)> {
    vec![
        ("rating", vec![json!(1), json!(5)]),
        (
            "artist",
            vec![json!("Ann"), json!("ann"), json!(" Ann\u{0}é ")],
        ),
        ("album", vec![json!("One"), json!("Two")]),
        (
            "source",
            vec![json!("https://a.example/ü"), json!("a \"shelf\"\n")],
        ),
        (
            "date",
            vec![json!(0), json!(-5), json!(1_700_000_000_123i64)],
        ),
        ("words", vec![json!("1"), json!("true"), json!("x")]),
        (
            "number",
            vec![
                json!(3.0),
                json!(0.1),
                json!(1e300),
                json!(9.627541611999899e-189),
            ],
        ),
        ("day", vec![json!(7), json!(1_700_000_000_123i64)]),
        ("url", vec![json!("a:b"), json!("https://b.example")]),
        ("choice", vec![json!("Happy"), json!("Sad")]),
        ("yes_no", vec![json!(true), json!(false)]),
    ]
}

async fn define_each(server: &TestServer) {
    for (key, kind) in [
        ("words", "text"),
        ("number", "number"),
        ("day", "date"),
        ("url", "url"),
        ("yes_no", "yes_no"),
    ] {
        define(server, json!({"key": key, "name": key, "type": kind})).await;
    }
    define(
        server,
        json!({"key": "choice", "name": "choice", "type": "choice", "choices": ["Happy", "Sad"]}),
    )
    .await;
}

/// `was` as a map from each item to the value it is named with, checked to have one entry
/// for each value and each item once.
fn by_item(was: &Value) -> BTreeMap<String, Value> {
    let mut items = BTreeMap::new();
    let mut values = BTreeSet::new();
    for entry in was.as_array().unwrap() {
        assert!(values.insert(entry["value"].to_string()), "{was}");
        let named = entry["items"].as_array().unwrap();
        assert!(!named.is_empty(), "{was}");
        for id in named {
            let id = id.as_str().unwrap().to_owned();
            assert!(items.insert(id, entry["value"].clone()).is_none(), "{was}");
        }
    }
    items
}

#[tokio::test]
async fn a_field_is_set_or_cleared_and_every_value_it_replaced_is_put_back() {
    let server = TestServer::start().await;
    let (_, blind) = editors(&server).await;
    define_each(&server).await;
    owner_sees(&server).await;
    let mut items = Vec::new();
    for _ in 0..10 {
        items.push(server.add_item(ItemSpec::default()).await);
    }
    let hidden = server.add_item(ItemSpec::default().sensitive()).await;
    let gone = ItemId::from_bytes([9; 16]);
    for (key, values) in fields() {
        // The last two hold none.
        let mut held: BTreeMap<String, Value> = BTreeMap::new();
        for (index, item) in items.iter().enumerate() {
            let value = values.get(index % (values.len() + 1)).filter(|_| index < 8);
            if let Some(value) = value {
                set_field(&server, *item, key, value).await;
            }
            held.insert(item.to_string(), value.cloned().unwrap_or(Value::Null));
        }
        set_field(&server, hidden, key, &values[0]).await;
        unedited(&server).await;
        let at_first = stored(&server, key).await;
        let before = rows(&server).await;
        let of = json!({"items": items.iter().chain([&hidden, &gone]).collect::<Vec<_>>()});

        for new in [values[1].clone(), Value::Null] {
            let what = format!("{key} to {new}");
            let body = json!({"of": of, "field": {"key": key.to_uppercase(), "value": new}});
            let answer = edited(&server, &blind, body.clone()).await;
            assert_eq!(answer.as_object().unwrap().len(), 3, "{what}: {answer}");
            let was = by_item(&answer["was"]);
            let expected: BTreeMap<_, _> = held
                .iter()
                .filter(|(_, value)| **value != new)
                .map(|(id, value)| (id.clone(), value.clone()))
                .collect();
            assert_eq!(was, expected, "{what}");
            assert_eq!(
                strings(&answer["changed"]),
                was.keys().cloned().collect(),
                "{what}"
            );
            assert_eq!(
                differing(&before, &rows(&server).await),
                was.keys().cloned().collect(),
                "{what}"
            );
            for item in &items {
                let read = server.get(&format!("/api/items/{item}")).await.json();
                let read = match key {
                    "date" => read["content_at"].clone(),
                    "rating" | "artist" | "album" | "source" => read[key].clone(),
                    _ => read["fields"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .find(|field| field["key"] == key)
                        .map_or(Value::Null, |field| field["value"].clone()),
                };
                assert_eq!(read, new, "{what}");
            }
            assert_eq!(edited(&server, &blind, body).await["was"], json!([]));

            // Whatever the items hold by then.
            set_field(&server, items[1], key, &values[0]).await;
            let mut was = answer["was"].clone();
            was.as_array_mut()
                .unwrap()
                .push(json!({"value": values[1], "items": [hidden, gone]}));
            let undo = json!({"restore": {"key": key, "was": was}});
            let answer = edited(&server, &blind, undo).await;
            assert_eq!(answer.as_object().unwrap().len(), 2, "{what}: {answer}");
            assert!(!strings(&answer["changed"]).contains(&hidden.to_string()));
            // As it was, but for an item the undo does not name, set since.
            let mut expected = at_first.clone();
            if !expected.contains_key(&items[1].to_string()) || held[&items[1].to_string()] == new {
                let now = stored(&server, key).await[&items[1].to_string()].clone();
                expected.insert(items[1].to_string(), now);
            }
            assert_eq!(stored(&server, key).await, expected, "{what}");
            set_field_or_clear(&server, items[1], key, &held[&items[1].to_string()]).await;
            assert_eq!(stored(&server, key).await, at_first, "{what}");
            unedited(&server).await;
        }
    }
}

async fn set_field_or_clear(server: &TestServer, item: ItemId, key: &str, value: &Value) {
    if !value.is_null() {
        return set_field(server, item, key, value).await;
    }
    let reply = server
        .send(
            Method::PATCH,
            &format!("/api/items/{item}/fields"),
            json!({"clear": [key]}),
        )
        .await;
    assert_eq!(reply.status, 204, "{reply:?}");
}

#[tokio::test]
async fn an_edit_that_is_refused_changes_nothing() {
    let server = TestServer::start().await;
    let (seeing, _) = editors(&server).await;
    let viewer = server.pair("Viewer", Role::Viewer).await;
    define_each(&server).await;
    let gone = define(
        &server,
        json!({"key": "gone", "name": "gone", "type": "text"}),
    )
    .await;
    let retyped = define(
        &server,
        json!({"key": "retyped", "name": "r", "type": "text"}),
    )
    .await;
    let removed = define(
        &server,
        json!({"key": "removed", "name": "m", "type": "choice", "choices": ["Kept", "Not"]}),
    )
    .await;
    let items = [
        server.add_item(ItemSpec::default()).await,
        server.add_item(ItemSpec::default()).await,
    ];
    let of = json!({"items": items});

    // What a change answered before the field, its type or its choice went.
    let mut stale = Vec::new();
    for (key, value) in [("gone", "a"), ("retyped", "b"), ("removed", "not")] {
        set_field(&server, items[0], key, &json!(value)).await;
        let clear = json!({"of": of, "field": {"key": key, "value": null}});
        let mut was = edited(&server, &seeing, clear).await["was"].clone();
        // The entry that is refused is not the first.
        let first = json!({"value": null, "items": [items[1]]});
        was.as_array_mut().unwrap().insert(0, first);
        stale.push(json!({"restore": {"key": key, "was": was}}));
    }
    let reply = server
        .request(Method::DELETE, &format!("/api/fields/{gone}"))
        .await;
    assert_eq!(reply.status, 204, "{reply:?}");
    let reply = server
        .send(
            Method::PATCH,
            &format!("/api/fields/{retyped}"),
            json!({"type": "number"}),
        )
        .await;
    assert_eq!(reply.status, 200, "{reply:?}");
    let choices = server.get("/api/fields").await.json();
    let choice = choices
        .as_array()
        .unwrap()
        .iter()
        .find(|field| field["id"] == removed)
        .unwrap()["choices"][1]["id"]
        .clone();
    let reply = server
        .send(
            Method::PATCH,
            &format!("/api/fields/{removed}"),
            json!({"remove_choices": [choice]}),
        )
        .await;
    assert_eq!(reply.status, 200, "{reply:?}");
    set_field(&server, items[1], "retyped", &json!(4)).await;
    set_field(&server, items[1], "removed", &json!("kept")).await;

    set_field(&server, items[0], "rating", &json!(2)).await;
    unedited(&server).await;
    let before = rows(&server).await;
    let mut held = Vec::new();
    for key in ["rating", "retyped", "removed", "words"] {
        held.push(stored(&server, key).await);
    }
    let field = |key: &str, value: Value| json!({"of": of, "field": {"key": key, "value": value}});
    let restore = |key: &str, was: Value| json!({"restore": {"key": key, "was": was}});
    let too_many: Vec<ItemId> = (0..=SELECTION_IDS as u64)
        .map(|n| ItemId::new_v7(n, [7; 10]))
        .collect();
    let mut refused = stale;
    refused.extend([
        field("title", json!("x")),
        field("Title", json!(null)),
        field("description", json!("x")),
        field("added", json!(1)),
        field("nope", json!("x")),
        field("nope", json!(null)),
        field("rating", json!(6)),
        field("rating", json!("3")),
        field("rating", json!(3.0)),
        field("artist", json!("x".repeat(1_001))),
        field("source", json!(1)),
        field("date", json!("2020")),
        field("words", json!(1)),
        field("number", json!("1")),
        field("day", json!(1.5)),
        field("url", json!("nowhere")),
        field("choice", json!("Angry")),
        field("yes_no", json!(1)),
        json!({"of": of, "field": {"key": "rating"}}),
        restore("title", json!([{"value": "x", "items": [items[0]]}])),
        restore("description", json!([])),
        restore("nope", json!([])),
        restore(
            "rating",
            json!([{"value": 3, "items": [items[0]]}, {"value": 6, "items": [items[1]]}]),
        ),
        restore(
            "rating",
            json!([{"value": 3, "items": [items[0], items[0]]}]),
        ),
        restore(
            "rating",
            json!([{"value": 3, "items": items}, {"value": null, "items": [items[0]]}]),
        ),
        restore("rating", json!([{"value": 3, "items": too_many}])),
        json!({"of": of, "restore": {"key": "rating", "was": []}}),
        json!({"add_tag": "x"}),
        json!({"remove_tag": 1}),
        json!({"field": {"key": "rating", "value": 3}}),
        json!({"of": of, "add_tag": "x", "field": {"key": "rating", "value": 3}}),
        json!({"of": of, "inbox": false, "remove_tag": 1}),
        json!({"of": of, "add_tag": ["x"]}),
        json!({"of": of, "remove_tag": "x"}),
    ]);
    for body in refused {
        let shown: String = body.to_string().chars().take(200).collect();
        let reply = change(&server, &seeing, body).await;
        assert_eq!(reply.status, 400, "{shown}: {reply:?}");
        assert_eq!(reply.json()["code"], "invalid_request", "{shown}");
    }
    for body in [
        json!({"of": of, "add_tag": "x"}),
        json!({"of": of, "remove_tag": 1}),
        field("rating", json!(3)),
        restore("rating", json!([])),
    ] {
        let reply = change(&server, &viewer, body.clone()).await;
        assert_eq!(reply.status, 403, "{body}: {reply:?}");
        assert_eq!(reply.json()["code"], "forbidden");
    }
    assert_eq!(rows(&server).await, before);
    for (key, held) in ["rating", "retyped", "removed", "words"].iter().zip(held) {
        assert_eq!(stored(&server, key).await, held, "{key}");
    }
    assert_eq!(server.sql_integer("SELECT count(*) FROM tags").await, 0);
}

/// Each edit makes its own selection's query false, and still changes everything in it.
#[tokio::test]
async fn an_edit_that_takes_its_items_out_of_the_query_changes_all_of_them() {
    let server = TestServer::start().await;
    let (seeing, _) = editors(&server).await;
    define(
        &server,
        json!({"key": "mood", "name": "mood", "type": "text"}),
    )
    .await;
    let tag = made(&server, "/api/tags", json!({"name": "cat"})).await;
    let mut items = Vec::new();
    for n in 0..5 {
        items.push(server.add_item(ItemSpec::default().added_at(100 + n)).await);
    }
    let of = json!({"items": items});
    for body in [
        json!({"of": of, "add_tag": tag}),
        json!({"of": of, "field": {"key": "rating", "value": 3}}),
        json!({"of": of, "field": {"key": "mood", "value": "low"}}),
    ] {
        assert_eq!(changed_ids(&server, &seeing, body).await, set(&items));
    }
    made(&server, "/api/tags", json!({"name": "owl"})).await;
    let within = |within: Value| json!({"all": {"in": within, "until": 1_000}});
    let search = |q: &str| within(json!({"search": {"q": q}}));
    for body in [
        json!({"of": search("rating:3"), "field": {"key": "rating", "value": 4}}),
        json!({"of": search("mood:low"), "field": {"key": "mood", "value": "high"}}),
        json!({"of": search("mood:high"), "field": {"key": "mood", "value": null}}),
        json!({"of": search("changed:1970-01-01"), "field": {"key": "artist", "value": "Ann"}}),
        json!({"of": search("changed:1970-01-01"), "add_tag": "dog"}),
        json!({"of": search("-owl"), "add_tag": "owl"}),
        json!({"of": search("cat dog"), "remove_tag": tag}),
    ] {
        unedited(&server).await;
        let answered = changed_ids(&server, &seeing, body.clone()).await;
        assert_eq!(answered, set(&items), "{body}");
        assert!(rows(&server).await.values().all(|row| row.3 > 1), "{body}");
    }
    let add = json!({"of": of, "add_tag": tag});
    assert_eq!(changed_ids(&server, &seeing, add).await, set(&items));
    let remove = json!({"of": within(json!({"tag": tag})), "remove_tag": tag});
    assert_eq!(changed_ids(&server, &seeing, remove).await, set(&items));
}

async fn changed_ids(server: &TestServer, by: &Paired, body: Value) -> BTreeSet<String> {
    strings(&edited(server, by, body).await["changed"])
}

#[tokio::test]
async fn an_edit_is_told_once_with_its_hidden_items_apart() {
    let server = TestServer::start().await;
    let (seeing, blind) = editors(&server).await;
    let plain = [
        server.add_item(ItemSpec::default()).await,
        server.add_item(ItemSpec::default().trashed_at(5)).await,
    ];
    let hidden = server
        .add_item(ItemSpec::default().sensitive().triaged())
        .await;
    let processing = server.add_item(ItemSpec::default().processing()).await;
    let tag = made(&server, "/api/tags", json!({"name": "cat"})).await;
    let mut sees = server.device(&seeing).events(None).await;
    let mut does_not = server.device(&blind).events(None).await;
    let of = json!({"items": [plain[0], plain[1], hidden, processing]});
    let field = json!({"of": of, "field": {"key": "rating", "value": 3}});
    let answer = edited(&server, &seeing, field.clone()).await;
    assert_eq!(answer["count"], 4);
    let undo = json!({"restore": {"key": "rating", "was": answer["was"]}});
    for body in [
        json!({"of": of, "add_tag": tag}),
        json!({"of": of, "remove_tag": tag}),
        undo,
    ] {
        assert_eq!(edited(&server, &seeing, body).await["count"], 4);
    }
    for _ in 0..4 {
        let places = ["all", "inbox", "trash"];
        assert_names(&sees.data().await, &set(&plain), &places, &seeing);
        assert_names(&sees.data().await, &set(&[hidden]), &["all"], &seeing);
        assert_names(&does_not.data().await, &set(&plain), &places, &seeing);
    }
    let alone = json!({"of": {"items": [processing]}, "add_tag": tag});
    assert_eq!(edited(&server, &seeing, alone).await["count"], 1);
    sees.quiet(&server).await;
    does_not.quiet(&server).await;
}

/// Sources of 10,000 characters, whose values are together just short enough to be sent
/// back, and then too long.
#[tokio::test]
async fn replaced_values_are_answered_only_when_they_can_be_sent_back() {
    let server = TestServer::start().await;
    let (seeing, _) = editors(&server).await;
    server
        .sql(
            "WITH RECURSIVE seq(n) AS (SELECT 1 UNION ALL SELECT n + 1 FROM seq WHERE n < 1700) \
             INSERT INTO items (id, source, added_at, changed_at) \
             SELECT unhex(printf('%032x', n)), printf('%010000d', n), n, n FROM seq",
            vec![],
        )
        .await;
    let held = stored(&server, "source").await;
    let clear = |until: i64| {
        json!({
            "of": {"all": {"in": {"place": "all"}, "until": until}},
            "field": {"key": "source", "value": null},
        })
    };
    let answer = edited(&server, &seeing, clear(1_600)).await;
    assert_eq!(answer["count"], 1_600);
    let undo = json!({"restore": {"key": "source", "was": answer["was"]}});
    assert_eq!(edited(&server, &seeing, undo).await["count"], 1_600);
    assert_eq!(stored(&server, "source").await, held);

    let answer = edited(&server, &seeing, clear(1_700)).await;
    assert_eq!(answer["count"], 1_700);
    assert_eq!(answer["was"], Value::Null);
    assert!(answer.as_object().unwrap().contains_key("was"));
    assert!(stored(&server, "source").await.is_empty());
}

/// The summary of the selection, for `by`.
async fn summary(server: &TestServer, by: &Paired, of: Value) -> Value {
    let reply = server
        .device(by)
        .send(Method::POST, "/api/items/summary", Some(json!({"of": of})))
        .await;
    assert_eq!(reply.status, 200, "{reply:?}");
    reply.json()
}

#[tokio::test]
async fn a_summary_says_what_a_selection_has_in_common() {
    let server = TestServer::start().await;
    let (seeing, blind) = editors(&server).await;
    owner_sees(&server).await;
    define_each(&server).await;
    // By name: choice, day, number, url, words, yes_no.
    let listed: Vec<String> = server
        .get("/api/fields")
        .await
        .json()
        .as_array()
        .unwrap()
        .iter()
        .map(|field| field["key"].as_str().unwrap().to_owned())
        .collect();
    let order: Vec<&str> = ["rating", "artist", "album", "source", "date"]
        .into_iter()
        .chain(listed.iter().map(String::as_str))
        .collect();
    let with = |held: &dyn Fn(&str) -> Value| -> Value {
        order
            .iter()
            .map(|key| {
                let mut field = held(key);
                field["key"] = json!(key);
                field
            })
            .collect()
    };
    let none = with(&|_| json!({"held": "none"}));
    let mixed = with(&|_| json!({"held": "mixed"}));
    let values: BTreeMap<_, _> = fields().into_iter().collect();
    let same = with(&|key| json!({"held": "same", "value": values[key][0]}));

    let animal = made(&server, "/api/tags", json!({"name": "animal"})).await;
    let insect = json!({"name": "insect", "parent": animal});
    let insect = made(&server, "/api/tags", insect).await;
    let ant = json!({"name": "ant", "parent": insect});
    let (zebra, ant, some) = (
        made(&server, "/api/tags", json!({"name": "Zebra"})).await,
        made(&server, "/api/tags", ant).await,
        made(&server, "/api/tags", json!({"name": "some"})).await,
    );
    let mut items = Vec::new();
    for _ in 0..2 {
        items.push(server.add_item(ItemSpec::default().added_at(10)).await);
    }
    let differs = server
        .add_item(ItemSpec::default().sensitive().added_at(10))
        .await;
    let bare = server.add_item(ItemSpec::default().added_at(11)).await;
    let trashed = server.add_item(ItemSpec::default().trashed_at(5)).await;
    for (key, values) in &values {
        for item in &items {
            set_field(&server, *item, key, &values[0]).await;
        }
        set_field(&server, differs, key, &values[1]).await;
    }
    for (tag, on) in [
        (zebra, vec![items[0], items[1], differs]),
        (ant, vec![items[0], items[1], differs]),
        (some, vec![items[0]]),
    ] {
        let body = json!({"of": {"items": on}, "add_tag": tag});
        edited(&server, &seeing, body).await;
    }
    let path = json!([{"id": animal, "name": "animal"}, {"id": insect, "name": "insect"}]);
    let ant = json!({"id": ant, "name": "ant", "path": path});
    let some = json!({"id": some, "name": "some", "path": []});
    let zebra = json!({"id": zebra, "name": "Zebra", "path": []});
    let (both, three) = (json!([ant, zebra]), json!([ant, some, zebra]));
    let gone = ItemId::from_bytes([9; 16]);
    let everything = json!({"all": {"in": {"place": "all"}, "until": 10}});
    let search = json!({"all": {"in": {"search": {"q": "zebra"}}, "until": 10}});
    let trash = json!({"all": {"in": {"place": "trash"}, "until": 10}});
    for (what, by, of, expected) in [
        ("none", &seeing, json!({"items": []}), (0, json!([]), &none)),
        (
            "gone",
            &seeing,
            json!({"items": [gone]}),
            (0, json!([]), &none),
        ),
        (
            "hidden",
            &blind,
            json!({"items": [differs]}),
            (0, json!([]), &none),
        ),
        (
            "one",
            &seeing,
            json!({"items": [items[0], items[0]]}),
            (1, three, &same),
        ),
        (
            "bare",
            &seeing,
            json!({"items": [bare]}),
            (1, json!([]), &none),
        ),
        (
            "trashed",
            &seeing,
            json!({"items": [trashed]}),
            (1, json!([]), &none),
        ),
        ("the Trash", &seeing, trash, (1, json!([]), &none)),
        (
            "agree",
            &seeing,
            json!({"items": items}),
            (2, both.clone(), &same),
        ),
        (
            "differ",
            &seeing,
            everything.clone(),
            (3, both.clone(), &mixed),
        ),
        (
            "agree for one who does not see",
            &blind,
            everything,
            (2, both.clone(), &same),
        ),
        ("a search", &blind, search, (2, both, &same)),
        (
            "some with none",
            &seeing,
            json!({"items": [items[0], bare]}),
            (2, json!([]), &mixed),
        ),
    ] {
        let (count, tags, fields) = expected;
        assert_eq!(
            summary(&server, by, of).await,
            json!({"count": count, "tags": tags, "fields": fields}),
            "{what}"
        );
    }

    // Any viewer may read one, but not of the Trash, whose items named are passed over.
    let viewer = server.pair("Viewer", Role::Viewer).await;
    let answer = summary(&server, &viewer, json!({"items": [items[0], trashed]})).await;
    assert_eq!(answer["count"], 1);
    for (body, status, code) in [
        (
            json!({"of": {"all": {"in": {"place": "trash"}, "until": 10}}}),
            403,
            "forbidden",
        ),
        (json!({"of": {"items": []}, "x": 1}), 400, "invalid_request"),
        (json!({}), 400, "invalid_request"),
        (
            json!({"of": {"all": {"in": {"tag": 999}, "until": 10}}}),
            404,
            "not_found",
        ),
    ] {
        let reply = server
            .device(&viewer)
            .send(Method::POST, "/api/items/summary", Some(body.clone()))
            .await;
        assert_eq!(reply.status, status, "{body}: {reply:?}");
        assert_eq!(reply.json()["code"], code);
    }
    let reply = server
        .network(None)
        .send(
            Method::POST,
            "/api/items/summary",
            Some(json!({"of": {"items": []}})),
        )
        .await;
    assert_eq!(reply.status, 401);
}
