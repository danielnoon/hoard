//! The state of the editing form's rows that are typed in (Title, Description, and the
//! fields of type text, source, web address and number), with no widgets
//! (docs/design/gnome-screens.md, A row for each type of field, Saving, An edit that is
//! not saved, A change from another device).
//!
//! A [`Row`] knows the item it began on, the value the library held when it began, the
//! value it holds now, the mark its text carries and how many saves are on their way. The
//! widget gives it the text as typed and does what it answers.

use std::cell::Cell;

use hoard_core::viewer::{DetailsValue, EditError, ValueProblem};

use crate::strings;

use super::details::number_text;

/// How a row's text is read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RowKind {
    /// Text of any kind: the title, the description, an artist, a source, a custom text.
    Text,
    /// A web address; the core accepts one whose scheme is left off.
    Url,
    Number,
}

/// What a row's text is not.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Problem {
    NotAWebAddress,
    NotANumber,
}

/// Why a row's text is not saved.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// Found before anything was sent.
    NotValid(Problem),
    /// The library did not answer, or failed: may be tried again.
    NotSaved,
    /// The library did not accept it: the field or the item is no more.
    Refused,
    /// The role may no longer edit.
    NotAllowed,
}

/// The outcome of the answer `error` to an edit of a row of `kind`.
pub fn outcome_of(error: &EditError, kind: RowKind) -> Outcome {
    match error {
        EditError::NotValid { problem } => match (problem, kind) {
            (ValueProblem::NotAWebAddress, _) | (ValueProblem::TooLong, RowKind::Url) => {
                Outcome::NotValid(Problem::NotAWebAddress)
            }
            (ValueProblem::NotANumber, _) => Outcome::NotValid(Problem::NotANumber),
            _ => Outcome::Refused,
        },
        EditError::NotAllowed => Outcome::NotAllowed,
        EditError::NoAnswer { .. } | EditError::Failed { .. } => Outcome::NotSaved,
        EditError::NoLibrary | EditError::Gone | EditError::Refused { .. } => Outcome::Refused,
        // Of a selection alone, which no row edits.
        EditError::TooMany | EditError::ResultChanged => Outcome::Refused,
    }
}

/// What a note under a row says and whether it has Try Again.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Note {
    /// The sentences, one after the other.
    pub sentences: Vec<&'static str>,
    pub try_again: bool,
}

/// The note for one outcome.
pub fn outcome_note(outcome: Outcome) -> Note {
    let (sentence, try_again) = match outcome {
        Outcome::NotValid(Problem::NotAWebAddress) => (strings::note_not_a_web_address(), false),
        Outcome::NotValid(Problem::NotANumber) => (strings::note_not_a_number(), false),
        Outcome::NotSaved => (strings::note_not_saved(), true),
        Outcome::Refused => (strings::note_refused(), false),
        Outcome::NotAllowed => (strings::can_no_longer_edit(), false),
    };
    Note {
        sentences: vec![sentence],
        try_again,
    }
}

/// What a row's text carries.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Mark {
    pub failure: Option<Outcome>,
    /// The library's value changed on another device while the text was being typed.
    pub changed: bool,
}

impl Mark {
    /// The note under the row: none when it carries nothing. With a failure and a change
    /// both sentences show, the failure's first.
    pub fn note(&self) -> Option<Note> {
        let mut note = self.failure.map(outcome_note);
        if self.changed {
            let sentence = strings::note_changed_elsewhere();
            match &mut note {
                Some(note) => note.sentences.push(sentence),
                None => {
                    note = Some(Note {
                        sentences: vec![sentence],
                        try_again: false,
                    });
                }
            }
        }
        note
    }
}

/// What saving a row's text does.
#[derive(Clone, Debug, PartialEq)]
pub enum Decision {
    /// The text is what the library holds.
    Nothing,
    Clear,
    Set(DetailsValue),
    NotValid(Problem),
}

/// A number as the row writes it, and as the core's `Number` holds it.
pub fn parse_number(text: &str) -> Option<f64> {
    let text = text.trim();
    // A comma is the decimal mark, when no point is.
    let text = if text.matches(',').count() == 1 && !text.contains('.') {
        text.replace(',', ".")
    } else {
        text.to_owned()
    };
    text.parse::<f64>().ok().filter(|number| number.is_finite())
}

/// What saving `text` of a row of `kind` does, `began` being the value the library holds
/// (or is to hold), written as the row writes it.
pub fn decide(kind: RowKind, text: &str, began: &str) -> Decision {
    let text = text.trim();
    match kind {
        RowKind::Text | RowKind::Url => {
            if text == began {
                Decision::Nothing
            } else if text.is_empty() {
                Decision::Clear
            } else if kind == RowKind::Url {
                Decision::Set(DetailsValue::Url {
                    value: text.to_owned(),
                })
            } else {
                Decision::Set(DetailsValue::Text {
                    value: text.to_owned(),
                })
            }
        }
        RowKind::Number => {
            if text.is_empty() {
                return if began.is_empty() {
                    Decision::Nothing
                } else {
                    Decision::Clear
                };
            }
            match parse_number(text) {
                None => Decision::NotValid(Problem::NotANumber),
                Some(number) if number_text(number) == began => Decision::Nothing,
                Some(number) => Decision::Set(DetailsValue::Number { value: number }),
            }
        }
    }
}

/// The text of a field's value as its row writes it; empty for none.
pub fn value_text(value: Option<&DetailsValue>) -> String {
    match value {
        Some(DetailsValue::Text { value } | DetailsValue::Url { value }) => value.clone(),
        Some(DetailsValue::Number { value }) => number_text(*value),
        _ => String::new(),
    }
}

/// One change of one field, to send.
#[derive(Clone, Debug, PartialEq)]
pub enum Change {
    Set(DetailsValue),
    Clear,
}

/// What saving a row does.
#[derive(Clone, Debug, PartialEq)]
pub enum Save {
    /// Nothing to send, and nothing wrong.
    Nothing,
    /// The text is not valid: it stays, marked.
    NotValid,
    /// Send `change` to `item`, the item the row began on. Its answer is given back
    /// with `token`.
    Send {
        item: String,
        change: Change,
        token: u64,
    },
}

thread_local! {
    static TOKENS: Cell<u64> = const { Cell::new(0) };
}

/// A token no other save has had, in this run: an answer that comes after the row went
/// to another item and back is told from the answers of the new saves by it.
fn next_token() -> u64 {
    TOKENS.with(|tokens| {
        tokens.set(tokens.get() + 1);
        tokens.get()
    })
}

/// What a row does with an answer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Answered {
    pub fill: Fill,
    /// Whether the row took the answer: a failure the row is no longer on the item of
    /// is not, and the toast says it.
    pub handled: bool,
}

/// A save on its way.
#[derive(Clone, Debug)]
struct Flight {
    token: u64,
    /// The value the library is to hold, written as the row writes it.
    sent: String,
}

/// What a row gives the widget to put in its text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Fill {
    Keep,
    Set(String),
}

/// What leaving the item does to a row.
#[derive(Clone, Debug, PartialEq)]
pub enum Left {
    /// Nothing was typed.
    Nothing,
    /// The text goes to the item it was typed on.
    Sent { item: String, change: Change },
    /// The text is dropped, unsaved.
    Dropped,
}

/// One row typed in.
#[derive(Clone, Debug)]
pub struct Row {
    kind: RowKind,
    /// The id of the item the row began on; none while the row has none.
    item: Option<String>,
    /// The value the library held when the text began, or is to hold once what was sent
    /// is saved.
    began: String,
    /// The value the library holds now.
    held: String,
    /// Saves on their way, in the order they were sent.
    in_flight: Vec<Flight>,
    /// The value the library holds once the saves answered are done: `began` before the
    /// first of those on their way.
    confirmed: String,
    /// The text of the save that last failed, which the library may show for a moment.
    failed_sent: Option<String>,
    mark: Mark,
}

impl Row {
    pub fn new(kind: RowKind) -> Row {
        Row {
            kind,
            item: None,
            began: String::new(),
            held: String::new(),
            in_flight: Vec::new(),
            confirmed: String::new(),
            failed_sent: None,
            mark: Mark::default(),
        }
    }

    pub fn kind(&self) -> RowKind {
        self.kind
    }

    /// The id of the item the row began on.
    #[cfg(test)]
    pub fn item(&self) -> Option<&str> {
        self.item.as_deref()
    }

    pub fn mark(&self) -> Mark {
        self.mark
    }

    /// Whether `text` is not what the library holds.
    pub fn typed_in(&self, text: &str) -> bool {
        decide(self.kind, text, &self.began) != Decision::Nothing
    }

    /// Whether `text` would be lost if the row went back: typed and not saved, or marked.
    pub fn unsaved(&self, text: &str) -> bool {
        self.typed_in(text) || self.mark.failure.is_some()
    }

    /// The row shows `held`, what the library holds of `item`; `text` is what the widget
    /// has.
    pub fn show(&mut self, item: &str, held: &str, text: &str) -> Fill {
        if self.item.as_deref() != Some(item) {
            *self = Row {
                item: Some(item.to_owned()),
                began: held.to_owned(),
                held: held.to_owned(),
                ..Row::new(self.kind)
            };
            return fill(text, held);
        }
        if self.held == held {
            return Fill::Keep;
        }
        self.held = held.to_owned();
        // What is sent is not what is held yet: the answer settles it.
        if !self.in_flight.is_empty() {
            return Fill::Keep;
        }
        if self.typed_in(text) {
            self.mark.changed = self.changed_elsewhere();
            return Fill::Keep;
        }
        self.began = self.held.clone();
        self.mark = Mark::default();
        fill(text, held)
    }

    /// Whether the library holds a value the row did not begin from, and did not send.
    fn changed_elsewhere(&self) -> bool {
        self.held != self.began && self.failed_sent.as_deref() != Some(self.held.as_str())
    }

    /// The text was changed by the person. Typed back to the value the row began from
    /// while the library holds another, it shows what the library holds.
    pub fn text_changed(&mut self, text: &str) -> Fill {
        if !self.typed_in(text) {
            self.mark = Mark::default();
            if self.in_flight.is_empty() && self.held != self.began {
                self.began = self.held.clone();
                return fill(text, &self.held);
            }
        } else if matches!(self.mark.failure, Some(Outcome::NotValid(_))) {
            // What was wrong is not known to be, until it is saved again.
            self.mark.failure = None;
        }
        Fill::Keep
    }

    /// Saves `text`: what to send, if anything.
    pub fn save(&mut self, text: &str) -> Save {
        let Some(item) = self.item.clone() else {
            return Save::Nothing;
        };
        let change = match decide(self.kind, text, &self.began) {
            Decision::Nothing => {
                // The same as the library's: the same as put back.
                self.mark = Mark::default();
                self.failed_sent = None;
                return Save::Nothing;
            }
            Decision::NotValid(problem) => {
                self.mark.failure = Some(Outcome::NotValid(problem));
                return Save::NotValid;
            }
            Decision::Clear => Change::Clear,
            Decision::Set(value) => Change::Set(value),
        };
        if self.in_flight.is_empty() {
            self.confirmed = self.began.clone();
        }
        let sent = match &change {
            Change::Clear => String::new(),
            Change::Set(value) => value_text(Some(value)),
        };
        let token = next_token();
        self.in_flight.push(Flight {
            token,
            sent: sent.clone(),
        });
        self.began = sent;
        self.mark = Mark::default();
        self.failed_sent = None;
        Save::Send {
            item,
            change,
            token,
        }
    }

    /// The save with `token`, of `item`, answered, `error` being what went wrong; `text`
    /// is what the widget has.
    pub fn answered(
        &mut self,
        item: &str,
        token: u64,
        text: &str,
        error: Option<Outcome>,
    ) -> Answered {
        let kept = |handled| Answered {
            fill: Fill::Keep,
            handled,
        };
        if self.item.as_deref() != Some(item) {
            return kept(error.is_none());
        }
        let Some(at) = self
            .in_flight
            .iter()
            .position(|flight| flight.token == token)
        else {
            // The row went to another item and back: what failed is still a failure
            // of the text this row shows.
            if let Some(outcome) = error {
                self.mark.failure = Some(outcome);
            }
            return kept(true);
        };
        let flight = self.in_flight.remove(at);
        match error {
            Some(outcome) => {
                if self.in_flight.is_empty() {
                    self.began = self.confirmed.clone();
                }
                self.failed_sent = Some(flight.sent);
                self.mark.failure = Some(outcome);
                self.mark.changed = self.changed_elsewhere();
                kept(true)
            }
            None => {
                let before = std::mem::replace(&mut self.confirmed, flight.sent.clone());
                // A later save that was saved makes what failed before it no matter.
                self.mark.failure = None;
                self.failed_sent = None;
                // The library's value is not always the text sent: an address gets its
                // scheme.
                if self.in_flight.is_empty()
                    && self.held != before
                    && self.held != flight.sent
                    && !self.typed_in(text)
                {
                    self.began = self.held.clone();
                    self.confirmed = self.held.clone();
                    return Answered {
                        fill: fill(text, &self.held),
                        handled: true,
                    };
                }
                kept(true)
            }
        }
    }

    /// Escape: puts back what the library holds. `None` when there is nothing to put
    /// back.
    pub fn put_back(&mut self, text: &str) -> Option<String> {
        if !self.unsaved(text) && !self.mark.changed {
            return None;
        }
        self.began = self.held.clone();
        self.mark = Mark::default();
        self.failed_sent = None;
        Some(self.held.clone())
    }

    /// The item is left, `text` being what the widget has. The row has no item after.
    pub fn leave(&mut self, text: &str) -> Left {
        let left = if self.item.is_none() {
            Left::Nothing
        } else if self.mark.failure.is_some() {
            Left::Dropped
        } else {
            match self.save(text) {
                Save::Nothing => Left::Nothing,
                Save::NotValid => Left::Dropped,
                Save::Send { item, change, .. } => Left::Sent { item, change },
            }
        };
        // Answers to saves on their way find no item, or none on their way, and are
        // dropped.
        *self = Row::new(self.kind);
        left
    }

    /// The row goes, its field deleted or of another type: whether text is lost with it.
    pub fn dropped(&self, text: &str) -> bool {
        self.item.is_some() && self.unsaved(text)
    }
}

fn fill(text: &str, held: &str) -> Fill {
    if text == held {
        Fill::Keep
    } else {
        Fill::Set(held.to_owned())
    }
}

/// The toast for text dropped from the rows named `fields` of an item, which is named
/// `item` (its title, else its file name; blank when it has neither). `None` when nothing
/// was dropped.
pub fn dropped_toast(fields: &[String], item: &str) -> Option<String> {
    let item = item.trim();
    match (fields, item.is_empty()) {
        ([], _) => None,
        ([field], true) => Some(strings::field_not_saved_unnamed(field)),
        ([field], false) => Some(strings::field_not_saved(field, item)),
        (fields, true) => Some(strings::changes_not_saved_unnamed(fields.len() as u64)),
        (fields, false) => Some(strings::changes_not_saved(fields.len() as u64, item)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(value: &str) -> DetailsValue {
        DetailsValue::Text {
            value: value.to_owned(),
        }
    }

    /// The save as it is without its token.
    fn unsent(save: Save) -> Save {
        match save {
            Save::Send { item, change, .. } => Save::Send {
                item,
                change,
                token: 0,
            },
            other => other,
        }
    }

    /// Answers the oldest save on its way.
    fn ans(row: &mut Row, text: &str, error: Option<Outcome>) -> Fill {
        let token = row.in_flight.first().expect("a save on its way").token;
        let item = row.item().expect("an item").to_owned();
        row.answered(&item, token, text, error).fill
    }

    fn row(kind: RowKind, item: &str, held: &str) -> Row {
        let mut row = Row::new(kind);
        row.show(item, held, "");
        row
    }

    #[test]
    fn a_text_is_saved_trimmed_and_equal_text_saves_nothing() {
        assert_eq!(
            decide(RowKind::Text, "  Red panda ", "Fox"),
            Decision::Set(text("Red panda"))
        );
        assert_eq!(decide(RowKind::Text, " Fox ", "Fox"), Decision::Nothing);
        assert_eq!(decide(RowKind::Text, "", ""), Decision::Nothing);
        assert_eq!(decide(RowKind::Text, "   ", ""), Decision::Nothing);
        assert_eq!(decide(RowKind::Text, "  ", "Fox"), Decision::Clear);
    }

    #[test]
    fn a_web_address_is_sent_as_typed_and_the_core_checks_it() {
        assert_eq!(
            decide(RowKind::Url, "example.org/a ", ""),
            Decision::Set(DetailsValue::Url {
                value: "example.org/a".to_owned()
            })
        );
        assert_eq!(decide(RowKind::Url, "", "https://a.org"), Decision::Clear);
    }

    #[test]
    fn a_number_reads_back_as_it_is_written_and_takes_a_comma() {
        assert_eq!(parse_number("3.5"), Some(3.5));
        assert_eq!(parse_number(" 3,5 "), Some(3.5));
        assert_eq!(parse_number("-12"), Some(-12.0));
        assert_eq!(parse_number("1e-7"), Some(1e-7));
        assert_eq!(parse_number("1,2,3"), None);
        assert_eq!(parse_number("1,5.5"), None);
        assert_eq!(parse_number("abc"), None);
        assert_eq!(parse_number("inf"), None);
        assert_eq!(parse_number("NaN"), None);
        // What the other form writes is read back.
        for number in [0.0, 3.5, -2.0, 1e20, 1e-9, 123456.789] {
            assert_eq!(parse_number(&number_text(number)), Some(number));
        }
    }

    #[test]
    fn a_number_is_set_cleared_or_not_valid_and_equal_text_saves_nothing() {
        assert_eq!(
            decide(RowKind::Number, "3,5", "2"),
            Decision::Set(DetailsValue::Number { value: 3.5 })
        );
        assert_eq!(decide(RowKind::Number, "3,5", "3.5"), Decision::Nothing);
        assert_eq!(decide(RowKind::Number, "3.50", "3.5"), Decision::Nothing);
        assert_eq!(decide(RowKind::Number, "", "3.5"), Decision::Clear);
        assert_eq!(decide(RowKind::Number, " ", ""), Decision::Nothing);
        assert_eq!(
            decide(RowKind::Number, "three", "2"),
            Decision::NotValid(Problem::NotANumber)
        );
    }

    #[test]
    fn saving_sends_to_the_item_the_row_began_on() {
        let mut row = row(RowKind::Text, "item-a", "Fox");
        // The page has stepped on: the id is the row's, not the page's.
        assert_eq!(
            unsent(row.save("Wolf")),
            Save::Send {
                item: "item-a".to_owned(),
                change: Change::Set(text("Wolf")),
                token: 0,
            }
        );
        // Saved again at once, it is not sent twice.
        assert_eq!(row.save("Wolf"), Save::Nothing);
    }

    #[test]
    fn a_step_saves_to_the_earlier_item_and_the_row_begins_again() {
        let mut row = row(RowKind::Text, "item-a", "Fox");
        assert_eq!(
            row.leave("Wolf"),
            Left::Sent {
                item: "item-a".to_owned(),
                change: Change::Set(text("Wolf"))
            }
        );
        assert_eq!(row.item(), None);
        // The next item shows its own value, whatever was typed.
        assert_eq!(row.show("item-b", "Bear", "Wolf"), Fill::Set("Bear".into()));
        assert_eq!(row.leave("Bear"), Left::Nothing);
    }

    #[test]
    fn a_step_drops_text_that_is_not_valid_or_not_saved() {
        let mut number = row(RowKind::Number, "a", "2");
        assert_eq!(number.leave("abc"), Left::Dropped);
        let mut source = row(RowKind::Text, "a", "Fox");
        source.save("Wolf");
        ans(&mut source, "Wolf", Some(Outcome::NotSaved));
        assert_eq!(source.leave("Wolf"), Left::Dropped);
    }

    #[test]
    fn text_that_is_not_valid_stays_marked_and_is_not_sent() {
        let mut row = row(RowKind::Number, "a", "2");
        assert_eq!(row.save("abc"), Save::NotValid);
        assert_eq!(
            row.mark().failure,
            Some(Outcome::NotValid(Problem::NotANumber))
        );
        assert!(row.unsaved("abc"));
        // Changing the text takes the note off, until it is saved again.
        row.text_changed("abcd");
        assert_eq!(row.mark().failure, None);
        // Back to what the library holds, nothing is marked.
        assert_eq!(row.save("abc"), Save::NotValid);
        row.text_changed("2");
        assert_eq!(row.mark(), Mark::default());
    }

    #[test]
    fn a_failed_save_stays_marked_until_saved_or_put_back() {
        let mut row = row(RowKind::Text, "a", "Fox");
        row.save("Wolf");
        assert_eq!(ans(&mut row, "Wolf", Some(Outcome::NotSaved)), Fill::Keep);
        assert_eq!(row.mark().failure, Some(Outcome::NotSaved));
        assert!(row.unsaved("Wolf"));
        // Try Again sends the text as it now is.
        assert_eq!(
            unsent(row.save("Wolf!")),
            Save::Send {
                item: "a".to_owned(),
                change: Change::Set(text("Wolf!")),
                token: 0,
            }
        );
        assert_eq!(row.mark(), Mark::default());
        ans(&mut row, "Wolf!", Some(Outcome::NotSaved));
        assert_eq!(row.put_back("Wolf!"), Some("Fox".to_owned()));
        assert_eq!(row.mark(), Mark::default());
    }

    #[test]
    fn a_failure_followed_by_the_state_going_back_is_not_a_change_elsewhere() {
        let mut row = row(RowKind::Text, "a", "Fox");
        row.save("Wolf");
        // The state shows the edit at once, and puts it back when it failed, in either
        // order with the answer.
        assert_eq!(row.show("a", "Wolf", "Wolf"), Fill::Keep);
        ans(&mut row, "Wolf", Some(Outcome::NotSaved));
        assert!(!row.mark().changed);
        assert_eq!(row.show("a", "Fox", "Wolf"), Fill::Keep);
        assert_eq!(row.mark().failure, Some(Outcome::NotSaved));
        assert!(!row.mark().changed);
        let mut row = self::row(RowKind::Text, "a", "Fox");
        row.save("Wolf");
        assert_eq!(row.show("a", "Fox", "Wolf"), Fill::Keep);
        ans(&mut row, "Wolf", Some(Outcome::NotSaved));
        assert!(!row.mark().changed);
        assert_eq!(row.began, "Fox");
    }

    #[test]
    fn of_two_saves_the_first_failing_and_the_second_saved_nothing_is_marked() {
        let mut row = row(RowKind::Text, "a", "Fox");
        row.save("Wolf");
        row.save("Wolf pup");
        row.show("a", "Wolf pup", "Wolf pup");
        ans(&mut row, "Wolf pup", Some(Outcome::NotSaved));
        ans(&mut row, "Wolf pup", None);
        assert_eq!(row.mark(), Mark::default());
        assert_eq!(row.leave("Wolf pup"), Left::Nothing);
    }

    #[test]
    fn of_two_saves_the_second_failing_the_row_goes_back_to_the_first() {
        let mut row = row(RowKind::Text, "a", "Fox");
        row.save("Wolf");
        row.save("Wolf pup");
        ans(&mut row, "Wolf pup", None);
        row.show("a", "Wolf", "Wolf pup");
        ans(&mut row, "Wolf pup", Some(Outcome::NotSaved));
        assert_eq!(row.began, "Wolf");
        assert!(!row.mark().changed);
        assert_eq!(row.mark().failure, Some(Outcome::NotSaved));
    }

    #[test]
    fn typing_back_to_the_value_began_from_shows_what_another_device_set() {
        let mut row = row(RowKind::Text, "a", "Fox");
        row.show("a", "Wolf", "Fox cub");
        assert!(row.mark().changed);
        assert_eq!(row.text_changed("Fox"), Fill::Set("Wolf".to_owned()));
        assert_eq!(row.mark(), Mark::default());
        assert!(!row.typed_in("Wolf"));
    }

    #[test]
    fn a_failure_answered_before_the_state_goes_back_is_not_a_change_elsewhere() {
        let mut row = row(RowKind::Text, "a", "Fox");
        row.save("Wolf");
        row.show("a", "Wolf", "Wolf");
        ans(&mut row, "Wolf", Some(Outcome::NotSaved));
        assert!(!row.mark().changed);
        row.show("a", "Fox", "Wolf");
        assert!(!row.mark().changed);
    }

    fn token_of(save: Save) -> u64 {
        match save {
            Save::Send { token, .. } => token,
            other => panic!("not sent: {other:?}"),
        }
    }

    #[test]
    fn an_old_answer_after_a_step_and_back_does_not_land_on_a_new_save() {
        let mut row = row(RowKind::Text, "a", "Fox");
        let old = token_of(row.save("Wolf"));
        row.leave("Wolf");
        row.show("a", "Wolf", "");
        let new = token_of(row.save("Wolf pup"));
        let late = row.answered("a", old, "Wolf pup", None);
        assert!(late.handled);
        assert_eq!(row.in_flight.len(), 1);
        assert_eq!(row.began, "Wolf pup");
        row.answered("a", new, "Wolf pup", None);
        assert!(row.in_flight.is_empty());
    }

    #[test]
    fn an_old_failure_is_the_rows_note_while_its_item_is_shown_and_a_toast_after() {
        let mut row = row(RowKind::Text, "a", "Fox");
        let old = token_of(row.save("Wolf"));
        row.leave("Wolf");
        row.show("a", "Fox", "");
        let answered = row.answered("a", old, "Fox", Some(Outcome::NotSaved));
        assert!(answered.handled);
        assert_eq!(row.mark().failure, Some(Outcome::NotSaved));
        // On another item, the failure is not the row's.
        row.leave("Fox");
        row.show("b", "Bear", "");
        let answered = row.answered("a", old, "Bear", Some(Outcome::NotSaved));
        assert!(!answered.handled);
        assert_eq!(row.mark(), Mark::default());
    }

    #[test]
    fn a_row_nobody_types_in_shows_the_new_value() {
        let mut row = row(RowKind::Text, "a", "Fox");
        assert_eq!(row.show("a", "Wolf", "Fox"), Fill::Set("Wolf".to_owned()));
        // The widget's text is what the row compares against from here.
        assert_eq!(row.show("a", "Wolf", "Wolf"), Fill::Keep);
        assert_eq!(row.mark(), Mark::default());
    }

    #[test]
    fn a_row_being_typed_in_keeps_its_text_and_says_the_value_changed() {
        let mut row = row(RowKind::Text, "a", "Fox");
        assert_eq!(row.show("a", "Wolf", "Fox cub"), Fill::Keep);
        assert!(row.mark().changed);
        assert_eq!(
            row.mark().note().map(|note| note.sentences),
            Some(vec!["Changed on another device"])
        );
        // The value goes back to what the row began from: the note goes.
        assert_eq!(row.show("a", "Fox", "Fox cub"), Fill::Keep);
        assert!(!row.mark().changed);
    }

    #[test]
    fn saving_puts_the_typed_text_over_the_other_devices_value() {
        let mut row = row(RowKind::Text, "a", "Fox");
        row.show("a", "Wolf", "Fox cub");
        assert_eq!(
            unsent(row.save("Fox cub")),
            Save::Send {
                item: "a".to_owned(),
                change: Change::Set(text("Fox cub")),
                token: 0,
            }
        );
        assert!(!row.mark().changed);
        // The echo of the save is no change from elsewhere.
        assert_eq!(row.show("a", "Fox cub", "Fox cub"), Fill::Keep);
        assert!(!row.mark().changed);
    }

    #[test]
    fn escape_shows_the_other_devices_value_and_the_note_goes() {
        let mut row = row(RowKind::Text, "a", "Fox");
        row.show("a", "Wolf", "Fox cub");
        assert_eq!(row.put_back("Fox cub"), Some("Wolf".to_owned()));
        assert_eq!(row.mark(), Mark::default());
        // With nothing to put back, Escape goes on.
        assert_eq!(row.put_back("Wolf"), None);
    }

    #[test]
    fn a_failed_row_that_changed_elsewhere_has_both_sentences_in_one_note() {
        let mut row = row(RowKind::Text, "a", "Fox");
        row.save("Wolf");
        ans(&mut row, "Wolf", Some(Outcome::NotSaved));
        row.show("a", "Bear", "Wolf");
        let note = row.mark().note().expect("a note");
        assert_eq!(
            note.sentences,
            [
                "Not saved: the library did not answer",
                "Changed on another device"
            ]
        );
        assert!(note.try_again);
        // Saving puts the typed text in its place, and both go.
        row.save("Wolf");
        assert_eq!(row.mark(), Mark::default());
    }

    #[test]
    fn an_address_that_gets_its_scheme_shows_so_once_saved() {
        let mut row = row(RowKind::Url, "a", "");
        row.save("example.org");
        assert_eq!(
            row.show("a", "https://example.org", "example.org"),
            Fill::Keep
        );
        assert_eq!(
            ans(&mut row, "example.org", None),
            Fill::Set("https://example.org".to_owned())
        );
        assert_eq!(row.save("https://example.org"), Save::Nothing);
    }

    #[test]
    fn text_typed_while_a_save_is_on_its_way_stays() {
        let mut row = row(RowKind::Text, "a", "Fox");
        row.save("Wolf");
        row.show("a", "Wolf", "Wolf pup");
        assert_eq!(ans(&mut row, "Wolf pup", None), Fill::Keep);
        assert!(row.typed_in("Wolf pup"));
        assert!(!row.mark().changed);
    }

    #[test]
    fn a_field_deleted_or_retyped_loses_the_text_that_is_not_saved() {
        let mut row = row(RowKind::Text, "a", "Fox");
        assert!(!row.dropped("Fox"));
        assert!(row.dropped("Wolf"));
        row.save("Wolf");
        ans(&mut row, "Wolf", Some(Outcome::Refused));
        assert!(row.dropped("Wolf"));
        assert!(!Row::new(RowKind::Text).dropped("anything"));
    }

    #[test]
    fn an_error_is_an_outcome() {
        let no_answer = EditError::NoAnswer {
            detail: String::new(),
        };
        assert_eq!(outcome_of(&no_answer, RowKind::Text), Outcome::NotSaved);
        let failed = EditError::Failed {
            detail: String::new(),
        };
        assert_eq!(outcome_of(&failed, RowKind::Text), Outcome::NotSaved);
        for error in [
            EditError::Gone,
            EditError::NoLibrary,
            EditError::Refused {
                detail: String::new(),
            },
        ] {
            assert_eq!(outcome_of(&error, RowKind::Text), Outcome::Refused);
        }
        assert_eq!(
            outcome_of(&EditError::NotAllowed, RowKind::Text),
            Outcome::NotAllowed
        );
        let not_valid = |problem| EditError::NotValid { problem };
        assert_eq!(
            outcome_of(&not_valid(ValueProblem::NotAWebAddress), RowKind::Url),
            Outcome::NotValid(Problem::NotAWebAddress)
        );
        assert_eq!(
            outcome_of(&not_valid(ValueProblem::TooLong), RowKind::Url),
            Outcome::NotValid(Problem::NotAWebAddress)
        );
        assert_eq!(
            outcome_of(&not_valid(ValueProblem::NotANumber), RowKind::Number),
            Outcome::NotValid(Problem::NotANumber)
        );
        assert_eq!(
            outcome_of(&not_valid(ValueProblem::WrongType), RowKind::Text),
            Outcome::Refused
        );
    }

    #[test]
    fn the_note_is_a_function_of_the_outcome() {
        let note = |outcome| outcome_note(outcome);
        assert_eq!(
            note(Outcome::NotValid(Problem::NotAWebAddress)),
            Note {
                sentences: vec!["This is not a web address"],
                try_again: false
            }
        );
        assert_eq!(
            note(Outcome::NotValid(Problem::NotANumber)),
            Note {
                sentences: vec!["This is not a number"],
                try_again: false
            }
        );
        assert_eq!(
            note(Outcome::NotSaved),
            Note {
                sentences: vec!["Not saved: the library did not answer"],
                try_again: true
            }
        );
        assert_eq!(
            note(Outcome::Refused),
            Note {
                sentences: vec!["The library did not accept this"],
                try_again: false
            }
        );
        assert_eq!(
            note(Outcome::NotAllowed),
            Note {
                sentences: vec!["You can no longer edit items in this library"],
                try_again: false
            }
        );
        assert_eq!(Mark::default().note(), None);
    }

    #[test]
    fn the_toast_for_dropped_text_names_the_field_or_counts_the_changes() {
        let one = ["Source".to_owned()];
        let three = ["Source".to_owned(), "Title".to_owned(), "Artist".to_owned()];
        assert_eq!(dropped_toast(&[], "X"), None);
        assert_eq!(
            dropped_toast(&one, "Red panda, study 3").as_deref(),
            Some("“Source” of “Red panda, study 3” was not saved")
        );
        assert_eq!(
            dropped_toast(&three, "Red panda, study 3").as_deref(),
            Some("3 changes to “Red panda, study 3” were not saved")
        );
    }

    #[test]
    fn the_toast_for_an_item_with_no_name_does_not_name_it() {
        let one = ["Source".to_owned()];
        let two = ["Source".to_owned(), "Title".to_owned()];
        assert_eq!(
            dropped_toast(&one, "").as_deref(),
            Some("“Source” was not saved")
        );
        assert_eq!(
            dropped_toast(&two, "  ").as_deref(),
            Some("2 changes were not saved")
        );
    }
}
