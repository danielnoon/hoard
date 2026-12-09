//! How a query's values read for their key's type (docs/design/search-and-viewing.md,
//! "Values"): dates, sizes and durations name a span by the precision written, numbers
//! name themselves; `a..b` is a range with either end open, `a,b` a list. Pure functions,
//! with no database.

/// The greatest offset from UTC, in minutes, a client may send: 18 hours.
pub const MAX_UTC_OFFSET: i32 = 1080;

const SECOND: i64 = 1000;
const MINUTE: i64 = 60 * SECOND;
const HOUR: i64 = 60 * MINUTE;
const DAY: i64 = 24 * HOUR;

/// A number as SQL compares it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Num {
    Int(i64),
    Real(f64),
}

/// What one value names: from `low`, included, to `high`, included or not. A number names
/// itself, `[v, v]`; a date, size or duration the span its precision gives, `[start, end)`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Bounds {
    pub low: Num,
    pub high: Num,
    pub high_included: bool,
}

impl Bounds {
    fn point(value: Num) -> Bounds {
        Bounds {
            low: value,
            high: value,
            high_included: true,
        }
    }

    fn span(start: i64, end: i64) -> Bounds {
        Bounds {
            low: Num::Int(start),
            high: Num::Int(end),
            high_included: false,
        }
    }
}

/// How a value is written: one value, a range with either end left open, or a list of
/// either. A quoted value is always one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Shape<'a> {
    One(&'a str),
    Range(Option<&'a str>, Option<&'a str>),
    List(Vec<Shape<'a>>),
}

pub fn shape(text: &str, quoted: bool) -> Shape<'_> {
    if quoted {
        return Shape::One(text);
    }
    if text.contains(',') {
        return Shape::List(text.split(',').map(one_or_range).collect());
    }
    one_or_range(text)
}

fn one_or_range(text: &str) -> Shape<'_> {
    match text.split_once("..") {
        Some((low, high)) => Shape::Range(
            (!low.is_empty()).then_some(low),
            (!high.is_empty()).then_some(high),
        ),
        None => Shape::One(text),
    }
}

/// An integer, which names itself.
pub fn integer(text: &str) -> Option<Bounds> {
    text.parse()
        .ok()
        .map(|value| Bounds::point(Num::Int(value)))
}

/// A finite decimal, which names itself.
pub fn number(text: &str) -> Option<Bounds> {
    if !text
        .bytes()
        .all(|b| b.is_ascii_digit() || matches!(b, b'.' | b'-' | b'+' | b'e' | b'E'))
    {
        return None;
    }
    let value: f64 = text.parse().ok()?;
    value.is_finite().then_some(Bounds::point(Num::Real(value)))
}

fn digits(text: &str) -> Option<i64> {
    if text.is_empty() || !text.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    text.parse().ok()
}

/// Days from 1970-01-01 to the date in the proleptic Gregorian calendar (Howard
/// Hinnant's `days_from_civil`).
fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    let year = if month <= 2 { year - 1 } else { year };
    let era = year.div_euclid(400);
    let year_of_era = year - era * 400;
    let day_of_year = (153 * ((month + 9) % 12) + 2) / 5 + day - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    era * 146_097 + day_of_era - 719_468
}

fn days_in_month(year: i64, month: i64) -> i64 {
    match month {
        2 if (year % 4 == 0 && year % 100 != 0) || year % 400 == 0 => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

/// An ISO date prefix, `2026`, `2026-01` or `2026-01-15`, read in a time zone
/// `utc_offset` minutes ahead of UTC: the span of that year, month or day, in
/// milliseconds since the Unix epoch.
pub fn date(text: &str, utc_offset: i32) -> Option<Bounds> {
    let parts: Vec<&str> = text.split('-').collect();
    let widths = [4, 2, 2];
    if parts.len() > widths.len()
        || parts
            .iter()
            .zip(widths)
            .any(|(part, width)| part.len() != width)
    {
        return None;
    }
    let year = digits(parts[0])?;
    let (start, end) = match parts[1..] {
        [] => (days_from_civil(year, 1, 1), days_from_civil(year + 1, 1, 1)),
        [month] => {
            let month = digits(month).filter(|month| (1..=12).contains(month))?;
            let start = days_from_civil(year, month, 1);
            (start, start + days_in_month(year, month))
        }
        [month, day] => {
            let month = digits(month).filter(|month| (1..=12).contains(month))?;
            let day = digits(day).filter(|day| (1..=days_in_month(year, month)).contains(day))?;
            let start = days_from_civil(year, month, day);
            (start, start + 1)
        }
        _ => return None,
    };
    let shift = i64::from(utc_offset) * MINUTE;
    Some(Bounds::span(start * DAY - shift, end * DAY - shift))
}

/// A size in bytes: a decimal with `B`, `KB`, `MB`, `GB` or `TB` (powers of 1000, any
/// case), or a bare number of bytes. It names the span its last digit gives.
pub fn size(text: &str) -> Option<Bounds> {
    let text = text.to_ascii_lowercase();
    let split = text
        .find(|c: char| !(c.is_ascii_digit() || c == '.'))
        .unwrap_or(text.len());
    let (number, unit) = text.split_at(split);
    let unit: i64 = match unit {
        "" | "b" => 1,
        "kb" => 1_000,
        "mb" => 1_000_000,
        "gb" => 1_000_000_000,
        "tb" => 1_000_000_000_000,
        _ => return None,
    };
    let (whole, fraction) = match number.split_once('.') {
        Some((whole, fraction)) => (whole, Some(fraction)),
        None => (number, None),
    };
    digits(whole)?;
    let fraction = match fraction {
        Some(fraction) => {
            digits(fraction)?;
            fraction
        }
        None => "",
    };
    let mantissa = digits(&format!("{whole}{fraction}"))?;
    let scale = 10_i64.checked_pow(u32::try_from(fraction.len()).ok()?)?;
    if unit % scale != 0 {
        return None;
    }
    let step = unit / scale;
    Some(Bounds::span(
        mantissa.checked_mul(step)?,
        mantissa.checked_add(1)?.checked_mul(step)?,
    ))
}

/// A duration in milliseconds: `90s`, `5m`, `1h30m`, `1:30`, `1:02:03`, or a bare number
/// of seconds. It names the span its last unit gives.
pub fn duration(text: &str) -> Option<Bounds> {
    let seconds_span = |seconds: i64| {
        let start = seconds.checked_mul(SECOND)?;
        Some(Bounds::span(start, start.checked_add(SECOND)?))
    };
    if text.contains(':') {
        let parts: Vec<&str> = text.split(':').collect();
        if !(2..=3).contains(&parts.len()) {
            return None;
        }
        let mut seconds = digits(parts[0])?;
        for part in &parts[1..] {
            let sixtieth = digits(part).filter(|n| part.len() == 2 && *n < 60)?;
            seconds = seconds.checked_mul(60)?.checked_add(sixtieth)?;
        }
        return seconds_span(seconds);
    }
    if let Some(seconds) = digits(text) {
        return seconds_span(seconds);
    }
    let text = text.to_ascii_lowercase();
    let mut rest = text.as_str();
    let mut total: i64 = 0;
    // The units allowed next, largest first; each is written once, in that order.
    let units = [('h', HOUR), ('m', MINUTE), ('s', SECOND)];
    let mut next = 0;
    let mut last = None;
    while !rest.is_empty() {
        let split = rest.find(|c: char| !c.is_ascii_digit())?;
        let (number, after) = rest.split_at(split);
        let count = digits(number)?;
        let letter = after.chars().next()?;
        let position = units[next..].iter().position(|(unit, _)| *unit == letter)?;
        let (_, length) = units[next + position];
        next += position + 1;
        total = total.checked_add(count.checked_mul(length)?)?;
        last = Some(length);
        rest = &after[1..];
    }
    let last = last?;
    Some(Bounds::span(total, total.checked_add(last)?))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn span(start: i64, end: i64) -> Option<Bounds> {
        Some(Bounds::span(start, end))
    }

    #[test]
    fn a_quoted_value_is_one_and_an_unquoted_one_may_be_a_range_or_a_list() {
        assert_eq!(shape("a,b", true), Shape::One("a,b"));
        assert_eq!(shape("1..2", true), Shape::One("1..2"));
        assert_eq!(shape("x", false), Shape::One("x"));
        assert_eq!(shape("1..2", false), Shape::Range(Some("1"), Some("2")));
        assert_eq!(shape("..2", false), Shape::Range(None, Some("2")));
        assert_eq!(shape("1..", false), Shape::Range(Some("1"), None));
        assert_eq!(shape("..", false), Shape::Range(None, None));
        assert_eq!(
            shape("a,1..2,", false),
            Shape::List(vec![
                Shape::One("a"),
                Shape::Range(Some("1"), Some("2")),
                Shape::One("")
            ])
        );
    }

    #[test]
    fn numbers_name_themselves() {
        assert_eq!(integer("3"), Some(Bounds::point(Num::Int(3))));
        assert_eq!(integer("-1"), Some(Bounds::point(Num::Int(-1))));
        for bad in ["", "3.0", "x", "1e3", " 3"] {
            assert_eq!(integer(bad), None, "{bad}");
        }
        assert_eq!(number("1.5"), Some(Bounds::point(Num::Real(1.5))));
        assert_eq!(number("-2"), Some(Bounds::point(Num::Real(-2.0))));
        for bad in ["", "inf", "NaN", "1,5", "x", "1e999"] {
            assert_eq!(number(bad), None, "{bad}");
        }
    }

    #[test]
    fn a_date_names_its_year_month_or_day_in_the_time_zone_given() {
        // 2026-01-01T00:00:00Z.
        let new_year = 1_767_225_600_000;
        assert_eq!(
            date("2026", 0),
            span(new_year, new_year + 365 * DAY),
            "2026 is not a leap year"
        );
        assert_eq!(date("2026-01", 0), span(new_year, new_year + 31 * DAY));
        assert_eq!(
            date("2026-01-15", 0),
            span(new_year + 14 * DAY, new_year + 15 * DAY)
        );
        assert_eq!(
            date("2024-02", 0).unwrap().high,
            date("2024-03", 0).unwrap().low
        );
        assert_eq!(
            date("2024-03", 0).unwrap().low,
            Num::Int(
                date("2024-02", 0)
                    .map(|b| match b.low {
                        Num::Int(ms) => ms + 29 * DAY,
                        Num::Real(_) => unreachable!(),
                    })
                    .unwrap()
            )
        );
        assert_eq!(date("1970", 0).unwrap().low, Num::Int(0));
        assert_eq!(date("1969-12-31", 0), span(-DAY, 0));
        // An hour ahead of UTC, local midnight is an hour before UTC's.
        assert_eq!(
            date("2026", 60),
            span(new_year - HOUR, new_year + 365 * DAY - HOUR)
        );
        assert_eq!(
            date("2026", -300),
            span(new_year + 5 * HOUR, new_year + 365 * DAY + 5 * HOUR)
        );
        assert!(date("2024-02-29", 0).is_some());
        for bad in [
            "",
            "26",
            "20260",
            "2026-1",
            "2026-13",
            "2026-00",
            "2026-02-29",
            "2026-01-32",
            "2026-01-00",
            "2026-01-15T",
            "2026/01",
            "x",
            "+2026",
        ] {
            assert_eq!(date(bad, 0), None, "{bad}");
        }
    }

    #[test]
    fn a_size_names_the_span_of_its_last_digit() {
        assert_eq!(size("10MB"), span(10_000_000, 11_000_000));
        assert_eq!(size("1.5GB"), span(1_500_000_000, 1_600_000_000));
        assert_eq!(size("1.25kb"), span(1_250, 1_260));
        assert_eq!(size("2tB"), span(2_000_000_000_000, 3_000_000_000_000));
        assert_eq!(size("100"), span(100, 101));
        assert_eq!(size("100b"), span(100, 101));
        for bad in [
            "",
            "MB",
            "1.5",
            "1.5B",
            "1.2345KB",
            "1PB",
            "1 MB",
            "-1MB",
            "1.MB",
            ".5MB",
            "99999999999TB",
        ] {
            assert_eq!(size(bad), None, "{bad}");
        }
    }

    #[test]
    fn a_duration_names_the_span_of_its_last_unit() {
        assert_eq!(duration("90s"), span(90 * SECOND, 91 * SECOND));
        assert_eq!(duration("5m"), span(5 * MINUTE, 6 * MINUTE));
        assert_eq!(
            duration("1h30m"),
            span(HOUR + 30 * MINUTE, HOUR + 31 * MINUTE)
        );
        assert_eq!(duration("2H"), span(2 * HOUR, 3 * HOUR));
        assert_eq!(
            duration("1h2m3s"),
            span(
                HOUR + 2 * MINUTE + 3 * SECOND,
                HOUR + 2 * MINUTE + 4 * SECOND
            )
        );
        assert_eq!(duration("1:30"), span(90 * SECOND, 91 * SECOND));
        assert_eq!(duration("1:02:03"), span(3723 * SECOND, 3724 * SECOND));
        assert_eq!(duration("90"), span(90 * SECOND, 91 * SECOND));
        for bad in [
            "", "s", "1m1h", "1s1s", "1:3", "1:60", "1:02:60", "1:2:3:4", "1.5m", "1d", ":30",
            "1:", "-5s",
        ] {
            assert_eq!(duration(bad), None, "{bad}");
        }
    }
}
