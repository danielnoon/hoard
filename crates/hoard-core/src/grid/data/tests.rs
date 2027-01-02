use hoard_api::{ItemId, Place as ApiPlace};

use super::*;
use crate::api::ClientError;
use crate::grid::records::GridSearch;
use crate::grid::records::{ChildKind, GridChild, GridItem, ItemKind};
use crate::grid::search::{SearchOutcome, SearchRead};
use crate::query::TextUnits;

fn item(n: u128) -> Tile {
    Tile::Item {
        item: GridItem {
            id: ItemId::from_bytes(n.to_be_bytes()).to_string(),
            kind: ItemKind::Image,
            title: None,
            duration_ms: None,
            page_count: 1,
            has_original: false,
            sensitive: false,
            thumbnail: None,
            sort_value: None,
        },
    }
}

fn child(id: i64) -> Tile {
    Tile::Child {
        child: GridChild {
            id,
            name: format!("c{id}"),
            kind: ChildKind::Regular,
            item_count: None,
        },
    }
}

fn page(first: u128, n: u128) -> Vec<Tile> {
    (first..first + n).map(item).collect()
}

/// A grid of All whose first read answered with `total` items.
fn learned(total: u64) -> Data {
    let mut data = Data::new(Place::All, None);
    data.fields = Step::Done;
    data.items.learned = true;
    data.items.total = Some(total);
    data.items.until = Some(9);
    data.derive();
    data
}

fn pages(jobs: &[Job]) -> Vec<(ListKind, u32)> {
    jobs.iter()
        .filter_map(|job| match job {
            Job::Page { list, page, .. } => Some((*list, *page)),
            _ => None,
        })
        .collect()
}

#[test]
fn the_pages_wanted_are_the_covering_ones_then_the_neighbours_within_the_count() {
    assert_eq!(
        pages_wanted(Some((200, 220)), None, true),
        (vec![2], vec![1, 3])
    );
    assert_eq!(
        pages_wanted(Some((200, 220)), Some(250), true),
        (vec![2], vec![1])
    );
    assert_eq!(
        pages_wanted(Some((0, 5)), Some(500), true),
        (vec![0], vec![1])
    );
    assert_eq!(
        pages_wanted(Some((90, 110)), None, false),
        (vec![0, 1], vec![])
    );
    // Past the end, or nothing on screen, nothing is wanted.
    assert_eq!(
        pages_wanted(Some((300, 320)), Some(250), true),
        (vec![], vec![])
    );
    assert_eq!(pages_wanted(Some((5, 5)), None, true), (vec![], vec![]));
    assert_eq!(pages_wanted(None, None, true), (vec![], vec![]));
}

#[test]
fn the_page_farthest_from_what_is_shown_goes_first() {
    assert_eq!(farthest([1, 5, 9, 4].into_iter(), 4), Some(9));
    assert_eq!(farthest([0, 8].into_iter(), 4), Some(8));
    assert_eq!(farthest([].into_iter(), 4), None);
}

#[test]
fn the_first_read_of_a_list_is_the_page_the_first_shown_tile_is_in() {
    let mut data = Data::new(Place::All, None);
    // Nothing is read before the place and fields are, unless something is shown.
    assert_eq!(data.plan(), vec![Job::Fields]);
    assert!(data.plan().is_empty());
    data.fields = Step::Done;
    data.shown = Some((200, 20));
    assert_eq!(
        data.plan(),
        vec![Job::Page {
            list: ListKind::Items,
            page: 2,
            until: None,
            offset: 200,
            limit: 100,
            departures: 0,
        }]
    );
    // Only one read of an unlearned list at a time, whatever is shown meanwhile.
    data.shown = Some((0, 20));
    assert!(data.plan().is_empty());
}

#[test]
fn without_a_show_the_first_page_is_read_once_the_place_and_fields_are() {
    let mut data = Data::new(Place::All, None);
    assert_eq!(data.plan(), vec![Job::Fields]);
    data.fields = Step::Done;
    assert_eq!(pages(&data.plan()), vec![(ListKind::Items, 0)]);
}

#[test]
fn a_learned_list_reads_what_is_shown_then_its_neighbours_two_at_a_time() {
    let mut data = learned(1000);
    data.shown = Some((250, 20));
    assert_eq!(
        pages(&data.plan()),
        vec![(ListKind::Items, 2), (ListKind::Items, 1)]
    );
    // Two are in flight: nothing more until one answers.
    assert!(data.plan().is_empty());
    data.items.in_flight.remove(&2);
    data.store(ListKind::Items, 2, page(0, 100));
    assert_eq!(pages(&data.plan()), vec![(ListKind::Items, 3)]);
    // A page that failed is asked for again at the next show.
    data.items.in_flight.clear();
    data.items.failed.insert(1, GridFailure::NoAnswer);
    data.items.failed.insert(3, GridFailure::NoAnswer);
    assert!(data.plan().is_empty());
    data.items.failed.clear();
    assert_eq!(
        pages(&data.plan()),
        vec![(ListKind::Items, 1), (ListKind::Items, 3)]
    );
}

#[test]
fn a_place_with_children_reads_the_first_page_of_each_until_the_count_is_known() {
    let mut data = Data::new(Place::Tag { id: 3 }, None);
    data.shown = Some((0, 30));
    assert_eq!(
        data.plan(),
        vec![Job::Info, Job::Fields]
            .into_iter()
            .chain([
                Job::Page {
                    list: ListKind::Children,
                    page: 0,
                    until: None,
                    offset: 0,
                    limit: 100,
                    departures: 0,
                },
                Job::Page {
                    list: ListKind::Items,
                    page: 0,
                    until: None,
                    offset: 0,
                    limit: 100,
                    departures: 0,
                },
            ])
            .collect::<Vec<_>>()
    );
    // Items are placed after the children once their count is known: 300 children
    // push the items' first page beyond what is shown.
    let mut data = Data::new(Place::Tag { id: 3 }, None);
    data.fields = Step::Done;
    data.info = Step::Done;
    data.children.learned = true;
    data.children.total = Some(300);
    data.children.until = Some(1);
    data.shown = Some((120, 30));
    data.derive();
    assert_eq!(data.state.children_count, Some(300));
    // The unlearned items list reads its first page; the children their shown ones.
    assert_eq!(
        pages(&data.plan()),
        vec![(ListKind::Children, 1), (ListKind::Items, 0)]
    );
}

#[test]
fn a_collections_children_wait_for_its_kind_and_a_smart_one_has_none() {
    let mut data = Data::new(Place::Collection { id: 5 }, None);
    data.shown = Some((0, 30));
    let jobs = data.plan();
    assert_eq!(pages(&jobs), vec![(ListKind::Items, 0)]);
    data.info = Step::Done;
    data.has_children = false;
    data.state.collection_kind = Some(ShellCollectionKind::Smart);
    data.items.in_flight.clear();
    data.items.learned = true;
    data.items.total = Some(2);
    data.fields = Step::Done;
    data.derive();
    assert_eq!(data.state.children_count, Some(0));
    assert_eq!(data.state.status, GridStatus::Ready);
    assert!(!data.state.own_order);
    data.state.collection_kind = Some(ShellCollectionKind::Regular);
    data.derive();
    assert!(data.state.own_order);
}

#[test]
fn tiles_are_the_children_then_the_items_and_waiting_where_not_loaded() {
    let mut data = Data::new(Place::Collection { id: 5 }, None);
    data.info = Step::Done;
    data.fields = Step::Done;
    data.children.learned = true;
    data.children.total = Some(2);
    data.items.learned = true;
    data.items.total = Some(3);
    data.store(ListKind::Children, 0, vec![child(1), child(2)]);
    data.store(ListKind::Items, 0, page(10, 3));
    data.derive();
    let tiles = data.tiles(0, 10);
    assert_eq!(tiles.len(), 5);
    assert_eq!(tiles[0], child(1));
    assert_eq!(tiles[2], item(10));
    assert_eq!(tiles[4], item(12));
    assert_eq!(data.tiles(4, 5), vec![item(12)]);
    assert!(data.tiles(5, 5).is_empty());
    // Before the counts are known every tile asked for is waiting.
    let fresh = Data::new(Place::Tag { id: 1 }, None);
    assert_eq!(fresh.tiles(0, 3), vec![Tile::Waiting; 3]);
}

#[test]
fn past_the_bound_the_farthest_pages_are_dropped() {
    let mut data = learned(10_000);
    data.shown = Some((0, 10));
    for page_index in 0..=MAX_ITEM_PAGES as u32 + 1 {
        data.store(
            ListKind::Items,
            page_index,
            page(u128::from(page_index) * 100, 1),
        );
    }
    assert!(data.evict());
    assert_eq!(data.items.pages.len(), MAX_ITEM_PAGES);
    assert!(data.items.pages.contains_key(&0));
    assert!(!data.items.pages.contains_key(&(MAX_ITEM_PAGES as u32 + 1)));
    assert!(!data.items.pages.contains_key(&(MAX_ITEM_PAGES as u32)));
    assert!(!data.evict());
}

#[test]
fn a_reload_keeps_the_old_pages_until_the_first_answer_then_those_on_screen() {
    let mut data = learned(1000);
    data.shown = Some((250, 20));
    data.store(ListKind::Items, 0, page(0, 100));
    data.store(ListKind::Items, 2, page(200, 100));
    data.begin_generation(true);
    assert_eq!(data.generation, 2);
    assert_eq!(data.items.pages.len(), 2);
    assert!(data.items.pages.values().all(|p| !p.fresh));
    assert_eq!(data.state.item_count, Some(1000));
    // The tile shown stays until the new page replaces it.
    assert_eq!(data.tile_at(250), item(250));
    assert!(data.drop_stale(ListKind::Items));
    assert_eq!(
        data.items.pages.keys().copied().collect::<Vec<_>>(),
        vec![2]
    );
    // Ordering again clears them.
    data.begin_generation(false);
    assert!(data.items.pages.is_empty());
}

#[test]
fn the_pages_holding_items_are_found_among_the_fresh_ones_only() {
    let mut data = learned(1000);
    data.store(ListKind::Items, 0, page(0, 100));
    data.store(ListKind::Items, 3, page(300, 100));
    let id = |n: u128| ItemId::from_bytes(n.to_be_bytes());
    assert_eq!(
        data.pages_holding(&[id(5), id(305), id(6)]),
        Some(BTreeSet::from([0, 3]))
    );
    assert_eq!(data.pages_holding(&[id(5), id(777)]), None);
    assert_eq!(data.pages_holding(&[]), None);
    data.begin_generation(true);
    assert_eq!(data.pages_holding(&[id(5)]), None);
}

#[test]
fn each_notice_touches_the_places_it_can_and_is_met_by_who_made_it() {
    use Reaction::*;
    let all = [ApiPlace::All, ApiPlace::Inbox];
    let react =
        |place, places: &[ApiPlace], device, loaded| react(place, places, device, 7, loaded);
    for place in [
        Place::All,
        Place::Collection { id: 1 },
        Place::Tag { id: 1 },
        Place::Collections,
        Place::Tags,
    ] {
        assert_eq!(react(place, &all, None, false), MayHaveChanged, "{place:?}");
        assert_eq!(
            react(place, &all, Some(8), true),
            RefreshLoaded,
            "{place:?}"
        );
        assert_eq!(react(place, &all, Some(7), true), ReloadNow, "{place:?}");
        assert_eq!(
            react(place, &[ApiPlace::Unknown], None, false),
            MayHaveChanged
        );
        assert_eq!(
            react(place, &[ApiPlace::Trash], None, false),
            Ignore,
            "{place:?}"
        );
        assert_eq!(react(place, &[], None, false), Ignore);
    }
    assert_eq!(react(Place::Inbox, &all, Some(8), false), MayHaveChanged);
    assert_eq!(react(Place::Inbox, &[ApiPlace::All], None, false), Ignore);
    assert_eq!(
        react(Place::Inbox, &[ApiPlace::Unknown], None, false),
        Ignore
    );
    assert_eq!(
        react(Place::Trash, &[ApiPlace::Trash], Some(7), false),
        ReloadNow
    );
    assert_eq!(react(Place::Trash, &all, Some(7), false), Ignore);
}

#[test]
fn the_state_follows_the_reads_a_library_that_has_nothing_is_empty() {
    let mut data = Data::new(Place::All, None);
    assert_eq!(data.state.status, GridStatus::Loading);
    data.fields = Step::Done;
    data.items.learned = true;
    data.items.total = Some(0);
    data.derive();
    assert_eq!(
        data.state.status,
        GridStatus::Empty {
            kind: EmptyKind::Library
        }
    );
    let mut inbox = Data::new(Place::Inbox, None);
    inbox.fields = Step::Done;
    inbox.items.learned = true;
    inbox.items.total = Some(0);
    inbox.derive();
    assert_eq!(
        inbox.state.status,
        GridStatus::Empty {
            kind: EmptyKind::Place
        }
    );
    assert_eq!(inbox.state.children_count, Some(0));
    inbox.failure = Some(GridFailure::NoAnswer);
    inbox.derive();
    assert_eq!(
        inbox.state.status,
        GridStatus::Failed {
            reason: GridFailure::NoAnswer,
            can_retry: true
        }
    );
    // A reload of a failed grid is loading, not failed.
    inbox.begin_generation(true);
    inbox.derive();
    assert_eq!(inbox.state.status, GridStatus::Loading);
}

fn answer(total: u64, tiles: Vec<Tile>) -> Result<crate::grid::Answer, crate::api::ClientError> {
    Ok(crate::grid::Answer {
        total,
        until: Some(9),
        tiles,
        orders: None,
        unseen: None,
        query: None,
    })
}

#[test]
fn a_later_page_that_disagrees_with_the_count_or_is_empty_is_not_asked_for_in_a_loop() {
    let mut data = learned(250);
    data.shown = Some((200, 20));
    data.items.in_flight.insert(2);
    data.answered((1, 0), ListKind::Items, 2, answer(250, page(200, 50)));
    assert!(!data.state.may_have_changed);
    // The place shrank under the snapshot: the page is empty and the count differs.
    data.items.in_flight.insert(1);
    data.answered((1, 0), ListKind::Items, 1, answer(120, vec![]));
    assert!(data.state.may_have_changed);
    assert!(data.items.failed.contains_key(&1));
    // An empty page whatever the total is asked for again only at the next show.
    data.items.in_flight.insert(3);
    data.answered((1, 0), ListKind::Items, 3, answer(250, vec![]));
    assert!(data.items.failed.contains_key(&3));
    assert!(pages(&data.plan()).is_empty());
}

#[test]
fn a_refresh_is_not_lost_to_a_children_answer_of_the_same_page_number() {
    let mut data = Data::new(Place::Tag { id: 1 }, None);
    data.info = Step::Done;
    data.fields = Step::Done;
    data.children.learned = true;
    data.children.total = Some(1);
    data.items.learned = true;
    data.items.total = Some(1);
    data.store(ListKind::Items, 0, page(0, 1));
    data.refresh.insert(0);
    data.children.in_flight.insert(0);
    data.answered((1, 0), ListKind::Children, 0, answer(1, vec![child(1)]));
    assert!(data.refresh.contains(&0));
}

#[test]
fn a_refreshed_page_changes_in_place_only_if_no_item_moved() {
    let mut data = learned(3);
    data.store(ListKind::Items, 0, page(0, 3));
    let mut renamed = page(0, 3);
    if let Tile::Item { item } = &mut renamed[1] {
        item.title = Some("new".into());
    }
    data.refresh.insert(0);
    data.items.in_flight.insert(0);
    data.answered((1, 0), ListKind::Items, 0, answer(3, renamed.clone()));
    assert_eq!(data.items.pages[&0].tiles, renamed);
    assert!(!data.state.may_have_changed);
    assert!(data.state.tiles_version > 0);

    // An item that left, moved, or a different count: nothing is stored and the grid
    // says it may have changed.
    for (total, tiles) in [
        (2, page(0, 2)),
        (3, vec![item(1), item(0), item(2)]),
        (4, page(0, 3)),
    ] {
        data.refresh.insert(0);
        data.items.in_flight.insert(0);
        data.state.may_have_changed = false;
        data.answered((1, 0), ListKind::Items, 0, answer(total, tiles));
        assert_eq!(data.items.pages[&0].tiles, renamed, "{total}");
        assert!(data.state.may_have_changed, "{total}");
    }
}

#[test]
fn a_page_read_again_that_fails_may_have_changed() {
    let mut data = learned(3);
    data.store(ListKind::Items, 0, page(0, 3));
    data.ask_refresh([0]);
    let _ = data.plan();
    let failed = Err(crate::api::ClientError::Protocol { detail: "x".into() });
    data.answered((1, 0), ListKind::Items, 0, failed);
    assert!(data.state.may_have_changed);
    assert_eq!(data.items.pages[&0].tiles, page(0, 3));
}

#[test]
fn a_change_met_while_its_pages_refresh_is_out_is_read_again_after_it() {
    let mut data = learned(3);
    data.store(ListKind::Items, 0, page(0, 3));
    data.ask_refresh([0]);
    assert_eq!(pages(&data.plan()), [(ListKind::Items, 0)]);
    // A second change to the page comes while the first refresh's read is out: that
    // read may have begun before it, so its answer must not end the refresh.
    data.ask_refresh([0]);
    data.answered((1, 0), ListKind::Items, 0, answer(3, page(0, 3)));
    assert!(data.refresh.contains(&0));
    assert_eq!(pages(&data.plan()), [(ListKind::Items, 0)]);
    data.answered((1, 0), ListKind::Items, 0, answer(3, page(0, 3)));
    assert!(!data.refresh.contains(&0));

    // A change met before the read is sent needs no second read.
    data.ask_refresh([0]);
    data.ask_refresh([0]);
    assert_eq!(pages(&data.plan()), [(ListKind::Items, 0)]);
    data.answered((1, 0), ListKind::Items, 0, answer(3, page(0, 3)));
    assert!(!data.refresh.contains(&0));

    // A failed read ends what it was asked for as before, but not a later change.
    data.ask_refresh([0]);
    let _ = data.plan();
    data.ask_refresh([0]);
    data.answered(
        (1, 0),
        ListKind::Items,
        0,
        Err(crate::api::ClientError::Protocol { detail: "x".into() }),
    );
    assert!(data.refresh.contains(&0));
    assert_eq!(pages(&data.plan()), [(ListKind::Items, 0)]);
    assert!(data.refresh_again.is_empty());

    // A page evicted while its read was out is not read again.
    data.ask_refresh([0]);
    data.items.pages.remove(&0);
    data.answered((1, 0), ListKind::Items, 0, answer(3, page(0, 3)));
    assert!(!data.refresh.contains(&0));
    assert!(data.refresh_again.is_empty());
}

#[test]
fn reads_of_an_earlier_generation_count_toward_the_limit_until_they_answer() {
    let mut data = learned(1000);
    data.shown = Some((250, 20));
    assert_eq!(pages(&data.plan()).len(), 2);
    data.begin_generation(true);
    assert_eq!(data.orphans, 2);
    data.items.learned = true;
    data.items.until = Some(9);
    assert!(pages(&data.plan()).is_empty());
    data.answered((1, 0), ListKind::Items, 2, answer(1000, page(200, 100)));
    assert_eq!(pages(&data.plan()).len(), 1);
    data.answered((1, 0), ListKind::Items, 1, answer(1000, page(100, 100)));
    assert_eq!(data.orphans, 0);
    // The old answers stored nothing.
    assert!(data.items.pages.is_empty());
}

#[test]
fn a_grid_is_learning_until_each_list_answered_or_the_grid_failed() {
    let mut data = Data::new(Place::Tag { id: 1 }, None);
    assert!(data.learning());
    data.children.learned = true;
    assert!(data.learning());
    data.items.learned = true;
    assert!(!data.learning());
    data.reload_pending = true;
    data.begin_generation(true);
    assert!(!data.reload_pending);
    assert!(data.learning());
    data.failure = Some(GridFailure::NoAnswer);
    assert!(!data.learning());
}

#[test]
fn eviction_keeps_the_pages_a_read_would_ask_for_at_the_last_show() {
    let mut data = learned(100_000);
    // A show wider than the bound: 45 pages on screen.
    data.shown = Some((0, 4500));
    for page_index in 0..60 {
        data.store(
            ListKind::Items,
            page_index,
            page(u128::from(page_index) * 100, 1),
        );
    }
    data.evict();
    // Pages 0 to 45 are shown or beside what is shown; the rest went.
    assert_eq!(data.items.pages.len(), 46);
    assert!((0..46).all(|p| data.items.pages.contains_key(&p)));
}

#[test]
fn a_reset_means_the_place_may_have_changed() {
    assert_eq!(react_to_reset(), Reaction::MayHaveChanged);
}

#[test]
fn each_viewer_keeps_its_own_tile_wanted_and_a_dropped_ones_goes() {
    let mut data = learned(1000);
    data.shown = Some((0, 10));
    data.viewing.insert(1, 450);
    data.viewing.insert(2, 850);
    // The shown page, then the viewers' (and the neighbours after).
    assert_eq!(
        wanted_pages(&data),
        vec![(vec![0, 4, 8], vec![1, 3, 5, 7, 9])]
    );
    // One viewer's step moves its own tile only.
    data.viewing.insert(1, 150);
    assert_eq!(wanted_pages(&data), vec![(vec![0, 1, 8], vec![2, 7, 9])]);
    // One dropped: the other's stays.
    data.viewing.remove(&1);
    assert_eq!(wanted_pages(&data), vec![(vec![0, 8], vec![1, 7, 9])]);
}

#[test]
fn a_viewers_tile_is_kept_from_eviction_without_a_show_on_it() {
    let mut data = learned(10_000);
    data.shown = Some((0, 10));
    data.viewing.insert(1, 5_000);
    for n in 0..=(MAX_ITEM_PAGES as u32 + 5) {
        data.store(ListKind::Items, n, page(u128::from(n) * 100, 100));
    }
    data.store(ListKind::Items, 50, page(5_000, 100));
    data.evict();
    assert!(data.items.pages.contains_key(&50));
}

fn wanted_pages(data: &Data) -> Vec<(Vec<u32>, Vec<u32>)> {
    vec![data.wanted(ListKind::Items)]
}

#[test]
fn a_reload_is_refreshing_until_its_reads_answer() {
    let mut data = learned(1000);
    data.shown = Some((0, 20));
    data.store(ListKind::Items, 0, page(0, 100));
    data.derive();
    assert!(!data.state.refreshing);
    assert!(data.reload().is_none());
    data.derive();
    assert!(data.state.refreshing);
    // Its reads have not answered: items first, then the fields.
    data.items.learned = true;
    data.derive();
    assert!(data.state.refreshing);
    data.fields = Step::Done;
    data.derive();
    assert!(!data.state.refreshing);
}

#[test]
fn a_reload_that_fails_is_no_longer_refreshing() {
    let mut data = learned(1000);
    data.reload();
    data.derive();
    assert!(data.state.refreshing);
    data.failure = Some(GridFailure::NoAnswer);
    data.derive();
    assert!(!data.state.refreshing);
    assert!(matches!(data.state.status, GridStatus::Failed { .. }));
}

#[test]
fn ordering_again_is_not_refreshing() {
    let mut data = learned(1000);
    data.begin_generation(false);
    data.derive();
    assert!(!data.state.refreshing);
    // A reload cut short by an order is not refreshing either.
    data.reload();
    assert!(data.state.refreshing);
    data.begin_generation(false);
    assert!(!data.state.refreshing);
}

fn reactions(data: &Data) -> [Reaction; 4] {
    [
        Notice::Tags,
        Notice::Collections,
        Notice::Fields,
        Notice::Me,
    ]
    .map(|notice| data.react_to_notice(notice, Some(2), 1))
}

#[test]
fn a_notice_touches_the_grids_its_table_row_names() {
    use Reaction::{Ignore, MayHaveChanged};
    // Tags, collections, fields, account.
    for (place, expected) in [
        (Place::All, [Ignore, Ignore, MayHaveChanged, MayHaveChanged]),
        (
            Place::Inbox,
            [Ignore, Ignore, MayHaveChanged, MayHaveChanged],
        ),
        (
            Place::Trash,
            [Ignore, Ignore, MayHaveChanged, MayHaveChanged],
        ),
        (
            Place::Tags,
            [MayHaveChanged, Ignore, MayHaveChanged, MayHaveChanged],
        ),
        (
            Place::Tag { id: 1 },
            [MayHaveChanged, Ignore, MayHaveChanged, MayHaveChanged],
        ),
        (
            Place::Collections,
            [Ignore, MayHaveChanged, MayHaveChanged, MayHaveChanged],
        ),
    ] {
        let data = Data::new(place, None);
        let got = [
            Notice::Tags,
            Notice::Collections,
            Notice::Fields,
            Notice::Me,
        ]
        .map(|notice| data.react_to_notice(notice, Some(2), 1));
        assert_eq!(got, expected, "{place:?}");
    }
}

#[test]
fn a_collection_grid_is_touched_by_tags_only_unless_it_is_known_to_be_regular() {
    let mut data = Data::new(Place::Collection { id: 1 }, None);
    // Not read yet: it may be smart.
    assert_eq!(
        reactions(&data),
        [Reaction::MayHaveChanged; 4],
        "an unread collection"
    );
    data.state.collection_kind = Some(ShellCollectionKind::Smart);
    assert_eq!(reactions(&data), [Reaction::MayHaveChanged; 4], "smart");
    data.state.collection_kind = Some(ShellCollectionKind::Regular);
    assert_eq!(
        reactions(&data),
        [
            Reaction::Ignore,
            Reaction::MayHaveChanged,
            Reaction::MayHaveChanged,
            Reaction::MayHaveChanged
        ],
        "regular"
    );
}

#[test]
fn a_grid_showing_a_search_is_touched_by_tags_and_collections() {
    let mut data = Data::new(Place::All, None);
    data.reading = Some(SearchRead {
        q: "cat".into(),
        scope: hoard_api::SearchScope::All,
        scoped: false,
        sort: Sort::Collection,
    });
    for notice in [Notice::Tags, Notice::Collections] {
        assert_eq!(
            data.react_to_notice(notice, Some(2), 1),
            Reaction::MayHaveChanged,
            "{notice:?}"
        );
    }
}

#[test]
fn a_collections_notice_while_a_searchs_first_read_is_out_is_met_once_it_is_installed() {
    let mut data = learned(3);
    let search = GridSearch {
        text: "in:Art".into(),
        everywhere: false,
    };
    data.set_search(Some(search), TextUnits::Utf8).unwrap();
    let job = data.begin_search_read().expect("a good text is read");
    data.note_notice_during_search(Notice::Collections, Some(2), 1);
    data.apply(data.react_to_notice(Notice::Collections, Some(2), 1), None);
    assert!(!data.state.may_have_changed, "the place is All");
    let read = SearchRead {
        q: job.text,
        scope: hoard_api::SearchScope::All,
        scoped: false,
        sort: job.sort,
    };
    let found = SearchOutcome::Found(read, answer(1, page(0, 1)).unwrap());
    data.search_answered(job.seq, found);
    assert!(data.state.may_have_changed);
}

#[test]
fn a_search_whose_first_read_is_out_takes_a_notice_itself_and_the_place_reacts_as_itself() {
    let mut data = Data::new(Place::All, None);
    data.search_out = true;
    // The place is All: tags do not touch it.
    assert_eq!(
        data.react_to_notice(Notice::Tags, Some(2), 1),
        Reaction::Ignore
    );
    data.note_notice_during_search(Notice::Tags, Some(2), 1);
    assert!(data.after_install.changed && !data.after_install.reload);
    data.after_install = Default::default();
    data.note_notice_during_search(Notice::Tags, Some(1), 1);
    assert!(data.after_install.reload);
    // A place that a notice touches reacts as itself.
    let mut tags = Data::new(Place::Tags, None);
    tags.search_out = true;
    assert_eq!(
        tags.react_to_notice(Notice::Tags, Some(2), 1),
        Reaction::MayHaveChanged
    );
}

#[test]
fn this_devices_change_under_an_open_viewer_is_another_devices() {
    let mut open = learned(3);
    open.store(ListKind::Items, 0, page(0, 3));
    open.viewers.insert(1);
    let id = |n: u128| ItemId::from_bytes(n.to_be_bytes());
    // Every item named is loaded: their pages are read again in place.
    open.items_changed(&[id(1)], &[ApiPlace::All], Some(1), 1);
    assert!(open.refresh.contains(&0));
    assert!(!open.state.may_have_changed);
    assert!(open.items.learned, "nothing moved under the viewer");
    // One is not loaded: it may have changed.
    open.items_changed(&[id(9)], &[ApiPlace::All], Some(1), 1);
    assert!(open.state.may_have_changed);
    // A tag made by typing is left alone while a viewer is open, not while none is.
    let mut tags = Data::new(Place::Tags, None);
    assert_eq!(
        tags.react_to_notice(Notice::Tags, Some(1), 1),
        Reaction::ReloadNow
    );
    tags.viewers.insert(1);
    assert_eq!(
        tags.react_to_notice(Notice::Tags, Some(1), 1),
        Reaction::Ignore
    );
    assert_eq!(
        tags.react_to_notice(Notice::Tags, Some(2), 1),
        Reaction::MayHaveChanged
    );
}

#[test]
fn this_devices_tags_changed_during_a_search_is_left_alone_while_a_viewer_is_open() {
    let mut data = Data::new(Place::All, None);
    data.search_out = true;
    data.viewers.insert(1);
    data.note_notice_during_search(Notice::Tags, Some(1), 1);
    assert!(!data.after_install.reload && !data.after_install.changed);
    // Another device's is noted as before.
    data.note_notice_during_search(Notice::Tags, Some(2), 1);
    assert!(data.after_install.changed);
}

#[test]
fn a_notice_from_this_device_reloads_now_and_is_held_back_while_a_viewer_is_open() {
    let mut data = learned(3);
    assert_eq!(
        data.react_to_notice(Notice::Fields, Some(1), 1),
        Reaction::ReloadNow
    );
    data.apply(Reaction::ReloadNow, None);
    assert!(!data.state.may_have_changed, "reloaded, nothing to say");
    assert!(!data.items.learned, "a new generation began");

    let mut open = learned(3);
    open.viewers.insert(1);
    let reaction = open.react_to_notice(Notice::Fields, Some(1), 1);
    open.apply(reaction, None);
    assert!(open.state.may_have_changed);
    assert!(open.items.learned, "nothing moved under the viewer");
}

/// A collection grid whose place, fields and items were read.
fn read_collection() -> Data {
    let mut data = Data::new(Place::Collection { id: 1 }, None);
    data.info = Step::Done;
    data.fields = Step::Done;
    data.items.learned = true;
    data.children.learned = true;
    data.derive();
    data
}

/// Whether a new order makes `data` read the place and the fields again.
fn reads_everything(mut data: Data) -> bool {
    data.install_order(GridOrder::Random { seed: 1 });
    (data.info, data.fields) == (Step::Todo, Step::Todo)
}

#[test]
fn a_new_order_reads_the_lists_alone_only_while_what_is_held_is_known_to_be_right() {
    assert!(!reads_everything(read_collection()));
    let after = |change: fn(&mut Data)| {
        let mut data = read_collection();
        change(&mut data);
        reads_everything(data)
    };
    assert!(after(|data| data.failure = Some(GridFailure::NoAnswer)));
    assert!(after(|data| data.reload_pending = true));
    assert!(after(|data| data.state.may_have_changed = true));
    let no_answer = || ClientError::Internal {
        detail: "refused".into(),
    };
    let mut data = read_collection();
    let _ = data.info_answered(Err(no_answer()));
    // The read's failure is apart: what is held is stale without it too.
    data.failure = None;
    assert!(reads_everything(data));
    let mut data = read_collection();
    data.fields_answered(Err(no_answer()));
    assert!(reads_everything(data));
}

fn no_answer() -> Result<crate::grid::Answer, ClientError> {
    Err(ClientError::Http(crate::http::HttpError::Connect {
        detail: "refused".into(),
    }))
}

/// What follows every change, as `Inner::mutate` does it.
fn settle(data: &mut Data) {
    assert!(data.read_again().is_none());
    data.follow_up();
}

fn heard_connected(data: &mut Data) {
    data.connected();
    settle(data);
}

/// A grid of All with its first reads out.
fn reading_all() -> Data {
    let mut data = Data::new(Place::All, None);
    data.shown = Some((0, 20));
    assert_eq!(pages(&data.plan()), [(ListKind::Items, 0)]);
    data.fields = Step::Done;
    data
}

#[test]
fn connected_while_the_first_read_is_out_makes_no_second_read() {
    let mut data = reading_all();
    heard_connected(&mut data);
    assert_eq!(data.generation, 1);
    assert!(pages(&data.plan()).is_empty());
    data.answered((1, 0), ListKind::Items, 0, answer(3, page(0, 3)));
    settle(&mut data);
    assert_eq!(
        (data.generation, data.state.status.clone()),
        (1, GridStatus::Ready)
    );
}

#[test]
fn a_first_read_that_fails_after_connected_was_heard_is_read_again_once() {
    let mut data = reading_all();
    heard_connected(&mut data);
    data.answered((1, 0), ListKind::Items, 0, no_answer());
    settle(&mut data);
    assert_eq!(
        (data.generation, data.state.status.clone()),
        (2, GridStatus::Loading)
    );
    assert_eq!(pages(&data.plan()), [(ListKind::Items, 0)]);
    // It fails again with nothing heard since: it stays failed, not read in a loop.
    data.fields = Step::Done;
    data.answered((2, 0), ListKind::Items, 0, no_answer());
    settle(&mut data);
    assert_eq!(data.generation, 2);
    assert!(matches!(data.state.status, GridStatus::Failed { .. }));
    // The stream connects again.
    heard_connected(&mut data);
    assert_eq!(
        (data.generation, data.state.status.clone()),
        (3, GridStatus::Loading)
    );
}

#[test]
fn a_grid_that_shows_items_is_not_read_again_by_a_reconnection() {
    let mut data = reading_all();
    data.answered((1, 0), ListKind::Items, 0, answer(3, page(0, 3)));
    settle(&mut data);
    heard_connected(&mut data);
    assert_eq!(data.generation, 1);
    // Nor one whose reload got no answer: it has shown its items.
    data.begin_generation(true);
    data.failure = Some(GridFailure::NoAnswer);
    settle(&mut data);
    heard_connected(&mut data);
    assert_eq!(data.generation, 2);
}

#[test]
fn one_that_failed_for_another_reason_is_not_read_again() {
    let mut data = reading_all();
    data.failure = Some(GridFailure::Gone);
    settle(&mut data);
    heard_connected(&mut data);
    assert_eq!(data.generation, 1);
    assert!(matches!(data.state.status, GridStatus::Failed { .. }));
}

fn counted(id: i64, item_count: u64) -> Tile {
    let Tile::Child { mut child } = child(id) else {
        unreachable!()
    };
    child.item_count = Some(item_count);
    Tile::Child { child }
}

/// The places that have children.
const WITH_CHILDREN: [Place; 4] = [
    Place::Collections,
    Place::Tags,
    Place::Collection { id: 1 },
    Place::Tag { id: 1 },
];

/// A grid of `place` with `count` children, the pages they are in loaded, and in a place
/// with items the item 0.
fn with_children(place: Place, count: i64) -> Data {
    let mut data = Data::new(place, None);
    data.info = Step::Done;
    data.fields = Step::Done;
    data.children.learned = true;
    data.children.total = Some(count as u64);
    let ids: Vec<i64> = (0..count).collect();
    for (at, ids) in ids.chunks(PAGE as usize).enumerate() {
        let tiles = ids.iter().map(|id| counted(*id, 5)).collect();
        data.store(ListKind::Children, at as u32, tiles);
    }
    if data.has_items {
        data.items.learned = true;
        data.items.total = Some(1);
        data.store(ListKind::Items, 0, page(0, 1));
    }
    data.shown = Some((0, 20));
    data.derive();
    assert!(data.plan().is_empty());
    data
}

/// Another device's change of the item 0.
fn item_changed(data: &mut Data) {
    let item = ItemId::from_bytes(0u128.to_be_bytes());
    data.items_changed(&[item], &[ApiPlace::All], Some(2), 1);
    data.follow_up();
}

/// Has the reads `jobs` of items answered as the library has them.
fn items_as_they_are(data: &mut Data, jobs: &[(ListKind, u32)]) {
    for (kind, at) in jobs {
        if *kind == ListKind::Items {
            data.answered((1, 0), ListKind::Items, *at, answer(1, page(0, 1)));
        }
    }
}

#[test]
fn a_change_of_items_has_the_childrens_counts_read_again_in_place() {
    for place in WITH_CHILDREN {
        let mut data = with_children(place, 3);
        let version = data.state.tiles_version;
        item_changed(&mut data);
        assert_eq!(data.tile_at(0), counted(0, 5), "what is shown stays");
        let jobs = pages(&data.plan());
        assert!(jobs.contains(&(ListKind::Children, 0)), "{place:?}");
        items_as_they_are(&mut data, &jobs);
        let tiles = [(0, 6), (1, 5), (2, 4)].map(|(id, count)| counted(id, count));
        data.answered(
            (1, 0),
            ListKind::Children,
            0,
            answer(3, tiles.clone().into()),
        );
        data.follow_up();
        assert_eq!(data.tiles(0, 3), tiles, "{place:?}");
        assert!(data.state.tiles_version > version);
        assert!(!data.state.may_have_changed, "{place:?}");
        assert!(data.plan().is_empty(), "read once");
    }
}

#[test]
fn a_burst_of_changes_costs_one_read_of_the_children_out_and_one_after_it() {
    for place in WITH_CHILDREN {
        let mut data = with_children(place, 3);
        let mut reads = 0;
        let mut read = |data: &mut Data| {
            let jobs = pages(&data.plan());
            reads += jobs.iter().filter(|j| j.0 == ListKind::Children).count();
            items_as_they_are(data, &jobs);
        };
        for _ in 0..30 {
            item_changed(&mut data);
            read(&mut data);
        }
        let tiles: Vec<Tile> = (0..3).map(|id| counted(id, 5)).collect();
        for _ in 0..2 {
            data.answered((1, 0), ListKind::Children, 0, answer(3, tiles.clone()));
            read(&mut data);
        }
        assert_eq!(reads, 2, "{place:?}");
        assert!(data.children.in_flight.is_empty());
    }
}

#[test]
fn a_child_added_gone_or_moved_or_a_failed_read_leaves_the_tiles_and_may_have_changed() {
    let counted = |ids: &[i64]| ids.iter().map(|id| counted(*id, 6)).collect::<Vec<_>>();
    for answered in [
        answer(4, counted(&[0, 1, 2, 3])),
        answer(2, counted(&[0, 2])),
        answer(3, counted(&[1, 0, 2])),
        no_answer(),
    ] {
        let mut data = with_children(Place::Tags, 3);
        let before = data.tiles(0, 3);
        item_changed(&mut data);
        assert_eq!(pages(&data.plan()), [(ListKind::Children, 0)]);
        data.answered((1, 0), ListKind::Children, 0, answered);
        assert!(data.state.may_have_changed);
        assert_eq!(data.tiles(0, 3), before);
        assert!(data.plan().is_empty(), "not asked for in a loop");
    }
}

#[test]
fn the_children_shown_and_beside_are_read_again_and_the_others_when_they_are_shown() {
    let mut data = with_children(Place::Collections, 500);
    item_changed(&mut data);
    let both = [(ListKind::Children, 0), (ListKind::Children, 1)];
    assert_eq!(pages(&data.plan()), both);
    for at in [0, 1] {
        let tiles = data.children.pages[&at].tiles.clone();
        data.answered((1, 0), ListKind::Children, at, answer(500, tiles));
    }
    assert!(data.plan().is_empty());
    data.shown = Some((400, 20));
    assert_eq!(
        pages(&data.plan()),
        [(ListKind::Children, 4), (ListKind::Children, 3)]
    );
}

#[test]
fn a_reload_takes_the_children_as_they_are() {
    let mut data = with_children(Place::Collections, 150);
    data.shown = Some((0, 120));
    item_changed(&mut data);
    data.begin_generation(true);
    data.fields = Step::Done;
    // Two are new, at the front.
    let read = |from: i64, to: i64| answer(152, (from..to).map(|id| counted(id - 2, 5)).collect());
    assert_eq!(pages(&data.plan()), [(ListKind::Children, 0)]);
    data.answered((2, 0), ListKind::Children, 0, read(0, 100));
    assert_eq!(pages(&data.plan()), [(ListKind::Children, 1)]);
    data.answered((2, 0), ListKind::Children, 1, read(100, 152));
    data.follow_up();
    assert!(!data.state.may_have_changed);
    assert_eq!(data.tile_at(101), counted(99, 5));
    assert!(data.plan().is_empty());
}
