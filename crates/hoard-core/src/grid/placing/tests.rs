use std::collections::BTreeSet;

use hoard_api::ItemId;

use super::*;
use crate::api::ClientError;
use crate::grid::Answer;
use crate::grid::data::{self, Job, Reaction};
use crate::grid::records::{ChildKind, GridChild, GridItem, GridStatus, ItemKind};
use crate::http::HttpError;
use crate::shell::ShellCollectionKind;
use crate::states::Change;

const VIEWER: u64 = 1;

fn id(n: u64) -> ItemId {
    ItemId::from_bytes(u128::from(n).to_be_bytes())
}

fn tile(n: u64) -> Tile {
    Tile::Item {
        item: GridItem {
            id: id(n).to_string(),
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

/// The grid of a regular collection of the items 0 to `total`, in that order, with the
/// `pages` loaded.
fn grid(total: u64, pages: impl IntoIterator<Item = u32>) -> Data {
    let mut data = Data::new(Place::Collection { id: 7 }, None);
    data.info = data::Step::Done;
    data.fields = data::Step::Done;
    data.learn_collection(ShellCollectionKind::Regular, None);
    data.state.order = Some(GridOrder::Collection);
    data.children.learned = true;
    data.children.total = Some(0);
    data.items.learned = true;
    data.items.total = Some(total);
    data.asked_of = Some(AskedOf {
        search: None,
        sort: None,
        until: Some(9),
        query: None,
    });
    for page in pages {
        let first = u64::from(page) * PAGE;
        let tiles = (first..total.min(first + PAGE)).map(tile).collect();
        data.store(ListKind::Items, page, tiles);
    }
    data.shown = Some((0, 20));
    data.derive();
    data
}

/// The items loaded, by position.
fn loaded(data: &Data) -> Vec<(u64, ItemId)> {
    let tiles = data.loaded_in(0..data.items.total.unwrap());
    tiles.map(|tile| (tile.at, tile.id)).collect()
}

fn pages_asked(data: &mut Data) -> Vec<u32> {
    let jobs = data.plan().into_iter();
    jobs.filter_map(|job| match job {
        Job::Page {
            list: ListKind::Items,
            page,
            ..
        } => Some(page),
        _ => None,
    })
    .collect()
}

fn answer(items: impl IntoIterator<Item = u64>, total: u64) -> Answer {
    Answer {
        total,
        until: Some(9),
        tiles: items.into_iter().map(tile).collect(),
        orders: None,
        unseen: None,
        query: None,
    }
}

/// The next of a fixed run of numbers below `bound`.
fn next(seed: &mut u64, bound: u64) -> u64 {
    *seed = (seed.wrapping_mul(6_364_136_223_846_793_005)).wrapping_add(1_442_695_040_888_963_407);
    (*seed >> 33) % bound
}

/// Moves the items at `moved` in a plain list, as `place_items` is said to.
fn move_in(list: &mut Vec<u64>, moved: &[u64], target: u64) {
    let is_moved = |at: u64| moved.contains(&at);
    let before = (target..list.len() as u64).find(|at| !is_moved(*at));
    let before = before.map(|at| list[at as usize]);
    let taken: Vec<u64> = moved.iter().map(|at| list[*at as usize]).collect();
    list.retain(|item| !taken.contains(item));
    let to = before.map_or(list.len(), |before| {
        list.iter().position(|item| *item == before).unwrap()
    });
    list.splice(to..to, taken);
}

#[test]
fn every_loaded_tile_is_where_a_plain_list_has_it_and_goes_back_exactly() {
    for run in 0..300 {
        let mut seed = run;
        let total = 1 + next(&mut seed, 650);
        let pages = (0..total.div_ceil(PAGE) as u32).filter(|_| next(&mut seed, 3) > 0);
        let mut data = grid(total, pages.collect::<Vec<_>>());
        let (pages, held) = (data.items.pages.clone(), loaded(&data));
        let held: BTreeSet<ItemId> = held.into_iter().map(|(_, item)| item).collect();
        let mut list: Vec<u64> = (0..total).collect();
        let moves = 1 + next(&mut seed, 6);
        for _ in 0..moves {
            let many = 1 + next(&mut seed, 12);
            let mut moved: Vec<u64> = (0..many).map(|_| next(&mut seed, total)).collect();
            moved.sort_unstable();
            moved.dedup();
            // Any position, one of those moved, or the end.
            let target = match next(&mut seed, 4) {
                0 => moved[next(&mut seed, moved.len() as u64) as usize],
                1 => total,
                _ => next(&mut seed, total),
            };
            data.reorder_taken(ListKind::Items, &moved, Some(target));
            move_in(&mut list, &moved, target);

            let shown = loaded(&data);
            for (at, item) in &shown {
                assert_eq!(*item, id(list[*at as usize]), "run {run}, position {at}");
            }
            assert_eq!(shown.len(), held.len(), "run {run}: none is lost or twice");
            let items: BTreeSet<ItemId> = shown.into_iter().map(|(_, item)| item).collect();
            assert_eq!(items, held, "run {run}");
            assert_eq!(data.items.total, Some(total));
            assert_eq!(data.tiles(0, total + 5).len() as u64, total);
            for (page, loaded) in &data.items.pages {
                let whole = (total - u64::from(*page) * PAGE).min(PAGE);
                let known = loaded.tiles.iter().filter(|tile| **tile != Tile::Waiting);
                let known = known.count() as u64;
                assert!(known > 0, "run {run}: a page with no tile known is held");
                assert!(!loaded.fresh || known == whole, "run {run}, page {page}");
            }
        }
        for _ in 0..moves {
            assert!(!data.state.may_have_changed);
            data.reorder_ended(ListKind::Items, Ended::NoAnswer);
        }
        assert_eq!(data.items.pages, pages, "run {run}");
        assert!(data.state.may_have_changed);
    }
}

#[test]
fn a_step_goes_past_one_neighbour_or_to_an_end() {
    let data = grid(10, [0]);
    let step = |moved: &[u64], step| {
        let target = data.step_target(ListKind::Items, moved, true, step)?;
        let moving = Moving::new(moved, target);
        let mut order: Vec<u64> = (0..10).collect();
        order.sort_by_key(|at| moving.end_of(*at));
        (!moving.is_still()).then_some(order)
    };
    let order = |order: [u64; 10]| Some(order.to_vec());
    assert_eq!(
        step(&[3, 6], Step::Earlier),
        order([0, 1, 3, 6, 2, 4, 5, 7, 8, 9])
    );
    assert_eq!(
        step(&[3, 6], Step::Later),
        order([0, 1, 2, 4, 5, 7, 3, 6, 8, 9])
    );
    assert_eq!(
        step(&[3, 6], Step::ToStart),
        order([3, 6, 0, 1, 2, 4, 5, 7, 8, 9])
    );
    assert_eq!(
        step(&[3, 6], Step::ToEnd),
        order([0, 1, 2, 4, 5, 7, 8, 9, 3, 6])
    );
    assert_eq!(
        step(&[8], Step::Later),
        order([0, 1, 2, 3, 4, 5, 6, 7, 9, 8])
    );
    // Nowhere to go: none is before the first, though they are apart.
    assert_eq!(step(&[0, 6], Step::Earlier), None);
    assert_eq!(step(&[3, 9], Step::Later), None);
    assert_eq!(step(&[0, 1], Step::ToStart), None);
    assert_eq!(step(&[8, 9], Step::ToEnd), None);
    // Which is the first is not known.
    assert_eq!(
        data.step_target(ListKind::Items, &[3], false, Step::Earlier),
        None
    );
    assert_eq!(
        data.step_target(ListKind::Items, &[3], false, Step::Later),
        None
    );
}

#[test]
fn while_a_reorder_is_out_no_items_are_read_and_an_older_answer_is_dropped() {
    let mut data = grid(300, [0]);
    assert_eq!(pages_asked(&mut data), [1], "the one beside");
    let asked = (data.generation, data.departures);
    data.reorder_taken(ListKind::Items, &[0], Some(5));
    let shown = data.items.pages.clone();
    assert!(pages_asked(&mut data).is_empty());
    data.answered(asked, ListKind::Items, 1, Ok(answer(100..200, 300)));
    assert_eq!(data.items.pages, shown);
    // Nor does its failure count.
    data.items.in_flight.insert(1);
    let failed = ClientError::Http(HttpError::Timeout { detail: "x".into() });
    data.answered(asked, ListKind::Items, 1, Err(failed));
    assert!(data.items.failed.is_empty());
    assert!(pages_asked(&mut data).is_empty());
    data.reorder_ended(ListKind::Items, Ended::NoAnswer);
    assert_eq!(pages_asked(&mut data), [1], "asked for again");
}

#[test]
fn the_last_answer_reads_the_grid_again_once() {
    let mut data = grid(300, [0, 1, 2]);
    let generation = data.generation;
    data.reorder_taken(ListKind::Items, &[0], Some(5));
    data.reorder_taken(ListKind::Items, &[1], Some(6));
    // What the first changed, and its notice.
    for _ in 0..2 {
        data.apply(Reaction::ReloadNow, None);
        data.follow_up();
    }
    data.reorder_ended(ListKind::Items, Ended::Answered);
    data.follow_up();
    assert_eq!(data.generation, generation);
    let shown = data.items.pages.clone();
    data.reorder_ended(ListKind::Items, Ended::NoAnswer);
    data.follow_up();
    assert_eq!(data.generation, generation + 1);
    let tiles = |pages: &BTreeMap<u32, Loaded>| -> Vec<Vec<Tile>> {
        pages.values().map(|loaded| loaded.tiles.clone()).collect()
    };
    assert_eq!(tiles(&data.items.pages), tiles(&shown), "read in place");
    assert_eq!(pages_asked(&mut data), [0]);
}

#[test]
fn a_reload_that_waits_is_made_where_the_reorder_got_no_answer() {
    let mut data = grid(300, [0]);
    let generation = data.generation;
    let before = loaded(&data);
    data.reorder_taken(ListKind::Items, &[0], Some(5));
    data.apply(Reaction::ReloadNow, None);
    data.reorder_ended(ListKind::Items, Ended::NoAnswer);
    data.follow_up();
    assert_eq!(data.generation, generation + 1);
    assert_eq!(loaded(&data), before, "put back, should the reload fail");

    // So it is of one whose sending panicked.
    data.reorder_taken(ListKind::Items, &[0], Some(5));
    data.reorder_ended(ListKind::Items, Ended::Failed);
    assert_eq!(data.generation, generation + 2);
    assert_eq!(loaded(&data), before);
}

#[test]
fn a_reload_that_waits_for_a_viewer_too_is_made_after_the_tiles_go_back() {
    let mut data = grid(300, [0]);
    let (generation, before) = (data.generation, loaded(&data));
    data.reorder_taken(ListKind::Items, &[0], Some(5));
    data.apply(Reaction::ReloadNow, None);
    data.viewers.insert(VIEWER);
    let shown = loaded(&data);
    data.reorder_ended(ListKind::Items, Ended::NoAnswer);
    data.follow_up();
    assert_eq!((data.generation, loaded(&data)), (generation, shown));
    assert!(data.state.may_have_changed);
    data.close_viewer(VIEWER);
    assert_eq!((data.generation, loaded(&data)), (generation + 1, before));
}

#[test]
fn what_left_under_a_viewer_does_not_come_back_with_the_tiles() {
    // The viewer closes after the reorder was lost, or before.
    for closed_first in [false, true] {
        let mut data = grid(300, [0]);
        let generation = data.generation;
        data.reorder_taken(ListKind::Items, &[0], Some(5));
        data.viewers.insert(VIEWER);
        data.command_taken(id(3), Change::MoveToTrash);
        data.command_answered(id(3), Change::MoveToTrash, &Ok(()));
        assert_eq!(data.departed.len(), 1);
        if closed_first {
            data.close_viewer(VIEWER);
            data.reorder_ended(ListKind::Items, Ended::NoAnswer);
        } else {
            data.reorder_ended(ListKind::Items, Ended::NoAnswer);
            data.close_viewer(VIEWER);
        }
        assert_eq!(data.generation, generation + 1);
        assert_eq!(data.items.total, Some(299));
        let left = (0..100).filter(|n| *n != 3).map(id);
        assert_eq!(loaded(&data), (0..).zip(left).collect::<Vec<_>>());
    }
}

#[test]
fn one_never_sent_goes_back_and_leaves_the_grid_as_it_was() {
    let mut data = grid(300, [0]);
    let pages = data.items.pages.clone();
    data.reorder_taken(ListKind::Items, &[0], Some(5));
    data.reorder_ended(ListKind::Items, Ended::NotSent);
    assert_eq!(data.items.pages, pages);
    assert!(!data.state.may_have_changed);
}

#[test]
fn a_reorder_that_moved_nothing_and_changed_nothing_reads_nothing() {
    let mut data = grid(300, [0, 1]);
    let (generation, version) = (data.generation, data.state.tiles_version);
    for target in [Some(0), None] {
        data.reorder_taken(ListKind::Items, &[0], target);
        data.reorder_ended(ListKind::Items, Ended::Answered);
        data.follow_up();
    }
    assert_eq!(data.generation, generation);
    assert_eq!(data.state.tiles_version, version);
    assert!(!data.state.may_have_changed);
}

#[test]
fn a_reload_by_the_app_is_read_at_once_and_forgets_what_was_before() {
    let mut data = grid(300, [0]);
    data.reorder_taken(ListKind::Items, &[0], Some(5));
    let shown = loaded(&data);
    assert!(data.reload().is_none());
    assert_eq!(pages_asked(&mut data), [0]);
    let generation = data.generation;
    data.reorder_ended(ListKind::Items, Ended::NoAnswer);
    data.follow_up();
    assert_eq!(data.generation, generation);
    assert_eq!(loaded(&data), shown, "nothing is put back");
    assert!(data.state.may_have_changed);

    // One that changed something reads it again, by what the observers are told.
    data.reorder_taken(ListKind::Items, &[0], Some(5));
    data.reload();
    data.info = data::Step::Done;
    data.fields = data::Step::Done;
    data.children.learned = true;
    let generation = data.generation;
    data.apply(Reaction::ReloadNow, None);
    data.reorder_ended(ListKind::Items, Ended::Answered);
    data.state.may_have_changed = false;
    data.answered(
        (data.generation, data.departures),
        ListKind::Items,
        0,
        Ok(answer(0..100, 300)),
    );
    data.follow_up();
    assert_eq!(data.generation, generation + 1);
}

#[test]
fn an_order_the_app_sets_forgets_what_was_before() {
    let mut data = grid(300, [0]);
    data.reorder_taken(ListKind::Items, &[0], Some(5));
    data.install_order(GridOrder::Random { seed: 1 });
    assert_eq!(pages_asked(&mut data), [0]);
    data.reorder_ended(ListKind::Items, Ended::NoAnswer);
    assert!(data.items.pages.is_empty());
    assert!(!data.state.may_have_changed, "it shows another order");
}

#[test]
fn under_an_open_viewer_nothing_moves_until_it_closes() {
    // Opened before: nothing is shown, and the pages it needs are read.
    let mut data = grid(300, [0]);
    data.viewers.insert(VIEWER);
    let pages = data.items.pages.clone();
    data.reorder_taken(ListKind::Items, &[0], Some(5));
    assert_eq!(data.items.pages, pages);
    assert_eq!(pages_asked(&mut data), [1]);
    data.reorder_ended(ListKind::Items, Ended::NoAnswer);
    assert!(data.state.may_have_changed);
    data.close_viewer(VIEWER);
    assert_eq!(data.items.pages, pages);

    // Opened after: what goes back does so once it closes.
    let mut data = grid(300, [0]);
    data.reorder_taken(ListKind::Items, &[0], Some(5));
    data.viewers.insert(VIEWER);
    let shown = data.items.pages.clone();
    data.reorder_ended(ListKind::Items, Ended::NoAnswer);
    assert_eq!(data.items.pages, shown);
    assert!(data.state.may_have_changed);
    let generation = data.generation;
    data.close_viewer(VIEWER);
    assert_eq!(data.items.pages[&0].tiles, pages[&0].tiles);
    assert_eq!(data.generation, generation);

    // And so is what the library answered read.
    let asked = (data.generation, data.departures);
    data.items.in_flight.insert(1);
    data.reorder_taken(ListKind::Items, &[0], Some(5));
    data.viewers.insert(VIEWER);
    data.apply(Reaction::ReloadNow, None);
    data.reorder_ended(ListKind::Items, Ended::Answered);
    data.follow_up();
    assert_eq!(data.generation, generation);
    // A page asked for before is of the older order.
    let shown = data.items.pages.clone();
    data.answered(asked, ListKind::Items, 1, Ok(answer(100..200, 300)));
    assert_eq!(data.items.pages, shown);
    data.close_viewer(VIEWER);
    assert_eq!(data.generation, generation + 1);
}

#[test]
fn a_reload_begun_before_a_reorder_goes_on_after_it() {
    let mut data = grid(300, [0]);
    data.begin_generation(true);
    data.info = data::Step::Done;
    data.fields = data::Step::Done;
    data.children.learned = true;
    assert_eq!(pages_asked(&mut data), [0]);
    let asked = (data.generation, data.departures);
    data.reorder_taken(ListKind::Items, &[0], Some(5));
    let shown = loaded(&data);
    let failed = ClientError::Http(HttpError::Timeout { detail: "x".into() });
    data.answered(asked, ListKind::Items, 0, Err(failed));
    data.derive();
    assert_eq!(data.state.status, GridStatus::Ready);
    assert_eq!(loaded(&data), shown);
    data.reorder_ended(ListKind::Items, Ended::NoAnswer);
    assert_eq!(loaded(&data)[0], (0, id(0)));
    assert_eq!(pages_asked(&mut data), [0], "its first read is made again");
}

#[test]
fn a_range_over_tiles_not_loaded_is_not_asked_for_by_positions_moved() {
    let mut data = grid(300, [0]);
    data.reorder_taken(ListKind::Items, &[0], Some(5));
    data.select(250, 259, true);
    assert!(data.next_range().is_none());
    data.reorder_ended(ListKind::Items, Ended::NoAnswer);
    data.select(250, 259, true);
    assert!(data.next_range().is_some());
}

fn folder(n: i64) -> Tile {
    Tile::Child {
        child: GridChild {
            id: n,
            name: n.to_string(),
            kind: ChildKind::Regular,
            item_count: None,
        },
    }
}

/// `data` with the folder tiles 0 to `total`, the first page of them loaded.
fn with_folders(mut data: Data, total: u64) -> Data {
    data.children.total = Some(total);
    let tiles = (0..total.min(PAGE) as i64).map(folder).collect();
    data.store(ListKind::Children, 0, tiles);
    data.shown = Some((0, total + 20));
    data.derive();
    data
}

/// The folder tiles loaded on the first page, by their collections.
fn folders(data: &Data) -> Vec<i64> {
    let tiles = data
        .tiles(0, data.children.total.unwrap().min(PAGE))
        .into_iter();
    tiles
        .filter_map(|tile| match tile {
            Tile::Child { child } => Some(child.id),
            _ => None,
        })
        .collect()
}

fn asked(data: &mut Data) -> Vec<(ListKind, u32)> {
    let jobs = data.plan().into_iter();
    jobs.filter_map(|job| match job {
        Job::Page { list, page, .. } => Some((list, page)),
        _ => None,
    })
    .collect()
}

#[test]
fn folder_tiles_move_beside_the_items_and_go_back_with_no_answer() {
    // The top level of collections has no items, and so no order of theirs.
    let mut top = Data::new(Place::Collections, None);
    top.fields = data::Step::Done;
    top.children.learned = true;
    for data in [grid(10, [0]), top] {
        let mut data = with_folders(data, 5);
        let items = data.items.pages.clone();
        let (departures, asked_of) = (data.departures, data.asked_of.is_some());
        data.reorder_taken(ListKind::Children, &[0, 3], Some(2));
        assert_eq!(folders(&data), [1, 0, 3, 2, 4]);
        assert_eq!(data.items.pages, items);
        assert_eq!(
            (data.departures, data.asked_of.is_some()),
            (departures, asked_of),
            "no item moved"
        );
        data.reorder_ended(ListKind::Children, Ended::NoAnswer);
        assert_eq!(folders(&data), [0, 1, 2, 3, 4]);
        assert_eq!(data.items.pages, items);
        assert_eq!(data.departures, departures);
        assert!(data.state.may_have_changed);
    }
}

#[test]
fn while_folder_tiles_are_moved_neither_list_is_read_and_an_older_answer_is_dropped() {
    let mut data = with_folders(grid(300, [0]), 150);
    data.shown = Some((140, 30));
    assert_eq!(
        asked(&mut data),
        [(ListKind::Children, 1), (ListKind::Items, 1)],
        "those beside"
    );
    let before = (data.generation, data.departures);
    data.reorder_taken(ListKind::Children, &[0], Some(5));
    let shown = data.children.pages.clone();
    assert!(asked(&mut data).is_empty());
    let older = Answer {
        tiles: (100..150).map(folder).collect(),
        ..answer([], 150)
    };
    data.answered(before, ListKind::Children, 1, Ok(older));
    data.answered(before, ListKind::Items, 1, Ok(answer(100..200, 300)));
    assert_eq!(data.children.pages, shown);
    assert!(asked(&mut data).is_empty());
    data.reorder_ended(ListKind::Children, Ended::NoAnswer);
    assert_eq!(
        asked(&mut data),
        [(ListKind::Children, 1), (ListKind::Items, 1)],
        "asked for again"
    );
}

#[test]
fn one_reload_after_the_last_answer_reads_both_lists() {
    // The second changed nothing a tile shows, and the library says the grid is to be read.
    for (moved, end) in [(true, Ended::Answered), (false, Ended::Reload)] {
        let mut data = with_folders(grid(10, [0]), 5);
        data.shown = Some((0, 15));
        let generation = data.generation;
        let target = if moved { Some(3) } else { None };
        data.reorder_taken(ListKind::Children, &[0], target);
        data.reorder_taken(ListKind::Children, &[0], None);
        data.reorder_ended(ListKind::Children, end);
        data.follow_up();
        assert_eq!(data.generation, generation);
        data.reorder_ended(ListKind::Children, Ended::Answered);
        data.follow_up();
        assert_eq!(data.generation, generation + 1);
        data.info = data::Step::Done;
        data.fields = data::Step::Done;
        assert_eq!(
            asked(&mut data),
            [(ListKind::Children, 0), (ListKind::Items, 0)]
        );
    }
}

#[test]
fn a_recount_while_a_reorder_is_out_is_not_hidden_by_the_tiles_kept() {
    // Of the items, whose putting back leaves the children alone, and of the children.
    for kind in [ListKind::Items, ListKind::Children] {
        let mut data = with_folders(grid(10, [0]), 5);
        data.reorder_taken(kind, &[0], Some(3));
        data.recount_children();
        data.reorder_ended(kind, Ended::NoAnswer);
        assert_eq!(folders(&data), [0, 1, 2, 3, 4]);
        let stale = data.children.pages.values().all(|page| !page.fresh);
        assert!(stale, "{kind:?}: read again");
    }
}

/// [`tile`] of `n` with a title, as a refresh brings it.
fn retitled(n: u64) -> Tile {
    let mut tile = tile(n);
    if let Tile::Item { item } = &mut tile {
        item.title = Some("new".into());
    }
    tile
}

#[test]
fn a_child_step_lost_under_a_viewer_keeps_what_was_refreshed_under_it() {
    let mut data = with_folders(grid(300, [0]), 5);
    data.reorder_taken(ListKind::Children, &[0], Some(2));
    data.viewers.insert(VIEWER);
    data.reorder_ended(ListKind::Children, Ended::NoAnswer);
    data.store(ListKind::Items, 0, (0..100).map(retitled).collect());
    let items = data.items.pages.clone();
    data.close_viewer(VIEWER);
    assert_eq!(folders(&data), [0, 1, 2, 3, 4]);
    assert_eq!(data.items.pages, items);
}

#[test]
fn a_child_step_lost_under_a_viewer_goes_back_whatever_item_departed() {
    let mut data = with_folders(grid(300, [0]), 5);
    data.reorder_taken(ListKind::Children, &[0], Some(2));
    data.viewers.insert(VIEWER);
    data.reorder_ended(ListKind::Children, Ended::NoAnswer);
    // One on a page read since, which the tiles kept would not hold.
    data.store(ListKind::Items, 1, (100..200).map(tile).collect());
    data.command_taken(id(150), Change::MoveToTrash);
    data.command_answered(id(150), Change::MoveToTrash, &Ok(()));
    assert_eq!(data.departed.len(), 1);
    data.close_viewer(VIEWER);
    assert_eq!(folders(&data), [0, 1, 2, 3, 4]);
    assert_eq!(data.items.total, Some(299));
}

#[test]
fn items_put_back_at_a_viewers_closing_are_read_again() {
    let mut data = grid(300, [0]);
    let pages = data.items.pages.clone();
    data.reorder_taken(ListKind::Items, &[0], Some(5));
    data.viewers.insert(VIEWER);
    data.reorder_ended(ListKind::Items, Ended::NoAnswer);
    data.close_viewer(VIEWER);
    assert_eq!(data.items.pages[&0].tiles, pages[&0].tiles);
    assert_eq!(pages_asked(&mut data), [0, 1]);
}

#[test]
fn a_child_reorder_and_an_item_reorder_out_at_once_both_go_back() {
    let mut data = with_folders(grid(10, [0]), 5);
    let pages = (data.children.pages.clone(), data.items.pages.clone());
    data.reorder_taken(ListKind::Children, &[0], Some(3));
    data.reorder_taken(ListKind::Items, &[0], Some(3));
    assert_eq!(folders(&data), [1, 2, 0, 3, 4]);
    assert_eq!(loaded(&data)[0], (0, id(1)));
    data.reorder_ended(ListKind::Children, Ended::NoAnswer);
    assert_eq!(folders(&data), [1, 2, 0, 3, 4], "one is still out");
    data.reorder_ended(ListKind::Items, Ended::NoAnswer);
    assert_eq!((data.children.pages, data.items.pages), pages);
}
