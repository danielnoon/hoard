//! Searching over HTTP: `GET /api/search`, each key as the design's Values read it, a
//! query's mistakes, the scope, the sensitive filter, and values that never reach the SQL.

mod support;

use hoard_api::{ItemId, Kind, Role};
use hyper::Method;
use rusqlite::types::Value as Sql;
use serde_json::{Value, json};
use support::{ItemSpec, Reply, TestServer};

/// 2026-01-01T00:00:00Z.
const JAN: i64 = 1_767_225_600_000;
const DAY: i64 = 86_400_000;
const MINUTE: i64 = 60_000;

/// `text` percent-encoded for a query string: every byte but the unreserved ones.
fn encode(text: &str) -> String {
    text.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => {
                (b as char).to_string()
            }
            _ => format!("%{b:02X}"),
        })
        .collect()
}

fn path(q: &str, rest: &str) -> String {
    format!("/api/search?q={}{rest}", encode(q))
}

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

/// The titles a query finds as the owner, sorted, with `rest` added to the query string.
async fn found_with(server: &TestServer, q: &str, rest: &str) -> Vec<String> {
    let reply = server.get(&path(q, &format!("&limit=500{rest}"))).await;
    assert_eq!(reply.status, 200, "{q}: {reply:?}");
    let mut titles = titles(&reply.json());
    titles.sort();
    titles
}

async fn found(server: &TestServer, q: &str) -> Vec<String> {
    found_with(server, q, "").await
}

/// The mistakes a query has, as (start, end, reason, unfinished).
async fn mistakes(server: &TestServer, q: &str) -> Vec<(u64, u64, String, bool)> {
    let reply = server.get(&path(q, "")).await;
    assert_error(&reply, 400, "invalid_query");
    reply.json()["mistakes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|mistake| {
            (
                mistake["start"].as_u64().unwrap(),
                mistake["end"].as_u64().unwrap(),
                mistake["reason"].as_str().unwrap().to_owned(),
                mistake["unfinished"].as_bool().unwrap(),
            )
        })
        .collect()
}

fn mistake(start: u64, end: u64, reason: &str, unfinished: bool) -> (u64, u64, String, bool) {
    (start, end, reason.to_owned(), unfinished)
}

async fn add(server: &TestServer, title: &str) -> ItemId {
    server.add_item(ItemSpec::titled(title)).await
}

fn strings(list: &[&str]) -> Vec<String> {
    let mut list: Vec<String> = list.iter().map(|s| (*s).to_owned()).collect();
    list.sort();
    list
}

async fn set(server: &TestServer, item: ItemId, key: &str, value: Value) {
    let reply = server
        .send(
            Method::PATCH,
            &format!("/api/items/{item}/fields"),
            json!({"set": [{"key": key, "value": value}]}),
        )
        .await;
    assert_eq!(reply.status, 204, "{reply:?}");
}

async fn tag(server: &TestServer, item: ItemId, names: &[&str]) {
    let reply = server
        .send(
            Method::PATCH,
            &format!("/api/items/{item}/tags"),
            json!({"add": names}),
        )
        .await;
    assert_eq!(reply.status, 200, "{reply:?}");
}

async fn make_tag(server: &TestServer, name: &str, parent: Option<i64>) -> i64 {
    let reply = server
        .send(
            Method::POST,
            "/api/tags",
            json!({"name": name, "parent": parent}),
        )
        .await;
    assert_eq!(reply.status, 201, "{reply:?}");
    reply.json()["id"].as_i64().unwrap()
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

async fn make_collection(server: &TestServer, body: Value) -> i64 {
    let reply = server.send(Method::POST, "/api/collections", body).await;
    assert_eq!(reply.status, 201, "{reply:?}");
    reply.json()["id"].as_i64().unwrap()
}

async fn file(server: &TestServer, collection: i64, items: &[ItemId]) {
    let reply = server
        .send(
            Method::PATCH,
            &format!("/api/collections/{collection}/items"),
            json!({"add": items}),
        )
        .await;
    assert_eq!(reply.status, 200, "{reply:?}");
}

fn key(item: ItemId) -> Sql {
    Sql::Blob(item.as_bytes().to_vec())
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

/// Sets the size of the blob of the default version of the item's first page.
async fn set_size(server: &TestServer, item: ItemId, size: i64) {
    server
        .sql(
            "UPDATE blobs SET size = ?2 WHERE id = (SELECT blob_id FROM versions \
             WHERE is_default = 1 AND page_id = \
             (SELECT id FROM pages WHERE item_id = ?1 AND position = 0))",
            vec![key(item), Sql::Integer(size)],
        )
        .await;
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

// The range.

#[tokio::test]
async fn a_search_answers_a_range_of_its_matches_newest_added_first() {
    let server = TestServer::start().await;
    for (title, at) in [("a", 10), ("b", 20), ("c", 30), ("d", 40)] {
        server.add_item(ItemSpec::titled(title).added_at(at)).await;
    }
    server
        .add_item(ItemSpec::titled("trashed").added_at(50).trashed_at(60))
        .await;

    let reply = server.get("/api/search").await;
    assert_eq!(reply.status, 200, "{reply:?}");
    let range = reply.json();
    assert_eq!(
        titles(&range),
        ["d", "c", "b", "a"],
        "an empty query matches all"
    );
    assert_eq!(range["total"], 4);
    assert_eq!(range["until"], 40);
    assert_eq!(range["sort"], "added:desc");
    assert_eq!(range["default_sort"], "added:desc");
    assert_eq!(range["items"][0]["sort_value"], 40);

    let range = server
        .get(&path("-title:a", "&offset=1&limit=1&sort=added:asc"))
        .await
        .json();
    assert_eq!(
        (titles(&range), range["total"].clone()),
        (vec!["c".into()], json!(3))
    );

    // Items added after the snapshot are left out of later ranges.
    server.add_item(ItemSpec::titled("e").added_at(70)).await;
    let range = server.get(&path("", "&until=40&limit=2")).await.json();
    assert_eq!(titles(&range), ["d", "c"]);
    assert_eq!(
        (range["total"].clone(), range["until"].clone()),
        (json!(4), json!(40))
    );
    let range = server.get(&path("", "&offset=9")).await.json();
    assert_eq!(
        (titles(&range).len(), range["total"].clone()),
        (0, json!(5))
    );

    let nothing = server.get(&path("title:nothing", "")).await.json();
    assert_eq!(
        (nothing["total"].clone(), nothing["until"].clone()),
        (json!(0), Value::Null)
    );
}

#[tokio::test]
async fn a_search_request_that_is_not_valid_is_refused() {
    let server = TestServer::start().await;
    for bad in [
        "/api/search?limit=0",
        "/api/search?limit=501",
        "/api/search?sort=collection",
        "/api/search?sort=trashed:desc",
        "/api/search?sort=random",
        "/api/search?sort=nope:asc",
        "/api/search?sort=in:asc",
        "/api/search?order=added_newest",
        "/api/search?utc_offset=1081",
        "/api/search?utc_offset=-1081",
        "/api/search?scope=trash",
        "/api/search?scope=tag:x",
        "/api/search?sort=title",
    ] {
        assert_error(&server.get(bad).await, 400, "invalid_request");
    }
    let long = "a".repeat(4097);
    assert_error(&server.get(&path(&long, "")).await, 400, "invalid_request");
    let fits = format!("title:{}", "a".repeat(4090));
    assert_eq!(server.get(&path(&fits, "")).await.status, 200);
}

#[tokio::test]
async fn a_search_needs_view() {
    let server = TestServer::start().await;
    assert_error(
        &server.network(None).get("/api/search").await,
        401,
        "unauthenticated",
    );
    let viewer = server.pair("viewer", Role::Viewer).await;
    assert_eq!(server.device(&viewer).get("/api/search").await.status, 200);
}

// The keys.

#[tokio::test]
async fn a_text_key_matches_a_value_containing_the_text_ignoring_case() {
    let server = TestServer::start().await;
    let ecole = add(&server, "Une école").await;
    let other = add(&server, "Ecole sans accent").await;
    add(&server, "").await;
    set(&server, ecole, "description", json!("Sur la COLLINE")).await;
    set(&server, ecole, "artist", json!("Ὀδυσσεύς")).await;
    set(&server, ecole, "album", json!("Ithaca")).await;
    set(&server, other, "source", json!("https://example.com/Path")).await;
    set_version(&server, ecole, "media_type", Sql::Text("image/png".into())).await;
    set_version(&server, other, "media_type", Sql::Text("video/mp4".into())).await;

    assert_eq!(found(&server, "title:ÉCOLE").await, ["Une école"]);
    assert_eq!(found(&server, "title:école").await, ["Une école"]);
    assert_eq!(found(&server, "title:ecole").await, ["Ecole sans accent"]);
    assert_eq!(found(&server, "Title:\"une é\"").await, ["Une école"]);
    assert_eq!(found(&server, "description:colline").await, ["Une école"]);
    assert_eq!(found(&server, "artist:ὀδυσσεύς").await, ["Une école"]);
    assert_eq!(found(&server, "album:ITHA").await, ["Une école"]);
    assert_eq!(
        found(&server, "source:example.com/path").await,
        ["Ecole sans accent"]
    );
    assert_eq!(found(&server, "type:PNG").await, ["Une école"]);
    assert_eq!(
        found(&server, "type:png,mp4").await,
        strings(&["Une école", "Ecole sans accent"])
    );
}

#[tokio::test]
async fn text_matches_word_prefixes_ignoring_case_and_accents() {
    let server = TestServer::start().await;
    let panda = add(&server, "Red Panda").await;
    let ecole = add(&server, "Une école").await;
    let notes = add(&server, "notes").await;
    let link = add(&server, "link").await;
    define(&server, "memo", "text", &[]).await;
    define(&server, "site", "url", &[]).await;
    set(&server, ecole, "description", json!("Sur la colline")).await;
    set(&server, panda, "artist", json!("Ansel Adams")).await;
    set(&server, panda, "album", json!("Été indien")).await;
    set(&server, notes, "memo", json!("bamboo forest")).await;
    set(&server, link, "site", json!("https://bamboo.example")).await;

    assert_eq!(found(&server, "text:pand").await, ["Red Panda"]);
    assert_eq!(found(&server, "text:ECOLE").await, ["Une école"]);
    assert_eq!(found(&server, "text:coll").await, ["Une école"]);
    assert_eq!(found(&server, "text:ansel").await, ["Red Panda"]);
    assert_eq!(found(&server, "text:ETE").await, ["Red Panda"]);
    assert_eq!(found(&server, "text:indien").await, ["Red Panda"]);
    assert_eq!(found(&server, "text:\"red pan\"").await, ["Red Panda"]);
    assert_eq!(
        found(&server, "text:\"pan red\"").await,
        ["Red Panda"],
        "any order"
    );
    assert!(
        found(&server, "text:\"red ecole\"").await.is_empty(),
        "all words"
    );
    assert!(
        found(&server, "text:anda").await.is_empty(),
        "a word's start"
    );
    assert_eq!(
        found(&server, "text:bamb").await,
        ["notes"],
        "text fields, not URLs"
    );
}

#[tokio::test]
async fn dates_are_prefixes_with_five_operators_read_in_the_time_zone_given() {
    let server = TestServer::start().await;
    let december = add(&server, "december").await;
    let january = add(&server, "january").await;
    let late = add(&server, "late january").await;
    let march = add(&server, "march").await;
    add(&server, "undated").await;
    set(&server, december, "date", json!(JAN - DAY)).await;
    set(&server, january, "date", json!(JAN + 14 * DAY)).await;
    // 23:30 on the 31st in UTC is February an hour ahead of it.
    set(&server, late, "date", json!(JAN + 31 * DAY - 30 * MINUTE)).await;
    set(&server, march, "date", json!(JAN + 70 * DAY)).await;

    assert_eq!(
        found(&server, "date:2026-01").await,
        ["january", "late january"]
    );
    assert_eq!(found(&server, "date:2026-01-15").await, ["january"]);
    assert_eq!(found(&server, "date:2025").await, ["december"]);
    assert_eq!(found(&server, "date:>2026-01").await, ["march"]);
    assert_eq!(
        found(&server, "date:>=2026-01").await,
        ["january", "late january", "march"]
    );
    assert_eq!(found(&server, "date:<2026-01").await, ["december"]);
    assert_eq!(
        found(&server, "date:<=2026-01").await,
        ["december", "january", "late january"]
    );
    assert_eq!(
        found_with(&server, "date:2026-02", "&utc_offset=60").await,
        ["late january"]
    );
    assert_eq!(
        found_with(&server, "date:2026-01", "&utc_offset=60").await,
        ["january"]
    );
    assert_eq!(
        found_with(&server, "date:2025", "&utc_offset=-60").await,
        ["december"]
    );

    // The library's own dates.
    server.set_added_at(march, JAN + 70 * DAY).await;
    assert_eq!(found(&server, "added:2026-03").await, ["march"]);
    server
        .sql("UPDATE items SET changed_at = ?1", vec![Sql::Integer(JAN)])
        .await;
    assert_eq!(found(&server, "changed:2026-01-01").await.len(), 5);
    assert!(found(&server, "changed:>2026").await.is_empty());
}

#[tokio::test]
async fn sizes_and_durations_name_the_span_their_units_give() {
    let server = TestServer::start().await;
    let small = add(&server, "small").await;
    let ten = add(&server, "ten").await;
    let big = add(&server, "big").await;
    set_size(&server, small, 999).await;
    set_size(&server, ten, 10_500_000).await;
    set_size(&server, big, 1_550_000_000).await;
    assert_eq!(found(&server, "size:10MB").await, ["ten"]);
    assert_eq!(found(&server, "size:10mb").await, ["ten"]);
    assert_eq!(found(&server, "size:1.5GB").await, ["big"]);
    assert_eq!(found(&server, "size:999").await, ["small"]);
    assert_eq!(found(&server, "size:>10MB").await, ["big"]);
    assert_eq!(found(&server, "size:>=10MB").await, ["big", "ten"]);
    assert_eq!(found(&server, "size:<1KB").await, ["small"]);
    assert_eq!(found(&server, "size:..10MB").await, ["small", "ten"]);
    assert_eq!(found(&server, "size:1KB..").await, ["big", "ten"]);

    set_version(&server, small, "duration_ms", Sql::Integer(90_400)).await;
    set_version(
        &server,
        ten,
        "duration_ms",
        Sql::Integer(5 * 60_000 + 30_000),
    )
    .await;
    set_version(&server, big, "duration_ms", Sql::Integer(5_400_000)).await;
    assert_eq!(found(&server, "duration:1:30").await, ["small"]);
    assert_eq!(found(&server, "duration:90s").await, ["small"]);
    assert_eq!(found(&server, "duration:90").await, ["small"]);
    assert_eq!(found(&server, "duration:5m").await, ["ten"]);
    assert_eq!(found(&server, "duration:1h30m").await, ["big"]);
    assert_eq!(found(&server, "duration:1h").await, ["big"]);
    assert_eq!(found(&server, "duration:>5m").await, ["big"]);
    assert_eq!(found(&server, "duration:<=5m").await, ["small", "ten"]);
}

#[tokio::test]
async fn numbers_ranges_lists_and_the_files_own_fields() {
    let server = TestServer::start().await;
    let items = [
        add(&server, "one").await,
        add(&server, "two").await,
        add(&server, "four").await,
        add(&server, "five").await,
    ];
    for (item, rating) in items.iter().zip([1, 2, 4, 5]) {
        set(&server, *item, "rating", json!(rating)).await;
    }
    add(&server, "unrated").await;
    assert_eq!(found(&server, "rating:4").await, ["four"]);
    assert_eq!(found(&server, "rating:2..4").await, ["four", "two"]);
    assert_eq!(found(&server, "rating:..2").await, ["one", "two"]);
    assert_eq!(found(&server, "rating:4..").await, ["five", "four"]);
    assert_eq!(found(&server, "rating:1,5").await, ["five", "one"]);
    assert_eq!(
        found(&server, "rating:1,4..").await,
        ["five", "four", "one"]
    );
    assert_eq!(found(&server, "rating:>=4").await, ["five", "four"]);

    set_version(&server, items[0], "width", Sql::Integer(800)).await;
    set_version(&server, items[0], "height", Sql::Integer(600)).await;
    set_version(&server, items[1], "width", Sql::Integer(1920)).await;
    set_version(&server, items[1], "kind", Sql::Text("video".into())).await;
    assert_eq!(found(&server, "width:>1000").await, ["two"]);
    assert_eq!(found(&server, "height:600").await, ["one"]);
    assert_eq!(found(&server, "kind:video").await, ["two"]);
    assert_eq!(found(&server, "kind:VIDEO,audio").await, ["two"]);
    assert_eq!(found(&server, "kind:image").await.len(), 4);

    server
        .add_item(ItemSpec {
            pages: 3,
            kind: Kind::Audio,
            ..ItemSpec::titled("album")
        })
        .await;
    assert_eq!(found(&server, "pages:3").await, ["album"]);
    assert_eq!(found(&server, "pages:>1").await, ["album"]);
    assert_eq!(found(&server, "kind:audio").await, ["album"]);
}

#[tokio::test]
async fn an_empty_quoted_value_is_no_value_and_its_negation_any_value() {
    let server = TestServer::start().await;
    let titled = add(&server, "titled").await;
    let blank = server.add_item(ItemSpec::default()).await;
    define(&server, "mood", "text", &[]).await;
    set(&server, titled, "rating", json!(3)).await;
    set(&server, titled, "mood", json!("calm")).await;
    set_version(&server, blank, "media_type", Sql::Text("image/gif".into())).await;

    assert_eq!(found(&server, "title:\"\"").await, [""]);
    assert_eq!(found(&server, "-title:\"\"").await, ["titled"]);
    assert_eq!(found(&server, "rating:\"\"").await, [""]);
    assert_eq!(found(&server, "-rating:\"\"").await, ["titled"]);
    assert_eq!(found(&server, "mood:\"\"").await, [""]);
    assert_eq!(found(&server, "-mood:\"\"").await, ["titled"]);
    assert_eq!(found(&server, "type:\"\"").await, ["titled"]);
    assert_eq!(found(&server, "added_by:\"\"").await, Vec::<String>::new());
}

#[tokio::test]
async fn a_negated_term_includes_items_with_no_value() {
    let server = TestServer::start().await;
    let high = add(&server, "high").await;
    let low = add(&server, "low").await;
    add(&server, "unrated").await;
    define(&server, "mood", "text", &[]).await;
    set(&server, high, "rating", json!(5)).await;
    set(&server, low, "rating", json!(2)).await;
    set(&server, high, "mood", json!("calm")).await;
    set_version(&server, high, "media_type", Sql::Text("image/png".into())).await;

    assert_eq!(found(&server, "-rating:>3").await, ["low", "unrated"]);
    assert_eq!(found(&server, "-mood:calm").await, ["low", "unrated"]);
    assert_eq!(found(&server, "-title:hi").await, ["low", "unrated"]);
    assert_eq!(found(&server, "-type:png").await, ["low", "unrated"]);
    assert_eq!(found(&server, "-date:2026").await.len(), 3);
    assert_eq!(
        found(&server, "-(rating:>3 or mood:calm)").await,
        ["low", "unrated"]
    );
}

#[tokio::test]
async fn in_names_a_collection_by_its_path_and_matches_what_is_beneath_it() {
    let server = TestServer::start().await;
    let skull = add(&server, "skull").await;
    let hand = add(&server, "hand").await;
    add(&server, "loose").await;
    let reference = make_collection(&server, json!({"name": "Reference"})).await;
    let anatomy = make_collection(&server, json!({"name": "Anatomy", "parent": reference})).await;
    let other = make_collection(&server, json!({"name": "Other"})).await;
    make_collection(&server, json!({"name": "Anatomy", "parent": other})).await;
    file(&server, anatomy, &[skull]).await;
    file(&server, reference, &[hand]).await;

    assert_eq!(found(&server, "in:Reference").await, ["hand", "skull"]);
    assert_eq!(found(&server, "in:reference/ANATOMY").await, ["skull"]);
    assert!(found(&server, "in:Other/Anatomy").await.is_empty());
    assert_eq!(
        found(&server, "in:Other/Anatomy,Reference/Anatomy").await,
        ["skull"]
    );
    assert_eq!(found(&server, "in:\"Reference/Anatomy\"").await, ["skull"]);
    assert_eq!(found(&server, "-in:Reference").await, ["loose"]);
}

#[tokio::test]
async fn is_matches_the_inbox_sensitive_items_and_untagged_ones() {
    let server = TestServer::start().await;
    owner_sees_sensitive(&server).await;
    server.add_item(ItemSpec::titled("new")).await;
    server.add_item(ItemSpec::titled("triaged").triaged()).await;
    let hidden = server
        .add_item(ItemSpec::titled("hidden").triaged().sensitive())
        .await;
    tag(&server, hidden, &["cat"]).await;

    assert_eq!(found(&server, "is:inbox").await, ["new"]);
    assert_eq!(found(&server, "is:Sensitive").await, ["hidden"]);
    assert_eq!(found(&server, "is:untagged").await, ["new", "triaged"]);
    assert_eq!(found(&server, "-is:untagged").await, ["hidden"]);
    assert_eq!(
        found(&server, "is:inbox,sensitive").await,
        ["hidden", "new"]
    );
}

#[tokio::test]
async fn a_tag_matches_items_carrying_it_or_a_tag_beneath_it_by_name_or_alias() {
    let server = TestServer::start().await;
    let animal = make_tag(&server, "Animal", None).await;
    make_tag(&server, "Cat", Some(animal)).await;
    let reply = server
        .send(
            Method::PATCH,
            &format!("/api/tags/{animal}"),
            json!({"add_aliases": ["beast"]}),
        )
        .await;
    assert_eq!(reply.status, 200, "{reply:?}");
    let tom = add(&server, "tom").await;
    let generic = add(&server, "generic").await;
    add(&server, "plant").await;
    tag(&server, tom, &["cat"]).await;
    tag(&server, generic, &["animal"]).await;

    assert_eq!(found(&server, "animal").await, ["generic", "tom"]);
    assert_eq!(found(&server, "BEAST").await, ["generic", "tom"]);
    assert_eq!(found(&server, "cat").await, ["tom"]);
    assert_eq!(found(&server, "-cat").await, ["generic", "plant"]);
}

#[tokio::test]
async fn custom_fields_of_every_type_match_by_their_key() {
    let server = TestServer::start().await;
    define(&server, "memo", "text", &[]).await;
    define(&server, "weight", "number", &[]).await;
    define(&server, "shot", "date", &[]).await;
    define(&server, "home", "url", &[]).await;
    define(&server, "mood", "choice", &["Calm", "Angry"]).await;
    define(&server, "done", "yes_no", &[]).await;
    let a = add(&server, "a").await;
    let b = add(&server, "b").await;
    add(&server, "c").await;
    set(&server, a, "memo", json!("Bamboo Forest")).await;
    set(&server, a, "weight", json!(1.5)).await;
    set(&server, b, "weight", json!(12)).await;
    set(&server, a, "shot", json!(JAN + DAY)).await;
    set(&server, b, "home", json!("https://Example.com/x")).await;
    set(&server, a, "mood", json!("calm")).await;
    set(&server, b, "mood", json!("Angry")).await;
    set(&server, a, "done", json!(true)).await;
    set(&server, b, "done", json!(false)).await;

    assert_eq!(found(&server, "memo:forest").await, ["a"]);
    assert_eq!(found(&server, "MEMO:FOREST").await, ["a"]);
    assert_eq!(found(&server, "weight:1.5").await, ["a"]);
    assert_eq!(found(&server, "weight:>2").await, ["b"]);
    assert_eq!(found(&server, "weight:1..12").await, ["a", "b"]);
    assert_eq!(found(&server, "shot:2026-01-02").await, ["a"]);
    assert_eq!(
        found(&server, "shot:<2026-01-02").await,
        Vec::<String>::new()
    );
    assert_eq!(found(&server, "home:example.com").await, ["b"]);
    assert_eq!(found(&server, "mood:CALM").await, ["a"]);
    assert_eq!(found(&server, "mood:calm,angry").await, ["a", "b"]);
    assert_eq!(found(&server, "-mood:calm").await, ["b", "c"]);
    assert_eq!(found(&server, "done:yes").await, ["a"]);
    assert_eq!(found(&server, "done:No").await, ["b"]);
    assert_eq!(found(&server, "-done:yes").await, ["b", "c"]);
}

#[tokio::test]
async fn added_by_and_changed_by_name_a_user_ignoring_case() {
    let server = TestServer::start().await;
    let editor = server.pair("Edna", Role::Editor).await;
    add(&server, "mine").await;
    let hers = add(&server, "hers").await;
    server
        .sql(
            "UPDATE items SET added_by = ?2, changed_by = ?2 WHERE id = ?1",
            vec![key(hers), Sql::Integer(editor.user.id)],
        )
        .await;
    assert_eq!(found(&server, "added_by:owner").await, ["mine"]);
    assert_eq!(found(&server, "added_by:EDNA").await, ["hers"]);
    assert_eq!(found(&server, "changed_by:edna").await, ["hers"]);
    assert_eq!(
        found(&server, "added_by:owner,edna").await,
        ["hers", "mine"]
    );
}

// Mistakes.

#[tokio::test]
async fn each_syntax_error_is_a_mistake_with_its_span_and_whether_it_is_unfinished() {
    let server = TestServer::start().await;
    make_tag(&server, "cat", None).await;
    assert_eq!(
        mistakes(&server, "\"cat").await,
        [mistake(0, 4, "unterminated_string", true)]
    );
    assert_eq!(
        mistakes(&server, "cat or").await,
        [mistake(6, 6, "missing_operand", true)]
    );
    assert_eq!(
        mistakes(&server, ":cat").await,
        [mistake(0, 0, "missing_key", false)]
    );
    assert_eq!(
        mistakes(&server, "title:").await,
        [mistake(6, 6, "missing_value", true)]
    );
    assert_eq!(
        mistakes(&server, "(cat").await,
        [mistake(0, 1, "unclosed_group", true)]
    );
    assert_eq!(
        mistakes(&server, "cat)").await,
        [mistake(3, 4, "unexpected_close_paren", false)]
    );
    let deep = format!("{}cat", "-".repeat(33));
    assert_eq!(
        mistakes(&server, &deep).await,
        [mistake(32, 33, "too_deep", false)]
    );
}

#[tokio::test]
async fn each_mistake_against_the_library_spans_its_term_and_is_never_unfinished() {
    let server = TestServer::start().await;
    define(&server, "mood", "choice", &["Calm"]).await;
    define(&server, "done", "yes_no", &[]).await;
    make_collection(&server, json!({"name": "Smart", "smart": {"query": ""}})).await;
    for (q, reason) in [
        ("nope:1", "unknown_key"),
        ("ghost", "no_such_tag"),
        ("in:Nowhere", "no_such_collection"),
        ("in:Smart", "smart_collection"),
        ("added_by:nobody", "no_such_user"),
        ("mood:angry", "no_such_choice"),
        ("rating:abc", "not_a_value"),
        ("kind:hologram", "not_a_value"),
        ("kind:other", "not_a_value"),
        ("is:asleep", "not_a_value"),
        ("done:maybe", "not_a_value"),
        ("added:2026-13", "not_a_value"),
        ("size:1.5", "not_a_value"),
        ("rating:..", "not_a_value"),
        ("title:>a", "operator_not_allowed"),
        ("title:a..b", "operator_not_allowed"),
        ("rating:>1..3", "operator_not_allowed"),
        ("rating:>1,3", "operator_not_allowed"),
        ("kind:<video", "operator_not_allowed"),
        ("text:a,b", "list_not_allowed"),
        ("text:\"\"", "empty_not_allowed"),
        ("is:\"\"", "empty_not_allowed"),
        ("in:\"\"", "empty_not_allowed"),
        ("added:\"\"", "empty_not_allowed"),
        ("changed:\"\"", "empty_not_allowed"),
        ("pages:\"\"", "empty_not_allowed"),
        ("kind:\"\"", "empty_not_allowed"),
        ("added:>\"\"", "not_a_value"),
        ("changed:>\"\"", "not_a_value"),
        ("pages:>\"\"", "not_a_value"),
        ("kind:>\"\"", "not_a_value"),
        ("text:---", "not_a_value"),
        ("text:*", "not_a_value"),
    ] {
        let end = q.len() as u64;
        assert_eq!(
            mistakes(&server, q).await,
            [mistake(0, end, reason, false)],
            "{q}"
        );
    }
    assert_eq!(
        mistakes(&server, "-text:---").await,
        [mistake(1, 9, "not_a_value", false)]
    );
    // Inside a group, the span is the term's, not the group's.
    assert_eq!(
        mistakes(&server, "(ghost)").await,
        [mistake(1, 6, "no_such_tag", false)]
    );
    assert_eq!(
        mistakes(&server, "-(nope:1)").await,
        [mistake(2, 8, "unknown_key", false)]
    );
}

#[tokio::test]
async fn mistakes_come_in_order_of_position_syntax_errors_among_them() {
    let server = TestServer::start().await;
    assert_eq!(
        mistakes(&server, "ghost title: nope:1 (title:x").await,
        [
            mistake(0, 5, "no_such_tag", false),
            mistake(12, 12, "missing_value", false),
            mistake(13, 19, "unknown_key", false),
            mistake(20, 21, "unclosed_group", true),
        ]
    );
    // An empty quoted tag is dropped, never a mistake.
    assert_eq!(found(&server, "\"\"").await.len(), 0);
    add(&server, "x").await;
    assert_eq!(found(&server, "\"\" or \"\"").await, ["x"]);
}

// The scope.

#[tokio::test]
async fn a_scope_is_a_tag_or_collection_and_everything_beneath_it_or_the_inbox() {
    let server = TestServer::start().await;
    let animal = make_tag(&server, "animal", None).await;
    let cat = make_tag(&server, "cat", Some(animal)).await;
    let tom = add(&server, "tom").await;
    let generic = server.add_item(ItemSpec::titled("generic").triaged()).await;
    add(&server, "plant").await;
    tag(&server, tom, &["cat"]).await;
    tag(&server, generic, &["animal"]).await;
    let reference = make_collection(&server, json!({"name": "Reference"})).await;
    let anatomy = make_collection(&server, json!({"name": "Anatomy", "parent": reference})).await;
    file(&server, anatomy, &[tom]).await;
    let smart = make_collection(&server, json!({"name": "S", "smart": {"query": ""}})).await;

    assert_eq!(
        found_with(&server, "", &format!("&scope=tag:{animal}")).await,
        ["generic", "tom"]
    );
    assert_eq!(
        found_with(&server, "", &format!("&scope=tag:{cat}")).await,
        ["tom"]
    );
    assert_eq!(
        found_with(&server, "-cat", &format!("&scope=tag:{animal}")).await,
        ["generic"]
    );
    assert_eq!(
        found_with(&server, "", &format!("&scope=collection:{reference}")).await,
        ["tom"]
    );
    assert_eq!(
        found_with(&server, "", "&scope=inbox").await,
        ["plant", "tom"]
    );
    assert_eq!(found_with(&server, "", "&scope=all").await.len(), 3);

    assert_error(
        &server.get(&path("", "&scope=tag:999")).await,
        404,
        "not_found",
    );
    assert_error(
        &server.get(&path("", "&scope=collection:999")).await,
        404,
        "not_found",
    );
    assert_error(
        &server
            .get(&path("", &format!("&scope=collection:{smart}")))
            .await,
        400,
        "invalid_request",
    );
}

// The sensitive filter.

#[tokio::test]
async fn a_caller_who_does_not_see_sensitive_items_gets_no_trace_of_one() {
    let server = TestServer::start().await;
    server
        .add_item(ItemSpec::titled("plain").added_at(10))
        .await;
    server
        .add_item(ItemSpec::titled("hidden").added_at(20).sensitive())
        .await;
    let viewer = server.pair("viewer", Role::Viewer).await;
    let client = server.device(&viewer);

    let range = client.get(&path("", "")).await.json();
    assert_eq!(titles(&range), ["plain"]);
    assert_eq!(
        (range["total"].clone(), range["until"].clone()),
        (json!(1), json!(10))
    );
    let range = client.get(&path("is:sensitive", "")).await.json();
    assert_eq!(
        (range["total"].clone(), range["until"].clone()),
        (json!(0), Value::Null)
    );
    let range = client.get(&path("title:hidden", "&until=20")).await.json();
    assert_eq!(
        (titles(&range).len(), range["total"].clone()),
        (0, json!(0))
    );
}

// Values never reach the SQL.

#[tokio::test]
async fn values_holding_sql_and_pattern_characters_match_only_themselves() {
    let server = TestServer::start().await;
    let specials = [
        "it's",
        "say \"hi\"",
        "a;b",
        "x--y",
        "50%",
        "snake_case",
        "a*b",
    ];
    let decoys = ["its", "say hi", "ab", "xy", "50", "snakeXcase", "aab"];
    for (special, decoy) in specials.iter().zip(decoys) {
        let item = add(&server, special).await;
        tag(&server, item, &[special]).await;
        add(&server, decoy).await;
    }
    for special in specials {
        let quoted = format!("\"{}\"", special.replace('"', "\\\""));
        assert_eq!(
            found(&server, &format!("title:{quoted}")).await,
            [special],
            "{quoted}"
        );
        assert_eq!(found(&server, &quoted).await, [special], "tag {quoted}");
    }
    assert_eq!(found(&server, "title:%").await, ["50%"]);
    assert_eq!(found(&server, "title:_").await, ["snake_case"]);
    assert_eq!(found(&server, "title:*").await, ["a*b"]);
    assert_eq!(found(&server, "title:'").await, ["it's"]);
    assert_eq!(found(&server, "a;b").await, ["a;b"]);

    // Full-text words: punctuation separates words, so each finds only the item whose
    // words it holds, and nothing in it is read as the full-text engine's syntax.
    let server = TestServer::start().await;
    let words = ["o'neil", "x;y", "p--q", "r%s", "t_u", "v*w", "m\"n"];
    let joined = ["oneil", "xy", "pq", "rs", "tu", "vw", "mn"];
    for (word, decoy) in words.iter().zip(joined) {
        add(&server, word).await;
        add(&server, decoy).await;
    }
    for word in words {
        let quoted = format!("\"{}\"", word.replace('"', "\\\""));
        assert_eq!(
            found(&server, &format!("text:{quoted}")).await,
            [word],
            "{quoted}"
        );
    }
    assert!(found(&server, "text:\"AND OR NOT\"").await.is_empty());
    assert!(found(&server, "text:\"NEAR(\"").await.is_empty());
    // A word with no letter or digit is a mistake, not a search that finds nothing.
    assert_eq!(
        mistakes(&server, "text:*").await,
        [mistake(0, 6, "not_a_value", false)]
    );
}

// The full-text table follows every edit.

#[tokio::test]
async fn text_stays_right_through_edits() {
    let server = TestServer::start().await;
    let field = define(&server, "memo", "text", &[]).await;
    let item = add(&server, "alpha").await;
    let other = add(&server, "other").await;
    assert_eq!(found(&server, "text:alph").await, ["alpha"]);

    set(&server, item, "title", json!("beta")).await;
    assert!(found(&server, "text:alpha").await.is_empty());
    assert_eq!(found(&server, "text:beta").await, ["beta"]);

    set(&server, item, "description", json!("gamma ray")).await;
    set(&server, item, "artist", json!("Delta")).await;
    assert_eq!(found(&server, "text:\"gamma delta beta\"").await, ["beta"]);
    set(&server, item, "album", json!("Theta")).await;
    assert_eq!(found(&server, "text:theta").await, ["beta"]);
    set(&server, item, "album", json!("Iota")).await;
    assert!(found(&server, "text:theta").await.is_empty());
    assert_eq!(found(&server, "text:iota").await, ["beta"]);
    set(&server, item, "description", json!("")).await;
    assert!(found(&server, "text:gamma").await.is_empty());

    set(&server, item, "memo", json!("epsilon")).await;
    set(&server, other, "memo", json!("zeta")).await;
    assert_eq!(found(&server, "text:epsilon").await, ["beta"]);
    set(&server, item, "memo", json!("eta")).await;
    assert!(found(&server, "text:epsilon").await.is_empty());
    assert_eq!(found(&server, "text:eta").await, ["beta"]);

    let reply = server
        .request(Method::DELETE, &format!("/api/fields/{field}"))
        .await;
    assert_eq!(reply.status, 204, "{reply:?}");
    assert!(found(&server, "text:eta").await.is_empty());
    assert!(found(&server, "text:zeta").await.is_empty());
    assert_eq!(found(&server, "text:delta").await, ["beta"]);

    server
        .sql("DELETE FROM items WHERE id = ?1", vec![key(item)])
        .await;
    assert_eq!(
        server
            .sql_integer("SELECT count(*) FROM item_text WHERE item_text MATCH 'delta'")
            .await,
        0
    );
    assert_eq!(
        server.sql_integer("SELECT count(*) FROM item_text").await,
        1
    );
}

// The worst queries within the limit.

/// `term` repeated, joined by `joint`, as many times as 4096 bytes hold.
fn repeated(term: &str, joint: &str) -> String {
    let mut query = term.to_owned();
    while query.len() + joint.len() + term.len() <= 4096 {
        query.push_str(joint);
        query.push_str(term);
    }
    query
}

#[tokio::test]
async fn the_longest_queries_of_tags_and_collections_run() {
    let server = TestServer::start().await;
    let animal = make_tag(&server, "a", None).await;
    let mut parent = animal;
    for name in ["b", "c", "d"] {
        parent = make_tag(&server, name, Some(parent)).await;
    }
    let item = add(&server, "tagged").await;
    tag(&server, item, &["d"]).await;
    add(&server, "plain").await;
    let top = make_collection(&server, json!({"name": "R"})).await;
    let inner = make_collection(&server, json!({"name": "S", "parent": top})).await;
    file(&server, inner, &[item]).await;

    for query in [
        repeated("a", " "),
        repeated("a", " or "),
        repeated("-a", " "),
        repeated("in:R", " "),
        repeated("in:R/S", " or "),
        repeated("(a or -a)", " "),
        repeated("(a -in:R)", " or "),
    ] {
        assert!(query.len() <= 4096 && query.len() > 4000, "{}", query.len());
        let reply = server.get(&path(&query, "")).await;
        assert_eq!(reply.status, 200, "{}: {reply:?}", &query[..20]);
        let reply = server
            .send(
                Method::POST,
                "/api/collections",
                json!({"name": format!("q{}", query.len()), "smart": {"query": query}}),
            )
            .await;
        assert!(
            reply.status == 201 || reply.status == 409,
            "{}: {reply:?}",
            &query[..20]
        );
    }
    // Each smart collection's count runs its query.
    let reply = server.get("/api/collections?limit=500").await;
    assert_eq!(reply.status, 200, "{reply:?}");
    for listed in reply.json()["collections"].as_array().unwrap() {
        assert!(listed["item_count"].is_u64(), "{listed}");
    }
    assert_eq!(found(&server, &repeated("a", " ")).await, ["tagged"]);
    assert_eq!(found(&server, &repeated("-a", " ")).await, ["plain"]);
    assert_eq!(found(&server, &repeated("in:R", " ")).await, ["tagged"]);
    assert_eq!(
        found(&server, &repeated("(a or -a)", " ")).await,
        ["plain", "tagged"]
    );
    // Within a scope, which a recursive query of its own resolves.
    assert_eq!(
        found_with(
            &server,
            &repeated("a", " "),
            &format!("&scope=tag:{animal}")
        )
        .await,
        ["tagged"]
    );
    assert_eq!(
        found_with(
            &server,
            &repeated("in:R/S", " or "),
            &format!("&scope=collection:{top}")
        )
        .await,
        ["tagged"]
    );
}

#[tokio::test]
async fn a_text_word_holding_a_control_character_is_not_a_value() {
    let server = TestServer::start().await;
    add(&server, "ab").await;
    // A control character elsewhere is matched as written, never a failure.
    assert!(found(&server, "title:a\0b").await.is_empty());
    for q in ["text:a\0b", "text:\"x a\u{1}b\""] {
        assert_eq!(
            mistakes(&server, q).await,
            [mistake(0, q.len() as u64, "not_a_value", false)],
            "{q:?}"
        );
        let reply = server
            .send(
                Method::POST,
                "/api/collections",
                json!({"name": "T", "smart": {"query": q}}),
            )
            .await;
        assert_error(&reply, 400, "invalid_query");
        assert_eq!(reply.json()["mistakes"][0]["reason"], "not_a_value");
    }
}

#[tokio::test]
async fn a_text_values_surrounding_spaces_count_and_a_word_of_punctuation_is_not_a_value() {
    let server = TestServer::start().await;
    add(&server, "the cat").await;
    add(&server, "bobcat").await;
    add(&server, "c++ primer").await;
    assert_eq!(found(&server, "title:\" cat\"").await, ["the cat"]);
    assert_eq!(found(&server, "title:cat").await, ["bobcat", "the cat"]);
    // The prefix `c`, as FTS5 reads the word.
    assert_eq!(found(&server, "text:c++").await, ["c++ primer", "the cat"]);
    // A combining mark counts as part of a word, as FTS5's tokenizer counts it.
    let reply = server.get(&path("text:\"\u{301}\"", "")).await;
    assert_eq!(reply.status, 200, "{reply:?}");
}

#[tokio::test]
async fn a_search_at_its_extremes_answers_what_the_numbers_say() {
    let server = TestServer::start().await;
    add(&server, "a").await;
    add(&server, "b").await;
    let range = server
        .get(&path("", &format!("&offset={}", u32::MAX)))
        .await;
    assert_eq!(range.status, 200, "{range:?}");
    let range = range.json();
    assert_eq!(
        (titles(&range).len(), range["total"].clone()),
        (0, json!(2))
    );
    let range = server.get(&path("", &format!("&until={}", i64::MIN))).await;
    assert_eq!(range.status, 200, "{range:?}");
    assert_eq!(titles(&range.json()).len(), 0);
    let range = server.get(&path("", &format!("&until={}", i64::MAX))).await;
    assert_eq!(range.status, 200, "{range:?}");
    assert_eq!(titles(&range.json()).len(), 2);
}

#[tokio::test]
async fn a_control_character_in_a_text_value_finds_nothing_and_is_no_error() {
    let server = TestServer::start().await;
    let item = add(&server, "ab").await;
    define(&server, "memo", "text", &[]).await;
    set(&server, item, "memo", json!("ab")).await;
    for q in ["title:\"a\u{1}b\"", "memo:\"a\u{1}b\""] {
        let reply = server.get(&path(q, "")).await;
        assert_eq!(reply.status, 200, "{q}: {reply:?}");
        assert_eq!(titles(&reply.json()).len(), 0, "{q}");
    }
}

#[tokio::test]
async fn a_value_of_only_spaces_matches_every_title_holding_that_space() {
    let server = TestServer::start().await;
    add(&server, "the cat").await;
    add(&server, "bobcat").await;
    add(&server, "ideographic\u{3000}space").await;
    assert_eq!(found(&server, "title:\" \"").await, ["the cat"]);
    assert_eq!(
        found(&server, "title:\"\u{3000}\"").await,
        ["ideographic\u{3000}space"]
    );
}

#[tokio::test]
async fn a_search_says_what_is_sensitive_and_answers_its_ids_alone() {
    let server = TestServer::start().await;
    for (title, sensitive, at) in [("cats a", false, 10), ("cats b", true, 20)] {
        let mut spec = ItemSpec::titled(title).added_at(at);
        spec.sensitive = sensitive;
        server.add_item(spec).await;
    }
    let said = |range: Value| -> Vec<bool> {
        range["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|item| item["sensitive"].as_bool().unwrap())
            .collect()
    };
    let cats = path("title:cats", "&sort=added:asc");
    assert_eq!(said(server.ids_are_the_ranges(&cats).await), [false]);
    owner_sees_sensitive(&server).await;
    assert_eq!(said(server.ids_are_the_ranges(&cats).await), [false, true]);
    for rest in ["&sort=random:3&offset=1&limit=1", "&until=10"] {
        server.ids_are_the_ranges(&path("title:cats", rest)).await;
    }
    let nothing = server.ids_are_the_ranges(&path("title:dogs", "")).await;
    assert_eq!(nothing["until"], Value::Null);
}
