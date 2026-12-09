//! The query editor's suggestions, against a real `hoard-server`.

use std::sync::Arc;

use hoard_api::{ErrorCode, FieldType, NewField, NewTag, SearchQuery, TagChange, TagId};
use hoard_core::api::{ApiClient, ClientError};
use hoard_core::libraries::HoardCore;
use hoard_core::query::{
    MistakeKind, QueryEditingError, QueryEditor, QueryState, Suggestion, SuggestionKind, TextSpan,
    TextUnits,
};
use hoard_core::secrets::MemorySecretStore;

mod support;
use support::scratch::Scratch;
use support::{Counting, Harness};

/// A core whose bundled library is `harness`, and an editor of it.
async fn editor(harness: &Harness, dir: &Scratch, units: TextUnits) -> Arc<QueryEditor> {
    let (store, tcp) = (dir.path().join("device"), harness.tcp());
    let bundled = Counting::new(&harness.socket);
    let core = tokio::task::spawn_blocking(move || {
        HoardCore::new(
            tcp,
            Arc::new(MemorySecretStore::new()),
            store.to_string_lossy().into_owned(),
            Some(Arc::new(bundled) as _),
        )
        .expect("a core starts")
    })
    .await
    .unwrap();
    core.query_editor(units)
}

async fn make(owner: &ApiClient, name: &str, parent: Option<TagId>) -> TagId {
    owner
        .make_tag(NewTag {
            name: name.into(),
            parent,
        })
        .await
        .unwrap()
        .id
}

fn shown(found: &[Suggestion]) -> Vec<&str> {
    found.iter().map(|s| s.shown.as_str()).collect()
}

fn span(start: u32, end: u32) -> TextSpan {
    TextSpan { start, end }
}

#[tokio::test]
async fn a_word_is_completed_with_tags_by_name_with_what_the_row_shows() {
    let harness = Harness::start().await;
    let (dir, owner) = (Scratch::new(), harness.owner());
    let animals = make(&owner, "Animals", None).await;
    make(&owner, "panda", None).await;
    make(&owner, "red_panda", Some(animals)).await;
    make(&owner, "expand", None).await;
    let editor = editor(&harness, &dir, TextUnits::Utf8).await;

    let found = editor.suggest("cat pan".into(), 7, 8).await.unwrap();
    assert_eq!(shown(&found), ["panda", "red_panda"]);
    for suggestion in &found {
        assert_eq!(suggestion.replaces, span(4, 7));
    }
    assert_eq!(found[0].replacement, "panda");
    assert_eq!(found[0].bold, span(0, 3));
    assert_eq!(found[1].bold, span(4, 7));
    let SuggestionKind::Tag {
        name,
        parent,
        item_count,
        alias,
        ..
    } = &found[1].kind
    else {
        panic!("a tag: {:?}", found[1])
    };
    assert_eq!(
        (name.as_str(), parent.as_deref(), *item_count, *alias),
        ("red_panda", Some("Animals"), 0, false)
    );
    // The cursor in the middle of the word still replaces all of it.
    let found = editor.suggest("cat pan".into(), 6, 8).await.unwrap();
    assert_eq!(found[0].replaces, span(4, 7));
    // Only `pa` is before the cursor: it takes `pages`, a key, too.
    assert_eq!(shown(&found), ["panda", "red_panda", "pages"]);
}

#[tokio::test]
async fn an_alias_that_matched_is_shown_and_the_tag_is_replaced_by_its_name() {
    let harness = Harness::start().await;
    let (dir, owner) = (Scratch::new(), harness.owner());
    let tag = make(&owner, "Feline", None).await;
    owner
        .change_tag(
            tag,
            TagChange {
                add_aliases: vec!["panther".into()],
                ..TagChange::default()
            },
        )
        .await
        .unwrap();
    let editor = editor(&harness, &dir, TextUnits::Utf8).await;
    let found = editor.suggest("pan".into(), 3, 8).await.unwrap();
    assert_eq!(shown(&found), ["panther"]);
    assert_eq!(found[0].replacement, "Feline");
    assert_eq!(found[0].bold, span(0, 3));
    assert!(matches!(
        &found[0].kind,
        SuggestionKind::Tag { name, alias: true, .. } if name == "Feline"
    ));
}

#[tokio::test]
async fn a_name_the_language_cannot_write_bare_is_quoted() {
    let harness = Harness::start().await;
    let (dir, owner) = (Scratch::new(), harness.owner());
    make(&owner, "saber (fate)", None).await;
    make(&owner, "panda", None).await;
    let editor = editor(&harness, &dir, TextUnits::Utf8).await;
    let found = editor.suggest("sab".into(), 3, 8).await.unwrap();
    assert_eq!(found[0].replacement, "\"saber (fate)\"");
    // Inside quotes: tags only, replacing the quoted text, quoted again.
    let found = editor.suggest("\"pan".into(), 4, 8).await.unwrap();
    assert_eq!(shown(&found), ["panda"]);
    assert_eq!(found[0].replacement, "\"panda\"");
    assert_eq!(found[0].replaces, span(0, 4));
    let found = editor.suggest("\"saber (f".into(), 9, 8).await.unwrap();
    assert_eq!(found[0].replacement, "\"saber (fate)\"");
}

#[tokio::test]
async fn a_word_is_completed_with_field_keys_after_the_tags_and_a_new_field_needs_no_editor() {
    let harness = Harness::start().await;
    let (dir, owner) = (Scratch::new(), harness.owner());
    make(&owner, "raccoon", None).await;
    let editor = editor(&harness, &dir, TextUnits::Utf8).await;

    let found = editor.suggest("ra".into(), 2, 8).await.unwrap();
    assert_eq!(shown(&found), ["raccoon", "rating"]);
    assert_eq!(found[1].replacement, "rating:");
    assert_eq!(found[1].bold, span(0, 2));
    assert_eq!(found[1].replaces, span(0, 2));
    assert!(matches!(
        &found[1].kind,
        SuggestionKind::Field { key, name: None } if key == "rating"
    ));

    owner
        .define_field(NewField {
            key: "rarity".into(),
            name: "Rarity".into(),
            r#type: FieldType::Text,
            choices: Vec::new(),
        })
        .await
        .unwrap();
    let found = editor.suggest("RA".into(), 2, 8).await.unwrap();
    assert_eq!(shown(&found), ["raccoon", "rating", "rarity"]);
    assert!(matches!(
        &found[2].kind,
        SuggestionKind::Field { key, name: Some(name) } if key == "rarity" && name == "Rarity"
    ));
    // The keywords are keys too; the limit covers tags and keys together.
    let found = editor.suggest("i".into(), 1, 8).await.unwrap();
    assert_eq!(shown(&found), ["is", "in"]);
    let found = editor.suggest("ra".into(), 2, 2).await.unwrap();
    assert_eq!(shown(&found), ["raccoon", "rating"]);
}

#[tokio::test]
async fn nothing_is_suggested_where_a_tag_or_a_key_may_not_be_typed_or_nothing_is_typed() {
    let harness = Harness::start().await;
    let (dir, owner) = (Scratch::new(), harness.owner());
    make(&owner, "panda", None).await;
    let editor = editor(&harness, &dir, TextUnits::Utf8).await;
    for (text, cursor) in [
        ("rating:", 7),
        ("rating:p", 8),
        ("rating:>=", 9),
        ("", 0),
        ("cat ", 4),
        ("(", 1),
    ] {
        let found = editor.suggest(text.into(), cursor, 8).await.unwrap();
        assert!(found.is_empty(), "{text:?} at {cursor}: {found:?}");
    }
    assert!(editor.suggest("pan".into(), 3, 0).await.unwrap().is_empty());
}

#[tokio::test]
async fn positions_are_in_the_editors_unit() {
    let harness = Harness::start().await;
    let (dir, owner) = (Scratch::new(), harness.owner());
    make(&owner, "été panda", None).await;
    let utf16 = editor(&harness, &dir, TextUnits::Utf16).await;
    // 🐼 is 2 UTF-16 units: the word starts at 3 and the cursor is at 6; one at 5 is in
    // the word, and one at 1 is inside the panda, which moves to its start.
    let found = utf16.suggest("🐼 pan".into(), 6, 8).await.unwrap();
    assert_eq!(shown(&found), ["été panda"]);
    assert_eq!(found[0].replaces, span(3, 6));
    assert_eq!(found[0].bold, span(4, 7));
    assert!(
        utf16
            .suggest("🐼 pan".into(), 1, 8)
            .await
            .unwrap()
            .is_empty()
    );
    let chars = editor(&harness, &dir, TextUnits::Chars).await;
    let found = chars.suggest("🐼 pan".into(), 5, 8).await.unwrap();
    assert_eq!(found[0].replaces, span(2, 5));
    assert_eq!(found[0].bold, span(4, 7));
    let bytes = editor(&harness, &dir, TextUnits::Utf8).await;
    let found = bytes.suggest("🐼 pan".into(), 8, 8).await.unwrap();
    assert_eq!(found[0].replaces, span(5, 8));
    assert_eq!(found[0].bold, span(6, 9));
}

#[tokio::test]
async fn suggest_tags_gives_tags_only_each_replacing_the_text_with_its_plain_name() {
    let harness = Harness::start().await;
    let (dir, owner) = (Scratch::new(), harness.owner());
    make(&owner, "panda", None).await;
    make(&owner, "pan (old)", None).await;
    make(&owner, "rating", None).await;
    let editor = editor(&harness, &dir, TextUnits::Utf8).await;
    let found = editor.suggest_tags("pan".into(), 8).await.unwrap();
    assert_eq!(shown(&found), ["pan (old)", "panda"]);
    assert_eq!(found[0].replacement, "pan (old)");
    assert_eq!(found[0].replaces, span(0, 3));
    assert_eq!(editor.suggest_tags("rat".into(), 8).await.unwrap().len(), 1);
    assert!(
        editor
            .suggest_tags("  ".into(), 8)
            .await
            .unwrap()
            .is_empty()
    );
}

#[tokio::test]
async fn the_mistakes_a_search_answers_become_a_check_on_the_words_span() {
    let harness = Harness::start().await;
    let (dir, owner) = (Scratch::new(), harness.owner());
    let editor = editor(&harness, &dir, TextUnits::Utf8).await;
    let text = "cat nosuchtag";
    let error = owner
        .search(SearchQuery {
            q: text.into(),
            scope: Default::default(),
            utc_offset: 0,
            sort: None,
            offset: 0,
            limit: 1,
            until: None,
        })
        .await
        .unwrap_err();
    let ClientError::Refused {
        code: ErrorCode::InvalidQuery,
        mistakes,
        ..
    } = error
    else {
        panic!("invalid_query: {error:?}")
    };
    let check = editor.check_answer(text, &mistakes);
    assert_eq!(check.state, QueryState::Wrong);
    let words: Vec<_> = check
        .mistakes
        .iter()
        .filter(|m| m.reason == MistakeKind::NoSuchTag)
        .collect();
    assert_eq!(words.len(), 2);
    assert_eq!(words[1].span, span(4, 13));
}

#[tokio::test]
async fn with_no_active_library_suggestions_are_refused() {
    let harness = Harness::start().await;
    let dir = Scratch::new();
    let (store, tcp) = (dir.path().join("device"), harness.tcp());
    let core = tokio::task::spawn_blocking(move || {
        HoardCore::new(
            tcp,
            Arc::new(MemorySecretStore::new()),
            store.to_string_lossy().into_owned(),
            None,
        )
        .unwrap()
    })
    .await
    .unwrap();
    let editor = core.query_editor(TextUnits::Utf8);
    assert_eq!(
        editor.suggest("a".into(), 1, 8).await,
        Err(QueryEditingError::NoLibrary)
    );
    assert_eq!(
        editor.suggest_tags("a".into(), 8).await,
        Err(QueryEditingError::NoLibrary)
    );
    // A check needs no library.
    assert_eq!(editor.check("cat".into()).state, QueryState::Good);
}

/// `text` with the suggestion's replacement applied, in bytes.
fn applied(text: &str, suggestion: &Suggestion) -> String {
    let (start, end) = (
        suggestion.replaces.start as usize,
        suggestion.replaces.end as usize,
    );
    format!(
        "{}{}{}",
        &text[..start],
        suggestion.replacement,
        &text[end..]
    )
}

#[tokio::test]
async fn a_word_that_a_colon_follows_is_a_key_and_its_suggestion_takes_the_colon() {
    let harness = Harness::start().await;
    let (dir, owner) = (Scratch::new(), harness.owner());
    make(&owner, "rainbow", None).await;
    let editor = editor(&harness, &dir, TextUnits::Utf8).await;
    let found = editor.suggest("rating:4".into(), 3, 8).await.unwrap();
    assert_eq!(shown(&found), ["rating"]);
    assert_eq!(applied("rating:4", &found[0]), "rating:4");
    let found = editor.suggest("rat:4".into(), 3, 8).await.unwrap();
    assert_eq!(applied("rat:4", &found[0]), "rating:4");
}

#[tokio::test]
async fn a_word_over_128_characters_has_no_tags_and_is_no_failure() {
    let harness = Harness::start().await;
    let (dir, owner) = (Scratch::new(), harness.owner());
    make(&owner, "panda", None).await;
    let editor = editor(&harness, &dir, TextUnits::Utf8).await;
    let long = "a".repeat(200);
    assert!(
        editor
            .suggest(long.clone(), 200, 8)
            .await
            .unwrap()
            .is_empty()
    );
    assert!(editor.suggest_tags(long, 8).await.unwrap().is_empty());
}

#[tokio::test]
async fn a_suggestion_in_an_unclosed_quote_replaces_up_to_the_cursor_only() {
    let harness = Harness::start().await;
    let (dir, owner) = (Scratch::new(), harness.owner());
    make(&owner, "red panda", None).await;
    let editor = editor(&harness, &dir, TextUnits::Utf8).await;
    let text = "\"red pa cat dog";
    let found = editor.suggest(text.into(), 7, 8).await.unwrap();
    assert_eq!(shown(&found), ["red panda"]);
    assert_eq!(found[0].replaces, span(0, 7));
    assert_eq!(applied(text, &found[0]), "\"red panda\" cat dog");
}
