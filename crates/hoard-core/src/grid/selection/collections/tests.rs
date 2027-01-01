//! A selection of collections over a place of the test's own: the test says when a page is
//! answered, and how.

use std::collections::{BTreeMap, BTreeSet};

use super::*;
use crate::api::ClientError;
use crate::grid::Answer;
use crate::grid::data::{Job, ListKind, Step};
use crate::grid::placing::Ended;
use crate::grid::records::{
    GridChild, GridItem, GridOrder, GridSearch, ItemKind, SelectedSensitive, SelectionSize,
    SelectionState, SelectionSummaryState,
};
use crate::http::HttpError;
use crate::query::TextUnits;

const HOME: Place = Place::Collection { id: 7 };
const VIEWER: u64 = 1;

fn folder(id: i64) -> Tile {
    let kinds = [ChildKind::Regular, ChildKind::Smart];
    Tile::Child {
        child: GridChild {
            id,
            name: id.to_string(),
            kind: kinds[id as usize % 2],
            item_count: None,
        },
    }
}

fn item(n: u64) -> Tile {
    Tile::Item {
        item: GridItem {
            id: hoard_api::ItemId::from_bytes(u128::from(n).to_be_bytes()).to_string(),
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

fn run(first: u64, count: u64) -> Run {
    Run { first, count }
}

/// The library's place, and the grid over it.
struct World {
    data: Data,
    /// The collections in the place, in their order.
    list: Vec<i64>,
    items: u64,
    /// The pages asked for and not answered.
    reads: Vec<(u64, Job)>,
}

impl World {
    /// The grid of `place` with the collections 0 to `count`, whose first pages are loaded.
    fn new(place: Place, count: i64, items: u64) -> World {
        let mut data = Data::new(place, None);
        if matches!(place, Place::Collection { .. }) {
            data.learn_collection(ShellCollectionKind::Regular, None);
        }
        let mut world = World {
            data,
            list: (0..count).collect(),
            items,
            reads: Vec::new(),
        };
        world.show(0);
        world
    }

    /// What follows every change, as `Inner::mutate` and `Inner::pump` do it.
    fn follow(&mut self) {
        loop {
            self.data.follow_up();
            let jobs = self.data.plan();
            if jobs.is_empty() {
                return;
            }
            for job in jobs {
                match job {
                    Job::Info => self.data.info = Step::Done,
                    Job::Fields => self.data.fields = Step::Done,
                    page => self.reads.push((self.data.generation, page)),
                }
            }
        }
    }

    fn change<R>(&mut self, change: impl FnOnce(&mut Data) -> R) -> R {
        let result = change(&mut self.data);
        self.follow();
        result
    }

    fn answer(&mut self, read: usize, failed: bool) {
        let (generation, job) = self.reads.remove(read);
        let Job::Page {
            list,
            page,
            offset,
            limit,
            departures,
            ..
        } = job
        else {
            unreachable!("only pages wait")
        };
        let (offset, limit) = (offset as usize, limit as usize);
        let (total, tiles) = match list {
            ListKind::Children => {
                let ids = self.list.iter().skip(offset).take(limit);
                (self.list.len() as u64, ids.map(|id| folder(*id)).collect())
            }
            ListKind::Items => {
                let items = (0..self.items).skip(offset).take(limit);
                (self.items, items.map(item).collect())
            }
        };
        let answer = Answer {
            total,
            until: Some(9),
            tiles,
            orders: None,
            unseen: None,
        };
        let failure = || ClientError::Http(HttpError::Timeout { detail: "x".into() });
        let answer = if failed { Err(failure()) } else { Ok(answer) };
        self.change(|data| data.answered((generation, departures), list, page, answer));
    }

    fn land_all(&mut self) {
        while !self.reads.is_empty() {
            self.answer(0, false);
        }
    }

    fn show(&mut self, first: u64) {
        self.change(|data| data.shown = Some((first, 20)));
        self.land_all();
    }

    fn select(&mut self, first: u64, last: u64, selected: bool) {
        self.change(|data| data.select_children(first, last, selected));
    }

    fn toggle(&mut self, position: u64) {
        self.change(|data| data.toggle_child(position));
    }

    fn state(&self) -> SelectionState {
        self.data.state.selection.clone().expect("a selection")
    }

    fn holds(&self) -> (Selecting, u64) {
        (self.state().holds, self.state().count)
    }

    fn all_selected(&self) -> Vec<Run> {
        self.data.selected_children_in(0, u64::MAX)
    }

    fn selected(&self) -> Vec<i64> {
        self.data.selected_collections()
    }
}

#[test]
fn loaded_folder_tiles_are_selected_and_taken_out_in_the_call() {
    for (place, items) in [(Place::Collections, 0), (HOME, 5)] {
        let mut world = World::new(place, 10, items);
        world.select(6, 3, true);
        assert_eq!(world.holds(), (Selecting::Collections, 4));
        assert_eq!(world.state().version, 1);
        world.toggle(4);
        world.toggle(8);
        assert_eq!(world.all_selected(), [run(3, 1), run(5, 2), run(8, 1)]);
        assert_eq!(world.data.selected_children_in(6, 2), [run(6, 1)]);
        assert_eq!(world.selected(), [3, 5, 6, 8]);
        assert_eq!(world.state().version, 3);
        // What changes nothing.
        world.select(5, 6, true);
        world.select(0, 2, false);
        world.select(10, 30, true);
        world.change(Data::begin_selecting);
        assert_eq!(world.state().version, 3);
        assert!(!world.state().reading);
        // Items among the positions, and what is past the end.
        world.select(9, 40, true);
        assert_eq!(world.selected(), [3, 5, 6, 8, 9]);
        assert!(world.data.selected_in(0, 100).is_empty());
        world.change(Data::end_selecting);
        assert_eq!(world.data.state.selection, None);
        assert!(world.all_selected().is_empty() && world.selected().is_empty());
        assert_eq!(world.data.selection_version, 5);
    }
}

#[test]
fn a_selection_holds_one_kind_until_the_last_is_taken_out() {
    let mut world = World::new(HOME, 4, 5);
    world.change(|data| data.select(4, 5, true));
    assert_eq!(world.holds(), (Selecting::Items, 2));
    let before = world.state();
    world.select(0, 3, true);
    world.toggle(1);
    assert_eq!(world.state(), before);
    assert!(world.all_selected().is_empty());

    world.change(|data| data.select(4, 5, false));
    assert_eq!(world.holds(), (Selecting::Nothing, 0));
    world.toggle(1);
    assert_eq!(world.holds(), (Selecting::Collections, 1));
    let before = world.state();
    world.change(|data| data.select(0, 8, true));
    world.change(|data| data.toggle(6));
    assert_eq!(world.state(), before);
    assert!(world.data.selected_in(0, 100).is_empty());

    world.toggle(1);
    assert_eq!(world.holds(), (Selecting::Nothing, 0));
    world.change(|data| data.toggle(6));
    assert_eq!(world.holds(), (Selecting::Items, 1));

    // Everything, less each item.
    world.change(Data::select_all);
    world.change(|data| data.select(4, 8, false));
    assert_eq!(world.holds(), (Selecting::Nothing, 0));
    world.toggle(0);
    assert_eq!(world.holds(), (Selecting::Collections, 1));
    assert!(!world.state().everything);
}

#[test]
fn select_all_is_of_the_kind_held_and_else_of_the_items_there_are() {
    for (place, items, expected) in [
        (Place::Collections, 0, Selecting::Collections),
        (HOME, 0, Selecting::Collections),
        (HOME, 5, Selecting::Items),
    ] {
        let mut world = World::new(place, 4, items);
        world.change(Data::select_all);
        assert_eq!(world.state().holds, expected, "{place:?}, {items} items");
        assert_eq!(world.state().everything, expected == Selecting::Items);
    }
    let mut world = World::new(HOME, 4, 5);
    world.toggle(2);
    world.change(Data::select_all);
    assert_eq!(world.holds(), (Selecting::Collections, 4));
}

#[test]
fn tiles_not_loaded_are_read_and_then_selected() {
    let mut world = World::new(HOME, 950, 0);
    world.select(150, 720, true);
    let state = world.state();
    assert_eq!((state.count, state.reading), (571, true));
    assert_eq!(world.all_selected(), [run(150, 571)]);
    let known: Vec<i64> = (150..200).collect();
    assert_eq!(world.selected(), known, "those loaded");
    world.select(300, 399, false);
    world.toggle(640);
    assert_eq!(world.state().count, 470);
    assert_eq!(world.reads.len(), 2, "under the limit of reads");
    world.land_all();
    let state = world.state();
    assert_eq!((state.count, state.reading), (470, false));
    assert!(!state.range_lost);
    let left = (150..721).filter(|id| !(300..400).contains(id) && *id != 640);
    assert_eq!(world.selected(), left.collect::<Vec<i64>>());

    world.change(Data::select_all);
    assert_eq!(world.selected(), world.list);
}

#[test]
fn every_call_is_as_a_plain_set_has_it_whatever_the_order_of_the_answers() {
    for sequence in 0..60 {
        let mut seed = sequence;
        let mut next = |bound: u64| {
            seed = (seed * 6_364_136_223 + 1_442_695_041) % 1_000_000_007;
            seed % bound
        };
        let count = 200 + next(500);
        let mut world = World::new(HOME, count as i64, 0);
        // Each collection is at the position of its number.
        let mut plain: BTreeSet<u64> = BTreeSet::new();
        // What was asked of the tiles not loaded.
        let mut asked: BTreeMap<u64, bool> = BTreeMap::new();
        for step in 0..60 {
            let loaded = |world: &World, at| world.data.tile_at(at) != Tile::Waiting;
            let mut call = |world: &World, range: Range<u64>, selected: bool| {
                for at in range {
                    if !loaded(world, at) {
                        asked.insert(at, selected);
                    } else if selected {
                        plain.insert(at);
                    } else {
                        plain.remove(&at);
                    }
                }
            };
            match next(10) {
                0..=3 => {
                    let (a, b) = (next(count), next(count));
                    let selected = next(3) > 0;
                    call(&world, a.min(b)..a.max(b) + 1, selected);
                    world.select(a, b, selected);
                }
                4 => {
                    let at = next(count);
                    let selected = world.data.selected_children_in(at, 1).is_empty();
                    call(&world, at..at + 1, selected);
                    world.toggle(at);
                }
                5 => {
                    call(&world, 0..count, true);
                    world.change(Data::select_all);
                }
                6 => {
                    asked.clear();
                    world.change(|data| drop(data.reload()));
                }
                7 => world.change(|data| data.shown = Some((next(count), 20))),
                _ if !world.reads.is_empty() => {
                    let read = next(world.reads.len() as u64) as usize;
                    world.answer(read, false);
                    for at in asked.keys().copied().collect::<Vec<_>>() {
                        if loaded(&world, at) {
                            if asked.remove(&at) == Some(true) {
                                plain.insert(at);
                            } else {
                                plain.remove(&at);
                            }
                        }
                    }
                }
                _ => {}
            }
            let Some(state) = world.data.state.selection.clone() else {
                continue;
            };
            let what = format!("sequence {sequence}, step {step}");
            let settled = plain.iter().filter(|at| !asked.contains_key(at)).count();
            let adding = asked.values().filter(|selected| **selected).count();
            assert_eq!(state.count, (settled + adding) as u64, "{what}");
            assert!(state.reading || adding == 0, "{what}");
            assert!(!state.reading || !asked.is_empty(), "{what}");
            let shown = |at: &u64| {
                if loaded(&world, *at) {
                    plain.contains(at)
                } else {
                    asked.get(at) == Some(&true)
                }
            };
            let shown = joined((0..count).filter(shown).map(|at| at..at + 1).collect());
            let shown: Vec<Run> = shown
                .iter()
                .map(|r| run(r.start, r.end - r.start))
                .collect();
            assert_eq!(world.all_selected(), shown, "{what}");
        }
        world.land_all();
        for (at, selected) in asked {
            if selected {
                plain.insert(at);
            } else {
                plain.remove(&at);
            }
        }
        let plain: Vec<i64> = plain.into_iter().map(|at| at as i64).collect();
        assert_eq!(world.selected(), plain);
        assert!((world.data.state.selection.as_ref()).is_none_or(|state| !state.reading));
    }
}

#[test]
fn what_moves_the_tiles_or_cannot_be_read_gives_up_those_not_read() {
    type Cause = fn(&mut World);
    let causes: [(&str, Cause); 6] = [
        ("a reload", |world| world.change(|data| drop(data.reload()))),
        ("a new order", |world| {
            world.change(|data| data.install_order(GridOrder::Random { seed: 1 }))
        }),
        ("a reorder", |world| {
            world.change(|data| data.reorder_taken(ListKind::Children, &[3], Some(0)));
        }),
        ("a page that cannot be read", |world| world.answer(0, true)),
        ("another count", |world| {
            world.list.remove(0);
            world.answer(0, false);
        }),
        ("a failed reload", |world| {
            world.change(|data| drop(data.reload()));
            world.select(250, 260, true);
            while !world.reads.is_empty() {
                world.answer(0, true);
            }
        }),
    ];
    for (what, cause) in causes {
        let mut world = World::new(HOME, 500, 0);
        world.select(150, 420, true);
        assert!(world.state().reading);
        let version = world.state().version;
        cause(&mut world);
        let state = world.state();
        assert!(state.range_lost && !state.reading, "{what}");
        assert_eq!(state.count, 50, "{what}: what was loaded stays");
        assert!(state.version > version, "{what}");
        // Until the next change.
        world.select(0, 0, true);
        assert!(!world.state().range_lost, "{what}");
    }
}

#[test]
fn a_reorder_that_goes_back_gives_up_what_was_asked_for_meanwhile() {
    let mut world = World::new(HOME, 500, 0);
    world.toggle(150);
    // Its pages wait for the reorder.
    world.change(|data| data.reorder_taken(ListKind::Children, &[3], Some(0)));
    world.select(300, 310, true);
    assert!(world.state().reading);
    world.change(|data| data.reorder_ended(ListKind::Children, Ended::NoAnswer));
    assert!(world.state().range_lost);
    world.land_all();
    assert_eq!(world.selected(), [150]);
}

#[test]
fn a_page_that_could_not_be_read_is_tried_again_by_the_next_call() {
    let mut world = World::new(HOME, 300, 0);
    world.change(Data::select_all);
    world.answer(0, true);
    assert!(world.state().range_lost && world.reads.is_empty());
    world.change(Data::select_all);
    assert!(!world.state().range_lost);
    world.land_all();
    assert_eq!(world.selected(), world.list);
}

#[test]
fn what_is_asked_for_during_a_reload_stands_if_it_finds_as_many() {
    for fewer in [false, true] {
        let mut world = World::new(HOME, 500, 0);
        world.change(|data| drop(data.reload()));
        world.change(Data::select_all);
        assert_eq!(world.holds(), (Selecting::Collections, 500));
        if fewer {
            world.list.truncate(499);
        }
        world.land_all();
        assert_eq!(world.state().range_lost, fewer);
        let left = if fewer { 200 } else { 500 };
        assert_eq!(world.selected(), world.list[..left]);
    }
}

#[test]
fn a_tile_taken_out_before_it_is_read_again_goes_when_it_is() {
    let mut world = World::new(Place::Collections, 500, 0);
    world.show(450);
    world.select(440, 449, true);
    world.show(0);
    world.change(|data| drop(data.reload()));
    // The first page alone: the others of before are dropped.
    world.answer(0, false);
    assert_eq!(world.data.tile_at(445), Tile::Waiting);
    assert_eq!(world.holds(), (Selecting::Collections, 10));
    assert!(world.all_selected().is_empty());
    world.select(445, 480, false);
    assert_eq!(world.state().count, 5);
    assert_eq!(world.selected(), [440, 441, 442, 443, 444]);
    assert!(world.state().reading);
    // Or be selected again, which counts none twice.
    world.select(446, 446, true);
    assert_eq!(world.state().count, 6);
    world.land_all();
    assert_eq!(world.selected(), [440, 441, 442, 443, 444, 446]);
    assert!(!world.state().reading);
}

#[test]
fn the_collections_are_given_in_the_grids_order_after_a_reorder_too() {
    let mut world = World::new(Place::Collections, 250, 0);
    for at in [9, 2, 240, 5] {
        world.show(at);
        world.toggle(at);
    }
    assert_eq!(world.selected(), [2, 5, 9, 240]);
    // With the tile of the last not loaded.
    world.show(0);
    world.change(|data| drop(data.reload()));
    world.answer(0, false);
    assert_eq!(world.data.tile_at(240), Tile::Waiting);
    world.change(|data| data.reorder_taken(ListKind::Children, &[9], Some(0)));
    assert_eq!(world.selected(), [9, 2, 5, 240]);
    world.change(|data| data.reorder_taken(ListKind::Children, &[3], Some(250)));
    assert_eq!(world.selected(), [9, 5, 240, 2]);
    assert_eq!(world.all_selected(), [run(0, 1), run(5, 1), run(249, 1)]);
    for _ in 0..2 {
        world.change(|data| data.reorder_ended(ListKind::Children, Ended::NoAnswer));
    }
    assert_eq!(world.selected(), [2, 5, 9, 240]);
    world.land_all();
    assert_eq!(world.all_selected().last(), Some(&run(240, 1)));
}

#[test]
fn it_lasts_through_a_reload_a_new_order_and_a_viewer_and_ends_with_a_search() {
    let mut world = World::new(HOME, 250, 5);
    world.select(150, 159, true);
    let (version, selected) = (world.state().version, world.selected());
    let changes: [fn(&mut Data); 3] = [
        |data| drop(data.reload()),
        |data| data.install_order(GridOrder::Random { seed: 1 }),
        |data| {
            data.viewers.insert(VIEWER);
            data.close_viewer(VIEWER);
        },
    ];
    for change in changes {
        world.change(change);
        assert_eq!(world.state().count, 10);
        world.land_all();
        assert_eq!(world.selected(), selected);
        assert_eq!(world.state().version, version);
    }
    let search = GridSearch {
        text: "red".into(),
        everywhere: false,
    };
    (world.data)
        .set_search(Some(search), TextUnits::Utf8)
        .unwrap();
    world.follow();
    assert_eq!(world.data.state.selection, None);
}

#[test]
fn one_that_left_the_children_leaves_the_selection_once_every_page_is_read() {
    let mut world = World::new(Place::Collections, 450, 0);
    world.change(Data::select_all);
    world.land_all();
    world.list.retain(|id| ![10, 20, 449].contains(id));
    // One that stays, on another page than before.
    world.list.push(20);
    world.change(|data| drop(data.reload()));
    while world.reads.len() > 1 {
        world.answer(0, false);
        assert_eq!(world.state().count, 450, "until all are read");
    }
    world.land_all();
    assert_eq!(world.selected(), world.list);
    assert_eq!(world.holds(), (Selecting::Collections, 448));

    world.list.clear();
    world.change(|data| drop(data.reload()));
    world.land_all();
    assert_eq!(world.holds(), (Selecting::Nothing, 0));
}

#[test]
fn one_that_moved_between_two_reads_of_the_pages_does_not_leave() {
    // Moved to a page read before, by itself or with one taken out.
    for fewer in [false, true] {
        let mut world = World::new(Place::Collections, 300, 0);
        world.show(250);
        world.toggle(250);
        world.show(0);
        world.change(|data| drop(data.reload()));
        world.answer(0, false);
        world.list.retain(|id| *id != 250);
        world.list.insert(0, 250);
        if fewer {
            world.list.pop();
        }
        world.land_all();
        assert_eq!(world.selected(), [250]);
        world.change(|data| drop(data.reload()));
        world.land_all();
        assert_eq!(world.all_selected(), [run(0, 1)]);
    }
}

#[test]
fn one_passed_over_as_another_came_in_between_two_reads_does_not_leave() {
    let mut world = World::new(Place::Collections, 300, 0);
    world.select(199, 199, true);
    world.land_all();
    world.change(|data| drop(data.reload()));
    world.answer(0, false);
    // The last page, then one comes before the second is read, which ends one earlier.
    world.answer(1, false);
    world.list.insert(100, 1000);
    world.land_all();
    assert_eq!(world.data.tile_at(199), folder(198));
    assert_eq!(world.selected(), [199]);
}

#[test]
fn no_more_are_selected_than_a_request_can_name() {
    let count = MOST + 50;
    let mut world = World::new(Place::Collections, count as i64, 0);
    world.change(Data::select_all);
    assert_eq!(world.state().count, MOST);
    assert_eq!(world.all_selected(), [run(0, MOST)]);
    assert_eq!(world.state().size, SelectionSize::Fits);
    world.select(20, 29, false);
    world.select(MOST - 5, count - 1, true);
    assert_eq!(world.state().count, MOST);
    assert_eq!(world.all_selected(), [run(0, 20), run(30, MOST - 20)]);
    // Those loaded count as well.
    world.select(20, 29, true);
    assert_eq!(world.state().count, MOST);
    assert!(world.data.selected_children_in(20, 10).is_empty());
}

#[test]
fn what_is_said_of_items_is_not_said_of_collections() {
    let mut world = World::new(HOME, 250, 5);
    world.select(0, 249, true);
    world.change(|data| data.summarise_selection(true));
    for _ in 0..2 {
        let state = world.state();
        assert!(!state.everything);
        assert_eq!(state.size, SelectionSize::Fits);
        assert_eq!(state.sensitive, SelectedSensitive::None);
        assert_eq!(state.summary, SelectionSummaryState::None);
        assert!(world.data.selected().is_none());
        assert!(world.data.next_summary().is_none());
        assert!(world.data.next_range().is_none());
        world.land_all();
    }
}

#[test]
fn nothing_is_selected_where_the_children_are_no_collections() {
    let mut smart = World::new(HOME, 3, 5);
    smart.change(|data| data.learn_collection(ShellCollectionKind::Smart, None));
    let mut searched = World::new(Place::Collections, 3, 0);
    // Unfinished, so that the place is still shown.
    let search = GridSearch {
        text: "(".into(),
        everywhere: false,
    };
    (searched.data)
        .set_search(Some(search), TextUnits::Utf8)
        .unwrap();
    for (what, mut world) in [
        ("a tag", World::new(Place::Tag { id: 1 }, 3, 5)),
        ("the top level of tags", World::new(Place::Tags, 3, 0)),
        ("every item", World::new(Place::All, 0, 5)),
        ("a smart collection", smart),
        ("a search", searched),
    ] {
        world.select(0, 2, true);
        world.toggle(1);
        assert_eq!(world.data.state.selection, None, "{what}");
        world.change(Data::select_all);
        assert_ne!(world.state().holds, Selecting::Collections, "{what}");
    }
}
