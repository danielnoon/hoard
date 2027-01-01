//! `ApiClient`'s calls for tags, collections, fields and search against a real
//! `hoard-server`, as the owner over the local socket: each answers what the server
//! returns, and refusals come back as their `ApiError`.

use hoard_api::{
    ChoiceRename, CollectionChange, CollectionId, CollectionItemsChange, CollectionItemsChanged,
    CollectionItemsQuery, CollectionKind, CollectionsQuery, ErrorCode, FieldChange, FieldType,
    FieldValue, FileItems, GridQuery, ItemFieldSet, ItemFieldsChange, ItemTagsChange,
    MistakeReason, NewCollection, NewField, NewTag, PutItems, Refile, SearchQuery, SearchScope,
    Selection, SelectionChange, SmartQuery, TagChange, TagChoice, TagsQuery, TakeItems,
};
use hoard_core::api::{ClientError, GridPlace};

mod support;
use support::Harness;

fn refusal<T: std::fmt::Debug>(result: Result<T, ClientError>) -> (u16, ErrorCode) {
    match result {
        Err(ClientError::Refused { status, code, .. }) => (status, code),
        other => panic!("expected a refusal, got {other:?}"),
    }
}

fn first_page() -> GridQuery {
    GridQuery {
        offset: 0,
        limit: Some(10),
        sort: None,
        until: None,
        only: None,
    }
}

#[tokio::test]
async fn tags_are_made_listed_changed_and_deleted() {
    let harness = Harness::start().await;
    let client = harness.owner();
    let item = harness.add_item().await;

    let animals = client
        .make_tag(NewTag {
            name: "Animals".into(),
            parent: None,
        })
        .await
        .unwrap();
    let cats = client
        .make_tag(NewTag {
            name: "Cats".into(),
            parent: Some(animals.id),
        })
        .await
        .unwrap();
    assert_eq!(cats.parent, Some(animals.id));
    assert_eq!(cats.path.len(), 1);
    assert_eq!(
        refusal(
            client
                .make_tag(NewTag {
                    name: "animals".into(),
                    parent: None,
                })
                .await
        ),
        (409, ErrorCode::NameTaken)
    );

    let top = client.tags(tags_query(None)).await.unwrap();
    assert_eq!(top.total, 1);
    assert_eq!(top.tags[0].id, animals.id);
    let children = client.tags(tags_query(Some(animals.id))).await.unwrap();
    assert_eq!(children.tags[0].name, "Cats");
    let found = client
        .tag_suggestions(hoard_api::TagSuggestionsQuery {
            text: "ca".into(),
            limit: 8,
        })
        .await
        .unwrap();
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].id, cats.id);
    assert_eq!(found[0].parent.as_ref().map(|p| p.id), Some(animals.id));

    let changed = client
        .change_tag(
            cats.id,
            TagChange {
                name: Some("Kittens".into()),
                add_aliases: vec!["Felines".into()],
                ..TagChange::default()
            },
        )
        .await
        .unwrap();
    assert_eq!(
        (changed.name.as_str(), changed.aliases.len()),
        ("Kittens", 1)
    );
    assert_eq!(client.tag(cats.id).await.unwrap(), changed);

    // An item's tags: by ID and by alias.
    let tags = client
        .change_item_tags(
            item,
            ItemTagsChange {
                add: vec![TagChoice::Id(cats.id), TagChoice::Name("felines".into())],
                remove: vec![],
            },
        )
        .await
        .unwrap();
    assert_eq!(tags.len(), 1);
    assert_eq!(tags[0].id, cats.id);
    let read = client.item(item).await.unwrap().tags;
    assert_eq!(
        read.iter()
            .map(|t| (t.id, t.name.as_str()))
            .collect::<Vec<_>>(),
        tags.iter()
            .map(|t| (t.id, t.name.as_str()))
            .collect::<Vec<_>>()
    );
    let items = client.tag_items(cats.id, first_page()).await.unwrap();
    assert_eq!((items.total, items.items[0].id), (1, item));

    client.delete_tag(cats.id).await.unwrap();
    assert_eq!(
        refusal(client.tag(cats.id).await),
        (404, ErrorCode::NotFound)
    );
    assert!(client.item(item).await.unwrap().tags.is_empty());
    harness.stop().await;
}

fn tags_query(parent: Option<hoard_api::TagId>) -> TagsQuery {
    TagsQuery {
        parent,
        text: None,
        offset: 0,
        limit: 10,
        until: None,
    }
}

fn collections_query(parent: Option<CollectionId>) -> CollectionsQuery {
    CollectionsQuery {
        parent,
        offset: 0,
        limit: 10,
        until: None,
    }
}

fn items_query() -> CollectionItemsQuery {
    CollectionItemsQuery {
        offset: 0,
        limit: Some(10),
        sort: None,
        until: None,
        utc_offset: 0,
        only: None,
    }
}

#[tokio::test]
async fn uploads_are_committed_into_an_item_and_found_again() {
    use hoard_api::{CommitOutcome, CommitRequest};

    let harness = Harness::start().await;
    let client = harness.owner();
    // "cat.png" and "image/png".
    let metadata = "filename Y2F0LnBuZw==,filetype aW1hZ2UvcG5n";
    let upload = harness.add_upload(&support::png(b"a cat"), metadata).await;
    let added = client
        .commit(CommitRequest {
            uploads: vec![upload],
            tags: vec![TagChoice::Name("Cats".into())],
            collections: vec![],
            time_zone: None,
        })
        .await
        .unwrap();
    assert_eq!(added.outcome, CommitOutcome::Added);
    let item = client.item(added.item.unwrap()).await.unwrap();
    assert_eq!(
        item.pages[0].versions[0].file_name.as_deref(),
        Some("cat.png")
    );
    assert_eq!(item.tags[0].name, "Cats");

    // The same bytes again find that item.
    let again = harness.add_upload(&support::png(b"a cat"), metadata).await;
    let found = client
        .commit(CommitRequest {
            uploads: vec![again],
            ..CommitRequest::default()
        })
        .await
        .unwrap();
    assert_eq!(
        (found.outcome, found.item),
        (CommitOutcome::Existing, added.item)
    );

    // A refusal comes back as its error.
    assert_eq!(
        refusal(client.commit(CommitRequest::default()).await),
        (400, ErrorCode::InvalidRequest)
    );
    harness.stop().await;
}

#[tokio::test]
async fn pages_are_added_to_an_item_and_their_state_is_read() {
    use hoard_api::{AddPages, PageState};

    let harness = Harness::start().await;
    let client = harness.owner();
    let item = harness.add_item().await;
    let own = client.item(item).await.unwrap().pages[0].id;
    assert_eq!(
        client.page_state(item, own).await.unwrap(),
        PageState::Joined
    );
    let upload = harness.add_upload(&support::png(b"a page"), "").await;
    let request = AddPages {
        uploads: vec![upload],
        time_zone: None,
    };
    let mut notices = harness.notices();
    let pages = client.add_pages(item, request).await.unwrap().pages;
    assert_eq!(pages.len(), 1);
    assert_eq!(support::next_change(&mut notices).await, [item]);
    assert_eq!(
        client.page_state(item, pages[0]).await.unwrap(),
        PageState::Joined
    );
    assert_eq!(client.item(item).await.unwrap().pages[1].id, pages[0]);

    // A refusal comes back as its error.
    assert_eq!(
        refusal(client.page_state(item, pages[0] + 1).await),
        (404, ErrorCode::NotFound)
    );
    assert_eq!(
        refusal(client.add_pages(item, AddPages::default()).await),
        (400, ErrorCode::InvalidRequest)
    );
    harness.stop().await;
}

#[tokio::test]
async fn collections_are_made_filled_changed_and_deleted() {
    let harness = Harness::start().await;
    let client = harness.owner();
    let item = harness.add_item().await;

    let trips = client
        .make_collection(NewCollection {
            name: "Trips".into(),
            parent: None,
            smart: None,
        })
        .await
        .unwrap();
    assert_eq!(trips.kind, CollectionKind::Regular);
    let alps = client
        .make_collection(NewCollection {
            name: "Alps".into(),
            parent: Some(trips.id),
            smart: None,
        })
        .await
        .unwrap();
    assert_eq!(
        refusal(
            client
                .make_collection(NewCollection {
                    name: "ALPS".into(),
                    parent: Some(trips.id),
                    smart: None,
                })
                .await
        ),
        (409, ErrorCode::NameTaken)
    );
    assert_eq!(
        client
            .collections(collections_query(None))
            .await
            .unwrap()
            .total,
        1
    );
    let children = client
        .collections(collections_query(Some(trips.id)))
        .await
        .unwrap();
    assert_eq!(children.collections[0].id, alps.id);

    let change = |change| client.change_collection_items(alps.id, change);
    let adding = CollectionItemsChange {
        add: vec![item],
        ..CollectionItemsChange::default()
    };
    let nothing = CollectionItemsChanged {
        added: vec![],
        removed: vec![],
        moved: Some(vec![]),
    };
    assert_eq!(
        change(adding.clone()).await.unwrap(),
        CollectionItemsChanged {
            added: vec![item],
            ..nothing.clone()
        }
    );
    assert_eq!(change(adding).await.unwrap(), nothing);
    let items = client
        .collection_items(alps.id, items_query())
        .await
        .unwrap();
    assert_eq!((items.total, items.items[0].id), (1, item));

    // A selection moved to another collection and back, and what a removal answers.
    let filed = client
        .change_items(SelectionChange {
            of: Some(Selection::Items(vec![item])),
            file: Some(FileItems {
                into: trips.id,
                out_of: Some(alps.id),
                before: None,
                order: None,
            }),
            ..SelectionChange::default()
        })
        .await
        .unwrap();
    assert_eq!((filed.count, &filed.changed), (1, &Some(vec![item])));
    assert_eq!(filed.added, Some(Some(vec![item])));
    let taken = filed.taken.flatten().expect("few enough to send back");
    let undone = client
        .change_items(SelectionChange {
            refile: Some(Refile {
                put: vec![PutItems {
                    collection: alps.id,
                    was: taken.clone(),
                }],
                take: Some(TakeItems {
                    collection: trips.id,
                    items: vec![item],
                }),
            }),
            ..SelectionChange::default()
        })
        .await
        .unwrap();
    assert_eq!((undone.count, undone.added, undone.taken), (1, None, None));
    let removed = change(CollectionItemsChange {
        remove: vec![item],
        ..CollectionItemsChange::default()
    });
    assert_eq!(
        removed.await.unwrap(),
        CollectionItemsChanged {
            removed: taken,
            ..nothing
        }
    );

    let renamed = client
        .change_collection(
            alps.id,
            CollectionChange {
                name: Some("Alpine".into()),
                ..CollectionChange::default()
            },
        )
        .await
        .unwrap();
    assert_eq!(client.collection(alps.id).await.unwrap(), renamed);

    // A smart collection's query is checked when given.
    let smart = client
        .make_collection(NewCollection {
            name: "Rated".into(),
            parent: None,
            smart: Some(SmartQuery {
                query: "rating:>3".into(),
                sort: None,
            }),
        })
        .await
        .unwrap();
    assert_eq!(smart.kind, CollectionKind::Smart);
    match client
        .change_collection(
            smart.id,
            CollectionChange {
                query: Some("nokey:x".into()),
                ..CollectionChange::default()
            },
        )
        .await
    {
        Err(ClientError::Refused { code, mistakes, .. }) => {
            assert_eq!(code, ErrorCode::InvalidQuery);
            assert_eq!(mistakes[0].reason, MistakeReason::UnknownKey);
        }
        other => panic!("{other:?}"),
    }

    client.delete_collection(alps.id).await.unwrap();
    assert_eq!(
        refusal(client.collection(alps.id).await),
        (404, ErrorCode::NotFound)
    );
    harness.stop().await;
}

#[tokio::test]
async fn fields_are_defined_changed_set_on_an_item_and_deleted() {
    let harness = Harness::start().await;
    let client = harness.owner();
    let item = harness.add_item().await;

    let mood = client
        .define_field(NewField {
            key: "mood".into(),
            name: "Mood".into(),
            r#type: FieldType::Choice,
            choices: vec!["Calm".into(), "Wild".into()],
        })
        .await
        .unwrap();
    assert_eq!(mood.choices.len(), 2);
    assert_eq!(
        refusal(
            client
                .define_field(NewField {
                    key: "Mood".into(),
                    name: "Other".into(),
                    r#type: FieldType::Text,
                    choices: vec![],
                })
                .await
        ),
        (409, ErrorCode::NameTaken)
    );
    assert_eq!(client.fields().await.unwrap(), vec![mood.clone()]);

    let renamed = client
        .change_field(
            mood.id,
            FieldChange {
                rename_choices: vec![ChoiceRename {
                    id: mood.choices[0].id,
                    name: "Quiet".into(),
                }],
                ..FieldChange::default()
            },
        )
        .await
        .unwrap();
    assert_eq!(renamed.choices[0].name, "Quiet");

    client
        .change_item_fields(
            item,
            ItemFieldsChange {
                set: vec![
                    ItemFieldSet {
                        key: "mood".into(),
                        value: FieldValue::Text("Quiet".into()),
                    },
                    ItemFieldSet {
                        key: "title".into(),
                        value: FieldValue::Text("Lake".into()),
                    },
                ],
                clear: vec![],
            },
        )
        .await
        .unwrap();
    let read = client.item(item).await.unwrap();
    assert_eq!(read.title.as_deref(), Some("Lake"));
    assert_eq!(read.fields.len(), 1);
    assert_eq!(read.fields[0].key, "mood");

    // A field an item uses cannot change type.
    assert_eq!(
        refusal(
            client
                .change_field(
                    mood.id,
                    FieldChange {
                        r#type: Some(FieldType::Text),
                        ..FieldChange::default()
                    },
                )
                .await
        ),
        (409, ErrorCode::InUse)
    );

    client
        .change_item_fields(
            item,
            ItemFieldsChange {
                set: vec![],
                clear: vec!["mood".into()],
            },
        )
        .await
        .unwrap();
    client.delete_field(mood.id).await.unwrap();
    assert!(client.fields().await.unwrap().is_empty());
    harness.stop().await;
}

#[tokio::test]
async fn a_search_answers_its_items_and_a_bad_query_its_mistakes() {
    let harness = Harness::start().await;
    let client = harness.owner();
    let item = harness.add_item().await;
    let tag = client
        .make_tag(NewTag {
            name: "Lake".into(),
            parent: None,
        })
        .await
        .unwrap();
    client
        .change_item_tags(
            item,
            ItemTagsChange {
                add: vec![TagChoice::Id(tag.id)],
                remove: vec![],
            },
        )
        .await
        .unwrap();

    let search = |q: &str, scope| SearchQuery {
        q: q.into(),
        scope,
        utc_offset: 0,
        sort: None,
        offset: 0,
        limit: Some(10),
        until: None,
        only: None,
    };
    let found = client
        .search(search("is:inbox", SearchScope::All))
        .await
        .unwrap();
    assert_eq!((found.total, found.items[0].id), (1, item));
    // A query with spaces and quotes survives the query string.
    let found = client
        .search(search("\"Lake\" text:\"a b\"", SearchScope::Tag(tag.id)))
        .await
        .unwrap();
    assert_eq!(found.total, 0);
    let found = client
        .search(search("", SearchScope::Tag(tag.id)))
        .await
        .unwrap();
    assert_eq!(found.total, 1);

    match client.search(search("nokey:x (", SearchScope::All)).await {
        Err(ClientError::Refused {
            status,
            code,
            mistakes,
            ..
        }) => {
            assert_eq!((status, code), (400, ErrorCode::InvalidQuery));
            assert!(mistakes.len() >= 2);
            assert!(mistakes.windows(2).all(|w| w[0].start <= w[1].start));
        }
        other => panic!("{other:?}"),
    }
    harness.stop().await;
}

/// A search is sent in the query string: characters that mean something there still
/// reach the server as the text they are.
#[tokio::test]
async fn a_search_for_awkward_characters_finds_exactly_its_item() {
    let harness = Harness::start().await;
    let client = harness.owner();
    let mut items = Vec::new();
    for title in ["a&b", "c#d", "e+f", "g%h", "i/j", "ünï"] {
        let item = harness.add_item().await;
        client
            .change_item_fields(
                item,
                ItemFieldsChange {
                    set: vec![ItemFieldSet {
                        key: "title".into(),
                        value: FieldValue::Text(title.into()),
                    }],
                    clear: vec![],
                },
            )
            .await
            .unwrap();
        items.push((title, item));
    }
    for (title, item) in items {
        let found = client
            .search(SearchQuery {
                q: format!("title:\"{title}\""),
                scope: SearchScope::All,
                utc_offset: 0,
                sort: None,
                offset: 0,
                limit: Some(10),
                until: None,
                only: None,
            })
            .await
            .unwrap();
        let ids: Vec<_> = found.items.iter().map(|found| found.id).collect();
        assert_eq!(ids, vec![item], "a search for {title:?}");
    }
    harness.stop().await;
}

#[tokio::test]
async fn the_ids_of_a_range_are_read_from_each_kind_of_grid() {
    let harness = Harness::start().await;
    let client = harness.owner();
    let item = harness.add_item().await;
    let tag = client
        .make_tag(NewTag {
            name: "Cats".into(),
            parent: None,
        })
        .await
        .unwrap();
    client
        .change_item_tags(
            item,
            ItemTagsChange {
                add: vec![TagChoice::Id(tag.id)],
                ..ItemTagsChange::default()
            },
        )
        .await
        .unwrap();
    let collection = client
        .make_collection(NewCollection {
            name: "Alps".into(),
            parent: None,
            smart: None,
        })
        .await
        .unwrap();
    client
        .change_collection_items(
            collection.id,
            CollectionItemsChange {
                add: vec![item],
                ..CollectionItemsChange::default()
            },
        )
        .await
        .unwrap();

    let place = client.grid_ids(GridPlace::All, first_page()).await.unwrap();
    assert_eq!((place.total, place.ids), (1, vec![item]));
    let tagged = client.tag_item_ids(tag.id, first_page()).await.unwrap();
    assert_eq!(tagged.ids, [item]);
    let filed = client
        .collection_item_ids(collection.id, items_query())
        .await
        .unwrap();
    assert_eq!(filed.ids, [item]);
    let smart = client
        .make_collection(NewCollection {
            name: "Everything".into(),
            parent: None,
            smart: Some(SmartQuery {
                query: String::new(),
                sort: None,
            }),
        })
        .await
        .unwrap();
    let matched = client
        .collection_item_ids(smart.id, items_query())
        .await
        .unwrap();
    assert_eq!(matched.ids, [item]);
    let found = client
        .search_ids(SearchQuery {
            q: String::new(),
            scope: SearchScope::All,
            utc_offset: 0,
            sort: None,
            offset: 0,
            limit: None,
            until: None,
            only: None,
        })
        .await
        .unwrap();
    assert_eq!(found.ids, [item]);
    harness.stop().await;
}
