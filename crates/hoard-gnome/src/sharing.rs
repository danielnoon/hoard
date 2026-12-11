//! The rules and texts of sharing, without GTK (docs/design/gnome-screens.md, Share With
//! Other Devices).

use hoard_core::sharing::{CodeView, SharingFailure};

use crate::strings;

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

/// What the app knows of sharing after a reopen at start: the server was started closed
/// to the network, so a reopen that failed leaves it off whatever the state says.
pub fn known_after_reopen(on: bool, addresses: &[String], failed: bool) -> (bool, Vec<String>) {
    if failed {
        (false, Vec::new())
    } else {
        (on, addresses.to_vec())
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

    #[test]
    fn a_failed_reopen_leaves_sharing_off_whatever_the_state_says() {
        let addresses = vec!["http://a:1".to_owned()];
        assert_eq!(
            known_after_reopen(true, &addresses, false),
            (true, addresses.clone())
        );
        assert_eq!(known_after_reopen(true, &addresses, true), (false, vec![]));
    }
}
