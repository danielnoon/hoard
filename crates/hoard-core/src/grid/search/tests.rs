use hoard_api::MistakeReason;

use super::*;
use crate::grid::records::{GridOrder, GridStatus, RecentSearch};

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
    assert_eq!(
        (check.mistakes[0].span.start, check.mistakes[0].span.end),
        (0, 4)
    );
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
    assert_eq!(
        data.state.search.as_ref().unwrap().check.state,
        QueryState::Good
    );
    data.search_answered(first.seq, SearchOutcome::Failed(GridFailure::NoAnswer));
    assert_eq!(data.failure, None);
    data.search_answered(second.seq, SearchOutcome::Check(wrong));
    assert_eq!(
        data.state.search.as_ref().unwrap().check.state,
        QueryState::Wrong
    );
    // A text that is not good starts no read, and drops the one that is out.
    data.set_search(search("\"red"), TextUnits::Utf8).unwrap();
    assert!(data.begin_search_read().is_none());
    data.search_answered(second.seq, SearchOutcome::Failed(GridFailure::NoAnswer));
    assert_eq!(data.failure, None);
    // Ending the search drops one that is out.
    data.set_search(search("red"), TextUnits::Utf8).unwrap();
    let third = data.begin_search_read().unwrap();
    data.set_search(None, TextUnits::Utf8).unwrap();
    data.search_answered(third.seq, SearchOutcome::Failed(GridFailure::NoAnswer));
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

fn found(job: &SearchJob, total: u64) -> SearchOutcome {
    SearchOutcome::Found(
        SearchRead {
            q: job.text.clone(),
            scope: SearchScope::All,
            scoped: job.scoped,
            sort: job.sort.clone(),
        },
        Answer {
            total,
            until: Some(9),
            tiles: vec![],
            orders: Some(("added:desc".into(), "added:desc".into())),
            unseen: None,
            query: None,
        },
    )
}

fn by(key: &str) -> Sort {
    Sort::Field {
        key: key.into(),
        descending: false,
    }
}

#[test]
fn a_reload_reads_the_search_whose_first_read_failed_not_an_older_ones_generation() {
    let mut data = Data::new(Place::Inbox, None);
    data.set_search(search("title:a"), TextUnits::Utf8).unwrap();
    let a = data.begin_search_read().unwrap();
    data.search_answered(a.seq, found(&a, 0));
    // The installed search is read again as a generation.
    let generation = data.generation;
    assert!(data.reload().is_none());
    assert_eq!(data.generation, generation + 1);

    data.set_search(search("title:b"), TextUnits::Utf8).unwrap();
    let b = data.begin_search_read().unwrap();
    data.search_answered(b.seq, SearchOutcome::Failed(GridFailure::NoAnswer));
    let generation = data.generation;
    let again = data.reload().expect("the search is read again");
    assert_eq!(again.text, "title:b");
    assert!(again.seq > b.seq);
    assert_eq!(data.generation, generation);
    assert_eq!(data.failure, None);
    // While its first read is out, a reload reads it again too.
    assert_eq!(data.reload().unwrap().text, "title:b");
}

#[test]
fn each_generation_reads_in_the_order_it_was_installed_with() {
    let mut data = Data::new(Place::Inbox, None);
    data.set_search(search("title:a"), TextUnits::Utf8).unwrap();
    let a = data.begin_search_read().unwrap();
    data.search_answered(a.seq, found(&a, 500));
    let added = data.read_sort();
    // A new order set while a newer read is out changes nothing being read.
    data.search_order = Some(by("title"));
    let b = data.begin_search_read().unwrap();
    assert_eq!(b.sort, by("title"));
    assert_eq!(data.read_sort(), added);
    // Nor with a text that is not good.
    data.set_search(search("\"a"), TextUnits::Utf8).unwrap();
    data.search_order = Some(by("rating"));
    assert!(data.begin_search_read().is_none());
    assert_eq!(data.read_sort(), added);
    // The new read installs its own.
    data.set_search(search("title:b"), TextUnits::Utf8).unwrap();
    let c = data.begin_search_read().unwrap();
    assert_eq!(c.sort, by("rating"));
    data.search_answered(c.seq, found(&c, 500));
    assert_eq!(data.read_sort(), Some(by("rating")));
}

#[test]
fn a_blank_saved_query_leaves_the_typed_text_alone() {
    for saved in ["", "  "] {
        let composed = compose(saved, "title:x");
        assert_eq!(composed.q, "title:x");
        // A mistake at the very start is the typed text's.
        assert_eq!(spans(map_back(&composed, &[mistake(0, 5)])), [(0, 5)]);
        assert_eq!(spans(map_back(&composed, &[mistake(0, 0)])), [(0, 0)]);
    }
}

#[test]
fn a_notice_while_the_first_read_is_out_is_met_when_it_installs() {
    let mine = 7;
    let all = [hoard_api::Place::All];
    let setup = || {
        let mut data = Data::new(Place::Inbox, None);
        data.set_search(search("title:a"), TextUnits::Utf8).unwrap();
        let job = data.begin_search_read().unwrap();
        (data, job)
    };
    // Another's: it may have changed.
    let (mut data, job) = setup();
    data.note_during_search(&all, Some(mine + 1), mine);
    data.search_answered(job.seq, found(&job, 0));
    assert!(data.state.may_have_changed);
    // This device's: the installed search is read once more.
    let (mut data, job) = setup();
    data.note_during_search(&all, Some(mine), mine);
    data.note_during_search(&all, Some(mine), mine);
    data.search_answered(job.seq, found(&job, 0));
    let installed = data.generation;
    assert!(!data.state.may_have_changed);
    assert_eq!(data.after_install, AfterInstall::default());
    assert!(data.reload().is_none());
    assert_eq!(data.generation, installed + 1);
    // One that touches nothing, or came with no read out, changes nothing.
    let (mut data, job) = setup();
    data.note_during_search(&[hoard_api::Place::Trash], Some(mine), mine);
    data.search_answered(job.seq, found(&job, 0));
    assert!(!data.state.may_have_changed);
    data.note_during_search(&all, Some(mine + 1), mine);
    assert_eq!(data.after_install, AfterInstall::default());
}

#[test]
fn a_reload_with_a_text_that_is_not_good_reads_the_generation_on_screen_and_starts_no_search() {
    let mut data = Data::new(Place::Inbox, None);
    data.set_search(search("title:a"), TextUnits::Utf8).unwrap();
    let a = data.begin_search_read().unwrap();
    data.search_answered(a.seq, found(&a, 0));
    data.set_search(search("\"a"), TextUnits::Utf8).unwrap();
    assert!(data.begin_search_read().is_none());
    data.state.may_have_changed = true;
    let generation = data.generation;
    assert!(data.reload().is_none());
    assert_eq!(data.generation, generation + 1);
    assert!(!data.state.may_have_changed);
    assert!(data.reading.is_some());
    assert_eq!(data.read_sort(), Some(a.sort.clone()));
}

#[test]
fn nesting_too_deep_is_never_the_saved_parts() {
    let deep = |start, end| QueryMistake {
        start,
        end,
        reason: MistakeReason::TooDeep,
        unfinished: false,
    };
    let composed = compose("cats", "red x");
    assert_eq!(spans(map_back(&composed, &[deep(1, 5)])), [(0, 5)]);
    assert_eq!(spans(map_back(&composed, &[deep(9, 12)])), [(0, 5)]);
}

#[test]
fn installing_keeps_what_the_place_and_fields_told_so_the_status_follows_the_answer() {
    let mut data = Data::new(Place::Collection { id: 1 }, None);
    data.state.collection_kind = Some(ShellCollectionKind::Regular);
    data.info = Step::Done;
    data.fields = Step::Done;
    data.children.learned = true;
    data.children.total = Some(0);
    data.items.learned = true;
    data.items.total = Some(5);
    data.derive();
    assert_eq!(data.state.status, GridStatus::Ready);
    data.set_search(search("title:none"), TextUnits::Utf8)
        .unwrap();
    let job = data.begin_search_read().unwrap();
    data.search_answered(job.seq, found(&job, 0));
    data.derive();
    assert_eq!((data.info, data.fields), (Step::Done, Step::Done));
    assert_eq!(
        data.state.status,
        GridStatus::Empty {
            kind: super::super::records::EmptyKind::NoMatches { scoped: true }
        }
    );
    assert!(data.plan().is_empty());
    // And ending it keeps them too.
    data.set_search(None, TextUnits::Utf8).unwrap();
    assert_eq!((data.info, data.fields), (Step::Done, Step::Done));
}

#[test]
fn what_a_search_read_of_a_collection_is_kept_with_the_place() {
    let mut data = Data::new(Place::Collection { id: 1 }, None);
    data.learn_collection(ShellCollectionKind::Smart, Some("cats".into()));
    assert_eq!(data.state.collection_kind, Some(ShellCollectionKind::Smart));
    assert_eq!(data.saved_query.as_deref(), Some("cats"));
    assert!(!data.has_children);
}

fn answer_of(data: &mut Data) -> (SearchAnswer, bool) {
    data.derive();
    let view = data.state.search.as_ref().unwrap();
    (view.answer, view.results_shown)
}

#[test]
fn the_answer_follows_a_search_from_its_text_to_its_results() {
    let mut data = Data::new(Place::Inbox, None);
    // A text that is not good is not read.
    data.set_search(search("\"red"), TextUnits::Utf8).unwrap();
    assert!(data.begin_search_read().is_none());
    assert_eq!(answer_of(&mut data), (SearchAnswer::Unread, false));
    // A good one is out, then shown.
    data.set_search(search("red"), TextUnits::Utf8).unwrap();
    let first = data.begin_search_read().unwrap();
    assert_eq!(answer_of(&mut data), (SearchAnswer::Reading, false));
    data.search_answered(first.seq, found(&first, 2));
    assert_eq!(answer_of(&mut data), (SearchAnswer::Results, true));
    // A new text: reading, with the earlier results still shown.
    data.set_search(search("blue"), TextUnits::Utf8).unwrap();
    assert_eq!(answer_of(&mut data), (SearchAnswer::Reading, true));
    let second = data.begin_search_read().unwrap();
    assert_eq!(answer_of(&mut data), (SearchAnswer::Reading, true));
    // Breaking the text leaves the results of the last good one.
    data.set_search(search("\"blue"), TextUnits::Utf8).unwrap();
    assert!(data.begin_search_read().is_none());
    assert_eq!(answer_of(&mut data), (SearchAnswer::Unread, true));
    data.set_search(search("blue"), TextUnits::Utf8).unwrap();
    let third = data.begin_search_read().unwrap();
    data.search_answered(second.seq, found(&second, 1));
    assert_eq!(answer_of(&mut data), (SearchAnswer::Reading, true));
    data.search_answered(third.seq, found(&third, 1));
    assert_eq!(answer_of(&mut data), (SearchAnswer::Results, true));
    data.set_search(None, TextUnits::Utf8).unwrap();
    assert!(data.state.search.is_none());
}

#[test]
fn a_refusal_and_a_failure_are_answers_and_a_new_text_clears_them() {
    let mut data = Data::new(Place::Inbox, None);
    data.set_search(search("red"), TextUnits::Utf8).unwrap();
    let job = data.begin_search_read().unwrap();
    let wrong = QueryCheck {
        state: QueryState::Wrong,
        mistakes: vec![],
    };
    data.search_answered(job.seq, SearchOutcome::Check(wrong));
    assert_eq!(answer_of(&mut data), (SearchAnswer::Refused, false));
    data.set_search(search("blue"), TextUnits::Utf8).unwrap();
    let job = data.begin_search_read().unwrap();
    assert_eq!(answer_of(&mut data), (SearchAnswer::Reading, false));
    data.search_answered(job.seq, SearchOutcome::Failed(GridFailure::NoAnswer));
    assert_eq!(answer_of(&mut data), (SearchAnswer::Failed, false));
    assert!(matches!(data.state.status, GridStatus::Failed { .. }));
}

#[test]
fn a_failure_of_the_places_own_read_leaves_the_search_reading_and_it_still_installs() {
    let mut data = Data::new(Place::Inbox, None);
    data.set_search(search("red"), TextUnits::Utf8).unwrap();
    let job = data.begin_search_read().unwrap();
    data.failure = Some(GridFailure::NoAnswer);
    assert_eq!(answer_of(&mut data), (SearchAnswer::Reading, false));
    data.search_answered(job.seq, found(&job, 3));
    assert_eq!(answer_of(&mut data), (SearchAnswer::Results, true));
    assert_eq!(data.failure, None);
}

#[test]
fn leaving_a_search_over_a_place_that_may_have_changed_still_reads_everything_at_a_new_order() {
    let mut data = Data::new(Place::Inbox, None);
    data.fields = Step::Done;
    data.state.may_have_changed = true;
    data.set_search(search("title:a"), TextUnits::Utf8).unwrap();
    let job = data.begin_search_read().unwrap();
    data.search_answered(job.seq, found(&job, 0));
    data.set_search(None, TextUnits::Utf8).unwrap();
    assert!(!data.state.may_have_changed);
    data.install_order(GridOrder::Random { seed: 1 });
    assert_eq!(data.fields, Step::Todo);
}

#[test]
fn a_search_kept_is_since_refused_only_while_it_is_the_one_set_and_not_good() {
    let recent = RecentSearch {
        text: "title:a".into(),
        place: Place::Inbox,
        everywhere: false,
    };
    let mut data = Data::new(Place::Inbox, None);
    assert!(!data.search_since_refused(&recent));
    data.set_search(search("title:a"), TextUnits::Utf8).unwrap();
    let job = data.begin_search_read().unwrap();
    assert!(!data.search_since_refused(&recent));
    let wrong = refusal(TextUnits::Utf8, "title:a", None, &[mistake(0, 5)])
        .unwrap()
        .unwrap();
    data.search_answered(job.seq, SearchOutcome::Check(wrong));
    assert!(data.search_since_refused(&recent));
    data.set_search(search("title:b"), TextUnits::Utf8).unwrap();
    assert!(!data.search_since_refused(&recent));
}
