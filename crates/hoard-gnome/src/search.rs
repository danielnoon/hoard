//! Search, with no widgets: the rule for the keys typed in the grid, the mistake to mark
//! and its reason in words, when the scope switch shows, and what the row above the grid
//! says (docs/design/gnome-screens.md, Search).

use std::time::Duration;

use gtk::gdk;
use hoard_core::grid::GridState;
use hoard_core::query::{Mistake, MistakeKind, QueryCheck, QueryState, TextSpan};
use hoard_core::shell::Place;

use crate::grid::order;
use crate::navigation::path_parts;
use crate::strings;

/// How wide the window is, as the breakpoints say.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Width {
    /// Over 700 sp.
    Wide,
    /// 500 to 700 sp.
    Medium,
    /// Under 500 sp.
    Narrow,
}

/// The pause after the last key before the grid follows the text.
pub const DELAY: Duration = Duration::from_millis(150);

/// The character a key typed in the grid enters into the search, if it is one: a
/// printable character, not Space, with no Ctrl, Alt or Super (Shift is allowed).
pub fn typed_char(key: gdk::Key, state: gdk::ModifierType) -> Option<char> {
    if state.intersects(
        gdk::ModifierType::CONTROL_MASK
            | gdk::ModifierType::ALT_MASK
            | gdk::ModifierType::SUPER_MASK,
    ) {
        return None;
    }
    key.to_unicode()
        .filter(|c| !c.is_control() && !c.is_whitespace())
}

/// Whether a key typed anywhere in the window starts a search: a page stands in the
/// grid's place, neither the viewer nor a dialog is open, and the focus is not on
/// something that takes the text itself.
pub fn typing_starts(grid_shown: bool, viewer: bool, dialog: bool, focus_takes_text: bool) -> bool {
    !(grid_shown || viewer || dialog || focus_takes_text)
}

/// The mistake to mark: the first by span start whose `unfinished` is false. None while
/// the check is Good or only Incomplete.
pub fn shown_mistake(check: &QueryCheck) -> Option<Mistake> {
    check
        .mistakes
        .iter()
        .filter(|mistake| !mistake.unfinished)
        .min_by_key(|mistake| mistake.span.start)
        .copied()
}

/// The byte range of `text` to underline for `span` (chars). An empty span underlines
/// the char before it, or the first char when it is at the start; none for empty text.
/// Clamped to the text.
pub fn underline_range(text: &str, span: TextSpan) -> Option<(u32, u32)> {
    let chars = text.chars().count();
    if chars == 0 {
        return None;
    }
    let start = (span.start as usize).min(chars);
    let end = (span.end as usize).min(chars).max(start);
    let (start, end) = if start == end {
        if start > 0 {
            (start - 1, start)
        } else {
            (0, 1)
        }
    } else {
        (start, end)
    };
    let byte = |chars_in: usize| {
        text.char_indices()
            .nth(chars_in)
            .map_or(text.len(), |(at, _)| at) as u32
    };
    Some((byte(start), byte(end)))
}

/// The text of `span` in `text` (chars), clamped.
pub fn span_text(text: &str, span: TextSpan) -> String {
    let start = span.start as usize;
    let length = (span.end as usize).saturating_sub(start);
    text.chars().skip(start).take(length).collect()
}

/// A mistake's reason in words; `span_text` is the text of its span as typed.
pub fn reason_in_words(kind: MistakeKind, span_text: &str) -> String {
    match kind {
        MistakeKind::UnterminatedString => strings::mistake_unterminated_string().to_owned(),
        MistakeKind::MissingOperand => strings::mistake_missing_operand().to_owned(),
        MistakeKind::MissingKey => strings::mistake_missing_key().to_owned(),
        MistakeKind::MissingValue => strings::mistake_missing_value().to_owned(),
        MistakeKind::UnclosedGroup => strings::mistake_unclosed_group().to_owned(),
        MistakeKind::UnexpectedCloseParen => strings::mistake_unexpected_close_paren().to_owned(),
        MistakeKind::TooDeep => strings::mistake_too_deep().to_owned(),
        MistakeKind::UnknownKey => strings::mistake_unknown_key(span_text),
        MistakeKind::NoSuchTag => strings::mistake_no_such_tag(span_text),
        MistakeKind::NoSuchCollection => strings::mistake_no_such_collection(span_text),
        MistakeKind::SmartCollection => strings::mistake_smart_collection(span_text),
        MistakeKind::NoSuchUser => strings::mistake_no_such_user(span_text),
        MistakeKind::NoSuchChoice => strings::mistake_no_such_choice(span_text),
        MistakeKind::NotAValue => strings::mistake_not_a_value().to_owned(),
        MistakeKind::OperatorNotAllowed => strings::mistake_operator_not_allowed().to_owned(),
        MistakeKind::ListNotAllowed => strings::mistake_list_not_allowed().to_owned(),
        MistakeKind::EmptyNotAllowed => strings::mistake_empty_not_allowed().to_owned(),
        MistakeKind::TooLong => strings::mistake_too_long().to_owned(),
        MistakeKind::Other => strings::mistake_other().to_owned(),
    }
}

/// Whether the scope switch shows: a search with text is set on a grid whose place has a
/// scope (`state.scoped_search`).
pub fn scope_shown(state: &GridState) -> bool {
    state.scoped_search
        && state
            .search
            .as_ref()
            .is_some_and(|search| !search.text.is_empty())
}

/// What the row above a search's grid says.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ResultLine {
    /// "38 results", the dimmed suffix (none under 700 sp, or in a place with no
    /// scope), the order at the end.
    Count {
        count: String,
        suffix: Option<String>,
        order: Option<&'static str>,
    },
    /// A wrong query: its reason; the order at the end.
    Mistake {
        reason: String,
        order: Option<&'static str>,
    },
    /// Nothing known yet (no count): the row is blank but for the order.
    Blank { order: Option<&'static str> },
}

/// The dimmed words after the count: where the search looked.
fn suffix(state: &GridState, everywhere: bool) -> Option<String> {
    if !state.scoped_search {
        return None;
    }
    if everywhere {
        return Some(strings::search_everywhere_suffix().to_owned());
    }
    if state.place == Place::Inbox {
        return Some(strings::search_in_inbox().to_owned());
    }
    let name = state.name.as_deref()?;
    let parts = path_parts(state.place, Some(name), &state.path);
    // A tag's path starts at the Tags root, which "in" leaves out.
    let root = usize::from(matches!(state.place, Place::Tag { .. }));
    let path: Vec<_> = parts
        .iter()
        .skip(root)
        .map(|part| part.name.as_str())
        .collect();
    Some(strings::search_in_place(&path.join(" › ")))
}

/// The row's line for `state`, whose `search` is set. The suffix is: for a search not
/// widened in a scoped place, "in " and the place's path, or "in the Inbox"; for one
/// widened from a scoped place, "everywhere"; none in a place with no scope and none
/// unless `width` is Wide. A Wrong check gives Mistake; an Incomplete one, or a count
/// not yet known, gives Count of the last count if `item_count` is known, else Blank.
pub fn result_line(state: &GridState, width: Width) -> ResultLine {
    let order = order::order_line(state);
    let Some(search) = &state.search else {
        return ResultLine::Blank { order };
    };
    if search.check.state == QueryState::Wrong
        && let Some(mistake) = shown_mistake(&search.check)
    {
        let wrong = span_text(&search.text, mistake.span);
        return ResultLine::Mistake {
            reason: reason_in_words(mistake.reason, &wrong),
            order,
        };
    }
    match state.item_count {
        Some(count) => ResultLine::Count {
            count: strings::search_results(count),
            suffix: if width == Width::Wide {
                suffix(state, search.everywhere)
            } else {
                None
            },
            order,
        },
        None => ResultLine::Blank { order },
    }
}

/// What a change of the entry's text does.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TextChange {
    /// No search shown and text typed: start one.
    Start,
    /// A search shown and text still there: set it after `DELAY`.
    Update,
    /// A search shown and the text emptied: go Back.
    End,
    /// No search and no text.
    Nothing,
}

/// What the entry's `text` does, `shown` being whether the grid shown has a search set.
pub fn text_change(shown: bool, text: &str) -> TextChange {
    match (shown, text.is_empty()) {
        (false, false) => TextChange::Start,
        (true, false) => TextChange::Update,
        (true, true) => TextChange::End,
        (false, true) => TextChange::Nothing,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use hoard_core::grid::{GridOrder, PathStep};
    use hoard_core::grid::{GridStatus, SearchAnswer, SearchView};
    use hoard_core::shell::ShellCollectionKind;

    fn span(start: u32, end: u32) -> TextSpan {
        TextSpan { start, end }
    }

    fn mistake(start: u32, end: u32, reason: MistakeKind, unfinished: bool) -> Mistake {
        Mistake {
            span: span(start, end),
            reason,
            unfinished,
        }
    }

    fn check(mistakes: Vec<Mistake>) -> QueryCheck {
        let state = if mistakes.iter().any(|m| !m.unfinished) {
            QueryState::Wrong
        } else if mistakes.is_empty() {
            QueryState::Good
        } else {
            QueryState::Incomplete
        };
        QueryCheck { state, mistakes }
    }

    fn none() -> gdk::ModifierType {
        gdk::ModifierType::empty()
    }

    #[test]
    fn a_printable_key_is_typed_with_or_without_shift() {
        assert_eq!(typed_char(gdk::Key::a, none()), Some('a'));
        assert_eq!(
            typed_char(gdk::Key::A, gdk::ModifierType::SHIFT_MASK),
            Some('A')
        );
        assert_eq!(typed_char(gdk::Key::_7, none()), Some('7'));
    }

    #[test]
    fn space_control_keys_and_chords_are_not_typed() {
        assert_eq!(typed_char(gdk::Key::space, none()), None);
        assert_eq!(
            typed_char(gdk::Key::a, gdk::ModifierType::CONTROL_MASK),
            None
        );
        assert_eq!(typed_char(gdk::Key::a, gdk::ModifierType::ALT_MASK), None);
        assert_eq!(typed_char(gdk::Key::a, gdk::ModifierType::SUPER_MASK), None);
        assert_eq!(typed_char(gdk::Key::F1, none()), None);
        assert_eq!(typed_char(gdk::Key::Return, none()), None);
        assert_eq!(typed_char(gdk::Key::Escape, none()), None);
    }

    #[test]
    fn typing_starts_a_search_only_on_a_page_with_nothing_over_it() {
        assert!(typing_starts(false, false, false, false));
        assert!(!typing_starts(true, false, false, false));
        assert!(!typing_starts(false, true, false, false));
        assert!(!typing_starts(false, false, true, false));
        assert!(!typing_starts(false, false, false, true));
    }

    #[test]
    fn the_mistake_shown_is_the_first_wrong_one() {
        assert_eq!(shown_mistake(&check(vec![])), None);
        let unfinished = mistake(3, 3, MistakeKind::MissingValue, true);
        assert_eq!(shown_mistake(&check(vec![unfinished])), None);
        let wrong = mistake(5, 9, MistakeKind::UnknownKey, false);
        assert_eq!(shown_mistake(&check(vec![unfinished, wrong])), Some(wrong));
        let earlier = mistake(1, 2, MistakeKind::NoSuchTag, false);
        assert_eq!(shown_mistake(&check(vec![wrong, earlier])), Some(earlier));
    }

    #[test]
    fn a_span_is_underlined_in_bytes() {
        assert_eq!(underline_range("rating:x", span(7, 8)), Some((7, 8)));
        // Two chars of two bytes each come before the span.
        assert_eq!(underline_range("éé ab", span(3, 5)), Some((5, 7)));
        // An empty span underlines the char before it.
        assert_eq!(underline_range("ab:", span(3, 3)), Some((2, 3)));
        assert_eq!(underline_range("éb", span(1, 1)), Some((0, 2)));
        // At the start, the first char.
        assert_eq!(underline_range("ab", span(0, 0)), Some((0, 1)));
        // Past the end is clamped.
        assert_eq!(underline_range("ab", span(1, 40)), Some((1, 2)));
        assert_eq!(underline_range("ab", span(30, 40)), Some((1, 2)));
        assert_eq!(underline_range("", span(0, 3)), None);
    }

    #[test]
    fn the_text_of_a_span_is_clamped() {
        assert_eq!(span_text("éa raiting:3", span(3, 10)), "raiting");
        assert_eq!(span_text("abc", span(2, 90)), "c");
        assert_eq!(span_text("abc", span(9, 90)), "");
    }

    #[test]
    fn every_mistake_has_its_reason() {
        use MistakeKind::*;
        for kind in [
            UnterminatedString,
            MissingOperand,
            MissingKey,
            MissingValue,
            UnclosedGroup,
            UnexpectedCloseParen,
            TooDeep,
            UnknownKey,
            NoSuchTag,
            NoSuchCollection,
            SmartCollection,
            NoSuchUser,
            NoSuchChoice,
            NotAValue,
            OperatorNotAllowed,
            ListNotAllowed,
            EmptyNotAllowed,
            TooLong,
            Other,
        ] {
            assert!(!reason_in_words(kind, "x").is_empty(), "{kind:?}");
        }
        assert_eq!(
            reason_in_words(UnknownKey, "raiting"),
            "No field is called “raiting”"
        );
        assert_eq!(reason_in_words(NotAValue, "x"), "Invalid value");
    }

    fn state(place: Place, search: Option<(&str, bool, QueryCheck)>) -> GridState {
        GridState {
            place,
            name: None,
            path: vec![],
            collection_kind: Some(ShellCollectionKind::Regular),
            children_count: None,
            item_count: None,
            status: GridStatus::Ready,
            order: None,
            default_order: None,
            sortable: vec![],
            own_order: false,
            trashed_order: false,
            may_have_changed: false,
            refreshing: false,
            tiles_version: 0,
            searchable: true,
            scoped_search: !matches!(place, Place::All | Place::Tags),
            search: search.map(|(text, everywhere, check)| SearchView {
                text: text.to_owned(),
                everywhere,
                check,
                answer: SearchAnswer::Results,
                results_shown: true,
            }),
            selection: None,
            unseen: false,
        }
    }

    fn anatomy(everywhere: bool) -> GridState {
        let mut state = state(
            Place::Collection { id: 3 },
            Some(("hand", everywhere, check(vec![]))),
        );
        state.name = Some("Anatomy".to_owned());
        state.path = vec![PathStep {
            id: 2,
            name: "Reference".to_owned(),
        }];
        state.item_count = Some(38);
        state.order = Some(GridOrder::Field {
            key: "added".to_owned(),
            descending: true,
        });
        state.sortable = vec![hoard_core::grid::SortField {
            key: "added".to_owned(),
            name: None,
            kind: hoard_core::grid::SortKind::Date,
        }];
        state
    }

    #[test]
    fn the_scope_shows_for_a_scoped_place_with_text() {
        let good = || check(vec![]);
        assert!(scope_shown(&state(
            Place::Inbox,
            Some(("a", false, good()))
        )));
        assert!(!scope_shown(&state(Place::All, Some(("a", false, good())))));
        assert!(!scope_shown(&state(
            Place::Tag { id: 1 },
            Some(("", false, good()))
        )));
        assert!(!scope_shown(&state(Place::Inbox, None)));
    }

    #[test]
    fn a_scoped_search_says_its_place_when_wide() {
        assert_eq!(
            result_line(&anatomy(false), Width::Wide),
            ResultLine::Count {
                count: "38 results".to_owned(),
                suffix: Some("in Reference › Anatomy".to_owned()),
                order: Some("Newest first"),
            }
        );
    }

    #[test]
    fn a_tags_suffix_leaves_out_the_tags_root() {
        let mut tag = state(Place::Tag { id: 5 }, Some(("a", false, check(vec![]))));
        tag.name = Some("sketch".to_owned());
        tag.path = vec![PathStep {
            id: 4,
            name: "anatomy".to_owned(),
        }];
        tag.item_count = Some(2);
        let ResultLine::Count { suffix, .. } = result_line(&tag, Width::Wide) else {
            panic!("a count");
        };
        assert_eq!(suffix.as_deref(), Some("in anatomy › sketch"));
    }

    #[test]
    fn the_suffix_is_only_over_700_sp() {
        let ResultLine::Count { suffix, .. } = result_line(&anatomy(false), Width::Medium) else {
            panic!("a count");
        };
        assert_eq!(suffix, None);
    }

    #[test]
    fn the_inbox_a_widened_search_and_all_have_their_suffixes() {
        let good = || check(vec![]);
        let mut inbox = state(Place::Inbox, Some(("a", false, good())));
        inbox.item_count = Some(1);
        assert_eq!(
            result_line(&inbox, Width::Wide),
            ResultLine::Count {
                count: "1 result".to_owned(),
                suffix: Some("in the Inbox".to_owned()),
                order: None,
            }
        );
        let ResultLine::Count { suffix, .. } = result_line(&anatomy(true), Width::Wide) else {
            panic!("a count");
        };
        assert_eq!(suffix.as_deref(), Some("everywhere"));
        let mut all = state(Place::All, Some(("a", true, good())));
        all.item_count = Some(5);
        let ResultLine::Count { suffix, .. } = result_line(&all, Width::Wide) else {
            panic!("a count");
        };
        assert_eq!(suffix, None);
    }

    #[test]
    fn a_wrong_query_gives_its_reason() {
        let mut wrong = anatomy(false);
        wrong.search = Some(SearchView {
            text: "raiting:3".to_owned(),
            everywhere: false,
            check: check(vec![mistake(0, 7, MistakeKind::UnknownKey, false)]),
            answer: SearchAnswer::Unread,
            results_shown: true,
        });
        assert_eq!(
            result_line(&wrong, Width::Wide),
            ResultLine::Mistake {
                reason: "No field is called “raiting”".to_owned(),
                order: Some("Newest first"),
            }
        );
    }

    #[test]
    fn an_incomplete_query_keeps_the_count_and_none_known_is_blank() {
        let mut incomplete = anatomy(false);
        incomplete.search = Some(SearchView {
            text: "rating:".to_owned(),
            everywhere: false,
            check: check(vec![mistake(7, 7, MistakeKind::MissingValue, true)]),
            answer: SearchAnswer::Unread,
            results_shown: true,
        });
        assert!(matches!(
            result_line(&incomplete, Width::Wide),
            ResultLine::Count { .. }
        ));
        incomplete.item_count = None;
        assert_eq!(
            result_line(&incomplete, Width::Wide),
            ResultLine::Blank {
                order: Some("Newest first")
            }
        );
    }

    #[test]
    fn the_text_decides_what_a_change_does() {
        assert_eq!(text_change(false, "a"), TextChange::Start);
        assert_eq!(text_change(true, "ab"), TextChange::Update);
        assert_eq!(text_change(true, ""), TextChange::End);
        assert_eq!(text_change(false, ""), TextChange::Nothing);
    }
}
