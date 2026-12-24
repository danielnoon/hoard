//! Reads a picture's IPTC records (IIM): what agencies' and older photo software writes.

use jiff::tz::TimeZone;

use super::container::Bytes;
use super::{clean, text, xmp};

/// What the records say, each value trimmed and never blank.
#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct Iptc {
    pub title: Option<String>,
    pub description: Option<String>,
    pub artist: Option<String>,
    pub keywords: Vec<String>,
    day: Option<String>,
    time: Option<String>,
}

/// Reads the records up to the first that does not parse.
pub(super) fn parse(records: &[u8]) -> Iptc {
    let mut values: Vec<(u64, &[u8])> = Vec::new();
    let mut utf8 = false;
    let mut bytes = Bytes(records);
    while let Some((record, dataset, value)) = dataset(&mut bytes) {
        match record {
            // The character set: `ESC % G` is UTF-8.
            1 if dataset == 90 => utf8 = value == b"\x1b%G",
            2 => values.push((dataset, value)),
            _ => {}
        }
    }
    let of = |wanted: u64| {
        values
            .iter()
            .filter(move |(dataset, _)| *dataset == wanted)
            .filter_map(|(_, value)| {
                clean(&if utf8 {
                    String::from_utf8_lossy(value).into_owned()
                } else {
                    text(value)
                })
            })
    };
    let artists: Vec<String> = of(80).collect();
    Iptc {
        title: of(5).next(),
        description: of(120).next(),
        artist: (!artists.is_empty()).then(|| artists.join(", ")),
        keywords: of(25).collect(),
        day: of(55).next(),
        time: of(60).next(),
    }
}

/// The next record's number, its dataset's number and its value.
fn dataset<'a>(bytes: &mut Bytes<'a>) -> Option<(u64, u64, &'a [u8])> {
    if bytes.uint(1)? != 0x1C {
        return None;
    }
    let (record, dataset) = (bytes.uint(1)?, bytes.uint(1)?);
    let mut length = bytes.uint(2)?;
    if length & 0x8000 != 0 {
        // An extended one: the length of the length.
        length = bytes.uint(length & 0x7FFF)?;
    }
    Some((record, dataset, bytes.take(length)?))
}

impl Iptc {
    /// When the content was made: `CCYYMMDD` with `HHMMSS`, which may have an offset
    /// (`±HHMM`); a day alone is its midnight in `zone`.
    pub(super) fn date(&self, zone: &TimeZone) -> Option<i64> {
        let day = self.day.as_deref().filter(|day| day.is_ascii())?;
        let day = format!("{}-{}-{}", day.get(..4)?, day.get(4..6)?, day.get(6..)?);
        let timed = self.time.as_deref().and_then(|time| {
            let mut moment = format!(
                "{day}T{}:{}:{}",
                time.get(..2)?,
                time.get(2..4)?,
                time.get(4..6)?
            );
            if time.len() > 6 {
                moment.push_str(&format!("{}:{}", time.get(6..9)?, time.get(9..)?));
            }
            xmp::date(&moment, zone)
        });
        timed.or_else(|| xmp::date(&day, zone))
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;

    /// One record 2 dataset, or, for 90, the character set.
    pub fn record(dataset: u8, value: &[u8]) -> Vec<u8> {
        let length = (value.len() as u16).to_be_bytes();
        let number = if dataset == 90 { 1 } else { 2 };
        [&[0x1C, number, dataset, length[0], length[1]], value].concat()
    }

    fn at(moment: &str) -> Option<i64> {
        Some(moment.parse::<jiff::Timestamp>().unwrap().as_millisecond())
    }

    #[test]
    fn the_title_the_description_and_every_artist_are_read() {
        let iptc = parse(
            &[
                record(0, &[0, 2]),
                record(5, b" Harbour\0"),
                record(80, b"Ann"),
                record(80, b"  "),
                record(80, b"Bo"),
                record(25, b"a keyword"),
                record(120, b"At dusk"),
            ]
            .concat(),
        );
        assert_eq!(iptc.title.as_deref(), Some("Harbour"));
        assert_eq!(iptc.description.as_deref(), Some("At dusk"));
        assert_eq!(iptc.artist.as_deref(), Some("Ann, Bo"));
        assert_eq!(iptc.keywords, ["a keyword"]);
        assert_eq!(parse(&record(5, b" ")), Iptc::default());
    }

    #[test]
    fn text_is_utf_8_when_said_or_valid_and_otherwise_latin_1() {
        let title = |records: &[Vec<u8>]| parse(&records.concat()).title.unwrap();
        assert_eq!(title(&[record(5, "Zoë".as_bytes())]), "Zoë");
        assert_eq!(title(&[record(5, b"Zo\xEB")]), "Zoë");
        assert_eq!(
            title(&[record(90, b"\x1b%G"), record(5, b"Zo\xEB")]),
            "Zo\u{FFFD}"
        );
    }

    #[test]
    fn a_day_and_a_time_are_a_moment_in_the_zone_unless_it_has_an_offset() {
        let berlin = TimeZone::get("Europe/Berlin").unwrap();
        let date = |day: &[u8], time: &[u8]| {
            parse(&[record(55, day), record(60, time)].concat()).date(&berlin)
        };
        assert_eq!(date(b"20210615", b"120000"), at("2021-06-15T10:00:00Z"));
        assert_eq!(
            date(b"20210615", b"120000-0500"),
            at("2021-06-15T17:00:00Z")
        );
        for no_time in [&b""[..], b"noon", b"250000", b"120000+1", b"12000\xEB"] {
            assert_eq!(date(b"20210615", no_time), at("2021-06-14T22:00:00Z"));
        }
        for no_day in [
            &b""[..],
            b"2021",
            b"20211315",
            b"2021061",
            b"2021\xEB\xEB\xEB\xEB",
        ] {
            assert_eq!(date(no_day, b"120000"), None);
        }
    }

    #[test]
    fn an_extended_length_is_read_and_one_past_the_end_ends_the_records() {
        let extended = [&[0x1C, 2, 5, 0x80, 4, 0, 0, 0, 3][..], b"abc"].concat();
        assert_eq!(parse(&extended).title.as_deref(), Some("abc"));
        for hostile in [
            &[0x1C, 2, 5, 0x80, 4, 0xFF, 0xFF, 0xFF, 0xFF][..],
            &[0x1C, 2, 5, 0xFF, 0xFF, 1, 2, 3],
            &[0x1C, 2, 5, 0x7F, 0xFF, 1, 2, 3],
        ] {
            assert_eq!(parse(hostile), Iptc::default());
            let after = [record(120, b"kept"), hostile.to_vec()].concat();
            assert_eq!(parse(&after).description.as_deref(), Some("kept"));
        }
        let whole = [record(5, b"Title"), record(80, b"Ann")].concat();
        for end in 0..whole.len() {
            let cut = parse(&whole[..end]);
            assert!(cut.title.is_none_or(|title| title == "Title"));
            assert_eq!(cut.artist, None);
        }
    }
}
