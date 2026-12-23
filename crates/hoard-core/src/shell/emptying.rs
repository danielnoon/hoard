//! Whether the Trash is being emptied, from the `purge` jobs' events and the answers to
//! `empty_trash` (docs/design/core.md, "An item's state", Emptying).

use std::collections::HashSet;

use hoard_api::JobHappened;

use super::TrashEmptying;

/// The kind of the job that empties the Trash.
pub(super) const PURGE: &str = "purge";

/// Running, with nothing known of how far it is.
const BEGUN: TrashEmptying = TrashEmptying::Running {
    done: 0,
    total: None,
};

/// The `purge` jobs of the library shown, since the latest connection.
#[derive(Debug)]
pub(super) struct Emptying {
    /// The jobs known and not ended.
    running: HashSet<i64>,
    /// The jobs that ended, so that the answer that names one, coming later, starts
    /// nothing.
    ended: HashSet<i64>,
    /// Counts the times what was known was let go: a connection, a reset, a change of
    /// library.
    starts: u64,
    shown: TrashEmptying,
}

impl Emptying {
    pub(super) fn new() -> Emptying {
        Emptying {
            running: HashSet::new(),
            ended: HashSet::new(),
            starts: 0,
            shown: TrashEmptying::No,
        }
    }

    pub(super) fn shown(&self) -> TrashEmptying {
        self.shown
    }

    /// The stream connected or was reset, or the library changed: an emptying still under
    /// way says so with its next event.
    pub(super) fn start_over(&mut self) {
        *self = Emptying {
            starts: self.starts + 1,
            ..Emptying::new()
        };
    }

    /// What [`Emptying::answered`] is to be given for a request made now.
    pub(super) fn asked(&self) -> u64 {
        self.starts
    }

    /// The library answered a request made at `asked` with the job `job`, whose events
    /// may have come first.
    pub(super) fn answered(&mut self, asked: u64, job: i64) {
        if asked == self.starts && !self.ended.contains(&job) {
            self.running.insert(job);
            self.run();
        }
    }

    /// An event of the `purge` job `job`.
    pub(super) fn happened(&mut self, job: i64, happened: &JobHappened) {
        match happened {
            JobHappened::Started { .. } => {
                self.running.insert(job);
                self.shown = BEGUN;
            }
            JobHappened::Progress { done, total } => {
                self.running.insert(job);
                self.shown = TrashEmptying::Running {
                    done: *done,
                    total: Some(*total),
                };
            }
            JobHappened::Retrying { .. } | JobHappened::Requeued => {
                self.running.insert(job);
                self.run();
            }
            JobHappened::Succeeded => {
                self.end(job);
                // The figures were the ended job's.
                self.shown = if self.running.is_empty() {
                    TrashEmptying::No
                } else {
                    BEGUN
                };
            }
            JobHappened::Failed { .. } => {
                self.end(job);
                self.shown = TrashEmptying::Failed;
            }
            JobHappened::Unknown => {}
        }
    }

    /// Running, as far as it was if it was already.
    fn run(&mut self) {
        if !matches!(self.shown, TrashEmptying::Running { .. }) {
            self.shown = BEGUN;
        }
    }

    fn end(&mut self, job: i64) {
        self.running.remove(&job);
        self.ended.insert(job);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn running(done: u64, total: Option<u64>) -> TrashEmptying {
        TrashEmptying::Running { done, total }
    }

    fn started() -> JobHappened {
        JobHappened::Started { attempt: 1 }
    }

    fn progress(done: u64, total: u64) -> JobHappened {
        JobHappened::Progress { done, total }
    }

    fn retrying() -> JobHappened {
        JobHappened::Retrying {
            at: 1,
            error: "x".into(),
        }
    }

    fn failed() -> JobHappened {
        JobHappened::Failed { error: "x".into() }
    }

    /// The state after `events` of jobs, from nothing.
    fn after(events: &[(i64, JobHappened)]) -> Emptying {
        let mut emptying = Emptying::new();
        for (job, happened) in events {
            emptying.happened(*job, happened);
        }
        emptying
    }

    #[test]
    fn a_job_runs_with_its_figures_until_it_succeeds() {
        assert_eq!(after(&[]).shown(), TrashEmptying::No);
        let mut emptying = after(&[(1, started())]);
        assert_eq!(emptying.shown(), running(0, None));
        emptying.happened(1, &progress(3, 9));
        assert_eq!(emptying.shown(), running(3, Some(9)));
        emptying.happened(1, &JobHappened::Succeeded);
        assert_eq!(emptying.shown(), TrashEmptying::No);
    }

    #[test]
    fn a_job_that_waits_to_go_on_stays_running_as_it_was() {
        for waits in [retrying(), JobHappened::Requeued] {
            let known = after(&[(1, progress(3, 9)), (1, waits.clone())]);
            assert_eq!(known.shown(), running(3, Some(9)), "{waits:?}");
            // One not known before is known from then.
            let mut unknown = after(&[(1, waits.clone())]);
            assert_eq!(unknown.shown(), running(0, None), "{waits:?}");
            unknown.happened(2, &JobHappened::Succeeded);
            assert_eq!(unknown.shown(), running(0, None), "{waits:?}");
        }
        let mut unknown = after(&[(1, progress(3, 9))]);
        assert_eq!(unknown.shown(), running(3, Some(9)));
        unknown.happened(2, &JobHappened::Succeeded);
        assert_eq!(unknown.shown(), running(0, None));
    }

    #[test]
    fn a_failure_stays_until_an_emptying_next_starts() {
        let mut emptying = after(&[(1, progress(3, 9)), (1, failed())]);
        assert_eq!(emptying.shown(), TrashEmptying::Failed);
        emptying.happened(2, &started());
        assert_eq!(emptying.shown(), running(0, None));

        let mut emptying = after(&[(1, failed())]);
        emptying.answered(emptying.asked(), 2);
        assert_eq!(emptying.shown(), running(0, None));
    }

    #[test]
    fn a_failure_is_replaced_by_the_next_event_of_another_emptying() {
        let fails = [(1, started()), (2, started()), (1, failed())];
        assert_eq!(after(&fails).shown(), TrashEmptying::Failed);
        // The other took everything trashed before it.
        let mut emptying = after(&fails);
        emptying.happened(2, &JobHappened::Succeeded);
        assert_eq!(emptying.shown(), TrashEmptying::No);
        // With a third known, that one is still under way.
        let mut emptying = after(&fails);
        emptying.happened(3, &retrying());
        emptying.happened(2, &JobHappened::Succeeded);
        assert_eq!(emptying.shown(), running(0, None));

        // An answer, though its job is known already.
        let mut emptying = after(&fails);
        emptying.answered(emptying.asked(), 2);
        assert_eq!(emptying.shown(), running(0, None));

        for (next, shown) in [
            (retrying(), running(0, None)),
            (JobHappened::Requeued, running(0, None)),
            (progress(3, 9), running(3, Some(9))),
            (JobHappened::Unknown, TrashEmptying::Failed),
        ] {
            // The job that failed was never known before.
            let emptying = after(&[(1, failed()), (2, next.clone())]);
            assert_eq!(emptying.shown(), shown, "{next:?}");
        }
    }

    #[test]
    fn a_job_that_succeeds_with_another_outstanding_leaves_it_running_from_nothing() {
        let mut emptying = after(&[
            (1, started()),
            (2, started()),
            (1, progress(9, 9)),
            (1, JobHappened::Succeeded),
        ]);
        assert_eq!(emptying.shown(), running(0, None));
        emptying.happened(2, &JobHappened::Succeeded);
        assert_eq!(emptying.shown(), TrashEmptying::No);
    }

    #[test]
    fn a_happening_this_build_does_not_know_changes_nothing() {
        let mut emptying = after(&[(1, JobHappened::Unknown)]);
        assert_eq!(emptying.shown(), TrashEmptying::No);
        // Nor is its job known.
        emptying.happened(2, &started());
        emptying.happened(2, &JobHappened::Succeeded);
        assert_eq!(emptying.shown(), TrashEmptying::No);
    }

    #[test]
    fn the_answer_makes_it_running_and_leaves_the_figures_there_are() {
        let mut emptying = Emptying::new();
        let asked = emptying.asked();
        emptying.answered(asked, 1);
        assert_eq!(emptying.shown(), running(0, None));
        emptying.happened(1, &JobHappened::Succeeded);
        assert_eq!(emptying.shown(), TrashEmptying::No);

        // The job's progress came first.
        let mut emptying = Emptying::new();
        let asked = emptying.asked();
        emptying.happened(1, &progress(3, 9));
        emptying.answered(asked, 1);
        assert_eq!(emptying.shown(), running(3, Some(9)));
    }

    #[test]
    fn an_answer_that_comes_after_its_jobs_end_starts_nothing() {
        for (end, shown) in [
            (JobHappened::Succeeded, TrashEmptying::No),
            (failed(), TrashEmptying::Failed),
        ] {
            let mut emptying = Emptying::new();
            let asked = emptying.asked();
            emptying.happened(1, &started());
            emptying.happened(1, &end);
            emptying.answered(asked, 1);
            assert_eq!(emptying.shown(), shown);
        }
    }

    #[test]
    fn starting_over_makes_it_no_and_an_answer_asked_for_before_starts_nothing() {
        for before in [progress(3, 9), failed()] {
            let mut emptying = after(&[(1, before)]);
            let asked = emptying.asked();
            emptying.start_over();
            assert_eq!(emptying.shown(), TrashEmptying::No);
            emptying.answered(asked, 2);
            assert_eq!(emptying.shown(), TrashEmptying::No);
            // Neither job is known any more.
            emptying.happened(3, &started());
            emptying.happened(3, &JobHappened::Succeeded);
            assert_eq!(emptying.shown(), TrashEmptying::No);
            // One still under way says so with its next event.
            emptying.happened(1, &progress(4, 9));
            assert_eq!(emptying.shown(), running(4, Some(9)));
        }
    }
}
