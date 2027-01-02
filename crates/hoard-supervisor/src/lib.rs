//! The bundled server's supervisor, shared by the GNOME and the Windows app: a state
//! machine with no interface and no processes. The app feeds it what happened and does what
//! it answers, so every rule is a unit test (docs/design/gnome.md, the bundled server's
//! lifetime). Beside it, the keeping of the lines the server writes.

use std::time::Duration;

use hoard_api::serve::ServeFailure;

mod lines;

pub use lines::{KEPT_LINES, Lines, Splitter};

/// How long a start may take before the starting page is shown.
pub const ONE_SECOND: Duration = Duration::from_secs(1);

/// How long a server told to stop has to exit before it is killed. The server gives
/// the requests and jobs in progress up to ten seconds, and a step a job began three more.
pub const QUIT_DEADLINE: Duration = Duration::from_secs(15);

/// How long a server has to answer before it is stopped. None of it runs while the server
/// says it is upgrading its database, and all of it runs anew once it has: an upgrade
/// that is stopped begins again.
pub const ANSWER_DEADLINE: Duration = Duration::from_secs(300);

/// A run at least this long before the server exited resets the count of exits in a
/// row.
pub const RUN_THAT_RESETS: Duration = Duration::from_secs(60);

/// How many times in a row a server that exited is started again.
pub const RESTARTS: u32 = 3;

/// What the window draws.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LibraryState {
    /// The server is being started; `shown` turns true once the start has taken a
    /// second.
    Starting { shown: bool },
    /// The server answered and the core is made.
    Ready,
    /// A fresh start failed before the server answered, or a server, after a restart
    /// too, was not ready by its deadline.
    CouldNotStart(Failure),
    /// The server exited more times in a row than it is started again.
    Stopped,
    /// The app is stopping the server to quit.
    Quitting,
}

/// Why the server could not start.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Failure {
    /// A reason the server's exit status names.
    Serve(ServeFailure),
    /// Anything else: another status, a kill, a program that would not run, a core
    /// that could not be made.
    Other,
}

/// What happened.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Event {
    /// The server asked for by [`Action::Spawn`] is running.
    Spawned,
    /// It could not be run.
    SpawnFailed,
    /// The server of `generation` answered, and the core is made. An app that makes its core
    /// elsewhere reports this once the server has answered.
    CoreMade { generation: u64 },
    /// The server of `generation` answered, but the core could not be made.
    CoreFailed { generation: u64 },
    /// The server exited, with its status if it has one (a signal leaves none), after
    /// running for `ran_for`.
    Exited {
        code: Option<i32>,
        ran_for: Duration,
    },
    /// A second has passed since the start of `generation`.
    OneSecondPassed { generation: u64 },
    /// The person chose Try Again or Start Again.
    TryAgain,
    /// The app is to quit.
    Quit,
    /// The server told to stop for quitting has had its time.
    QuitDeadline,
    /// The server of `generation`, told to stop because its core could not be made,
    /// has had its time.
    StopDeadline { generation: u64 },
    /// The server of `generation` has had its time to answer, in the `wait`th wait for
    /// an answer.
    AnswerDeadline { generation: u64, wait: u32 },
    /// The server of `generation` says it is upgrading its database.
    UpgradeBegan { generation: u64 },
    /// The server of `generation` says it has upgraded its database.
    UpgradeEnded { generation: u64 },
}

/// What to do, in order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Action {
    /// Run a server, then report [`Event::Spawned`] or [`Event::SpawnFailed`].
    Spawn { generation: u64 },
    /// Wait for the server of `generation` to answer and make the core, unless it is
    /// made already or the app makes it elsewhere; report [`Event::CoreMade`] or
    /// [`Event::CoreFailed`]. Give up without a report once that server has exited.
    MakeCore { generation: u64 },
    /// Keep for Copy Details that the server was not ready in time.
    NoAnswer,
    /// Tell the server to stop: SIGTERM, or on Windows closing its standard input.
    Terminate,
    /// Kill the server.
    Kill,
    /// Report the event after the time.
    After(Duration, Event),
    /// Quit the app.
    Exit,
    /// Show this state.
    Draw(LibraryState),
}

/// The server, as far as the supervisor knows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Child {
    None,
    /// Asked for and not yet reported.
    Spawning,
    Running {
        core_made: bool,
    },
    /// The server of `generation`, told to stop because its core could not be made.
    /// `then_start` once Try Again has been chosen meanwhile: the fresh start runs when
    /// it has exited.
    Stopping {
        generation: u64,
        then_start: bool,
    },
}

/// The bundled server's supervisor.
#[derive(Debug)]
pub struct Supervisor {
    state: LibraryState,
    child: Child,
    /// Counts the starts; names the server each one runs.
    generation: u64,
    /// Exits in a row since the server last ran a minute, or since a fresh start.
    in_a_row: u32,
    /// Whether this start follows an exit, rather than being the first, Try Again or
    /// Start Again.
    restarting: bool,
    /// Whether [`Action::Exit`] has been answered.
    exited: bool,
    /// Counts the waits for a server to answer; names the present one, so that the
    /// deadline of an earlier one does nothing.
    wait: u32,
}

impl Default for Supervisor {
    fn default() -> Self {
        Supervisor::new()
    }
}

impl Supervisor {
    /// A supervisor that has not started anything.
    pub fn new() -> Supervisor {
        Supervisor {
            state: LibraryState::Starting { shown: false },
            child: Child::None,
            generation: 0,
            in_a_row: 0,
            restarting: false,
            exited: false,
            wait: 0,
        }
    }

    pub fn state(&self) -> &LibraryState {
        &self.state
    }

    /// The first start, or a fresh one: the count of exits in a row is zero.
    pub fn start(&mut self) -> Vec<Action> {
        self.in_a_row = 0;
        self.restarting = false;
        self.spawn()
    }

    /// What to do now that `event` has happened.
    pub fn handle(&mut self, event: Event) -> Vec<Action> {
        if self.exited {
            return Vec::new();
        }
        match event {
            Event::Spawned => self.spawned(),
            Event::SpawnFailed => self.ended(None),
            Event::CoreMade { generation } => self.core_made(generation),
            Event::CoreFailed { generation } => self.core_failed(generation),
            Event::Exited { code, ran_for } => {
                if ran_for >= RUN_THAT_RESETS {
                    self.in_a_row = 0;
                }
                self.ended(code)
            }
            Event::OneSecondPassed { generation } => {
                if generation == self.generation
                    && self.state == (LibraryState::Starting { shown: false })
                {
                    self.draw(LibraryState::Starting { shown: true })
                } else {
                    Vec::new()
                }
            }
            Event::TryAgain => match (&self.state, self.child) {
                (LibraryState::CouldNotStart(_) | LibraryState::Stopped, Child::None) => {
                    self.start()
                }
                (
                    LibraryState::CouldNotStart(_),
                    Child::Stopping {
                        generation,
                        then_start: false,
                    },
                ) => self.start_once_stopped(generation),
                _ => Vec::new(),
            },
            Event::Quit => self.quit(),
            Event::QuitDeadline => {
                if self.state == LibraryState::Quitting {
                    self.exited = true;
                    vec![Action::Kill, Action::Exit]
                } else {
                    Vec::new()
                }
            }
            Event::AnswerDeadline { generation, wait } => self.answer_deadline(generation, wait),
            // No time limit runs while the database is upgraded.
            Event::UpgradeBegan { generation } => {
                self.new_wait(generation);
                Vec::new()
            }
            Event::UpgradeEnded { generation } => match self.new_wait(generation) {
                Some(deadline) => vec![deadline],
                None => Vec::new(),
            },
            Event::StopDeadline { generation } => match self.child {
                Child::Stopping { generation: of, .. } if of == generation => {
                    vec![Action::Kill]
                }
                _ => Vec::new(),
            },
        }
    }

    fn spawn(&mut self) -> Vec<Action> {
        self.generation += 1;
        self.child = Child::Spawning;
        let generation = self.generation;
        let mut actions = vec![
            Action::Spawn { generation },
            Action::After(ONE_SECOND, Event::OneSecondPassed { generation }),
        ];
        // A starting page on screen stays there.
        let shown = self.state == (LibraryState::Starting { shown: true });
        actions.extend(self.draw(LibraryState::Starting { shown }));
        actions
    }

    /// Try Again while the server of `stopping` stops: a fresh start, drawn as starting
    /// now, whose server runs once that one has exited.
    fn start_once_stopped(&mut self, stopping: u64) -> Vec<Action> {
        self.in_a_row = 0;
        self.restarting = false;
        self.generation += 1;
        self.child = Child::Stopping {
            generation: stopping,
            then_start: true,
        };
        let mut actions = vec![Action::After(
            ONE_SECOND,
            Event::OneSecondPassed {
                generation: self.generation,
            },
        )];
        actions.extend(self.draw(LibraryState::Starting { shown: false }));
        actions
    }

    fn spawned(&mut self) -> Vec<Action> {
        if self.child != Child::Spawning {
            return Vec::new();
        }
        self.child = Child::Running { core_made: false };
        if self.state == LibraryState::Quitting {
            // Quit came while it was being run.
            return vec![Action::Terminate];
        }
        let generation = self.generation;
        self.wait += 1;
        vec![Action::MakeCore { generation }, self.deadline(generation)]
    }

    /// The deadline of the present wait for the server of `generation`.
    fn deadline(&self, generation: u64) -> Action {
        let wait = self.wait;
        Action::After(ANSWER_DEADLINE, Event::AnswerDeadline { generation, wait })
    }

    /// Begins another wait if the server of `generation` is running and waited for, which
    /// ends the deadline of the one before. The deadline the new wait may be given.
    fn new_wait(&mut self, generation: u64) -> Option<Action> {
        if generation != self.generation
            || self.child != (Child::Running { core_made: false })
            || self.state == LibraryState::Quitting
        {
            return None;
        }
        self.wait += 1;
        Some(self.deadline(generation))
    }

    fn core_made(&mut self, generation: u64) -> Vec<Action> {
        if generation != self.generation || self.state == LibraryState::Quitting {
            return Vec::new();
        }
        let Child::Running { .. } = self.child else {
            return Vec::new();
        };
        self.child = Child::Running { core_made: true };
        self.draw(LibraryState::Ready)
    }

    fn core_failed(&mut self, generation: u64) -> Vec<Action> {
        if generation != self.generation || self.state == LibraryState::Quitting {
            return Vec::new();
        }
        let Child::Running { .. } = self.child else {
            return Vec::new();
        };
        self.child = Child::Stopping {
            generation,
            then_start: false,
        };
        let mut actions = vec![
            Action::Terminate,
            Action::After(QUIT_DEADLINE, Event::StopDeadline { generation }),
        ];
        actions.extend(self.draw(LibraryState::CouldNotStart(Failure::Other)));
        actions
    }

    /// A server that has not answered in time could not start, as one whose core
    /// could not be made.
    fn answer_deadline(&mut self, generation: u64, wait: u32) -> Vec<Action> {
        if wait != self.wait || self.child != (Child::Running { core_made: false }) {
            return Vec::new();
        }
        // Empty for an earlier server's deadline, and while quitting.
        let failed = self.core_failed(generation);
        if failed.is_empty() {
            return failed;
        }
        [Action::NoAnswer].into_iter().chain(failed).collect()
    }

    /// The server is gone: it exited with `code`, or never ran.
    fn ended(&mut self, code: Option<i32>) -> Vec<Action> {
        let child = std::mem::replace(&mut self.child, Child::None);
        if self.state == LibraryState::Quitting {
            self.exited = true;
            return vec![Action::Exit];
        }
        let reason = code.and_then(ServeFailure::from_code);
        let answered = child == Child::Running { core_made: true };
        match child {
            Child::None
            | Child::Stopping {
                then_start: false, ..
            } => Vec::new(),
            Child::Stopping {
                then_start: true, ..
            } => {
                self.child = Child::Spawning;
                vec![Action::Spawn {
                    generation: self.generation,
                }]
            }
            _ if !self.restarting && !answered => self.draw(LibraryState::CouldNotStart(
                reason.map_or(Failure::Other, Failure::Serve),
            )),
            Child::Spawning | Child::Running { .. } => {
                self.in_a_row += 1;
                if self.in_a_row > RESTARTS {
                    self.draw(LibraryState::Stopped)
                } else {
                    self.restarting = true;
                    self.spawn()
                }
            }
        }
    }

    fn quit(&mut self) -> Vec<Action> {
        if self.state == LibraryState::Quitting {
            return Vec::new();
        }
        match self.child {
            Child::None => {
                self.exited = true;
                vec![Action::Exit]
            }
            child => {
                let mut actions = Vec::new();
                // A server still being run is told once it runs.
                if child != Child::Spawning {
                    actions.push(Action::Terminate);
                }
                actions.push(Action::After(QUIT_DEADLINE, Event::QuitDeadline));
                actions.extend(self.draw(LibraryState::Quitting));
                actions
            }
        }
    }

    fn draw(&mut self, state: LibraryState) -> Vec<Action> {
        if self.state == state {
            return Vec::new();
        }
        self.state = state.clone();
        vec![Action::Draw(state)]
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use hoard_api::serve::ServeFailure;

    use super::*;

    const BRIEF: Duration = Duration::from_secs(5);

    /// A supervisor through its first start, and the generation it spawned.
    fn started() -> (Supervisor, u64) {
        let mut supervisor = Supervisor::new();
        let actions = supervisor.start();
        let generation = spawned(&actions).expect("the first start spawns");
        assert_eq!(supervisor.handle(Event::Spawned), waiting(generation, 1));
        (supervisor, generation)
    }

    /// What a server that runs is answered with.
    fn waiting(generation: u64, wait: u32) -> Vec<Action> {
        vec![
            Action::MakeCore { generation },
            answer_deadline(generation, wait),
        ]
    }

    /// The deadline of the `wait`th wait for an answer, the server's of `generation`.
    fn answer_deadline(generation: u64, wait: u32) -> Action {
        Action::After(ANSWER_DEADLINE, deadline(generation, wait))
    }

    fn deadline(generation: u64, wait: u32) -> Event {
        Event::AnswerDeadline { generation, wait }
    }

    /// A supervisor whose server answered and whose core is made.
    fn ready() -> (Supervisor, u64) {
        let (mut supervisor, generation) = started();
        supervisor.handle(Event::CoreMade { generation });
        assert_eq!(*supervisor.state(), LibraryState::Ready);
        (supervisor, generation)
    }

    fn spawned(actions: &[Action]) -> Option<u64> {
        actions.iter().find_map(|action| match action {
            Action::Spawn { generation } => Some(*generation),
            _ => None,
        })
    }

    fn exited(code: Option<i32>, ran_for: Duration) -> Event {
        Event::Exited { code, ran_for }
    }

    /// Lets the server exit `times` times in a row, each after `ran_for`, starting it
    /// again each time it is started again. The actions of the last exit.
    fn exit_in_a_row(supervisor: &mut Supervisor, times: u32, ran_for: Duration) -> Vec<Action> {
        let mut last = Vec::new();
        for _ in 0..times {
            last = supervisor.handle(exited(Some(1), ran_for));
            if spawned(&last).is_some() {
                supervisor.handle(Event::Spawned);
            }
        }
        last
    }

    #[test]
    fn the_first_start_spawns_and_waits_a_second_before_showing_the_page() {
        let mut supervisor = Supervisor::new();
        let actions = supervisor.start();
        let generation = spawned(&actions).unwrap();
        assert!(actions.contains(&Action::After(
            ONE_SECOND,
            Event::OneSecondPassed { generation }
        )));
        assert_eq!(*supervisor.state(), LibraryState::Starting { shown: false });
    }

    #[test]
    fn the_starting_page_shows_once_a_second_has_passed() {
        let (mut supervisor, generation) = started();
        let actions = supervisor.handle(Event::OneSecondPassed { generation });
        assert_eq!(
            actions,
            vec![Action::Draw(LibraryState::Starting { shown: true })]
        );
    }

    #[test]
    fn a_start_that_finishes_within_the_second_never_shows_the_page() {
        let (mut supervisor, generation) = ready();
        assert!(
            supervisor
                .handle(Event::OneSecondPassed { generation })
                .is_empty()
        );
        assert_eq!(*supervisor.state(), LibraryState::Ready);
    }

    #[test]
    fn the_second_of_an_earlier_start_does_not_show_the_page() {
        let (mut supervisor, first) = ready();
        let actions = supervisor.handle(exited(Some(1), BRIEF));
        let second = spawned(&actions).unwrap();
        assert_ne!(first, second);
        supervisor.handle(Event::Spawned);
        assert!(
            supervisor
                .handle(Event::OneSecondPassed { generation: first })
                .is_empty()
        );
        assert_eq!(*supervisor.state(), LibraryState::Starting { shown: false });
    }

    #[test]
    fn the_core_made_is_ready() {
        let (mut supervisor, generation) = started();
        assert_eq!(
            supervisor.handle(Event::CoreMade { generation }),
            vec![Action::Draw(LibraryState::Ready)]
        );
    }

    #[test]
    fn a_first_start_that_exits_before_the_core_is_made_could_not_start_with_its_reason() {
        for (code, failure) in [
            (Some(3), Failure::Serve(ServeFailure::InUse)),
            (Some(4), Failure::Serve(ServeFailure::NotWritable)),
            (Some(5), Failure::Serve(ServeFailure::NewerLibrary)),
            (Some(1), Failure::Other),
            (Some(0), Failure::Other),
            (None, Failure::Other),
        ] {
            let (mut supervisor, _) = started();
            let actions = supervisor.handle(exited(code, BRIEF));
            assert_eq!(
                actions,
                vec![Action::Draw(LibraryState::CouldNotStart(failure))],
                "{code:?}"
            );
        }
    }

    #[test]
    fn a_first_start_that_cannot_spawn_could_not_start() {
        let mut supervisor = Supervisor::new();
        supervisor.start();
        assert_eq!(
            supervisor.handle(Event::SpawnFailed),
            vec![Action::Draw(LibraryState::CouldNotStart(Failure::Other))]
        );
    }

    #[test]
    fn a_core_that_cannot_be_made_could_not_start_and_stops_the_server() {
        let (mut supervisor, generation) = started();
        let actions = supervisor.handle(Event::CoreFailed { generation });
        assert_eq!(
            actions,
            vec![
                Action::Terminate,
                Action::After(QUIT_DEADLINE, Event::StopDeadline { generation }),
                Action::Draw(LibraryState::CouldNotStart(Failure::Other)),
            ]
        );
        // Try Again once that server has gone starts at once.
        assert!(supervisor.handle(exited(Some(0), BRIEF)).is_empty());
        assert!(spawned(&supervisor.handle(Event::TryAgain)).is_some());
    }

    #[test]
    fn try_again_while_a_server_for_a_failed_core_stops_starts_afresh_once_it_has() {
        let (mut supervisor, failed) = started();
        supervisor.handle(Event::CoreFailed { generation: failed });
        // Drawn as starting from the click; nothing is run while that server stops.
        let actions = supervisor.handle(Event::TryAgain);
        assert!(spawned(&actions).is_none(), "{actions:?}");
        let generation = actions
            .iter()
            .find_map(|action| match action {
                Action::After(ONE_SECOND, Event::OneSecondPassed { generation }) => {
                    Some(*generation)
                }
                _ => None,
            })
            .expect("the starting page's second");
        assert!(actions.contains(&Action::Draw(LibraryState::Starting { shown: false })));
        // A second click changes nothing.
        assert!(supervisor.handle(Event::TryAgain).is_empty());
        assert_eq!(
            supervisor.handle(Event::OneSecondPassed { generation }),
            vec![Action::Draw(LibraryState::Starting { shown: true })]
        );
        // That server's deadline still kills it.
        assert_eq!(
            supervisor.handle(Event::StopDeadline { generation: failed }),
            vec![Action::Kill]
        );
        // Its exit starts the new one.
        assert_eq!(
            supervisor.handle(exited(None, BRIEF)),
            vec![Action::Spawn { generation }]
        );
        assert_eq!(supervisor.handle(Event::Spawned), waiting(generation, 2));
        // A fresh start: an exit before the core is made could not start.
        assert_eq!(
            supervisor.handle(exited(Some(3), BRIEF)),
            vec![Action::Draw(LibraryState::CouldNotStart(Failure::Serve(
                ServeFailure::InUse
            )))]
        );
    }

    #[test]
    fn quit_while_try_again_waits_for_a_stopping_server_exits_once_it_has() {
        let (mut supervisor, generation) = started();
        supervisor.handle(Event::CoreFailed { generation });
        supervisor.handle(Event::TryAgain);
        let actions = supervisor.handle(Event::Quit);
        assert!(actions.contains(&Action::Terminate), "{actions:?}");
        assert_eq!(
            supervisor.handle(exited(Some(0), BRIEF)),
            vec![Action::Exit]
        );
    }

    #[test]
    fn a_server_that_will_not_stop_for_a_failed_core_is_killed() {
        let (mut supervisor, generation) = started();
        supervisor.handle(Event::CoreFailed { generation });
        assert_eq!(
            supervisor.handle(Event::StopDeadline { generation }),
            vec![Action::Kill]
        );
    }

    /// What a server that did not answer in time is answered with.
    fn no_answer(generation: u64) -> Vec<Action> {
        vec![
            Action::NoAnswer,
            Action::Terminate,
            Action::After(QUIT_DEADLINE, Event::StopDeadline { generation }),
            Action::Draw(LibraryState::CouldNotStart(Failure::Other)),
        ]
    }

    #[test]
    fn a_server_that_has_not_answered_at_its_deadline_is_stopped_and_could_not_start() {
        let (mut supervisor, generation) = started();
        assert_eq!(
            supervisor.handle(deadline(generation, 1)),
            no_answer(generation)
        );
        assert_eq!(
            supervisor.handle(Event::StopDeadline { generation }),
            vec![Action::Kill]
        );
        // Its answer coming late changes nothing.
        assert!(supervisor.handle(Event::CoreMade { generation }).is_empty());
        assert!(supervisor.handle(exited(None, BRIEF)).is_empty());
        assert!(spawned(&supervisor.handle(Event::TryAgain)).is_some());
    }

    #[test]
    fn a_restarted_server_that_does_not_answer_could_not_start() {
        let (mut supervisor, _) = ready();
        let generation = spawned(&supervisor.handle(exited(Some(1), BRIEF))).unwrap();
        assert_eq!(supervisor.handle(Event::Spawned), waiting(generation, 2));
        assert_eq!(
            supervisor.handle(deadline(generation, 2)),
            no_answer(generation)
        );
        // Its exit is not one in a row: nothing is started again.
        assert!(supervisor.handle(exited(Some(0), BRIEF)).is_empty());
    }

    #[test]
    fn a_server_that_answered_is_not_touched_by_its_deadline() {
        let (mut supervisor, generation) = ready();
        assert!(supervisor.handle(deadline(generation, 1)).is_empty());
        assert_eq!(*supervisor.state(), LibraryState::Ready);
    }

    #[test]
    fn the_deadline_of_an_earlier_server_is_ignored() {
        let (mut supervisor, first) = started();
        supervisor.handle(exited(Some(3), BRIEF));
        supervisor.handle(Event::TryAgain);
        supervisor.handle(Event::Spawned);
        assert!(supervisor.handle(deadline(first, 1)).is_empty());
        assert_eq!(*supervisor.state(), LibraryState::Starting { shown: false });
    }

    #[test]
    fn the_deadline_is_ignored_while_quitting() {
        let (mut supervisor, generation) = started();
        supervisor.handle(Event::Quit);
        assert!(supervisor.handle(deadline(generation, 1)).is_empty());
        assert_eq!(*supervisor.state(), LibraryState::Quitting);
    }

    #[test]
    fn a_server_upgrading_its_database_has_no_deadline_until_it_has_finished() {
        let (mut supervisor, generation) = started();
        assert!(
            supervisor
                .handle(Event::UpgradeBegan { generation })
                .is_empty()
        );
        // The deadline of the wait before it does nothing.
        assert!(supervisor.handle(deadline(generation, 1)).is_empty());
        assert_eq!(*supervisor.state(), LibraryState::Starting { shown: false });
        // Five minutes run anew once it has finished.
        assert_eq!(
            supervisor.handle(Event::UpgradeEnded { generation }),
            vec![answer_deadline(generation, 3)]
        );
        // Neither earlier wait's deadline counts.
        assert!(supervisor.handle(deadline(generation, 1)).is_empty());
        assert!(supervisor.handle(deadline(generation, 2)).is_empty());
        assert_eq!(
            supervisor.handle(deadline(generation, 3)),
            no_answer(generation)
        );
    }

    #[test]
    fn an_upgrade_of_another_server_or_of_one_that_answered_changes_nothing() {
        let (mut supervisor, generation) = started();
        for event in [
            Event::UpgradeBegan {
                generation: generation + 1,
            },
            Event::UpgradeEnded {
                generation: generation + 1,
            },
        ] {
            assert!(supervisor.handle(event).is_empty());
        }
        // The first wait's deadline still counts.
        assert_eq!(
            supervisor.handle(deadline(generation, 1)),
            no_answer(generation)
        );
        // Told to stop: nothing is waited for.
        assert!(
            supervisor
                .handle(Event::UpgradeEnded { generation })
                .is_empty()
        );

        let (mut supervisor, generation) = ready();
        for event in [
            Event::UpgradeBegan { generation },
            Event::UpgradeEnded { generation },
        ] {
            assert!(supervisor.handle(event).is_empty());
        }

        let (mut supervisor, generation) = started();
        supervisor.handle(Event::Quit);
        for event in [
            Event::UpgradeBegan { generation },
            Event::UpgradeEnded { generation },
        ] {
            assert!(supervisor.handle(event).is_empty());
        }
        // The server still has only its time to stop.
        assert_eq!(*supervisor.state(), LibraryState::Quitting);
        assert_eq!(
            supervisor.handle(Event::QuitDeadline),
            vec![Action::Kill, Action::Exit]
        );
    }

    #[test]
    fn a_starting_page_on_screen_stays_when_the_server_is_started_again() {
        let (mut supervisor, _) = ready();
        let generation = spawned(&supervisor.handle(exited(Some(1), BRIEF))).unwrap();
        supervisor.handle(Event::Spawned);
        supervisor.handle(Event::OneSecondPassed { generation });
        assert_eq!(*supervisor.state(), LibraryState::Starting { shown: true });
        let actions = supervisor.handle(exited(Some(1), BRIEF));
        assert!(spawned(&actions).is_some(), "{actions:?}");
        assert!(
            !actions
                .iter()
                .any(|action| matches!(action, Action::Draw(_))),
            "{actions:?}"
        );
        assert_eq!(*supervisor.state(), LibraryState::Starting { shown: true });
    }

    #[test]
    fn a_core_result_for_an_earlier_server_is_ignored() {
        let (mut supervisor, generation) = started();
        supervisor.handle(exited(Some(3), BRIEF));
        assert!(supervisor.handle(Event::CoreMade { generation }).is_empty());
        assert!(
            supervisor
                .handle(Event::CoreFailed { generation })
                .is_empty()
        );
        assert_eq!(
            *supervisor.state(),
            LibraryState::CouldNotStart(Failure::Serve(ServeFailure::InUse))
        );
    }

    #[test]
    fn an_exit_after_the_core_was_made_starts_the_server_again() {
        let (mut supervisor, _) = ready();
        let actions = supervisor.handle(exited(None, BRIEF));
        let generation = spawned(&actions).expect("started again");
        assert!(actions.contains(&Action::Draw(LibraryState::Starting { shown: false })));
        assert!(actions.contains(&Action::After(
            ONE_SECOND,
            Event::OneSecondPassed { generation }
        )));
        assert_eq!(supervisor.handle(Event::Spawned), waiting(generation, 2));
        assert_eq!(
            supervisor.handle(Event::CoreMade { generation }),
            vec![Action::Draw(LibraryState::Ready)]
        );
    }

    #[test]
    fn the_fourth_exit_in_a_row_is_stopped() {
        let (mut supervisor, _) = ready();
        let third = exit_in_a_row(&mut supervisor, 3, BRIEF);
        assert!(spawned(&third).is_some(), "the third exit starts it again");
        let fourth = exit_in_a_row(&mut supervisor, 1, BRIEF);
        assert_eq!(fourth, vec![Action::Draw(LibraryState::Stopped)]);
    }

    #[test]
    fn exits_during_a_restart_count_in_the_row_whatever_their_status() {
        // The restarted servers exit before they answer, as one that cannot start would.
        let (mut supervisor, _) = ready();
        supervisor.handle(exited(Some(1), BRIEF));
        supervisor.handle(Event::Spawned);
        let actions = supervisor.handle(exited(Some(3), BRIEF));
        assert!(spawned(&actions).is_some(), "{actions:?}");
        supervisor.handle(Event::Spawned);
        assert!(spawned(&supervisor.handle(exited(Some(4), BRIEF))).is_some());
        supervisor.handle(Event::Spawned);
        assert_eq!(
            supervisor.handle(exited(Some(5), BRIEF)),
            vec![Action::Draw(LibraryState::Stopped)]
        );
    }

    #[test]
    fn a_spawn_that_fails_during_a_restart_counts_in_the_row() {
        let (mut supervisor, _) = ready();
        supervisor.handle(exited(Some(1), BRIEF));
        assert!(spawned(&supervisor.handle(Event::SpawnFailed)).is_some());
        assert!(spawned(&supervisor.handle(Event::SpawnFailed)).is_some());
        assert_eq!(
            supervisor.handle(Event::SpawnFailed),
            vec![Action::Draw(LibraryState::Stopped)]
        );
    }

    #[test]
    fn a_run_of_a_minute_resets_the_count() {
        let (mut supervisor, _) = ready();
        exit_in_a_row(&mut supervisor, 3, BRIEF);
        let actions = exit_in_a_row(&mut supervisor, 1, RUN_THAT_RESETS);
        assert!(spawned(&actions).is_some(), "{actions:?}");
        // It counts afresh from that exit: two more, then the fourth stops.
        assert!(spawned(&exit_in_a_row(&mut supervisor, 2, BRIEF)).is_some());
        assert_eq!(
            exit_in_a_row(&mut supervisor, 1, BRIEF),
            vec![Action::Draw(LibraryState::Stopped)]
        );
    }

    #[test]
    fn start_again_starts_afresh_with_the_count_at_zero() {
        let (mut supervisor, _) = ready();
        exit_in_a_row(&mut supervisor, 4, BRIEF);
        assert_eq!(*supervisor.state(), LibraryState::Stopped);
        let actions = supervisor.handle(Event::TryAgain);
        let generation = spawned(&actions).expect("Start Again spawns");
        assert!(actions.contains(&Action::Draw(LibraryState::Starting { shown: false })));
        supervisor.handle(Event::Spawned);
        supervisor.handle(Event::CoreMade { generation });
        assert!(spawned(&exit_in_a_row(&mut supervisor, 3, BRIEF)).is_some());
        assert_eq!(
            exit_in_a_row(&mut supervisor, 1, BRIEF),
            vec![Action::Draw(LibraryState::Stopped)]
        );
    }

    #[test]
    fn try_again_starts_afresh_so_an_exit_before_the_core_could_not_start() {
        let (mut supervisor, _) = started();
        supervisor.handle(exited(Some(3), BRIEF));
        assert!(spawned(&supervisor.handle(Event::TryAgain)).is_some());
        supervisor.handle(Event::Spawned);
        assert_eq!(
            supervisor.handle(exited(Some(4), BRIEF)),
            vec![Action::Draw(LibraryState::CouldNotStart(Failure::Serve(
                ServeFailure::NotWritable
            )))]
        );
    }

    #[test]
    fn start_again_after_stopped_is_a_fresh_start_too() {
        let (mut supervisor, _) = ready();
        exit_in_a_row(&mut supervisor, 4, BRIEF);
        supervisor.handle(Event::TryAgain);
        supervisor.handle(Event::Spawned);
        assert_eq!(
            supervisor.handle(exited(Some(3), BRIEF)),
            vec![Action::Draw(LibraryState::CouldNotStart(Failure::Serve(
                ServeFailure::InUse
            )))]
        );
    }

    #[test]
    fn try_again_is_ignored_while_a_server_runs() {
        let (mut supervisor, _) = started();
        assert!(supervisor.handle(Event::TryAgain).is_empty());
        let (mut supervisor, _) = ready();
        assert!(supervisor.handle(Event::TryAgain).is_empty());
    }

    #[test]
    fn quit_with_a_server_running_terminates_it_and_exits_once_it_has() {
        let (mut supervisor, _) = ready();
        assert_eq!(
            supervisor.handle(Event::Quit),
            vec![
                Action::Terminate,
                Action::After(QUIT_DEADLINE, Event::QuitDeadline),
                Action::Draw(LibraryState::Quitting),
            ]
        );
        // Its exit while quitting is not a failure: nothing is started again.
        assert_eq!(
            supervisor.handle(exited(Some(0), BRIEF)),
            vec![Action::Exit]
        );
        assert!(supervisor.handle(Event::QuitDeadline).is_empty());
    }

    #[test]
    fn a_server_that_will_not_stop_is_killed_at_the_deadline_and_the_app_exits() {
        let (mut supervisor, _) = ready();
        supervisor.handle(Event::Quit);
        assert_eq!(
            supervisor.handle(Event::QuitDeadline),
            vec![Action::Kill, Action::Exit]
        );
        assert!(supervisor.handle(exited(None, BRIEF)).is_empty());
    }

    #[test]
    fn quit_while_starting_terminates_the_server_being_started() {
        let (mut supervisor, generation) = started();
        let actions = supervisor.handle(Event::Quit);
        assert!(actions.contains(&Action::Terminate), "{actions:?}");
        assert!(supervisor.handle(Event::CoreMade { generation }).is_empty());
        assert!(
            supervisor
                .handle(Event::OneSecondPassed { generation })
                .is_empty()
        );
        assert_eq!(supervisor.handle(exited(None, BRIEF)), vec![Action::Exit]);
    }

    #[test]
    fn quit_with_no_server_exits_at_once() {
        let (mut supervisor, _) = started();
        supervisor.handle(exited(Some(3), BRIEF));
        assert_eq!(supervisor.handle(Event::Quit), vec![Action::Exit]);
        let (mut supervisor, _) = ready();
        exit_in_a_row(&mut supervisor, 4, BRIEF);
        assert_eq!(supervisor.handle(Event::Quit), vec![Action::Exit]);
    }

    #[test]
    fn quit_while_a_server_is_stopped_for_a_failed_core_waits_for_it() {
        let (mut supervisor, generation) = started();
        supervisor.handle(Event::CoreFailed { generation });
        let actions = supervisor.handle(Event::Quit);
        assert!(actions.contains(&Action::After(QUIT_DEADLINE, Event::QuitDeadline)));
        assert_eq!(
            supervisor.handle(exited(Some(0), BRIEF)),
            vec![Action::Exit]
        );
    }

    #[test]
    fn a_second_quit_does_nothing_more() {
        let (mut supervisor, _) = ready();
        supervisor.handle(Event::Quit);
        assert!(supervisor.handle(Event::Quit).is_empty());
        assert!(supervisor.handle(Event::TryAgain).is_empty());
    }
}
