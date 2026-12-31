//! A grid's search: the query text run in a scope, shown in place of the place's items,
//! with the last good result kept while the text is incomplete or wrong
//! (docs/design/core.md, "Bindings"; docs/design/interaction.md, "Search").
//!
//! A search's first read is made apart from the grid's generations, so that what is on
//! screen stays until it answers. The answer installs a generation of the search's items.
//! Each search set counts, and an answer to an older one is dropped.

use hoard_api::{MistakeReason, QueryMistake, SearchScope, Sort};
use hoard_query::Span;

use super::Answer;
use super::data::{AfterInstall, Data, List, ListKind, Reaction, Step};
use super::records::{
    GridError, GridFailure, GridOrder, GridSearch, RecentSearch, SearchAnswer, SearchView,
};
use crate::query::{self, Mistake, MistakeKind, QueryCheck, QueryState, TextUnits};
use crate::shell::{Place, ShellCollectionKind};

/// The most bytes a query is, which the server enforces.
pub(super) const MAX_QUERY: usize = 4096;

/// What a generation of search results is read with.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct SearchRead {
    /// The query as sent: for a smart collection, the saved one and the typed together.
    pub q: String,
    pub scope: SearchScope,
    /// The search is limited to the place.
    pub scoped: bool,
    /// The order this generation's pages are read in.
    pub sort: Sort,
}

/// Everything the first read of a search needs, taken from the data when it began.
#[derive(Debug, Clone)]
pub(super) struct SearchJob {
    pub seq: u64,
    pub place: Place,
    pub text: String,
    /// As in force.
    pub everywhere: bool,
    pub scoped: bool,
    pub sort: Sort,
    /// The place's kind and saved query, when its read has answered.
    pub kind: Option<ShellCollectionKind>,
    pub saved: Option<String>,
}

/// How the first read of a search ended.
pub(super) enum SearchOutcome {
    Found(SearchRead, Answer),
    /// The query's mistakes, from the server.
    Check(QueryCheck),
    Failed(GridFailure),
}

/// A smart collection's saved query and the typed one as one query, and where each is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Composed {
    pub q: String,
    /// Where the saved query is in `q`, in bytes.
    saved: Option<std::ops::Range<usize>>,
    /// Where the typed text is; none when it is blank and only the saved query is sent.
    typed: Option<std::ops::Range<usize>>,
}

/// `(saved) (typed)`. A blank `typed` adds nothing: `saved` alone; a blank `saved` adds
/// nothing either: `typed` alone.
pub(super) fn compose(saved: &str, typed: &str) -> Composed {
    if typed.trim().is_empty() {
        return Composed {
            q: saved.to_owned(),
            saved: Some(0..saved.len()),
            typed: None,
        };
    }
    if saved.trim().is_empty() {
        return Composed {
            q: typed.to_owned(),
            saved: None,
            typed: Some(0..typed.len()),
        };
    }
    let start = saved.len() + 4;
    Composed {
        q: format!("({saved}) ({typed})"),
        saved: Some(1..1 + saved.len()),
        typed: Some(start..start + typed.len()),
    }
}

/// What a refusal of a composed query means.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Mapped {
    /// The mistakes, in bytes of the typed text.
    Typed(Vec<QueryMistake>),
    /// One is in the saved query: the collection's own mistake.
    Saved,
}

/// Moves the mistakes of `composed.q` back into the typed text. One wholly inside the
/// typed part moves back by what comes before it; one wholly inside the saved part makes
/// the answer `Saved`; one across both spans the whole typed text.
pub(super) fn map_back(composed: &Composed, mistakes: &[QueryMistake]) -> Mapped {
    let Some(typed) = &composed.typed else {
        return Mapped::Saved;
    };
    let within = |range: &std::ops::Range<usize>, m: &QueryMistake| {
        m.start as usize >= range.start && m.end as usize <= range.end
    };
    // Nesting too deep is the two parts' together: the wrapping adds two levels.
    let own = |m: &&QueryMistake| m.reason != MistakeReason::TooDeep;
    if let Some(saved) = &composed.saved
        && mistakes.iter().filter(own).any(|m| within(saved, m))
    {
        return Mapped::Saved;
    }
    let length = (typed.end - typed.start) as u32;
    Mapped::Typed(
        mistakes
            .iter()
            .map(|m| {
                let (start, end) = (m.start as usize, m.end as usize);
                // The closing parenthesis after the typed text belongs to it: a quote
                // left open runs through it.
                let inside = m.reason != MistakeReason::TooDeep
                    && start >= typed.start
                    && start <= typed.end
                    && end <= typed.end + 1;
                let (start, end) = if inside {
                    (
                        (start - typed.start) as u32,
                        (end.min(typed.end) - typed.start) as u32,
                    )
                } else {
                    (0, length)
                };
                QueryMistake {
                    start,
                    end,
                    reason: m.reason,
                    unfinished: m.unfinished,
                }
            })
            .collect(),
    )
}

/// The check of a query that was too long to send: wrong, over the whole typed text.
pub(super) fn too_long(units: TextUnits, typed: &str) -> QueryCheck {
    QueryCheck {
        state: QueryState::Wrong,
        mistakes: vec![Mistake {
            span: units.span(typed, Span::new(0, typed.len())),
            reason: MistakeKind::TooLong,
            unfinished: false,
        }],
    }
}

/// What a search the server refused as `invalid_query` comes to, in the typed text's
/// `units`: its mistakes, or the saved query's own failure. `None` where the refusal
/// names no mistake.
pub(super) fn refusal(
    units: TextUnits,
    typed: &str,
    composed: Option<&Composed>,
    mistakes: &[QueryMistake],
) -> Option<Result<QueryCheck, GridFailure>> {
    if mistakes.is_empty() {
        return None;
    }
    let mapped;
    let mistakes = match composed.map(|composed| map_back(composed, mistakes)) {
        Some(Mapped::Saved) => return Some(Err(GridFailure::SavedQueryWrong)),
        Some(Mapped::Typed(typed)) => {
            mapped = typed;
            &mapped[..]
        }
        None => mistakes,
    };
    Some(Ok(query::check_answer(units, typed, mistakes)))
}

impl Data {
    /// Sets the search, or ends it with `None`. A text that is not good changes nothing
    /// shown; a good one is read by [`Data::begin_search_read`].
    pub(super) fn set_search(
        &mut self,
        search: Option<GridSearch>,
        units: TextUnits,
    ) -> Result<(), GridError> {
        let Some(search) = search else {
            self.end_search();
            return Ok(());
        };
        if !self.state.searchable {
            return Err(GridError::SearchNotOffered);
        }
        if self.state.search.is_none() {
            self.search_order = Some(Sort::Field {
                key: "added".to_owned(),
                descending: true,
            });
        }
        let everywhere = search.everywhere || !self.state.scoped_search;
        let same = (self.state.search.as_ref())
            .is_some_and(|view| view.text == search.text && view.everywhere == everywhere);
        if !same {
            self.end_selecting();
        }
        self.state.search = Some(SearchView {
            everywhere,
            check: query::check(units, &search.text),
            text: search.text,
            answer: SearchAnswer::Reading,
            results_shown: self.reading.is_some(),
        });
        self.search_refused = false;
        self.good_seq = None;
        Ok(())
    }

    /// Ends the search; if its results are shown, the place is read again in its kept
    /// order.
    fn end_search(&mut self) {
        self.search_seq += 1;
        if self.state.search.take().is_some() {
            self.end_selecting();
        }
        self.search_order = None;
        self.good_seq = None;
        self.installed_seq = None;
        self.search_out = false;
        self.search_refused = false;
        self.after_install = AfterInstall::default();
        if self.failure_is_search {
            self.failure = None;
            self.failure_is_search = false;
        }
        if self.reading.take().is_some() {
            self.begin_generation_keeping_place(false);
            self.everything_of = None;
            self.children = List::default();
            self.items = List::default();
            self.answered = false;
            self.apply_mode();
            self.state.order = self.requested.clone().map(GridOrder::from);
            self.state.default_order = None;
        }
    }

    /// Which lists the place or the search has.
    fn apply_mode(&mut self) {
        let place = self.place();
        if self.reading.is_some() {
            self.has_children = false;
            self.has_items = true;
        } else {
            self.has_children = matches!(
                place,
                Place::Collections | Place::Tags | Place::Collection { .. } | Place::Tag { .. }
            ) && self.state.collection_kind != Some(ShellCollectionKind::Smart);
            self.has_items = !matches!(place, Place::Collections | Place::Tags);
        }
    }

    /// Begins a generation of the search's results or of the place again, without
    /// reading what the place and the fields already told.
    pub(super) fn begin_generation_keeping_place(&mut self, keep_tiles: bool) {
        let (info, fields) = (self.info, self.fields);
        // The generation forgets what said a change was to come.
        let stale = self.place_stale || self.state.may_have_changed || self.reload_pending;
        self.begin_generation(keep_tiles);
        self.place_stale = stale;
        if info == Step::Done {
            self.info = Step::Done;
        }
        if fields == Step::Done {
            self.fields = Step::Done;
        }
    }

    /// Keeps what a search had to read of the place: a collection's kind and, for a
    /// smart one, its saved query.
    pub(super) fn learn_collection(&mut self, kind: ShellCollectionKind, saved: Option<String>) {
        self.state.collection_kind = Some(kind);
        self.saved_query = saved;
        if kind == ShellCollectionKind::Smart {
            self.has_children = false;
            self.children = List::default();
        }
    }

    /// A notice that touched the places `places` while a search's first read is out:
    /// what the generation it installs is to do about it.
    pub(super) fn note_during_search(
        &mut self,
        places: &[hoard_api::Place],
        device: Option<i64>,
        mine: i64,
    ) {
        if !self.search_out {
            return;
        }
        match super::data::react(Place::All, places, device, mine, false) {
            Reaction::ReloadNow => self.after_install.reload = true,
            Reaction::MayHaveChanged => self.after_install.changed = true,
            _ => {}
        }
    }

    /// Reads again what a reload reads: the search whose first read failed or has not
    /// answered, which is returned to be read, else the generation on screen.
    pub(super) fn reload(&mut self) -> Option<SearchJob> {
        if self.good_seq.is_some() && self.good_seq != self.installed_seq {
            self.state.may_have_changed = false;
            let job = self.begin_search_read();
            self.state.refreshing = job.is_some();
            return job;
        }
        self.begin_generation(true);
        self.state.refreshing = true;
        None
    }

    /// Counts a new first read of the search set, which drops any older one that is out.
    /// `None` where the text is not good and nothing is to be read.
    pub(super) fn begin_search_read(&mut self) -> Option<SearchJob> {
        self.search_seq += 1;
        self.good_seq = None;
        self.search_out = false;
        self.search_refused = false;
        if self.failure_is_search {
            self.failure = None;
            self.failure_is_search = false;
        }
        let view = self.state.search.as_ref()?;
        if view.check.state != QueryState::Good {
            return None;
        }
        let sort = self.search_order.clone()?;
        self.good_seq = Some(self.search_seq);
        self.search_out = true;
        self.connects_at_search = self.connects;
        Some(SearchJob {
            seq: self.search_seq,
            place: self.place(),
            text: view.text.clone(),
            everywhere: view.everywhere,
            scoped: self.state.scoped_search && !view.everywhere,
            sort,
            kind: self.state.collection_kind,
            saved: self.saved_query.clone(),
        })
    }

    /// Whether the search set is `recent` and its text has been refused.
    pub(super) fn search_since_refused(&self, recent: &RecentSearch) -> bool {
        self.state.search.as_ref().is_some_and(|view| {
            view.text == recent.text
                && view.everywhere == recent.everywhere
                && view.check.state != QueryState::Good
        })
    }

    /// Takes the end of a search's first read, unless a later search was set.
    pub(super) fn search_answered(&mut self, seq: u64, outcome: SearchOutcome) {
        if seq != self.search_seq || self.state.search.is_none() {
            return;
        }
        match outcome {
            SearchOutcome::Found(read, answer) => {
                self.search_out = false;
                self.installed_seq = Some(seq);
                let same = (self.reading.as_ref())
                    .is_some_and(|shown| shown.q == read.q && shown.scope == read.scope);
                if !same {
                    // One begun since the search was set is of the items shown till now.
                    self.end_selecting();
                }
                self.reading = Some(read);
                self.begin_generation_keeping_place(false);
                self.children = List::default();
                self.items = List::default();
                self.apply_mode();
                let asked = (self.generation, self.departures);
                // A search's answer says nothing of the place's order.
                let _ = self.answered(asked, ListKind::Items, 0, Ok(answer));
                // What touched the search while its first read was out.
                let after = std::mem::take(&mut self.after_install);
                if after.reload {
                    self.begin_generation(true);
                } else if after.changed {
                    self.state.may_have_changed = true;
                }
            }
            SearchOutcome::Check(check) => {
                self.search_out = false;
                self.good_seq = None;
                self.search_refused = true;
                if let Some(view) = self.state.search.as_mut() {
                    view.check = check;
                }
            }
            SearchOutcome::Failed(reason) => {
                self.search_out = false;
                self.failure = Some(reason);
                self.failure_is_search = true;
            }
        }
    }
}

#[cfg(test)]
mod tests;
