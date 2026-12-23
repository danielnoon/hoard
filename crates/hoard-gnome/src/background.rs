//! The rules of background running, without GTK (docs/design/gnome.md, Background
//! permission; docs/design/gnome-screens.md, Preferences).

use hoard_core::upload_queue::UploadListState;

use crate::portal::System;
use crate::profile::Profile;
use crate::progress;
use crate::settings::Background;
use crate::strings;
use crate::supervisor::LibraryState;

/// What the system last said about background running. Its requests are numbered, so
/// that one answered or given up on late does not undo a later one's answer.
pub struct Heard {
    system: System,
    asked: u64,
}

impl Heard {
    pub fn new(initial: System) -> Heard {
        Heard {
            system: initial,
            asked: 0,
        }
    }

    /// A request is being made: the number its answer is given with.
    pub fn ask(&mut self) -> u64 {
        self.asked += 1;
        self.asked
    }

    /// Keeps `system`, the answer to request `number`, if that is the latest one; whether
    /// it did.
    pub fn answered(&mut self, number: u64, system: System) -> bool {
        let latest = number == self.asked;
        if latest {
            self.system = system;
        }
        latest
    }

    pub fn system(&self) -> System {
        self.system
    }
}

/// The line given to Background Apps.
#[derive(Default)]
pub struct StatusLine {
    /// The last one asked for, unless the portal refused it.
    line: Option<String>,
    asked: u64,
}

impl StatusLine {
    /// The number to give `line` with, or none if it is the last one asked for. It counts
    /// as given from now, so that a line asked before the portal answered is compared
    /// with this one.
    pub fn ask(&mut self, line: &str) -> Option<u64> {
        if self.line.as_deref() == Some(line) {
            return None;
        }
        self.line = Some(line.to_owned());
        self.asked += 1;
        Some(self.asked)
    }

    /// The portal did not take the line of `number`: it is forgotten, so that the next
    /// change tries again, unless another was asked meanwhile.
    pub fn refused(&mut self, number: u64) {
        if number == self.asked {
            self.line = None;
        }
    }
}

/// What closing the window does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Close {
    /// Hide the window and keep the library running.
    Hide,
    /// Stop the library and quit.
    Quit,
}

/// What the system is taken to say before the portal has answered: nothing for the app,
/// a refusal for the dev profile, which never asks.
pub fn initial(profile: Profile) -> System {
    if profile.background() {
        System::NoPortal
    } else {
        System::Refused
    }
}

/// Whether Hoard may stay without a window: Run in Background is on and the system does
/// not refuse it; with no portal to answer it counts as allowed.
pub fn may_stay(run: bool, system: &System) -> bool {
    run && matches!(system, System::Allowed { .. } | System::NoPortal)
}

/// Closing quits when the library is stopped or could not start, since nothing runs that
/// is worth keeping; otherwise it hides when Hoard [`may_stay`].
pub fn on_close(run: bool, system: &System, library: &LibraryState) -> Close {
    match library {
        LibraryState::Stopped | LibraryState::CouldNotStart(_) => Close::Quit,
        _ if may_stay(run, system) => Close::Hide,
        _ => Close::Quit,
    }
}

/// Whether the answer to a request made when Start at Login was flipped to `on` turns
/// it off: it was switched on, is still stored on, and the portal did not set up
/// autostart.
pub fn turn_login_off(on: bool, stored: bool, system: &System) -> bool {
    on && stored && *system != (System::Allowed { autostart: true })
}

/// One switch of Preferences.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Switch {
    pub active: bool,
    pub sensitive: bool,
}

/// What Preferences' two switches and the note under them show.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Switches {
    pub run: Switch,
    pub at_login: Switch,
    /// Whether the note that the system refuses background running is shown.
    pub refused_note: bool,
}

/// The switches for the stored `settings` and what the system `system` says. A refusal
/// does not change what is stored. The dev profile never runs in the background: both
/// are off and insensitive, with no note.
pub fn switches(profile: Profile, settings: Background, system: &System) -> Switches {
    let off = Switch {
        active: false,
        sensitive: false,
    };
    if !profile.background() {
        return Switches {
            run: off,
            at_login: off,
            refused_note: false,
        };
    }
    match system {
        System::Refused => Switches {
            run: off,
            at_login: off,
            refused_note: true,
        },
        System::NoPortal => Switches {
            run: Switch {
                active: settings.run,
                sensitive: true,
            },
            at_login: off,
            refused_note: false,
        },
        System::Allowed { .. } => Switches {
            run: Switch {
                active: settings.run,
                sensitive: true,
            },
            at_login: Switch {
                active: settings.at_login,
                sensitive: settings.run,
            },
            refused_note: false,
        },
    }
}

/// The line Background Apps shows while Hoard has no window: that the library is stopped
/// or starting, else the files being added while there are any, else whether the library
/// is shared. None while quitting, when there is nothing left to say.
pub fn status_line(
    library: &LibraryState,
    shared: bool,
    uploads: Option<&UploadListState>,
) -> Option<String> {
    let line = match library {
        LibraryState::Quitting => return None,
        LibraryState::Stopped | LibraryState::CouldNotStart(_) => {
            strings::background_library_stopped().to_owned()
        }
        LibraryState::Starting { .. } => strings::background_library_starting().to_owned(),
        LibraryState::Ready => {
            if let Some(line) = uploads.and_then(progress::background_line) {
                line
            } else if shared {
                strings::background_shared().to_owned()
            } else {
                strings::background_library_running().to_owned()
            }
        }
    };
    Some(line)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::supervisor::Failure;

    const ALLOWED: System = System::Allowed { autostart: false };

    fn stored(run: bool, at_login: bool) -> Background {
        Background { run, at_login }
    }

    const RUNNING: LibraryState = LibraryState::Ready;

    #[test]
    fn closing_hides_only_when_run_is_on_and_the_system_does_not_refuse() {
        let starting = LibraryState::Starting { shown: true };
        for library in [&RUNNING, &starting] {
            assert_eq!(on_close(true, &ALLOWED, library), Close::Hide);
            assert_eq!(on_close(true, &System::NoPortal, library), Close::Hide);
            assert_eq!(on_close(true, &System::Refused, library), Close::Quit);
            assert_eq!(on_close(false, &ALLOWED, library), Close::Quit);
            assert_eq!(on_close(false, &System::NoPortal, library), Close::Quit);
            assert_eq!(on_close(false, &System::Refused, library), Close::Quit);
        }
    }

    #[test]
    fn closing_quits_while_the_library_is_stopped_or_could_not_start() {
        for library in [
            LibraryState::Stopped,
            LibraryState::CouldNotStart(Failure::Other),
        ] {
            assert_eq!(on_close(true, &ALLOWED, &library), Close::Quit);
            assert_eq!(on_close(true, &System::NoPortal, &library), Close::Quit);
        }
    }

    #[test]
    fn a_library_that_fails_with_no_window_may_still_stay() {
        assert!(may_stay(true, &ALLOWED));
        assert!(may_stay(true, &System::NoPortal));
        assert!(!may_stay(true, &System::Refused));
        assert!(!may_stay(false, &ALLOWED));
    }

    #[test]
    fn refused_turns_both_switches_off_and_shows_the_note() {
        let shown = switches(Profile::App, stored(true, true), &System::Refused);
        let off = Switch {
            active: false,
            sensitive: false,
        };
        assert_eq!(
            (shown.run, shown.at_login, shown.refused_note),
            (off, off, true)
        );
    }

    #[test]
    fn with_no_portal_start_at_login_is_unavailable() {
        let shown = switches(Profile::App, stored(true, true), &System::NoPortal);
        assert_eq!(
            shown.run,
            Switch {
                active: true,
                sensitive: true
            }
        );
        assert_eq!(
            shown.at_login,
            Switch {
                active: false,
                sensitive: false
            }
        );
        assert!(!shown.refused_note);
        assert!(
            !switches(Profile::App, stored(false, false), &System::NoPortal)
                .run
                .active
        );
    }

    #[test]
    fn allowed_shows_both_as_set_and_login_needs_run() {
        let shown = switches(Profile::App, stored(true, true), &ALLOWED);
        assert_eq!(
            shown.run,
            Switch {
                active: true,
                sensitive: true
            }
        );
        assert_eq!(
            shown.at_login,
            Switch {
                active: true,
                sensitive: true
            }
        );
        assert!(!shown.refused_note);
        let shown = switches(Profile::App, stored(false, false), &ALLOWED);
        assert_eq!(
            shown.run,
            Switch {
                active: false,
                sensitive: true
            }
        );
        assert_eq!(
            shown.at_login,
            Switch {
                active: false,
                sensitive: false
            }
        );
    }

    #[test]
    fn start_at_login_is_turned_off_only_when_on_still_stored_and_not_granted() {
        let granted = System::Allowed { autostart: true };
        assert!(!turn_login_off(true, true, &granted));
        assert!(turn_login_off(
            true,
            true,
            &System::Allowed { autostart: false }
        ));
        assert!(turn_login_off(true, true, &System::Refused));
        assert!(turn_login_off(true, true, &System::NoPortal));
        // Switched off meanwhile, or the flip was to off: nothing to turn off.
        assert!(!turn_login_off(true, false, &System::Refused));
        assert!(!turn_login_off(false, true, &System::Refused));
    }

    #[test]
    fn the_status_line_says_the_library_runs_and_whether_it_is_shared() {
        assert_eq!(
            status_line(&RUNNING, false, None).as_deref(),
            Some("Library running")
        );
        assert_eq!(
            status_line(&RUNNING, true, None).as_deref(),
            Some("Shared on the network")
        );
    }

    #[test]
    fn the_status_line_says_how_many_files_are_being_added_while_there_are_any() {
        use hoard_core::upload_queue::{BatchProgress, UploadRow, UploadRowState};
        let state = |state, finished| UploadListState {
            rows: vec![UploadRow {
                id: 1,
                name: "a.png".into(),
                size: 1,
                state,
            }],
            batch: BatchProgress {
                files: 12,
                finished,
                ..BatchProgress::default()
            },
            busy: finished < 12,
        };
        let busy = state(UploadRowState::Waiting, 7);
        assert_eq!(
            status_line(&RUNNING, true, Some(&busy)).as_deref(),
            Some("Adding 5 files")
        );
        let idle = state(UploadRowState::Added { item: None }, 12);
        assert_eq!(
            status_line(&RUNNING, true, Some(&idle)).as_deref(),
            Some("Shared on the network")
        );
        assert_eq!(
            status_line(&RUNNING, false, Some(&idle)).as_deref(),
            Some("Library running")
        );
    }

    #[test]
    fn the_status_line_says_a_library_that_is_stopped_or_starting_first() {
        for library in [
            LibraryState::Stopped,
            LibraryState::CouldNotStart(Failure::Other),
        ] {
            assert_eq!(
                status_line(&library, true, None).as_deref(),
                Some("Library stopped")
            );
        }
        for shown in [false, true] {
            let library = LibraryState::Starting { shown };
            assert_eq!(
                status_line(&library, true, None).as_deref(),
                Some("Starting the library")
            );
        }
        assert_eq!(status_line(&LibraryState::Quitting, false, None), None);
    }

    #[test]
    fn the_dev_profile_has_both_switches_off_whatever_is_stored_or_said() {
        let off = Switch {
            active: false,
            sensitive: false,
        };
        for system in [System::Refused, System::NoPortal, ALLOWED] {
            for (run, login) in [(true, true), (true, false), (false, false)] {
                let shown = switches(Profile::Devel, stored(run, login), &system);
                assert_eq!(
                    (shown.run, shown.at_login, shown.refused_note),
                    (off, off, false)
                );
            }
        }
    }

    #[test]
    fn closing_in_the_dev_profile_quits_from_the_first_close() {
        for run in [true, false] {
            assert_eq!(
                on_close(run, &initial(Profile::Devel), &RUNNING),
                Close::Quit
            );
        }
        assert_eq!(
            on_close(true, &initial(Profile::App), &RUNNING),
            Close::Hide
        );
    }

    #[test]
    fn only_the_latest_request_has_its_answer_applied() {
        let mut heard = Heard::new(System::NoPortal);
        let first = heard.ask();
        let second = heard.ask();
        // An earlier one answers while the latest is out, and again after it.
        assert!(!heard.answered(first, System::Refused));
        assert_eq!(heard.system(), System::NoPortal);
        assert!(heard.answered(second, ALLOWED));
        assert!(!heard.answered(first, System::NoPortal));
        assert_eq!(heard.system(), ALLOWED);
    }

    #[test]
    fn a_line_is_asked_when_it_differs_from_the_last_one_asked() {
        let mut line = StatusLine::default();
        assert!(line.ask("a").is_some());
        assert_eq!(line.ask("a"), None);
        assert!(line.ask("b").is_some());
        // The portal has not answered for "b" yet: "a" again is still asked.
        assert!(line.ask("a").is_some());
    }

    #[test]
    fn a_refused_line_is_forgotten_unless_another_was_asked_meanwhile() {
        let mut line = StatusLine::default();
        let asked = line.ask("a").unwrap();
        line.refused(asked);
        assert!(line.ask("a").is_some());

        let first = line.ask("b").unwrap();
        line.ask("a").unwrap();
        line.refused(first);
        assert_eq!(line.ask("a"), None);
    }
}
