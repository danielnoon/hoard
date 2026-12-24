//! Sorting over HTTP: every grid and search by any field both ways, missing values last
//! and ties by ID, text as people read it, a choice in its choices' order, random with a
//! seed, each place's default and what it refuses, the snapshot in every sort, and a
//! smart collection's saved sort.

mod support;

use std::cmp::Ordering;

use hoard_api::{ItemId, Kind, Role};
use hyper::Method;
use rusqlite::types::Value as Sql;
use serde_json::{Value, json};
use support::{ItemSpec, Reply, TestServer};

fn assert_error(reply: &Reply, status: u16, code: &str) {
    assert_eq!(reply.status, status, "{reply:?}");
    assert_eq!(reply.json()["code"], code, "{reply:?}");
}

fn titles(range: &Value) -> Vec<String> {
    range["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|item| item["title"].as_str().unwrap_or("").to_owned())
        .collect()
}

fn ids(range: &Value) -> Vec<String> {
    range["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|item| item["id"].as_str().unwrap().to_owned())
        .collect()
}

/// The range at `path`, which must succeed.
async fn range(server: &TestServer, path: &str) -> Value {
    let reply = server.get(path).await;
    assert_eq!(reply.status, 200, "{path}: {reply:?}");
    reply.json()
}

async fn add(server: &TestServer, title: &str) -> ItemId {
    server.add_item(ItemSpec::titled(title)).await
}

async fn set(server: &TestServer, item: ItemId, key: &str, value: Value) {
    let reply = server
        .send(
            Method::PATCH,
            &format!("/api/items/{item}/fields"),
            json!({"set": [{"key": key, "value": value}]}),
        )
        .await;
    assert_eq!(reply.status, 204, "{key}: {reply:?}");
}

async fn define(server: &TestServer, key: &str, kind: &str, choices: &[&str]) -> i64 {
    let mut body = json!({"key": key, "name": key.to_uppercase(), "type": kind});
    if !choices.is_empty() {
        body["choices"] = json!(choices);
    }
    let reply = server.send(Method::POST, "/api/fields", body).await;
    assert_eq!(reply.status, 201, "{reply:?}");
    reply.json()["id"].as_i64().unwrap()
}

fn key(item: ItemId) -> Sql {
    Sql::Blob(item.as_bytes().to_vec())
}

/// Sets a column of the item's row.
async fn set_item(server: &TestServer, item: ItemId, column: &str, value: Sql) {
    server
        .sql(
            &format!("UPDATE items SET {column} = ?2 WHERE id = ?1"),
            vec![key(item), value],
        )
        .await;
}

/// Sets a column of the default version of the item's first page.
async fn set_version(server: &TestServer, item: ItemId, column: &str, value: Sql) {
    server
        .sql(
            &format!(
                "UPDATE versions SET {column} = ?2 WHERE is_default = 1 AND page_id = \
                 (SELECT id FROM pages WHERE item_id = ?1 AND position = 0)"
            ),
            vec![key(item), value],
        )
        .await;
}

async fn make_collection(server: &TestServer, body: Value) -> Reply {
    server.send(Method::POST, "/api/collections", body).await
}

async fn file(server: &TestServer, collection: i64, items: &[ItemId]) {
    let reply = server
        .send(
            Method::PATCH,
            &format!("/api/collections/{collection}/items"),
            json!({"add": items}),
        )
        .await;
    assert_eq!(reply.status, 204, "{reply:?}");
}

/// What one item is expected to be in a sort: its rank among the values (equal ranks
/// tie; `None` has no value) and its `sort_value`.
type Expected = (ItemId, Option<u32>, Value);

/// The items of All in `key`, both ways, are in the order of their ranks with those
/// that have no value last, ties broken by the ID in the sort's direction, each with
/// its sort value.
async fn assert_sorts_both_ways(server: &TestServer, key: &str, items: &[Expected]) {
    for descending in [false, true] {
        let mut expected = items.to_vec();
        expected.sort_by(|a, b| {
            let by_value = match (a.1, b.1) {
                (None, None) => Ordering::Equal,
                (None, Some(_)) => Ordering::Greater,
                (Some(_), None) => Ordering::Less,
                (Some(x), Some(y)) if descending => y.cmp(&x),
                (Some(x), Some(y)) => x.cmp(&y),
            };
            by_value.then_with(|| {
                if descending {
                    b.0.cmp(&a.0)
                } else {
                    a.0.cmp(&b.0)
                }
            })
        });
        let sort = format!("{key}:{}", if descending { "desc" } else { "asc" });
        let body = range(
            server,
            &format!("/api/places/all/items?sort={sort}&limit=500"),
        )
        .await;
        assert_eq!(body["sort"], sort);
        let found: Vec<(String, Value)> = body["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|item| {
                (
                    item["id"].as_str().unwrap().to_owned(),
                    item["sort_value"].clone(),
                )
            })
            .collect();
        let wanted: Vec<(String, Value)> = expected
            .iter()
            .map(|(id, _, value)| (id.to_string(), value.clone()))
            .collect();
        assert_eq!(found, wanted, "{sort}");
    }
}

/// Five items whose values for a key rank 1, 0, 2, 0 and none: the second and fourth
/// tie, the last has no value.
const RANKS: [Option<u32>; 5] = [Some(1), Some(0), Some(2), Some(0), None];

fn expected(items: &[ItemId; 5], ranks: [Option<u32>; 5], values: [Value; 5]) -> Vec<Expected> {
    items
        .iter()
        .zip(ranks)
        .zip(values)
        .map(|((id, rank), value)| (*id, rank, value))
        .collect()
}

// Each kind of value, both ways.

#[tokio::test]
async fn text_sorts_both_ways_ignoring_case_with_no_value_last() {
    let server = TestServer::start().await;
    // Byte order would put "Apple" and "Banana" before "apple".
    let words = ["Banana", "apple", "cherry", "Apple"];
    let mut items = Vec::new();
    for word in words {
        items.push(add(&server, word).await);
    }
    items.push(server.add_item(ItemSpec::default()).await);
    let items: [ItemId; 5] = items.try_into().unwrap();
    define(&server, "note", "text", &[]).await;
    define(&server, "link", "url", &[]).await;
    for (item, word) in items.iter().zip(words) {
        for key in ["description", "artist", "album", "note"] {
            set(&server, *item, key, json!(word)).await;
        }
        let url = format!("https://example.com/{word}");
        set(&server, *item, "source", json!(url)).await;
        set(&server, *item, "link", json!(url)).await;
        set_version(
            &server,
            *item,
            "media_type",
            Sql::Text(format!("image/{word}")),
        )
        .await;
    }
    let values = |write: &dyn Fn(&str) -> String| {
        let mut values = words.map(|word| json!(write(word))).to_vec();
        values.push(Value::Null);
        <[Value; 5]>::try_from(values).unwrap()
    };
    for key in ["title", "description", "artist", "album", "note"] {
        assert_sorts_both_ways(
            &server,
            key,
            &expected(&items, RANKS, values(&|w| w.into())),
        )
        .await;
    }
    for key in ["source", "link"] {
        let urls = values(&|word| format!("https://example.com/{word}"));
        assert_sorts_both_ways(&server, key, &expected(&items, RANKS, urls)).await;
    }
    let types = values(&|word| format!("image/{word}"));
    assert_sorts_both_ways(&server, "type", &expected(&items, RANKS, types)).await;
}

#[tokio::test]
async fn text_compares_digit_runs_as_numbers() {
    let server = TestServer::start().await;
    for title in ["Part 10", "part 2", "Part 1"] {
        add(&server, title).await;
    }
    let body = range(&server, "/api/places/all/items?sort=title:asc").await;
    assert_eq!(titles(&body), ["Part 1", "part 2", "Part 10"]);
    let body = range(&server, "/api/places/all/items?sort=title:desc").await;
    assert_eq!(titles(&body), ["Part 10", "part 2", "Part 1"]);
}

#[tokio::test]
async fn text_sorts_an_accented_letter_with_its_base_letter() {
    let server = TestServer::start().await;
    for title in ["Fay", "\u{c9}mile", "Eli", "Emile"] {
        add(&server, title).await;
    }
    let body = range(&server, "/api/places/all/items?sort=title:asc").await;
    assert_eq!(titles(&body), ["Eli", "Emile", "\u{c9}mile", "Fay"]);
}

#[tokio::test]
async fn numbers_sort_both_ways_with_no_value_last() {
    let server = TestServer::start().await;
    let mut items = Vec::new();
    for pages in [2, 1, 3, 1, 1] {
        let spec = ItemSpec {
            pages,
            ..ItemSpec::default()
        };
        items.push(server.add_item(spec).await);
    }
    let items: [ItemId; 5] = items.try_into().unwrap();
    define(&server, "weight", "number", &[]).await;
    for (item, (number, decimal)) in items
        .iter()
        .zip([(3, 2.5), (1, -1.0), (5, 10.0), (1, -1.0)])
    {
        set(&server, *item, "rating", json!(number)).await;
        set(&server, *item, "weight", json!(decimal)).await;
        set_version(&server, *item, "width", Sql::Integer(number)).await;
        set_version(&server, *item, "height", Sql::Integer(number)).await;
    }
    let integers = [json!(3), json!(1), json!(5), json!(1), Value::Null];
    for key in ["rating", "width", "height"] {
        assert_sorts_both_ways(&server, key, &expected(&items, RANKS, integers.clone())).await;
    }
    let decimals = [
        json!(2.5),
        json!(-1.0),
        json!(10.0),
        json!(-1.0),
        Value::Null,
    ];
    assert_sorts_both_ways(&server, "weight", &expected(&items, RANKS, decimals)).await;
    // Every item has a page count.
    let pages = [json!(2), json!(1), json!(3), json!(1), json!(1)];
    let ranks = [Some(1), Some(0), Some(2), Some(0), Some(0)];
    assert_sorts_both_ways(&server, "pages", &expected(&items, ranks, pages)).await;
}

#[tokio::test]
async fn dates_sort_both_ways_in_milliseconds_with_no_value_last() {
    let server = TestServer::start().await;
    let mut items = Vec::new();
    for _ in 0..5 {
        items.push(server.add_item(ItemSpec::default()).await);
    }
    let items: [ItemId; 5] = items.try_into().unwrap();
    define(&server, "due", "date", &[]).await;
    let dates = [2_000, 1_000, 3_000, 1_000, 1_000];
    for (item, at) in items.iter().zip(dates).take(4) {
        set(&server, *item, "date", json!(at)).await;
        set(&server, *item, "due", json!(at)).await;
    }
    // After the changes above, which set the changed date.
    for (item, at) in items.iter().zip(dates) {
        server.set_added_at(*item, at).await;
        set_item(&server, *item, "changed_at", Sql::Integer(at)).await;
    }
    let values = dates.map(|at| json!(at));
    let mut missing = values.clone();
    missing[4] = Value::Null;
    for key in ["date", "due"] {
        assert_sorts_both_ways(&server, key, &expected(&items, RANKS, missing.clone())).await;
    }
    // Every item has an added and a changed date.
    let ranks = [Some(1), Some(0), Some(2), Some(0), Some(0)];
    for key in ["added", "changed"] {
        assert_sorts_both_ways(&server, key, &expected(&items, ranks, values.clone())).await;
    }
}

#[tokio::test]
async fn sizes_sort_both_ways() {
    let server = TestServer::start().await;
    let mut items = Vec::new();
    for size in [300, 100, 500, 100] {
        let item = server.add_item(ItemSpec::default()).await;
        server
            .sql(
                "UPDATE blobs SET size = ?2 WHERE id = (SELECT blob_id FROM versions \
                 WHERE is_default = 1 AND page_id = \
                 (SELECT id FROM pages WHERE item_id = ?1 AND position = 0))",
                vec![key(item), Sql::Integer(size)],
            )
            .await;
        items.push((item, size));
    }
    // An item whose first page has no default version has no size.
    let bare = server.add_item(ItemSpec::default()).await;
    server
        .sql(
            "UPDATE versions SET is_default = 0 WHERE page_id = \
             (SELECT id FROM pages WHERE item_id = ?1)",
            vec![key(bare)],
        )
        .await;
    let mut ids: Vec<ItemId> = items.iter().map(|(item, _)| *item).collect();
    ids.push(bare);
    let sizes = [json!(300), json!(100), json!(500), json!(100), Value::Null];
    let ids: [ItemId; 5] = ids.try_into().unwrap();
    assert_sorts_both_ways(&server, "size", &expected(&ids, RANKS, sizes)).await;
}

#[tokio::test]
async fn durations_sort_both_ways_with_no_value_last() {
    let server = TestServer::start().await;
    let mut items = Vec::new();
    for _ in 0..5 {
        items.push(server.add_item(ItemSpec::default()).await);
    }
    let items: [ItemId; 5] = items.try_into().unwrap();
    for (item, ms) in items.iter().zip([4_500, 900, 60_000, 900]) {
        set_version(&server, *item, "duration_ms", Sql::Integer(ms)).await;
    }
    let values = [
        json!(4_500),
        json!(900),
        json!(60_000),
        json!(900),
        Value::Null,
    ];
    assert_sorts_both_ways(&server, "duration", &expected(&items, RANKS, values)).await;
}

#[tokio::test]
async fn a_single_choice_sorts_in_its_choices_order_not_by_name() {
    let server = TestServer::start().await;
    let mut items = Vec::new();
    for _ in 0..5 {
        items.push(server.add_item(ItemSpec::default()).await);
    }
    let items: [ItemId; 5] = items.try_into().unwrap();
    define(&server, "shade", "choice", &["zebra", "apple", "mango"]).await;
    let names = ["apple", "zebra", "mango", "zebra"];
    for (item, name) in items.iter().zip(names) {
        set(&server, *item, "shade", json!(name)).await;
    }
    let values = [
        json!("apple"),
        json!("zebra"),
        json!("mango"),
        json!("zebra"),
        Value::Null,
    ];
    assert_sorts_both_ways(&server, "shade", &expected(&items, RANKS, values)).await;
    let body = range(&server, "/api/places/all/items?sort=shade:asc").await;
    let shades: Vec<Value> = body["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|item| item["sort_value"].clone())
        .collect();
    assert_eq!(
        shades,
        [
            json!("zebra"),
            json!("zebra"),
            json!("apple"),
            json!("mango"),
            Value::Null
        ]
    );
}

#[tokio::test]
async fn yes_no_sorts_no_before_yes_with_no_value_last() {
    let server = TestServer::start().await;
    let mut items = Vec::new();
    for _ in 0..5 {
        items.push(server.add_item(ItemSpec::default()).await);
    }
    let items: [ItemId; 5] = items.try_into().unwrap();
    define(&server, "done", "yes_no", &[]).await;
    for (item, done) in items.iter().zip([true, false, true, false]) {
        set(&server, *item, "done", json!(done)).await;
    }
    let ranks = [Some(1), Some(0), Some(1), Some(0), None];
    let values = [
        json!(true),
        json!(false),
        json!(true),
        json!(false),
        Value::Null,
    ];
    assert_sorts_both_ways(&server, "done", &expected(&items, ranks, values)).await;
}

#[tokio::test]
async fn users_sort_by_name_both_ways_with_no_value_last() {
    let server = TestServer::start().await;
    let mut users = Vec::new();
    // Byte order would put "Bob" before "alice".
    for name in ["Bob", "alice", "carol"] {
        users.push(server.pair(name, Role::Editor).await.user.id);
    }
    let mut items = Vec::new();
    for _ in 0..5 {
        items.push(server.add_item(ItemSpec::default()).await);
    }
    let items: [ItemId; 5] = items.try_into().unwrap();
    let by = [
        Some(users[0]),
        Some(users[1]),
        Some(users[2]),
        Some(users[1]),
        None,
    ];
    for (item, user) in items.iter().zip(by) {
        let user = user.map_or(Sql::Null, Sql::Integer);
        set_item(&server, *item, "added_by", user.clone()).await;
        set_item(&server, *item, "changed_by", user).await;
    }
    let values = [
        json!("Bob"),
        json!("alice"),
        json!("carol"),
        json!("alice"),
        Value::Null,
    ];
    for key in ["added_by", "changed_by"] {
        assert_sorts_both_ways(&server, key, &expected(&items, RANKS, values.clone())).await;
    }
}

#[tokio::test]
async fn kinds_sort_by_name_both_ways() {
    let server = TestServer::start().await;
    let mut items = Vec::new();
    for kind in [Kind::Video, Kind::Animation, Kind::Image, Kind::Animation] {
        let spec = ItemSpec {
            kind,
            ..ItemSpec::default()
        };
        items.push(server.add_item(spec).await);
    }
    // One whose first page has no default version has no kind.
    let bare = server.add_item(ItemSpec::default()).await;
    server
        .sql(
            "UPDATE versions SET is_default = 0 WHERE page_id = \
             (SELECT id FROM pages WHERE item_id = ?1)",
            vec![key(bare)],
        )
        .await;
    items.push(bare);
    let items: [ItemId; 5] = items.try_into().unwrap();
    let ranks = [Some(2), Some(0), Some(1), Some(0), None];
    let values = [
        json!("video"),
        json!("animation"),
        json!("image"),
        json!("animation"),
        Value::Null,
    ];
    assert_sorts_both_ways(&server, "kind", &expected(&items, ranks, values)).await;
}

// Random.

#[tokio::test]
async fn random_gives_one_order_per_seed_across_ranges_and_requests() {
    let server = TestServer::start().await;
    let mut all = Vec::new();
    for n in 0..12 {
        all.push(add(&server, &format!("item {n}")).await.to_string());
    }
    let whole = |seed: u32| {
        let server = &server;
        async move {
            range(
                server,
                &format!("/api/places/all/items?sort=random:{seed}&limit=500"),
            )
            .await
        }
    };
    let first = whole(42).await;
    assert_eq!(first["sort"], "random:42");
    assert!(
        first["items"]
            .as_array()
            .unwrap()
            .iter()
            .all(|item| item["sort_value"].is_null())
    );
    let order = ids(&first);
    assert_eq!(
        ids(&whole(42).await),
        order,
        "the same seed, the same order"
    );
    assert_ne!(ids(&whole(43).await), order, "another seed, another order");
    let mut sorted = order.clone();
    sorted.sort();
    all.sort();
    assert_eq!(sorted, all, "every item once");
    assert_ne!(order, all, "shuffled");

    // In ranges of five, with the snapshot: the same order, every item exactly once.
    let until = &first["until"];
    let mut ranged = Vec::new();
    for offset in [0, 5, 10] {
        let body = range(
            &server,
            &format!("/api/places/all/items?sort=random:42&offset={offset}&limit=5&until={until}"),
        )
        .await;
        ranged.extend(ids(&body));
    }
    assert_eq!(ranged, order);

    // A search in random over the same items gives the same order.
    let body = range(&server, "/api/search?sort=random:42&limit=500").await;
    assert_eq!(ids(&body), order);
}

// Places, defaults and refusals.

#[tokio::test]
async fn each_place_has_its_default_and_offers_every_field_sort_and_random() {
    let server = TestServer::start().await;
    let a = server.add_item(ItemSpec::titled("b").added_at(10)).await;
    let b = server.add_item(ItemSpec::titled("a").added_at(20)).await;
    let t = server
        .add_item(ItemSpec::titled("trashed").added_at(5).trashed_at(30))
        .await;
    server
        .add_item(ItemSpec::titled("also trashed").added_at(6).trashed_at(40))
        .await;
    define(&server, "note", "text", &[]).await;
    set(&server, a, "note", json!("z")).await;
    set(&server, b, "note", json!("y")).await;
    set(&server, t, "note", json!("y")).await;
    let reply = server
        .send(Method::POST, "/api/tags", json!({"name": "cat"}))
        .await;
    let tag = reply.json()["id"].as_i64().unwrap();
    for item in [a, b] {
        let reply = server
            .send(
                Method::PATCH,
                &format!("/api/items/{item}/tags"),
                json!({"add": [tag]}),
            )
            .await;
        assert_eq!(reply.status, 200, "{reply:?}");
    }
    let regular = make_collection(&server, json!({"name": "R"})).await.json()["id"]
        .as_i64()
        .unwrap();
    file(&server, regular, &[a, b]).await;
    let smart = make_collection(
        &server,
        json!({"name": "S", "smart": {"query": "", "sort": "Title:ASC"}}),
    )
    .await;
    assert_eq!(smart.status, 201, "{smart:?}");
    let smart = smart.json()["id"].as_i64().unwrap();
    let plain_smart = make_collection(&server, json!({"name": "P", "smart": {"query": ""}}))
        .await
        .json()["id"]
        .as_i64()
        .unwrap();

    let places = [
        (
            "/api/places/all/items".to_owned(),
            "added:desc",
            vec!["a", "b"],
        ),
        (
            "/api/places/inbox/items".into(),
            "added:desc",
            vec!["a", "b"],
        ),
        (
            format!("/api/tags/{tag}/items"),
            "added:desc",
            vec!["a", "b"],
        ),
        (
            format!("/api/collections/{regular}/items"),
            "collection",
            vec!["b", "a"],
        ),
        (
            format!("/api/collections/{smart}/items"),
            "title:asc",
            vec!["a", "b"],
        ),
        (
            format!("/api/collections/{plain_smart}/items"),
            "added:desc",
            vec!["a", "b"],
        ),
        ("/api/search".into(), "added:desc", vec!["a", "b"]),
        (
            "/api/places/trash/items".into(),
            "trashed:desc",
            vec!["also trashed", "trashed"],
        ),
    ];
    for (path, default, in_default) in &places {
        let body = range(&server, path).await;
        assert_eq!(
            (body["sort"].clone(), body["default_sort"].clone()),
            (json!(default), json!(default)),
            "{path}"
        );
        assert_eq!(titles(&body), *in_default, "{path}");
        // Every field sort, built-in or custom, and random.
        let body = range(&server, &format!("{path}?sort=TITLE:desc")).await;
        assert_eq!(body["sort"], "title:desc", "{path}");
        assert_eq!(body["default_sort"], json!(default), "{path}");
        let mut by_title = in_default.clone();
        by_title.sort();
        by_title.reverse();
        assert_eq!(titles(&body), by_title, "{path}");
        let body = range(&server, &format!("{path}?sort=Note:asc")).await;
        assert_eq!(body["sort"], "note:asc", "{path}");
        assert_eq!(
            range(&server, &format!("{path}?sort=random:1")).await["sort"],
            "random:1"
        );
    }
    // In the Trash, the custom field's missing value comes last.
    let body = range(&server, "/api/places/trash/items?sort=note:desc").await;
    assert_eq!(titles(&body), ["trashed", "also trashed"]);
}

#[tokio::test]
async fn a_sort_a_place_does_not_offer_or_that_does_not_parse_is_refused() {
    let server = TestServer::start().await;
    let tag = server
        .send(Method::POST, "/api/tags", json!({"name": "cat"}))
        .await
        .json()["id"]
        .as_i64()
        .unwrap();
    let regular = make_collection(&server, json!({"name": "R"})).await.json()["id"]
        .as_i64()
        .unwrap();
    let smart = make_collection(&server, json!({"name": "S", "smart": {"query": ""}}))
        .await
        .json()["id"]
        .as_i64()
        .unwrap();
    let everywhere = [
        "/api/places/all/items".to_owned(),
        "/api/places/inbox/items".into(),
        "/api/places/trash/items".into(),
        format!("/api/tags/{tag}/items"),
        format!("/api/collections/{regular}/items"),
        format!("/api/collections/{smart}/items"),
        "/api/search".into(),
    ];
    for path in &everywhere {
        for bad in [
            "nope:asc",
            "text:asc",
            "in:asc",
            "is:desc",
            "title",
            "title:up",
            "random",
            "random:-1",
            "random:4294967296",
            "added_newest",
            "",
        ] {
            assert_error(
                &server.get(&format!("{path}?sort={bad}")).await,
                400,
                "invalid_request",
            );
        }
        let collection = path.ends_with(&format!("/collections/{regular}/items"));
        let trash = path.ends_with("/trash/items");
        if !collection {
            assert_error(
                &server.get(&format!("{path}?sort=collection")).await,
                400,
                "invalid_request",
            );
        }
        if !trash {
            assert_error(
                &server.get(&format!("{path}?sort=trashed:desc")).await,
                400,
                "invalid_request",
            );
        }
    }
}

// The snapshot in every sort.

#[tokio::test]
async fn the_added_snapshot_holds_in_a_field_sort_and_in_random() {
    let server = TestServer::start().await;
    server.add_item(ItemSpec::titled("b").added_at(10)).await;
    server.add_item(ItemSpec::titled("c").added_at(20)).await;
    server
        .add_item(ItemSpec::titled("h").added_at(30).sensitive())
        .await;
    for sort in ["title:asc", "random:9"] {
        let first = range(&server, &format!("/api/places/all/items?sort={sort}")).await;
        assert_eq!(
            (first["until"].clone(), first["total"].clone()),
            (json!(20), json!(2))
        );
        // Added after the first range, and first in the sort.
        server.add_item(ItemSpec::titled("a").added_at(50)).await;
        let later = range(
            &server,
            &format!("/api/places/all/items?sort={sort}&until=20"),
        )
        .await;
        assert_eq!(later["total"], 2, "{sort}");
        let mut found = titles(&later);
        found.sort();
        assert_eq!(found, ["b", "c"], "{sort}");
        let search = range(&server, &format!("/api/search?sort={sort}&until=20")).await;
        assert_eq!(search["total"], 2, "{sort}");
        server
            .sql("DELETE FROM items WHERE title = 'a'", vec![])
            .await;
    }
    // The hidden item is in neither the total nor the snapshot of a caller who does not
    // see it, and is for one who does.
    let editor = server.pair("Ed", Role::Editor).await;
    let blind = server
        .device(&editor)
        .get("/api/places/all/items?sort=title:desc")
        .await
        .json();
    assert_eq!(
        (blind["total"].clone(), blind["until"].clone()),
        (json!(2), json!(20))
    );
    assert_eq!(titles(&blind), ["c", "b"]);
}

#[tokio::test]
async fn the_trash_in_trashed_asc_answers_the_oldest_trashed_first() {
    let server = TestServer::start().await;
    server
        .add_item(ItemSpec::titled("newer").added_at(1).trashed_at(300))
        .await;
    server
        .add_item(ItemSpec::titled("older").added_at(2).trashed_at(100))
        .await;
    server
        .add_item(ItemSpec::titled("middle").added_at(3).trashed_at(200))
        .await;
    let body = range(&server, "/api/places/trash/items?sort=trashed:asc").await;
    assert_eq!(titles(&body), ["older", "middle", "newer"]);
    let body = range(&server, "/api/places/trash/items?sort=trashed:desc").await;
    assert_eq!(titles(&body), ["newer", "middle", "older"]);
}

#[tokio::test]
async fn the_trashed_snapshot_holds_in_a_field_sort_in_the_trash() {
    let server = TestServer::start().await;
    server
        .add_item(ItemSpec::titled("b").added_at(10).trashed_at(100))
        .await;
    server
        .add_item(ItemSpec::titled("c").added_at(20).trashed_at(150))
        .await;
    let later = server.add_item(ItemSpec::titled("a").added_at(5)).await;
    let first = range(&server, "/api/places/trash/items?sort=title:asc").await;
    assert_eq!(
        (first["until"].clone(), first["total"].clone()),
        (json!(150), json!(2))
    );
    // Trashed after the first range, first in the sort, and added long before.
    server.trash_item_at(later, 200).await;
    let kept = range(&server, "/api/places/trash/items?sort=title:asc&until=150").await;
    assert_eq!(
        (titles(&kept), kept["total"].clone()),
        (vec!["b".to_owned(), "c".to_owned()], json!(2))
    );
    // After a reload it is there, with a newer snapshot.
    let reloaded = range(&server, "/api/places/trash/items?sort=title:asc").await;
    assert_eq!(
        (titles(&reloaded), reloaded["until"].clone()),
        (
            vec!["a".to_owned(), "b".to_owned(), "c".to_owned()],
            json!(200)
        )
    );
}

#[tokio::test]
async fn the_trashed_snapshot_holds_in_the_trashs_own_sort() {
    let server = TestServer::start().await;
    server
        .add_item(ItemSpec::titled("a").added_at(10).trashed_at(100))
        .await;
    let later = server.add_item(ItemSpec::titled("b").added_at(5)).await;
    let first = range(&server, "/api/places/trash/items?sort=trashed:asc").await;
    assert_eq!(first["until"], 100);
    assert_eq!(first["items"][0]["sort_value"], 100);
    // Trashed after the first range, though added long before.
    server.trash_item_at(later, 200).await;
    let kept = range(
        &server,
        "/api/places/trash/items?sort=trashed:asc&until=100",
    )
    .await;
    assert_eq!(
        (titles(&kept), kept["total"].clone()),
        (vec!["a".to_owned()], json!(1))
    );
}

#[tokio::test]
async fn the_position_snapshot_holds_in_a_collections_own_order() {
    let server = TestServer::start().await;
    let a = add(&server, "a").await;
    let collection = make_collection(&server, json!({"name": "C"})).await.json()["id"]
        .as_i64()
        .unwrap();
    file(&server, collection, &[a]).await;
    let path = format!("/api/collections/{collection}/items");
    let first = range(&server, &path).await;
    let until = first["until"].clone();
    assert_eq!(first["items"][0]["sort_value"], until);
    // Filed after the first range, though added before it.
    let b = server.add_item(ItemSpec::titled("b").added_at(1)).await;
    file(&server, collection, &[b]).await;
    let kept = range(&server, &format!("{path}?sort=collection&until={until}")).await;
    assert_eq!(
        (titles(&kept), kept["total"].clone()),
        (vec!["a".to_owned()], json!(1))
    );
}

// A smart collection's sort.

#[tokio::test]
async fn a_smart_collections_sort_is_checked_when_made_or_changed() {
    let server = TestServer::start().await;
    define(&server, "note", "text", &[]).await;
    for bad in [
        "title",
        "nope:asc",
        "collection",
        "trashed:desc",
        "text:asc",
        "random:x",
    ] {
        let reply = make_collection(
            &server,
            json!({"name": "S", "smart": {"query": "", "sort": bad}}),
        )
        .await;
        assert_error(&reply, 400, "invalid_request");
    }
    let reply = make_collection(
        &server,
        json!({"name": "S", "smart": {"query": "", "sort": "note:desc"}}),
    )
    .await;
    assert_eq!(reply.status, 201, "{reply:?}");
    let id = reply.json()["id"].as_i64().unwrap();
    let path = format!("/api/collections/{id}");
    for bad in ["title", "nope:asc", "collection", "trashed:asc"] {
        let reply = server
            .send(Method::PATCH, &path, json!({"sort": bad}))
            .await;
        assert_error(&reply, 400, "invalid_request");
    }
    assert_eq!(server.get(&path).await.json()["sort"], "note:desc");
    for good in [json!("random:3"), json!("Added:Asc"), Value::Null] {
        let reply = server
            .send(Method::PATCH, &path, json!({"sort": good}))
            .await;
        assert_eq!(reply.status, 200, "{reply:?}");
    }
}

#[tokio::test]
async fn a_smart_collections_saved_sort_is_its_default_until_its_field_is_deleted() {
    let server = TestServer::start().await;
    let field = define(&server, "note", "text", &[]).await;
    let old = server.add_item(ItemSpec::titled("old").added_at(10)).await;
    let new = server.add_item(ItemSpec::titled("new").added_at(20)).await;
    set(&server, old, "note", json!("b")).await;
    set(&server, new, "note", json!("a")).await;
    let reply = make_collection(
        &server,
        json!({"name": "S", "smart": {"query": "", "sort": "note:asc"}}),
    )
    .await;
    let id = reply.json()["id"].as_i64().unwrap();
    let path = format!("/api/collections/{id}/items");
    let body = range(&server, &path).await;
    assert_eq!(
        (body["sort"].clone(), body["default_sort"].clone()),
        (json!("note:asc"), json!("note:asc"))
    );
    assert_eq!(titles(&body), ["new", "old"]);
    assert_eq!(body["items"][0]["sort_value"], "a");
    // A sort asked for wins over the saved one.
    let body = range(&server, &format!("{path}?sort=note:desc")).await;
    assert_eq!(titles(&body), ["old", "new"]);

    let reply = server
        .request(Method::DELETE, &format!("/api/fields/{field}"))
        .await;
    assert_eq!(reply.status, 204, "{reply:?}");
    let body = range(&server, &path).await;
    assert_eq!(
        (body["sort"].clone(), body["default_sort"].clone()),
        (json!("added:desc"), json!("added:desc"))
    );
    assert_eq!(titles(&body), ["new", "old"]);
    assert_error(
        &server.get(&format!("{path}?sort=note:asc")).await,
        400,
        "invalid_request",
    );
}
