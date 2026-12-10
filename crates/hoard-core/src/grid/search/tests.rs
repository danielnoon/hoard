use hoard_api::MistakeReason;

use super::*;

fn mistake(start: u32, end: u32) -> QueryMistake {
    QueryMistake {
        start,
        end,
        reason: MistakeReason::UnknownKey,
        unfinished: false,
    }
}

fn spans(mapped: Mapped) -> Vec<(u32, u32)> {
    match mapped {
        Mapped::Typed(list) => list.iter().map(|m| (m.start, m.end)).collect(),
        Mapped::Saved => panic!("saved"),
    }
}

#[test]
fn a_smart_collections_query_and_the_typed_one_are_one_query_in_parentheses() {
    let composed = compose("cats", "red");
    assert_eq!(composed.q, "(cats) (red)");
    // A blank typed text adds nothing.
    let blank = compose("cats", "  ");
    assert_eq!(blank.q, "cats");
    assert_eq!(map_back(&blank, &[mistake(0, 4)]), Mapped::Saved);
}

#[test]
fn a_mistake_inside_the_typed_part_moves_back_by_what_comes_before_it() {
    let composed = compose("cats", "red nokey:x");
    // `(cats) (` is 8 bytes.
    assert_eq!(&composed.q[12..19], "nokey:x");
    assert_eq!(spans(map_back(&composed, &[mistake(12, 19)])), [(4, 11)]);
    // Missing something at the very end of the typed text, before the closing one.
    let end = composed.q.len() as u32 - 1;
    assert_eq!(spans(map_back(&composed, &[mistake(end, end)])), [(11, 11)]);
    // A quote left open runs through the closing parenthesis.
    let open = compose("cats", "\"red");
    let length = open.q.len() as u32;
    assert_eq!(spans(map_back(&open, &[mistake(8, length)])), [(0, 4)]);
}

#[test]
fn a_mistake_inside_the_saved_part_is_the_collections_own() {
    let composed = compose("cats", "red");
    assert_eq!(map_back(&composed, &[mistake(1, 5)]), Mapped::Saved);
    // Even with one in the typed part beside it.
    assert_eq!(
        map_back(&composed, &[mistake(8, 11), mistake(1, 5)]),
        Mapped::Saved
    );
}

#[test]
fn a_mistake_across_both_spans_the_whole_typed_text() {
    let composed = compose("cats", "red x");
    assert_eq!(spans(map_back(&composed, &[mistake(2, 12)])), [(0, 5)]);
    assert_eq!(spans(map_back(&composed, &[mistake(0, 3)])), [(0, 5)]);
}

#[test]
fn mistakes_come_back_in_the_typed_texts_units() {
    let composed = compose("cats", "é nokey:x");
    // `é` is two bytes: the key starts at byte 3 of the typed text.
    let start = 8 + 3;
    let check = refusal(
        TextUnits::Chars,
        "é nokey:x",
        Some(&composed),
        &[mistake(start, start + 7)],
    )
    .unwrap()
    .unwrap();
    assert_eq!(check.state, QueryState::Wrong);
    assert_eq!(
        (check.mistakes[0].span.start, check.mistakes[0].span.end),
        (2, 9)
    );
    assert_eq!(
        refusal(TextUnits::Utf8, "x", Some(&composed), &[mistake(1, 3)]),
        Some(Err(GridFailure::SavedQueryWrong))
    );
    assert!(refusal(TextUnits::Utf8, "x", None, &[]).is_none());
}

#[test]
fn a_query_over_the_servers_bound_is_wrong_over_the_whole_typed_text() {
    let check = too_long(TextUnits::Utf16, "ab😀");
    assert_eq!(check.state, QueryState::Wrong);
    assert_eq!(check.mistakes.len(), 1);
    assert_eq!(check.mistakes[0].reason, MistakeKind::TooLong);
    assert!(!check.mistakes[0].unfinished);
    assert_eq!((check.mistakes[0].span.start, check.mistakes[0].span.end), (0, 4));
}

fn search(text: &str) -> Option<GridSearch> {
    Some(GridSearch {
        text: text.into(),
        everywhere: false,
    })
}

#[test]
fn a_search_is_counted_and_an_answer_to_an_older_one_is_dropped() {
    let mut data = Data::new(Place::Inbox, None);
    data.set_search(search("red"), TextUnits::Utf8).unwrap();
    let first = data.begin_search_read().unwrap();
    data.set_search(search("blue"), TextUnits::Utf8).unwrap();
    let second = data.begin_search_read().unwrap();
    assert!(second.seq > first.seq);
    let wrong = QueryCheck {
        state: QueryState::Wrong,
        mistakes: vec![],
    };
    data.search_answered(first.seq, SearchOutcome::Check(wrong.clone()));
    assert_eq!(data.state.search.as_ref().unwrap().check.state, QueryState::Good);
    data.search_answered(
        first.seq,
        SearchOutcome::Failed(GridFailure::NoAnswer),
    );
    assert_eq!(data.failure, None);
    data.search_answered(second.seq, SearchOutcome::Check(wrong));
    assert_eq!(data.state.search.as_ref().unwrap().check.state, QueryState::Wrong);
    // A text that is not good starts no read, and drops the one that is out.
    data.set_search(search("\"red"), TextUnits::Utf8).unwrap();
    assert!(data.begin_search_read().is_none());
    data.search_answered(
        second.seq,
        SearchOutcome::Failed(GridFailure::NoAnswer),
    );
    assert_eq!(data.failure, None);
    // Ending the search drops one that is out.
    data.set_search(search("red"), TextUnits::Utf8).unwrap();
    let third = data.begin_search_read().unwrap();
    data.set_search(None, TextUnits::Utf8).unwrap();
    data.search_answered(
        third.seq,
        SearchOutcome::Failed(GridFailure::NoAnswer),
    );
    assert_eq!(data.failure, None);
    assert!(data.state.search.is_none());
}

#[test]
fn the_trash_offers_no_search_and_a_place_with_no_switch_searches_everywhere() {
    let mut trash = Data::new(Place::Trash, None);
    assert!(!trash.state.searchable);
    assert_eq!(
        trash.set_search(search("x"), TextUnits::Utf8),
        Err(GridError::SearchNotOffered)
    );
    assert_eq!(trash.set_search(None, TextUnits::Utf8), Ok(()));
    for place in [Place::All, Place::Collections, Place::Tags] {
        let mut data = Data::new(place, None);
        assert!(!data.state.scoped_search);
        data.set_search(search("x"), TextUnits::Utf8).unwrap();
        assert!(data.state.search.as_ref().unwrap().everywhere);
    }
    let mut tag = Data::new(Place::Tag { id: 1 }, None);
    assert!(tag.state.scoped_search);
    tag.set_search(search("x"), TextUnits::Utf8).unwrap();
    assert!(!tag.state.search.as_ref().unwrap().everywhere);
}
