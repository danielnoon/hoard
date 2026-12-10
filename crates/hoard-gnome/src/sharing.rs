//! The rules and texts of sharing, without GTK (docs/design/gnome-screens.md, Share With
//! Other Devices).

use hoard_core::sharing::SharingFailure;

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
}
