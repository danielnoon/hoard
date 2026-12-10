//! A grid's search: the query text run in a scope, shown in place of the place's items,
//! with the last good result kept while the text is incomplete or wrong
//! (docs/design/core.md, "Bindings"; docs/design/interaction.md, "Search").
//!
//! A search's first read is made apart from the grid's generations, so that what is on
//! screen stays until it answers. The answer installs a generation of the search's items.
//! Each search set counts, and an answer to an older one is dropped.

use hoard_api::{QueryMistake, SearchScope, Sort};
use hoard_query::Span;

use super::data::{Data, List, ListKind};
use super::records::{GridError, GridFailure, GridOrder, GridSearch, SearchView};
use super::Answer;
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
    pub sort: String,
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
    saved: std::ops::Range<usize>,
    /// Where the typed text is; none when it is blank and only the saved query is sent.
    typed: Option<std::ops::Range<usize>>,
}

/// `(saved) (typed)`. A blank `typed` adds nothing: `saved` alone.
pub(super) fn compose(saved: &str, typed: &str) -> Composed {
    if typed.trim().is_empty() {
        return Composed {
            q: saved.to_owned(),
            saved: 0..saved.len(),
            typed: None,
        };
    }
    let start = saved.len() + 4;
    Composed {
        q: format!("({saved}) ({typed})"),
        saved: 1..1 + saved.len(),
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
    if mistakes.iter().any(|m| within(&composed.saved, m)) {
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
                let inside = start >= typed.start && start <= typed.end && end <= typed.end + 1;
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
        self.state.search = Some(SearchView {
            everywhere: search.everywhere || !self.state.scoped_search,
            check: query::check(units, &search.text),
            text: search.text,
        });
        Ok(())
    }

    /// Ends the search; if its results are shown, the place is read again in its kept
    /// order.
    fn end_search(&mut self) {
        self.search_seq += 1;
        self.state.search = None;
        self.search_order = None;
        if self.failure_is_search {
            self.failure = None;
            self.failure_is_search = false;
        }
        if self.reading.take().is_some() {
            self.begin_generation(false);
            self.children = List::default();
            self.items = List::default();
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

    /// Counts a new first read of the search set, which drops any older one that is out.
    /// `None` where the text is not good and nothing is to be read.
    pub(super) fn begin_search_read(&mut self) -> Option<SearchJob> {
        self.search_seq += 1;
        if self.failure_is_search {
            self.failure = None;
            self.failure_is_search = false;
        }
        let view = self.state.search.as_ref()?;
        if view.check.state != QueryState::Good {
            return None;
        }
        Some(SearchJob {
            seq: self.search_seq,
            place: self.place(),
            text: view.text.clone(),
            everywhere: view.everywhere,
            scoped: self.state.scoped_search && !view.everywhere,
            sort: self.search_order.as_ref()?.to_string(),
            kind: self.state.collection_kind,
            saved: self.saved_query.clone(),
        })
    }

    /// Takes the end of a search's first read, unless a later search was set.
    pub(super) fn search_answered(&mut self, seq: u64, outcome: SearchOutcome) {
        if seq != self.search_seq || self.state.search.is_none() {
            return;
        }
        match outcome {
            SearchOutcome::Found(read, answer) => {
                self.reading = Some(read);
                self.begin_generation(false);
                self.children = List::default();
                self.items = List::default();
                self.apply_mode();
                let generation = self.generation;
                self.answered(generation, ListKind::Items, 0, Ok(answer));
            }
            SearchOutcome::Check(check) => {
                if let Some(view) = self.state.search.as_mut() {
                    view.check = check;
                }
            }
            SearchOutcome::Failed(reason) => {
                self.failure = Some(reason);
                self.failure_is_search = true;
            }
        }
    }
}

#[cfg(test)]
mod tests;
