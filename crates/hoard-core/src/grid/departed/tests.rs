//! A small library of the test's own and the grid over it: the test says when the library
//! makes a change, when a read is computed and when it lands, and when a notice and an
//! answer come, so that every order of them can be made.

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use hoard_api::Sort;

use super::*;
use crate::grid::Answer;
use crate::grid::data::{Job, ListKind, Step};
use crate::grid::records::{
    GridFailure, GridItem, GridOrder, GridSearch, GridStatus, ItemKind, SearchAnswer,
};
use crate::grid::search::{SearchOutcome, SearchRead};
use crate::query::TextUnits;
use crate::shell::Place;

const MINE: i64 = 1;
const OTHER: i64 = 2;
const VIEWER: u64 = 1;
const UNTIL: i64 = 9;

fn id(n: usize) -> ItemId {
    ItemId::from_bytes((n as u128).to_be_bytes())
}

fn tile(n: usize) -> Tile {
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

#[derive(Debug, Clone, Copy)]
struct Row {
    inbox: bool,
    trashed: bool,
    /// When it was last trashed, by the world's clock.
    trashed_at: i64,
    deleted: bool,
    sensitive: bool,
    /// It has the tag whose grid is shown, where one is.
    tagged: bool,
}

impl Row {
    fn state(&self) -> (bool, bool, bool, bool) {
        (self.inbox, self.trashed, self.deleted, self.sensitive)
    }
}

/// What the library answered to a read.
#[derive(Debug, Clone)]
struct Computed {
    /// Every item of the grid then, in order.
    list: Vec<usize>,
    /// Those the read asked for.
    items: Vec<usize>,
    until: i64,
    /// The world's clock then.
    at: i64,
}

/// A read the grid started.
#[derive(Debug, Clone)]
struct Read {
    generation: u64,
    page: u32,
    offset: u32,
    limit: u32,
    departures: u64,
    /// The snapshot it sends; none for the first of a generation.
    until: Option<i64>,
    /// What the library answered: the total and the items.
    computed: Option<Computed>,
}

#[derive(Debug, Clone)]
struct Command {
    /// Its place among all that were taken.
    number: usize,
    change: Change,
    /// What the library made of it, once it has.
    result: Option<Result<(), StateError>>,
}

/// A change over a selection, not answered yet.
#[derive(Debug, Clone)]
struct Several {
    number: usize,
    of: Vec<usize>,
    change: Change,
    followed: bool,
    /// The items the library changed, once it has.
    changed: Option<Vec<usize>>,
}

/// A notice on the stream.
#[derive(Debug, Clone)]
struct Notice {
    items: Vec<usize>,
    /// They are more than it names.
    many: bool,
    device: i64,
    /// The world's clock at the change.
    at: i64,
    /// The change can have taken the item out or brought it back, and the grid was not told
    /// of it by a command.
    untold: bool,
}

struct World {
    data: Data,
    rows: Vec<Row>,
    /// Each item's tile, made once.
    tiles: Vec<Tile>,
    /// The run: the items of the generation's first read, in order.
    run: Vec<usize>,
    /// Counts the changes the library made.
    clock: i64,
    /// A viewer has been open since before the first read of this generation: the run
    /// may not change until it is dropped.
    watched: bool,
    /// The reload to come closes the run up, under a viewer too: it is for a change made
    /// with none open, or to an item held in another run, whose place in this one is not
    /// known. What is held is off its places until the grid is read with no viewer open.
    loose: bool,
    /// A reload found items trashed again at the front of the Trash: the pages it has not
    /// read again yet are off their places.
    moved: bool,
    reads: Vec<Read>,
    /// Each item's commands, in the order taken; only the first is with the library.
    commands: BTreeMap<usize, VecDeque<Command>>,
    /// The number of the last command taken.
    last: usize,
    /// The change over a selection not answered yet: a command taken after it waits for it.
    several: Option<Several>,
    /// The notices on the stream, in order.
    notices: VecDeque<Notice>,
    /// Another device has changed an item.
    others: bool,
    /// The generation in which a limit that core.md states was met, by which the pill may
    /// show: a page read between a change and its notice, a notice of an item not loaded, or
    /// any untold change met with no viewer open.
    limit: Option<u64>,
    /// Items departed over a reload that may have closed up others: they kept their positions, not
    /// their neighbours, and may come back beside others.
    adrift: BTreeSet<usize>,
    /// The clock at the last untold change of an item not loaded.
    unheld: i64,
    /// Another device brought back an item that had departed, and its notice, or the read
    /// it asks for, is out.
    returning: bool,
}

impl World {
    /// `data` over `count` items, its first page read, under an open viewer.
    fn shown(data: Data, count: usize) -> World {
        let trashed = data.holds() == Holds::Trash;
        let row = Row {
            inbox: true,
            trashed,
            trashed_at: 0,
            deleted: false,
            sensitive: false,
            tagged: true,
        };
        let mut world = World {
            data,
            rows: vec![row; count],
            tiles: (0..count).map(tile).collect(),
            run: (0..count).collect(),
            clock: 0,
            watched: false,
            loose: false,
            moved: false,
            reads: Vec::new(),
            commands: BTreeMap::new(),
            last: 0,
            several: None,
            notices: VecDeque::new(),
            others: false,
            limit: None,
            adrift: BTreeSet::new(),
            unheld: 0,
            returning: false,
        };
        world.data.viewers.insert(VIEWER);
        world.read_all();
        world
    }

    /// As `shown`, over 250 items of which the first two pages are loaded.
    fn two_of_three(data: Data) -> World {
        let mut world = World::shown(data, 250);
        world.data.shown = Some((0, 20));
        world.read_all();
        assert_eq!(world.data.items.pages.len(), 2);
        world
    }

    /// The items the library answers for the grid at the snapshot `until`, in the order of
    /// their numbers, but in the Trash the last trashed first.
    fn list(&self, until: i64) -> Vec<usize> {
        let holds = self.data.holds();
        let by_tag = matches!(self.data.place(), Place::Tag { .. });
        let reading = self.data.reading.as_ref();
        let of_the_inbox = reading.is_some_and(|read| read.q == "is:inbox");
        let mut list: Vec<usize> = (0..self.rows.len())
            .filter(|n| {
                let row = self.rows[*n];
                !row.deleted
                    && (self.data.sees_sensitive || !row.sensitive)
                    && (row.tagged || !by_tag)
                    && (row.inbox || !of_the_inbox)
                    && match holds {
                        Holds::NotTrashed => !row.trashed,
                        Holds::Inbox => !row.trashed && row.inbox,
                        Holds::Trash => row.trashed && row.trashed_at <= until,
                    }
            })
            .collect();
        if holds == Holds::Trash {
            list.sort_by_key(|n| std::cmp::Reverse(self.rows[*n].trashed_at));
        }
        list
    }

    /// What follows every change of the data, as `Inner::mutate` and `Inner::pump` do it.
    fn follow(&mut self) {
        self.loose |= self.data.reload_pending && self.data.viewers.is_empty();
        self.data.follow_up();
        let generation = self.data.generation;
        loop {
            let jobs = self.data.plan();
            if jobs.is_empty() {
                break;
            }
            for job in jobs {
                match job {
                    // The place and the fields are read at once.
                    Job::Info => self.data.info = Step::Done,
                    Job::Fields => self.data.fields = Step::Done,
                    Job::Page {
                        page,
                        offset,
                        limit,
                        departures,
                        until,
                        ..
                    } => self.reads.push(Read {
                        generation,
                        page,
                        offset,
                        limit,
                        departures,
                        until,
                        computed: None,
                    }),
                }
            }
            self.data.follow_up();
        }
        // One adrift that is back is not where it was held.
        let mut adrift = self.adrift.iter();
        self.loose |= adrift.any(|n| self.data.departed_at(id(*n)).is_none());
        self.check();
    }

    /// Whatever has happened, a loaded tile of the run is at its position, the count is the
    /// run's, and no pill shows but by a stated limit. A page read between another
    /// device's change and its notice may be off its places until what left is found.
    fn check(&self) {
        if self.loose {
            return;
        }
        let limited = self.limit == Some(self.data.generation);
        assert!(limited || !self.data.state.may_have_changed, "a pill");
        let total = self.data.items.total;
        assert!(total.is_none_or(|total| total == self.run.len() as u64));
        for (page, loaded) in &self.data.items.pages {
            let misread = self.others && self.data.misread.contains(page);
            if !loaded.placed || (self.moved && !loaded.fresh) || misread {
                continue;
            }
            for (at, held) in loaded.tiles.iter().enumerate() {
                let position = *page as usize * PAGE as usize + at;
                assert!(
                    *held == Tile::Waiting || *held == self.tiles[self.run[position]],
                    "position {position} holds {held:?}"
                );
            }
        }
    }

    /// Whether the grid holds the item, read in this generation or before.
    fn holds(&self, n: usize) -> bool {
        let mut pages = self.data.items.pages.values();
        pages.any(|loaded| loaded.tiles.contains(&self.tiles[n]))
    }

    fn look(&mut self, position: u64) {
        self.data.viewing.insert(VIEWER, position);
        self.follow();
    }

    fn take(&mut self, n: usize, change: Change) {
        self.data.command_taken(id(n), change);
        self.last += 1;
        self.commands.entry(n).or_default().push_back(Command {
            number: self.last,
            change,
            result: None,
        });
        self.follow();
    }

    /// Makes `change` of a row, as the library does. Whether it changed anything.
    fn change_row(&mut self, n: usize, change: Change) -> Result<bool, StateError> {
        self.clock += 1;
        let sees = self.data.sees_sensitive;
        let row = &mut self.rows[n];
        let was = row.state();
        match change {
            _ if row.deleted || (row.sensitive && !sees) => return Err(StateError::Gone),
            Change::MoveToTrash => {
                if !row.trashed {
                    row.trashed_at = self.clock;
                }
                row.trashed = true;
            }
            Change::Restore => row.trashed = false,
            Change::MarkTriaged => row.inbox = false,
            Change::ReturnToInbox => row.inbox = true,
            Change::MarkSensitive => row.sensitive = true,
            Change::MarkNotSensitive => row.sensitive = false,
            Change::DeleteForGood if !row.trashed => return Err(StateError::NotInTrash),
            Change::DeleteForGood => row.deleted = true,
        }
        Ok(was != row.state())
    }

    /// The library makes the change of the item's first command.
    fn apply(&mut self, n: usize) {
        let was = self.rows[n].inbox;
        let change = self.commands[&n].front().unwrap().change;
        let result = self.change_row(n, change);
        let command = self.commands.get_mut(&n).unwrap().front_mut().unwrap();
        command.result = Some(result.clone().map(|_| ()));
        if result == Ok(true) {
            // A search for the Inbox does not tell this device's from another's.
            let (reading, inbox) = (self.data.reading.as_ref(), self.rows[n].inbox);
            let unknown = reading.is_some_and(|read| read.q == "is:inbox") && inbox != was;
            self.others |= unknown;
            self.notices.push_back(Notice {
                items: vec![n],
                many: false,
                device: MINE,
                at: self.clock,
                untold: unknown,
            });
            // Of an item not loaded it is not known at all.
            if unknown && self.data.fresh_position_of(id(n)).is_none() {
                self.loose = true;
                self.unheld = self.clock;
            }
        }
    }

    /// Another device makes a change of the item, whose notice is to come.
    fn other(&mut self, n: usize, change: impl FnOnce(&mut Row)) {
        self.edited(n, OTHER, change);
    }

    /// `device` makes a change of the item that no command told the grid of.
    fn edited(&mut self, n: usize, device: i64, change: impl FnOnce(&mut Row)) {
        self.clock += 1;
        let row = &mut self.rows[n];
        let was = (row.state(), row.tagged);
        if row.deleted {
            return;
        }
        change(row);
        if row.trashed && !was.0.1 {
            row.trashed_at = self.clock;
        }
        if was != (row.state(), row.tagged) {
            self.others = true;
            self.notices.push_back(Notice {
                items: vec![n],
                many: false,
                device,
                at: self.clock,
                untold: true,
            });
        }
    }

    /// Whether a change of another device is not met yet.
    fn others_out(&self) -> bool {
        let mut notices = self.notices.iter();
        notices.any(|notice| notice.device == OTHER || notice.untold)
            || (self.several.as_ref()).is_some_and(|several| several.changed.is_some())
            || self.data.to_reread().next().is_some()
    }

    /// Whether the item's first command waits for a change over a selection before it.
    fn waits(&self, n: usize) -> bool {
        let first = self.commands[&n].front().unwrap().number;
        (self.several.as_ref()).is_some_and(|several| several.number < first)
    }

    fn applied(&self, n: usize) -> bool {
        self.commands[&n].front().unwrap().result.is_some()
    }

    /// The answer of the item's first command comes.
    fn answer(&mut self, n: usize) {
        let result = self.commands[&n].front().unwrap().result.clone().unwrap();
        self.answer_with(n, result);
    }

    fn answer_with(&mut self, n: usize, result: Result<(), StateError>) {
        let queue = self.commands.get_mut(&n).unwrap();
        let command = queue.pop_front().unwrap();
        if queue.is_empty() {
            self.commands.remove(&n);
        }
        let unplaced = self.unplaced(id(n));
        // Where it departs from may be off its place.
        let at = self.data.position_of(id(n)).map(|at| (at / PAGE) as u32);
        self.loose |= self.others && at.is_some_and(|page| self.data.misread.contains(&page));
        // It would depart from a place it is not at any more.
        self.loose |= self.moved && self.data.fresh_position_of(id(n)).is_none();
        self.data.command_answered(id(n), command.change, &result);
        self.loose |= unplaced && self.data.reload_pending;
        self.follow();
    }

    /// A change over the items `of` is taken, to be sent once every command taken before it
    /// is answered; where it is `followed`, only of those the grid can follow by then.
    fn take_several(&mut self, of: &[usize], change: Change, followed: bool) {
        assert!(self.several.is_none());
        self.last += 1;
        self.several = Some(Several {
            number: self.last,
            of: of.to_vec(),
            change,
            followed,
            changed: None,
        });
    }

    /// Whether a command taken before the change over a selection is not answered yet.
    fn several_waits(&self) -> bool {
        let several = self.several.as_ref().expect("one is out");
        let mut commands = self.commands.values().flatten();
        commands.any(|command| command.number < several.number)
    }

    /// The library makes the change over a selection, whose notice and answer are to come.
    fn apply_several(&mut self) {
        assert!(!self.several_waits());
        let mut several = self.several.take().unwrap();
        if several.followed {
            several.of = self.followed(&several.of);
        }
        let changed: Vec<usize> = (several.of.iter().copied())
            .filter(|n| self.change_row(*n, several.change) == Ok(true))
            .collect();
        if !changed.is_empty() {
            self.others = true;
            self.notices.push_back(Notice {
                items: changed.clone(),
                many: false,
                device: MINE,
                at: self.clock,
                untold: true,
            });
        }
        several.changed = Some(changed);
        self.several = Some(several);
    }

    /// The library makes a change over the items `of`, with nothing out before it.
    fn change_several(&mut self, of: &[usize], change: Change) {
        self.take_several(of, change, false);
        self.apply_several();
    }

    /// As [`World::change_several`], but of more items than a notice or an answer names.
    fn change_many(&mut self, of: &[usize], change: Change) {
        self.change_several(of, change);
        self.notices.back_mut().expect("it changed some").many = true;
    }

    /// The answer to the change over a selection comes, naming the items if `listed`.
    fn answer_several(&mut self) {
        self.answer_several_with(true);
    }

    fn answer_several_with(&mut self, listed: bool) {
        let Several {
            change, changed, ..
        } = self.several.take().unwrap();
        let changed = changed.expect("the library made it");
        let result = Ok(SelectionChanged {
            collections: Vec::new(),
            count: changed.len() as u64,
            items: listed.then(|| changed.into_iter().map(id).collect()),
        });
        self.data.selection_answered(change, &result);
        self.follow();
    }

    fn named(&mut self, n: usize, device: i64) {
        self.named_all(&[n], device);
    }

    fn named_all(&mut self, items: &[usize], device: i64) {
        let places = [ApiPlace::All, ApiPlace::Inbox, ApiPlace::Trash];
        let items: Vec<ItemId> = items.iter().copied().map(id).collect();
        self.data.items_changed(&items, &places, Some(device), MINE);
    }

    fn notice(&mut self) {
        let Notice {
            items,
            many,
            device,
            untold,
            ..
        } = self.notices.pop_front().unwrap();
        let data = &self.data;
        let limited = many
            || items.iter().any(|n| {
                if data.viewers.is_empty() {
                    untold || (device == OTHER && data.fresh_position_of(id(*n)).is_none())
                } else {
                    let known = data.departed_at(id(*n)).or(data.position_of(id(*n)));
                    (untold || device == OTHER) && known.is_none()
                }
            });
        if limited {
            self.limit = Some(self.data.generation);
        }
        self.named_all(if many { &[] } else { &items }, device);
        self.follow();
    }

    fn compute(&mut self, read: usize) {
        let until = self.reads[read].until.unwrap_or(self.clock);
        let list = self.list(until);
        let read = &mut self.reads[read];
        let from = (read.offset as usize).min(list.len());
        let to = (from + read.limit as usize).min(list.len());
        read.computed = Some(Computed {
            items: list[from..to].to_vec(),
            list,
            until,
            at: self.clock,
        });
    }

    fn land(&mut self, read: usize) {
        let read = self.reads.remove(read);
        let computed = read.computed.unwrap();
        let first = read.generation == self.data.generation && !self.data.items.learned;
        let answer = Answer {
            total: computed.list.len() as u64,
            until: Some(computed.until),
            tiles: (computed.items.iter())
                .map(|n| self.tiles[*n].clone())
                .collect(),
            orders: None,
            unseen: None,
            query: None,
        };
        let asked = (read.generation, read.departures);
        let early = |notice: &Notice| notice.untold && notice.at <= computed.at;
        let early = self.notices.iter().any(early);
        if early && read.generation == self.data.generation {
            self.limit = Some(read.generation);
        }
        let before: Vec<u64> = self.data.departed.keys().copied().collect();
        self.data
            .answered(asked, ListKind::Items, read.page, Ok(answer));
        // The other side of that limit: a page's first items, named by an edit, seem to
        // have left where a lower one did whose notice is still to come.
        self.loose |= early
            && self.data.departed.iter().any(|(at, departed)| {
                !before.contains(at) && computed.list.contains(&self.number(departed.item))
            });
        if first && self.data.items.learned {
            // The departed keep their places.
            let mut run = computed.list;
            let mut twice = false;
            for (at, departed) in &self.data.departed {
                let n = self.number(departed.item);
                twice |= self.others && run.contains(&n);
                run.insert(*at as usize, n);
            }
            self.loose &= !self.data.viewers.is_empty() || self.data.reload_pending;
            self.loose |= self.unheld > computed.at;
            // One that another device brought back is counted twice until its page is read.
            self.loose |= twice;
            self.loose |= self.data.commands.keys().any(|item| self.unplaced(*item))
                && !self.data.viewers.is_empty();
            let again: Vec<usize> = (run.iter().copied())
                .filter(|n| self.data.holds() == Holds::Trash && self.rows[*n].trashed_at > 0)
                .collect();
            // What another device took out or brought back, not met by this generation.
            let others: Vec<usize> = (run.iter().chain(&self.run).copied())
                .filter(|n| self.others && run.contains(n) != self.run.contains(n))
                .collect();
            if self.watched && !self.loose {
                // The departed keep their positions, not their neighbours, where an item
                // moved to the front.
                let departed: Vec<usize> = (self.data.departed.values())
                    .filter(|_| !again.is_empty() || !others.is_empty())
                    .map(|departed| self.number(departed.item))
                    .collect();
                let rest = |run: &[usize]| {
                    let rest = (run.iter().copied())
                        .filter(|n| !again.contains(n) && !departed.contains(n))
                        .filter(|n| !self.adrift.contains(n))
                        .filter(|n| !others.contains(n));
                    rest.collect::<Vec<usize>>()
                };
                assert_eq!(rest(&run), rest(&self.run), "nothing else moved");
            }
            let mut pages = self.data.items.pages.values();
            self.moved = pages.any(|loaded| loaded.placed && !loaded.fresh)
                && (self.moved
                    || (run != self.run
                        && !(again.is_empty() && others.is_empty() && self.adrift.is_empty())));
            let departed = self.data.departed.values();
            self.adrift = (departed.map(|one| self.number(one.item)))
                .filter(|n| !others.is_empty() || self.adrift.contains(n))
                .collect();
            self.run = run;
            self.watched = !self.data.viewers.is_empty();
        }
        self.follow();
    }

    /// Whether a command is out for an item held in another run.
    fn unplaced(&self, item: ItemId) -> bool {
        self.data.commands[&item].stray && self.data.position_of(item).is_none()
    }

    fn number(&self, item: ItemId) -> usize {
        let mut numbers = 0..self.rows.len();
        numbers.find(|n| id(*n) == item).expect("a number")
    }

    /// The last viewer is dropped, and what it held is moved up.
    fn drop_viewer(&mut self) {
        // What another device took out is not found with no viewer open.
        self.loose |= self.others && (self.others_out() || self.data.state.may_have_changed);
        let departed: Vec<u64> = self.data.departed.keys().copied().collect();
        self.data.shown = Some((0, 20));
        self.data.close_viewer(VIEWER);
        let mut at = 0;
        self.run.retain(|_| {
            at += 1;
            !departed.contains(&(at - 1))
        });
        self.watched = false;
        self.adrift.clear();
        if self.loose {
            assert!(self.data.reload().is_none());
        }
        self.follow();
    }

    fn read_all(&mut self) {
        self.follow();
        while !self.reads.is_empty() {
            self.compute(0);
            self.land(0);
        }
    }

    /// Lets every command out be made and answered, each in its turn.
    fn answer_commands(&mut self) {
        loop {
            let ready = |n: &&usize| !self.waits(**n);
            if let Some(n) = self.commands.keys().find(ready).copied() {
                if !self.applied(n) {
                    self.apply(n);
                }
                self.answer(n);
            } else if let Some(several) = &self.several {
                if several.changed.is_none() {
                    self.apply_several();
                }
                self.answer_several();
            } else {
                return;
            }
        }
    }

    /// Lets everything that is out come, then goes through the whole run.
    fn finish(&mut self) {
        self.answer_commands();
        while !self.notices.is_empty() {
            self.notice();
        }
        if self.others {
            // What is off its place may show only with the last reads.
            self.read_all();
        }
        if self.loose {
            self.drop_viewer();
            self.read_all();
            self.data.viewers.insert(VIEWER);
        }
        self.read_all();
        for page in 0..self.run.len().div_ceil(PAGE as usize) {
            self.look(page as u64 * PAGE);
            self.read_all();
            for position in page * PAGE as usize..self.run.len().min((page + 1) * PAGE as usize) {
                assert_eq!(
                    self.data.tile_at(position as u64),
                    self.tiles[self.run[position]],
                    "position {position}"
                );
            }
        }
        let until = self.data.items.until.expect("the first read answered");
        let list: BTreeSet<usize> = self.list(until).into_iter().collect();
        let departed: Vec<usize> = self.data.departed.keys().map(|at| *at as usize).collect();
        let gone: Vec<usize> = (0..self.run.len())
            .filter(|at| !list.contains(&self.run[*at]))
            .collect();
        assert_eq!(departed, gone, "the departed at their positions");
        for position in 0..self.run.len() {
            let before = gone.iter().filter(|at| **at < position).count();
            let expected = (!list.is_empty()).then(|| (position - before).min(list.len() - 1));
            assert_eq!(
                self.data.tile_after(position as u64),
                expected.map(|tile| tile as u64),
                "after {position}"
            );
        }
        assert!(self.data.commands.is_empty() && self.data.held.is_empty());
    }

    /// The last viewer is dropped, and the grid holds what the library does.
    fn close(&mut self) {
        let list = self.list(self.clock);
        let moved = !self.data.departed.is_empty() || self.data.catch_up;
        let generation = self.data.generation;
        let pill = self.data.state.may_have_changed;
        self.drop_viewer();
        if !pill {
            assert_eq!(self.data.generation, generation + u64::from(moved));
        }
        self.read_all();
        assert_eq!(self.run, list);
        assert_eq!(self.data.library_total(), Some(self.run.len() as u64));
        assert!(self.data.departed.is_empty());
        for position in 0..self.run.len().min(20) {
            assert_eq!(
                self.data.tile_at(position as u64),
                self.tiles[self.run[position]]
            );
        }
    }

    /// Everything that can happen now to what is out.
    fn events(&self) -> Vec<Event> {
        let commands = self.commands.keys().filter_map(|n| match self.applied(*n) {
            false => (!self.waits(*n)).then_some(Event::Apply(*n)),
            true => Some(Event::Answer(*n)),
        });
        let several = self.several.as_ref().and_then(|several| {
            let made = several.changed.is_some();
            let next = if made {
                Event::AnswerSeveral
            } else {
                Event::ApplySeveral
            };
            (made || !self.several_waits()).then_some(next)
        });
        let reads = (0..self.reads.len()).map(|at| match self.reads[at].computed {
            None => Event::Compute(at),
            Some(_) => Event::Land(at),
        });
        let notice = (!self.notices.is_empty()).then_some(Event::Notice);
        (commands.chain(several).chain(reads).chain(notice)).collect()
    }

    fn happen(&mut self, event: Event) {
        match event {
            Event::Apply(n) => self.apply(n),
            Event::Answer(n) => self.answer(n),
            Event::ApplySeveral => self.apply_several(),
            Event::AnswerSeveral => self.answer_several(),
            Event::Compute(at) => self.compute(at),
            Event::Land(at) => self.land(at),
            Event::Notice => self.notice(),
        }
    }
}

#[derive(Debug, Clone, Copy)]
enum Event {
    Apply(usize),
    Answer(usize),
    ApplySeveral,
    AnswerSeveral,
    Compute(usize),
    Land(usize),
    Notice,
}

/// Runs `start` with every order of the events that follow it, at most `depth` of them
/// chosen and the rest as they come, and returns how many orders there were.
fn every_order(start: impl Fn() -> World, depth: usize) -> usize {
    let mut runs = 0;
    // Which of the events possible at each step is taken, and how many were possible.
    let mut path: Vec<(usize, usize)> = Vec::new();
    loop {
        let mut world = start();
        let mut order = Vec::new();
        for step in 0..depth {
            let events = world.events();
            if events.is_empty() {
                break;
            }
            if step == path.len() {
                path.push((0, events.len()));
            }
            order.push(events[path[step].0]);
            let run = std::panic::AssertUnwindSafe(|| world.happen(events[path[step].0]));
            if let Err(panic) = std::panic::catch_unwind(run) {
                eprintln!("the order was {order:?}");
                std::panic::resume_unwind(panic);
            }
        }
        let run = std::panic::AssertUnwindSafe(|| {
            world.finish();
            world.close();
        });
        if let Err(panic) = std::panic::catch_unwind(run) {
            eprintln!("the order was {order:?}");
            std::panic::resume_unwind(panic);
        }
        runs += 1;
        while path.last().is_some_and(|(taken, of)| taken + 1 == *of) {
            path.pop();
        }
        match path.last_mut() {
            Some((taken, _)) => *taken += 1,
            None => return runs,
        }
    }
}

/// A grid of the Inbox scoped search, its results installed.
fn inbox_search() -> Data {
    let mut data = Data::new(Place::Inbox, None);
    data.reading = Some(SearchRead {
        q: "cat".into(),
        scope: SearchScope::Inbox,
        scoped: true,
        sort: Sort::Collection,
    });
    data
}

/// The grids an item can leave, each with a change that takes one out.
fn leaving() -> Vec<(fn() -> Data, Change)> {
    vec![
        (|| Data::new(Place::All, None), Change::MoveToTrash),
        (|| Data::new(Place::Inbox, None), Change::MoveToTrash),
        (|| Data::new(Place::Inbox, None), Change::MarkTriaged),
        (inbox_search, Change::MarkTriaged),
        (|| Data::new(Place::Trash, None), Change::Restore),
        (|| Data::new(Place::Trash, None), Change::DeleteForGood),
        (|| Data::new(Place::All, None), Change::MarkSensitive),
        (|| Data::new(Place::Trash, None), Change::MarkSensitive),
    ]
}

#[test]
fn a_leaving_command_and_a_page_read_end_the_same_in_every_order() {
    for (data, change) in leaving() {
        let runs = every_order(
            || {
                let mut world = World::two_of_three(data());
                world.take(3, change);
                // The third page is read now.
                world.look(130);
                world
            },
            8,
        );
        assert!(runs > 20, "{change:?}: {runs} orders");
    }
}

#[test]
fn a_leaving_command_and_its_own_page_read_again_end_the_same_in_every_order() {
    for (data, change) in leaving() {
        every_order(
            || {
                let mut world = World::shown(data(), 150);
                world.take(3, change);
                world.named(5, 2);
                world.follow();
                world
            },
            8,
        );
    }
}

#[test]
fn an_undo_taken_before_the_first_answer_ends_the_same_in_every_order() {
    for (place, change, undo) in [
        (Place::All, Change::MoveToTrash, Change::Restore),
        (Place::Inbox, Change::MarkTriaged, Change::ReturnToInbox),
        (Place::Trash, Change::Restore, Change::MoveToTrash),
        (
            Place::Inbox,
            Change::MarkSensitive,
            Change::MarkNotSensitive,
        ),
    ] {
        every_order(
            || {
                let mut world = World::two_of_three(Data::new(place, None));
                world.take(3, change);
                world.take(3, undo);
                world.look(130);
                world
            },
            8,
        );
    }
}

#[test]
fn one_item_leaving_while_another_returns_ends_the_same_in_every_order() {
    // The two changes hide each other in the total.
    every_order(
        || {
            let mut world = World::two_of_three(Data::new(Place::All, None));
            world.take(3, Change::MoveToTrash);
            world.apply(3);
            world.answer(3);
            world.notice();
            world.take(3, Change::Restore);
            world.take(60, Change::MoveToTrash);
            // Their page is read again, with one before the other.
            world.named(5, 2);
            world.follow();
            world
        },
        7,
    );
}

/// SplitMix64: enough for a test, and the same everywhere.
struct Random(u64);

impl Random {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    fn below(&mut self, bound: usize) -> usize {
        (self.next() % bound as u64) as usize
    }
}

/// Prints the seed if the test fails while it lives.
struct Seed(u64);

impl Drop for Seed {
    fn drop(&mut self) {
        if std::thread::panicking() {
            eprintln!("the seed was {}", self.0);
        }
    }
}

#[test]
fn whatever_this_device_does_the_run_keeps_every_item_once_and_in_order() {
    whatever_is_done(false);
}

#[test]
fn whatever_another_device_does_besides_the_run_keeps_every_item_once_and_in_order() {
    whatever_is_done(true);
}

impl World {
    /// Those of the items whose change over a selection the grid can follow, under the
    /// conditions of `other_changes`.
    fn followed(&mut self, of: &[usize]) -> Vec<usize> {
        if self.returning && !self.others_out() {
            self.returning = false;
        }
        let watched = !self.data.viewers.is_empty();
        if !watched || self.loose || !self.data.items.learned || self.returning {
            return Vec::new();
        }
        let others_out = self.others_out();
        if others_out && self.data.items.pages.values().any(|page| !page.fresh) {
            return Vec::new();
        }
        let departed = |n: usize| self.data.departed_at(id(n)).is_some();
        let followed = of.iter().copied().filter(|n| {
            let at = self.data.fresh_position_of(id(*n));
            at.is_some_and(|at| !self.data.misread.contains(&((at / PAGE) as u32)))
                && !(others_out && departed(*n))
        });
        let followed: Vec<usize> = followed.collect();
        self.returning = followed.iter().any(|n| departed(*n));
        followed
    }

    /// Another device changes the item, if the grid can follow it: loaded, on a page that
    /// is not off its places. One that departed is brought back only when nothing else of
    /// another device's is out, and nothing is taken out until that is met: the two would
    /// hide each other in the total. Nor is anything changed while a page of an earlier
    /// generation is to be read again for a change this one may have counted.
    fn other_changes(&mut self, n: usize, random: &mut Random) {
        let Some(at) = self.data.fresh_position_of(id(n)) else {
            return;
        };
        let misread = self.data.misread.contains(&((at / PAGE) as u32));
        let watched = !self.data.viewers.is_empty();
        if !watched || misread || self.loose || !self.data.items.learned || self.returning {
            return;
        }
        let stale = self.data.items.pages.values().any(|page| !page.fresh);
        if stale && self.others_out() {
            return;
        }
        if self.data.departed_at(id(n)).is_some() {
            if self.others_out() {
                return;
            }
            self.returning = true;
        }
        let kind = random.below(5);
        if kind == 4 {
            // An edit that takes it out of nothing.
            self.notices.push_back(Notice {
                items: vec![n],
                many: false,
                device: OTHER,
                at: self.clock,
                untold: false,
            });
            return;
        }
        self.other(n, |row| match kind {
            0 => row.trashed = !row.trashed,
            1 => row.inbox = !row.inbox,
            2 => row.tagged = !row.tagged,
            _ => row.deleted = row.trashed,
        });
        self.follow();
    }
}

fn whatever_is_done(others: bool) {
    const CHANGES: [Change; 7] = [
        Change::MoveToTrash,
        Change::Restore,
        Change::MarkTriaged,
        Change::ReturnToInbox,
        Change::DeleteForGood,
        Change::MarkSensitive,
        Change::MarkNotSensitive,
    ];
    let mut grids: Vec<Grid> = vec![
        || Data::new(Place::All, None),
        || Data::new(Place::Inbox, None),
        || Data::new(Place::Trash, None),
        inbox_search,
    ];
    if others {
        grids.extend([tag as Grid, search_for_the_inbox]);
    }
    for seed in 0..240 {
        let _seed = Seed(seed);
        let mut random = Random(seed);
        let mut world = World::shown(grids[seed as usize % grids.len()](), 420);
        for _ in 0..250 {
            if world.loose && !world.data.viewers.is_empty() && random.below(8) == 0 {
                world.drop_viewer();
            }
            match random.below(if others { 16 } else { 12 }) {
                0 | 1 => {
                    // On an item the grid holds, as a viewer's or a tile's is, read
                    // again in this generation or not.
                    let n = random.below(world.rows.len());
                    if world.holds(n) {
                        world.take(n, CHANGES[random.below(CHANGES.len())]);
                    }
                }
                2 => {
                    // On one that departed: an undo, most likely. Not on one whose page
                    // was evicted: with a restore and a move to the Trash both out it can
                    // come back and leave again with its place unknown.
                    let departed: Vec<u64> = world.data.departed.keys().copied().collect();
                    if !departed.is_empty() {
                        let n = world.run[departed[random.below(departed.len())] as usize];
                        if world.holds(n) {
                            world.take(n, CHANGES[random.below(CHANGES.len())]);
                        }
                    }
                }
                3 => world.look(random.below(420) as u64),
                4 => {
                    // A page goes from the cache. Not one `evict` keeps, with an item a
                    // command is out for; nor one with an item a notice still to come
                    // names: left out is a notice later than the eviction of a page over
                    // forty pages away, which shows the pill.
                    let mut keep: BTreeSet<u32> = world.data.pages_awaited().collect();
                    for n in world.notices.iter().flat_map(|notice| &notice.items) {
                        keep.extend(world.data.position_of(id(*n)).map(|at| (at / PAGE) as u32));
                    }
                    let page = random.below(5) as u32;
                    if !keep.contains(&page) {
                        world.data.items.pages.remove(&page);
                        world.follow();
                    }
                }
                5 => {
                    // Another device's edit of an item, which moves nothing. Often of a
                    // page's first, which its read lacks too when a lower one leaves.
                    let mut n = random.below(world.rows.len());
                    if others && random.below(2) == 0 {
                        n = world.run[(n % world.run.len()) / PAGE as usize * PAGE as usize];
                    }
                    if world.data.fresh_position_of(id(n)).is_some() {
                        world.named(n, 2);
                        world.follow();
                    }
                }
                12 | 13 => {
                    let n = random.below(world.rows.len());
                    if world.returning && !world.others_out() {
                        world.returning = false;
                    }
                    world.other_changes(n, &mut random);
                }
                14 | 15 => {
                    let change = CHANGES[random.below(CHANGES.len())];
                    let departed: Vec<u64> = world.data.departed.keys().copied().collect();
                    let undo = !departed.is_empty() && random.below(2) == 0;
                    let of: Vec<usize> = (0..1 + random.below(4))
                        .map(|_| match undo {
                            true => departed[random.below(departed.len())] as usize,
                            false => random.below(world.run.len().min(200)),
                        })
                        .map(|at| world.run[at])
                        .collect();
                    if world.several.is_none() {
                        world.take_several(&of, change, true);
                        if random.below(2) == 0 && world.holds(of[0]) {
                            // One on an item of it, queued behind it.
                            world.take(of[0], CHANGES[random.below(CHANGES.len())]);
                        }
                    }
                }
                6 if random.below(4) == 0 => {
                    // The app reloads the grid, or a reload waits for the first reads.
                    if random.below(2) == 0 {
                        assert!(world.data.reload().is_none());
                    } else {
                        world.data.reload_pending = true;
                    }
                    world.follow();
                }
                7 if random.below(4) == 0 => {
                    // The viewer is dropped, or one opened again.
                    if world.data.viewers.is_empty() {
                        world.data.viewers.insert(VIEWER);
                    } else {
                        world.drop_viewer();
                    }
                    world.follow();
                }
                _ => {
                    let events = world.events();
                    if !events.is_empty() {
                        world.happen(events[random.below(events.len())]);
                    }
                }
            }
        }
        world.data.viewers.insert(VIEWER);
        world.finish();
        world.close();
    }
}

#[test]
fn a_command_that_fails_after_its_notice_was_left_alone_is_met_as_another_devices_change() {
    let no_answer = || Err(StateError::NoAnswer { detail: "x".into() });
    // The library made the change, and its answer was lost.
    let mut world = World::two_of_three(Data::new(Place::All, None));
    world.take(3, Change::MoveToTrash);
    world.apply(3);
    world.notice();
    assert!(world.data.refresh.is_empty(), "left alone");
    world.commands.clear();
    world
        .data
        .command_answered(id(3), Change::MoveToTrash, &no_answer());
    assert!(world.data.departed.is_empty());
    assert_eq!(world.data.refresh, [0].into());
    world.read_all();
    assert_eq!(departed(&world.data), [3], "found gone");
    assert!(!world.data.state.may_have_changed);
    world.finish();
    world.close();

    // With no viewer left it is a change of this device's own again: a reload.
    let mut world = World::two_of_three(Data::new(Place::All, None));
    world.take(3, Change::MoveToTrash);
    world.apply(3);
    world.notice();
    world.data.close_viewer(VIEWER);
    assert_eq!(world.data.generation, 1, "nothing departed");
    world
        .data
        .command_answered(id(3), Change::MoveToTrash, &no_answer());
    assert_eq!(world.data.generation, 2);
}

#[test]
fn a_read_that_fails_is_a_failure_whenever_it_was_asked_for() {
    let mut world = World::two_of_three(Data::new(Place::All, None));
    world.take(3, Change::MoveToTrash);
    world.look(130);
    world.apply(3);
    world.answer(3);
    assert_eq!(world.data.departures, 1);
    let failed = Err(crate::api::ClientError::Protocol { detail: "x".into() });
    world.data.answered((1, 0), ListKind::Items, 2, failed);
    assert!(world.data.items.failed.contains_key(&2));
}

#[test]
fn a_page_whose_items_all_departed_is_a_page() {
    let mut world = World::two_of_three(Data::new(Place::All, None));
    for n in 100..200 {
        world.take(n, Change::MoveToTrash);
        world.apply(n);
        world.answer(n);
    }
    assert_eq!(world.data.library_range(1), (100, 1));
    assert_eq!(world.data.library_range(2), (100, 100));
    world.data.items.pages.remove(&1);
    world.look(150);
    world.read_all();
    assert_eq!(world.data.tile_at(150), tile(150));
    world.finish();
    world.close();
}

#[test]
fn an_answer_too_short_leaves_waiting_before_a_departed_item() {
    let mut world = World::two_of_three(Data::new(Place::All, None));
    world.take(3, Change::MoveToTrash);
    world.apply(3);
    world.answer(3);
    assert_eq!(
        world.data.lay(0, vec![tile(0)]),
        [tile(0), Tile::Waiting, Tile::Waiting, tile(3)]
    );
    assert_eq!(world.data.lay(1, Vec::new()), []);
}

#[test]
fn a_grid_with_no_viewer_reloads_at_the_answer_for_an_item_it_holds() {
    let grid = || {
        let mut world = World::two_of_three(Data::new(Place::All, None));
        world.data.viewers.clear();
        world.data
    };
    let after = |change, result| {
        let mut data = grid();
        data.command_answered(id(3), change, &result);
        data.generation - 1
    };
    assert_eq!(after(Change::MoveToTrash, Ok(())), 1);
    assert_eq!(after(Change::MoveToTrash, Err(StateError::Gone)), 1);
    assert_eq!(after(Change::MoveToTrash, Err(StateError::NotAllowed)), 0);
    assert_eq!(after(Change::MarkTriaged, Ok(())), 0, "it stays in All");
    let mut data = grid();
    data.command_answered(id(900), Change::MoveToTrash, &Ok(()));
    assert_eq!(data.generation, 1, "it holds no such item");

    // While the first reads are out they may be from before the change.
    data.begin_generation(true);
    data.command_answered(id(3), Change::MoveToTrash, &Ok(()));
    assert!(data.reload_pending);
}

/// What a change over a selection answers of these items, or of too many to name.
fn changed(count: u64, items: Option<&[usize]>) -> Result<SelectionChanged, StateError> {
    Ok(SelectionChanged {
        collections: Vec::new(),
        count,
        items: items.map(|items| items.iter().copied().map(id).collect()),
    })
}

#[test]
fn a_grid_with_no_viewer_reloads_at_the_answer_over_a_selection_it_loses() {
    let grid = || {
        let mut world = World::two_of_three(Data::new(Place::All, None));
        world.data.viewers.clear();
        world.data
    };
    let after = |change, result| {
        let mut data = grid();
        data.selection_answered(change, &result);
        data.generation - 1
    };
    assert_eq!(after(Change::MoveToTrash, changed(2, Some(&[900, 3]))), 1);
    assert_eq!(after(Change::MarkSensitive, changed(1, Some(&[3]))), 1);
    assert_eq!(after(Change::MoveToTrash, changed(200_000, None)), 1);
    // The notice tells of items not loaded, and nothing leaves All by these.
    assert_eq!(after(Change::MoveToTrash, changed(1, Some(&[900]))), 0);
    assert_eq!(after(Change::MarkTriaged, changed(1, Some(&[3]))), 0);
    assert_eq!(after(Change::MoveToTrash, changed(0, Some(&[]))), 0);
    assert_eq!(after(Change::MoveToTrash, Err(StateError::NotAllowed)), 0);

    // While the first reads are out they may be from before the change.
    let mut data = grid();
    data.begin_generation(true);
    data.selection_answered(Change::MoveToTrash, &changed(1, Some(&[900])));
    assert!(data.reload_pending);

    // A device that sees sensitive items loses none by the mark.
    let mut data = grid();
    data.sees_sensitive = true;
    data.selection_answered(Change::MarkSensitive, &changed(1, Some(&[3])));
    assert_eq!(data.generation, 1);
}

#[test]
fn a_change_over_a_selection_ends_the_same_in_every_order_under_a_viewer() {
    for (grid, change) in leaving() {
        if change == Change::DeleteForGood {
            // That is a job's over a selection.
            continue;
        }
        let runs = every_order(
            || {
                let mut world = World::two_of_three(grid());
                world.change_several(&[3, 150, 20], change);
                world.look(130);
                world
            },
            7,
        );
        assert!(runs > 1, "{change:?}: {runs} orders");
    }
}

#[test]
fn what_left_by_a_command_or_a_selection_comes_back_by_a_selection_in_every_order() {
    for (place, out, back) in [
        (Place::All, Change::MoveToTrash, Change::Restore),
        (Place::Inbox, Change::MarkTriaged, Change::ReturnToInbox),
    ] {
        for by_selection in [false, true] {
            every_order(
                || {
                    let mut world = World::two_of_three(Data::new(place, None));
                    if by_selection {
                        world.change_several(&[3], out);
                    } else {
                        world.take(3, out);
                    }
                    world.answer_commands();
                    if by_selection {
                        world.notice();
                    }
                    world.read_all();
                    assert_eq!(departed(&world.data), [3]);
                    world.change_several(&[3], back);
                    world.look(130);
                    world
                },
                7,
            );
        }
    }
}

#[test]
fn what_a_change_over_too_many_to_name_brings_back_is_found_though_a_command_on_it_is_out() {
    for (place, out, back, own) in [
        (
            Place::All,
            Change::MoveToTrash,
            Change::Restore,
            Change::MarkTriaged,
        ),
        (
            Place::Inbox,
            Change::MarkTriaged,
            Change::ReturnToInbox,
            Change::Restore,
        ),
    ] {
        every_order(
            || {
                let mut world = World::two_of_three(Data::new(place, None));
                world.take(3, out);
                world.answer_commands();
                world.read_all();
                assert_eq!(departed(&world.data), [3]);
                world.change_many(&[3], back);
                // It waits for the change.
                world.take(3, own);
                world.answer_several_with(false);
                world.look(130);
                world
            },
            7,
        );
    }
}

#[test]
fn a_grid_catches_up_with_a_change_over_a_selection_once_its_viewer_closes() {
    // None of the items is loaded, and no notice comes.
    let mut world = World::two_of_three(Data::new(Place::All, None));
    world.change_several(&[230], Change::MoveToTrash);
    world.notices.clear();
    world.answer_several();
    assert_eq!(world.data.generation, 1, "nothing moves under the viewer");
    world.data.close_viewer(VIEWER);
    assert_eq!(world.data.generation, 2);
    world.follow();
    world.read_all();
    assert_eq!(world.data.library_total(), Some(249));
    // It has caught up.
    world.data.viewers.insert(VIEWER);
    world.data.close_viewer(VIEWER);
    assert_eq!(world.data.generation, 2);
}

#[test]
fn the_end_of_a_purge_has_the_trash_alone_read_again() {
    let after = |place, watched: bool| {
        let mut data = World::two_of_three(Data::new(place, None)).data;
        if !watched {
            data.viewers.clear();
        }
        data.purge_ended();
        let at_once = data.generation - 1;
        data.close_viewer(VIEWER);
        (at_once, data.generation - 1)
    };
    assert_eq!(after(Place::Trash, false), (1, 1));
    assert_eq!(after(Place::Trash, true), (0, 1));
    assert_eq!(after(Place::All, false), (0, 0));
    assert_eq!(after(Place::All, true), (0, 0));
}

#[test]
fn a_viewer_dropped_while_another_is_open_changes_nothing() {
    let mut world = World::two_of_three(Data::new(Place::All, None));
    world.data.viewers.insert(2);
    world.take(3, Change::MoveToTrash);
    world.apply(3);
    world.answer(3);
    world.data.close_viewer(2);
    assert_eq!((world.data.generation, world.data.departed.len()), (1, 1));
    world.finish();
    world.close();
}

#[test]
fn a_dropped_viewer_leaves_what_is_shown_moved_up_until_the_new_tiles_answer() {
    let mut world = World::two_of_three(Data::new(Place::All, None));
    for n in [3, 120] {
        world.take(n, Change::MoveToTrash);
        world.apply(n);
        world.answer(n);
    }
    let version = world.data.state.tiles_version;
    world.data.close_viewer(VIEWER);
    world.data.follow_up();
    assert_eq!(world.data.state.item_count, Some(248));
    assert!(world.data.state.tiles_version > version);
    let left: Vec<Tile> = (0..200)
        .filter(|n| ![3, 120].contains(n))
        .map(tile)
        .collect();
    assert_eq!(world.data.tiles(0, 198), left);
    assert_eq!(world.data.tile_at(198), Tile::Waiting);
}

#[test]
fn the_tile_after_counts_the_children_and_is_none_until_the_counts_are_known() {
    let mut data = Data::new(Place::Tag { id: 1 }, None);
    data.items.total = Some(2);
    data.derive();
    assert_eq!(data.tile_after(1), None);
    data.children.total = Some(5);
    data.derive();
    assert_eq!(data.tile_after(1), Some(6));
    data.items.total = Some(0);
    assert_eq!(data.tile_after(0), None);
}

#[test]
fn a_page_with_an_item_a_command_is_out_for_is_not_evicted() {
    let mut data = Data::new(Place::All, None);
    let count = crate::grid::data::MAX_ITEM_PAGES as u32 + 5;
    data.items.total = Some(u64::from(count) * PAGE);
    data.items.learned = true;
    data.shown = Some((0, 10));
    for page in 0..count {
        let first = page as usize * PAGE as usize;
        data.store(ListKind::Items, page, vec![tile(first)]);
    }
    let last = (count - 1) as usize * PAGE as usize;
    data.command_taken(id(last), Change::MoveToTrash);
    data.evict();
    assert!(data.position_of(id(last)).is_some());
    assert!(!data.items.pages.contains_key(&(count - 2)));
}

/// All with its first page read, and a search of it whose first read failed.
fn failed_search() -> Data {
    let mut data = World::two_of_three(Data::new(Place::All, None)).data;
    data.viewers.clear();
    let search = GridSearch {
        text: "red".into(),
        everywhere: false,
    };
    data.set_search(Some(search), TextUnits::Utf8).unwrap();
    let job = data.begin_search_read().expect("a good text is read");
    data.search_answered(job.seq, SearchOutcome::Failed(GridFailure::NoAnswer));
    data.follow_up();
    assert_eq!(search_answer(&data), Some(SearchAnswer::Failed));
    data
}

fn search_answer(data: &Data) -> Option<SearchAnswer> {
    data.state.search.as_ref().map(|view| view.answer)
}

#[test]
fn a_reload_of_this_devices_own_change_keeps_a_searchs_failure_and_the_place_is_read_after() {
    let notice = |data: &mut Data| data.items_changed(&[id(3)], &[ApiPlace::All], Some(MINE), MINE);
    let at_once: fn(&mut Data) = |data| data.apply(Reaction::ReloadNow, None);
    let waiting: fn(&mut Data) = |data| data.reload_pending = true;
    for reload in [at_once, waiting] {
        let mut data = failed_search();
        let generation = data.generation;
        reload(&mut data);
        data.follow_up();
        assert_eq!(data.generation, generation + 1);
        assert!(matches!(data.state.status, GridStatus::Failed { .. }));
        assert_eq!(search_answer(&data), Some(SearchAnswer::Failed));
        assert!(data.plan().is_empty(), "nothing is read while it stands");
        // The search ended: the place is read.
        data.set_search(None, TextUnits::Utf8).unwrap();
        data.follow_up();
        data.fields = Step::Done;
        assert!(matches!(data.plan()[..], [Job::Page { page: 0, .. }]));
    }
    // And with a new search's read begun.
    let mut data = failed_search();
    notice(&mut data);
    assert!(data.begin_search_read().is_some());
    data.fields = Step::Done;
    assert!(matches!(data.plan()[..], [Job::Page { page: 0, .. }]));
}

#[test]
fn a_search_whose_first_read_is_out_at_an_answer_is_read_again() {
    let mut data = World::two_of_three(Data::new(Place::All, None)).data;
    data.search_out = true;
    data.command_answered(id(3), Change::MoveToTrash, &Ok(()));
    assert!(data.after_install.reload);
}

#[test]
fn an_item_that_comes_back_elsewhere_may_have_changed_the_grid() {
    let mut world = World::two_of_three(Data::new(Place::All, None));
    for change in [Change::MoveToTrash, Change::Restore] {
        world.take(3, change);
        world.apply(3);
        world.answer(3);
    }
    // In a grid ordered by Changed it comes first.
    let mut tiles: Vec<Tile> = (0..100).filter(|n| *n != 3).map(tile).collect();
    tiles.insert(0, tile(3));
    let answered = Answer {
        total: 250,
        until: Some(UNTIL),
        tiles,
        orders: None,
        unseen: None,
        query: None,
    };
    let read = world.reads.iter().find(|read| read.page == 0);
    let asked = read.map(|read| (read.generation, read.departures));
    let asked = asked.expect("its page is read again");
    world.data.answered(asked, ListKind::Items, 0, Ok(answered));
    assert!(world.data.state.may_have_changed);
    assert_eq!(world.data.tile_at(3), tile(3), "nothing moved");
}

/// A grid whose third page is still an earlier generation's: item 210 is held, stale,
/// under a viewer on it.
fn stale_page() -> World {
    let mut world = World::two_of_three(Data::new(Place::All, None));
    world.look(210);
    world.read_all();
    assert!(world.data.reload().is_none());
    world.follow();
    // The first read lands, and the page of the viewer is not read yet.
    world.compute(0);
    world.land(0);
    assert!(world.holds(210) && world.data.fresh_position_of(id(210)).is_none());
    world
}

#[test]
fn a_command_on_an_item_of_a_stale_page_ends_the_same_in_every_order() {
    // Taken after the first read landed, and before.
    every_order(
        || {
            let mut world = stale_page();
            world.take(210, Change::MoveToTrash);
            world
        },
        7,
    );
    every_order(
        || {
            let mut world = World::two_of_three(Data::new(Place::All, None));
            world.look(210);
            world.read_all();
            world.take(210, Change::MoveToTrash);
            world.data.reload();
            world.follow();
            world
        },
        7,
    );
    // An undo is out for one that departed when the generation begins.
    every_order(
        || {
            let mut world = World::two_of_three(Data::new(Place::All, None));
            world.take(3, Change::MoveToTrash);
            world.apply(3);
            world.answer(3);
            world.notice();
            world.take(3, Change::Restore);
            world.data.reload();
            world.follow();
            world
        },
        7,
    );
}

#[test]
fn a_command_on_an_item_the_grid_never_held_reloads_nothing() {
    let mut world = World::two_of_three(Data::new(Place::All, None));
    let generation = world.data.generation;
    world.data.command_taken(id(900), Change::MoveToTrash);
    assert!(!world.data.in_doubt(249));
    world
        .data
        .command_answered(id(900), Change::MoveToTrash, &Ok(()));
    world.data.follow_up();
    assert_eq!(world.data.generation, generation);
    // Nor does a change that takes nothing out of the grid, or into it.
    let mut world = stale_page();
    let generation = world.data.generation;
    world.data.command_taken(id(210), Change::MarkTriaged);
    assert!(!world.data.in_doubt(249));
    world
        .data
        .command_answered(id(210), Change::MarkTriaged, &Ok(()));
    world.data.follow_up();
    assert_eq!(world.data.generation, generation);
}

#[test]
fn a_departed_item_whose_restore_got_no_answer_has_its_next_notice_met() {
    let departed = || {
        let mut world = World::two_of_three(Data::new(Place::All, None));
        world.take(3, Change::MoveToTrash);
        world.apply(3);
        world.answer(3);
        world
    };
    // Its own notice, late: left alone.
    let mut world = departed();
    world.named(3, MINE);
    assert!(world.data.refresh.is_empty());

    // The restore was made, and its answer lost.
    let mut world = departed();
    world.notice();
    world.take(3, Change::Restore);
    world.apply(3);
    let no_answer = StateError::NoAnswer { detail: "x".into() };
    world.answer_with(3, Err(no_answer.clone()));
    assert!(world.data.refresh.is_empty(), "no notice yet");
    world.named(3, MINE);
    assert_eq!(world.data.refresh, [0].into());

    // Tried again and answered well, nothing is uncertain any more.
    let mut world = departed();
    world.take(3, Change::Restore);
    world.answer_with(3, Err(no_answer));
    world.take(3, Change::MoveToTrash);
    world.apply(3);
    world.answer(3);
    world.named(3, MINE);
    assert!(world.data.refresh.is_empty());
}

/// All of 250 items under a viewer, with the items `numbers` moved to the Trash.
fn trashed(numbers: &[usize]) -> World {
    let mut world = World::two_of_three(Data::new(Place::All, None));
    for n in numbers {
        world.look(*n as u64);
        world.read_all();
        world.take(*n, Change::MoveToTrash);
        world.apply(*n);
        world.answer(*n);
        world.notice();
    }
    world.read_all();
    world
}

fn departed(data: &Data) -> Vec<u64> {
    data.departed.keys().copied().collect()
}

#[test]
fn a_reload_under_a_viewer_keeps_the_departed_and_a_new_order_or_search_forgets_them() {
    let mut world = trashed(&[0, 1, 2]);
    assert!(world.data.reload().is_none());
    world.follow();
    assert_eq!(departed(&world.data), [0, 1, 2]);
    assert_eq!(world.data.state.item_count, Some(250));
    world.finish();
    world.close();

    let mut world = trashed(&[0, 1, 2]);
    world.data.install_order(GridOrder::Random { seed: 1 });
    assert!(departed(&world.data).is_empty());

    let mut world = trashed(&[0, 1, 2]);
    let search = GridSearch {
        text: "red".into(),
        everywhere: false,
    };
    let data = &mut world.data;
    data.set_search(Some(search), TextUnits::Utf8).unwrap();
    let job = data.begin_search_read().unwrap();
    assert_eq!(departed(data), [0, 1, 2], "until its results are shown");
    let read = SearchRead {
        q: "red".into(),
        scope: SearchScope::All,
        scoped: false,
        sort: Sort::Collection,
    };
    let answer = Answer {
        total: 1,
        until: Some(UNTIL),
        tiles: vec![tile(9)],
        orders: None,
        unseen: None,
        query: None,
    };
    data.search_answered(job.seq, SearchOutcome::Found(read, answer));
    assert!(departed(data).is_empty());
}

#[test]
fn a_departed_item_past_a_shortened_end_moves_up_to_it() {
    let mut world = trashed(&[3, 247, 249]);
    // Another device deleted the last hundred and ten.
    for row in &mut world.rows[140..] {
        row.deleted = true;
    }
    world.watched = false;
    world.look(0);
    assert!(world.data.reload().is_none());
    world.data.follow_up();
    let jobs = |data: &mut Data| {
        data.fields = Step::Done;
        data.plan()
    };
    let mut landed = 0;
    while !world.data.items.learned {
        let plan = jobs(&mut world.data);
        let Some(Job::Page {
            page: 0,
            offset,
            limit,
            departures,
            ..
        }) = plan.first()
        else {
            panic!("the first read: {plan:?}");
        };
        let list: Vec<usize> = (0..140).filter(|n| *n != 3).collect();
        let to = (*offset + *limit) as usize;
        let answer = Answer {
            total: 139,
            until: Some(UNTIL),
            tiles: (list[*offset as usize..to].iter())
                .map(|n| tile(*n))
                .collect(),
            orders: None,
            unseen: None,
            query: None,
        };
        let asked = (world.data.generation, *departures);
        world.data.answered(asked, ListKind::Items, 0, Ok(answer));
        world.data.follow_up();
        landed += 1;
        assert!(landed < 4, "it settles");
    }
    assert_eq!(world.data.state.item_count, Some(142));
    assert_eq!(departed(&world.data), [3, 140, 141]);
    assert_eq!(world.data.departed[&140].item, id(247));
    assert_eq!(world.data.departed[&141].item, id(249));
}

#[test]
fn a_departed_item_the_library_has_again_is_departed_no_more() {
    // Another device restored it: found by the first read of a reload, by a later one,
    // and by the read again its notice asks for.
    for (n, reload) in [(3, true), (230, true), (3, false), (230, false)] {
        let mut world = trashed(&[n, 120]);
        world.rows[n].trashed = false;
        if reload {
            world.look(0);
            assert!(world.data.reload().is_none());
            // Until its page is read, the pages after it are laid one off.
            world.watched = false;
        } else {
            world.named(n, 2);
        }
        world.data.follow_up();
        for _ in 0..40 {
            world.data.viewing.insert(VIEWER, n as u64);
            world.data.follow_up();
            world.data.fields = Step::Done;
            for job in world.data.plan() {
                if let Job::Page {
                    page,
                    offset,
                    limit,
                    departures,
                    ..
                } = job
                {
                    let list = world.list(world.clock);
                    let from = (offset as usize).min(list.len());
                    let to = (from + limit as usize).min(list.len());
                    let answer = Answer {
                        total: list.len() as u64,
                        until: Some(UNTIL),
                        tiles: list[from..to].iter().map(|n| tile(*n)).collect(),
                        orders: None,
                        unseen: None,
                        query: None,
                    };
                    let asked = (world.data.generation, departures);
                    world
                        .data
                        .answered(asked, ListKind::Items, page, Ok(answer));
                    world.data.follow_up();
                }
            }
        }
        assert_eq!(departed(&world.data), [120], "{n} {reload}");
        world.finish();
        world.close();
    }
}

#[test]
fn a_reload_under_a_viewer_reads_once_the_commands_out_are_answered() {
    let mut world = trashed(&[]);
    assert!(world.data.reload().is_none());
    world.follow();
    let asked = world.reads.len();
    // One taken while the first read is out: that read is dropped.
    world.take(3, Change::MoveToTrash);
    world.compute(0);
    world.land(0);
    assert!(!world.data.items.learned);
    assert_eq!((asked, world.reads.len()), (1, 0));
    assert!(world.data.state.refreshing);
    assert_eq!(world.data.tiles(0, 5), [0, 1, 2, 3, 4].map(tile));
    world.apply(3);
    world.answer(3);
    assert_eq!(world.reads.len(), 1);
    world.finish();
    world.close();
}

#[test]
fn the_pages_read_before_a_departed_item_was_found_again_are_read_again() {
    let mut world = trashed(&[3]);
    world.rows[3].trashed = false;
    // The viewer's page is read first, one off.
    world.data.shown = None;
    world.look(230);
    world.watched = false;
    assert!(world.data.reload().is_none());
    world.data.follow_up();
    let read = |data: &mut Data, wanted: u32| {
        data.fields = Step::Done;
        for job in data.plan() {
            let Job::Page {
                page,
                offset,
                limit,
                departures,
                ..
            } = job
            else {
                continue;
            };
            assert_eq!(page, wanted);
            let to = (offset + limit).min(250);
            let answer = Answer {
                total: 250,
                until: Some(UNTIL),
                tiles: (offset..to).map(|n| tile(n as usize)).collect(),
                orders: None,
                unseen: None,
                query: None,
            };
            let asked = (data.generation, departures);
            data.answered(asked, ListKind::Items, page, Ok(answer));
        }
        data.follow_up();
    };
    read(&mut world.data, 2);
    assert_eq!(world.data.tile_at(230), tile(229));
    world.data.viewing.insert(VIEWER, 3);
    world.data.items.pages.remove(&1);
    // Found, and its page asked for again.
    let mut plan = world.data.plan();
    plan.retain(|job| matches!(job, Job::Page { page: 0, .. }));
    let [Job::Page { departures, .. }] = plan[..] else {
        panic!("{plan:?}");
    };
    let answer = Answer {
        total: 250,
        until: Some(UNTIL),
        tiles: (0..99).map(tile).collect(),
        orders: None,
        unseen: None,
        query: None,
    };
    let asked = (world.data.generation, departures);
    world.data.answered(asked, ListKind::Items, 0, Ok(answer));
    world.data.follow_up();
    assert!(departed(&world.data).is_empty());
    assert_eq!(world.data.state.item_count, Some(250));
    world.data.viewing.insert(VIEWER, 230);
    world.data.items.in_flight.clear();
    let again = world.data.plan();
    let two = |job: &Job| {
        matches!(
            job,
            Job::Page {
                page: 2,
                offset: 200,
                ..
            }
        )
    };
    assert!(again.iter().any(two), "{again:?}");
}

#[test]
fn an_item_trashed_again_is_in_the_trash_a_reload_reads() {
    let mut world = World::two_of_three(Data::new(Place::Trash, None));
    for change in [Change::Restore, Change::MoveToTrash] {
        world.take(3, change);
        world.apply(3);
        world.answer(3);
    }
    assert_eq!(departed(&world.data), [3], "newer than the snapshot");
    assert!(world.data.reload().is_none());
    assert!(departed(&world.data).is_empty());
    world.follow();
    world.finish();
    world.close();
}

#[test]
fn a_restore_out_when_the_viewer_closes_leaves_a_total_that_counts_it_in_doubt() {
    let mut world = trashed(&[3]);
    world.take(3, Change::Restore);
    world.drop_viewer();
    world.compute(0);
    world.land(0);
    assert!(world.data.items.learned);
    assert!(world.data.in_doubt(250) && !world.data.in_doubt(249));
}

#[test]
fn an_undo_in_the_trash_while_a_reload_reads_shows_no_pill() {
    let mut world = World::two_of_three(Data::new(Place::Trash, None));
    world.look(210);
    world.read_all();
    world.take(210, Change::Restore);
    world.apply(210);
    world.answer(210);
    world.notice();
    assert!(world.data.reload().is_none());
    world.follow();
    // It is trashed again, which puts it first, with the first read out.
    world.take(210, Change::MoveToTrash);
    world.apply(210);
    world.answer(210);
    assert!(!world.data.items.learned);
    world.read_all();
    world.notice();
    assert!(!world.data.state.may_have_changed);
    assert_eq!(world.data.tile_at(0), tile(210));
    assert_eq!(world.data.tile_at(210), tile(209));
    world.finish();
    world.close();
}

#[test]
fn a_late_notice_after_the_reload_of_its_answer_shows_no_pill() {
    let mut world = World::two_of_three(Data::new(Place::All, None));
    world.data.viewers.clear();
    world.watched = false;
    world.take(3, Change::MoveToTrash);
    world.apply(3);
    world.answer(3);
    assert_eq!(world.data.generation, 2);
    world.data.viewers.insert(VIEWER);
    world.read_all();
    assert!(!world.holds(3));
    world.notice();
    assert!(!world.data.state.may_have_changed);
}

#[test]
fn a_notice_before_the_answer_for_an_item_not_read_again_yet_shows_no_pill() {
    let mut world = stale_page();
    // It stays in All.
    world.take(210, Change::MarkTriaged);
    world.apply(210);
    world.notice();
    assert!(!world.data.state.may_have_changed);
    world.answer(210);
    assert!(!world.data.state.may_have_changed);
    world.finish();
    world.close();
}

/// A grid of a tag, its children left out.
fn tag() -> Data {
    let mut data = Data::new(Place::Tag { id: 1 }, None);
    data.has_children = false;
    data
}

/// A grid of All searched for the Inbox.
fn search_for_the_inbox() -> Data {
    let mut data = Data::new(Place::All, None);
    data.reading = Some(SearchRead {
        q: "is:inbox".into(),
        scope: SearchScope::All,
        scoped: false,
        sort: Sort::Collection,
    });
    data
}

type Grid = fn() -> Data;
type Edit = fn(&mut Row);

/// The grids another device can take an item out of, how, and how it is brought back.
fn taken_out() -> [(Grid, Edit, Edit); 6] {
    [
        (
            || Data::new(Place::All, None),
            |row| row.trashed = true,
            |row| row.trashed = false,
        ),
        (tag, |row| row.tagged = false, |row| row.tagged = true),
        (tag, |row| row.trashed = true, |row| row.trashed = false),
        (
            || Data::new(Place::Inbox, None),
            |row| row.inbox = false,
            |row| row.inbox = true,
        ),
        (
            search_for_the_inbox,
            |row| row.inbox = false,
            |row| row.inbox = true,
        ),
        (
            inbox_search,
            |row| row.inbox = false,
            |row| row.inbox = true,
        ),
    ]
}

#[test]
fn an_item_another_device_takes_out_keeps_its_place_and_is_back_there_with_its_return() {
    for (at, (grid, out, back)) in taken_out().into_iter().enumerate() {
        let mut world = World::two_of_three(grid());
        for n in [3, 150] {
            world.other(n, out);
            world.notice();
            world.read_all();
        }
        assert_eq!(departed(&world.data), [3, 150], "{at}");
        assert_eq!(world.data.state.item_count, Some(250));
        // The third page is read at what the library has it at.
        world.look(210);
        world.read_all();
        assert_eq!(world.data.tile_at(210), tile(210), "{at}");

        world.other(3, back);
        world.notice();
        world.read_all();
        assert_eq!(departed(&world.data), [150], "{at}");
        assert_eq!(world.data.tile_at(3), tile(3));
        assert!(!world.data.state.may_have_changed, "{at}");
        world.finish();
        world.close();
    }
}

#[test]
fn an_item_marked_triaged_here_leaves_a_search_for_the_inbox_and_an_undo_brings_it_back() {
    let mut world = World::two_of_three(search_for_the_inbox());
    let act = |world: &mut World, change| {
        world.take(3, change);
        world.apply(3);
        world.answer(3);
        world.notice();
        world.read_all();
    };
    act(&mut world, Change::MarkTriaged);
    assert_eq!(departed(&world.data), [3]);
    act(&mut world, Change::ReturnToInbox);
    assert!(departed(&world.data).is_empty());
    assert!(!world.data.state.may_have_changed);
    world.finish();
    world.close();
}

#[test]
fn a_change_of_another_devices_ends_the_same_in_every_order_against_a_read_and_a_command() {
    for (grid, out, back) in taken_out() {
        // With a page read, and a command on another item.
        every_order(
            || {
                let mut world = World::two_of_three(grid());
                world.other(3, out);
                world.take(60, Change::MoveToTrash);
                world.look(130);
                world
            },
            6,
        );
        // Two of them, on two pages.
        every_order(
            || {
                let mut world = World::two_of_three(grid());
                world.look(130);
                world.other(3, out);
                world.other(150, out);
                world
            },
            7,
        );
        // A return.
        every_order(
            || {
                let mut world = World::two_of_three(grid());
                world.other(3, out);
                world.notice();
                world.read_all();
                world.other(3, back);
                world.look(130);
                world.take(60, Change::MoveToTrash);
                world
            },
            6,
        );
    }
}

/// `n`s the notice of another device names.
fn named_together(world: &mut World, named: &[usize]) {
    world.notices.clear();
    let items: Vec<ItemId> = named.iter().map(|n| id(*n)).collect();
    let places = [ApiPlace::All];
    (world.data).items_changed(&items, &places, Some(OTHER), MINE);
    world.follow();
}

#[test]
fn a_notice_of_loaded_and_unloaded_items_keeps_the_loaded_that_left() {
    let mut world = World::two_of_three(Data::new(Place::All, None));
    for n in [3, 150, 240] {
        world.other(n, |row| row.trashed = true);
    }
    // 240 is not loaded.
    world.limit = Some(1);
    named_together(&mut world, &[3, 150, 240]);
    assert!(world.data.state.may_have_changed, "240 is not loaded");
    world.read_all();
    assert_eq!(departed(&world.data), [3, 150]);
}

#[test]
fn an_item_that_only_moved_departs_from_nothing_and_may_have_changed_the_grid() {
    // In a grid ordered by Changed, oldest first, a change takes an item to the end; the
    // other way, to the front.
    let mut last: Vec<usize> = (0..250).filter(|n| *n != 3).collect();
    let mut first = last.clone();
    last.push(3);
    first.insert(0, 3);
    for list in [last, first] {
        let mut world = World::two_of_three(Data::new(Place::All, None));
        let before = world.data.tiles(0, 200);
        world.named(3, OTHER);
        world.data.follow_up();
        let Some(Job::Page {
            page: 0,
            departures,
            ..
        }) = world.data.plan().first().cloned()
        else {
            panic!("its page is read again");
        };
        let answer = Answer {
            total: 250,
            until: Some(UNTIL),
            tiles: list[..100].iter().map(|n| tile(*n)).collect(),
            orders: None,
            unseen: None,
            query: None,
        };
        let asked = (1, departures);
        (world.data).answered(asked, ListKind::Items, 0, Ok(answer));
        assert!(departed(&world.data).is_empty());
        assert!(world.data.state.may_have_changed);
        assert_eq!(world.data.tiles(0, 200), before);
    }
}

#[test]
fn a_page_read_before_the_notice_is_read_again_once_what_left_is_found() {
    let mut world = World::two_of_three(Data::new(Place::All, None));
    world.other(3, |row| row.trashed = true);
    world.look(210);
    while !world.reads.is_empty() {
        world.compute(0);
        world.land(0);
    }
    assert_eq!(world.data.tile_at(210), tile(211), "one off");
    world.notice();
    world.read_all();
    assert_eq!(world.data.tile_at(210), tile(210));
    world.finish();
    world.close();
}

#[test]
fn a_page_with_an_unexpected_total_is_put_off_while_others_are_read_again() {
    let mut world = World::two_of_three(Data::new(Place::All, None));
    world.other(3, |row| row.trashed = true);
    world.look(210);
    // The third page is computed after the change, and lands after its notice.
    world.compute(0);
    world.notice();
    world.land(0);
    assert_eq!(world.data.tile_at(210), Tile::Waiting);
    assert!(!world.data.state.may_have_changed);
    world.read_all();
    assert_eq!(world.data.tile_at(210), tile(210));
    assert!(!world.data.state.may_have_changed);
    world.finish();
    world.close();
}

#[test]
fn an_item_named_is_not_taken_for_gone_when_a_lower_one_leaves_under_its_read() {
    let mut world = World::shown(Data::new(Place::All, None), 420);
    world.data.shown = Some((0, 20));
    world.read_all();
    world.look(150);
    world.read_all();
    // The third page's first item is only edited. Its page's read is out when 3 leaves.
    world.named(200, OTHER);
    world.follow();
    world.other(3, |row| row.trashed = true);
    world.notice();
    world.read_all();
    assert_eq!(departed(&world.data), [3]);
    assert!(!world.data.state.may_have_changed);
    world.finish();
    world.close();
}

#[test]
fn a_page_read_again_waits_for_the_others_to_explain_its_total() {
    let mut world = World::two_of_three(Data::new(Place::All, None));
    world.other(150, |row| row.trashed = true);
    world.named(3, OTHER);
    world.follow();
    world.notice();
    world.read_all();
    assert_eq!(departed(&world.data), [150]);
    assert!(!world.data.state.may_have_changed);
    world.finish();
    world.close();
}

#[test]
fn a_return_not_found_yet_does_not_hide_an_item_that_left() {
    let mut world = World::two_of_three(Data::new(Place::All, None));
    world.other(150, |row| row.trashed = true);
    world.notice();
    world.read_all();
    assert_eq!(departed(&world.data), [150]);
    // The total is the same after both.
    world.other(3, |row| row.trashed = true);
    world.other(150, |row| row.trashed = false);
    world.notice();
    world.notice();
    world.read_all();
    assert_eq!(departed(&world.data), [3]);
    assert!(!world.data.state.may_have_changed);
    world.finish();
    world.close();
}

#[test]
fn a_total_no_page_explains_may_have_changed_the_grid_and_every_page_is_read_twice_at_most() {
    let mut world = World::shown(Data::new(Place::All, None), 420);
    for position in [150, 250, 350] {
        world.look(position);
        world.read_all();
    }
    // One no page holds any more has left, unannounced.
    world.data.items.pages.remove(&4);
    world.data.viewing.clear();
    world.data.shown = Some((0, 20));
    world.other(410, |row| row.trashed = true);
    for n in [3, 150, 250, 350] {
        world.named(n, OTHER);
    }
    world.follow();
    let mut reads = 0;
    while !world.reads.is_empty() {
        world.compute(0);
        world.land(0);
        reads += 1;
    }
    assert!(world.data.state.may_have_changed);
    assert!(departed(&world.data).is_empty());
    assert!(reads <= 8, "{reads} reads");
}

#[test]
fn an_edit_after_a_commands_notice_is_not_taken_for_it() {
    // The tag is taken off by this device, of an item whose page is not read again yet
    // and which a command answered well named before.
    let mut world = World::two_of_three(tag());
    world.take(150, Change::MarkTriaged);
    world.apply(150);
    world.answer(150);
    world.notice();
    world.read_all();
    world.data.shown = Some((90, 20));
    assert!(world.data.reload().is_none());
    world.follow();
    world.compute(0);
    world.land(0);
    assert!(!world.data.items.fresh(1));
    world.edited(150, MINE, |row| row.tagged = false);
    world.notice();
    world.read_all();
    assert_eq!(departed(&world.data), [150]);
    assert!(!world.data.state.may_have_changed);
    world.finish();
    world.close();
}

#[test]
fn a_late_notice_is_taken_for_a_command_once() {
    // An item not loaded in this generation: the first notice is the command's, the next
    // an edit's.
    let mut world = World::two_of_three(tag());
    world.take(150, Change::MarkTriaged);
    world.apply(150);
    world.answer(150);
    world.data.items.pages.remove(&1);
    world.data.shown = None;
    world.notice();
    assert!(!world.data.state.may_have_changed);
    world.named(150, MINE);
    assert!(world.data.state.may_have_changed);
}

#[test]
fn a_page_that_failed_does_not_hold_back_those_put_off() {
    let mut world = World::two_of_three(Data::new(Place::All, None));
    // The second page fails, evicted and to be read again.
    world.named(150, OTHER);
    world.follow();
    world.named(150, OTHER);
    world.data.items.pages.remove(&1);
    let read = world.reads.remove(0);
    let failed = Err(crate::api::ClientError::Protocol { detail: "x".into() });
    let asked = (read.generation, read.departures);
    (world.data).answered(asked, ListKind::Items, read.page, failed);
    assert!(world.data.items.failed.contains_key(&1));
    world.other(3, |row| row.trashed = true);
    world.look(210);
    let third = world.reads.iter().position(|read| read.page == 2).unwrap();
    world.compute(third);
    world.notice();
    world.land(third);
    world.read_all();
    assert_eq!(departed(&world.data), [3]);
    assert_eq!(world.data.tile_at(210), tile(210));
}
