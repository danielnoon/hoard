//! What the selected items have in common, kept as the selection and the library change
//! (docs/design/core.md, "A selection", "Edits over a selection"): when it is read and which
//! answers count, without a server.
//!
//! One read is out at a time, and the reasons to read again that come meanwhile make one
//! more. Each change of the selection and each answer to this device's edits takes the next
//! number, and an answer shows only while the number its read began at is the last.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;

use hoard_api::{Field, SummaryRequest};

use super::data::Data;
use super::records::{Held, SelectionSummary, SelectionSummaryState, SummaryField};
use super::selection::{Names, Selected};
use super::{GridFailure, Inner};
use crate::viewer::{DetailsTag, settable_fields};

#[derive(Debug, Default)]
pub(super) struct Summary {
    /// Somebody asked for it, of the selection there is.
    keep: bool,
    /// Rises with each change of the selection and each answer to an edit of this device's.
    number: u64,
    /// `Data::selection_version` as last seen.
    version: u64,
    /// There is a reason for a read that began after it.
    wanted: bool,
    out: bool,
    /// What the last read that counts came to; `None` when the selection changed since.
    shown: Option<Result<SelectionSummary, bool>>,
    fields: Option<Arc<Vec<Field>>>,
    /// Rises when the library's fields may have changed: those read before are not known.
    fields_number: u64,
}

/// A read to start.
#[derive(Debug)]
pub(super) struct SummaryRead {
    number: u64,
    pub names: Names,
    /// The custom fields; `None` where they are to be read first.
    pub fields: Option<Arc<Vec<Field>>>,
    fields_number: u64,
}

/// What a read came to.
pub(super) struct SummaryAnswer {
    /// Those it was read with, where they are known.
    pub fields: Option<Arc<Vec<Field>>>,
    pub summary: Result<hoard_api::SelectionSummary, GridFailure>,
}

impl SummaryRead {
    /// What says whether its answer counts.
    pub(super) fn begun(&self) -> (u64, u64) {
        (self.number, self.fields_number)
    }
}

impl Summary {
    /// The selection is another: nothing is known of it.
    fn renew(&mut self) {
        self.number += 1;
        self.wanted = true;
        self.shown = None;
    }
}

impl Data {
    /// Keeps the summary of the selection there is, or no more.
    pub(super) fn summarise_selection(&mut self, keep: bool) {
        let keep = keep && self.selection.is_some();
        if self.summary.keep != keep {
            self.summary.keep = keep;
            self.summary.renew();
        }
    }

    /// Reads a summary that failed again, and the ranges whose read failed first.
    pub(super) fn retry_summary(&mut self) {
        if !matches!(self.summary_state(), SelectionSummaryState::Failed { .. }) {
            return;
        }
        self.retry_ranges();
        self.summary.shown = None;
        self.summary.wanted = true;
    }

    /// Something may have changed an item or a tag.
    pub(super) fn summary_stale(&mut self) {
        self.summary.wanted = true;
    }

    /// The library's fields may have changed.
    pub(super) fn summary_fields_stale(&mut self) {
        self.summary.fields = None;
        self.summary.fields_number += 1;
        self.summary.wanted = true;
    }

    /// An edit of this device's was answered: a read begun before may be from before it.
    pub(super) fn summary_edited(&mut self) {
        self.summary.number += 1;
        self.summary.wanted = true;
    }

    /// Follows the selection. Called after every change of the data.
    pub(super) fn follow_summary(&mut self) {
        self.summary.keep &= self.selection.is_some();
        if self.summary.version != self.selection_version {
            self.summary.version = self.selection_version;
            self.summary.renew();
        }
    }

    /// The read to start now: none while one is out, nor while a range of the selection is
    /// being read or could not be.
    pub(super) fn next_summary(&mut self) -> Option<SummaryRead> {
        let summary = &self.summary;
        if !summary.keep || !summary.wanted || summary.out {
            return None;
        }
        if self.has_unread_ranges() || !self.can_name_selection() {
            return None;
        }
        let names = self.selected()?;
        self.summary.wanted = false;
        self.summary.out = true;
        Some(SummaryRead {
            number: self.summary.number,
            names,
            fields: self.summary.fields.clone(),
            fields_number: self.summary.fields_number,
        })
    }

    /// Takes the answer of the read `begun`, a [`SummaryRead::begun`].
    pub(super) fn summary_answered(&mut self, begun: (u64, u64), answer: SummaryAnswer) {
        let summary = &mut self.summary;
        summary.out = false;
        if summary.fields_number == begun.1 && answer.fields.is_some() {
            summary.fields = answer.fields.clone();
        }
        if summary.number != begun.0 {
            return;
        }
        let fields = answer.fields.unwrap_or_default();
        summary.shown = Some(match answer.summary {
            Ok(answer) => Ok(joined(answer, &fields)),
            Err(failure) => Err(failure.can_retry()),
        });
    }

    pub(super) fn summary_state(&self) -> SelectionSummaryState {
        if !self.summary.keep || !self.can_name_selection() {
            return SelectionSummaryState::None;
        }
        if self.has_unread_ranges() {
            return if self.is_reading_ranges() {
                SelectionSummaryState::Reading
            } else {
                SelectionSummaryState::Failed { can_retry: true }
            };
        }
        match &self.summary.shown {
            None => SelectionSummaryState::Reading,
            Some(Ok(summary)) => SelectionSummaryState::Ready {
                summary: summary.clone(),
            },
            Some(Err(can_retry)) => SelectionSummaryState::Failed {
                can_retry: *can_retry,
            },
        }
    }
}

/// The library's answer with the fields known. A field that is not known, or that is held in
/// a way this build does not know, is left out.
fn joined(answer: hoard_api::SelectionSummary, fields: &[Field]) -> SelectionSummary {
    let held = |key: &str| {
        let mut answered = answer.fields.iter();
        answered.find(|field| field.key.eq_ignore_ascii_case(key))
    };
    let rows = settable_fields(fields, |key| held(key)?.value.clone());
    let fields = rows.into_iter().filter_map(|row| {
        let held = match held(&row.key)?.held {
            hoard_api::Held::None => Held::None,
            hoard_api::Held::Same => Held::Same { value: row.value? },
            hoard_api::Held::Mixed => Held::Mixed,
            hoard_api::Held::Unknown => return None,
        };
        Some(SummaryField {
            key: row.key,
            name: row.name,
            link: row.link,
            kind: row.kind,
            choices: row.choices,
            held,
        })
    });
    SelectionSummary {
        count: answer.count,
        fields: fields.collect(),
        tags: (answer.tags.iter())
            .map(|tag| DetailsTag::new(tag.id, &tag.name, &tag.path))
            .collect(),
    }
}

/// A summary's read that is out. One that ends by a panic is answered as one that failed,
/// so that another can begin.
struct SummaryOut {
    inner: Arc<Inner>,
    begun: (u64, u64),
    answered: bool,
}

impl Drop for SummaryOut {
    fn drop(&mut self) {
        // A poisoned lock is left: a panic that leaves this drop would end the app.
        if self.answered || self.inner.is_stopped() || self.inner.data.is_poisoned() {
            return;
        }
        let answer = SummaryAnswer {
            fields: None,
            summary: Err(GridFailure::Failed {
                detail: "the task that read it panicked".into(),
            }),
        };
        let _ = catch_unwind(AssertUnwindSafe(|| {
            (self.inner).mutate(|data| data.summary_answered(self.begun, answer));
        }));
    }
}

impl Inner {
    /// Reads what the items `read` names have in common, and the custom fields where they
    /// are not known.
    pub(super) async fn run_summary(self: Arc<Self>, read: SummaryRead) {
        let begun = read.begun();
        let mut out = SummaryOut {
            inner: self.clone(),
            begun,
            answered: false,
        };
        let answer = self.read_summary(read).await;
        out.answered = true;
        if !self.is_stopped() {
            self.mutate(|data| data.summary_answered(begun, answer));
        }
    }

    async fn read_summary(self: &Arc<Self>, read: SummaryRead) -> SummaryAnswer {
        let fields = match read.fields {
            Some(fields) => fields,
            None => match self.client.fields().await {
                Ok(fields) => Arc::new(fields),
                Err(error) => {
                    return SummaryAnswer {
                        fields: None,
                        summary: Err(error.into()),
                    };
                }
            },
        };
        let summary = match Selected::new(read.names, self, self.place())
            .selection()
            .await
        {
            Ok(of) => {
                let answer = self.client.summarise_items(SummaryRequest { of }).await;
                answer.map_err(GridFailure::from)
            }
            Err(error) => Err(GridFailure::Failed {
                detail: error.to_string(),
            }),
        };
        SummaryAnswer {
            fields: Some(fields),
            summary,
        }
    }
}

#[cfg(test)]
mod tests;
