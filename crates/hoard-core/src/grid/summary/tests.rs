//! When the summary of a selection is read, and which answers show: the test says when a
//! read, a range and an edit are answered.

use std::collections::BTreeSet;

use hoard_api::{Choice, ChoiceId, FieldId, FieldType, FieldValue, ItemId, ItemTag, TagId, TagRef};

use super::*;
use crate::grid::selection::tests::{Random, Seed, World};
use crate::states::SelectionChanged;
use crate::viewer::{DetailsValue, FieldKind};

/// An answer whose count says which it is.
fn answer(count: u64) -> SummaryAnswer {
    SummaryAnswer {
        fields: Some(Arc::default()),
        summary: Ok(hoard_api::SelectionSummary {
            count,
            tags: Vec::new(),
            fields: Vec::new(),
        }),
    }
}

fn failed(failure: GridFailure) -> SummaryAnswer {
    SummaryAnswer {
        fields: Some(Arc::default()),
        summary: Err(failure),
    }
}

/// What the state shows: a summary by its count.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Shown {
    None,
    Reading,
    Ready(u64),
    Failed(bool),
}

fn shown(world: &World) -> Shown {
    let Some(selection) = &world.data.state.selection else {
        return Shown::None;
    };
    match &selection.summary {
        SelectionSummaryState::None => Shown::None,
        SelectionSummaryState::Reading => Shown::Reading,
        SelectionSummaryState::Ready { summary } => Shown::Ready(summary.count),
        SelectionSummaryState::Failed { can_retry } => Shown::Failed(*can_retry),
    }
}

impl World {
    /// Changes the data, as `Inner::mutate` does.
    fn after(&mut self, change: impl FnOnce(&mut Data)) {
        change(&mut self.data);
        self.follow();
    }

    /// The read that starts now.
    fn begins(&mut self) -> SummaryRead {
        let read = self.data.next_summary().expect("a read begins");
        assert!(self.data.next_summary().is_none(), "one at a time");
        read
    }

    fn summary_lands(&mut self, read: &SummaryRead, answer: SummaryAnswer) {
        self.after(|data| data.summary_answered(read.begun(), answer));
    }
}

/// A selection whose summary is kept and `Ready`, of the count 1.
fn summarised() -> World {
    let mut world = World::new(1000);
    world.select(0, 9, true);
    world.after(|data| data.summarise_selection(true));
    assert_eq!(shown(&world), Shown::Reading);
    let read = world.begins();
    world.summary_lands(&read, answer(1));
    assert_eq!(shown(&world), Shown::Ready(1));
    assert!(world.data.next_summary().is_none());
    world
}

#[test]
fn nobody_who_asks_or_nothing_selected_is_none_and_the_end_of_the_selection_ends_it() {
    let mut world = World::new(1000);
    // Of no selection there is nothing to keep.
    world.after(|data| data.summarise_selection(true));
    world.select(0, 9, true);
    assert_eq!(shown(&world), Shown::None);
    assert!(world.data.next_summary().is_none());

    let mut world = summarised();
    world.select(0, 9, false);
    assert_eq!(world.data.state.selection, None);
    world.after(Data::begin_selecting);
    world.after(|data| data.summarise_selection(true));
    assert_eq!(shown(&world), Shown::None);
    assert!(world.data.next_summary().is_none());
    world.select(3, 3, true);
    let read = world.begins();
    world.after(|data| data.summarise_selection(false));
    assert_eq!(shown(&world), Shown::None);
    // The one that was out is dropped, and counts as out until it answers.
    world.after(|data| data.summarise_selection(true));
    assert!(world.data.next_summary().is_none());
    world.summary_lands(&read, answer(2));
    assert_eq!(shown(&world), Shown::Reading);
    let read = world.begins();
    world.summary_lands(&read, answer(3));
    assert_eq!(shown(&world), Shown::Ready(3));

    world.after(Data::end_selecting);
    world.select(0, 9, true);
    assert_eq!(shown(&world), Shown::None);
    assert!(world.data.next_summary().is_none());
}

#[test]
fn more_than_a_request_can_name_has_no_summary() {
    let most = hoard_api::SELECTION_IDS as u64;
    let mut world = World::new(most as usize + 5);
    world.after(Data::begin_selecting);
    world.after(|data| data.summarise_selection(true));
    world.select(0, most, true);
    assert_eq!(shown(&world), Shown::None);
    assert!(world.answer(0).is_some());
    assert_eq!(shown(&world), Shown::None);
    assert!(world.data.next_summary().is_none());
    world.select(0, 0, false);
    assert_eq!(shown(&world), Shown::Reading);
    world.begins();
}

#[test]
fn what_is_shown_stays_until_a_read_for_another_reason_than_the_selection_answers() {
    let mut world = summarised();
    world.after(Data::summary_stale);
    let read = world.begins();
    assert_eq!(shown(&world), Shown::Ready(1));
    // However many reasons come while it is out, one read more follows.
    for _ in 0..3 {
        world.after(Data::summary_stale);
        assert!(world.data.next_summary().is_none());
    }
    world.summary_lands(&read, answer(2));
    assert_eq!(shown(&world), Shown::Ready(2));
    let read = world.begins();
    world.summary_lands(&read, answer(3));
    assert!(world.data.next_summary().is_none());

    world.select(20, 20, true);
    assert_eq!(shown(&world), Shown::Reading);
}

#[test]
fn an_answer_from_before_an_edits_or_the_selections_change_is_dropped() {
    let changed = SelectionChanged {
        collections: Vec::new(),
        count: 1,
        items: None,
    };
    let made = |data: &mut Data| data.selection_edited(Some(&changed));
    // One that failed may have been made.
    let lost = |data: &mut Data| data.selection_edited(None);
    for edited in [&made as &dyn Fn(&mut Data), &lost, &Data::summary_edited] {
        let mut world = summarised();
        world.after(Data::summary_stale);
        let read = world.begins();
        world.after(edited);
        world.summary_lands(&read, answer(2));
        assert_eq!(shown(&world), Shown::Ready(1), "the one from before stays");
        let read = world.begins();
        world.summary_lands(&read, answer(3));
        assert_eq!(shown(&world), Shown::Ready(3));
    }

    let mut world = summarised();
    world.after(Data::summary_stale);
    let read = world.begins();
    // To another selection and back: the read may be of either.
    world.select(20, 20, true);
    world.select(20, 20, false);
    world.summary_lands(&read, answer(2));
    assert_eq!(shown(&world), Shown::Reading);
}

#[test]
fn an_edit_reads_the_grid_again_in_place_and_takes_nothing_out_of_the_selection() {
    let of = |ids: Vec<ItemId>| SelectionChanged {
        collections: Vec::new(),
        count: ids.len() as u64,
        items: Some(ids.into_iter().collect()),
    };
    let first = ItemId::from_bytes(0u128.to_be_bytes());
    let far = ItemId::from_bytes(900u128.to_be_bytes());
    for (done, again) in [
        (Some(of(vec![first])), true),
        (Some(of(vec![])), false),
        // It is not loaded: the notice tells what became of it.
        (Some(of(vec![far])), false),
        (None, false),
    ] {
        let mut world = summarised();
        let (generation, before) = (world.data.generation, world.set());
        world.after(|data| data.selection_edited(done.as_ref()));
        assert_eq!(world.data.generation > generation, again, "{done:?}");
        assert_eq!(world.set(), before);

        // Under a viewer, once that is closed.
        let mut world = summarised();
        let generation = world.data.generation;
        world.data.viewers.insert(1);
        world.after(|data| data.selection_edited(done.as_ref()));
        assert_eq!(world.data.generation, generation);
        world.after(|data| data.close_viewer(1));
        let changed = done.is_some_and(|done| done.count > 0);
        assert_eq!(world.data.generation > generation, changed);
    }
}

#[test]
fn it_waits_for_the_ranges_and_reads_those_that_failed_again() {
    let mut world = summarised();
    world.select(300, 309, true);
    world.select(500, 509, true);
    assert_eq!(shown(&world), Shown::Reading);
    assert!(world.data.next_summary().is_none());
    world.fail(0);
    assert_eq!(shown(&world), Shown::Reading, "the other is still read");
    assert!(world.answer(0).is_some());
    assert_eq!(shown(&world), Shown::Failed(true));
    assert!(world.data.next_summary().is_none());

    // A range that fails again is held as asked still.
    for _ in 0..2 {
        world.after(Data::retry_summary);
        assert_eq!(shown(&world), Shown::Reading);
        assert_eq!(world.ranges.len(), 1);
        world.fail(0);
        assert_eq!(shown(&world), Shown::Failed(true));
        let state = world.data.state.selection.clone().unwrap();
        assert_eq!((state.count, state.range_lost), (30, false));
    }
    world.after(Data::retry_summary);
    assert!(world.answer(0).is_some());
    assert_eq!(shown(&world), Shown::Reading);
    let read = world.begins();
    assert_eq!(read.names.listed().len(), 30);
    world.summary_lands(&read, answer(30));
    assert_eq!(shown(&world), Shown::Ready(30));
    // Nothing failed.
    world.after(Data::retry_summary);
    assert_eq!(shown(&world), Shown::Ready(30));
    assert!(world.data.next_summary().is_none());
}

#[test]
fn a_summary_or_fields_that_could_not_be_read_are_failed_until_read_again() {
    let mut world = summarised();
    world.after(Data::summary_fields_stale);
    let read = world.begins();
    assert!(read.fields.is_none(), "they are read again");
    let no_fields = SummaryAnswer {
        fields: None,
        summary: Err(GridFailure::NoAnswer),
    };
    world.summary_lands(&read, no_fields);
    assert_eq!(shown(&world), Shown::Failed(true));
    assert!(world.data.next_summary().is_none());

    world.after(Data::retry_summary);
    assert_eq!(shown(&world), Shown::Reading);
    let read = world.begins();
    assert!(read.fields.is_none());
    world.summary_lands(&read, failed(GridFailure::Gone));
    assert_eq!(shown(&world), Shown::Failed(false));
    world.after(Data::summary_stale);
    let read = world.begins();
    assert!(read.fields.is_some(), "they were read all the same");
    // They change while it is out: they are read once more.
    world.after(Data::summary_fields_stale);
    world.summary_lands(&read, answer(2));
    assert_eq!(shown(&world), Shown::Ready(2));
    assert!(world.begins().fields.is_none());
}

#[test]
fn a_field_not_known_or_held_in_a_way_not_known_is_left_out() {
    let field = |key: &str, r#type, choices: &[&str]| Field {
        id: FieldId(1),
        key: key.into(),
        name: key.to_uppercase(),
        r#type,
        choices: (choices.iter())
            .map(|name| Choice {
                id: ChoiceId(1),
                name: (*name).into(),
            })
            .collect(),
    };
    let fields = [
        field("mood", FieldType::Choice, &["calm", "wild"]),
        field("shop", FieldType::Url, &[]),
        field("later", FieldType::Text, &[]),
        field("odd", FieldType::Unknown, &[]),
        field("size_cm", FieldType::Number, &[]),
        field("retyped", FieldType::Number, &[]),
    ];
    use hoard_api::Held as Api;
    let text = |text: &str| Some(FieldValue::Text(text.into()));
    let answered = [
        ("rating", Api::Same, Some(FieldValue::Integer(4))),
        ("artist", Api::None, None),
        ("album", Api::Unknown, None),
        ("source", Api::Same, text("example.org/a")),
        ("date", Api::Mixed, None),
        ("mood", Api::Same, text("calm")),
        ("newer", Api::None, None),
        ("odd", Api::None, None),
        ("retyped", Api::Same, text("x")),
        ("shop", Api::Same, text("https://shop.example")),
        ("size_cm", Api::Mixed, None),
    ];
    let root = TagRef {
        id: TagId(1),
        name: "art".into(),
    };
    let summary = joined(
        hoard_api::SelectionSummary {
            count: 2,
            tags: vec![ItemTag {
                id: TagId(2),
                name: "ink".into(),
                path: vec![root],
            }],
            fields: (answered.into_iter())
                .map(|(key, held, value)| hoard_api::SummaryField {
                    key: key.into(),
                    held,
                    value,
                })
                .collect(),
        },
        &fields,
    );
    let (tag, step) = (&summary.tags[0], &summary.tags[0].path[0]);
    assert_eq!((tag.id, &*tag.name), (2, "ink"));
    assert_eq!((step.id, &*step.name), (1, "art"));
    let row = |key: &str, kind, held| SummaryField {
        key: key.into(),
        name: None,
        link: None,
        kind,
        choices: Vec::new(),
        held,
    };
    let custom = |key: &str, kind, held| SummaryField {
        name: Some(key.to_uppercase()),
        ..row(key, kind, held)
    };
    let same = |value| Held::Same { value };
    let source = same(DetailsValue::Text {
        value: "example.org/a".into(),
    });
    let shop = same(DetailsValue::Url {
        value: "https://shop.example".into(),
    });
    let calm = same(DetailsValue::Choice {
        name: "calm".into(),
    });
    let four = same(DetailsValue::Rating { value: 4 });
    let expected = [
        row("rating", FieldKind::Rating, four),
        row("artist", FieldKind::Text, Held::None),
        SummaryField {
            link: Some("https://example.org/a".into()),
            ..row("source", FieldKind::Text, source)
        },
        row("date", FieldKind::Date, Held::Mixed),
        SummaryField {
            choices: vec!["calm".into(), "wild".into()],
            ..custom("mood", FieldKind::Choice, calm)
        },
        SummaryField {
            link: Some("https://shop.example".into()),
            ..custom("shop", FieldKind::Url, shop)
        },
        custom("size_cm", FieldKind::Number, Held::Mixed),
    ];
    assert_eq!(summary.fields, expected);
}

/// What happened that a read may be begun for.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Reason {
    /// What is selected, or that somebody asks.
    Selection,
    EditAnswered,
    /// Anything else.
    Other,
}

/// What is selected: everything or not, the items named, and how many ranges are not known.
type Picked = (bool, BTreeSet<usize>, usize);

struct Out {
    read: SummaryRead,
    /// How long the log was when it began.
    begun: usize,
    of: (bool, BTreeSet<ItemId>),
    /// The library's revision that it read, once it has.
    served: Option<u64>,
}

/// The grid with the plain model of its summary: everything that happened, in order.
struct Both {
    world: World,
    log: Vec<Reason>,
    asked: bool,
    picked: Option<Picked>,
    /// How long the log was when the last read began.
    last_begun: usize,
    out: Option<Out>,
    /// The answer that stands: which it is, or whether it can be tried again.
    shown: Option<Result<u64, bool>>,
    /// Of the answers, by which they are: what they were of, and what was read.
    answers: Vec<((bool, BTreeSet<ItemId>), u64)>,
    /// How often the library changed, and how often it had when the last edit answered was
    /// made.
    revision: u64,
    edited: u64,
    /// The edits made and not answered, and the notices on their way.
    edits: Vec<u64>,
    notices: usize,
    /// The library's fields are known, and how long the log was once they last changed.
    fields: bool,
    fields_changed: usize,
    /// How many answers were dropped, and how many shown.
    told: (usize, usize),
}

impl Both {
    fn picked(&self) -> Option<Picked> {
        let everything = self.world.data.state.selection.as_ref()?.everything;
        Some((everything, self.world.set(), self.world.unread()))
    }

    /// Follows what was done, which is `reason` where it is one by itself.
    fn follow(&mut self, reason: Option<Reason>) {
        self.world.follow();
        let picked = self.picked();
        self.asked &= picked.is_some();
        if picked != self.picked {
            self.picked = picked;
            self.log.push(Reason::Selection);
            self.shown = None;
        }
        self.log.extend(reason);
        let ready = self.asked
            && self.world.unread() == 0
            && self.world.data.state.selection.as_ref().unwrap().count > 0;
        let due = ready && self.out.is_none() && self.log.len() > self.last_begun;
        let read = self.world.data.next_summary();
        assert_eq!(
            read.is_some(),
            due,
            "a read is begun when one is due, alone"
        );
        if let Some(read) = read {
            assert_eq!(read.fields.is_some(), self.fields);
            self.last_begun = self.log.len();
            let named = read.names.listed().into_iter().collect();
            let of = (read.names.everything.is_some(), named);
            self.out = Some(Out {
                read,
                begun: self.last_begun,
                of,
                served: None,
            });
        }
    }

    fn done(&mut self, reason: Option<Reason>, change: impl FnOnce(&mut Data)) {
        change(&mut self.world.data);
        self.follow(reason);
    }

    /// The library answers the read that is out, unless it `fails`.
    fn land(&mut self, fails: bool) {
        let Some(out) = self.out.take() else {
            return;
        };
        let which = self.answers.len() as u64;
        self.answers
            .push((out.of, out.served.unwrap_or(self.revision)));
        let answer = match fails {
            true => failed(GridFailure::NoAnswer),
            false => answer(which),
        };
        self.fields |= self.fields_changed <= out.begun;
        let since = &self.log[out.begun..];
        if since.iter().all(|reason| *reason == Reason::Other) {
            self.shown = Some(if fails { Err(true) } else { Ok(which) });
            self.told.1 += 1;
        } else {
            self.told.0 += 1;
        }
        self.done(None, |data| data.summary_answered(out.read.begun(), answer));
        if shown(&self.world) == Shown::Ready(which) {
            let read = self.answers[which as usize].1;
            assert!(read >= self.edited, "from before an edit's answer");
        }
    }

    fn land_page(&mut self, read: usize) {
        let data = &self.world.data;
        let first = !data.items.learned && self.world.reads[read].0 == data.generation;
        self.world.land(read);
        let everything = self.picked.as_ref().is_some_and(|picked| picked.0);
        self.follow((first && everything).then_some(Reason::Other));
    }

    fn check(&mut self) {
        let state = shown(&self.world);
        let count = (self.world.data.state.selection.as_ref()).map_or(0, |state| state.count);
        let expected = if !self.asked || count == 0 {
            Shown::None
        } else if self.world.data.is_reading_ranges() {
            Shown::Reading
        } else if self.world.unread() > 0 {
            Shown::Failed(true)
        } else {
            match self.shown {
                None => Shown::Reading,
                Some(Ok(which)) => Shown::Ready(which),
                Some(Err(can_retry)) => Shown::Failed(can_retry),
            }
        };
        assert_eq!(state, expected);
        if let Shown::Ready(which) = state {
            let (everything, named) = &self.answers[which as usize].0;
            let now = self.picked.as_ref().unwrap();
            let named: BTreeSet<usize> = (named.iter())
                .map(|id| u128::from_be_bytes(*id.as_bytes()) as usize)
                .collect();
            assert_eq!(
                (*everything, &named),
                (now.0, &now.1),
                "of another selection"
            );
        }
    }
}

const COUNT: usize = 600;

fn whatever_is_done(seed: u64) -> (usize, usize) {
    let _seed = Seed(seed);
    let mut random = Random(seed);
    let mut both = Both {
        world: World::new(COUNT),
        log: Vec::new(),
        asked: false,
        picked: None,
        last_begun: 0,
        out: None,
        shown: None,
        answers: Vec::new(),
        revision: 0,
        edited: 0,
        edits: Vec::new(),
        notices: 0,
        fields: false,
        fields_changed: 0,
        told: (0, 0),
    };
    for _ in 0..300 {
        match random.below(24) {
            0..=2 => {
                let first = random.below(COUNT) as u64;
                let most = [1, 30][random.below(2)];
                let last = first + random.below(most) as u64;
                let selected = random.below(4) > 0;
                both.done(None, |data| data.select(first, last, selected));
            }
            3 if random.below(4) == 0 => both.done(None, Data::select_all),
            4 if random.below(6) == 0 => both.done(None, Data::end_selecting),
            5 | 6 => {
                let keep = random.below(5) > 0;
                let turned = keep != both.asked && both.picked.is_some();
                if turned {
                    both.asked = keep;
                    both.shown = None;
                }
                let reason = turned.then_some(Reason::Selection);
                both.done(reason, |data| data.summarise_selection(keep));
            }
            7 => {
                let first = random.below(COUNT) as u64;
                both.done(None, |data| data.shown = Some((first, 20)));
            }
            8 => both.done(None, |data| assert!(data.reload().is_none())),
            9 | 10 if !both.world.reads.is_empty() => {
                let read = random.below(both.world.reads.len());
                both.land_page(read);
            }
            11 | 12 if !both.world.ranges.is_empty() => {
                let range = random.below(both.world.ranges.len());
                if random.below(3) == 0 {
                    both.world.fail(range);
                } else {
                    both.world.answer(range);
                }
                both.follow(None);
            }
            13 => {
                let again = matches!(shown(&both.world), Shown::Failed(_));
                if again {
                    both.shown = None;
                }
                both.done(again.then_some(Reason::Other), Data::retry_summary);
            }
            // Another device changes an item, and the notice comes later.
            14 => {
                both.revision += 1;
                both.notices += 1;
            }
            15 | 16 if both.notices > 0 => {
                both.notices -= 1;
                both.done(Some(Reason::Other), Data::summary_stale);
            }
            17 => {
                both.revision += 1;
                both.edits.push(both.revision);
                both.notices += 1;
            }
            18 if !both.edits.is_empty() => {
                both.edited = both.edits.remove(0);
                let done = SelectionChanged {
                    collections: Vec::new(),
                    count: 1,
                    items: Some([ItemId::from_bytes([255; 16])].into()),
                };
                // It may have been made, and its answer lost.
                let done = (random.below(4) > 0).then_some(done);
                let reason = Some(Reason::EditAnswered);
                both.done(reason, |data| data.selection_edited(done.as_ref()));
            }
            19 if random.below(3) == 0 => {
                both.fields = false;
                both.fields_changed = both.log.len() + 1;
                both.done(Some(Reason::Other), Data::summary_fields_stale);
            }
            20 => {
                if let Some(out) = &mut both.out {
                    out.served.get_or_insert(both.revision);
                }
            }
            21..=23 => both.land(random.below(6) == 0),
            _ => {}
        }
        both.check();
    }
    // Everything answers, and what is shown is of the library as it is.
    while !both.edits.is_empty() || both.notices > 0 {
        if both.edits.pop().is_some() {
            both.edited = both.revision;
            let reason = Some(Reason::EditAnswered);
            both.done(reason, |data| data.selection_edited(None));
        } else {
            both.notices -= 1;
            both.done(Some(Reason::Other), Data::summary_stale);
        }
        both.check();
    }
    loop {
        if !both.world.reads.is_empty() {
            both.land_page(0);
        } else if !both.world.ranges.is_empty() {
            both.world.answer(0);
            both.follow(None);
        } else if both.out.is_some() {
            both.land(false);
        } else if matches!(shown(&both.world), Shown::Failed(_)) {
            both.shown = None;
            both.done(Some(Reason::Other), Data::retry_summary);
        } else {
            break;
        }
        both.check();
    }
    match shown(&both.world) {
        Shown::None => {}
        Shown::Ready(which) => assert_eq!(both.answers[which as usize].1, both.revision),
        other => panic!("it ends {other:?}"),
    }
    both.told
}

#[test]
fn whatever_happens_what_is_shown_is_of_the_selection_and_from_after_every_edit() {
    let mut told = (0, 0);
    for seed in 0..200 {
        let (dropped, taken) = whatever_is_done(seed);
        told = (told.0 + dropped, told.1 + taken);
    }
    assert!(told.0 > 200 && told.1 > 200, "too seldom: {told:?}");
}
