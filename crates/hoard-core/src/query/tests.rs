use hoard_api::{MistakeReason, QueryMistake};

use super::*;
use crate::libraries::tests::{
    OLD, OLD_DEVICE, OTHER, core_in, dir_with_libraries, does_other_work, hold,
};
use crate::secrets::MemorySecretStore;

/// The check an editor of `units` makes.
fn editor(units: TextUnits) -> Checker {
    Checker(units)
}

struct Checker(TextUnits);

impl Checker {
    fn check(&self, text: String) -> QueryCheck {
        check(self.0, &text)
    }

    fn check_answer(&self, text: &str, mistakes: &[QueryMistake]) -> QueryCheck {
        check_answer(self.0, text, mistakes)
    }
}

fn kinds(check: &QueryCheck) -> Vec<(MistakeKind, u32, u32, bool)> {
    check
        .mistakes
        .iter()
        .map(|m| (m.reason, m.span.start, m.span.end, m.unfinished))
        .collect()
}

#[test]
fn a_finished_query_is_good_an_unfinished_one_incomplete_and_a_wrong_one_wrong() {
    let editor = editor(TextUnits::Utf8);
    let good = editor.check("cat -dog (rating:>=4 or kind:video)".into());
    assert_eq!(good.state, QueryState::Good);
    assert!(good.mistakes.is_empty());

    for text in ["cat or", "\"red pa", "(cat", "rating:"] {
        let check = editor.check(text.into());
        assert_eq!(check.state, QueryState::Incomplete, "{text:?}");
        assert!(check.mistakes.iter().all(|m| m.unfinished), "{text:?}");
    }
    for text in ["or cat", ")", ":x", "k: v"] {
        let check = editor.check(text.into());
        assert_eq!(check.state, QueryState::Wrong, "{text:?}");
    }
    assert_eq!(
        kinds(&editor.check("cat or".into())),
        [(MistakeKind::MissingOperand, 6, 6, true)]
    );
    assert_eq!(
        kinds(&editor.check(")".into())),
        [(MistakeKind::UnexpectedCloseParen, 0, 1, false)]
    );
    assert_eq!(
        kinds(&editor.check(":x".into())),
        [(MistakeKind::MissingKey, 0, 0, false)]
    );
    assert_eq!(
        kinds(&editor.check("k: v".into())),
        [(MistakeKind::MissingValue, 2, 2, false),]
    );
}

#[test]
fn a_wrong_mistake_and_an_unfinished_one_make_the_query_wrong() {
    let editor = editor(TextUnits::Utf8);
    let check = editor.check(") (cat".into());
    assert_eq!(check.state, QueryState::Wrong);
    assert!(check.mistakes.iter().any(|m| m.unfinished));
    assert!(check.mistakes.iter().any(|m| !m.unfinished));
}

#[test]
fn spans_are_in_the_units_the_editor_was_made_for() {
    // `é` is 2 bytes and 1 unit; `🐼` is 4 bytes, 2 UTF-16 units and 1 character.
    let text = "é🐼 (a";
    for (units, open) in [
        (TextUnits::Utf8, 7),
        (TextUnits::Utf16, 4),
        (TextUnits::Chars, 3),
    ] {
        let check = editor(units).check(text.into());
        assert_eq!(
            kinds(&check),
            [(MistakeKind::UnclosedGroup, open, open + 1, true)],
            "{units:?}"
        );
    }
}

#[test]
fn a_position_inside_a_character_moves_back_to_its_start_and_one_past_the_end_is_the_end() {
    let text = "é🐼a";
    // (units, position, byte offset)
    let cases = [
        (TextUnits::Utf8, 0, 0),
        (TextUnits::Utf8, 1, 0),
        (TextUnits::Utf8, 2, 2),
        (TextUnits::Utf8, 3, 2),
        (TextUnits::Utf8, 5, 2),
        (TextUnits::Utf8, 6, 6),
        (TextUnits::Utf8, 7, 7),
        (TextUnits::Utf8, 99, 7),
        (TextUnits::Utf16, 1, 2),
        (TextUnits::Utf16, 2, 2),
        (TextUnits::Utf16, 3, 6),
        (TextUnits::Utf16, 4, 7),
        (TextUnits::Utf16, 5, 7),
        (TextUnits::Chars, 1, 2),
        (TextUnits::Chars, 2, 6),
        (TextUnits::Chars, 3, 7),
        (TextUnits::Chars, 4, 7),
    ];
    for (units, position, byte) in cases {
        assert_eq!(units.byte_at(text, position), byte, "{units:?} {position}");
    }
    // And back: a byte inside a character counts up to its start.
    assert_eq!(TextUnits::Utf16.position_of(text, 6), 3);
    assert_eq!(TextUnits::Utf16.position_of(text, 4), 1);
    assert_eq!(TextUnits::Chars.position_of(text, 7), 3);
    assert_eq!(TextUnits::Utf8.position_of(text, 99), 7);
}

#[test]
fn a_searchs_mistakes_convert_to_the_same_form_and_an_unknown_reason_is_other() {
    let editor = editor(TextUnits::Utf16);
    let text = "🐼 nosuchtag";
    let mistake = |start, end, reason, unfinished| QueryMistake {
        start,
        end,
        reason,
        unfinished,
    };
    let check = editor.check_answer(
        text,
        &[
            mistake(5, 14, MistakeReason::NoSuchTag, false),
            mistake(14, 14, MistakeReason::Unknown, false),
        ],
    );
    assert_eq!(check.state, QueryState::Wrong);
    assert_eq!(
        kinds(&check),
        [
            (MistakeKind::NoSuchTag, 3, 12, false),
            (MistakeKind::Other, 12, 12, false)
        ]
    );
    let unfinished = editor.check_answer("a", &[mistake(1, 1, MistakeReason::MissingValue, true)]);
    assert_eq!(unfinished.state, QueryState::Incomplete);
    assert_eq!(editor.check_answer("a", &[]).state, QueryState::Good);
}

#[test]
fn a_tag_is_quoted_when_the_language_needs_it_or_the_typed_word_was() {
    assert_eq!(tag_text("panda", false), "panda");
    assert_eq!(tag_text("saber (fate)", false), "\"saber (fate)\"");
    assert_eq!(tag_text("panda", true), "\"panda\"");
    assert_eq!(tag_text("say \"hi\"", false), r#""say \"hi\"""#);
}

/// The lock is held while the active library is asked for, which may wait for the secret
/// store or a save.
#[tokio::test]
async fn waiting_for_the_fields_list_holds_up_none_of_the_cores_other_work() {
    let dir = dir_with_libraries("fields");
    let core = core_in(&dir, Arc::new(MemorySecretStore::new()));
    let editor = core.query_editor(TextUnits::Utf8);
    let (runtime, shared) = core.parts();
    let (hold, mut holding) = hold();
    let fields = editor.fields.clone();
    let holder = std::thread::spawn(move || {
        let _held = fields.lock().unwrap();
        hold.pass();
    });
    holding.reached().await;

    let key = (OLD.to_owned(), OLD_DEVICE);
    let (fields, of) = (editor.fields.clone(), key.clone());
    let kept = runtime.run(async move { keep_fields(&fields, &of, 1, &[]) });
    does_other_work(&core).await;

    let (fields, on) = (editor.fields.clone(), runtime.clone());
    let client = ApiClient::local(Arc::new(crate::http::testing::MemoryHttpClient::new()));
    let read = runtime.run(async move { kept_fields(&fields, &on, &shared, &key, &client) });
    does_other_work(&core).await;

    // The follower drops the list as another library becomes the active one.
    core.switch(OTHER.to_owned()).unwrap();
    does_other_work(&core).await;

    holding.release();
    holder.join().unwrap();
    kept.await.unwrap();
    read.await.unwrap();
}
