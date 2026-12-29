//! Reads a picture's XMP: RDF in XML, of which only the properties the probe wants are
//! looked at, and only as photo software writes them.

use jiff::civil::DateTime;
use jiff::tz::{Offset, TimeZone};
use roxmltree::{Document, Node, ParsingOptions};

use super::clean;

const RDF: &str = "http://www.w3.org/1999/02/22-rdf-syntax-ns#";
const DC: &str = "http://purl.org/dc/elements/1.1/";
const BASIC: &str = "http://ns.adobe.com/xap/1.0/";
const PHOTOSHOP: &str = "http://ns.adobe.com/photoshop/1.0/";
const EXIF: &str = "http://ns.adobe.com/exif/1.0/";
const NOTE: &str = "http://ns.adobe.com/xmp/note/";
const XML: &str = "http://www.w3.org/XML/1998/namespace";

/// The most nodes a packet may have.
const MAX_NODES: u32 = 100_000;

/// The most namespace declarations a packet may have. The parser gives every element
/// that declares one a copy of the list of all that are in scope, so a small packet of
/// many could take gigabytes.
const MAX_NAMESPACES: usize = 1000;

/// The most `=` between one `<` and the next, and so the most attributes an element may
/// have: the parser compares an element's attributes pairwise. No attribute's value can
/// hold a `<`, so what is between two holds one tag at most.
const MAX_ATTRIBUTES: usize = 5000;

/// What a packet says, each value trimmed and never blank.
#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct Xmp {
    pub title: Option<String>,
    pub description: Option<String>,
    /// Every creator, joined with commas.
    pub artist: Option<String>,
    pub keywords: Vec<String>,
    /// 1 to 5.
    pub rating: Option<u8>,
    /// When the picture was taken, or its content made, the first the better.
    pub taken: [Option<String>; 2],
    /// When the file was made, by a camera or by photo software.
    pub created: Option<String>,
    /// The GUID of the extended packet that goes with this one.
    pub extended: Option<String>,
}

impl Xmp {
    /// What this packet says, with what it lacks from `other`, and its keywords first.
    pub(super) fn filled_by(mut self, other: Xmp) -> Xmp {
        self.title = self.title.or(other.title);
        self.description = self.description.or(other.description);
        self.artist = self.artist.or(other.artist);
        self.keywords.extend(other.keywords);
        self.rating = self.rating.or(other.rating);
        let [original, content] = other.taken;
        self.taken[0] = self.taken[0].take().or(original);
        self.taken[1] = self.taken[1].take().or(content);
        self.created = self.created.or(other.created);
        self
    }
}

/// Reads a packet; `None` when it is not one, or holds more than any picture's does.
pub(super) fn parse(packet: &[u8]) -> Option<Xmp> {
    // Some writers end or pad it with NULs, which XML does not allow.
    let packet = std::str::from_utf8(packet).ok()?.trim_matches('\0');
    if packet.matches("xmlns").count() > MAX_NAMESPACES
        || packet
            .split('<')
            .any(|tag| tag.matches('=').count() > MAX_ATTRIBUTES)
    {
        return None;
    }
    let options = ParsingOptions {
        nodes_limit: MAX_NODES,
        ..ParsingOptions::default()
    };
    let document = Document::parse_with_options(packet, options).ok()?;
    let rdf = document
        .descendants()
        .find(|node| node.has_tag_name((RDF, "RDF")))?;
    let only = |namespace, name| Some(values(rdf, namespace, name).into_iter().next()?.text);
    Some(Xmp {
        title: alternative(values(rdf, DC, "title")),
        description: alternative(values(rdf, DC, "description")),
        artist: joined(values(rdf, DC, "creator")),
        keywords: values(rdf, DC, "subject")
            .into_iter()
            .map(|value| value.text)
            .collect(),
        rating: only(BASIC, "Rating").and_then(|text| rating(&text)),
        taken: [
            only(EXIF, "DateTimeOriginal"),
            only(PHOTOSHOP, "DateCreated"),
        ],
        created: only(BASIC, "CreateDate"),
        extended: only(NOTE, "HasExtendedXMP"),
    })
}

/// One value of a property, and whether it is its default among languages.
struct Value {
    text: String,
    is_default: bool,
}

/// The values of a property of the picture, less the blank ones: an attribute of a
/// top-level `rdf:Description`, or an element in one, which holds one value or a list.
fn values(rdf: Node<'_, '_>, namespace: &str, name: &str) -> Vec<Value> {
    let mut values = Vec::new();
    let mut add = |text: &str, is_default| {
        values.extend(clean(text).map(|text| Value { text, is_default }));
    };
    let descriptions = rdf
        .children()
        .filter(|node| node.has_tag_name((RDF, "Description")));
    for description in descriptions {
        if let Some(value) = description.attribute((namespace, name)) {
            add(value, false);
        }
        let elements = description
            .children()
            .filter(|node| node.has_tag_name((namespace, name)));
        for element in elements {
            let list = element.children().find(|node| {
                ["Alt", "Seq", "Bag"]
                    .iter()
                    .any(|list| node.has_tag_name((RDF, *list)))
            });
            let Some(list) = list else {
                add(&own_text(element), false);
                continue;
            };
            for entry in list
                .children()
                .filter(|node| node.has_tag_name((RDF, "li")))
            {
                let is_default = entry
                    .attribute((XML, "lang"))
                    .is_some_and(|language| language.eq_ignore_ascii_case("x-default"));
                add(&own_text(entry), is_default);
            }
        }
    }
    values
}

/// The text directly in `node`, which a comment may cut in parts.
fn own_text(node: Node<'_, '_>) -> String {
    node.children()
        .filter(Node::is_text)
        .filter_map(|part| part.text())
        .collect()
}

/// Of one text in several languages, the default, else the first.
fn alternative(mut values: Vec<Value>) -> Option<String> {
    let at = values
        .iter()
        .position(|value| value.is_default)
        .unwrap_or(0);
    (at < values.len()).then(|| values.swap_remove(at).text)
}

fn joined(values: Vec<Value>) -> Option<String> {
    let texts: Vec<String> = values.into_iter().map(|value| value.text).collect();
    (!texts.is_empty()).then(|| texts.join(", "))
}

/// A rating of 1 to 5, a decimal rounded. 0 is none, and -1 a rejected picture.
fn rating(text: &str) -> Option<u8> {
    let rounded = text.parse::<f64>().ok()?.round();
    (1.0..=5.0).contains(&rounded).then_some(rounded as u8)
}

/// An XMP date, `YYYY[-MM[-DD[Thh:mm[:ss[.s]][Z|±hh:mm]]]]`, in milliseconds since the
/// epoch: what is missing is the earliest, and one without an offset is read in `zone`.
/// Year 1, which some software writes for no date, and year 0 are none.
pub(super) fn date(text: &str, zone: &TimeZone) -> Option<i64> {
    let (day, time) = match text.split_once('T') {
        Some((day, time)) => (day, Some(time)),
        None => (text, None),
    };
    let parts: Vec<&str> = day.split('-').collect();
    let (year, month, day) = match (parts.as_slice(), time) {
        ([year], None) => (*year, "01", "01"),
        ([year, month], None) => (*year, *month, "01"),
        ([year, month, day], _) => (*year, *month, *day),
        _ => return None,
    };
    let (clock, offset) = match time {
        Some(time) => split_offset(time)?,
        None => ("00:00", None),
    };
    let (minutes, seconds) = match clock.match_indices(':').nth(1) {
        Some((at, _)) => (&clock[..at], &clock[at + 1..]),
        None => (clock, "00"),
    };
    let (hour, minute) = minutes.split_once(':')?;
    let (second, fraction) = seconds.split_once('.').unwrap_or((seconds, "0"));
    if fraction.is_empty() || !fraction.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    // Its first nine digits are the nanoseconds.
    let nanosecond = format!("{fraction:0<9.9}").parse().ok()?;
    let moment = DateTime::new(
        number(year, 4).filter(|year| *year > 1)?,
        number(month, 2)?.try_into().ok()?,
        number(day, 2)?.try_into().ok()?,
        number(hour, 2)?.try_into().ok()?,
        number(minute, 2)?.try_into().ok()?,
        number(second, 2)?.try_into().ok()?,
        nanosecond,
    )
    .ok()?;
    let moment = match offset {
        Some(offset) => offset.to_timestamp(moment),
        None => zone.to_timestamp(moment),
    };
    Some(moment.ok()?.as_millisecond())
}

/// The clock and the offset of a time that may end with one.
fn split_offset(time: &str) -> Option<(&str, Option<Offset>)> {
    if let Some(clock) = time.strip_suffix('Z') {
        return Some((clock, Some(Offset::UTC)));
    }
    let Some(at) = time.find(['+', '-']) else {
        return Some((time, None));
    };
    let (hours, minutes) = time[at + 1..].split_once(':')?;
    let minutes = i32::from(number(minutes, 2).filter(|minutes| *minutes < 60)?);
    let seconds = (i32::from(number(hours, 2)?) * 60 + minutes) * 60;
    let sign = if time[at..].starts_with('-') { -1 } else { 1 };
    Some((
        &time[..at],
        Some(Offset::from_seconds(sign * seconds).ok()?),
    ))
}

/// `text` as a number, if it is exactly `digits` digits.
fn number(text: &str, digits: usize) -> Option<i16> {
    (text.len() == digits && text.bytes().all(|byte| byte.is_ascii_digit()))
        .then(|| text.parse().ok())
        .flatten()
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;

    /// A packet of one description with these attributes and elements.
    pub fn packet(attributes: &str, elements: &str) -> String {
        format!(
            "<?xpacket begin='\u{FEFF}' id='W5M0MpCehiHzreSzNTczkc9d'?>\
             <x:xmpmeta xmlns:x='adobe:ns:meta/'><rdf:RDF xmlns:rdf='{RDF}'>\
             <rdf:Description rdf:about='' xmlns:dc='{DC}' xmlns:xmp='{BASIC}' \
             xmlns:photoshop='{PHOTOSHOP}' xmlns:exif='{EXIF}' {attributes}>{elements}\
             </rdf:Description></rdf:RDF></x:xmpmeta>\n   <?xpacket end='w'?>"
        )
    }

    fn read(attributes: &str, elements: &str) -> Xmp {
        parse(packet(attributes, elements).as_bytes()).unwrap()
    }

    #[test]
    fn a_property_is_an_attribute_or_an_element_by_its_namespace_whatever_the_prefix() {
        let attributes = read("xmp:Rating='4' photoshop:DateCreated='2020'", "");
        assert_eq!(attributes.rating, Some(4));
        assert_eq!(attributes.taken, [None, Some("2020".into())]);
        let elements = read(
            "",
            "<xmp:Rating> 3 </xmp:Rating><exif:DateTimeOriginal>2019</exif:DateTimeOriginal>\
             <xmp:CreateDate>2018</xmp:CreateDate>",
        );
        assert_eq!(elements.rating, Some(3));
        assert_eq!(elements.taken, [Some("2019".into()), None]);
        assert_eq!(elements.created.as_deref(), Some("2018"));
        // Another prefix for the namespace, and the usual prefix for another one.
        let renamed = read(
            "xmlns:a='http://ns.adobe.com/xap/1.0/' a:Rating='2'",
            "<xmp:Rating xmlns:xmp='urn:other'>5</xmp:Rating>",
        );
        assert_eq!(renamed.rating, Some(2));
    }

    #[test]
    fn a_property_is_looked_for_in_every_top_level_description_and_no_deeper() {
        let two = format!(
            "<rdf:RDF xmlns:rdf='{RDF}' xmlns:dc='{DC}'><rdf:Description dc:title=' '/>\
             <rdf:Description><dc:title>Second</dc:title></rdf:Description></rdf:RDF>"
        );
        assert_eq!(
            parse(two.as_bytes()).unwrap().title.as_deref(),
            Some("Second")
        );
        let deeper = read(
            "",
            "<dc:source><rdf:Description><dc:title>Of the source</dc:title></rdf:Description>\
             </dc:source>",
        );
        assert_eq!(deeper, Xmp::default());
    }

    #[test]
    fn a_text_in_languages_gives_its_default_else_its_first() {
        let title = |entries: &str| {
            read(
                "",
                &format!("<dc:title><rdf:Alt>{entries}</rdf:Alt></dc:title>"),
            )
            .title
        };
        let german = "<rdf:li xml:lang='de'>Hafen</rdf:li>";
        let default = "<rdf:li xml:lang='x-default'>Harbour</rdf:li>";
        assert_eq!(
            title(&format!("{german}{default}")).as_deref(),
            Some("Harbour")
        );
        assert_eq!(title(german).as_deref(), Some("Hafen"));
        let blank = "<rdf:li xml:lang='x-default'> </rdf:li>";
        assert_eq!(title(&format!("{blank}{german}")).as_deref(), Some("Hafen"));
        assert_eq!(title(""), None);
        assert_eq!(
            read("", "<dc:title>Plain &amp; <!-- cut -->simple</dc:title>")
                .title
                .as_deref(),
            Some("Plain & simple")
        );
    }

    #[test]
    fn creators_are_joined_with_commas() {
        let artist = |entries: &str| {
            read(
                "",
                &format!("<dc:creator><rdf:Seq>{entries}</rdf:Seq></dc:creator>"),
            )
            .artist
        };
        assert_eq!(
            artist("<rdf:li>Ann</rdf:li><rdf:li> </rdf:li><rdf:li>Bo</rdf:li>").as_deref(),
            Some("Ann, Bo")
        );
        assert_eq!(artist("<rdf:li/>"), None);
    }

    #[test]
    fn keywords_are_a_bag_an_attribute_or_one_text() {
        let keywords = |attributes: &str, elements: &str| read(attributes, elements).keywords;
        let bag = "<dc:subject><rdf:Bag><rdf:li>Heron</rdf:li><rdf:li> </rdf:li>\
                   <rdf:li> Animals|Birds </rdf:li></rdf:Bag></dc:subject>";
        assert_eq!(keywords("", bag), ["Heron", "Animals|Birds"]);
        assert_eq!(keywords("dc:subject='Heron'", ""), ["Heron"]);
        assert_eq!(keywords("", "<dc:subject>Heron</dc:subject>"), ["Heron"]);
    }

    #[test]
    fn a_rating_is_one_to_five_rounded_and_zero_and_rejected_are_none() {
        for (text, stars) in [
            ("1", Some(1)),
            ("5", Some(5)),
            ("5.0", Some(5)),
            ("3.5", Some(4)),
            ("0.4", None),
            ("0", None),
            ("-1", None),
            ("6", None),
            ("99999999999", None),
            ("NaN", None),
            ("inf", None),
            ("good", None),
        ] {
            assert_eq!(rating(text), stars, "{text}");
        }
    }

    #[test]
    fn a_date_may_lack_parts_and_an_offset() {
        let berlin = TimeZone::get("Europe/Berlin").unwrap();
        for (text, moment) in [
            ("2021", "2020-12-31T23:00:00Z"),
            ("2021-06", "2021-05-31T22:00:00Z"),
            ("2021-06-15", "2021-06-14T22:00:00Z"),
            ("2021-06-15T12:30", "2021-06-15T10:30:00Z"),
            ("2021-06-15T12:30:15", "2021-06-15T10:30:15Z"),
            ("2021-06-15T12:30:15.5", "2021-06-15T10:30:15.5Z"),
            ("2021-06-15T12:30:15.1239999999", "2021-06-15T10:30:15.123Z"),
            ("2021-06-15T12:30Z", "2021-06-15T12:30:00Z"),
            ("2021-06-15T12:30:15-05:30", "2021-06-15T18:00:15Z"),
            ("2021-06-15T12:30:15.25+01:00", "2021-06-15T11:30:15.25Z"),
        ] {
            assert_eq!(
                date(text, &berlin),
                Some(moment.parse::<jiff::Timestamp>().unwrap().as_millisecond()),
                "{text}"
            );
        }
        for bad in [
            "",
            "21",
            "2021-6",
            "2021-13",
            "0000-00-00",
            "2021-02-30",
            "2021-06-15-01",
            "2021-06T12:30",
            "2021:06:15T12:30:00",
            "2021-06-15T",
            "2021-06-15T12",
            "2021-06-15T25:00",
            "2021-06-15T12:30:15.",
            "2021-06-15T12:30:15.x",
            "2021-06-15T12:30+",
            "2021-06-15T12:30+99:00",
            "2021-06-15T12:30+01:60",
            "+021-06-15",
            "2021-06-15T12:30:15:00",
            "２０21",
        ] {
            assert_eq!(date(bad, &berlin), None, "{bad}");
        }
    }

    #[test]
    fn what_is_not_a_packet_is_none() {
        assert_eq!(parse(b""), None);
        assert_eq!(parse(b"\xFF\xFE<\0"), None);
        assert_eq!(parse(b"<rdf:RDF>"), None);
        let whole = packet("xmp:Rating='4'", "");
        for end in (0..whole.len()).filter(|end| whole.is_char_boundary(*end)) {
            let cut = parse(&whole.as_bytes()[..end]);
            assert!(cut.is_none_or(|xmp| xmp.rating == Some(4)), "{end}");
        }
        // Padded with NULs, it is one.
        let padded = format!("{whole}\0\0");
        assert_eq!(parse(padded.as_bytes()).unwrap().rating, Some(4));
    }

    #[test]
    fn a_date_in_year_1_or_before_is_none_and_an_old_one_is_kept() {
        let utc = TimeZone::UTC;
        for none in ["0001", "0001-01-01", "0001-01-01T00:00:00Z", "0000-01-01"] {
            assert_eq!(date(none, &utc), None, "{none}");
        }
        for old in ["0002-01-01", "1503-06-01"] {
            assert!(date(old, &utc).is_some(), "{old}");
        }
    }

    #[test]
    fn an_element_of_very_many_attributes_is_none_and_many_elements_of_some_are_read() {
        let attributes =
            |count: usize| -> String { (0..count).map(|n| format!("a{n}='' ")).collect() };
        let one = packet("xmp:Rating='4'", &format!("<b {}/>", attributes(5001)));
        assert_eq!(parse(one.as_bytes()), None);
        // An edit history has many in all.
        let history = format!("<b {}/>", attributes(10)).repeat(2000);
        let many = packet("xmp:Rating='4'", &history);
        assert_eq!(parse(many.as_bytes()).unwrap().rating, Some(4));
    }

    #[test]
    fn deep_nesting_under_the_node_limit_is_parsed_without_a_stack_overflow() {
        let nested = packet(
            "xmp:Rating='4'",
            &format!("{}{}", "<a>".repeat(90_000), "</a>".repeat(90_000)),
        );
        assert_eq!(parse(nested.as_bytes()).unwrap().rating, Some(4));
    }

    #[test]
    fn hostile_xml_is_none() {
        let entities = format!(
            "<!DOCTYPE x [<!ENTITY a 'aaaaaaaaaa'><!ENTITY b '&a;&a;&a;&a;&a;&a;&a;&a;'>]>{}",
            packet("xmp:Rating='4'", "<dc:title>&b;</dc:title>")
                .split_once("?>")
                .unwrap()
                .1
        );
        assert_eq!(parse(entities.as_bytes()), None);
        let nested = packet(
            "xmp:Rating='4'",
            &format!("{}{}", "<a>".repeat(100_000), "</a>".repeat(100_000)),
        );
        assert_eq!(parse(nested.as_bytes()), None);
        // Each of many elements would be given the list of the many namespaces.
        let declared: String = (0..60_000).map(|n| format!("xmlns:n{n}='{n}' ")).collect();
        let namespaces = packet(&declared, &"<a xmlns:z='z'/>".repeat(90_000));
        assert_eq!(parse(namespaces.as_bytes()), None);
    }
}
