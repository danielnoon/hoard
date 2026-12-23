//! The rules and texts of sharing, without GTK (docs/design/gnome-screens.md, Share With
//! Other Devices).

use hoard_core::sharing::{CodeView, SharingFailure, SharingState};

use crate::strings;
use crate::supervisor::LibraryState;

/// The port the app's bundled server listens on when sharing is on: the server's
/// default, which the app does not change (issue #51).
const PORT: u16 = 4673;

/// Whole minutes left for a code that runs out at `expires_at_ms`, rounded up: never
/// below one while it has not run out, 0 once it has.
pub fn minutes_left(expires_at_ms: i64, now_ms: i64) -> u32 {
    let left = expires_at_ms.saturating_sub(now_ms);
    if left <= 0 {
        0
    } else {
        u32::try_from((left - 1) / 60_000 + 1).unwrap_or(u32::MAX)
    }
}

/// An address as it is shown and copied: without its scheme.
pub fn address_shown(base_url: &str) -> &str {
    base_url
        .strip_prefix("http://")
        .or_else(|| base_url.strip_prefix("https://"))
        .unwrap_or(base_url)
}

/// What Preferences' Share row says: Off, the first address, or On when none is known.
pub fn row_subtitle(on: bool, addresses: &[String]) -> String {
    match (on, addresses.first()) {
        (false, _) => strings::sharing_off().to_owned(),
        (true, Some(first)) => address_shown(first).to_owned(),
        (true, None) => strings::sharing_on().to_owned(),
    }
}

/// Why sharing could not be turned on.
pub fn failure_reason(failure: &SharingFailure) -> String {
    match failure {
        SharingFailure::PortInUse => strings::sharing_port_in_use(u64::from(PORT)),
        SharingFailure::Failed { .. } => strings::sharing_failed_other().to_owned(),
    }
}

/// What the dialog shows besides its texts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Layout {
    /// The switch is on, and the rest of the dialog is the on page.
    pub on: bool,
    /// The switch can be used: no change is under way.
    pub sensitive: bool,
    /// One Address row holds a spinner: a change to on is under way and no address is
    /// known yet.
    pub spinner_row: bool,
    /// One Address row for each address the server reported.
    pub addresses: bool,
}

/// The layout for the model's `on`, `changing` and whether it knows an address, and
/// what the person asked of the switch (`pending`) while the server has not answered.
/// A change the person did not ask for here (a reopen at start) that is under way while
/// off is a change to on.
pub fn layout(on: bool, changing: bool, has_address: bool, pending: Option<bool>) -> Layout {
    let busy = changing || pending.is_some();
    let on = pending.unwrap_or(on || changing);
    Layout {
        on,
        sensitive: !busy,
        spinner_row: on && busy && !has_address,
        addresses: on && has_address,
    }
}

/// What the card under Add a Device holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Card {
    Working,
    Ready,
    Failed,
}

/// The card for the model's `code` while sharing is `settled` on; `failed_here` is a
/// New Code that did not get its answer.
pub fn card(settled: bool, code: &CodeView, failed_here: bool) -> Card {
    match code {
        _ if !settled => Card::Working,
        _ if failed_here => Card::Failed,
        CodeView::Ready { .. } => Card::Ready,
        CodeView::Failed { .. } => Card::Failed,
        CodeView::None | CodeView::Making => Card::Working,
    }
}

/// The reason under "Couldn't make a code": the error of a New Code or Try Again that
/// failed, else the code's own, else that the library did not answer.
pub fn code_failure_reason(code: &CodeView, failed_here: Option<&str>) -> String {
    let detail = match code {
        CodeView::Failed { detail } => Some(detail.as_str()),
        _ => None,
    };
    failed_here
        .or(detail)
        .map(str::trim)
        .filter(|reason| !reason.is_empty())
        .unwrap_or(strings::code_failed_reason())
        .to_owned()
}

/// Whether the Share dialog may be open: not while the library is stopped or could not
/// start, and not while quitting. A restart, automatic or asked for, is a start.
pub fn available(library: &LibraryState) -> bool {
    matches!(library, LibraryState::Starting { .. } | LibraryState::Ready)
}

/// What the app knows of sharing, for Preferences, Background Apps and the dialog.
#[derive(Default)]
pub struct Known {
    /// Whether the library is ready: what is told while it is not is of a server that
    /// is gone.
    ready: bool,
    on: bool,
    addresses: Vec<String>,
    /// Why the listener could not be reopened when the library last became ready.
    start_failure: Option<SharingFailure>,
    /// The ticket of the reopen whose answer is waited for.
    reopen: Option<u64>,
    /// Counts the times the library became ready: a reopen's ticket is its number.
    tickets: u64,
}

impl Known {
    /// The library became ready, its server closed to the network: forgets everything,
    /// and with the switch `remembered` on gives the ticket of a reopen to make.
    pub fn library_ready(&mut self, remembered: bool) -> Option<u64> {
        self.library_gone();
        self.ready = true;
        self.tickets += 1;
        if remembered {
            self.reopen = Some(self.tickets);
        }
        self.reopen
    }

    /// Without the library nothing is shared.
    pub fn library_gone(&mut self) {
        *self = Known {
            tickets: self.tickets,
            ..Known::default()
        };
    }

    /// The `answer` to the reopen of `ticket`, with the model's `present` state. A reopen
    /// that failed leaves sharing off whatever the state says, since the server was
    /// started closed. Once a newer state has withdrawn the ticket the answer is out of
    /// date, and the present state is taken; an earlier library's changes nothing.
    pub fn reopened(
        &mut self,
        ticket: u64,
        answer: Result<&SharingState, SharingFailure>,
        present: &SharingState,
    ) {
        if ticket != self.tickets {
            return;
        }
        if self.reopen != Some(ticket) {
            self.told(present);
            return;
        }
        self.reopen = None;
        let failure = match answer {
            Ok(state) => match &state.failure {
                None => {
                    self.on = state.on;
                    self.addresses = state.addresses.clone();
                    return;
                }
                Some(failure) => failure.clone(),
            },
            Err(failure) => failure,
        };
        self.on = false;
        self.addresses.clear();
        self.start_failure = Some(failure);
    }

    /// The model told `state`. A settled one is newer than a reopen still unanswered.
    pub fn told(&mut self, state: &SharingState) {
        if !self.ready {
            return;
        }
        self.on = state.on;
        self.addresses = state.addresses.clone();
        if !state.changing {
            self.reopen = None;
        }
    }

    /// The dialog, which shows the start-up failure, was closed with the model in the
    /// `present` state. No more states are told, and one may still be on its way.
    pub fn dialog_closed(&mut self, present: &SharingState) {
        self.told(present);
        self.start_failure = None;
    }

    pub fn on(&self) -> bool {
        self.on
    }

    pub fn addresses(&self) -> &[String] {
        &self.addresses
    }

    pub fn start_failure(&self) -> Option<&SharingFailure> {
        self.start_failure.as_ref()
    }
}

/// What was asked of the switch, from the flip until the told states show its answer.
#[derive(Default)]
pub struct Flip {
    asked: Option<bool>,
    answer: Option<bool>,
    /// The last told state's switch, when that state was settled.
    settled: Option<bool>,
    /// Whether a settled state told since the flip, and before its answer, had what was
    /// asked.
    agreed: bool,
}

impl Flip {
    /// The person flipped the switch to `on`.
    pub fn ask(&mut self, on: bool) {
        self.asked = Some(on);
        self.answer = None;
        self.agreed = false;
    }

    /// The command answered with the switch `on`.
    pub fn answered(&mut self, on: bool) {
        self.answer = Some(on);
        if self.settled == Some(on) || self.agreed {
            self.asked = None;
        }
    }

    /// The command did not get its answer.
    pub fn failed(&mut self) {
        self.asked = None;
    }

    /// The model told `state`.
    pub fn told(&mut self, state: &SharingState) {
        self.settled = (!state.changing).then_some(state.on);
        if self.answer.is_some() && self.settled.is_some() {
            self.asked = None;
        }
        self.agreed |= self.settled.is_some() && self.settled == self.asked;
    }

    /// What the switch shows instead of the told state, while the flip is not over.
    pub fn pending(&self) -> Option<bool> {
        self.asked
    }
}

/// The Address rows the dialog holds.
#[derive(Clone, Default, Debug, PartialEq, Eq)]
pub enum Rows {
    #[default]
    None,
    Spinner,
    Addresses(Vec<String>),
}

impl Rows {
    /// The rows for `layout` over the state's `addresses`.
    pub fn of(layout: Layout, addresses: &[String]) -> Rows {
        if layout.spinner_row {
            Rows::Spinner
        } else if layout.addresses {
            Rows::Addresses(addresses.to_vec())
        } else {
            Rows::None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn minutes_round_up_and_never_show_zero_before_the_code_runs_out() {
        let now = 1_000_000;
        assert_eq!(minutes_left(now + 600_000, now), 10);
        assert_eq!(minutes_left(now + 599_999, now), 10);
        assert_eq!(minutes_left(now + 540_000, now), 9);
        assert_eq!(minutes_left(now + 60_000, now), 1);
        assert_eq!(minutes_left(now + 1, now), 1);
        assert_eq!(minutes_left(now, now), 0);
        assert_eq!(minutes_left(now - 5, now), 0);
        assert_eq!(minutes_left(i64::MIN, i64::MAX), 0);
    }

    #[test]
    fn the_countdown_says_minute_for_one_and_minutes_for_ten() {
        assert_eq!(strings::code_expires(1), "Works once, for the next minute");
        assert_eq!(
            strings::code_expires(10),
            "Works once, for the next 10 minutes"
        );
    }

    #[test]
    fn an_address_is_shown_without_its_scheme() {
        assert_eq!(
            address_shown("http://100.101.12.7:4673"),
            "100.101.12.7:4673"
        );
        assert_eq!(address_shown("https://host:1"), "host:1");
        assert_eq!(address_shown("host:4673"), "host:4673");
    }

    #[test]
    fn the_row_says_off_the_first_address_or_on() {
        let addresses = vec![
            "http://100.101.12.7:4673".to_owned(),
            "http://192.168.1.20:4673".to_owned(),
        ];
        assert_eq!(row_subtitle(false, &addresses), "Off");
        assert_eq!(row_subtitle(true, &addresses), "100.101.12.7:4673");
        assert_eq!(row_subtitle(true, &[]), "On");
    }

    #[test]
    fn each_failure_has_its_reason() {
        assert_eq!(
            failure_reason(&SharingFailure::PortInUse),
            "Port 4673 is being used by another app"
        );
        assert_eq!(
            failure_reason(&SharingFailure::Failed {
                detail: "x".to_owned()
            }),
            "The library could not be opened to the network"
        );
    }

    #[test]
    fn the_layout_follows_the_model_and_the_pending_flip() {
        let l = |on, changing, address, pending| layout(on, changing, address, pending);
        // Settled off and on.
        assert_eq!(
            l(false, false, false, None),
            Layout {
                on: false,
                sensitive: true,
                spinner_row: false,
                addresses: false
            }
        );
        assert_eq!(
            l(true, false, true, None),
            Layout {
                on: true,
                sensitive: true,
                spinner_row: false,
                addresses: true
            }
        );
        // On and settled with no address: no row at all.
        let no_address = l(true, false, false, None);
        assert!(no_address.on && !no_address.spinner_row && !no_address.addresses);
        // The person's flip to on: spinner until an address is known.
        let flipping = l(false, true, false, Some(true));
        assert!(flipping.on && flipping.spinner_row && !flipping.sensitive);
        // A reopen at start, or a flip from elsewhere, while off.
        let reopening = l(false, true, false, None);
        assert!(reopening.on && reopening.spinner_row && !reopening.sensitive);
        // Turning off keeps its addresses until it answers.
        let off = l(true, true, true, Some(false));
        assert!(!off.on && !off.spinner_row && !off.addresses && !off.sensitive);
        // Changing while on and with addresses: they stay, the switch waits.
        let busy = l(true, true, true, None);
        assert!(busy.on && busy.addresses && !busy.spinner_row && !busy.sensitive);
    }

    #[test]
    fn the_card_gives_the_error_it_got_or_says_the_library_did_not_answer() {
        let failed = CodeView::Failed {
            detail: "no connection: refused".to_owned(),
        };
        // A New Code or Try Again that failed gives its own error first.
        assert_eq!(
            code_failure_reason(&failed, Some("failed: gone")),
            "failed: gone"
        );
        assert_eq!(code_failure_reason(&failed, None), "no connection: refused");
        assert_eq!(
            code_failure_reason(&CodeView::None, None),
            strings::code_failed_reason()
        );
        // An error with no text says nothing, so the plain reason stands.
        let blank = CodeView::Failed {
            detail: " ".to_owned(),
        };
        assert_eq!(
            code_failure_reason(&blank, None),
            strings::code_failed_reason()
        );
    }

    #[test]
    fn the_card_says_failed_for_a_code_that_failed_or_a_new_code_that_did() {
        let ready = CodeView::Ready {
            link: "l".to_owned(),
            expires_at: 1,
        };
        let failed = CodeView::Failed {
            detail: "d".to_owned(),
        };
        assert_eq!(card(true, &ready, false), Card::Ready);
        assert_eq!(card(true, &ready, true), Card::Failed);
        assert_eq!(card(true, &failed, false), Card::Failed);
        assert_eq!(card(true, &CodeView::Making, false), Card::Working);
        assert_eq!(card(true, &CodeView::None, true), Card::Failed);
        assert_eq!(card(false, &ready, false), Card::Working);
    }

    const ADDRESS: &str = "http://100.101.12.7:4673";

    fn state(on: bool, changing: bool) -> SharingState {
        SharingState {
            on,
            changing,
            addresses: if on {
                vec![ADDRESS.to_owned()]
            } else {
                Vec::new()
            },
            failure: None,
            code: CodeView::None,
        }
    }

    fn failed(on: bool) -> SharingState {
        SharingState {
            failure: Some(SharingFailure::PortInUse),
            ..state(on, false)
        }
    }

    fn knows(known: &Known) -> (bool, usize, Option<&SharingFailure>) {
        (known.on(), known.addresses().len(), known.start_failure())
    }

    #[test]
    fn a_ready_library_is_reopened_only_with_the_switch_remembered_on() {
        let mut known = Known::default();
        assert_eq!(known.library_ready(false), None);
        assert_eq!(knows(&known), (false, 0, None));
        let ticket = known.library_ready(true).expect("a reopen to make");
        known.reopened(ticket, Ok(&state(true, false)), &state(false, false));
        assert_eq!(knows(&known), (true, 1, None));
        // A library that is ready again forgets all of it.
        known.library_ready(false);
        assert_eq!(knows(&known), (false, 0, None));
    }

    #[test]
    fn a_reopen_that_fails_leaves_sharing_off_whatever_the_state_says() {
        let mut known = Known::default();
        let ticket = known.library_ready(true).unwrap();
        known.reopened(ticket, Ok(&failed(true)), &state(false, false));
        assert_eq!(knows(&known), (false, 0, Some(&SharingFailure::PortInUse)));

        let ticket = known.library_ready(true).unwrap();
        let failure = SharingFailure::Failed {
            detail: "no runtime".to_owned(),
        };
        known.reopened(ticket, Err(failure.clone()), &state(false, false));
        assert_eq!(knows(&known), (false, 0, Some(&failure)));
    }

    #[test]
    fn a_reopen_answered_after_the_library_went_away_changes_nothing() {
        let mut known = Known::default();
        let ticket = known.library_ready(true).unwrap();
        known.library_gone();
        known.reopened(ticket, Ok(&state(true, false)), &state(false, false));
        assert_eq!(knows(&known), (false, 0, None));
        // Nor does it after the library came back and another was asked.
        let next = known.library_ready(true).unwrap();
        assert_ne!(next, ticket);
        known.reopened(ticket, Ok(&state(true, false)), &state(false, false));
        assert_eq!(knows(&known), (false, 0, None));
        known.reopened(next, Ok(&state(true, false)), &state(false, false));
        assert!(known.on());
    }

    #[test]
    fn a_reopen_answered_after_a_newer_settled_state_was_told_takes_the_present_one() {
        let mut known = Known::default();
        let ticket = known.library_ready(true).unwrap();
        // A state still changing is not newer than the reopen's answer.
        known.told(&state(false, true));
        known.reopened(ticket, Ok(&state(true, false)), &state(false, false));
        assert!(known.on());

        let ticket = known.library_ready(true).unwrap();
        known.told(&state(false, false));
        // Turned on since, which no one was told.
        known.reopened(ticket, Ok(&state(false, false)), &state(true, false));
        assert_eq!(knows(&known), (true, 1, None));
    }

    #[test]
    fn a_reopen_of_an_earlier_library_does_not_take_the_present_state() {
        let mut known = Known::default();
        let ticket = known.library_ready(true).unwrap();
        known.library_ready(false);
        known.reopened(ticket, Ok(&state(true, false)), &state(true, false));
        assert_eq!(knows(&known), (false, 0, None));
    }

    #[test]
    fn a_dialog_that_closes_leaves_the_present_state_known() {
        let mut known = Known::default();
        known.library_ready(false);
        // Turned on in the dialog, with that state still on its way.
        known.dialog_closed(&state(true, false));
        assert_eq!(knows(&known), (true, 1, None));
        known.library_gone();
        known.dialog_closed(&state(true, false));
        assert_eq!(knows(&known), (false, 0, None));
    }

    #[test]
    fn a_state_told_while_the_library_is_down_changes_nothing() {
        let mut known = Known::default();
        known.told(&state(true, false));
        assert_eq!(knows(&known), (false, 0, None));
        known.library_ready(false);
        known.told(&state(true, false));
        assert_eq!(knows(&known), (true, 1, None));
        known.library_gone();
        assert_eq!(knows(&known), (false, 0, None));
        known.told(&state(true, false));
        assert_eq!(knows(&known), (false, 0, None));
    }

    #[test]
    fn the_start_up_failure_is_forgotten_when_the_dialog_closes() {
        let mut known = Known::default();
        let ticket = known.library_ready(true).unwrap();
        known.reopened(ticket, Ok(&failed(false)), &state(false, false));
        assert!(known.start_failure().is_some());
        known.dialog_closed(&state(false, false));
        assert_eq!(known.start_failure(), None);
    }

    #[test]
    fn a_flip_is_kept_until_a_told_state_agrees_with_its_answer() {
        let mut flip = Flip::default();
        flip.told(&state(false, false));
        assert_eq!(flip.pending(), None);
        flip.ask(true);
        flip.told(&state(false, true));
        assert_eq!(flip.pending(), Some(true));
        // Answered, with the state that says so still on its way: the switch stays.
        flip.answered(true);
        assert_eq!(flip.pending(), Some(true));
        flip.told(&state(true, true));
        assert_eq!(flip.pending(), Some(true));
        flip.told(&state(true, false));
        assert_eq!(flip.pending(), None);
    }

    #[test]
    fn a_flip_whose_state_was_told_first_is_over_when_answered() {
        let mut flip = Flip::default();
        flip.ask(true);
        flip.told(&state(true, false));
        assert_eq!(flip.pending(), Some(true));
        flip.answered(true);
        assert_eq!(flip.pending(), None);
    }

    #[test]
    fn a_flip_is_over_at_a_settled_state_told_after_its_answer() {
        let mut flip = Flip::default();
        flip.ask(true);
        flip.answered(true);
        // Turned off again from elsewhere.
        flip.told(&state(false, false));
        assert_eq!(flip.pending(), None);
    }

    #[test]
    fn a_flip_that_failed_is_over() {
        let mut flip = Flip::default();
        flip.ask(true);
        flip.failed();
        assert_eq!(flip.pending(), None);
    }

    #[test]
    fn the_address_rows_are_the_same_while_the_addresses_are() {
        let rows = |state: &SharingState, pending| {
            let layout = layout(
                state.on,
                state.changing,
                !state.addresses.is_empty(),
                pending,
            );
            Rows::of(layout, &state.addresses)
        };
        let on = state(true, false);
        let renewed = SharingState {
            code: CodeView::Making,
            ..on.clone()
        };
        assert_eq!(rows(&on, None), Rows::Addresses(on.addresses.clone()));
        assert_eq!(rows(&on, None), rows(&renewed, None));
        assert_eq!(rows(&state(false, true), Some(true)), Rows::Spinner);
        assert_eq!(rows(&state(false, false), None), Rows::None);
    }

    #[test]
    fn a_settled_state_that_agreed_with_what_was_asked_ends_the_flip_at_its_answer() {
        let mut flip = Flip::default();
        flip.ask(true);
        flip.told(&state(true, false));
        flip.told(&state(false, false));
        flip.answered(true);
        assert_eq!(flip.pending(), None);
        // One told before the flip does not count.
        flip.told(&state(true, false));
        flip.told(&state(false, false));
        flip.ask(true);
        flip.answered(true);
        assert_eq!(flip.pending(), Some(true));
    }

    #[test]
    fn sharing_is_out_of_reach_only_while_the_library_is_not_there() {
        use crate::supervisor::Failure;
        assert!(available(&LibraryState::Ready));
        // An automatic restart is a start.
        for shown in [false, true] {
            assert!(available(&LibraryState::Starting { shown }));
        }
        assert!(!available(&LibraryState::Stopped));
        assert!(!available(&LibraryState::CouldNotStart(Failure::Other)));
        assert!(!available(&LibraryState::Quitting));
    }
}
