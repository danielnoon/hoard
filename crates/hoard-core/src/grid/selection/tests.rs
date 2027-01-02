//! A selection over a library of the test's own: the test says when a page, a range and a
//! command are answered, so that every order of them can be made.

use std::collections::BTreeSet;
use std::time::Duration;

use hoard_api::Place as ApiPlace;
use tokio::sync::{mpsc, oneshot};

use super::*;
use crate::grid::Answer;
use crate::grid::data::{Job, ListKind, Step};
use crate::grid::records::{
    ChildKind, GridChild, GridFailure, GridItem, GridOrder, GridSearch, ItemKind,
};
use crate::grid::search::SearchOutcome;
use crate::http::{
    HttpClient, HttpError, HttpRequest, HttpResponse, HttpResponseHead, OpenResponse,
    StreamTimeouts,
};
use crate::query::TextUnits;
use crate::shell::{Place, ShellCollectionKind};
use crate::states::{Change, StateError};

const MINE: i64 = 1;
const OTHER: i64 = 2;
const VIEWER: u64 = 1;
const MOST: u64 = SELECTION_IDS as u64;

fn id(n: usize) -> ItemId {
    ItemId::from_bytes((n as u128).to_be_bytes())
}

fn number(id: ItemId) -> usize {
    u128::from_be_bytes(*id.as_bytes()) as usize
}

fn tile(n: usize, sensitive: bool) -> Tile {
    Tile::Item {
        item: GridItem {
            id: id(n).to_string(),
            kind: ItemKind::Image,
            title: None,
            duration_ms: None,
            page_count: 1,
            has_original: false,
            sensitive,
            thumbnail: None,
            sort_value: None,
        },
    }
}

fn run(first: u64, count: u64) -> Run {
    Run { first, count }
}

/// The library, and the grid over it.
pub(in crate::grid) struct World {
    pub(in crate::grid) data: Data,
    /// The items there are, in the order they were added.
    items: Vec<usize>,
    sensitive: BTreeSet<usize>,
    /// What the grid's positions name: the items as its first read found them, and the
    /// departed.
    run: Vec<usize>,
    /// The pages asked for and not answered.
    pub(in crate::grid) reads: Vec<(u64, Job)>,
    /// The ranges asked for and not answered.
    pub(in crate::grid) ranges: Vec<Weak<RangeRead>>,
    /// The query a smart collection's items are read by.
    query: Option<String>,
}

impl World {
    pub(in crate::grid) fn new(count: usize) -> World {
        World::of(Data::new(Place::All, None), count)
    }

    /// `data` over `count` items, whose first pages are loaded.
    fn of(data: Data, count: usize) -> World {
        World::read_by(data, count, None)
    }

    /// As [`World::of`], the items read by a smart collection's `query`.
    fn read_by(data: Data, count: usize, query: Option<String>) -> World {
        let mut world = World {
            data,
            items: (0..count).collect(),
            sensitive: BTreeSet::new(),
            run: Vec::new(),
            reads: Vec::new(),
            ranges: Vec::new(),
            query,
        };
        world.show(0);
        world
    }

    /// The library's items in the order `sort`.
    fn list(&self, sort: Option<&str>) -> Vec<usize> {
        let mut list = self.items.clone();
        if let Some(seed) = sort.and_then(|sort| sort.strip_prefix("random:")) {
            let seed: u64 = seed.parse().unwrap();
            list.sort_by_key(|n| Random(seed ^ (*n as u64) << 20).next());
        }
        list
    }

    /// What follows every change, as `Inner::mutate` and `Inner::pump` do it.
    pub(in crate::grid) fn follow(&mut self) {
        self.data.follow_up();
        loop {
            let jobs = self.data.plan();
            if jobs.is_empty() {
                break;
            }
            for job in jobs {
                match job {
                    Job::Info => self.data.info = Step::Done,
                    Job::Fields => self.data.fields = Step::Done,
                    page => self.reads.push((self.data.generation, page)),
                }
            }
            self.data.follow_up();
        }
        while let Some(range) = self.data.next_range() {
            self.ranges.push(range);
            // The grid reads one at a time; here they may answer in any order.
            self.data.range_out = false;
        }
    }

    /// The library answers a page now.
    pub(in crate::grid) fn land(&mut self, read: usize) {
        let (generation, job) = self.reads.remove(read);
        let Job::Page {
            page,
            offset,
            limit,
            departures,
            ..
        } = job
        else {
            unreachable!("only pages wait")
        };
        let sort = self.data.read_sort().map(|sort| sort.to_string());
        let list = self.list(sort.as_deref());
        let sort = sort.unwrap_or("added:desc".into());
        let answer = Answer {
            total: list.len() as u64,
            until: Some(9),
            tiles: (list.iter().skip(offset as usize).take(limit as usize))
                .map(|n| tile(*n, self.sensitive.contains(n)))
                .collect(),
            orders: Some((sort, "added:desc".into())),
            unseen: None,
            query: self.query.clone(),
        };
        let first = generation == self.data.generation && !self.data.items.learned;
        let asked = (generation, departures);
        (self.data).answered(asked, ListKind::Items, page, Ok(answer));
        if first && self.data.items.learned {
            self.run = list;
            for (at, tile) in &self.data.departed {
                self.run.insert(*at as usize, number(tile.item()));
            }
        }
        self.follow();
    }

    fn land_all(&mut self) {
        while !self.reads.is_empty() {
            self.land(0);
        }
    }

    pub(in crate::grid) fn show(&mut self, first: u64) {
        self.data.shown = Some((first, 20));
        self.follow();
        self.land_all();
    }

    pub(in crate::grid) fn select(&mut self, first: u64, last: u64, selected: bool) {
        self.data.select(first, last, selected);
        self.follow();
    }

    /// The library answers a range now. Returns the items, if it stands.
    pub(in crate::grid) fn answer(&mut self, range: usize) -> Option<Vec<usize>> {
        let range = self.ranges.remove(range);
        let mut stood = None;
        let end = match range.upgrade() {
            None => RangeEnd::Failed,
            Some(read) => {
                let list = self.list(read.of.sort.as_deref());
                let served = list.iter().skip(read.offset as usize);
                let served: Vec<usize> = served.take(read.count as usize).copied().collect();
                let ids: Vec<ItemId> = served.iter().map(|n| id(*n)).collect();
                if read.stands(&ids, &[list.len() as u64]) {
                    read.tell(Some(ids.clone()));
                    stood = Some(served);
                    RangeEnd::Items(ids)
                } else {
                    read.tell(None);
                    RangeEnd::Lost
                }
            }
        };
        self.data.range_read(&range, end);
        self.follow();
        stood
    }

    pub(in crate::grid) fn fail(&mut self, range: usize) {
        let range = self.ranges.remove(range);
        self.data.range_read(&range, RangeEnd::Failed);
        self.follow();
    }

    /// Moves the item to the Trash by a command of this device's.
    fn trash(&mut self, n: usize) {
        self.take_out(n, Change::MoveToTrash);
    }

    /// The same by a `change` that takes an item out.
    fn take_out(&mut self, n: usize, change: Change) {
        self.data.command_taken(id(n), change);
        self.items.retain(|item| *item != n);
        (self.data).command_answered(id(n), change, &Ok(()));
        self.data
            .items_changed(&[id(n)], &[ApiPlace::All], Some(MINE), MINE);
        self.follow();
    }

    /// The last viewer closes: the run is without the departed.
    fn close_viewer(&mut self) {
        let mut at = 0;
        self.run.retain(|_| {
            at += 1;
            !self.data.departed.contains_key(&(at - 1))
        });
        self.data.close_viewer(VIEWER);
        self.follow();
    }

    fn state(&self) -> SelectionState {
        self.data.state.selection.clone().expect("a selection")
    }

    fn count(&self) -> u64 {
        self.state().count
    }

    fn all_selected(&self) -> Vec<Run> {
        self.data.selected_in(0, u64::MAX)
    }

    /// How many ranges are not known.
    pub(in crate::grid) fn unread(&self) -> usize {
        (self.data.selection.as_ref()).map_or(0, |selection| selection.unread.len())
    }

    /// The items of the set, the picked or those taken out.
    pub(in crate::grid) fn set(&self) -> BTreeSet<usize> {
        let named = &self.data.selection.as_ref().unwrap().named;
        (named.iter().filter(|(_, named)| named.held))
            .map(|(id, _)| number(*id))
            .collect()
    }
}

#[test]
fn loaded_tiles_are_selected_and_taken_out_in_the_call() {
    let mut world = World::new(50);
    assert_eq!(world.data.state.selection, None);
    assert!(world.data.selected().is_none());
    world.data.begin_selecting();
    world.follow();
    assert_eq!(world.count(), 0);
    assert!(world.data.selected().is_none(), "nothing is selected");

    world.select(3, 6, true);
    assert_eq!(world.all_selected(), [run(3, 4)]);
    world.data.toggle(4);
    world.data.toggle(9);
    world.data.begin_selecting();
    world.follow();
    assert_eq!(world.all_selected(), [run(3, 1), run(5, 2), run(9, 1)]);
    assert_eq!(world.data.selected_in(6, 3), [run(6, 1)]);
    assert_eq!((world.count(), world.state().reading), (4, false));
    // Backwards, and past the end.
    world.select(60, 48, true);
    assert_eq!(world.set(), [3, 5, 6, 9, 48, 49].into());

    world.data.select_all();
    world.select(10, 11, false);
    assert_eq!(world.all_selected(), [run(0, 10), run(12, 38)]);
    assert!(world.state().everything);
    assert_eq!(world.count(), 48);
    world.data.end_selecting();
    world.follow();
    assert_eq!(world.data.state.selection, None);
    assert!(world.all_selected().is_empty());
    assert!(world.ranges.is_empty(), "all was loaded");
}

#[test]
fn taking_the_last_item_out_ends_the_selection() {
    let mut world = World::new(50);
    let over = |world: &mut World| {
        world.follow();
        world.data.state.selection.is_none()
    };
    // Begun with nothing selected it waits, and a call that changes nothing leaves it so.
    world.data.begin_selecting();
    world.select(3, 6, false);
    assert!(!over(&mut world));

    let before = world.data.selection_version;
    world.data.toggle(4);
    world.data.toggle(9);
    world.data.toggle(4);
    assert!(!over(&mut world), "one is left");
    world.data.toggle(9);
    assert!(over(&mut world));
    assert_eq!(world.data.selection_version, before + 4);
    assert!(world.all_selected().is_empty());

    world.select(3, 6, true);
    world.select(0, 20, false);
    assert!(over(&mut world));

    // Everything, less every item.
    world.data.select_all();
    world.select(0, 48, false);
    assert!(!over(&mut world));
    let version = world.data.selection_version;
    world.data.toggle(49);
    assert!(over(&mut world));
    assert!(world.data.selection_version > version);
}

#[test]
fn a_range_taken_out_whole_ends_the_selection_and_one_given_up_does_not() {
    let mut world = World::new(1000);
    world.select(300, 499, true);
    world.select(300, 499, false);
    assert_eq!(world.data.state.selection, None);
    assert!(world.ranges.iter().all(|range| range.strong_count() == 0));

    world.select(300, 499, true);
    world.items.pop();
    let stood = (0..world.ranges.len()).map(|_| world.answer(0)).last();
    assert_eq!(stood, Some(None));
    assert_eq!((world.count(), world.state().range_lost), (0, true));
}

#[test]
fn the_last_item_this_device_takes_out_of_the_grid_ends_the_selection() {
    for watched in [false, true] {
        for everything in [false, true] {
            let mut world = World::new(if everything { 2 } else { 50 });
            if watched {
                world.data.viewers.insert(VIEWER);
            }
            if everything {
                world.data.select_all();
            } else {
                world.select(0, 1, true);
            }
            world.trash(1);
            world.land_all();
            assert_eq!(world.count(), 1, "one is left");
            let version = world.data.selection_version;
            world.trash(0);
            assert_eq!(world.data.state.selection, None);
            assert!(world.data.selection_version > version);
        }
    }
    // What takes out an item that has departed already takes nothing from the one left.
    let mut world = World::new(2);
    world.data.viewers.insert(VIEWER);
    world.data.select_all();
    world.trash(1);
    world.take_out(1, Change::MarkSensitive);
    assert_eq!(world.count(), 1);
    // One of none selected takes nothing out.
    let mut world = World::new(50);
    world.data.begin_selecting();
    world.trash(3);
    assert_eq!(world.count(), 0);
}

#[test]
fn folder_tiles_are_passed_over() {
    let mut data = Data::new(Place::Tag { id: 4 }, None);
    let child = |id| Tile::Child {
        child: GridChild {
            id,
            name: "c".into(),
            kind: ChildKind::Tag,
            item_count: None,
        },
    };
    data.children.total = Some(3);
    data.children.learned = true;
    data.store(ListKind::Children, 0, (0..3).map(child).collect());
    data.items.total = Some(5);
    data.store(ListKind::Items, 0, (0..5).map(|n| tile(n, false)).collect());
    data.select(1, 4, true);
    assert_eq!(data.selected_in(0, 8), [run(3, 2)]);
    data.toggle(2);
    assert_eq!(
        data.selected_in(0, 8),
        [run(3, 2)],
        "a folder is not selected"
    );
    data.select_all();
    assert_eq!(data.selected_in(0, 8), [run(3, 5)]);
    assert_eq!(data.selected_in(0, 4), [run(3, 1)]);
}

#[test]
fn a_range_is_selected_at_once_and_becomes_its_items() {
    let mut world = World::new(1000);
    world.select(10, 899, true);
    let state = world.state();
    assert_eq!((state.count, state.reading), (890, true));
    assert_eq!(world.all_selected(), [run(10, 890)]);
    let taken = world.data.selected().unwrap();
    assert!(taken.holds(id(20)), "it was loaded");
    assert!(!taken.holds(id(500)), "not known yet");
    assert!(world.answer(0).is_some());
    let state = world.state();
    assert_eq!((state.count, state.reading), (890, false));
    assert_eq!(world.set(), (10..900).collect());
    assert!(taken.holds(id(500)));

    // Taken out again, over tiles never loaded, from a range that has answered.
    world.select(300, 399, false);
    assert_eq!((world.count(), world.state().reading), (790, true));
    assert!(world.answer(0).is_some());
    assert_eq!(world.count(), 790);
    assert!(!world.set().contains(&350));
    assert_eq!(taken.count, 890);
    assert!(taken.holds(id(350)), "it does not change");

    // And out of everything.
    world.data.select_all();
    world.select(500, 599, false);
    assert_eq!(world.count(), 900);
    assert_eq!(world.all_selected(), [run(0, 500), run(600, 400)]);
    let taken = world.data.selected().unwrap();
    world.answer(0);
    assert_eq!(world.count(), 900);
    assert!(!taken.holds(id(550)));
    assert!(taken.holds(id(650)));
}

#[test]
fn a_range_over_ones_picked_before_counts_each_once() {
    let mut world = World::new(1000);
    world.select(500, 599, true);
    world.answer(0);
    world.select(550, 649, true);
    assert_eq!(world.count(), 150);
    world.answer(0);
    assert_eq!(world.count(), 150);
}

#[test]
fn a_range_whose_result_moved_is_given_up() {
    let mut world = World::new(1000);
    world.show(899);
    world.select(10, 899, true);
    // Another device's, which no notice has told of.
    world.items.remove(500);
    assert_eq!(world.answer(0), None);
    let state = world.state();
    assert!(state.range_lost && !state.reading);
    let loaded = world.set();
    assert!(loaded.contains(&10) && loaded.contains(&899) && !loaded.contains(&400));
    assert_eq!(state.count, loaded.len() as u64);
    // A call that changes nothing leaves it so.
    world.select(10, 10, true);
    assert!(world.state().range_lost);
    world.data.toggle(10);
    world.follow();
    assert!(!world.state().range_lost);
}

#[test]
fn a_range_with_an_end_not_loaded_is_proved_by_the_total() {
    // The change is after the range, which its loaded ends would prove.
    for (last, stands) in [(500, false), (20, true)] {
        let mut world = World::new(1000);
        world.show(last);
        if last == 500 {
            world.data.items.pages.remove(&5);
        } else {
            world.data.items.pages.remove(&1);
            world.show(900);
            world.data.items.pages.remove(&0);
            world.data.store(
                ListKind::Items,
                0,
                (0..100)
                    .map(|n| match n {
                        10 | 20 => tile(n, false),
                        _ => Tile::Waiting,
                    })
                    .collect(),
            );
        }
        world.ranges.clear();
        world.select(10, last, true);
        world.items.pop();
        assert_eq!(world.answer(0).is_some(), stands, "to {last}");
        assert_eq!(world.state().range_lost, !stands);
    }
}

#[test]
fn a_range_given_up_leaves_what_an_older_one_said() {
    let mut world = World::new(1000);
    world.select(300, 499, true);
    world.select(400, 699, false);
    assert_eq!(world.count(), 100);
    let removed = world.items.pop();
    // The later first, whose total is another.
    assert_eq!(world.answer(1), None);
    assert_eq!(world.count(), 200, "as the older said");
    world.items.extend(removed);
    assert!(world.answer(0).is_some());
    assert_eq!(world.set(), (300..500).collect());
}

#[test]
fn a_range_that_fails_is_held_as_asked() {
    let mut world = World::new(1000);
    world.select(300, 499, true);
    let version = world.state().version;
    world.fail(0);
    let state = world.state();
    assert_eq!((state.count, state.reading), (200, false));
    assert_eq!((state.range_lost, state.version), (false, version));
    assert_eq!(world.all_selected(), [run(300, 200)]);
}

#[test]
fn a_tile_taken_out_of_a_range_still_being_read_stays_out() {
    let mut world = World::new(1000);
    world.select(300, 499, true);
    world.show(350);
    world.data.toggle(350);
    world.follow();
    assert_eq!(world.count(), 199);
    assert_eq!(world.all_selected(), [run(300, 50), run(351, 149)]);
    world.answer(0);
    assert_eq!(world.count(), 199);
    assert!(!world.set().contains(&350));
    assert_eq!(world.data.selection.as_ref().unwrap().named.len(), 199);
}

#[test]
fn a_tile_taken_out_stays_out_where_a_reload_moves_it_within_the_range() {
    let mut world = World::new(1000);
    world.select(300, 499, true);
    world.show(350);
    world.data.toggle(350);
    world.items.remove(100);
    assert!(world.data.reload().is_none());
    world.follow();
    world.land_all();
    world.show(350);
    assert_eq!(world.run[349], 350);
    assert!(world.data.selected_in(349, 1).is_empty());
}

#[test]
fn a_range_is_carried_through_a_reload_and_a_new_order() {
    let mut world = World::new(1000);
    world.select(300, 499, true);
    assert!(world.data.reload().is_none());
    world.follow();
    // The place still names its items while it is read again.
    world.select(600, 699, true);
    world.land_all();
    assert_eq!(world.all_selected(), [run(300, 200), run(600, 100)]);
    world.data.install_order(GridOrder::Random { seed: 7 });
    world.follow();
    world.select(0, 999, false);
    assert_eq!(world.ranges.len(), 2, "no position names an item yet");
    world.land_all();
    assert!(world.all_selected().is_empty(), "they are other items'");
    assert_eq!(world.count(), 300);
    world.answer(1);
    world.answer(0);
    assert_eq!(world.set(), (300..500).chain(600..700).collect());
    let at = world.run.iter().position(|n| *n == 300).unwrap() as u64;
    world.show(at);
    assert_eq!(world.data.selected_in(at, 1), [run(at, 1)]);
}

#[test]
fn an_item_this_device_takes_out_leaves_and_does_not_come_back() {
    let mut world = World::new(1000);
    world.select(0, 499, true);
    world.show(200);
    // The answer was made before the command, and comes after it.
    let read = world.ranges.remove(0);
    let ids: Vec<ItemId> = (0..500).map(id).collect();
    world.trash(3);
    world.trash(200);
    world.trash(450);
    assert!(read.upgrade().unwrap().stands(&ids, &[1000]));
    world.data.range_read(&read, RangeEnd::Items(ids));
    world.follow();
    let left = |n: &usize| ![3, 200, 450].contains(n);
    assert_eq!(world.set(), (0..500).filter(left).collect());
    assert_eq!(world.count(), 497);

    // A command that was not answered well changes nothing.
    let version = world.state().version;
    let gone = Err(StateError::Gone);
    (world.data).command_answered(id(4), Change::MoveToTrash, &gone);
    (world.data).command_answered(id(4), Change::MarkTriaged, &Ok(()));
    world.follow();
    assert_eq!((world.count(), world.state().version), (497, version));

    // Out of everything: one taken out is no more to be left out.
    world.land_all();
    world.data.select_all();
    world.show(0);
    world.data.toggle(0);
    world.trash(world.run[0]);
    world.land_all();
    assert_eq!((world.count(), world.set().len()), (996, 0));
}

#[test]
fn a_departed_tile_is_passed_over() {
    let mut world = World::new(1000);
    world.data.viewers.insert(VIEWER);
    world.trash(5);
    world.select(4, 299, true);
    assert_eq!(world.count(), 295);
    assert_eq!(world.all_selected(), [run(4, 1), run(6, 294)]);
    assert!(
        world.answer(0).is_some(),
        "asked for at the library's offsets"
    );
    assert_eq!(world.set(), (4..300).filter(|n| *n != 5).collect());
    world.data.select_all();
    assert_eq!(world.all_selected(), [run(0, 5), run(6, 994)]);
    world.data.close_viewer(VIEWER);
    world.follow();
    world.land_all();
    assert_eq!(world.count(), 999);
}

#[test]
fn a_viewer_closed_moves_the_ranges_not_read_with_the_tiles() {
    for fails in [true, false] {
        let mut world = World::new(1000);
        world.select(300, 499, true);
        if fails {
            world.fail(0);
        }
        // Under a later range that is given up in the end.
        world.select(350, 449, false);
        // Answered by the library before the command.
        let first = (!fails).then(|| world.ranges.remove(0));
        world.data.viewers.insert(VIEWER);
        world.trash(2);
        world.close_viewer();
        let left = [run(299, 50), run(449, 50)];
        assert_eq!(world.all_selected(), left);
        world.land_all();
        assert_eq!((world.all_selected(), world.count()), (left.to_vec(), 100));
        assert_eq!(world.answer(0), None, "the total is another");
        assert_eq!(world.all_selected(), [run(299, 200)]);
        world.show(299);
        world.select(299, 299, true);
        assert_eq!(world.count(), 200);
        assert_eq!(world.set(), [300].into());

        if let Some(read) = first {
            let ids = (300..500).map(id).collect();
            world.data.range_read(&read, RangeEnd::Items(ids));
            world.follow();
            assert_eq!(world.set(), (300..500).collect());
        }
    }
}

#[test]
fn a_viewer_closed_moves_where_the_items_of_a_range_are_counted() {
    for answered_before in [true, false] {
        let mut world = World::new(1000);
        world.select(300, 499, true);
        let read = world.ranges.remove(0);
        let ids: Vec<ItemId> = (300..500).map(id).collect();
        world.data.viewers.insert(VIEWER);
        if answered_before {
            world.data.range_read(&read, RangeEnd::Items(ids.clone()));
        }
        world.trash(2);
        world.close_viewer();
        world.land_all();
        if !answered_before {
            world.data.range_read(&read, RangeEnd::Items(ids));
        }
        // The first of them alone is under this one, which is still being read.
        world.select(250, 299, false);
        assert!(world.state().reading);
        assert_eq!(world.count(), 199);
        world.answer(0);
        assert_eq!(world.set(), (301..500).collect());
    }
}

#[test]
fn a_call_that_can_change_nothing_does_nothing() {
    for everything in [false, true] {
        let mut world = World::new(1000);
        if everything {
            world.data.select_all();
        }
        // A range that is given up, with nothing of it loaded.
        world.select(300, 499, !everything);
        let removed = world.items.pop();
        assert_eq!(world.answer(0), None);
        world.items.extend(removed);
        let before = world.state();
        assert!(before.range_lost);
        world.select(600, 799, everything);
        world.select(0, 799, everything);
        assert!(world.ranges.is_empty(), "nothing is read");
        assert_eq!(world.state(), before);

        // One held as asked may be what is taken out.
        world.select(300, 499, !everything);
        world.fail(0);
        world.select(400, 499, everything);
        assert_eq!(world.ranges.len(), 1);
    }
}

#[test]
fn a_selection_that_ended_has_nothing_read_unless_it_was_taken() {
    let mut data = World::new(1000).data;
    data.select(300, 499, true);
    data.end_selecting();
    assert!(data.next_range().is_none());
    data.select(300, 499, true);
    let taken = data.selected().unwrap();
    data.end_selecting();
    let range = data.next_range().expect("it is waited for");
    assert!(data.next_range().is_none(), "one at a time");
    let ids: Vec<ItemId> = (300..500).map(id).collect();
    range.upgrade().unwrap().tell(Some(ids.clone()));
    data.range_read(&range, RangeEnd::Items(ids));
    assert!(data.selection.is_none());
    assert!(taken.holds(id(400)));
}

/// Everything of a grid, as its last first read found it.
fn everything(data: &Data) -> Option<EverythingOf> {
    data.selected().and_then(|names| names.everything)
}

#[test]
fn everything_is_of_the_grid_as_it_was_last_read_through_a_new_order() {
    let mut data = Data::new(Place::All, None);
    data.select_all();
    assert!(data.selected().is_none(), "nothing is read yet");

    let mut world = World::new(300);
    world.data.select_all();
    let read = everything(&world.data).expect("it was read");
    assert_eq!((&read.search, &read.query), (&None, &None));
    assert_eq!((read.sort.as_deref(), read.until), (Some("added:desc"), 9));
    world.data.install_order(GridOrder::Random { seed: 3 });
    world.follow();
    assert_eq!(
        everything(&world.data),
        Some(read),
        "the new one has not answered"
    );
    world.land_all();
    let ordered = everything(&world.data).unwrap();
    assert_eq!(ordered.sort.as_deref(), Some("random:3"));
}

#[test]
fn everything_of_a_smart_collection_is_named_with_the_query_its_items_were_read_by() {
    let smart = ShellCollectionKind::Smart;
    let place = || Data::new(Place::Collection { id: 4 }, None);
    let read_by = Some("title:red".to_owned());
    let other = Some("title:blue".to_owned());

    // The items answer, and then the collection, whose query another device has changed.
    let mut world = World::read_by(place(), 300, read_by.clone());
    world.data.select_all();
    // Its items were read, and not what kind it is.
    assert!(world.data.selected().is_none());
    (world.data).learn_collection(smart, other.clone());
    world.data.note_everything();
    assert_eq!(everything(&world.data).unwrap().query, read_by);

    // The other order.
    let mut data = place();
    data.learn_collection(smart, other);
    let mut world = World::read_by(data, 300, read_by.clone());
    world.data.select_all();
    assert_eq!(everything(&world.data).unwrap().query, read_by);
}

/// A library whose requests the test sees as they come, and answers one by one.
struct Asked(mpsc::UnboundedSender<oneshot::Sender<Result<HttpResponse, HttpError>>>);

#[async_trait::async_trait]
impl HttpClient for Asked {
    async fn send(&self, _: HttpRequest, _: Duration) -> Result<HttpResponse, HttpError> {
        let (answer, wait) = oneshot::channel();
        self.0.send(answer).expect("the test lives");
        wait.await.expect("the test answers")
    }

    async fn open(&self, _: HttpRequest, _: StreamTimeouts) -> Result<OpenResponse, HttpError> {
        std::future::pending().await
    }
}

#[tokio::test]
async fn a_range_whose_read_fails_while_a_command_waits_for_it_is_read_once_more() {
    // One that failed before is read again by the grid for its summary.
    for (again, failed) in [(true, false), (false, false), (true, true), (false, true)] {
        let mut world = World::new(1000);
        world.select(300, 349, true);
        let (http, mut asked) = mpsc::unbounded_channel();
        let reader = RangeReader {
            client: ApiClient::local(Arc::new(Asked(http))),
            place: Place::All,
            utc_offset: 0,
        };
        let selected = Selected {
            names: world.data.selected().unwrap(),
            library: ("lib".into(), MINE),
            reader: reader.clone(),
            grid: Weak::new(),
        };
        let fail = |answer: oneshot::Sender<_>| {
            let detail = "refused".into();
            let _ = answer.send(Err(HttpError::Connect { detail }));
        };

        if failed {
            let mut earlier = Box::pin(reader.read(&world.ranges[0], || false));
            assert!(poll_once(&mut earlier).await.is_none());
            fail(asked.try_recv().expect("the earlier read"));
            assert!(poll_once(&mut earlier).await.is_some());
        }

        // The grid reads the range, and the command waits for that read.
        let mut grid = Box::pin(reader.read(&world.ranges[0], || false));
        assert!(poll_once(&mut grid).await.is_none());
        let first = asked.try_recv().expect("the grid's read");
        let mut command = Box::pin(selected.selection());
        assert!(poll_once(&mut command).await.is_none());
        assert!(asked.try_recv().is_err(), "it waits");

        fail(first);
        let end = poll_once(&mut grid).await;
        assert!(matches!(end, Some(RangeEnd::Failed)), "{end:?}");
        assert!(poll_once(&mut command).await.is_none());
        let second = asked.try_recv().expect("it is read once more");
        if again {
            let ids: Vec<ItemId> = (300..350).map(id).collect();
            let body = serde_json::json!({ "total": 1000, "offset": 300, "until": 9, "ids": ids });
            let _ = second.send(Ok(HttpResponse {
                head: HttpResponseHead {
                    status: 200,
                    headers: Vec::new(),
                },
                body: body.to_string().into_bytes(),
            }));
            let named = poll_once(&mut command).await.expect("it is answered");
            let Ok(ApiSelection::Items(named)) = named else {
                panic!("not the items: {named:?}");
            };
            let named: BTreeSet<ItemId> = named.into_iter().collect();
            assert_eq!(named, ids.into_iter().collect());
        } else {
            fail(second);
            let named = poll_once(&mut command).await.expect("it is answered");
            assert!(
                matches!(named, Err(StateError::NoAnswer { .. })),
                "{named:?}"
            );
        }
        assert!(asked.try_recv().is_err(), "once more alone");
    }
}

/// Polls `future` once: what it came to, or `None` while it waits.
async fn poll_once<T>(future: &mut std::pin::Pin<Box<impl Future<Output = T>>>) -> Option<T> {
    std::future::poll_fn(|cx| {
        std::task::Poll::Ready(match future.as_mut().poll(cx) {
            std::task::Poll::Ready(done) => Some(done),
            std::task::Poll::Pending => None,
        })
    })
    .await
}

#[test]
fn a_new_search_ends_the_selection_and_a_new_order_does_not() {
    let search = |text: &str| {
        Some(GridSearch {
            text: text.into(),
            everywhere: true,
        })
    };
    let mut world = World::new(50);
    let install = |data: &mut Data| {
        let job = data.begin_search_read().expect("a good text");
        let read = SearchRead {
            q: job.text,
            scope: hoard_api::SearchScope::All,
            scoped: false,
            sort: job.sort,
        };
        let answer = Answer {
            total: 9,
            until: Some(9),
            tiles: (0..9).map(|n| tile(n, false)).collect(),
            orders: None,
            unseen: None,
            query: None,
        };
        data.search_answered(job.seq, SearchOutcome::Found(read, answer));
    };
    let set = |data: &mut Data, text| data.set_search(text, TextUnits::Utf8).unwrap();
    let data = &mut world.data;
    data.select(0, 3, true);
    set(data, None);
    assert!(data.selection.is_some(), "no search was set");
    set(data, search("red"));
    assert!(data.selection.is_none());
    // Made of the place's tiles, which the results replace.
    data.select(0, 3, true);
    install(data);
    assert!(data.selection.is_none());

    data.select(0, 3, true);
    set(data, search("red"));
    install(data);
    assert_eq!(
        data.selected_in(0, 9),
        [run(0, 4)],
        "the same, in another order"
    );
    let failed = SearchOutcome::Failed(GridFailure::NoAnswer);
    let seq = data.begin_search_read().unwrap().seq;
    data.search_answered(seq, failed);
    assert!(data.selection.is_some());
    set(data, search("blue"));
    assert!(data.selection.is_none());
    data.begin_selecting();
    set(data, None);
    assert!(data.selection.is_none());
}

#[test]
fn the_size_is_what_a_request_can_name() {
    let mut data = World::new(50).data;
    data.items.total = Some(MOST + 2);
    let size = |data: &Data| data.selection_state().unwrap().size;
    data.select(0, MOST - 1, true);
    assert_eq!(size(&data), SelectionSize::Fits);
    data.select(MOST, MOST, true);
    assert_eq!(size(&data), SelectionSize::TooMany);
    data.select_all();
    assert_eq!(size(&data), SelectionSize::BeyondUndo);
    data.select(0, MOST - 1, false);
    assert_eq!(size(&data), SelectionSize::BeyondUndo);
    data.select(MOST, MOST, false);
    assert_eq!(size(&data), SelectionSize::TooMany);
    data.select_all();
    data.items.total = Some(MOST);
    assert_eq!(size(&data), SelectionSize::Fits);
}

#[test]
fn sensitive_is_as_far_as_the_tiles_have_told() {
    use SelectedSensitive::{All, None as No, SomeOrUnknown};
    let mut world = World::new(1000);
    let told = |world: &World| world.state().sensitive;
    world.sensitive = [1, 2, 300].into();
    assert!(world.data.reload().is_none());
    world.follow();
    world.land_all();
    world.select(1, 2, true);
    assert_eq!(told(&world), All);
    world.data.toggle(0);
    world.follow();
    assert_eq!(told(&world), SomeOrUnknown);
    world.select(1, 2, false);
    assert_eq!(told(&world), No);
    world.select(0, 0, false);

    // Of a range, once every tile of it has been seen, before its answer or after.
    world.select(300, 300, true);
    assert_eq!(told(&world), SomeOrUnknown);
    world.answer(0);
    assert_eq!(told(&world), SomeOrUnknown);
    let version = world.state().version;
    world.show(300);
    assert_eq!(told(&world), All);
    world.select(600, 600, true);
    world.show(600);
    world.answer(0);
    assert_eq!(told(&world), SomeOrUnknown);
    world.select(600, 600, false);
    assert_eq!(told(&world), All);

    // Read again, it is not sensitive any more.
    let now = world.state().version;
    assert!(now > version);
    world.sensitive.clear();
    world.show(300);
    assert!(world.data.reload().is_none());
    world.follow();
    world.land_all();
    assert_eq!((told(&world), world.state().version), (No, now));
    world.data.select_all();
    world.follow();
    assert_eq!(told(&world), SomeOrUnknown);
}

#[test]
fn the_version_rises_with_what_is_selected_alone() {
    let mut world = World::new(1000);
    let mut last = 0;
    let mut rose = |world: &mut World| {
        world.follow();
        let version = world.data.selection_version;
        std::mem::replace(&mut last, version) < version
    };
    world.data.begin_selecting();
    assert!(!rose(&mut world));
    world.data.select(0, 5, true);
    assert!(rose(&mut world));
    world.data.select(1, 3, true);
    assert!(!rose(&mut world), "they were");
    world.data.select(8, 9, false);
    assert!(!rose(&mut world), "they were not");
    world.data.select(300, 499, true);
    assert!(rose(&mut world));
    world.data.select(310, 320, true);
    assert!(!rose(&mut world), "they are being read");
    world.show(700);
    assert!(world.data.reload().is_none());
    world.follow();
    world.land_all();
    assert!(!rose(&mut world));
    world.data.select_all();
    assert!(rose(&mut world));
    world.data.select_all();
    assert!(!rose(&mut world));
    world.data.end_selecting();
    assert!(rose(&mut world), "the next selection is another");
}

#[test]
fn a_notice_of_many_is_met_as_one_of_items_not_loaded() {
    let told = |device, viewer: bool, places: &[ApiPlace]| {
        let mut data = World::new(50).data;
        if viewer {
            data.viewers.insert(VIEWER);
        }
        data.items_changed(&[], places, Some(device), MINE);
        (data.generation > 1, data.state.may_have_changed)
    };
    assert_eq!(told(MINE, false, &[ApiPlace::All]), (true, false));
    assert_eq!(told(MINE, true, &[ApiPlace::All]), (false, true));
    assert_eq!(told(OTHER, false, &[ApiPlace::All]), (false, true));
    assert_eq!(told(OTHER, true, &[ApiPlace::All]), (false, true));
    assert_eq!(told(MINE, false, &[ApiPlace::Trash]), (false, false));
}

/// SplitMix64: enough for a test, and the same everywhere.
pub(in crate::grid) struct Random(pub(in crate::grid) u64);

impl Random {
    pub(in crate::grid) fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    pub(in crate::grid) fn below(&mut self, bound: usize) -> usize {
        (self.next() % bound as u64) as usize
    }
}

/// Prints the seed if the test fails while it lives.
pub(in crate::grid) struct Seed(pub(in crate::grid) u64);

impl Drop for Seed {
    fn drop(&mut self) {
        if std::thread::panicking() {
            eprintln!("the seed was {}", self.0);
        }
    }
}

/// Whether the positions a call named still name the same items.
#[derive(Clone, Copy, PartialEq)]
enum Placed {
    Still,
    /// A reload moved the items, and what a range is of is not to be told by its positions.
    Moved,
    /// They are of an earlier order.
    Reordered,
}

/// The read of a call's range.
#[derive(Clone, Default)]
enum Read {
    /// It asked for none, or its range is answered: `range` holds what stood.
    #[default]
    Over,
    Out(Weak<RangeRead>),
    Failed,
}

/// What a call said, in the plain model.
#[derive(Clone)]
struct Said {
    selected: bool,
    /// The loaded items it named, and those of the range it asked for.
    loaded: Vec<usize>,
    range: Vec<usize>,
    read: Read,
    placed: Placed,
}

impl Said {
    fn held_as_asked(&self) -> bool {
        !matches!(self.read, Read::Over)
    }

    fn is_out(&self, read: &Weak<RangeRead>) -> bool {
        matches!(&self.read, Read::Out(one) if one.ptr_eq(read))
    }

    fn names(&self, n: &usize) -> bool {
        self.loaded.contains(n) || self.range.contains(n)
    }
}

/// The plain model: what every call said since the selection began, in order.
#[derive(Clone)]
struct Model {
    begun: bool,
    everything: bool,
    said: Vec<Said>,
    /// Whether a range was lost; `None` where the model cannot say.
    lost: Option<bool>,
}

impl Model {
    fn new(everything: bool) -> Model {
        Model {
            begun: everything,
            everything,
            said: Vec::new(),
            lost: Some(false),
        }
    }

    /// The picked, or those taken out of everything, by the calls that `count`, a range
    /// held as asked by what it asked for if `asked` has it.
    fn set(&self, asked: impl Fn(&Said) -> bool) -> BTreeSet<usize> {
        let mut set = BTreeSet::new();
        for said in &self.said {
            let range = said.range.iter();
            let range = range.filter(|_| !said.held_as_asked() || asked(said));
            for n in said.loaded.iter().chain(range) {
                if said.selected == self.everything {
                    set.remove(n);
                } else {
                    set.insert(*n);
                }
            }
        }
        set
    }

    /// The set by the items alone that are known.
    fn known(&self) -> BTreeSet<usize> {
        self.set(|_| false)
    }

    fn held_as_asked(&self) -> impl Iterator<Item = &Said> {
        self.said.iter().filter(|said| said.held_as_asked())
    }

    /// Whether what is selected can be told of a loaded tile.
    fn tells_tiles(&self) -> bool {
        self.held_as_asked()
            .all(|said| said.placed != Placed::Moved)
    }

    /// Whether what is counted can be told.
    fn tells_count(&self) -> bool {
        self.held_as_asked().next().is_none()
            || self.said.iter().all(|said| said.placed == Placed::Still)
    }

    /// Whether the call would change what is selected; `None` where that cannot be told.
    fn changes(&self, call: &Said) -> Option<bool> {
        if !self.tells_tiles() || call.placed != Placed::Still {
            return None;
        }
        let set = self.set(|said| said.placed == Placed::Still);
        let held = call.selected != self.everything;
        let picked = call.loaded.iter().any(|n| set.contains(n) != held);
        // Nothing is known of a tile that is not loaded, but by a range that has it too.
        let still = (self.said.iter()).filter(|said| said.placed == Placed::Still);
        let still: Vec<&Said> = still.collect();
        let asked = call.range.iter().any(|n| {
            let last = still.iter().rev().find(|said| said.names(n));
            !last.is_some_and(|last| {
                last.held_as_asked() && last.range.contains(n) && last.selected == call.selected
            })
        });
        Some(picked || asked)
    }

    fn take_out(&mut self, n: usize) {
        for said in &mut self.said {
            said.loaded.retain(|item| *item != n);
            said.range.retain(|item| *item != n);
        }
    }

    /// The read is over: `stood` are its items, none of one given up.
    fn answered(&mut self, read: &Weak<RangeRead>, stood: Option<Vec<usize>>) {
        let Some(at) = self.said.iter().position(|said| said.is_out(read)) else {
            return;
        };
        if stood.is_none() {
            let rest = &self.said[at..];
            let lost = (rest.iter().all(|said| said.placed == Placed::Still)).then(|| {
                let later = |n: &usize| rest[1..].iter().any(|said| said.names(n));
                rest[0].range.iter().any(|n| !later(n))
            });
            self.lost = match (self.lost, lost) {
                (Some(true), _) | (_, Some(true)) => Some(true),
                (Some(false), Some(false)) => Some(false),
                _ => None,
            };
        }
        self.said[at].range = stood.unwrap_or_default();
        self.said[at].read = Read::Over;
    }

    fn failed(&mut self, read: &Weak<RangeRead>) {
        if let Some(said) = self.said.iter_mut().find(|said| said.is_out(read)) {
            said.read = Read::Failed;
        }
    }

    fn displace(&mut self, to: Placed) {
        for said in &mut self.said {
            if said.placed != Placed::Reordered {
                said.placed = to;
            }
        }
    }
}

/// The grid and the model of its selection, with a [`Names`] taken of it and the model as
/// it was then.
struct Both {
    world: World,
    model: Model,
    taken: Option<(Names, Model)>,
    /// How often a selection with ranges held as asked was held against the model: its
    /// count, its tiles.
    told: (usize, usize),
    /// How often the selection ended with its last item.
    ends: usize,
}

const COUNT: usize = 900;

/// Goes through random calls and answers. Where `calm`, no order is new and nothing leaves
/// the library, so that every range stands and the model can always say what is asked.
/// Returns how often it could with ranges held as asked, its count and its tiles, and how
/// often the selection ended with its last item.
fn whatever_is_done(seed: u64, calm: bool) -> (usize, usize, usize) {
    let _seed = Seed(seed);
    let mut random = Random(seed);
    let mut both = Both {
        world: World::new(COUNT),
        model: Model::new(false),
        taken: None,
        told: (0, 0),
        ends: 0,
    };
    both.model.begun = false;
    let mut seen = (0, 0, Vec::new());
    for step in 0..200 {
        let Both { world, model, .. } = &mut both;
        match random.below(if calm { 15 } else { 19 }) {
            0..=3 => {
                let first = random.below(COUNT + 20) as u64;
                let most = [1, 30, 400][random.below(3)];
                let last = first + random.below(most) as u64;
                let selected = random.below(5) > 1;
                let call = both.expected((first, last), selected);
                both.world.data.select(first, last, selected);
                both.note(call);
            }
            4 => {
                let at = random.below(world.run.len()) as u64;
                let selected = world.data.selected_in(at, 1).is_empty();
                let call = both.expected((at, at), selected);
                both.world.data.toggle(at);
                both.note(call);
            }
            5 if random.below(3) == 0 => {
                // All that is selected is taken out again, a run at a time.
                let runs = world.all_selected();
                for run in runs.into_iter().take(3) {
                    let (first, last) = (run.first, run.first + run.count - 1);
                    let call = both.expected((first, last), false);
                    both.world.data.select(first, last, false);
                    both.note(call);
                }
            }
            5 if random.below(5) == 0 => {
                let nothing_out = model.held_as_asked().next().is_none();
                let lost = model.lost;
                let same = model.everything && nothing_out && model.known().is_empty();
                world.data.select_all();
                world.follow();
                *model = Model::new(true);
                if same {
                    model.lost = lost;
                }
            }
            5 if random.below(5) == 0 => {
                world.data.end_selecting();
                world.follow();
                *model = Model::new(false);
            }
            6 | 7 => {
                world.data.shown = Some((random.below(COUNT) as u64, 20));
                world.follow();
            }
            8 => {
                let page = random.below(COUNT / PAGE as usize) as u32;
                if !world.data.pages_awaited().any(|awaited| awaited == page) {
                    // As `evict` does.
                    if world.data.items.pages.remove(&page).is_some() {
                        world.data.state.tiles_version += 1;
                    }
                    world.follow();
                }
            }
            9 => {
                assert!(world.data.reload().is_none());
                world.follow();
            }
            10 | 11 if !world.reads.is_empty() => {
                let read = random.below(world.reads.len());
                both.land(read);
            }
            12 | 13 if !world.ranges.is_empty() => {
                let range = random.below(world.ranges.len());
                both.answer(range, random.below(8) == 0);
            }
            14 => {
                let selected = world.data.selected();
                assert_eq!(
                    selected.is_some(),
                    world.data.selection.is_some() && world.count() > 0
                );
                if let Some(selected) = selected {
                    assert_eq!(selected.count, world.count());
                    both.taken = Some((selected, model.clone()));
                }
            }
            15 => {
                let seed = random.below(100) as u32;
                world.data.install_order(GridOrder::Random { seed });
                world.follow();
                if world.data.asked_of.is_none() {
                    model.displace(Placed::Reordered);
                }
            }
            16 | 17 => {
                // On an item the grid holds, as a tile's or a viewer's is.
                let n = world.items[random.below(world.items.len())];
                if world.data.fresh_position_of(id(n)).is_some() && world.data.items.learned {
                    let total = world.data.library_total().unwrap();
                    let known = model.known().contains(&n) != model.everything;
                    world.trash(n);
                    model.take_out(n);
                    both.follow_end(known.then_some(true), total - 1);
                    if random.below(3) == 0 {
                        // By another command of this device's, under a viewer on the
                        // departed.
                        let world = &mut both.world;
                        world.take_out(n, Change::MarkSensitive);
                        let total = world.data.library_total().unwrap();
                        both.follow_end(None, total);
                    }
                }
            }
            18 => {
                if world.data.viewers.is_empty() {
                    world.data.viewers.insert(VIEWER);
                } else {
                    world.close_viewer();
                }
            }
            _ => {}
        }
        both.check(step, calm);
        // Whoever draws the tiles asks again when one of the two has risen.
        let world = &both.world;
        let versions = (
            world.data.selection_version,
            world.data.state.tiles_version,
            world.all_selected(),
        );
        if (seen.0, seen.1) == (versions.0, versions.1) && !both.model.everything {
            assert_eq!(seen.2, versions.2, "nothing said to ask again");
        }
        seen = versions;
    }
    while !both.world.ranges.is_empty() {
        both.answer(0, false);
        both.check(0, calm);
    }
    while !both.world.reads.is_empty() {
        both.land(0);
    }
    both.check(0, calm);
    (both.told.0, both.told.1, both.ends)
}

impl Both {
    /// What a call over the tiles of the positions says, before it is made.
    fn expected(&self, (first, last): (u64, u64), selected: bool) -> Said {
        let data = &self.world.data;
        let (mut loaded, mut range) = (Vec::new(), Vec::new());
        let mut placed = Placed::Still;
        for at in first..=last.min(data.items.total.unwrap() - 1) {
            if data.departed.contains_key(&at) {
                continue;
            }
            let named = self.world.run[at as usize];
            match data.tile_at(at) {
                Tile::Item { item } => {
                    let n = number(item.id.parse().unwrap());
                    if n != named {
                        // A tile from before a reload, not read again yet.
                        placed = Placed::Moved;
                    }
                    loaded.push(n);
                }
                _ if data.asked_of.is_some() => range.push(named),
                _ => {}
            }
        }
        Said {
            selected,
            loaded,
            range,
            read: Read::Over,
            placed,
        }
    }

    /// The call was made: the grid follows, and the model says what it said.
    fn note(&mut self, mut call: Said) {
        let (world, model) = (&mut self.world, &mut self.model);
        let out = world.ranges.len();
        world.follow();
        let ended = world.data.selection.is_none();
        model.begun = true;
        let adds = |said: &Said| said.selected != model.everything;
        if !adds(&call) && model.known().is_empty() && !model.held_as_asked().any(adds) {
            assert_eq!(world.ranges.len(), out, "nothing can change");
            return;
        }
        // Of a selection that ended nothing is read.
        assert_eq!(
            world.ranges.len() - out,
            usize::from(!call.range.is_empty() && !ended)
        );
        if !call.range.is_empty() && !ended {
            call.read = Read::Out(world.ranges[out].clone());
        }
        let changes = model.changes(&call);
        model.lost = match (model.lost, changes) {
            (Some(false), _) | (_, Some(true)) => Some(false),
            (lost, Some(false)) => lost,
            (_, None) => None,
        };
        if call.placed == Placed::Moved {
            // It was made at positions that are other items' by now.
            model.displace(Placed::Moved);
        }
        model.said.push(call);
        let total = self.world.data.library_total().unwrap();
        self.follow_end(changes, total);
    }

    /// The model ends with the grid's selection: a call that `changed` it, where that can
    /// be told, has left nothing of the library's `total` items selected.
    fn follow_end(&mut self, changed: Option<bool>, total: u64) {
        let (world, model) = (&self.world, &mut self.model);
        let ended = model.begun && world.data.selection.is_none();
        if model.begun && model.tells_count() {
            let set = model.set(|_| true).len() as u64;
            let left = if model.everything { total - set } else { set };
            if ended {
                assert_eq!(left, 0, "it ended with some left");
            } else if changed == Some(true) {
                assert!(left > 0, "it went on with none left");
            }
        }
        if ended {
            self.ends += 1;
            *model = Model::new(false);
        }
    }

    /// A page is answered, which moves the items if it is a generation's first.
    fn land(&mut self, read: usize) {
        let before = self.world.run.clone();
        self.world.land(read);
        if self.world.run != before {
            self.model.displace(Placed::Moved);
        }
    }

    fn answer(&mut self, range: usize, fails: bool) {
        let read = self.world.ranges[range].clone();
        let models = [
            Some(&mut self.model),
            self.taken.as_mut().map(|(_, was)| was),
        ];
        if fails {
            self.world.fail(range);
            models
                .into_iter()
                .flatten()
                .for_each(|one| one.failed(&read));
        } else {
            let stood = self.world.answer(range);
            for one in models.into_iter().flatten() {
                one.answered(&read, stood.clone());
            }
        }
    }

    fn check(&mut self, step: usize, calm: bool) {
        let (world, model) = (&self.world, &self.model);
        if let Some((selected, was)) = &self.taken {
            let known = was.known();
            for n in (step % 37..COUNT).step_by(37) {
                let holds = selected.holds(id(n));
                assert_eq!(holds, known.contains(&n) != was.everything, "{n} was taken");
            }
        }
        let Some(selection) = &world.data.selection else {
            assert!(!model.begun);
            return;
        };
        assert_eq!(selection.everything, model.everything);
        assert_eq!(world.set(), model.known());
        let mut asked = model.held_as_asked().peekable();
        let any_asked = asked.peek().is_some();
        if !any_asked {
            assert!(selection.named.values().all(|named| named.held));
        }
        let state = world.state();
        let reading = asked.any(|said| matches!(said.read, Read::Out(_)));
        assert_eq!(state.reading, reading);
        if let Some(lost) = model.lost {
            assert_eq!(state.range_lost, lost);
        }
        if calm {
            assert!(model.tells_count() && model.tells_tiles() && model.lost == Some(false));
        }
        let set = model.set(|said| said.placed == Placed::Still);
        if model.tells_count() {
            assert_eq!(selection.tally.count, set.len() as u64);
            self.told.0 += usize::from(any_asked);
        }
        if model.tells_tiles() {
            self.told.1 += usize::from(any_asked);
            let shown = world.all_selected();
            let shown: BTreeSet<u64> = (shown.iter())
                .flat_map(|run| run.first..run.first + run.count)
                .collect();
            for (at, tile) in (0..).zip(world.data.tiles(0, COUNT as u64)) {
                let Some(named) = world.run.get(at as usize) else {
                    continue;
                };
                if world.data.departed.contains_key(&at) {
                    assert!(!shown.contains(&at), "{at} departed");
                    continue;
                }
                let n = match tile {
                    Tile::Item { item } => number(item.id.parse().unwrap()),
                    _ => continue,
                };
                // A tile from before a reload may lie where a range now has another item.
                if n == *named || !any_asked {
                    let selected = shown.contains(&at);
                    assert_eq!(selected, set.contains(&n) != model.everything, "{at}");
                }
            }
        }
    }
}

#[test]
fn whatever_is_called_and_answered_each_item_is_as_the_last_call_said() {
    let ends: usize = (0..50).map(|seed| whatever_is_done(seed, true).2).sum();
    assert!(ends > 50, "too seldom: {ends}");
}

#[test]
fn whatever_leaves_and_moves_each_item_is_as_the_last_call_said() {
    let mut told = (0, 0);
    for seed in 0..50 {
        let (counts, tiles, _) = whatever_is_done(seed, false);
        told = (told.0 + counts, told.1 + tiles);
    }
    assert!(told.0 > 500 && told.1 > 500, "too seldom: {told:?}");
}
