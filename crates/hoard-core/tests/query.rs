//! The query editor's suggestions, against a real `hoard-server`.

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use hoard_api::{ErrorCode, FieldType, NewField, NewTag, SearchQuery, TagChange, TagId};
use hoard_core::api::{ApiClient, ClientError};
use hoard_core::grid::GridModel;
use hoard_core::http::testing::{HANG, RequestGate};
use hoard_core::http::{
    HttpClient, HttpError, HttpRequest, HttpResponse, OpenResponse, StreamTimeouts,
};
use hoard_core::libraries::HoardCore;
use hoard_core::query::{
    MistakeKind, QueryEditingError, QueryEditor, QueryState, Suggestion, SuggestionKind, TextSpan,
    TextUnits,
};
use hoard_core::secrets::MemorySecretStore;
use hoard_core::shell::Place;

mod support;
use support::scratch::Scratch;
use support::{Counting, Harness, count};

/// A core whose bundled library is `harness`, and an editor of it.
async fn editor(harness: &Harness, dir: &Scratch, units: TextUnits) -> Arc<QueryEditor> {
    counted_editor(harness, dir, units).await.0
}

/// As [`editor`], with the requests the core sends.
async fn counted_editor(
    harness: &Harness,
    dir: &Scratch,
    units: TextUnits,
) -> (Arc<QueryEditor>, Arc<Mutex<Vec<String>>>) {
    let (store, tcp) = (dir.path().join("device"), harness.tcp());
    let bundled = Counting::new(&harness.socket);
    let requests = bundled.requests.clone();
    let core = tokio::task::spawn_blocking(move || {
        HoardCore::new(
            tcp,
            Arc::new(MemorySecretStore::new()),
            store.to_string_lossy().into_owned(),
            Some(Arc::new(bundled) as _),
            None,
        )
        .expect("a core starts")
    })
    .await
    .unwrap();
    (core.query_editor(units), requests)
}

/// The bundled library's client, counting the reads of the fields list and failing them
/// while told to.
struct Tap {
    inner: Arc<dyn HttpClient>,
    fail_fields: AtomicBool,
    fields_reads: AtomicUsize,
    /// The gate the next read of the fields waits at, once its answer is back.
    hold_next: std::sync::Mutex<Option<Arc<RequestGate>>>,
}

impl Tap {
    fn new(harness: &Harness) -> Arc<Tap> {
        Arc::new(Tap {
            inner: support::local(&harness.socket),
            fail_fields: AtomicBool::new(false),
            fields_reads: AtomicUsize::new(0),
            hold_next: std::sync::Mutex::default(),
        })
    }

    /// Holds the next read of the fields after the server has answered it, until the
    /// gate is released.
    fn hold_next_answer(&self) -> Arc<RequestGate> {
        let gate = RequestGate::new();
        *self.hold_next.lock().unwrap() = Some(gate.clone());
        gate
    }

    fn reads(&self) -> usize {
        self.fields_reads.load(Ordering::SeqCst)
    }
}

#[async_trait::async_trait]
impl HttpClient for Tap {
    async fn send(
        &self,
        request: HttpRequest,
        timeout: Duration,
    ) -> Result<HttpResponse, HttpError> {
        if request.url.ends_with("/api/fields") {
            self.fields_reads.fetch_add(1, Ordering::SeqCst);
            if self.fail_fields.load(Ordering::SeqCst) {
                return Err(HttpError::Connect {
                    detail: "refused".into(),
                });
            }
        }
        let held = request
            .url
            .ends_with("/api/fields")
            .then(|| self.hold_next.lock().unwrap().take())
            .flatten();
        let answer = self.inner.send(request, timeout).await;
        if let Some(gate) = held {
            gate.pass().await;
        }
        answer
    }

    async fn open(
        &self,
        request: HttpRequest,
        timeouts: StreamTimeouts,
    ) -> Result<OpenResponse, HttpError> {
        self.inner.open(request, timeouts).await
    }
}

/// An editor of a core whose bundled library is `harness` through `tap`.
async fn tapped_editor(harness: &Harness, dir: &Scratch, tap: &Arc<Tap>) -> Arc<QueryEditor> {
    tapped(harness, dir, tap).await.1
}

async fn tapped(
    harness: &Harness,
    dir: &Scratch,
    tap: &Arc<Tap>,
) -> (Arc<HoardCore>, Arc<QueryEditor>) {
    let (store, tcp, tap) = (dir.path().join("device"), harness.tcp(), tap.clone());
    let core = tokio::task::spawn_blocking(move || {
        HoardCore::new(
            tcp,
            Arc::new(MemorySecretStore::new()),
            store.to_string_lossy().into_owned(),
            Some(tap as _),
            None,
        )
        .expect("a core starts")
    })
    .await
    .unwrap();
    let editor = core.query_editor(TextUnits::Utf8);
    (core, editor)
}

/// Suggests until a suggestion reads no fields: the library's stream is connected, and
/// what was read is kept.
async fn kept(editor: &QueryEditor, tap: &Tap) {
    let deadline = tokio::time::Instant::now() + HANG;
    loop {
        let before = tap.reads();
        editor.suggest("ra".into(), 2, 8).await.unwrap();
        if tap.reads() == before {
            return;
        }
        assert!(
            tokio::time::Instant::now() < deadline,
            "the fields were never kept"
        );
        #[allow(
            clippy::disallowed_methods,
            reason = "a poll: nothing announces that the stream connected; the deadline above bounds it"
        )]
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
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
async fn a_long_text_is_asked_for_and_answers_none_when_the_library_refuses_it() {
    let harness = Harness::start().await;
    let dir = Scratch::new();
    let (editor, requests) = counted_editor(&harness, &dir, TextUnits::Utf8).await;
    let asked = || count(&requests, "GET /API/TAGS/SUGGESTIONS");

    let long = "x".repeat(129);
    assert_eq!(editor.suggest_tags(long.clone(), 8).await.unwrap(), []);
    assert_eq!(asked(), 1);
    assert_eq!(editor.suggest(long, 129, 8).await.unwrap(), []);
    assert_eq!(asked(), 2);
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
    // The editor keeps the fields while the stream is connected, and drops them when the
    // notice arrives: suggest until it has.
    let deadline = tokio::time::Instant::now() + HANG;
    let found = loop {
        let found = editor.suggest("RA".into(), 2, 8).await.unwrap();
        if shown(&found).contains(&"rarity") {
            break found;
        }
        assert!(
            tokio::time::Instant::now() < deadline,
            "the new key never came: {found:?}"
        );
        #[allow(
            clippy::disallowed_methods,
            reason = "a poll: nothing announces that the notice reached the editor; the deadline above bounds it"
        )]
        tokio::time::sleep(Duration::from_millis(10)).await;
    };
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
async fn tags_and_built_in_keys_are_answered_when_the_fields_cannot_be_read() {
    let harness = Harness::start().await;
    let (dir, owner) = (Scratch::new(), harness.owner());
    make(&owner, "raccoon", None).await;
    owner
        .define_field(NewField {
            key: "rarity".into(),
            name: "Rarity".into(),
            r#type: FieldType::Text,
            choices: Vec::new(),
        })
        .await
        .unwrap();
    let tap = Tap::new(&harness);
    tap.fail_fields.store(true, Ordering::SeqCst);
    let editor = tapped_editor(&harness, &dir, &tap).await;

    let found = editor.suggest("ra".into(), 2, 8).await.unwrap();
    assert_eq!(shown(&found), ["raccoon", "rating"]);
    assert!(tap.reads() >= 1);
    // A failure is not kept: the next read has the custom key.
    tap.fail_fields.store(false, Ordering::SeqCst);
    let found = editor.suggest("ra".into(), 2, 8).await.unwrap();
    assert_eq!(shown(&found), ["raccoon", "rating", "rarity"]);
}

#[tokio::test]
async fn the_fields_are_kept_while_the_stream_is_connected_and_dropped_when_they_change() {
    let harness = Harness::start().await;
    let (dir, owner) = (Scratch::new(), harness.owner());
    let tap = Tap::new(&harness);
    let editor = tapped_editor(&harness, &dir, &tap).await;
    kept(&editor, &tap).await;
    let reads = tap.reads();
    editor.suggest("ra".into(), 2, 8).await.unwrap();
    editor.suggest("ra".into(), 2, 8).await.unwrap();
    assert_eq!(tap.reads(), reads, "a suggestion read the fields again");

    owner
        .define_field(NewField {
            key: "rarity".into(),
            name: "Rarity".into(),
            r#type: FieldType::Text,
            choices: Vec::new(),
        })
        .await
        .unwrap();
    // The notice comes over the stream: the suggestion that has it has the key.
    let deadline = tokio::time::Instant::now() + HANG;
    loop {
        let found = editor.suggest("ra".into(), 2, 8).await.unwrap();
        if shown(&found).contains(&"rarity") {
            break;
        }
        assert!(
            tokio::time::Instant::now() < deadline,
            "the new key never came: {found:?}"
        );
        #[allow(
            clippy::disallowed_methods,
            reason = "a poll: nothing announces that the notice reached the editor; the deadline above bounds it"
        )]
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert_eq!(tap.reads(), reads + 1);
    kept(&editor, &tap).await;
}

/// Waits until `grid`, on the stream the editor shares, has met a `fields_changed`, which
/// the editor's own subscription then holds too.
async fn noticed(grid: &GridModel) {
    let deadline = tokio::time::Instant::now() + HANG;
    while !grid.state().may_have_changed {
        assert!(
            tokio::time::Instant::now() < deadline,
            "the notice never came"
        );
        #[allow(
            clippy::disallowed_methods,
            reason = "a poll: nothing announces that the notice reached the stream; the deadline above bounds it"
        )]
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    grid.reload();
}

/// A core paired as an admin of its own, and its client.
async fn another_device(harness: &Harness) -> (Arc<HoardCore>, ApiClient) {
    let dir = Scratch::new();
    let (store, tcp) = (dir.path().join("device"), harness.tcp());
    let core = tokio::task::spawn_blocking(move || {
        HoardCore::new(
            tcp,
            Arc::new(MemorySecretStore::new()),
            store.to_string_lossy().into_owned(),
            None,
            None,
        )
        .expect("a core starts")
    })
    .await
    .unwrap();
    let link = harness
        .owner()
        .invite(hoard_api::InviteRequest {
            name: "Ada".into(),
            role: hoard_api::Role::Admin,
        })
        .await
        .unwrap()
        .link;
    core.pair(link, "Phone".into()).await.unwrap();
    let client = core.active_client().unwrap();
    // The directory lives as long as the test.
    std::mem::forget(dir);
    (core, client)
}

fn field(key: &str) -> NewField {
    NewField {
        key: key.into(),
        name: key.to_uppercase(),
        r#type: FieldType::Text,
        choices: Vec::new(),
    }
}

#[tokio::test]
async fn a_slow_answer_read_before_a_change_does_not_overwrite_the_list_read_after_it() {
    let harness = Harness::start().await;
    let dir = Scratch::new();
    // Another device defines the fields: this device's own changes reload its grids.
    let (_other, owner) = another_device(&harness).await;
    let tap = Tap::new(&harness);
    let (core, editor) = tapped(&harness, &dir, &tap).await;
    // A grid on the same stream says when a notice has reached it, and so the editor.
    let grid = core.grid(Place::All, 0, TextUnits::Utf8).unwrap();
    kept(&editor, &tap).await;
    // Empty library: the grid is Empty, and has taken its share of the stream.
    let deadline = tokio::time::Instant::now() + HANG;
    while matches!(grid.state().status, hoard_core::grid::GridStatus::Loading) {
        assert!(
            tokio::time::Instant::now() < deadline,
            "the grid never read"
        );
        #[allow(
            clippy::disallowed_methods,
            reason = "a poll: nothing announces the grid's state; the deadline above bounds it"
        )]
        tokio::time::sleep(Duration::from_millis(10)).await;
    }

    owner.define_field(field("rarity")).await.unwrap();
    noticed(&grid).await;
    // A grid made now reads the fields, `rarity` among them, before the read is held;
    // it too tells of the next notice.
    let later = core.grid(Place::All, 0, TextUnits::Utf8).unwrap();
    let deadline = tokio::time::Instant::now() + HANG;
    while !later.state().sortable.iter().any(|f| f.key == "rarity") {
        assert!(tokio::time::Instant::now() < deadline, "no fields read");
        #[allow(
            clippy::disallowed_methods,
            reason = "a poll: nothing announces the grid's state; the deadline above bounds it"
        )]
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    // The first suggestion after the notice reads the list, and its answer, which has
    // `rarity` and not what comes next, is held.
    let gate = tap.hold_next_answer();
    let slow = {
        let editor = editor.clone();
        tokio::spawn(async move { editor.suggest("ra".into(), 2, 8).await })
    };
    gate.reached(1).await;

    owner.define_field(field("rapid")).await.unwrap();
    noticed(&later).await;
    // The suggestion after the second notice reads the list, with both, and keeps it.
    let found = editor.suggest("ra".into(), 2, 8).await.unwrap();
    assert!(shown(&found).contains(&"rapid"), "{found:?}");
    let reads = tap.reads();

    gate.release();
    slow.await.unwrap().unwrap();
    let found = editor.suggest("ra".into(), 2, 8).await.unwrap();
    assert_eq!(tap.reads(), reads, "the kept list was dropped");
    assert!(
        shown(&found).contains(&"rapid"),
        "the old answer overwrote the list: {found:?}"
    );
}

#[tokio::test]
async fn a_switch_of_library_closes_the_stream_the_editor_held_for_the_old_one() {
    let first = Harness::local_only(0).await;
    let second = Harness::start().await;
    let dir = Scratch::new();
    let (store, tcp) = (dir.path().join("device"), first.tcp());
    let bundled = Counting::new(&first.socket);
    let open = bundled.open.clone();
    let core = tokio::task::spawn_blocking(move || {
        HoardCore::new(
            tcp,
            Arc::new(MemorySecretStore::new()),
            store.to_string_lossy().into_owned(),
            Some(Arc::new(bundled) as _),
            None,
        )
        .expect("a core starts")
    })
    .await
    .unwrap();
    let editor = core.query_editor(TextUnits::Utf8);
    // A key suggestion makes the editor hold the library's stream.
    editor.suggest("ra".into(), 2, 8).await.unwrap();
    wait_until("the stream opened", || open.load(Ordering::SeqCst) == 1).await;

    let link = second.owner().device_code().await.unwrap().link;
    core.pair(link, "Phone".into()).await.unwrap();
    wait_until("the first library's stream closed", || {
        open.load(Ordering::SeqCst) == 0
    })
    .await;
    first.stop().await;
    second.stop().await;
}

async fn wait_until(what: &str, done: impl Fn() -> bool) {
    let deadline = tokio::time::Instant::now() + HANG;
    while !done() {
        assert!(tokio::time::Instant::now() < deadline, "{what} never came");
        #[allow(
            clippy::disallowed_methods,
            reason = "a poll: nothing announces it; the deadline above bounds it"
        )]
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

#[tokio::test]
async fn the_fields_are_read_again_after_the_stream_dropped() {
    let mut harness = Harness::start().await;
    let dir = Scratch::new();
    let tap = Tap::new(&harness);
    let editor = tapped_editor(&harness, &dir, &tap).await;
    kept(&editor, &tap).await;
    let reads = tap.reads();

    // While the server is away the stream is lost, and the editor drops its list at the
    // connection state alone: no `reset` can come before the server is back, so the read
    // of the fields that follows (every attempt is counted, a failed one too) is the
    // connection state's doing.
    harness.pause().await;
    let deadline = tokio::time::Instant::now() + HANG;
    while tap.reads() == reads {
        let _ = editor.suggest("ra".into(), 2, 8).await;
        assert!(
            tokio::time::Instant::now() < deadline,
            "the fields were never read again"
        );
        #[allow(
            clippy::disallowed_methods,
            reason = "a poll: nothing announces that the editor met the lost connection; the deadline above bounds it"
        )]
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    harness.resume().await;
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
    // Inside an escape, up to the cursor all the same: half an escape is not left.
    let text = r#""r\"b"#;
    let found = editor.suggest(text.into(), 3, 8).await.unwrap();
    assert_eq!(shown(&found), ["red panda"]);
    assert_eq!(found[0].replaces, span(0, 3));
    assert_eq!(applied(text, &found[0]), "\"red panda\"\"b");
}
