//! What the editing form's rows that are picked from decide, with no widgets: the rating's
//! clicks, keys and spoken value, a date's day (read, shown, and put into a moment) and
//! the lists of a yes or no and a choice (docs/design/gnome-screens.md, A row for each
//! type of field, A date).
//!
//! A pick is one [`Change`] of one field, sent the moment it is made.

use gtk::{gdk, glib};
use hoard_core::viewer::DetailsValue;

use crate::strings;

use super::details::{date_text, stars_label};
use super::text_rows::Change;

// The rating. It is held as the number of stars, 0 being none.

/// The most stars.
pub const STARS: u8 = 5;

/// The rating a click on star `star` (1 to 5) leaves: the star that is the rating clears
/// it.
pub fn rating_after_click(rating: u8, star: u8) -> u8 {
    if star == rating { 0 } else { star.min(STARS) }
}

/// A key the stars take.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RatingKey {
    /// Left: one star fewer.
    Lower,
    /// Right: one star more.
    Raise,
    /// 1 to 5.
    Set(u8),
    /// 0, Delete or Backspace.
    Clear,
}

/// The rating a key leaves, `None` when it changes nothing.
pub fn rating_after_key(rating: u8, key: RatingKey) -> Option<u8> {
    let next = match key {
        RatingKey::Lower => rating.saturating_sub(1),
        RatingKey::Raise => (rating + 1).min(STARS),
        RatingKey::Set(stars) => stars.clamp(1, STARS),
        RatingKey::Clear => 0,
    };
    (next != rating).then_some(next)
}

/// The change that makes the rating `rating`.
pub fn rating_change(rating: u8) -> Change {
    match rating {
        0 => Change::Clear,
        stars => Change::Set(DetailsValue::Rating {
            value: stars.min(STARS),
        }),
    }
}

/// What a screen reader says for the stars' value: "4 of 5", or "Not rated".
pub fn rating_value_text(rating: u8) -> String {
    if rating == 0 {
        strings::rating_not_rated().to_owned()
    } else {
        stars_label(rating)
    }
}

// A date.

/// A day of the calendar.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Day {
    pub year: i32,
    /// 1 to 12.
    pub month: u32,
    pub day: u32,
}

impl Day {
    /// "2026-03-14", the form the entry takes.
    pub fn text(self) -> String {
        format!("{:04}-{:02}-{:02}", self.year, self.month, self.day)
    }
}

fn days_in(year: i32, month: u32) -> u32 {
    match month {
        2 if year % 4 == 0 && (year % 100 != 0 || year % 400 == 0) => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

/// Reads "YYYY-MM-DD", the spaces around it left off; `None` for anything else, and for
/// a day the calendar does not have.
pub fn parse_day(text: &str) -> Option<Day> {
    let text = text.trim();
    let mut parts = text.split('-');
    let (year, month, day) = (parts.next()?, parts.next()?, parts.next()?);
    if parts.next().is_some()
        || (year.len(), month.len(), day.len()) != (4, 2, 2)
        || ![year, month, day]
            .iter()
            .all(|part| part.bytes().all(|byte| byte.is_ascii_digit()))
    {
        return None;
    }
    let day = Day {
        year: year.parse().ok()?,
        month: month.parse().ok()?,
        day: day.parse().ok()?,
    };
    ((1..=12).contains(&day.month)
        && day.year >= 1
        && (1..=days_in(day.year, day.month)).contains(&day.day))
    .then_some(day)
}

/// The day of the moment `ms`, in `zone`.
pub fn day_of(ms: i64, zone: &glib::TimeZone) -> Option<Day> {
    let time = glib::DateTime::from_unix_utc(ms.div_euclid(1000))
        .ok()?
        .to_timezone(zone)
        .ok()?;
    Some(Day {
        year: time.year(),
        month: u32::try_from(time.month()).ok()?,
        day: u32::try_from(time.day_of_month()).ok()?,
    })
}

/// The moment of `day` in `zone`, for a value that is at `old` now: it keeps its time of
/// day there, and a value there was none of is at noon.
pub fn moment_on(day: Day, old: Option<i64>, zone: &glib::TimeZone) -> Option<i64> {
    let (hour, minute, second, ms) = match old {
        Some(old) => {
            let time = glib::DateTime::from_unix_utc(old.div_euclid(1000))
                .ok()?
                .to_timezone(zone)
                .ok()?;
            (
                time.hour(),
                time.minute(),
                time.second(),
                old.rem_euclid(1000),
            )
        }
        None => (12, 0, 0, 0),
    };
    let time = glib::DateTime::new(
        zone,
        day.year,
        i32::try_from(day.month).ok()?,
        i32::try_from(day.day).ok()?,
        hour,
        minute,
        f64::from(second),
    )
    .ok()?;
    Some(time.to_unix() * 1000 + ms)
}

/// What the row shows at its end: the day as "14 Mar 2026", or "Not Set" with a flag for
/// the dimmed look.
pub fn day_label(value: Option<i64>, zone: &glib::TimeZone) -> (String, bool) {
    match value {
        Some(ms) => (date_text(ms, zone), false),
        None => (strings::not_set().to_owned(), true),
    }
}

/// The change a pick of `day` makes to a date that is at `old`; `None` when it is the
/// day it is on, which saves nothing. Days are compared, not moments: re-entering the day
/// a value is on must not move it, as the repeated hour of a change of clocks could.
pub fn pick_day(day: Day, old: Option<i64>, zone: &glib::TimeZone) -> Option<Change> {
    if old.and_then(|old| day_of(old, zone)) == Some(day) {
        return None;
    }
    let ms = moment_on(day, old, zone)?;
    Some(Change::Set(DetailsValue::Date { ms }))
}

/// Whether `key`, on the calendar, chooses the day it is on.
pub fn chooses_day(key: gdk::Key) -> bool {
    matches!(
        key,
        gdk::Key::Return | gdk::Key::KP_Enter | gdk::Key::space | gdk::Key::KP_Space
    )
}

// A yes or no and a choice. Both are lists whose first entry is Not Set.

/// The entries of a yes or no's list.
pub fn yes_no_list() -> Vec<String> {
    vec![
        strings::not_set().to_owned(),
        strings::details_yes().to_owned(),
        strings::details_no().to_owned(),
    ]
}

/// The entry that shows `value`.
pub fn yes_no_selected(value: Option<bool>) -> u32 {
    match value {
        None => 0,
        Some(true) => 1,
        Some(false) => 2,
    }
}

/// The change picking the entry `index` makes.
pub fn yes_no_change(index: u32) -> Option<Change> {
    match index {
        0 => Some(Change::Clear),
        1 => Some(Change::Set(DetailsValue::YesNo { value: true })),
        2 => Some(Change::Set(DetailsValue::YesNo { value: false })),
        _ => None,
    }
}

/// The entries of a choice's list: Not Set, then the field's choices in their order.
pub fn choice_list(choices: &[String]) -> Vec<String> {
    std::iter::once(strings::not_set().to_owned())
        .chain(choices.iter().cloned())
        .collect()
}

/// No entry selected, `GTK_INVALID_LIST_POSITION`.
pub const NONE_SELECTED: u32 = u32::MAX;

/// The entry that shows `value`, a choice's name: Not Set when it has none. A value that
/// is not among `choices` (renamed or removed, the library's value not yet changed) has
/// no entry, so that picking Not Set is a change and clears it.
pub fn choice_selected(value: Option<&str>, choices: &[String]) -> u32 {
    match value {
        None => 0,
        Some(name) => choices
            .iter()
            .position(|choice| choice == name)
            .map_or(NONE_SELECTED, |index| index as u32 + 1),
    }
}

/// The change picking the entry `index` of [`choice_list`] makes.
pub fn choice_change(index: u32, choices: &[String]) -> Option<Change> {
    match index.checked_sub(1) {
        None => Some(Change::Clear),
        Some(at) => choices.get(at as usize).map(|name| {
            Change::Set(DetailsValue::Choice {
                name: name.to_owned(),
            })
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// New York as a POSIX rule, so that no zone database is needed: five hours behind
    /// UTC, four from the second Sunday of March to the first of November.
    fn new_york() -> glib::TimeZone {
        glib::TimeZone::from_identifier(Some("EST5EDT,M3.2.0,M11.1.0"))
            .expect("GLib reads a POSIX rule")
    }

    fn day(year: i32, month: u32, day: u32) -> Day {
        Day { year, month, day }
    }

    #[test]
    fn a_click_sets_the_star_and_the_star_that_is_the_rating_clears_it() {
        assert_eq!(rating_after_click(0, 3), 3);
        assert_eq!(rating_after_click(2, 5), 5);
        assert_eq!(rating_after_click(5, 2), 2);
        assert_eq!(rating_after_click(3, 3), 0);
    }

    #[test]
    fn left_and_right_lower_and_raise_by_one_and_lowering_from_one_clears() {
        assert_eq!(rating_after_key(3, RatingKey::Lower), Some(2));
        assert_eq!(rating_after_key(1, RatingKey::Lower), Some(0));
        assert_eq!(rating_after_key(0, RatingKey::Lower), None);
        assert_eq!(rating_after_key(0, RatingKey::Raise), Some(1));
        assert_eq!(rating_after_key(4, RatingKey::Raise), Some(5));
        assert_eq!(rating_after_key(5, RatingKey::Raise), None);
    }

    #[test]
    fn digits_set_and_zero_delete_and_backspace_clear() {
        for stars in 1..=5 {
            assert_eq!(rating_after_key(0, RatingKey::Set(stars)), Some(stars));
        }
        assert_eq!(rating_after_key(3, RatingKey::Set(3)), None);
        assert_eq!(rating_after_key(4, RatingKey::Clear), Some(0));
        assert_eq!(rating_after_key(0, RatingKey::Clear), None);
    }

    #[test]
    fn a_rating_is_set_or_cleared() {
        assert_eq!(rating_change(0), Change::Clear);
        assert_eq!(
            rating_change(4),
            Change::Set(DetailsValue::Rating { value: 4 })
        );
    }

    #[test]
    fn the_spoken_value_is_the_rating_of_five_or_not_rated() {
        assert_eq!(rating_value_text(4), "4 of 5");
        assert_eq!(rating_value_text(1), "1 of 5");
        assert_eq!(rating_value_text(0), "Not rated");
    }

    #[test]
    fn the_first_and_last_dates_there_can_be_have_a_day_in_every_zone() {
        // The server's range, 0001-01-02T00:00:00.000Z to 9999-12-30T23:59:59.999Z.
        const FIRST: i64 = -62_135_510_400_000;
        const LAST: i64 = 253_402_214_399_999;
        for (hours, first, last) in [
            (-12, day(1, 1, 1), day(9999, 12, 30)),
            (14, day(1, 1, 2), day(9999, 12, 31)),
        ] {
            let zone = glib::TimeZone::from_offset(hours * 3600);
            assert_eq!(day_of(FIRST, &zone), Some(first), "UTC{hours:+}");
            assert_eq!(day_of(LAST, &zone), Some(last), "UTC{hours:+}");
        }
    }

    #[test]
    fn a_day_is_read_as_year_month_and_day() {
        assert_eq!(parse_day("2026-03-14"), Some(day(2026, 3, 14)));
        assert_eq!(parse_day(" 1987-06-02 "), Some(day(1987, 6, 2)));
        assert_eq!(parse_day("2024-02-29"), Some(day(2024, 2, 29)));
        assert_eq!(day(1987, 6, 2).text(), "1987-06-02");
    }

    #[test]
    fn text_that_is_not_a_day_is_not_read() {
        for text in [
            "",
            "2026",
            "2026-03",
            "2026-3-14",
            "26-03-14",
            "2026/03/14",
            "2026-03-14-1",
            "2026-13-01",
            "2026-00-10",
            "2026-02-29",
            "2026-04-31",
            "2026-03-00",
            "0000-01-01",
            "+026-03-14",
            "14 Mar 2026",
        ] {
            assert_eq!(parse_day(text), None, "{text:?}");
        }
    }

    #[test]
    fn a_new_value_is_at_noon_in_the_zone() {
        let zone = new_york();
        // The clocks went forward on 8 March: 1 March is five hours behind UTC, 14 March four.
        assert_eq!(
            moment_on(day(2026, 3, 1), None, &zone),
            Some(1_772_384_400_000)
        );
        assert_eq!(
            moment_on(day(2026, 3, 14), None, &zone),
            Some(1_773_504_000_000)
        );
        let utc = glib::TimeZone::utc();
        assert_eq!(
            moment_on(day(2026, 3, 14), None, &utc),
            Some(1_773_489_600_000)
        );
    }

    #[test]
    fn a_value_keeps_its_time_of_day_across_a_change_of_clocks() {
        let zone = new_york();
        // 10:30 on 1 March, which is EST, moved to 15 March, which is EDT: still 10:30
        // there, an hour earlier in UTC.
        assert_eq!(
            moment_on(day(2026, 3, 15), Some(1_772_379_000_000), &zone),
            Some(1_773_585_000_000)
        );
        // And back the other way: 10:30 EDT on 1 October to 15 November, EST.
        assert_eq!(
            moment_on(day(2026, 11, 15), Some(1_790_865_000_000), &zone),
            Some(1_794_756_600_000)
        );
    }

    #[test]
    fn a_value_keeps_its_milliseconds_and_the_day_it_is_on_changes_nothing() {
        let zone = new_york();
        let old = 1_772_379_000_123;
        assert_eq!(
            moment_on(day(2026, 3, 1), Some(old), &zone),
            Some(old),
            "the same day"
        );
        assert_eq!(pick_day(day(2026, 3, 1), Some(old), &zone), None);
        assert_eq!(
            pick_day(day(2026, 3, 15), Some(1_772_379_000_000), &zone),
            Some(Change::Set(DetailsValue::Date {
                ms: 1_773_585_000_000
            }))
        );
        assert_eq!(
            pick_day(day(2026, 3, 14), None, &zone),
            Some(Change::Set(DetailsValue::Date {
                ms: 1_773_504_000_000
            }))
        );
    }

    #[test]
    fn the_day_of_a_moment_is_the_day_in_the_zone() {
        // 14 Mar 2026, 23:30 UTC, is still the 14th in New York and the 15th in Tokyo.
        let ms = 1_773_531_000_000;
        assert_eq!(day_of(ms, &new_york()), Some(day(2026, 3, 14)));
        assert_eq!(
            day_of(ms, &glib::TimeZone::from_offset(9 * 3600)),
            Some(day(2026, 3, 15))
        );
    }

    #[test]
    fn a_date_shows_its_day_or_not_set_dimmed() {
        let utc = glib::TimeZone::utc();
        assert_eq!(
            day_label(Some(1_773_531_000_000), &utc),
            ("14 Mar 2026".to_owned(), false)
        );
        assert_eq!(day_label(None, &utc), ("Not Set".to_owned(), true));
    }

    #[test]
    fn a_yes_no_lists_not_set_yes_no_and_picks_them() {
        assert_eq!(yes_no_list(), ["Not Set", "Yes", "No"]);
        assert_eq!(yes_no_selected(None), 0);
        assert_eq!(yes_no_selected(Some(true)), 1);
        assert_eq!(yes_no_selected(Some(false)), 2);
        assert_eq!(yes_no_change(0), Some(Change::Clear));
        assert_eq!(
            yes_no_change(1),
            Some(Change::Set(DetailsValue::YesNo { value: true }))
        );
        assert_eq!(
            yes_no_change(2),
            Some(Change::Set(DetailsValue::YesNo { value: false }))
        );
        assert_eq!(yes_no_change(3), None);
    }

    fn choices() -> Vec<String> {
        ["Draft", "Final", "Sold"].map(str::to_owned).to_vec()
    }

    #[test]
    fn a_choice_lists_not_set_then_the_choices_in_order_and_picks_them() {
        assert_eq!(
            choice_list(&choices()),
            ["Not Set", "Draft", "Final", "Sold"]
        );
        assert_eq!(choice_change(0, &choices()), Some(Change::Clear));
        assert_eq!(
            choice_change(2, &choices()),
            Some(Change::Set(DetailsValue::Choice {
                name: "Final".to_owned()
            }))
        );
        assert_eq!(choice_change(4, &choices()), None);
        assert_eq!(choice_list(&[]), ["Not Set"]);
    }

    #[test]
    fn the_list_changing_keeps_the_selection_on_the_value() {
        let before = choices();
        assert_eq!(choice_selected(Some("Final"), &before), 2);
        // "Draft" is removed and "Final" renamed meanwhile: the value follows the library.
        let after: Vec<String> = ["Sold", "Finished"].map(str::to_owned).to_vec();
        assert_eq!(choice_selected(Some("Finished"), &after), 2);
        assert_eq!(choice_selected(Some("Sold"), &after), 1);
        // No value shows Not Set; a value the list no longer has shows nothing picked,
        // so that picking Not Set is a change that clears it.
        assert_eq!(choice_selected(None, &after), 0);
        let stale = choice_selected(Some("Final"), &after);
        assert_eq!(stale, NONE_SELECTED);
        assert_ne!(stale, 0);
        assert_eq!(choice_change(0, &after), Some(Change::Clear));
    }

    #[test]
    fn re_entering_the_day_a_value_is_on_changes_nothing_even_in_the_repeated_hour() {
        let zone = new_york();
        // 1 Nov 2026, 01:30 EST, the second pass through the hour the clocks fall back
        // over: 06:30 UTC. Taking the moment of its day again would give the first pass.
        let old = 1_793_514_600_000;
        assert_eq!(day_of(old, &zone), Some(day(2026, 11, 1)));
        assert_eq!(pick_day(day(2026, 11, 1), Some(old), &zone), None);
    }

    #[test]
    fn enter_and_space_choose_a_day_and_arrows_do_not() {
        for key in [
            gdk::Key::Return,
            gdk::Key::KP_Enter,
            gdk::Key::space,
            gdk::Key::KP_Space,
        ] {
            assert!(chooses_day(key));
        }
        for key in [
            gdk::Key::Left,
            gdk::Key::Down,
            gdk::Key::Page_Up,
            gdk::Key::Tab,
        ] {
            assert!(!chooses_day(key));
        }
    }
}
