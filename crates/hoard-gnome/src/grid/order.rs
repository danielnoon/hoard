//! What the View Options popover offers of a grid's order and what choosing one sets,
//! with no GTK (docs/design/gnome-screens.md, View options).

use hoard_core::grid::{GridOrder, GridState, SortField, SortKind};
use hoard_core::shell::Place;

use crate::strings;

/// The target of the sort that is Collection Order.
const COLLECTION: &str = "collection";
/// The target of the sort that is Random.
const RANDOM: &str = "random";
/// The target of the sort that is Date Trashed.
const TRASHED: &str = "trashed";
/// What a field's target starts with: the prefix keeps a custom key such as `random` apart
/// from Random.
const FIELD: &str = "field:";

/// What a sort's action target names.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Target {
    Trashed,
    Collection,
    Random,
    Field(String),
}

/// The action target of `order`.
pub fn target(order: &GridOrder) -> String {
    match order {
        GridOrder::Collection => COLLECTION.to_owned(),
        GridOrder::Random { .. } => RANDOM.to_owned(),
        GridOrder::Field { key, .. } => format!("{FIELD}{key}"),
        GridOrder::Trashed { .. } => TRASHED.to_owned(),
    }
}

/// The sort a target names, none for text that is no target.
pub fn parse_target(text: &str) -> Option<Target> {
    match text {
        TRASHED => Some(Target::Trashed),
        COLLECTION => Some(Target::Collection),
        RANDOM => Some(Target::Random),
        _ => text
            .strip_prefix(FIELD)
            .map(|key| Target::Field(key.to_owned())),
    }
}

/// Whether a place has an order to choose: All, the Inbox, a collection, a tag and the
/// Trash.
pub fn offers_orders(place: Place) -> bool {
    matches!(
        place,
        Place::All | Place::Inbox | Place::Collection { .. } | Place::Tag { .. } | Place::Trash
    )
}

/// The words of the two directions, the descending one's then the ascending one's.
pub fn words(kind: SortKind) -> (&'static str, &'static str) {
    match kind {
        SortKind::Date => (
            strings::direction_newest_first(),
            strings::direction_oldest_first(),
        ),
        SortKind::Text => (strings::direction_z_to_a(), strings::direction_a_to_z()),
        SortKind::Number => (
            strings::direction_highest_first(),
            strings::direction_lowest_first(),
        ),
        SortKind::Size => (
            strings::direction_largest_first(),
            strings::direction_smallest_first(),
        ),
        _ => (
            strings::direction_descending(),
            strings::direction_ascending(),
        ),
    }
}

/// The direction in force in sentence case, for the end of a search's row: "Newest first"
/// for the added date descending, "Random" for a random order; none with no order.
pub fn order_line(state: &GridState) -> Option<&'static str> {
    let (kind, descending) = match in_force(state)? {
        GridOrder::Field { key, descending } => (
            field_of(state, key).map_or(SortKind::Other, |field| field.kind),
            *descending,
        ),
        GridOrder::Trashed { descending } => (SortKind::Date, *descending),
        GridOrder::Random { .. } => return Some(strings::order_line_random()),
        GridOrder::Collection => return None,
    };
    Some(match (kind, descending) {
        (SortKind::Date, true) => strings::order_line_newest_first(),
        (SortKind::Date, false) => strings::order_line_oldest_first(),
        (SortKind::Text, true) => strings::order_line_z_to_a(),
        (SortKind::Text, false) => strings::order_line_a_to_z(),
        (SortKind::Number, true) => strings::order_line_highest_first(),
        (SortKind::Number, false) => strings::order_line_lowest_first(),
        (SortKind::Size, true) => strings::order_line_largest_first(),
        (SortKind::Size, false) => strings::order_line_smallest_first(),
        (_, true) => strings::order_line_descending(),
        (_, false) => strings::order_line_ascending(),
    })
}

/// The starting direction of a field chosen anew: descending for a date, a number and a
/// size, ascending for the rest.
pub fn first_descending(kind: SortKind) -> bool {
    matches!(kind, SortKind::Date | SortKind::Number | SortKind::Size)
}

/// The name of a sort field: the catalog's for a built-in key, else the custom field's
/// name, else its key.
pub fn sort_name(field: &SortField) -> String {
    let built_in = match field.key.as_str() {
        "title" => Some(strings::sort_title()),
        "description" => Some(strings::sort_description()),
        "artist" => Some(strings::sort_artist()),
        "album" => Some(strings::sort_album()),
        "source" => Some(strings::sort_source()),
        "rating" => Some(strings::sort_rating()),
        "date" => Some(strings::sort_date()),
        "added" => Some(strings::sort_added()),
        "added_by" => Some(strings::sort_added_by()),
        "changed" => Some(strings::sort_changed()),
        "changed_by" => Some(strings::sort_changed_by()),
        "kind" => Some(strings::sort_kind()),
        "type" => Some(strings::sort_type()),
        "size" => Some(strings::sort_size()),
        "width" => Some(strings::sort_width()),
        "height" => Some(strings::sort_height()),
        "duration" => Some(strings::sort_duration()),
        "pages" => Some(strings::sort_pages()),
        _ => None,
    };
    built_in
        .map(str::to_owned)
        .or_else(|| field.name.clone())
        .unwrap_or_else(|| field.key.clone())
}

/// One choice of the sort list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SortRow {
    pub target: String,
    pub name: String,
}

/// What stands in the direction's place.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DirectionRow {
    None,
    /// The two directions, worded for the field, and which is in force. The descending
    /// item is listed first, but for text, which lists A to Z first.
    Pair {
        descending: &'static str,
        ascending: &'static str,
        ascending_first: bool,
        chosen_descending: bool,
    },
    ShuffleAgain,
}

/// What the popover offers of the order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Options {
    pub sorts: Vec<SortRow>,
    /// The target of the order in force, if the list has it.
    pub chosen: Option<String>,
    pub direction: DirectionRow,
}

/// The order in force: the grid's, else its place's default.
fn in_force(state: &GridState) -> Option<&GridOrder> {
    state.order.as_ref().or(state.default_order.as_ref())
}

/// The sortable field whose key is `key`, ignoring ASCII case.
fn field_of<'a>(state: &'a GridState, key: &str) -> Option<&'a SortField> {
    state
        .sortable
        .iter()
        .find(|field| field.key.eq_ignore_ascii_case(key))
}

/// The options of `state`; none (Tile Size alone) at a place with no order to choose and
/// before the grid knows its order.
pub fn options(state: &GridState) -> Option<Options> {
    if !offers_orders(state.place) {
        return None;
    }
    let order = in_force(state)?;
    let mut sorts = Vec::new();
    if state.trashed_order {
        sorts.push(SortRow {
            target: TRASHED.to_owned(),
            name: strings::sort_trashed().to_owned(),
        });
    }
    if state.own_order {
        sorts.push(SortRow {
            target: COLLECTION.to_owned(),
            name: strings::sort_collection().to_owned(),
        });
    }
    sorts.extend(state.sortable.iter().map(|field| SortRow {
        target: format!("{FIELD}{}", field.key),
        name: sort_name(field),
    }));
    sorts.push(SortRow {
        target: RANDOM.to_owned(),
        name: strings::sort_random().to_owned(),
    });
    let chosen = match order {
        GridOrder::Field { key, .. } => {
            field_of(state, key).map(|field| format!("{FIELD}{}", field.key))
        }
        other => Some(target(other)),
    };
    let pair = |kind, descending| {
        let (desc, asc) = words(kind);
        DirectionRow::Pair {
            descending: desc,
            ascending: asc,
            ascending_first: kind == SortKind::Text,
            chosen_descending: descending,
        }
    };
    let direction = match order {
        GridOrder::Field { key, descending } => pair(
            field_of(state, key).map_or(SortKind::Other, |field| field.kind),
            *descending,
        ),
        GridOrder::Trashed { descending } => pair(SortKind::Date, *descending),
        GridOrder::Random { .. } => DirectionRow::ShuffleAgain,
        GridOrder::Collection => DirectionRow::None,
    };
    Some(Options {
        sorts,
        chosen,
        direction,
    })
}

/// The order to set when `target` is chosen, none when it is the order in force. `seed`
/// draws a new random seed.
pub fn choose(state: &GridState, target: &Target, seed: impl FnOnce() -> u32) -> Option<GridOrder> {
    let order = in_force(state);
    match target {
        Target::Trashed => (!matches!(order, Some(GridOrder::Trashed { .. })))
            .then_some(GridOrder::Trashed { descending: true }),
        Target::Collection => {
            (!matches!(order, Some(GridOrder::Collection))).then_some(GridOrder::Collection)
        }
        Target::Random => (!matches!(order, Some(GridOrder::Random { .. })))
            .then(|| GridOrder::Random { seed: seed() }),
        Target::Field(key) => {
            if let Some(GridOrder::Field { key: now, .. }) = order
                && now.eq_ignore_ascii_case(key)
            {
                return None;
            }
            let kind = field_of(state, key).map_or(SortKind::Other, |field| field.kind);
            Some(GridOrder::Field {
                key: key.clone(),
                descending: first_descending(kind),
            })
        }
    }
}

/// The order in force with `descending`; none when it is that already or has no
/// direction.
pub fn with_direction(state: &GridState, descending: bool) -> Option<GridOrder> {
    match in_force(state)? {
        GridOrder::Field {
            key,
            descending: now,
        } if *now != descending => Some(GridOrder::Field {
            key: key.clone(),
            descending,
        }),
        GridOrder::Trashed { descending: now } if *now != descending => {
            Some(GridOrder::Trashed { descending })
        }
        _ => None,
    }
}

/// A seed that is not `old`, drawn with `draw`.
pub fn new_seed(old: Option<u32>, mut draw: impl FnMut() -> u32) -> u32 {
    loop {
        let seed = draw();
        if Some(seed) != old {
            return seed;
        }
    }
}

/// The seed of the random order in force.
pub fn seed_in_force(state: &GridState) -> Option<u32> {
    match in_force(state)? {
        GridOrder::Random { seed } => Some(*seed),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use hoard_core::grid::GridStatus;
    use hoard_core::shell::ShellCollectionKind;

    fn field(key: &str, kind: SortKind) -> SortField {
        SortField {
            key: key.to_owned(),
            name: None,
            kind,
        }
    }

    /// The core's `sortable`: the 18 built-in keys, then a custom number field.
    fn sortable() -> Vec<SortField> {
        let mut fields: Vec<_> = hoard_api::BUILT_IN_KEYS
            .iter()
            .map(|key| {
                field(
                    key,
                    match *key {
                        "title" | "description" | "artist" | "album" | "source" | "type" => {
                            SortKind::Text
                        }
                        "rating" | "width" | "height" | "pages" => SortKind::Number,
                        "date" | "added" | "changed" => SortKind::Date,
                        "size" => SortKind::Size,
                        "duration" => SortKind::Duration,
                        _ => SortKind::Other,
                    },
                )
            })
            .collect();
        fields.push(SortField {
            key: "mood".to_owned(),
            name: Some("Mood".to_owned()),
            kind: SortKind::Number,
        });
        fields
    }

    fn state(place: Place, order: Option<GridOrder>) -> GridState {
        GridState {
            place,
            name: None,
            path: vec![],
            collection_kind: Some(ShellCollectionKind::Regular),
            children_count: None,
            item_count: None,
            status: GridStatus::Loading,
            order,
            default_order: None,
            sortable: sortable(),
            own_order: false,
            trashed_order: false,
            may_have_changed: false,
            refreshing: false,
            tiles_version: 0,
            searchable: true,
            scoped_search: false,
            search: None,
            selection: None,
            unseen: false,
        }
    }

    fn by(key: &str, descending: bool) -> GridOrder {
        GridOrder::Field {
            key: key.to_owned(),
            descending,
        }
    }

    #[test]
    fn all_lists_the_sortable_fields_in_the_cores_order_then_random() {
        let state = state(Place::All, Some(by("added", true)));
        let options = options(&state).unwrap();
        let targets: Vec<_> = options
            .sorts
            .iter()
            .map(|row| row.target.as_str())
            .collect();
        let mut expected: Vec<String> = hoard_api::BUILT_IN_KEYS
            .iter()
            .map(|key| format!("field:{key}"))
            .collect();
        expected.push("field:mood".to_owned());
        expected.push("random".to_owned());
        assert_eq!(targets, expected);
        assert_eq!(options.sorts[0].name, "Title");
        assert_eq!(options.sorts[7].name, "Date Added");
        assert_eq!(options.sorts[18].name, "Mood");
        assert_eq!(options.chosen.as_deref(), Some("field:added"));
        assert_eq!(
            options.direction,
            DirectionRow::Pair {
                descending: "Newest First",
                ascending: "Oldest First",
                ascending_first: false,
                chosen_descending: true,
            }
        );
    }

    #[test]
    fn a_regular_collection_lists_its_own_order_first() {
        let mut state = state(Place::Collection { id: 3 }, None);
        state.own_order = true;
        state.default_order = Some(GridOrder::Collection);
        let options = options(&state).unwrap();
        assert_eq!(options.sorts[0].target, "collection");
        assert_eq!(options.sorts[0].name, "Collection Order");
        assert_eq!(options.sorts.len(), 21);
        assert_eq!(options.chosen.as_deref(), Some("collection"));
        assert_eq!(options.direction, DirectionRow::None);
    }

    fn trash(order: GridOrder) -> GridState {
        let mut state = state(Place::Trash, Some(order));
        state.trashed_order = true;
        state.default_order = Some(GridOrder::Trashed { descending: true });
        state
    }

    #[test]
    fn the_trash_lists_date_trashed_first_and_then_every_other_order() {
        let state = trash(GridOrder::Trashed { descending: true });
        let options = options(&state).unwrap();
        assert_eq!(options.sorts[0].target, "trashed");
        assert_eq!(options.sorts[0].name, "Date Trashed");
        // The sortable fields and Random after it.
        assert_eq!(options.sorts.len(), sortable().len() + 2);
        assert_eq!(options.sorts[1].target, "field:title");
        assert_eq!(options.chosen.as_deref(), Some("trashed"));
        assert_eq!(
            options.direction,
            DirectionRow::Pair {
                descending: "Newest First",
                ascending: "Oldest First",
                ascending_first: false,
                chosen_descending: true,
            }
        );
    }

    #[test]
    fn date_trashed_and_the_other_orders_are_chosen_and_come_back_from() {
        let newest = Some(GridOrder::Trashed { descending: true });
        let trashed = trash(GridOrder::Trashed { descending: false });
        assert_eq!(choose(&trashed, &Target::Trashed, || 1), None);
        assert_eq!(
            choose(&trashed, &Target::Field("title".into()), || 1),
            Some(by("title", false))
        );
        assert_eq!(
            choose(&trashed, &Target::Random, || 7),
            Some(GridOrder::Random { seed: 7 })
        );
        for other in [by("title", false), GridOrder::Random { seed: 7 }] {
            assert_eq!(choose(&trash(other), &Target::Trashed, || 1), newest);
        }
    }

    #[test]
    fn a_random_order_offers_shuffle_again_and_chooses_random() {
        let state = state(Place::Inbox, Some(GridOrder::Random { seed: 9 }));
        let options = options(&state).unwrap();
        assert_eq!(options.chosen.as_deref(), Some("random"));
        assert_eq!(options.direction, DirectionRow::ShuffleAgain);
        assert_eq!(seed_in_force(&state), Some(9));
    }

    #[test]
    fn a_key_matches_the_sortable_one_ignoring_case_and_none_when_it_is_not_there() {
        let state_ = state(Place::All, Some(by("Title", false)));
        let options_ = options(&state_).unwrap();
        assert_eq!(options_.chosen.as_deref(), Some("field:title"));
        let state_ = state(Place::All, Some(by("nothing", true)));
        let options_ = options(&state_).unwrap();
        assert_eq!(options_.chosen, None);
        assert_eq!(
            options_.direction,
            DirectionRow::Pair {
                descending: "Descending",
                ascending: "Ascending",
                ascending_first: false,
                chosen_descending: true,
            }
        );
    }

    #[test]
    fn a_custom_field_is_named_and_worded_by_its_kind() {
        let state = state(Place::Tag { id: 1 }, Some(by("mood", false)));
        let options = options(&state).unwrap();
        assert_eq!(options.chosen.as_deref(), Some("field:mood"));
        assert_eq!(
            options.direction,
            DirectionRow::Pair {
                descending: "Highest First",
                ascending: "Lowest First",
                ascending_first: false,
                chosen_descending: false,
            }
        );
        let unnamed = SortField {
            key: "odd".to_owned(),
            name: None,
            kind: SortKind::Other,
        };
        assert_eq!(sort_name(&unnamed), "odd");
    }

    #[test]
    fn no_order_known_or_a_place_without_orders_offers_none() {
        assert_eq!(options(&state(Place::All, None)), None);
        let state_ = state(Place::Tags, Some(by("title", false)));
        assert_eq!(options(&state_), None);
        for place in [
            Place::All,
            Place::Inbox,
            Place::Collection { id: 1 },
            Place::Tag { id: 1 },
            Place::Trash,
        ] {
            assert!(offers_orders(place));
        }
        for place in [Place::Tags, Place::Collections] {
            assert!(!offers_orders(place));
        }
    }

    #[test]
    fn every_built_in_key_has_its_own_name() {
        let mut names = Vec::new();
        for key in hoard_api::BUILT_IN_KEYS {
            let name = sort_name(&field(key, SortKind::Other));
            assert_ne!(name, *key, "{key} has no name");
            assert!(!names.contains(&name), "{name} is used twice");
            names.push(name);
        }
    }

    #[test]
    fn each_kind_has_its_words_and_its_starting_direction() {
        let expect = [
            (SortKind::Date, ("Newest First", "Oldest First"), true),
            (SortKind::Text, ("Z to A", "A to Z"), false),
            (SortKind::Number, ("Highest First", "Lowest First"), true),
            (SortKind::Size, ("Largest First", "Smallest First"), true),
            (SortKind::Url, ("Descending", "Ascending"), false),
            (SortKind::Choice, ("Descending", "Ascending"), false),
            (SortKind::YesNo, ("Descending", "Ascending"), false),
            (SortKind::User, ("Descending", "Ascending"), false),
            (SortKind::Kind, ("Descending", "Ascending"), false),
            (SortKind::Duration, ("Descending", "Ascending"), false),
            (SortKind::Other, ("Descending", "Ascending"), false),
        ];
        for (kind, pair, descending) in expect {
            assert_eq!(words(kind), pair, "{kind:?}");
            assert_eq!(first_descending(kind), descending, "{kind:?}");
        }
    }

    #[test]
    fn targets_round_trip_and_keep_a_custom_random_apart() {
        for order in [
            GridOrder::Collection,
            GridOrder::Random { seed: 4 },
            by("title", false),
            by("random", true),
            GridOrder::Trashed { descending: true },
        ] {
            let text = target(&order);
            let parsed = parse_target(&text).unwrap();
            assert_eq!(
                parsed,
                match order {
                    GridOrder::Collection => Target::Collection,
                    GridOrder::Random { .. } => Target::Random,
                    GridOrder::Field { key, .. } => Target::Field(key),
                    GridOrder::Trashed { .. } => Target::Trashed,
                }
            );
        }
        assert_eq!(parse_target(""), None);
        assert_eq!(parse_target("field"), None);
    }

    #[test]
    fn choosing_gives_the_order_to_set_and_nothing_for_the_one_in_force() {
        let state = state(Place::All, Some(by("added", true)));
        assert_eq!(choose(&state, &Target::Field("Added".into()), || 1), None);
        assert_eq!(
            choose(&state, &Target::Field("title".into()), || 1),
            Some(by("title", false))
        );
        assert_eq!(
            choose(&state, &Target::Field("date".into()), || 1),
            Some(by("date", true))
        );
        assert_eq!(
            choose(&state, &Target::Field("mood".into()), || 1),
            Some(by("mood", true))
        );
        assert_eq!(
            choose(&state, &Target::Random, || 77),
            Some(GridOrder::Random { seed: 77 })
        );
        assert_eq!(
            choose(&state, &Target::Collection, || 1),
            Some(GridOrder::Collection)
        );
        let random = super::tests::state(Place::All, Some(GridOrder::Random { seed: 5 }));
        assert_eq!(choose(&random, &Target::Random, || panic!("no draw")), None);
        let collection = super::tests::state(Place::All, Some(GridOrder::Collection));
        assert_eq!(choose(&collection, &Target::Collection, || 1), None);
    }

    #[test]
    fn the_order_line_words_the_direction_in_force() {
        let line = |order| order_line(&state(Place::All, order));
        assert_eq!(line(Some(by("added", true))), Some("Newest first"));
        assert_eq!(line(Some(by("title", false))), Some("A to Z"));
        assert_eq!(line(Some(by("rating", true))), Some("Highest first"));
        assert_eq!(line(Some(by("size", false))), Some("Smallest first"));
        assert_eq!(line(Some(by("duration", true))), Some("Descending"));
        assert_eq!(line(Some(GridOrder::Random { seed: 4 })), Some("Random"));
        assert_eq!(line(None), None);
    }

    #[test]
    fn the_default_order_stands_in_when_none_was_set() {
        let mut state = state(Place::All, None);
        state.default_order = Some(by("added", true));
        assert_eq!(choose(&state, &Target::Field("added".into()), || 1), None);
        assert_eq!(with_direction(&state, false), Some(by("added", false)));
    }

    #[test]
    fn a_direction_changes_only_a_field_order_and_only_when_it_differs() {
        let state_ = state(Place::All, Some(by("added", true)));
        assert_eq!(with_direction(&state_, true), None);
        assert_eq!(with_direction(&state_, false), Some(by("added", false)));
        let random = state(Place::All, Some(GridOrder::Random { seed: 1 }));
        assert_eq!(with_direction(&random, false), None);
        let collection = state(Place::All, Some(GridOrder::Collection));
        assert_eq!(with_direction(&collection, true), None);
        let trashed = state(Place::Trash, Some(GridOrder::Trashed { descending: true }));
        assert_eq!(
            with_direction(&trashed, false),
            Some(GridOrder::Trashed { descending: false })
        );
        assert_eq!(with_direction(&state(Place::All, None), true), None);
    }

    #[test]
    fn a_new_seed_is_drawn_again_while_it_equals_the_old() {
        let mut draws = [7, 7, 3].into_iter();
        assert_eq!(new_seed(Some(7), || draws.next().unwrap()), 3);
        assert_eq!(new_seed(None, || 7), 7);
        assert_eq!(new_seed(Some(1), || 7), 7);
    }
}
