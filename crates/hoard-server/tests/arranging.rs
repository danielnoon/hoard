//! Several collections at once: `PATCH /api/collections` and
//! `POST /api/collections/delete`, and the `collection_count` of a collection.

mod support;

use hoard_api::{POSITIONS, Role, SELECTION_IDS};
use hyper::Method;
use serde_json::{Value, json};
use support::{ItemSpec, Reply, TestServer};

const MOVE: &str = "/api/collections";
const DELETE: &str = "/api/collections/delete";

fn assert_error(reply: &Reply, status: u16, code: &str) {
    assert_eq!(reply.status, status, "{reply:?}");
    assert_eq!(reply.json()["code"], code, "{reply:?}");
}

async fn make(server: &TestServer, name: &str, parent: Option<i64>) -> i64 {
    let body = json!({"name": name, "parent": parent});
    let reply = server.send(Method::POST, MOVE, body).await;
    assert_eq!(reply.status, 201, "{reply:?}");
    reply.json()["id"].as_i64().unwrap()
}

async fn smart(server: &TestServer, name: &str, parent: Option<i64>, query: &str) -> i64 {
    let body = json!({"name": name, "parent": parent, "smart": {"query": query}});
    let reply = server.send(Method::POST, MOVE, body).await;
    assert_eq!(reply.status, 201, "{reply:?}");
    reply.json()["id"].as_i64().unwrap()
}

async fn get(server: &TestServer, id: i64) -> Value {
    let reply = server.get(&format!("/api/collections/{id}")).await;
    assert_eq!(reply.status, 200, "{reply:?}");
    reply.json()
}

/// The names of the children of `parent`, or of those at the top level, in their order.
async fn names(server: &TestServer, parent: Option<i64>) -> Vec<String> {
    let query = parent.map_or(String::new(), |parent| format!("?parent={parent}"));
    let reply = server.get(&format!("{MOVE}{query}")).await;
    assert_eq!(reply.status, 200, "{reply:?}");
    let collections = reply.json()["collections"].as_array().unwrap().clone();
    collections
        .iter()
        .map(|collection| collection["name"].as_str().unwrap().to_owned())
        .collect()
}

/// Every collection as the database has it: its ID, parent, position and names.
async fn tree(server: &TestServer) -> Vec<(i64, Option<i64>, i64, String, String)> {
    server
        .state()
        .database
        .read(|connection| {
            connection
                .prepare(
                    "SELECT id, parent_id, position, name, folded FROM collections ORDER BY id",
                )?
                .query_map([], |row| {
                    Ok((
                        row.get(0)?,
                        row.get(1)?,
                        row.get(2)?,
                        row.get(3)?,
                        row.get(4)?,
                    ))
                })?
                .collect::<rusqlite::Result<_>>()
        })
        .await
        .unwrap()
}

async fn move_(server: &TestServer, body: Value) -> Reply {
    server.send(Method::PATCH, MOVE, body).await
}

/// Sends a move or a restore that is carried out: its `was`.
async fn moved(server: &TestServer, body: Value) -> Value {
    let reply = move_(server, body).await;
    assert_eq!(reply.status, 200, "{reply:?}");
    let answer = reply.json();
    assert_eq!(answer.as_object().unwrap().len(), 1, "{answer}");
    answer["was"].clone()
}

/// The IDs `was` names, sorted.
fn ids(was: &Value) -> Vec<i64> {
    let mut ids: Vec<i64> = was
        .as_array()
        .unwrap()
        .iter()
        .map(|place| place["id"].as_i64().unwrap())
        .collect();
    ids.sort_unstable();
    ids
}

/// Sets the positions of the collections side by side, so that nothing fits between two.
async fn squeeze(server: &TestServer, collections: &[i64]) {
    for (n, id) in collections.iter().enumerate() {
        server
            .sql(
                "UPDATE collections SET position = ?2 WHERE id = ?1",
                vec![(*id).into(), (n as i64).into()],
            )
            .await;
    }
}

/// Sends `body`, which is refused as `code` with nothing applied.
async fn refused(server: &TestServer, body: Value, status: u16, code: &str) -> Value {
    let before = tree(server).await;
    let reply = move_(server, body.clone()).await;
    assert_error(&reply, status, code);
    assert_eq!(tree(server).await, before, "{body}");
    reply.json()
}

#[tokio::test]
async fn a_move_puts_the_collections_in_the_parent_in_the_order_given_and_answers_where_they_were()
{
    let server = TestServer::start().await;
    let trips = make(&server, "trips", None).await;
    let a = make(&server, "a", None).await;
    let b = make(&server, "b", None).await;
    let c = make(&server, "c", Some(trips)).await;
    let d = make(&server, "d", Some(trips)).await;
    let before = tree(&server).await;

    let was = moved(&server, json!({"collections": [b, a], "parent": trips})).await;
    assert_eq!(names(&server, Some(trips)).await, ["c", "d", "b", "a"]);
    assert_eq!(ids(&was), [a, b]);
    let place = |id: i64| before.iter().find(|row| row.0 == id).unwrap().clone();
    for had in was.as_array().unwrap() {
        let row = place(had["id"].as_i64().unwrap());
        assert_eq!(had["parent"], json!(row.1), "{had}");
        assert_eq!(had["position"], row.2, "{had}");
    }

    // Before a sibling, from the top level and from the parent itself.
    moved(
        &server,
        json!({"collections": [d, a], "parent": trips, "before": c}),
    )
    .await;
    assert_eq!(names(&server, Some(trips)).await, ["d", "a", "c", "b"]);

    // To the top level, at the end.
    let was = moved(&server, json!({"collections": [c], "parent": null})).await;
    assert_eq!(names(&server, None).await, ["trips", "c"]);
    assert_eq!(ids(&was), [c]);
    assert_eq!(was[0]["parent"], trips);

    // A collection named twice in a move is moved once.
    moved(
        &server,
        json!({"collections": [c, c], "parent": null, "before": trips}),
    )
    .await;
    assert_eq!(names(&server, None).await, ["c", "trips"]);
}

#[tokio::test]
async fn a_move_that_changes_nothing_answers_an_empty_was() {
    let server = TestServer::start().await;
    let a = make(&server, "a", None).await;
    let b = make(&server, "b", None).await;
    make(&server, "c", None).await;
    let before = tree(&server).await;
    for body in [
        json!({"collections": [a], "parent": null, "before": b}),
        json!({"collections": [a, b], "parent": null, "keep": true, "to": "start"}),
        json!({"collections": [a], "parent": null, "keep": true, "to": "earlier"}),
        json!({"collections": [], "parent": null}),
        json!({"restore": []}),
    ] {
        assert_eq!(moved(&server, body.clone()).await, json!([]), "{body}");
    }
    assert_eq!(tree(&server).await, before);
}

#[tokio::test]
async fn a_renumbering_is_told_of_and_a_restore_undoes_it_exactly() {
    let server = TestServer::start().await;
    let a = make(&server, "a", None).await;
    let b = make(&server, "b", None).await;
    let c = make(&server, "c", None).await;
    let d = make(&server, "d", None).await;
    squeeze(&server, &[a, b, c, d]).await;
    let before = tree(&server).await;

    let was = moved(
        &server,
        json!({"collections": [d], "parent": null, "before": c}),
    )
    .await;
    assert_eq!(names(&server, None).await, ["a", "b", "d", "c"]);
    // `a` and `b` were renumbered to make room, `c` was not.
    assert_eq!(ids(&was), [a, b, d]);

    let back = moved(&server, json!({"restore": was})).await;
    assert_eq!(tree(&server).await, before);
    assert_eq!(ids(&back), [a, b, d]);
    moved(&server, json!({"restore": back})).await;
    assert_eq!(names(&server, None).await, ["a", "b", "d", "c"]);
}

#[tokio::test]
async fn a_restore_undoes_a_move_and_a_step() {
    let server = TestServer::start().await;
    let trips = make(&server, "trips", None).await;
    let a = make(&server, "a", None).await;
    let b = make(&server, "b", None).await;
    let c = make(&server, "c", Some(trips)).await;
    let before = tree(&server).await;

    for body in [
        json!({"collections": [a, c], "parent": null, "before": trips}),
        json!({"collections": [b], "parent": null, "keep": true, "to": "start"}),
        json!({"collections": [c, a], "parent": b}),
    ] {
        let was = moved(&server, body.clone()).await;
        assert_ne!(tree(&server).await, before, "{body}");
        moved(&server, json!({"restore": was})).await;
        assert_eq!(tree(&server).await, before, "{body}");
    }
}

#[tokio::test]
async fn with_keep_they_take_the_order_they_have_parent_by_parent() {
    let server = TestServer::start().await;
    let one = make(&server, "one", None).await;
    let two = make(&server, "two", None).await;
    let into = make(&server, "into", None).await;
    let a = make(&server, "a", Some(one)).await;
    let b = make(&server, "b", Some(one)).await;
    let c = make(&server, "c", Some(two)).await;
    let d = make(&server, "d", Some(two)).await;
    let x = make(&server, "x", Some(into)).await;

    moved(
        &server,
        json!({"collections": [d, b, c, a], "parent": into, "keep": true}),
    )
    .await;
    assert_eq!(names(&server, Some(into)).await, ["x", "c", "d", "a", "b"]);

    // A `before` among them means the first sibling after it that is not.
    moved(
        &server,
        json!({"collections": [b, c], "parent": into, "keep": true, "before": c}),
    )
    .await;
    assert_eq!(names(&server, Some(into)).await, ["x", "c", "b", "d", "a"]);
    // And the end when there is none.
    moved(
        &server,
        json!({"collections": [x, a], "parent": into, "keep": true, "before": a}),
    )
    .await;
    assert_eq!(names(&server, Some(into)).await, ["c", "b", "d", "x", "a"]);
}

#[tokio::test]
async fn to_steps_collections_among_their_siblings() {
    let server = TestServer::start().await;
    let parent = make(&server, "p", None).await;
    let mut all = Vec::new();
    for name in ["a", "b", "c", "d", "e"] {
        all.push(make(&server, name, Some(parent)).await);
    }
    let [a, b, c, d, e] = all[..] else {
        unreachable!()
    };
    let to = |collections: &[i64], to: &str| json!({"collections": collections, "parent": parent, "keep": true, "to": to});
    for (body, order) in [
        (to(&[d, b], "earlier"), ["b", "d", "a", "c", "e"]),
        (to(&[b, d], "later"), ["a", "b", "d", "c", "e"]),
        (to(&[d, b], "start"), ["b", "d", "a", "c", "e"]),
        (to(&[b, a], "end"), ["d", "c", "e", "b", "a"]),
        (to(&[e, c], "later"), ["d", "b", "c", "e", "a"]),
    ] {
        moved(&server, body.clone()).await;
        assert_eq!(names(&server, Some(parent)).await, order, "{body}");
    }
    // Nowhere further to go.
    for body in [to(&[a], "later"), to(&[a, e], "end")] {
        assert_eq!(moved(&server, body.clone()).await, json!([]), "{body}");
    }
}

#[tokio::test]
async fn what_is_no_collection_is_not_found_and_nothing_is_applied() {
    let server = TestServer::start().await;
    let a = make(&server, "a", None).await;
    let b = make(&server, "b", None).await;
    for body in [
        json!({"collections": [a, b + 1], "parent": b}),
        json!({"collections": [a], "parent": b + 1}),
        json!({"restore": [{"id": b + 1, "parent": null, "position": 1}]}),
        json!({"restore": [{"id": a, "parent": b + 1, "position": 1}]}),
        json!({"restore": [{"id": a, "parent": b, "position": 1},
                           {"id": b + 1, "parent": null, "position": 1}]}),
    ] {
        refused(&server, body, 404, "not_found").await;
    }
}

#[tokio::test]
async fn an_invalid_move_or_restore_is_refused_and_nothing_is_applied() {
    let server = TestServer::start().await;
    let a = make(&server, "a", None).await;
    let inner = make(&server, "inner", Some(a)).await;
    let deeper = make(&server, "deeper", Some(inner)).await;
    let b = make(&server, "b", None).await;
    let c = make(&server, "c", None).await;
    let s = smart(&server, "s", None, "title:cats").await;
    let too_many: Vec<i64> = vec![a; SELECTION_IDS + 1];
    let place = |id: i64, parent: Option<i64>| json!({"id": id, "parent": parent, "position": 1});
    for body in [
        // A smart parent.
        json!({"collections": [a], "parent": s}),
        json!({"restore": [place(a, Some(s))]}),
        // Into itself or beneath itself.
        json!({"collections": [a], "parent": a}),
        json!({"collections": [b, a], "parent": deeper}),
        json!({"restore": [place(a, Some(deeper))]}),
        // By the tree as the whole request leaves it: a cycle between two.
        json!({"restore": [place(b, Some(c)), place(c, Some(b))]}),
        // A `before` that is no sibling after the move.
        json!({"collections": [b], "parent": null, "before": inner}),
        json!({"collections": [b], "parent": null, "before": s + 1}),
        json!({"collections": [b, c], "parent": null, "before": c}),
        json!({"collections": [b, inner], "parent": null, "before": inner, "keep": true}),
        // `to` without `keep`, with a `before`, or for one not in the parent.
        json!({"collections": [b], "parent": null, "to": "start"}),
        json!({"collections": [b], "parent": null, "keep": true, "to": "start", "before": a}),
        json!({"collections": [b, inner], "parent": null, "keep": true, "to": "start"}),
        // A collection twice in a restore, a position out of range.
        json!({"restore": [place(b, None), place(b, None)]}),
        json!({"restore": [{"id": b, "parent": null, "position": POSITIONS + 1}]}),
        json!({"restore": [{"id": b, "parent": null, "position": -POSITIONS - 1}]}),
        // Too many.
        json!({"collections": too_many, "parent": null}),
        json!({"restore": vec![place(a, None); SELECTION_IDS + 1]}),
        // The form of the body.
        json!({"collections": [a]}),
        json!({"parent": null}),
        json!({}),
        json!({"restore": [], "collections": [a]}),
        json!({"restore": [], "parent": null}),
        json!({"restore": [], "before": a}),
        json!({"restore": [], "keep": true}),
        json!({"restore": [], "to": "end"}),
        json!({"collections": [a], "parent": null, "unknown": 1}),
        json!({"restore": [{"id": a, "position": 1}]}),
        json!({"restore": [{"id": a, "parent": null, "position": 1, "unknown": 1}]}),
    ] {
        refused(&server, body, 400, "invalid_request").await;
    }
}

#[tokio::test]
async fn a_name_taken_in_the_new_parent_names_one_of_those_moved() {
    let server = TestServer::start().await;
    let one = make(&server, "one", None).await;
    let two = make(&server, "two", None).await;
    make(&server, "x", Some(one)).await;
    let x = make(&server, "X", Some(two)).await;
    let other = make(&server, "y", Some(two)).await;

    // Against one that stays.
    let body = refused(
        &server,
        json!({"collections": [other, x], "parent": one}),
        409,
        "name_taken",
    )
    .await;
    assert_eq!(body["collection"], x);
    // Between two that are moved.
    let z = make(&server, "Y", Some(one)).await;
    let body = refused(
        &server,
        json!({"collections": [z, other], "parent": null}),
        409,
        "name_taken",
    )
    .await;
    assert!(
        body["collection"] == z || body["collection"] == other,
        "{body}"
    );
    // In a restore.
    let body = refused(
        &server,
        json!({"restore": [{"id": x, "parent": one, "position": 1}]}),
        409,
        "name_taken",
    )
    .await;
    assert_eq!(body["collection"], x);
}

#[tokio::test]
async fn two_that_swap_parents_and_share_a_name_are_moved() {
    let server = TestServer::start().await;
    let one = make(&server, "one", None).await;
    let two = make(&server, "two", None).await;
    let first = make(&server, "Same", Some(one)).await;
    let second = make(&server, "same", Some(two)).await;
    let before = tree(&server).await;

    let was = moved(
        &server,
        json!({"restore": [{"id": first, "parent": two, "position": 5},
                           {"id": second, "parent": one, "position": 7}]}),
    )
    .await;
    assert_eq!(get(&server, first).await["parent"], two);
    assert_eq!(get(&server, second).await["parent"], one);
    assert_eq!(names(&server, Some(one)).await, ["same"]);
    assert_eq!(names(&server, Some(two)).await, ["Same"]);
    moved(&server, json!({"restore": was})).await;
    assert_eq!(tree(&server).await, before);
}

#[tokio::test]
async fn smart_queries_follow_a_move_and_a_restore() {
    let server = TestServer::start().await;
    let a = make(&server, "a", None).await;
    let b = make(&server, "b", None).await;
    let inner = make(&server, "inner", Some(a)).await;
    let s = smart(&server, "s", None, "in:a/inner").await;

    let was = moved(&server, json!({"collections": [inner], "parent": b})).await;
    assert_eq!(get(&server, s).await["query"], "in:b/inner");
    moved(&server, json!({"restore": was})).await;
    assert_eq!(get(&server, s).await["query"], "in:a/inner");
}

#[tokio::test]
async fn a_smart_query_follows_when_two_of_one_name_trade_parents() {
    let server = TestServer::start().await;
    let one = make(&server, "one", None).await;
    let two = make(&server, "two", None).await;
    let first = make(&server, "same", Some(one)).await;
    let second = make(&server, "same", Some(two)).await;
    let s = smart(&server, "s", None, "in:one/same").await;

    let was = moved(
        &server,
        json!({"restore": [{"id": first, "parent": two, "position": 5},
                           {"id": second, "parent": one, "position": 7}]}),
    )
    .await;
    assert_eq!(get(&server, s).await["query"], "in:two/same");
    moved(&server, json!({"restore": was})).await;
    assert_eq!(get(&server, s).await["query"], "in:one/same");
}

#[tokio::test]
async fn deleting_several_takes_what_is_beneath_and_passes_over_what_is_gone_or_named_twice() {
    let server = TestServer::start().await;
    let a = make(&server, "a", None).await;
    let inner = make(&server, "inner", Some(a)).await;
    make(&server, "deeper", Some(inner)).await;
    let b = make(&server, "b", None).await;
    make(&server, "c", None).await;
    let item = server.add_item(ItemSpec::titled("kept")).await;
    let path = format!("/api/collections/{inner}/items");
    let reply = server
        .send(Method::PATCH, &path, json!({"add": [item]}))
        .await;
    assert_eq!(reply.status, 200, "{reply:?}");
    let marks = server.get(&format!("/api/items/{item}")).await.json();

    let body = json!({"collections": [inner, a, b, b, b + 100]});
    let reply = server.send(Method::POST, DELETE, body).await;
    assert_eq!(reply.status, 204, "{reply:?}");
    assert_eq!(names(&server, None).await, ["c"]);
    assert_eq!(tree(&server).await.len(), 1);
    let after = server.get(&format!("/api/items/{item}")).await.json();
    assert_eq!(after["changed_at"], marks["changed_at"]);
    assert_eq!(after["changed_by"], marks["changed_by"]);

    let too_many = json!({"collections": vec![1; SELECTION_IDS + 1]});
    let reply = server.send(Method::POST, DELETE, too_many).await;
    assert_error(&reply, 400, "invalid_request");
    let reply = server
        .send(Method::POST, DELETE, json!({"collections": [], "x": 1}))
        .await;
    assert_error(&reply, 400, "invalid_request");
}

#[tokio::test]
async fn both_need_to_arrange_and_are_told_once_when_something_changed() {
    let server = TestServer::start().await;
    let admin = server.pair("Admin", Role::Admin).await;
    let viewer = server.pair("Viewer", Role::Viewer).await;
    let a = make(&server, "a", None).await;
    let b = make(&server, "b", None).await;
    let inner = make(&server, "inner", Some(a)).await;
    let told = json!({"type": "collections_changed", "device": admin.device.id});
    let mut stream = server.events(None).await;

    let viewing = server.device(&viewer);
    for (method, path, body) in [
        (
            Method::PATCH,
            MOVE,
            json!({"collections": [b], "parent": a}),
        ),
        (Method::POST, DELETE, json!({"collections": [b]})),
    ] {
        let reply = viewing.send(method, path, Some(body)).await;
        assert_error(&reply, 403, "forbidden");
    }
    let admin = server.device(&admin);
    // Refused, and nothing to change.
    let reply = admin
        .send(
            Method::PATCH,
            MOVE,
            Some(json!({"collections": [a], "parent": a})),
        )
        .await;
    assert_error(&reply, 400, "invalid_request");
    let reply = admin
        .send(
            Method::PATCH,
            MOVE,
            Some(json!({"collections": [inner], "parent": a})),
        )
        .await;
    assert_eq!(reply.status, 200, "{reply:?}");
    assert_eq!(reply.json(), json!({"was": []}));
    for body in [
        json!({"collections": [b + 100]}),
        json!({"collections": []}),
    ] {
        let reply = admin.send(Method::POST, DELETE, Some(body)).await;
        assert_eq!(reply.status, 204, "{reply:?}");
    }
    stream.quiet(&server).await;

    let reply = admin
        .send(
            Method::PATCH,
            MOVE,
            Some(json!({"collections": [inner, b], "parent": null})),
        )
        .await;
    assert_eq!(reply.status, 200, "{reply:?}");
    assert_eq!(stream.data().await, told);
    let was = reply.json()["was"].clone();
    // A restore is told of once when it changes something, and not when it changes nothing.
    let reply = admin
        .send(Method::PATCH, MOVE, Some(json!({"restore": was})))
        .await;
    assert_eq!(reply.status, 200, "{reply:?}");
    assert_ne!(reply.json()["was"], json!([]));
    assert_eq!(stream.data().await, told);
    let reply = admin
        .send(Method::PATCH, MOVE, Some(json!({"restore": was})))
        .await;
    assert_eq!(reply.status, 200, "{reply:?}");
    assert_eq!(reply.json(), json!({"was": []}));
    stream.quiet(&server).await;
    let reply = admin
        .send(Method::POST, DELETE, Some(json!({"collections": [a, b]})))
        .await;
    assert_eq!(reply.status, 204, "{reply:?}");
    assert_eq!(stream.data().await, told);
    stream.quiet(&server).await;
}

#[tokio::test]
async fn a_collection_counts_those_beneath_it_at_every_depth() {
    let server = TestServer::start().await;
    let reply = server.send(Method::POST, MOVE, json!({"name": "a"})).await;
    assert_eq!(reply.json()["collection_count"], 0, "{reply:?}");
    let a = reply.json()["id"].as_i64().unwrap();
    let inner = make(&server, "inner", Some(a)).await;
    make(&server, "deeper", Some(inner)).await;
    make(&server, "other", Some(a)).await;
    let s = smart(&server, "s", None, "title:cats").await;
    assert_eq!(get(&server, a).await["collection_count"], 3);
    smart(&server, "within", Some(a), "title:cats").await;
    assert_eq!(get(&server, a).await["collection_count"], 4);
    assert_eq!(get(&server, inner).await["collection_count"], 1);
    assert_eq!(get(&server, s).await["collection_count"], 0);
    let path = format!("/api/collections/{a}");
    let reply = server
        .send(Method::PATCH, &path, json!({"name": "A"}))
        .await;
    assert_eq!(reply.json()["collection_count"], 4, "{reply:?}");
}
