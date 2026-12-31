//! Managing tags over HTTP: the text range, moving and deleting several, what a tag
//! answers about itself, and who holds a refused name.

mod support;

use hoard_api::{ItemId, Role, SELECTION_IDS};
use hyper::Method;
use serde_json::{Value, json};
use support::{ItemSpec, Paired, Reply, TestServer};

const TAGS: &str = "/api/tags";
const DELETE: &str = "/api/tags/delete";

fn assert_error(reply: &Reply, status: u16, code: &str) {
    assert_eq!(reply.status, status, "{reply:?}");
    assert_eq!(reply.json()["code"], code, "{reply:?}");
}

fn tag_path(id: i64) -> String {
    format!("/api/tags/{id}")
}

async fn make(server: &TestServer, name: &str, parent: Option<i64>) -> i64 {
    let reply = server
        .send(Method::POST, TAGS, json!({"name": name, "parent": parent}))
        .await;
    assert_eq!(reply.status, 201, "{reply:?}");
    reply.json()["id"].as_i64().unwrap()
}

async fn alias(server: &TestServer, id: i64, aliases: &[&str]) {
    let reply = server
        .send(
            Method::PATCH,
            &tag_path(id),
            json!({"add_aliases": aliases}),
        )
        .await;
    assert_eq!(reply.status, 200, "{reply:?}");
}

async fn tag(server: &TestServer, id: i64) -> Value {
    let reply = server.get(&tag_path(id)).await;
    assert_eq!(reply.status, 200, "{reply:?}");
    reply.json()
}

/// The ID and parent of every tag.
async fn tree(server: &TestServer) -> Vec<(i64, Option<i64>)> {
    server
        .state()
        .database
        .read(|connection| {
            connection
                .prepare("SELECT id, parent_id FROM tags ORDER BY id")?
                .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
                .collect::<Result<_, rusqlite::Error>>()
        })
        .await
        .unwrap()
}

async fn tagged(server: &TestServer, spec: ItemSpec, tags: &[i64]) -> ItemId {
    let id = server.add_item(spec).await;
    for tag in tags {
        server
            .sql(
                "INSERT INTO item_tags (tag_id, item_id, added_at) VALUES (?1, ?2, 0)",
                vec![(*tag).into(), id.as_bytes().to_vec().into()],
            )
            .await;
    }
    id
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

/// An admin's device, which does not show sensitive items.
async fn blind_admin(server: &TestServer) -> Paired {
    server.pair("Admin", Role::Admin).await
}

async fn range(server: &TestServer, query: &str) -> Value {
    let reply = server.get(&format!("{TAGS}?{query}")).await;
    assert_eq!(reply.status, 200, "{reply:?}");
    reply.json()
}

fn names(range: &Value) -> Vec<&str> {
    range["tags"]
        .as_array()
        .unwrap()
        .iter()
        .map(|tag| tag["name"].as_str().unwrap())
        .collect()
}

// The text range.

#[tokio::test]
async fn a_text_range_holds_the_matching_tags_anywhere_by_name_with_paths() {
    let server = TestServer::start().await;
    let animals = make(&server, "Animals", None).await;
    let cats = make(&server, "Cats", Some(animals)).await;
    // A name that matches, and an alias that matches better: no `alias`.
    let big = make(&server, "Big cat", Some(cats)).await;
    alias(&server, big, &["cat"]).await;
    // Matched by aliases alone: the best of them.
    let dog = make(&server, "Dog", None).await;
    alias(&server, dog, &["big catfish", "Catnip"]).await;
    make(&server, "Bobcat", None).await;
    make(&server, "Élan", None).await;

    let found = range(&server, "text=cat").await;
    assert_eq!(names(&found), ["Big cat", "Cats", "Dog"]);
    assert_eq!(
        (found["total"].clone(), found["offset"].clone()),
        (json!(3), json!(0))
    );
    let tags = &found["tags"];
    assert_eq!(
        tags[0]["path"],
        json!([{"id": animals, "name": "Animals"}, {"id": cats, "name": "Cats"}])
    );
    assert_eq!(tags[0].get("alias"), None);
    assert_eq!(tags[0]["aliases"], json!(["cat"]));
    assert_eq!(tags[1]["path"], json!([{"id": animals, "name": "Animals"}]));
    assert_eq!(
        (tags[1]["child_count"].clone(), tags[1].get("alias")),
        (json!(1), None)
    );
    assert_eq!(tags[2]["alias"], "Catnip");
    assert_eq!(tags[2].get("path"), None);
    assert_eq!(names(&range(&server, "text=ELAN").await), ["Élan"]);

    // A list of children has neither `path` nor `alias`.
    let children = range(&server, &format!("parent={animals}")).await;
    assert_eq!(children["tags"][0].get("path"), None);
    assert_eq!(children["tags"][0].get("alias"), None);
    assert_eq!(children["tags"][0]["child_count"], 1);
}

#[tokio::test]
async fn a_text_range_is_paged_from_a_snapshot() {
    let server = TestServer::start().await;
    make(&server, "cat b", None).await;
    let c = make(&server, "cat c", None).await;
    let first = range(&server, "text=cat&limit=1").await;
    assert_eq!(names(&first), ["cat b"]);
    assert_eq!(
        (first["total"].clone(), first["until"].clone()),
        (json!(2), json!(c))
    );
    make(&server, "cat a", None).await;
    let next = range(&server, &format!("text=cat&offset=1&limit=5&until={c}")).await;
    assert_eq!(names(&next), ["cat c"]);
    assert_eq!(
        (next["total"].clone(), next["offset"].clone()),
        (json!(2), json!(1))
    );
    assert_eq!(range(&server, "text=cat").await["total"], 3);
}

#[tokio::test]
async fn a_blank_text_is_an_empty_range_and_a_wrong_one_is_refused() {
    let server = TestServer::start().await;
    let cats = make(&server, "Cats", None).await;
    // Spaces, nothing, and a combining mark alone.
    for text in ["", "%20%20", "%CC%81"] {
        let found = range(&server, &format!("text={text}")).await;
        assert_eq!(
            found,
            json!({"total": 0, "offset": 0, "until": null, "tags": []}),
            "{text}"
        );
    }
    range(&server, &format!("text=%20{}%20", "a".repeat(128))).await;
    for query in [
        format!("text=cat&parent={cats}"),
        format!("text=&parent={cats}"),
        format!("text={}", "a".repeat(129)),
        "text=cat&limit=0".to_owned(),
        "text=cat&limit=501".to_owned(),
    ] {
        let reply = server.get(&format!("{TAGS}?{query}")).await;
        assert_error(&reply, 400, "invalid_request");
    }
}

#[tokio::test]
async fn a_text_range_counts_the_items_the_caller_sees() {
    let server = TestServer::start().await;
    owner_sees_sensitive(&server).await;
    let cats = make(&server, "Cats", None).await;
    let kittens = make(&server, "Kittens", Some(cats)).await;
    tagged(&server, ItemSpec::titled("a"), &[cats]).await;
    tagged(&server, ItemSpec::titled("b"), &[kittens]).await;
    tagged(&server, ItemSpec::titled("s").sensitive(), &[cats]).await;
    tagged(&server, ItemSpec::titled("t").trashed_at(1), &[cats]).await;
    tagged(&server, ItemSpec::titled("p").processing(), &[cats]).await;

    assert_eq!(
        range(&server, "text=cats").await["tags"][0]["item_count"],
        3
    );
    let admin = blind_admin(&server).await;
    let reply = server
        .device(&admin)
        .get(&format!("{TAGS}?text=cats"))
        .await;
    assert_eq!(reply.json()["tags"][0]["item_count"], 2, "{reply:?}");
}

// Moving.

async fn moved(server: &TestServer, body: Value) -> Value {
    let reply = server.send(Method::PATCH, TAGS, body).await;
    assert_eq!(reply.status, 200, "{reply:?}");
    let answer = reply.json();
    assert_eq!(answer.as_object().unwrap().len(), 1, "{answer}");
    answer["was"].clone()
}

#[tokio::test]
async fn a_move_takes_the_tags_to_the_parent_and_a_restore_puts_them_back() {
    let server = TestServer::start().await;
    let target = make(&server, "target", None).await;
    let a = make(&server, "a", None).await;
    let inner = make(&server, "inner", Some(a)).await;
    let other = make(&server, "other", None).await;
    let b = make(&server, "b", Some(other)).await;
    let there = make(&server, "there", Some(target)).await;
    let before = tree(&server).await;

    // `inner` is beneath `a`, which is named; `a` is named twice; `there` is there.
    let was = moved(
        &server,
        json!({"tags": [a, inner, b, a, there], "parent": target}),
    )
    .await;
    assert_eq!(
        was,
        json!([{"id": a, "parent": null}, {"id": b, "parent": other}])
    );
    let after = tree(&server).await;
    assert_eq!(
        after,
        [
            (target, None),
            (a, Some(target)),
            (inner, Some(a)),
            (other, None),
            (b, Some(target)),
            (there, Some(target)),
        ]
    );

    let redo = moved(&server, json!({"restore": was})).await;
    assert_eq!(
        redo,
        json!([{"id": a, "parent": target}, {"id": b, "parent": target}])
    );
    assert_eq!(tree(&server).await, before);
    assert_eq!(moved(&server, json!({"restore": was})).await, json!([]));

    // To the root.
    let was = moved(&server, json!({"tags": [inner, b], "parent": null})).await;
    assert_eq!(
        was,
        json!([{"id": inner, "parent": a}, {"id": b, "parent": other}])
    );
    assert!(tree(&server).await.contains(&(inner, None)));
}

#[tokio::test]
async fn a_refused_move_or_restore_applies_nothing() {
    let server = TestServer::start().await;
    let a = make(&server, "a", None).await;
    let b = make(&server, "b", Some(a)).await;
    let c = make(&server, "c", None).await;
    let no = c + 100;
    let many: Vec<i64> = (0..=SELECTION_IDS as i64).map(|_| c).collect();
    let places: Vec<Value> = (0..=SELECTION_IDS as i64)
        .map(|n| json!({"id": n, "parent": null}))
        .collect();
    let before = tree(&server).await;
    for body in [
        json!({"tags": [c, no], "parent": a}),
        json!({"tags": [c], "parent": no}),
        json!({"restore": [{"id": c, "parent": a}, {"id": no, "parent": null}]}),
        json!({"restore": [{"id": c, "parent": no}]}),
    ] {
        let reply = server.send(Method::PATCH, TAGS, body).await;
        assert_error(&reply, 404, "not_found");
    }
    for body in [
        json!({"tags": [c, a], "parent": a}),
        json!({"tags": [a], "parent": b}),
        json!({"tags": [c, a], "parent": b}),
        json!({"restore": [{"id": c, "parent": a}, {"id": a, "parent": b}]}),
        json!({"restore": [{"id": c, "parent": a}, {"id": c, "parent": null}]}),
        json!({"tags": many, "parent": null}),
        json!({"restore": places}),
        json!({"tags": [c]}),
        json!({"parent": a}),
        json!({"restore": [], "tags": []}),
        json!({"restore": [], "parent": null}),
        json!({"restore": [{"id": c}]}),
        json!({}),
        json!({"tags": [c], "parent": a, "other": 1}),
        json!({"restore": [{"id": c, "parent": a, "other": 1}]}),
    ] {
        let reply = server.send(Method::PATCH, TAGS, body).await;
        assert_error(&reply, 400, "invalid_request");
    }
    assert_eq!(tree(&server).await, before);
}

// Deleting.

async fn delete(server: &TestServer, body: Value) {
    let reply = server.send(Method::POST, DELETE, body).await;
    assert_eq!(reply.status, 204, "{reply:?}");
}

#[tokio::test]
async fn deleting_several_moves_children_to_the_nearest_ancestor_that_stays() {
    let server = TestServer::start().await;
    let top = make(&server, "top", None).await;
    let a = make(&server, "a", Some(top)).await;
    let b = make(&server, "b", Some(a)).await;
    let child = make(&server, "child", Some(b)).await;
    let root = make(&server, "root", None).await;
    let orphan = make(&server, "orphan", Some(root)).await;
    let item = tagged(&server, ItemSpec::titled("one"), &[b, child]).await;
    server.sql("UPDATE items SET changed_at = 5", vec![]).await;

    delete(&server, json!({"tags": [a, b, root, b, 999]})).await;
    assert_eq!(
        tree(&server).await,
        [(top, None), (child, Some(top)), (orphan, None)]
    );
    assert_eq!(
        server.sql_integer("SELECT count(*) FROM item_tags").await,
        1
    );
    assert_eq!(server.sql_integer("SELECT changed_at FROM items").await, 5);
    assert_eq!(server.get(&format!("/api/items/{item}")).await.status, 200);

    let many: Vec<i64> = vec![top; SELECTION_IDS + 1];
    let reply = server
        .send(Method::POST, DELETE, json!({"tags": many}))
        .await;
    assert_error(&reply, 400, "invalid_request");
    let reply = server
        .send(Method::POST, DELETE, json!({"tags": [top], "other": 1}))
        .await;
    assert_error(&reply, 400, "invalid_request");
    assert_eq!(tree(&server).await.len(), 3);
}

#[tokio::test]
async fn deleting_only_unused_tags_is_refused_with_what_uses_them() {
    let server = TestServer::start().await;
    owner_sees_sensitive(&server).await;
    let used = make(&server, "used", None).await;
    let other = make(&server, "other", None).await;
    let holder = make(&server, "holder", None).await;
    let held = make(&server, "held", Some(holder)).await;
    // On a tag not named: in none of `items`.
    tagged(&server, ItemSpec::titled("held"), &[held]).await;
    tagged(&server, ItemSpec::titled("both"), &[used, other]).await;
    tagged(&server, ItemSpec::titled("one"), &[used]).await;
    tagged(&server, ItemSpec::titled("sensitive").sensitive(), &[used]).await;
    let admin = blind_admin(&server).await;
    let admin = server.device(&admin);
    let before = tree(&server).await;

    let refused = async |tags: &[i64], in_use: Value| {
        let body = json!({"tags": tags, "if_unused": true});
        let reply = admin.send(Method::POST, DELETE, Some(body)).await;
        assert_error(&reply, 409, "tags_in_use");
        assert_eq!(reply.json()["in_use"], in_use);
    };
    refused(
        &[used, other, holder],
        json!({"items": 2, "more": true, "children": 1}),
    )
    .await;
    refused(&[other], json!({"items": 1, "more": false, "children": 0})).await;
    refused(&[holder], json!({"items": 0, "more": false, "children": 1})).await;
    assert_eq!(tree(&server).await, before);
    assert_eq!(
        server.sql_integer("SELECT count(*) FROM item_tags").await,
        5
    );

    // Trashed and processing items are in `more` alone.
    let trashed = make(&server, "trashed", None).await;
    let processing = make(&server, "processing", None).await;
    tagged(&server, ItemSpec::titled("t").trashed_at(1), &[trashed]).await;
    tagged(&server, ItemSpec::titled("p").processing(), &[processing]).await;
    for tag in [trashed, processing] {
        refused(&[tag], json!({"items": 0, "more": true, "children": 0})).await;
    }

    // A chain of unused tags all named is deleted.
    let a = make(&server, "a", None).await;
    let b = make(&server, "b", Some(a)).await;
    let c = make(&server, "c", Some(b)).await;
    delete(&server, json!({"tags": [a, b, c], "if_unused": true})).await;
    assert!(
        tree(&server)
            .await
            .iter()
            .all(|(id, _)| ![a, b, c].contains(id))
    );
}

// What a tag answers.

#[tokio::test]
async fn a_tag_answers_its_own_items_its_use_and_its_children() {
    let server = TestServer::start().await;
    owner_sees_sensitive(&server).await;
    let animals = make(&server, "animals", None).await;
    let cats = make(&server, "cats", Some(animals)).await;
    make(&server, "kittens", Some(cats)).await;
    make(&server, "dogs", Some(animals)).await;
    let idle = make(&server, "idle", None).await;
    let binned = make(&server, "binned", None).await;
    tagged(&server, ItemSpec::titled("a"), &[animals]).await;
    tagged(&server, ItemSpec::titled("c"), &[cats]).await;
    tagged(&server, ItemSpec::titled("s").sensitive(), &[animals]).await;
    tagged(&server, ItemSpec::titled("t").trashed_at(1), &[binned]).await;
    tagged(&server, ItemSpec::titled("p").processing(), &[binned]).await;

    let counts = |tag: &Value| {
        (
            tag["own_item_count"].as_u64().unwrap(),
            tag["in_use"].as_bool().unwrap(),
            tag["child_count"].as_u64().unwrap(),
        )
    };
    assert_eq!(counts(&tag(&server, animals).await), (2, true, 2));
    assert_eq!(counts(&tag(&server, idle).await), (0, false, 0));
    assert_eq!(counts(&tag(&server, binned).await), (0, true, 0));
    let admin = blind_admin(&server).await;
    let reply = server.device(&admin).get(&tag_path(animals)).await;
    assert_eq!(counts(&reply.json()), (1, true, 2));

    // Wherever one is answered.
    let reply = server
        .send(Method::POST, TAGS, json!({"name": "new"}))
        .await;
    assert_eq!(counts(&reply.json()), (0, false, 0));
    let reply = server
        .send(Method::PATCH, &tag_path(cats), json!({"name": "Cats"}))
        .await;
    assert_eq!(counts(&reply.json()), (1, true, 1));

    let top = range(&server, "limit=500").await;
    let children: Vec<(&str, u64)> = top["tags"]
        .as_array()
        .unwrap()
        .iter()
        .map(|tag| {
            (
                tag["name"].as_str().unwrap(),
                tag["child_count"].as_u64().unwrap(),
            )
        })
        .collect();
    assert_eq!(
        children,
        [("animals", 2), ("binned", 0), ("idle", 0), ("new", 0)]
    );
}

// A refused name.

#[tokio::test]
async fn a_taken_name_says_who_has_it_and_which_text_was_refused() {
    let server = TestServer::start().await;
    let animals = make(&server, "Animals", None).await;
    let cats = make(&server, "Cats", Some(animals)).await;
    alias(&server, cats, &["Felines"]).await;
    let dogs = make(&server, "Dogs", None).await;
    let path = json!([{"id": animals, "name": "Animals"}]);

    let by_name = json!({"id": cats, "name": "Cats", "alias": null, "path": path});
    let by_alias = json!({"id": cats, "name": "Cats", "alias": "Felines", "path": path});
    for (method, to, body, taken_by, refused) in [
        (
            Method::POST,
            TAGS.to_owned(),
            json!({"name": "  CATS "}),
            &by_name,
            "  CATS ",
        ),
        (
            Method::PATCH,
            tag_path(dogs),
            json!({"name": "felines"}),
            &by_alias,
            "felines",
        ),
        (
            Method::PATCH,
            tag_path(dogs),
            json!({"add_aliases": ["Hounds", "cats"]}),
            &by_name,
            "cats",
        ),
    ] {
        let reply = server.send(method, &to, body).await;
        assert_error(&reply, 409, "name_taken");
        assert_eq!(&reply.json()["taken_by"], taken_by);
        assert_eq!(reply.json()["refused"], refused);
    }

    // Another kind of `name_taken` carries neither.
    let body = json!({"name": "box"});
    let reply = server
        .send(Method::POST, "/api/collections", body.clone())
        .await;
    assert_eq!(reply.status, 201, "{reply:?}");
    let reply = server.send(Method::POST, "/api/collections", body).await;
    assert_error(&reply, 409, "name_taken");
    assert_eq!(reply.json().get("taken_by"), None);
    assert_eq!(reply.json().get("refused"), None);
    assert_eq!(reply.json().get("in_use"), None);
}

// Permissions and notices.

#[tokio::test]
async fn managing_needs_the_capability_and_is_told_once_when_something_changed() {
    let server = TestServer::start().await;
    let admin = blind_admin(&server).await;
    let editor = server.pair("Editor", Role::Editor).await;
    let viewer = server.pair("Viewer", Role::Viewer).await;
    let a = make(&server, "a", None).await;
    let b = make(&server, "b", None).await;
    let inner = make(&server, "inner", Some(a)).await;
    let told = json!({"type": "tags_changed", "device": admin.device.id});
    let mut stream = server.events(None).await;

    let reply = server.device(&viewer).get(&format!("{TAGS}?text=a")).await;
    assert_eq!(reply.status, 200, "{reply:?}");
    for device in [&viewer, &editor] {
        for (method, path, body) in [
            (Method::PATCH, TAGS, json!({"tags": [b], "parent": a})),
            (Method::POST, DELETE, json!({"tags": [b]})),
        ] {
            let reply = server.device(device).send(method, path, Some(body)).await;
            assert_error(&reply, 403, "forbidden");
        }
    }

    // Refused, and nothing to change.
    let admin = server.device(&admin);
    for (method, path, body, status) in [
        (Method::PATCH, TAGS, json!({"tags": [a], "parent": a}), 400),
        (
            Method::PATCH,
            TAGS,
            json!({"tags": [inner], "parent": a}),
            200,
        ),
        (Method::PATCH, TAGS, json!({"restore": []}), 200),
        (Method::POST, DELETE, json!({"tags": [999]}), 204),
        (Method::POST, DELETE, json!({"tags": []}), 204),
        (
            Method::POST,
            DELETE,
            json!({"tags": [a], "if_unused": true}),
            409,
        ),
    ] {
        let reply = admin.send(method, path, Some(body)).await;
        assert_eq!(reply.status, status, "{reply:?}");
    }
    stream.quiet(&server).await;

    let reply = admin
        .send(
            Method::PATCH,
            TAGS,
            Some(json!({"tags": [inner, b], "parent": null})),
        )
        .await;
    assert_eq!(reply.status, 200, "{reply:?}");
    assert_eq!(stream.data().await, told);
    let was = reply.json()["was"].clone();
    let reply = admin
        .send(Method::PATCH, TAGS, Some(json!({"restore": was})))
        .await;
    assert_eq!(reply.status, 200, "{reply:?}");
    assert_eq!(stream.data().await, told);
    // A deletion of tags no item carries says nothing of items.
    let reply = admin
        .send(Method::POST, DELETE, Some(json!({"tags": [a, b]})))
        .await;
    assert_eq!(reply.status, 204, "{reply:?}");
    assert_eq!(stream.data().await, told);
    stream.quiet(&server).await;
}

#[tokio::test]
async fn a_deletion_that_took_tags_off_items_tells_of_them() {
    let server = TestServer::start().await;
    owner_sees_sensitive(&server).await;
    let admin = blind_admin(&server).await;
    let one = make(&server, "one", None).await;
    let two = make(&server, "two", None).await;
    let inbox = tagged(&server, ItemSpec::titled("i"), &[one, two]).await;
    let trashed = tagged(&server, ItemSpec::titled("t").trashed_at(1), &[two]).await;
    let hidden = tagged(&server, ItemSpec::titled("s").sensitive().triaged(), &[two]).await;
    tagged(&server, ItemSpec::titled("p").processing(), &[two]).await;
    let lone = make(&server, "lone", None).await;
    let single = tagged(&server, ItemSpec::titled("l").triaged(), &[lone]).await;
    let unseen = ItemSpec::titled("u").sensitive().triaged();
    let unseen = tagged(&server, unseen, &[lone]).await;
    tagged(&server, ItemSpec::titled("q").processing(), &[lone]).await;
    let device = admin.device.id;
    let told = json!({"type": "tags_changed", "device": device});
    let admin = server.device(&admin);
    let mut stream = server.events(None).await;

    let reply = admin
        .send(Method::POST, DELETE, Some(json!({"tags": [one, two]})))
        .await;
    assert_eq!(reply.status, 204, "{reply:?}");
    assert_eq!(stream.data().await, told);
    let notice = stream.data().await;
    let mut named: Vec<&str> = notice["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|id| id.as_str().unwrap())
        .collect();
    named.sort_unstable();
    let mut expected = [inbox.to_string(), trashed.to_string()];
    expected.sort_unstable();
    assert_eq!(named, expected);
    assert_eq!(notice["places"], json!(["all", "inbox", "trash"]));
    assert_eq!(notice["device"], device);
    assert_eq!(
        stream.data().await,
        json!({"type": "items_changed", "items": [hidden], "places": ["all"], "device": device})
    );

    // One tag, by its own operation.
    let reply = admin.send(Method::DELETE, &tag_path(lone), None).await;
    assert_eq!(reply.status, 204, "{reply:?}");
    assert_eq!(stream.data().await, told);
    assert_eq!(
        stream.data().await,
        json!({"type": "items_changed", "items": [single], "places": ["all"], "device": device})
    );
    assert_eq!(
        stream.data().await,
        json!({"type": "items_changed", "items": [unseen], "places": ["all"], "device": device})
    );
    stream.quiet(&server).await;
}

#[tokio::test]
async fn a_deletion_over_more_than_500_items_names_none() {
    let server = TestServer::start().await;
    let big = make(&server, "big", None).await;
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
    delete(&server, json!({"tags": [big]})).await;
    assert_eq!(stream.data().await["type"], "tags_changed");
    let notice = stream.data().await;
    assert_eq!(
        (&notice["many"], &notice["items"], &notice["places"]),
        (&json!(true), &json!([]), &json!(["all"]))
    );
    stream.quiet(&server).await;
}
