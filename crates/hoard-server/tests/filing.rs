//! Filing a selection: `file`, `unfile` and `refile` of `PATCH /api/items`, and what
//! `PATCH /api/collections/{id}/items` answers, with its moves that keep the order. What
//! they do and answer, for whom, what they refuse, and what the event streams are told.

mod support;

use std::collections::{BTreeMap, BTreeSet};

use hoard_api::{ItemId, POSITIONS, Role, SELECTION_IDS};
use hyper::Method;
use serde_json::{Value, json};
use support::{ItemSpec, Paired, Reply, TestServer};

/// A library with a caller who sees sensitive items and one who does not.
struct Library {
    server: TestServer,
    seeing: Paired,
    blind: Paired,
}

impl Library {
    async fn start() -> Library {
        let server = TestServer::start().await;
        let seeing = server.pair("Sees", Role::Editor).await;
        let path = format!("/api/users/{}", seeing.user.id);
        let granted = json!({"sensitive_granted": true});
        let reply = server.send(Method::PATCH, &path, granted).await;
        assert_eq!(reply.status, 200, "{reply:?}");
        let shows = json!({"shows_sensitive": true});
        let reply = server
            .device(&seeing)
            .send(Method::PATCH, "/api/me/device", Some(shows))
            .await;
        assert_eq!(reply.status, 200, "{reply:?}");
        let blind = server.pair("Blind", Role::Editor).await;
        Library {
            server,
            seeing,
            blind,
        }
    }

    /// Makes `count` plain items, the first added first.
    async fn items(&self, count: i64) -> Vec<ItemId> {
        let mut items = Vec::new();
        for n in 0..count {
            let spec = ItemSpec::titled(&format!("item {n}")).added_at(100 + n);
            items.push(self.server.add_item(spec).await);
        }
        items
    }

    /// Makes a tag or a collection by `path`; its ID.
    async fn made(&self, path: &str, body: Value) -> i64 {
        let reply = self.server.send(Method::POST, path, body).await;
        assert!(matches!(reply.status, 200 | 201), "{reply:?}");
        reply.json()["id"].as_i64().unwrap()
    }

    /// Makes a regular collection holding `items`.
    async fn collection(&self, name: &str, items: &[ItemId]) -> i64 {
        let id = self.made("/api/collections", json!({"name": name})).await;
        self.reordered(&self.seeing, id, json!({"add": items}))
            .await;
        id
    }

    /// Every item of the collection with its position, in its order, whoever sees it.
    async fn positions(&self, collection: i64) -> Vec<(ItemId, i64)> {
        self.server
            .state()
            .database
            .read(move |connection| {
                connection
                    .prepare(
                        "SELECT item_id, position FROM collection_items \
                         WHERE collection_id = ?1 ORDER BY position, item_id",
                    )?
                    .query_map([collection], |row| {
                        Ok((ItemId::from_bytes(row.get(0)?), row.get(1)?))
                    })?
                    .collect::<rusqlite::Result<_>>()
            })
            .await
            .unwrap()
    }

    async fn order(&self, collection: i64) -> Vec<ItemId> {
        let positions = self.positions(collection).await;
        positions.into_iter().map(|(item, _)| item).collect()
    }

    /// Puts the collection's items side by side, so that nothing fits between two.
    async fn squeeze(&self, collection: i64) {
        for (n, (item, _)) in self.positions(collection).await.into_iter().enumerate() {
            self.server
                .sql(
                    "UPDATE collection_items SET position = ?3 \
                     WHERE collection_id = ?1 AND item_id = ?2",
                    vec![
                        collection.into(),
                        item.as_bytes().to_vec().into(),
                        (n as i64).into(),
                    ],
                )
                .await;
        }
    }

    async fn change(&self, by: &Paired, body: Value) -> Reply {
        self.server
            .device(by)
            .send(Method::PATCH, "/api/items", Some(body))
            .await
    }

    /// Sends a change that is carried out: its answer, `changed` checked against `count`.
    async fn changed(&self, by: &Paired, body: Value) -> Value {
        let reply = self.change(by, body).await;
        assert_eq!(reply.status, 200, "{reply:?}");
        let answer = reply.json();
        assert_eq!(answer["count"], set(&answer["changed"]).len(), "{answer}");
        assert_eq!(
            answer["count"],
            answer["changed"].as_array().unwrap().len(),
            "{answer}"
        );
        answer
    }

    async fn reorder(&self, by: &Paired, collection: i64, body: Value) -> Reply {
        let path = format!("/api/collections/{collection}/items");
        self.server
            .device(by)
            .send(Method::PATCH, &path, Some(body))
            .await
    }

    /// Changes the collection's items; what that answers.
    async fn reordered(&self, by: &Paired, collection: i64, body: Value) -> Value {
        let reply = self.reorder(by, collection, body).await;
        assert_eq!(reply.status, 200, "{reply:?}");
        let answer = reply.json();
        assert_eq!(answer.as_object().unwrap().len(), 3, "{answer}");
        answer
    }

    /// Makes every item's changed date and changed by ones no change here gives.
    async fn unedited(&self) {
        self.server
            .sql("UPDATE items SET changed_at = 1, changed_by = NULL", vec![])
            .await;
    }

    /// The items whose changed date is not [`Library::unedited`]'s, with who changed them.
    async fn edited(&self) -> BTreeMap<String, Option<i64>> {
        self.server
            .state()
            .database
            .read(|connection| {
                connection
                    .prepare("SELECT id, changed_by FROM items WHERE changed_at <> 1")?
                    .query_map([], |row| {
                        let id = ItemId::from_bytes(row.get(0)?).to_string();
                        Ok((id, row.get(1)?))
                    })?
                    .collect::<rusqlite::Result<_>>()
            })
            .await
            .unwrap()
    }
}

fn set(ids: &Value) -> BTreeSet<String> {
    let ids: Vec<String> = serde_json::from_value(ids.clone()).unwrap();
    ids.into_iter().collect()
}

fn ids(items: &[ItemId]) -> BTreeSet<String> {
    items.iter().map(ItemId::to_string).collect()
}

fn list(ids: &Value) -> Vec<ItemId> {
    serde_json::from_value(ids.clone()).unwrap()
}

/// `[{"item": …, "position": …}, …]` of the rows, for the items of `of`.
fn with_positions(rows: &[(ItemId, i64)], of: &[ItemId]) -> BTreeMap<String, i64> {
    rows.iter()
        .filter(|(item, _)| of.contains(item))
        .map(|(item, position)| (item.to_string(), *position))
        .collect()
}

/// The answer's positions by item, each named once.
fn by_item(answered: &Value) -> BTreeMap<String, i64> {
    let answered = answered.as_array().unwrap();
    let map: BTreeMap<String, i64> = answered
        .iter()
        .map(|had| {
            assert_eq!(had.as_object().unwrap().len(), 2, "{had}");
            let item = had["item"].as_str().unwrap().to_owned();
            (item, had["position"].as_i64().unwrap())
        })
        .collect();
    assert_eq!(map.len(), answered.len());
    map
}

fn keys(answer: &Value) -> Vec<&str> {
    let mut keys: Vec<&str> = answer
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect();
    keys.sort_unstable();
    keys
}

#[tokio::test]
async fn a_selection_is_filed_at_the_end_or_before_an_item() {
    let library = Library::start().await;
    let items = library.items(8).await;
    let c = library.collection("C", &items[..3]).await;
    for squeezed in [false, true] {
        if squeezed {
            library.squeeze(c).await;
        }
        let start = library.positions(c).await;
        // One that is there already stays where it is.
        let of = json!({"items": [items[6], items[1], items[4], items[6], items[5]]});
        let new = [items[6], items[4], items[5]];
        for (before, expected) in [
            (None, [&items[..3], &new].concat()),
            (Some(items[1]), [&items[..1], &new, &items[1..3]].concat()),
            (Some(items[0]), [&new, &items[..3]].concat()),
        ] {
            let mut file = json!({"into": c});
            if let Some(before) = before {
                file["before"] = json!(before);
            }
            let answer = library
                .changed(&library.seeing, json!({"of": of, "file": file}))
                .await;
            let mut refile = json!({});
            if before.is_some() {
                assert_eq!(keys(&answer), ["added", "changed", "count", "moved"]);
                refile["put"] = json!([{"collection": c, "was": answer["moved"]}]);
            } else {
                assert_eq!(keys(&answer), ["added", "changed", "count"]);
            }
            assert_eq!(set(&answer["changed"]), ids(&new));
            assert_eq!(list(&answer["added"]), new);
            assert_eq!(library.order(c).await, expected, "before {before:?}");

            refile["take"] = json!({"collection": c, "items": answer["added"]});
            let undone = library
                .changed(&library.seeing, json!({"refile": refile}))
                .await;
            assert_eq!(keys(&undone), ["changed", "count"]);
            assert_eq!(library.positions(c).await, start, "before {before:?}");
        }
    }
    // Nothing to add.
    let of = json!({"items": [items[0], items[1]]});
    let answer = library
        .changed(&library.seeing, json!({"of": of, "file": {"into": c}}))
        .await;
    assert_eq!(answer, json!({"count": 0, "changed": [], "added": []}));
}

/// Everything in a grid lands in the order the grid's range answers, and so do its items
/// named one by one with the grid as `order`, those it does not hold after them by ID.
#[tokio::test]
async fn items_land_in_the_order_of_their_grid() {
    let library = Library::start().await;
    let server = &library.server;
    let tag = library.made("/api/tags", json!({"name": "cat"})).await;
    // Titles, dates and the order in the collection all differ.
    let mut items = Vec::new();
    for n in 0..9_i64 {
        let mut spec = ItemSpec::titled(&format!("item {}", n * 5 % 9)).added_at(100 + n);
        spec.sensitive = n == 4;
        items.push(server.add_item(spec).await);
    }
    let trashed = [
        server
            .add_item(ItemSpec::titled("a").added_at(5).trashed_at(300))
            .await,
        server
            .add_item(ItemSpec::titled("b").added_at(6).trashed_at(200))
            .await,
    ];
    let all: Vec<ItemId> = items.iter().chain(&trashed).copied().collect();
    let answer = library
        .changed(
            &library.seeing,
            json!({"of": {"items": all}, "add_tag": tag}),
        )
        .await;
    assert_eq!(answer["count"], 11);
    let shuffled: Vec<ItemId> = (0..9).map(|n| items[n * 7 % 9]).collect();
    let regular = library.collection("Regular", &shuffled).await;
    let smart = json!({"name": "Smart", "smart": {"query": "cat", "sort": "title:desc"}});
    let smart = library.made("/api/collections", smart).await;
    let plain_smart = json!({"name": "Plain", "smart": {"query": "cat"}});
    let plain_smart = library.made("/api/collections", plain_smart).await;
    // In no grid but All, and by its ID before the others or after.
    let outside = server
        .add_item(ItemSpec::titled("outside").added_at(1).processing())
        .await;

    let mut orders = BTreeSet::new();
    let mut made = 0;
    for (path, within, sorts) in [
        (
            "/api/places/all/items?".to_owned(),
            json!({"place": "all"}),
            &["", "added:asc", "title:asc", "random:7"][..],
        ),
        (
            "/api/places/trash/items?".into(),
            json!({"place": "trash"}),
            &["", "title:desc"],
        ),
        (
            format!("/api/tags/{tag}/items?"),
            json!({"tag": tag}),
            &[""],
        ),
        (
            format!("/api/collections/{regular}/items?"),
            json!({"collection": regular}),
            &["", "title:asc"],
        ),
        (
            format!("/api/collections/{smart}/items?"),
            json!({"collection": smart, "query": "cat"}),
            &["", "added:asc"],
        ),
        (
            format!("/api/collections/{plain_smart}/items?"),
            json!({"collection": plain_smart, "query": "cat"}),
            &[""],
        ),
        (
            "/api/search?q=title:item".into(),
            json!({"search": {"q": "title:item"}}),
            &["", "title:asc"],
        ),
    ] {
        for sort in sorts {
            for by in [&library.seeing, &library.blind] {
                let what = format!("{within} by {sort:?} for {}", by.user.name);
                let mut path = format!("{path}&only=ids");
                let mut grid = json!({"in": within});
                if !sort.is_empty() {
                    path.push_str(&format!("&sort={sort}"));
                    grid["sort"] = json!(sort);
                }
                let range = server.device(by).get(&path).await;
                assert_eq!(range.status, 200, "{what}: {range:?}");
                let range = range.json();
                let held = list(&range["ids"]);
                assert!(held.len() > 1, "{what}");
                orders.insert(held.clone());

                made += 1;
                let into = library.collection(&format!("all {made}"), &[]).await;
                let mut everything = grid.clone();
                everything["until"] = range["until"].clone();
                // One left out, and one there already.
                everything["except"] = json!([held[1]]);
                let body = json!({"of": {"all": everything}, "file": {"into": into}});
                let answer = library.changed(by, body).await;
                let mut expected = held.clone();
                expected.remove(1);
                assert_eq!(list(&answer["added"]), expected, "{what}");
                assert_eq!(library.order(into).await, expected, "{what}");

                let into = library.collection(&format!("items {made}"), &[]).await;
                let mut named: Vec<ItemId> = held.clone();
                named.sort_unstable();
                named.insert(0, outside);
                let other = items.iter().chain(&trashed).find(|id| !held.contains(id));
                let mut rest = vec![outside];
                // One the caller sees and the grid does not hold.
                if let Some(other) = other.filter(|id| **id != items[4]) {
                    named.insert(2, *other);
                    rest.push(*other);
                }
                rest.sort_unstable();
                let file = json!({"into": into, "order": grid});
                let body = json!({"of": {"items": named}, "file": file});
                let answer = library.changed(by, body).await;
                let expected = [held.clone(), rest].concat();
                assert_eq!(list(&answer["added"]), expected, "{what}");
                assert_eq!(library.order(into).await, expected, "{what}");
            }
        }
    }
    assert!(orders.len() > 8, "the grids' orders differ");
}

#[tokio::test]
async fn a_filing_out_of_another_collection_takes_every_item_out_of_it() {
    let library = Library::start().await;
    let items = library.items(7).await;
    let from = library.collection("From", &items[..5]).await;
    // One of the selection is in it already.
    let into = library.collection("Into", &[items[3], items[6]]).await;
    let of_from = json!({"in": {"collection": from}, "until": i64::MAX});
    let of_into = json!({"in": {"collection": into}, "until": i64::MAX});
    for (of, order, before, added, taken) in [
        // In the order of `out_of`, by its own grid.
        (
            json!({"all": of_from}),
            None,
            None,
            vec![items[0], items[1], items[2], items[4]],
            items[..5].to_vec(),
        ),
        (
            json!({"items": [items[4], items[3], items[5], items[1]]}),
            Some(json!({"in": {"collection": from}})),
            Some(items[6]),
            vec![items[1], items[4], items[5]],
            vec![items[1], items[3], items[4]],
        ),
        // By the grid of `into`, which holds only the one that stays.
        (
            json!({"items": [items[2], items[3], items[0]]}),
            Some(json!({"in": {"collection": into}})),
            None,
            {
                let mut by_id = vec![items[0], items[2]];
                by_id.sort_unstable();
                by_id
            },
            vec![items[0], items[2], items[3]],
        ),
        // Everything in `into` is there: it is only taken out.
        (json!({"all": of_into}), None, None, vec![], vec![items[3]]),
    ] {
        let (was_from, was_into) = (library.positions(from).await, library.positions(into).await);
        library.unedited().await;
        let mut file = json!({"into": into, "out_of": from});
        if let Some(order) = order {
            file["order"] = order;
        }
        if let Some(before) = before {
            file["before"] = json!(before);
        }
        let body = json!({"of": of, "file": file});
        let answer = library.changed(&library.blind, body).await;
        if before.is_some() {
            // There was room.
            assert_eq!(answer["moved"], json!([]));
            let named = ["added", "changed", "count", "moved", "taken"];
            assert_eq!(keys(&answer), named);
        } else {
            assert_eq!(keys(&answer), ["added", "changed", "count", "taken"]);
        }
        assert_eq!(list(&answer["added"]), added, "{of}");
        assert_eq!(
            by_item(&answer["taken"]),
            with_positions(&was_from, &taken),
            "{of}"
        );
        let either = [added.clone(), taken.clone()].concat();
        assert_eq!(set(&answer["changed"]), ids(&either), "{of}");
        let by = library.blind.user.id;
        assert_eq!(
            library.edited().await,
            ids(&either).into_iter().map(|id| (id, Some(by))).collect()
        );
        let left: Vec<_> = was_from
            .iter()
            .filter(|(item, _)| !taken.contains(item))
            .copied()
            .collect();
        assert_eq!(library.positions(from).await, left, "{of}");
        let mut order: Vec<ItemId> = was_into.iter().map(|(item, _)| *item).collect();
        let place = before.map_or(order.len(), |before| {
            order.iter().position(|item| *item == before).unwrap()
        });
        order.splice(place..place, added);
        assert_eq!(library.order(into).await, order, "{of}");

        let refile = json!({
            "take": {"collection": into, "items": answer["added"]},
            "put": [{"collection": from, "was": answer["taken"]}],
        });
        let undone = library
            .changed(&library.blind, json!({"refile": refile}))
            .await;
        assert_eq!(set(&undone["changed"]), ids(&either), "{of}");
        assert_eq!(library.positions(from).await, was_from, "{of}");
        assert_eq!(library.positions(into).await, was_into, "{of}");
    }
}

#[tokio::test]
async fn an_unfiling_answers_the_positions_and_is_undone() {
    let library = Library::start().await;
    let items = library.items(5).await;
    let c = library.collection("C", &items[..4]).await;
    let before = library.positions(c).await;
    for of in [
        json!({"items": [items[4], items[2], items[0], items[2]]}),
        json!({"all": {"in": {"collection": c}, "until": i64::MAX, "except": [items[1], items[3]]}}),
    ] {
        library.unedited().await;
        let body = json!({"of": of, "unfile": {"out_of": c}});
        let answer = library.changed(&library.seeing, body).await;
        assert_eq!(keys(&answer), ["changed", "count", "taken"]);
        let taken = [items[0], items[2]];
        assert_eq!(set(&answer["changed"]), ids(&taken));
        assert_eq!(by_item(&answer["taken"]), with_positions(&before, &taken));
        assert_eq!(library.order(c).await, [items[1], items[3]]);
        let edited: BTreeSet<String> = library.edited().await.into_keys().collect();
        assert_eq!(edited, ids(&taken));

        let put = json!({"collection": c, "was": answer["taken"]});
        let undone = library
            .changed(&library.seeing, json!({"refile": {"put": [put]}}))
            .await;
        assert_eq!(set(&undone["changed"]), ids(&taken));
        assert_eq!(library.positions(c).await, before);
    }
}

#[tokio::test]
async fn a_refiling_puts_and_takes_and_passes_over_what_is_as_asked() {
    let library = Library::start().await;
    let items = library.items(5).await;
    let c = library.collection("C", &items[..3]).await;
    let at = |item: ItemId, position: i64| json!({"item": item, "position": position});
    library.unedited().await;

    // One moved, one filed, one where it is already.
    let was = json!([at(items[0], 5_000), at(items[3], -7), at(items[1], 2048)]);
    let put = json!({"collection": c, "was": was});
    let answer = library
        .changed(&library.seeing, json!({"refile": {"put": [put]}}))
        .await;
    assert_eq!(keys(&answer), ["changed", "count"]);
    assert_eq!(set(&answer["changed"]), ids(&[items[0], items[3]]));
    let expected = [
        (items[3], -7),
        (items[1], 2048),
        (items[2], 3072),
        (items[0], 5_000),
    ];
    assert_eq!(library.positions(c).await, expected);
    // The one moved is not edited.
    let by = Some(library.seeing.user.id);
    assert_eq!(
        library.edited().await,
        BTreeMap::from([(items[3].to_string(), by)])
    );
    let again = library
        .changed(&library.seeing, json!({"refile": {"put": [put]}}))
        .await;
    assert_eq!(again, json!({"count": 0, "changed": []}));

    // Taken out first, then put back where it is asked for; one not there is passed over.
    let refile = json!({
        "take": {"collection": c, "items": [items[1], items[4], items[1], items[2]]},
        "put": [{"collection": c, "was": [at(items[1], POSITIONS)]}],
    });
    let answer = library
        .changed(&library.seeing, json!({"refile": refile}))
        .await;
    assert_eq!(set(&answer["changed"]), ids(&[items[1], items[2]]));
    let expected = [(items[3], -7), (items[0], 5_000), (items[1], POSITIONS)];
    assert_eq!(library.positions(c).await, expected);
}

#[tokio::test]
async fn a_reorder_that_renumbered_is_undone_exactly() {
    let library = Library::start().await;
    let items = library.items(6).await;
    let c = library.collection("C", &items).await;
    library.squeeze(c).await;
    let before = library.positions(c).await;
    library.unedited().await;
    let body = json!({"move": {"items": [items[5], items[0]], "before": items[3]}});
    let answer = library.reordered(&library.seeing, c, body).await;
    let order = [items[1], items[2], items[5], items[0], items[3], items[4]];
    assert_eq!(library.order(c).await, order);
    // The first two were renumbered to make room.
    let moved = [items[5], items[0], items[1], items[2]];
    assert_eq!(by_item(&answer["moved"]), with_positions(&before, &moved));
    let put = json!({"collection": c, "was": answer["moved"]});
    let undone = library
        .changed(&library.seeing, json!({"refile": {"put": [put]}}))
        .await;
    assert_eq!(set(&undone["changed"]), ids(&moved));
    assert_eq!(library.positions(c).await, before);
    assert!(library.edited().await.is_empty());
}

/// A reorder, then a filing where there is no room, undone last first.
#[tokio::test]
async fn changes_undone_in_turn_restore_every_position() {
    let library = Library::start().await;
    let items = library.items(5).await;
    let [a, x, b, z, y] = items[..] else {
        unreachable!()
    };
    let c = library.collection("C", &[a, x, b, z]).await;
    library.squeeze(c).await;
    // One of its items is in the first collection too.
    let from = library.collection("From", &[b, y]).await;
    let (was_c, was_from) = (library.positions(c).await, library.positions(from).await);
    let seeing = &library.seeing;
    for (out_of, changed) in [(None, &[y][..]), (Some(from), &[b, y])] {
        let body = json!({"move": {"items": [x], "before": null}});
        let reordered = library.reordered(seeing, c, body).await;
        let between = library.positions(c).await;
        library.unedited().await;

        let mut file = json!({"into": c, "before": z});
        if let Some(out_of) = out_of {
            file["out_of"] = json!(out_of);
        }
        let mut stream = library.server.device(seeing).events(None).await;
        let body = json!({"of": {"items": [y, b]}, "file": file});
        let filed = library.changed(seeing, body).await;
        assert_eq!(library.order(c).await, [a, b, y, z, x]);
        // Those renumbered are answered, and are neither edited nor told of.
        assert_eq!(by_item(&filed["moved"]), with_positions(&was_c, &[a, b]));
        assert_eq!(set(&filed["changed"]), ids(changed));
        let edited: BTreeSet<String> = library.edited().await.into_keys().collect();
        assert_eq!(edited, ids(changed));
        assert_eq!(set(&stream.data().await["items"]), ids(changed));

        let mut put = vec![json!({"collection": c, "was": filed["moved"]})];
        if let Some(out_of) = out_of {
            put.push(json!({"collection": out_of, "was": filed["taken"]}));
        }
        let take = json!({"collection": c, "items": filed["added"]});
        let undone = library
            .changed(seeing, json!({"refile": {"put": put, "take": take}}))
            .await;
        assert_eq!(set(&undone["changed"]), ids(&[a, b, y]));
        assert_eq!(library.positions(c).await, between);
        // The one filed again is edited, also when it was moved in the other.
        let edited: BTreeSet<String> = library.edited().await.into_keys().collect();
        assert_eq!(edited, ids(changed));

        let put = json!({"collection": c, "was": reordered["moved"]});
        library
            .changed(seeing, json!({"refile": {"put": [put]}}))
            .await;
        assert_eq!(library.positions(c).await, was_c);
        assert_eq!(library.positions(from).await, was_from);
    }
}

#[tokio::test]
async fn a_filing_names_no_hidden_item_that_it_renumbered() {
    let library = Library::start().await;
    let items = library.items(3).await;
    let hidden = library
        .server
        .add_item(ItemSpec::default().sensitive())
        .await;
    let c = library.collection("C", &[items[0], hidden, items[1]]).await;
    library.squeeze(c).await;
    let before = library.positions(c).await;
    for (by, named) in [
        (&library.blind, &[items[0]][..]),
        (&library.seeing, &[items[0], hidden]),
    ] {
        library.squeeze(c).await;
        let of = json!({"items": [items[2]]});
        let body = json!({"of": of, "file": {"into": c, "before": items[1]}});
        let filed = library.changed(by, body).await;
        assert_ne!(library.positions(c).await[1], before[1]);
        assert_eq!(by_item(&filed["moved"]), with_positions(&before, named));
        let take = json!({"collection": c, "items": filed["added"]});
        library.changed(by, json!({"refile": {"take": take}})).await;
    }
}

#[tokio::test]
async fn a_change_of_one_collections_items_answers_what_it_did() {
    let library = Library::start().await;
    let mut items = library.items(7).await;
    items.push(
        library
            .server
            .add_item(ItemSpec::default().sensitive())
            .await,
    );
    let hidden = items[7];
    let c = library
        .collection("C", &[items[0], hidden, items[1], items[2], items[3]])
        .await;
    library.squeeze(c).await;
    let before = library.positions(c).await;
    let body = json!({
        "add": [items[4], items[1], items[5]],
        "remove": [items[2], items[6]],
        "move": {"items": [items[5], items[3]], "before": items[1]},
    });
    let answer = library.reordered(&library.blind, c, body).await;
    let order = [items[0], hidden, items[5], items[3], items[1], items[4]];
    assert_eq!(library.order(c).await, order);
    assert_eq!(list(&answer["added"]), [items[4], items[5]]);
    assert_eq!(
        by_item(&answer["removed"]),
        with_positions(&before, &[items[2]])
    );
    // Neither the one this request added nor the hidden one, which was renumbered too.
    assert_eq!(
        by_item(&answer["moved"]),
        with_positions(&before, &[items[3], items[0]])
    );
    let after = library.positions(c).await;
    assert!(after[1] != before[1] && after[1].0 == hidden);

    // Undone, by one who does not see it, the others stand as they did.
    let mut was = answer["removed"].as_array().unwrap().clone();
    was.extend(answer["moved"].as_array().unwrap().iter().cloned());
    let refile = json!({
        "take": {"collection": c, "items": answer["added"]},
        "put": [{"collection": c, "was": was}],
    });
    library
        .changed(&library.blind, json!({"refile": refile}))
        .await;
    let seen = |rows: &[(ItemId, i64)]| -> Vec<(ItemId, i64)> {
        rows.iter()
            .filter(|(item, _)| *item != hidden)
            .copied()
            .collect()
    };
    assert_eq!(seen(&library.positions(c).await), seen(&before));

    // Nothing changed.
    let answer = library.reordered(&library.blind, c, json!({})).await;
    assert_eq!(answer, json!({"added": [], "removed": [], "moved": []}));
}

#[tokio::test]
async fn a_move_that_keeps_the_order_gathers_the_items() {
    let library = Library::start().await;
    let items = library.items(9).await;
    let hidden = library
        .server
        .add_item(ItemSpec::default().sensitive())
        .await;
    let held = [&items[..6], &[hidden]].concat();
    let c = library.collection("C", &held).await;
    let before = library.positions(c).await;
    let gone = ItemId::from_bytes([9; 16]);
    // The items named by their place at the start, and so is `before`; the order after.
    let cases: &[(&[usize], Option<usize>, &[usize])] = &[
        (&[4, 1], Some(0), &[1, 4, 0, 2, 3, 5, 6]),
        (&[4, 1], None, &[0, 2, 3, 5, 6, 1, 4]),
        (&[3, 0, 2], Some(5), &[1, 4, 0, 2, 3, 5, 6]),
        // Before one of themselves: the first after it that is not.
        (&[1, 2, 4], Some(1), &[0, 1, 2, 4, 3, 5, 6]),
        (&[4, 1], Some(4), &[0, 2, 3, 1, 4, 5, 6]),
        (&[0, 5, 6], Some(5), &[1, 2, 3, 4, 0, 5, 6]),
        // As they are.
        (&[2, 1], Some(3), &[0, 1, 2, 3, 4, 5, 6]),
    ];
    for (named, to, expected) in cases {
        let what = format!("{named:?} before {to:?}");
        let mut named: Vec<ItemId> = named.iter().map(|n| held[*n]).collect();
        // Passed over: one not in the collection, and one that is no item.
        named.insert(1, items[8]);
        named.push(gone);
        named.push(named[0]);
        let body = json!({"move": {"items": named, "keep": true, "before": to.map(|n| held[n])}});
        let answer = library.reordered(&library.seeing, c, body).await;
        let expected: Vec<ItemId> = expected.iter().map(|n| held[*n]).collect();
        assert_eq!(library.order(c).await, expected, "{what}");
        assert_eq!(
            answer["moved"].as_array().unwrap().is_empty(),
            expected == held,
            "{what}"
        );
        let put = json!({"collection": c, "was": answer["moved"]});
        library
            .changed(&library.seeing, json!({"refile": {"put": [put]}}))
            .await;
        assert_eq!(library.positions(c).await, before, "{what}");
    }
    // One the caller does not see is passed over, and moves nothing alone.
    let body = json!({"move": {"items": [hidden], "keep": true, "before": items[0]}});
    let answer = library.reordered(&library.blind, c, body).await;
    assert_eq!(answer["moved"], json!([]));
    assert_eq!(library.positions(c).await, before);
}

#[tokio::test]
async fn a_move_that_keeps_the_order_makes_room_where_there_is_none() {
    let library = Library::start().await;
    let items = library.items(6).await;
    let c = library.collection("C", &items).await;
    library.squeeze(c).await;
    let before = library.positions(c).await;
    for (named, to, expected) in [
        ([4, 1], json!({"before": items[3]}), [0, 2, 1, 4, 3, 5]),
        ([5, 3], json!({"to": "earlier"}), [0, 1, 3, 5, 2, 4]),
        ([2, 0], json!({"to": "later"}), [1, 3, 0, 2, 4, 5]),
    ] {
        let mut step = to.clone();
        step["items"] = json!(named.map(|n: usize| items[n]));
        step["keep"] = json!(true);
        let answer = library
            .reordered(&library.seeing, c, json!({"move": step}))
            .await;
        let after = library.positions(c).await;
        let order: Vec<ItemId> = after.iter().map(|(item, _)| *item).collect();
        assert_eq!(order, expected.map(|n: usize| items[n]), "{to}");
        let differing: Vec<ItemId> = before
            .iter()
            .filter(|row| !after.contains(row))
            .map(|(item, _)| *item)
            .collect();
        assert!(differing.len() > 2, "{to}: it renumbered");
        assert_eq!(
            by_item(&answer["moved"]),
            with_positions(&before, &differing),
            "{to}"
        );
        let put = json!({"collection": c, "was": answer["moved"]});
        library
            .changed(&library.seeing, json!({"refile": {"put": [put]}}))
            .await;
        assert_eq!(library.positions(c).await, before, "{to}");
    }
}

/// Steps in a collection of shown items and, between and around them, ones a caller's grid
/// does not show.
#[tokio::test]
async fn a_step_goes_past_what_the_grid_does_not_show() {
    let library = Library::start().await;
    let items = library.items(4).await;
    let add = |spec: ItemSpec| library.server.add_item(spec);
    let trashed = add(ItemSpec::default().trashed_at(5)).await;
    let processing = add(ItemSpec::default().processing()).await;
    let sensitive = add(ItemSpec::default().sensitive()).await;
    let named: BTreeMap<char, ItemId> = [
        ('a', items[0]),
        ('b', items[1]),
        ('c', items[2]),
        ('d', items[3]),
        ('T', trashed),
        ('P', processing),
        ('S', sensitive),
    ]
    .into();
    let at = |text: &str| -> Vec<ItemId> { text.chars().map(|name| named[&name]).collect() };
    let c = library.collection("C", &[]).await;
    let (seeing, blind) = (&library.seeing, &library.blind);
    let mut sees = library.server.device(seeing).events(None).await;
    for (order, by, step, moved, expected) in [
        ("abcd", blind, "earlier", "c", "acbd"),
        ("abcd", blind, "later", "b", "acbd"),
        ("abcd", blind, "start", "c", "cabd"),
        ("abcd", blind, "end", "b", "acdb"),
        // Gathered beside the neighbour of the first, or of the last.
        ("abcd", blind, "earlier", "db", "bdac"),
        ("abcd", blind, "later", "ca", "bdac"),
        ("abcd", blind, "start", "db", "bdac"),
        ("abcd", blind, "end", "ca", "bdac"),
        // Past what is not shown, which only one of them sees the last of.
        ("aTPSbcd", blind, "earlier", "b", "baTPScd"),
        ("aTPSbcd", seeing, "earlier", "b", "aTPbScd"),
        ("abTPScd", blind, "later", "b", "aTPScbd"),
        ("abTPScd", seeing, "later", "b", "aTPSbcd"),
        ("TaSb", blind, "start", "b", "bTaS"),
        ("aSbT", blind, "end", "a", "SbTa"),
        // Nowhere to go, as far as the caller can tell.
        ("abcd", blind, "earlier", "a", "abcd"),
        ("abcd", blind, "earlier", "ca", "abcd"),
        ("abcd", blind, "later", "d", "abcd"),
        ("abcd", blind, "start", "ba", "abcd"),
        ("abcd", blind, "end", "cd", "abcd"),
        ("TPSab", blind, "earlier", "a", "TPSab"),
        ("TPSab", blind, "start", "a", "TPSab"),
        ("abTPS", blind, "later", "b", "abTPS"),
        ("abTPS", blind, "end", "b", "abTPS"),
        ("aSb", blind, "start", "ab", "aSb"),
        ("abcd", blind, "end", "abcd", "abcd"),
        ("abcd", blind, "start", "S", "abcd"),
    ] {
        let what = format!("{order}, {moved} {step} for {}", by.user.name);
        library
            .server
            .sql("DELETE FROM collection_items", vec![])
            .await;
        for (n, item) in at(order).into_iter().enumerate() {
            library
                .server
                .sql(
                    "INSERT INTO collection_items (collection_id, item_id, position, added_at) \
                     VALUES (?1, ?2, ?3, 0)",
                    vec![
                        c.into(),
                        item.as_bytes().to_vec().into(),
                        (n as i64 * 10).into(),
                    ],
                )
                .await;
        }
        let before = library.positions(c).await;
        let body = json!({"move": {"items": at(moved), "keep": true, "to": step}});
        let answer = library.reordered(by, c, body).await;
        assert_eq!(library.order(c).await, at(expected), "{what}");
        if order == expected {
            assert_eq!(answer["moved"], json!([]), "{what}");
            assert_eq!(library.positions(c).await, before, "{what}");
        } else {
            let notice = sees.data().await;
            assert_eq!(set(&notice["items"]), ids(&at(moved)), "{what}");
        }
        sees.quiet(&library.server).await;
    }
}

#[tokio::test]
async fn a_filing_that_is_refused_changes_nothing() {
    let library = Library::start().await;
    let items = library.items(5).await;
    let hidden = library
        .server
        .add_item(ItemSpec::default().sensitive())
        .await;
    let c = library.collection("C", &[items[0], hidden, items[1]]).await;
    let other = library.collection("Other", &[items[2]]).await;
    let smart = json!({"name": "Smart", "smart": {"query": "title:item"}});
    let smart = library.made("/api/collections", smart).await;
    let viewer = library.server.pair("Viewer", Role::Viewer).await;
    library.unedited().await;
    let before = (library.positions(c).await, library.positions(other).await);

    let of = json!({"items": [items[0], items[2], items[3]]});
    let all = json!({"all": {"in": {"place": "all"}, "until": i64::MAX}});
    let file = |file: Value| json!({"of": of, "file": file});
    let order = |order: Value| json!({"of": of, "file": {"into": c, "order": order}});
    let at = |item: ItemId, position: i64| json!({"item": item, "position": position});
    let put =
        |collection: i64, was: Value| json!({"put": [{"collection": collection, "was": was}]});
    let one = json!([at(items[3], 1)]);
    let many: Vec<ItemId> = (0..SELECTION_IDS as u64)
        .map(|n| ItemId::new_v7(n, [7; 10]))
        .collect();
    let many_at: Vec<Value> = many.iter().map(|item| at(*item, 1)).collect();
    let invalid = "invalid_request";
    let mut messages = Vec::new();
    for (body, code) in [
        (file(json!({"into": 999})), "not_found"),
        (file(json!({"into": c, "out_of": 999})), "not_found"),
        (file(json!({"into": 999, "out_of": c})), "not_found"),
        (json!({"of": of, "unfile": {"out_of": 999}}), "not_found"),
        (json!({"refile": put(999, one.clone())}), "not_found"),
        (
            json!({"refile": {"take": {"collection": 999, "items": [items[0]]}}}),
            "not_found",
        ),
        (
            json!({"refile": {
                "take": {"collection": c, "items": [items[0]]},
                "put": [{"collection": 999, "was": one}],
            }}),
            "not_found",
        ),
        (file(json!({"into": smart})), invalid),
        (file(json!({"into": c, "out_of": smart})), invalid),
        (json!({"of": of, "unfile": {"out_of": smart}}), invalid),
        (json!({"refile": put(smart, one.clone())}), invalid),
        (
            json!({"refile": {"take": {"collection": smart, "items": []}}}),
            invalid,
        ),
        (file(json!({"into": c, "out_of": c})), invalid),
        // The three whose messages are compared below.
        (file(json!({"into": c, "before": items[3]})), invalid),
        (file(json!({"into": c, "before": hidden})), invalid),
        (
            file(json!({"into": c, "before": ItemId::from_bytes([9; 16])})),
            invalid,
        ),
        (
            json!({"of": all, "file": {"into": c, "order": {"in": {"place": "all"}}}}),
            invalid,
        ),
        // A sort that is no sort's text; and `into` is checked as ever beside an `order`
        // of a grid that is gone.
        (
            order(json!({"in": {"place": "all"}, "sort": "nonsense"})),
            invalid,
        ),
        (
            file(json!({"into": 999, "order": {"in": {"tag": 999}}})),
            "not_found",
        ),
        (json!({"refile": {}}), invalid),
        (json!({"refile": {"put": []}}), invalid),
        (
            json!({"refile": {"put": [
                {"collection": c, "was": one},
                {"collection": other, "was": []},
                {"collection": c, "was": []},
            ]}}),
            invalid,
        ),
        (
            json!({"refile": {"put": [
                {"collection": c, "was": one},
                {"collection": 999, "was": one},
            ]}}),
            "not_found",
        ),
        (json!({"of": of, "refile": put(c, one.clone())}), invalid),
        (
            json!({"refile": put(c, json!([at(items[3], 1), at(items[3], 2)]))}),
            invalid,
        ),
        (
            json!({"refile": put(c, json!([at(items[3], POSITIONS + 1)]))}),
            invalid,
        ),
        (
            json!({"refile": put(c, json!([at(items[3], -POSITIONS - 1)]))}),
            invalid,
        ),
        (
            json!({"refile": {
                "put": [{"collection": c, "was": many_at}],
                "take": {"collection": other, "items": [items[2]]},
            }}),
            invalid,
        ),
        (json!({"file": {"into": c}}), invalid),
        (json!({"unfile": {"out_of": c}}), invalid),
        (
            json!({"of": of, "file": {"into": other}, "unfile": {"out_of": c}}),
            invalid,
        ),
        (
            json!({"refile": put(c, json!([])), "restore": {"key": "rating", "was": []}}),
            invalid,
        ),
    ] {
        let shown: String = body.to_string().chars().take(200).collect();
        let reply = library.change(&library.blind, body).await;
        let error = reply.json();
        assert_eq!(error["code"], code, "{shown}: {error}");
        let status = match code {
            "not_found" => 404,
            "result_changed" => 409,
            _ => 400,
        };
        assert_eq!(reply.status, status, "{shown}");
        if shown.contains("before") {
            messages.push(error);
        }
    }
    assert_eq!(messages.len(), 3);
    assert!(messages.iter().all(|message| *message == messages[0]));
    let after = (library.positions(c).await, library.positions(other).await);
    assert_eq!(after, before);

    for body in [
        file(json!({"into": c})),
        json!({"of": of, "unfile": {"out_of": c}}),
        json!({"refile": put(c, one)}),
    ] {
        let reply = library.change(&viewer, body).await;
        assert_eq!(reply.status, 403, "{reply:?}");
        assert_eq!(reply.json()["code"], "forbidden");
    }

    assert!(library.edited().await.is_empty());

    // As many items as may be named, in both parts together, are taken, one that is in
    // two lists counted once.
    let mut was = many_at;
    was.pop();
    let refile = json!({
        "put": [{"collection": c, "was": was}, {"collection": other, "was": was}],
        "take": {"collection": other, "items": [items[2], many[0]]},
    });
    let answer = library
        .changed(&library.blind, json!({"refile": refile}))
        .await;
    assert_eq!(set(&answer["changed"]), ids(&items[2..3]));
}

/// An `order` whose grid the library cannot read holds none of the items named one by one,
/// which are filed by their IDs, as those a grid does not hold are.
#[tokio::test]
async fn an_order_of_a_grid_that_cannot_be_read_files_the_items_by_their_ids() {
    let library = Library::start().await;
    let items = library.items(5).await;
    let other = library.collection("Other", &[items[2]]).await;
    let smart = json!({"name": "Smart", "smart": {"query": "title:item"}});
    let smart = library.made("/api/collections", smart).await;
    // Given in an order that is not their IDs'.
    let named = [items[3], items[0], items[4], items[1]];
    let mut by_id = named.to_vec();
    by_id.sort_unstable();
    let all = json!({"place": "all"});
    let tag = library.made("/api/tags", json!({"name": "cat"})).await;
    for (n, grid) in [
        // No more.
        json!({"in": {"tag": 999}}),
        json!({"in": {"collection": 999}}),
        json!({"in": {"collection": 999, "query": "title:item"}}),
        // Of another query by now.
        json!({"in": {"collection": smart, "query": "dog"}}),
        // Of another kind than named.
        json!({"in": {"collection": smart}}),
        json!({"in": {"collection": other, "query": "dog"}}),
        // A search that is no longer valid.
        json!({"in": {"search": {"q": "nokey:1"}}}),
        // A sort by a field that is no more.
        json!({"in": all, "sort": "nokey:asc"}),
        json!({"in": {"tag": tag}, "sort": "nokey:asc"}),
        json!({"in": {"search": {}}, "sort": "nokey:asc"}),
        // Nor anything else the library cannot read.
        json!({"in": {"place": "somewhere"}}),
        json!({"in": all, "sort": "collection"}),
        json!({"in": {"search": {}}, "sort": "trashed:asc"}),
    ]
    .into_iter()
    .enumerate()
    {
        let into = library.collection(&format!("into {n}"), &[]).await;
        let file = json!({"into": into, "order": grid});
        let body = json!({"of": {"items": named}, "file": file});
        let answer = library.changed(&library.blind, body).await;
        assert_eq!(list(&answer["added"]), by_id, "{grid}");
        assert_eq!(library.order(into).await, by_id, "{grid}");
    }
}

#[tokio::test]
async fn a_reorder_that_is_refused_changes_nothing() {
    let library = Library::start().await;
    let items = library.items(4).await;
    let hidden = library
        .server
        .add_item(ItemSpec::default().sensitive())
        .await;
    let c = library
        .collection("C", &[items[0], items[1], hidden, items[2]])
        .await;
    let before = library.positions(c).await;
    let mut many: Vec<ItemId> = (0..SELECTION_IDS as u64 - 1)
        .map(|n| ItemId::new_v7(n, [7; 10]))
        .collect();
    many.push(items[2]);
    let too_many = [&many[..], &items[..1]].concat();
    for body in [
        json!({"move": {"items": [items[1]], "to": "start"}}),
        json!({"move": {"items": [items[1]], "keep": false, "to": "start"}}),
        json!({"move": {"items": [items[1]], "keep": true, "to": "end", "before": items[0]}}),
        json!({"move": {"items": [items[1]], "keep": true, "to": "up"}}),
        json!({"move": {"items": [items[1]], "keep": true, "before": items[3]}}),
        json!({"move": {"items": [items[1]], "keep": true, "before": hidden}}),
        // Without `keep`, as before it.
        json!({"move": {"items": [items[1], items[3]], "before": null}}),
        json!({"move": {"items": [items[1], hidden], "before": null}}),
        json!({"move": {"items": [items[1], items[0]], "before": items[0]}}),
        json!({"add": too_many}),
        json!({"remove": too_many}),
        json!({"move": {"items": too_many, "keep": true}}),
    ] {
        let shown: String = body.to_string().chars().take(200).collect();
        let reply = library.reorder(&library.blind, c, body).await;
        assert_eq!(reply.status, 400, "{shown}: {reply:?}");
        assert_eq!(reply.json()["code"], "invalid_request", "{shown}");
        assert_eq!(library.positions(c).await, before, "{shown}");
    }
    // As many as a request may name, all but one of them no item.
    let body = json!({"move": {"items": many, "keep": true, "to": "start"}});
    let answer = library.reordered(&library.blind, c, body).await;
    assert_eq!(
        by_item(&answer["moved"]),
        with_positions(&before, &items[2..3])
    );
    assert_eq!(library.order(c).await[0], items[2]);
}

#[tokio::test]
async fn what_the_caller_does_not_see_is_passed_over() {
    let library = Library::start().await;
    let items = library.items(1).await;
    let hidden = library
        .server
        .add_item(ItemSpec::default().sensitive())
        .await;
    let trashed = library
        .server
        .add_item(ItemSpec::default().trashed_at(5))
        .await;
    let gone = ItemId::from_bytes([9; 16]);
    let of = json!({"items": [hidden, gone, items[0], trashed]});
    let (empty, full) = (
        library.collection("Empty", &[]).await,
        library
            .collection("Full", &[hidden, items[0], trashed])
            .await,
    );
    library.unedited().await;
    let seen = [items[0], trashed];
    let body = json!({"of": of, "file": {"into": empty, "out_of": full}});
    let filed = library.changed(&library.blind, body).await;
    assert_eq!(list(&filed["added"]), seen);
    assert_eq!(by_item(&filed["taken"]).len(), 2);
    assert_eq!(library.order(empty).await, seen);
    assert_eq!(library.order(full).await, [hidden]);

    let body = json!({"of": of, "unfile": {"out_of": full}});
    let answer = library.changed(&library.blind, body).await;
    assert_eq!(answer, json!({"count": 0, "changed": [], "taken": []}));

    let was: Vec<Value> = [hidden, gone]
        .iter()
        .map(|item| json!({"item": item, "position": 1}))
        .collect();
    let refile = json!({
        "put": [{"collection": empty, "was": was}],
        "take": {"collection": full, "items": [hidden, gone]},
    });
    let answer = library
        .changed(&library.blind, json!({"refile": refile}))
        .await;
    assert_eq!(answer, json!({"count": 0, "changed": []}));
    assert_eq!(library.order(full).await, [hidden]);
    let edited: BTreeSet<String> = library.edited().await.into_keys().collect();
    assert_eq!(edited, ids(&seen));
}

/// Asserts that `notice` is one of these items with these places, made by `by`.
fn assert_names(notice: &Value, items: &[ItemId], places: &[&str], by: &Paired) {
    assert_eq!(set(&notice["items"]), ids(items), "{notice}");
    let mut rest = notice.clone();
    rest.as_object_mut().unwrap().remove("items");
    assert_eq!(
        rest,
        json!({"type": "items_changed", "places": places, "device": by.device.id})
    );
}

#[tokio::test]
async fn a_filing_is_told_once_with_its_hidden_items_apart() {
    let library = Library::start().await;
    let add = |spec: ItemSpec| library.server.add_item(spec);
    let plain = [
        add(ItemSpec::default()).await,
        add(ItemSpec::default().trashed_at(5)).await,
    ];
    let hidden = add(ItemSpec::default().sensitive().triaged()).await;
    let processing = add(ItemSpec::default().processing()).await;
    let last = add(ItemSpec::default()).await;
    let (from, into) = (
        library
            .collection("From", &[plain[0], plain[1], hidden, processing])
            .await,
        library.collection("Into", &[last]).await,
    );
    let (seeing, blind) = (&library.seeing, &library.blind);
    let mut sees = library.server.device(seeing).events(None).await;
    let mut does_not = library.server.device(blind).events(None).await;
    let every = [plain[0], plain[1], hidden, processing];
    let of = json!({"items": every});

    let body = json!({"of": of, "file": {"into": into, "out_of": from, "before": last}});
    let filed = library.changed(seeing, body).await;
    assert_eq!(filed["count"], 4);
    let refile = json!({
        "take": {"collection": into, "items": filed["added"]},
        "put": [{"collection": from, "was": filed["taken"]}],
    });
    library.changed(seeing, json!({"refile": refile})).await;
    let unfiled = library
        .changed(seeing, json!({"of": of, "unfile": {"out_of": from}}))
        .await;
    let put = json!({"collection": from, "was": unfiled["taken"]});
    library
        .changed(seeing, json!({"refile": {"put": [put]}}))
        .await;
    // Positions alone, and the collection's own operation, whole and moved.
    let was: Vec<Value> = every
        .iter()
        .map(|item| json!({"item": item, "position": 5}))
        .collect();
    let put = json!({"collection": from, "was": was});
    let answer = library
        .changed(seeing, json!({"refile": {"put": [put]}}))
        .await;
    assert_eq!(answer["count"], 4);
    let body = json!({"add": every});
    library.reordered(seeing, into, body).await;
    let body = json!({"move": {"items": every, "before": last}});
    library.reordered(seeing, into, body).await;
    for _ in 0..7 {
        let places = ["all", "inbox", "trash"];
        assert_names(&sees.data().await, &plain, &places, seeing);
        assert_names(&sees.data().await, &[hidden], &["all"], seeing);
        assert_names(&does_not.data().await, &plain, &places, seeing);
    }

    // Nothing changed, and a processing item alone.
    let body = json!({"of": of, "file": {"into": into}});
    assert_eq!(library.changed(seeing, body).await["count"], 0);
    let body = json!({"add": every, "move": {"items": every, "before": last}});
    library.reordered(seeing, into, body).await;
    let body = json!({"of": {"items": [processing]}, "unfile": {"out_of": into}});
    assert_eq!(library.changed(seeing, body).await["count"], 1);
    library
        .reordered(seeing, into, json!({"add": [processing]}))
        .await;
    sees.quiet(&library.server).await;
    does_not.quiet(&library.server).await;
}

#[tokio::test]
async fn a_filing_of_more_than_500_items_is_told_with_no_names() {
    let library = Library::start().await;
    library
        .server
        .sql(
            "WITH RECURSIVE seq(n) AS (SELECT 1 UNION ALL SELECT n + 1 FROM seq WHERE n < 501) \
             INSERT INTO items (id, inbox, added_at, changed_at) \
             SELECT unhex(printf('%032x', n)), 0, n, n FROM seq",
            vec![],
        )
        .await;
    let named: Vec<ItemId> = (1..=501_u128)
        .map(|n| ItemId::from_bytes(n.to_be_bytes()))
        .collect();
    let c = library.collection("C", &[]).await;
    let by = &library.seeing;
    let mut stream = library.server.device(by).events(None).await;
    let body = json!({"of": {"items": named}, "file": {"into": c}});
    assert_eq!(library.changed(by, body).await["count"], 501);
    // By the collection's own operation too (issue #426).
    let all_out = library.reordered(by, c, json!({"remove": named})).await;
    assert_eq!(all_out["removed"].as_array().unwrap().len(), 501);
    library.reordered(by, c, json!({"add": named})).await;
    let backwards: Vec<ItemId> = named.iter().rev().copied().collect();
    let body = json!({"move": {"items": backwards, "before": null}});
    library.reordered(by, c, body).await;
    let many = json!({
        "type": "items_changed",
        "items": [],
        "many": true,
        "places": ["all"],
        "device": by.device.id,
    });
    for _ in 0..4 {
        assert_eq!(stream.data().await, many);
    }
    library
        .reordered(by, c, json!({"remove": named[..500]}))
        .await;
    assert_names(&stream.data().await, &named[..500], &["all"], by);
    stream.quiet(&library.server).await;
}
