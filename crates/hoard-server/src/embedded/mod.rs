//! What a picture's, an animation's or a video's file says of itself: its title,
//! description, artist, rating, date and keywords, read from its XMP, its IPTC and its
//! EXIF (docs/design/server.md, "Probing"; decision 0092). The `probe` job fills an item's empty fields from it, and
//! tags it by the keywords.
//!
//! The file is anyone's. What does not parse says nothing, and is never an error.

mod container;
mod iptc;
pub mod vorbis;
mod xmp;

use std::collections::HashSet;
use std::fs::File;
use std::path::Path;

use container::Packets;
use exif::{Context, Exif, In, Tag, Value};
use jiff::tz::TimeZone;

use crate::{fields, probe};

/// Windows' title, in UTF-16.
const XP_TITLE: Tag = Tag(Context::Tiff, 0x9C9B);

/// Where a TIFF keeps its XMP and its IPTC.
const TIFF_XMP: Tag = Tag(Context::Tiff, 700);
const TIFF_IPTC: Tag = Tag(Context::Tiff, 33723);

/// The descriptions cameras write into every picture, in lower case. Photo software copies
/// them from the EXIF into XMP and IPTC.
const WRITTEN_BY_CAMERAS: [&str; 8] = [
    "olympus digital camera",
    "sony dsc",
    "konica minolta digital camera",
    "minolta digital camera",
    "samsung camera pictures",
    "samsung",
    "digital camera",
    "default",
];

/// The most keywords of one picture that are looked at.
const MAX_KEYWORDS: usize = 1000;

/// How the path that DJI's cameras write as a description starts, in lower case.
const CAMERA_PATH: &str = "dcim\\";

/// What a file says of itself. A text is trimmed and never blank.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Embedded {
    pub title: Option<String>,
    pub description: Option<String>,
    pub artist: Option<String>,
    /// 1 to 5.
    pub rating: Option<u8>,
    /// Milliseconds since the Unix epoch.
    pub date: Option<i64>,
    /// XMP's, then IPTC's, each once, at most [`MAX_KEYWORDS`].
    pub keywords: Vec<String>,
}

/// Reads the file at `path`, a picture or an animation with `exif` for its EXIF, or, with
/// `video`, a video of the MP4 family, of which only XMP is read. Each field is the first
/// there is of its XMP, its IPTC and its EXIF, but the date, which is the EXIF's first,
/// and the keywords, which are every one of XMP's and IPTC's. A date without an offset
/// is read in `zone`. Reads the file on this thread.
pub fn of_file(path: &Path, video: bool, exif: Option<&Exif>, zone: &TimeZone) -> Embedded {
    let mut file = File::open(path).ok();
    let mut found = match &mut file {
        Some(file) if video => Packets::of_xmp(container::video_xmp(file)),
        Some(file) => container::packets(file),
        None => Packets::default(),
    };
    let in_exif = |tag| exif.and_then(|exif| tag_bytes(exif, tag));
    let mut xmp = found
        .xmp
        .take()
        .or_else(|| in_exif(TIFF_XMP))
        .and_then(|packet| xmp::parse(&packet))
        .unwrap_or_default();
    if let Some(guid) = xmp.extended.take()
        && let Some(more) = file
            .as_mut()
            .and_then(|file| found.extended(file, &guid))
            .and_then(|packet| xmp::parse(&packet))
    {
        // What is of no use in the standard packet is what it lacks.
        drop_unusable(&mut xmp, zone);
        xmp = xmp.filled_by(more);
    }
    let iptc = found
        .iptc
        .or_else(|| in_exif(TIFF_IPTC))
        .map(|records| iptc::parse(&records))
        .unwrap_or_default();
    let ascii = |tag| exif.and_then(|exif| exif_text(exif, tag));
    let in_range = |at: &i64| fields::DATES.contains(at);
    let xmp_date = |text: &Option<String>| xmp::date(text.as_deref()?, zone).filter(in_range);
    Embedded {
        title: xmp
            .title
            .or(iptc.title.clone())
            .or_else(|| exif.and_then(xp_title)),
        description: [
            xmp.description,
            iptc.description.clone(),
            ascii(Tag::ImageDescription),
        ]
        .into_iter()
        .flatten()
        .find(|text| !is_written_by_cameras(text)),
        artist: xmp
            .artist
            .or(iptc.artist.clone())
            .or_else(|| ascii(Tag::Artist)),
        rating: xmp.rating,
        date: exif
            .and_then(|exif| probe::exif_date(exif, zone))
            .or_else(|| xmp.taken.iter().find_map(xmp_date))
            .or_else(|| iptc.date(zone).filter(in_range))
            .or_else(|| xmp_date(&xmp.created)),
        keywords: each_once(xmp.keywords.into_iter().chain(iptc.keywords)),
    }
}

/// Takes out of `xmp` a description a camera writes, and each date that does not parse or
/// is outside [`fields::DATES`].
fn drop_unusable(xmp: &mut xmp::Xmp, zone: &TimeZone) {
    xmp.description = xmp
        .description
        .take()
        .filter(|text| !is_written_by_cameras(text));
    for date in xmp.taken.iter_mut().chain([&mut xmp.created]) {
        *date = date
            .take()
            .filter(|text| xmp::date(text, zone).is_some_and(|at| fields::DATES.contains(&at)));
    }
}

/// Whether the HEIF or AVIF at `path` is shown turned a quarter; `None` when it is no
/// HEIF, or does not parse. Reads the file on this thread.
pub fn quarter_turned(path: &Path) -> Option<bool> {
    container::quarter_turned(File::open(path).ok()?)
}

/// The first [`MAX_KEYWORDS`] of `keywords`, without repeats.
fn each_once(keywords: impl Iterator<Item = String>) -> Vec<String> {
    let mut seen = HashSet::new();
    keywords
        .filter(|keyword| seen.insert(keyword.clone()))
        .take(MAX_KEYWORDS)
        .collect()
}

/// `text` without NULs and trimmed; `None` when nothing is left.
fn clean(text: &str) -> Option<String> {
    let text = text.replace('\0', "");
    let text = text.trim();
    (!text.is_empty()).then(|| text.to_owned())
}

/// Text whose encoding nothing says: UTF-8 if it is valid, else Latin-1.
fn text(bytes: &[u8]) -> String {
    match std::str::from_utf8(bytes) {
        Ok(text) => text.to_owned(),
        Err(_) => bytes.iter().map(|byte| char::from(*byte)).collect(),
    }
}

/// Whether a camera writes `description` by itself, into every picture.
fn is_written_by_cameras(description: &str) -> bool {
    let description = description.to_ascii_lowercase();
    WRITTEN_BY_CAMERAS.contains(&description.as_str()) || description.starts_with(CAMERA_PATH)
}

/// The first text of an ASCII tag that is not blank.
fn exif_text(exif: &Exif, tag: Tag) -> Option<String> {
    match &exif.get_field(tag, In::PRIMARY)?.value {
        Value::Ascii(values) => values.iter().find_map(|value| clean(&text(value))),
        _ => None,
    }
}

fn xp_title(exif: &Exif) -> Option<String> {
    let bytes = tag_bytes(exif, XP_TITLE)?;
    let units: Vec<u16> = bytes
        .as_chunks()
        .0
        .iter()
        .map(|pair| u16::from_le_bytes(*pair))
        .collect();
    clean(&String::from_utf16_lossy(&units))
}

/// The bytes of a tag that holds a block of them. Some software, Photoshop among it,
/// says that a TIFF's IPTC is made of 32-bit numbers. One larger than a packet may be is
/// none.
fn tag_bytes(exif: &Exif, tag: Tag) -> Option<Vec<u8>> {
    let fits = |length: usize| length as u64 <= container::MAX_PACKET;
    match &exif.get_field(tag, In::PRIMARY)?.value {
        Value::Byte(bytes) | Value::Undefined(bytes, _) if fits(bytes.len()) => Some(bytes.clone()),
        Value::Long(numbers) if fits(numbers.len().saturating_mul(4)) => {
            let to_bytes = if exif.little_endian() {
                u32::to_le_bytes
            } else {
                u32::to_be_bytes
            };
            Some(
                numbers
                    .iter()
                    .flat_map(|number| to_bytes(*number))
                    .collect(),
            )
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::container::tests::{
        GUID, a_gif, a_heif, a_jpeg, a_jpeg_extended, a_mov, a_png, a_webp, an_animated_webp,
        an_mp4,
    };
    use super::iptc::tests::record;
    use super::xmp::tests::packet;
    use super::*;
    use crate::scratch::Scratch;

    /// A TIFF of `fields`, which is what an EXIF block is too.
    fn tiff(fields: Vec<(Tag, Value)>, little_endian: bool) -> Vec<u8> {
        let fields: Vec<_> = fields
            .into_iter()
            .map(|(tag, value)| exif::Field {
                tag,
                ifd_num: In::PRIMARY,
                value,
            })
            .collect();
        let mut writer = exif::experimental::Writer::new();
        for field in &fields {
            writer.push_field(field);
        }
        let mut tiff = std::io::Cursor::new(Vec::new());
        writer.write(&mut tiff, little_endian).unwrap();
        tiff.into_inner()
    }

    fn ascii(text: &str) -> Value {
        Value::Ascii(vec![text.as_bytes().to_vec()])
    }

    fn utf16(text: &str) -> Value {
        Value::Byte(
            text.encode_utf16()
                .chain([0])
                .flat_map(u16::to_le_bytes)
                .collect(),
        )
    }

    /// What a file of `bytes` with the EXIF `fields` says.
    fn read(bytes: &[u8], fields: Vec<(Tag, Value)>) -> Embedded {
        let exif = (!fields.is_empty())
            .then(|| exif::Reader::new().read_raw(tiff(fields, false)).unwrap());
        let scratch = Scratch::new();
        let path = scratch.path().join("picture");
        std::fs::write(&path, bytes).unwrap();
        of_file(&path, false, exif.as_ref(), &TimeZone::UTC)
    }

    fn at(moment: &str) -> Option<i64> {
        Some(moment.parse::<jiff::Timestamp>().unwrap().as_millisecond())
    }

    fn some(text: &str) -> Option<String> {
        Some(text.to_owned())
    }

    fn full_xmp() -> String {
        packet(
            "xmp:Rating='4' xmp:CreateDate='2004'",
            "<dc:title>XMP title</dc:title><dc:description>XMP text</dc:description>\
             <dc:creator>XMP artist</dc:creator>",
        )
    }

    fn full_iptc() -> Vec<u8> {
        [
            record(5, b"IPTC title"),
            record(55, b"20030101"),
            record(80, b"IPTC artist"),
            record(120, b"IPTC text"),
        ]
        .concat()
    }

    fn full_exif() -> Vec<(Tag, Value)> {
        vec![
            (XP_TITLE, utf16("EXIF título")),
            (Tag::ImageDescription, ascii("EXIF text")),
            (Tag::Artist, ascii(" EXIF artist ")),
        ]
    }

    #[test]
    fn a_text_comes_from_xmp_then_iptc_then_exif() {
        let texts = |read: Embedded| (read.title, read.description, read.artist, read.rating);
        assert_eq!(
            texts(read(
                &a_jpeg(full_xmp().as_bytes(), &full_iptc()),
                full_exif()
            )),
            (
                some("XMP title"),
                some("XMP text"),
                some("XMP artist"),
                Some(4)
            )
        );
        assert_eq!(
            texts(read(&a_jpeg(b"not XMP", &full_iptc()), full_exif())),
            (
                some("IPTC title"),
                some("IPTC text"),
                some("IPTC artist"),
                None
            )
        );
        assert_eq!(
            texts(read(&a_jpeg(b"", b""), full_exif())),
            (
                some("EXIF título"),
                some("EXIF text"),
                some("EXIF artist"),
                None
            )
        );
        // Each field by itself: a blank one is none.
        let mixed = read(
            &a_jpeg(
                packet("", "<dc:title> </dc:title><dc:creator>Ann</dc:creator>").as_bytes(),
                &record(5, b"IPTC title"),
            ),
            full_exif(),
        );
        assert_eq!(
            texts(mixed),
            (some("IPTC title"), some("EXIF text"), some("Ann"), None)
        );
        assert_eq!(read(b"", vec![]), Embedded::default());
    }

    #[test]
    fn keywords_are_xmps_and_iptcs_together_each_once() {
        let xmp = |entries: &str| {
            let subject = format!("<dc:subject><rdf:Bag>{entries}</rdf:Bag></dc:subject>");
            packet("", &subject).into_bytes()
        };
        let iptc = [
            record(25, b"Harbour"),
            record(25, b" "),
            record(25, b"Dusk"),
            record(25, b"Dusk"),
        ]
        .concat();
        let both = xmp("<rdf:li>Heron</rdf:li><rdf:li>Harbour</rdf:li>");
        assert_eq!(
            read(&a_jpeg(&both, &iptc), vec![]).keywords,
            ["Heron", "Harbour", "Dusk"]
        );
    }

    #[test]
    fn keywords_past_the_thousandth_are_ignored() {
        // A repeat is not counted.
        let iptc: Vec<u8> = std::iter::once(0)
            .chain(0..1001)
            .flat_map(|n| record(25, n.to_string().as_bytes()))
            .collect();
        let keywords = read(&a_jpeg(b"", &iptc), vec![]).keywords;
        assert_eq!(keywords.len(), 1000);
        assert_eq!(keywords.last(), some("999").as_ref());
    }

    #[test]
    fn a_date_comes_from_exif_then_when_it_was_taken_then_when_the_file_was_made() {
        let taken = (Tag::DateTimeOriginal, ascii("2000:01:01 00:00:00"));
        let xmp = |attributes: &str| packet(attributes, "").into_bytes();
        let original = "exif:DateTimeOriginal='2001'";
        let content = "photoshop:DateCreated='2002'";
        let created = "xmp:CreateDate='2004'";
        let iptc = record(55, b"20030101");
        let all = a_jpeg(&xmp(&format!("{created} {content} {original}")), &iptc);
        assert_eq!(read(&all, vec![taken]).date, at("2000-01-01T00:00:00Z"));
        assert_eq!(read(&all, vec![]).date, at("2001-01-01T00:00:00Z"));
        // One that does not parse is passed over.
        let bad = "exif:DateTimeOriginal='soon'";
        for (attributes, iptc, year) in [
            (format!("{created} {content}"), &iptc[..], 2002),
            (format!("{created} {content} {bad}"), &iptc[..], 2002),
            (created.to_owned(), &iptc[..], 2003),
            (created.to_owned(), b"", 2004),
        ] {
            let file = a_jpeg(&xmp(&attributes), iptc);
            assert_eq!(
                read(&file, vec![]).date,
                at(&format!("{year}-01-01T00:00:00Z")),
                "{attributes}"
            );
        }
    }

    #[test]
    fn a_date_outside_the_years_1_to_9999_is_passed_over() {
        let taken = (Tag::DateTimeOriginal, ascii("0000:01:01 00:00:00"));
        let xmp = packet("exif:DateTimeOriginal='0000' xmp:CreateDate='2004'", "");
        let file = a_jpeg(xmp.as_bytes(), &record(55, b"00000101"));
        assert_eq!(read(&file, vec![taken]).date, at("2004-01-01T00:00:00Z"));
    }

    #[test]
    fn an_exif_date_that_is_no_usable_moment_falls_to_when_it_was_digitized() {
        let file = a_jpeg(packet("xmp:CreateDate='2004'", "").as_bytes(), b"");
        for original in [
            "0000:01:01 00:00:00",
            "0000:00:00 00:00:00",
            "0001:01:01 00:00:00",
            "soon",
        ] {
            let dates = |digitized| {
                vec![
                    (Tag::DateTimeOriginal, ascii(original)),
                    (Tag::DateTimeDigitized, ascii(digitized)),
                ]
            };
            assert_eq!(
                read(&file, dates("2001:01:01 00:00:00")).date,
                at("2001-01-01T00:00:00Z"),
                "{original}"
            );
            // Then the next source.
            assert_eq!(
                read(&file, dates("0000:00:00 00:00:00")).date,
                at("2004-01-01T00:00:00Z"),
                "{original}"
            );
        }
    }

    #[test]
    fn xmp_is_read_from_every_container() {
        let xmp = full_xmp();
        let xmp = xmp.as_bytes();
        for file in [
            a_jpeg(xmp, b""),
            a_png(xmp),
            a_webp(xmp),
            a_heif(xmp, false),
            a_heif(xmp, true),
        ] {
            assert_eq!(read(&file, vec![]).title, some("XMP title"));
        }
    }

    #[test]
    fn xmp_fills_an_item_from_an_animation_and_a_video() {
        let xmp = packet(
            "xmp:Rating='4' xmp:CreateDate='2004'",
            "<dc:title>XMP title</dc:title><dc:description>XMP text</dc:description>\
             <dc:creator>XMP artist</dc:creator>\
             <dc:subject><rdf:Bag><rdf:li>Heron</rdf:li></rdf:Bag></dc:subject>",
        );
        let xmp = xmp.as_bytes();
        let whole = Embedded {
            title: some("XMP title"),
            description: some("XMP text"),
            artist: some("XMP artist"),
            rating: Some(4),
            date: at("2004-01-01T00:00:00Z"),
            keywords: vec!["Heron".into()],
        };
        // An animated AVIF's XMP is an item of its `meta` box, as a HEIF's is.
        let mut avis = a_heif(xmp, false);
        avis[8..12].copy_from_slice(b"avis");
        for file in [an_animated_webp(xmp), a_gif(xmp), avis] {
            assert_eq!(read(&file, vec![]), whole);
        }
        for file in [an_mp4(xmp), a_mov(xmp)] {
            let scratch = Scratch::new();
            let path = scratch.path().join("video");
            std::fs::write(&path, file).unwrap();
            assert_eq!(of_file(&path, true, None, &TimeZone::UTC), whole);
        }
    }

    #[test]
    fn extended_xmp_fills_what_the_standard_packet_lacks() {
        let subject = |name: &str| {
            format!("<dc:subject><rdf:Bag><rdf:li>{name}</rdf:li></rdf:Bag></dc:subject>")
        };
        let note = format!("xmlns:n='http://ns.adobe.com/xmp/note/' n:HasExtendedXMP='{GUID}'");
        let standard = packet(
            &note,
            &format!("<dc:title>Standard</dc:title>{}", subject("Heron")),
        );
        let extended = packet(
            "xmp:Rating='2'",
            &format!(
                "<dc:title>Extended</dc:title><dc:creator>Ann</dc:creator>{}",
                subject("Harbour")
            ),
        );
        let read_of = |standard: &str| {
            read(
                &a_jpeg_extended(standard.as_bytes(), extended.as_bytes()),
                vec![],
            )
        };
        let found = read_of(&standard);
        assert_eq!(found.title, some("Standard"));
        assert_eq!(found.artist, some("Ann"));
        assert_eq!(found.rating, Some(2));
        assert_eq!(found.keywords, ["Heron", "Harbour"]);
        // Named by no standard packet, it is not read.
        assert_eq!(read_of(&packet("", "")), Embedded::default());
    }

    #[test]
    fn what_the_standard_packet_cannot_give_the_extended_one_does() {
        let note = format!("xmlns:n='http://ns.adobe.com/xmp/note/' n:HasExtendedXMP='{GUID}'");
        let standard = packet(
            &format!("{note} exif:DateTimeOriginal='soon' xmp:CreateDate='never'"),
            "<dc:description>SONY DSC</dc:description>",
        );
        let extended = packet(
            "exif:DateTimeOriginal='2001' xmp:CreateDate='2004'",
            "<dc:description>By the sea</dc:description>",
        );
        let found = read(
            &a_jpeg_extended(standard.as_bytes(), extended.as_bytes()),
            vec![],
        );
        assert_eq!(found.description, some("By the sea"));
        assert_eq!(found.date, at("2001-01-01T00:00:00Z"));
    }

    #[test]
    fn a_tiffs_xmp_and_iptc_are_its_tags() {
        let xmp = full_xmp().into_bytes();
        for (xmp, title) in [
            (Value::Byte(xmp.clone()), "XMP title"),
            (Value::Undefined(xmp, 0), "XMP title"),
            (Value::Byte(b"not XMP".to_vec()), "IPTC title"),
        ] {
            let iptc = Value::Undefined(full_iptc(), 0);
            let found = read(b"II*\0", vec![(TIFF_XMP, xmp), (TIFF_IPTC, iptc)]);
            assert_eq!(found.title, some(title));
        }
        // IPTC said to be 32-bit numbers, in either byte order.
        let mut iptc = full_iptc();
        iptc.resize(iptc.len().next_multiple_of(4), 0);
        for little_endian in [true, false] {
            let from_bytes = if little_endian {
                u32::from_le_bytes
            } else {
                u32::from_be_bytes
            };
            let numbers = iptc
                .as_chunks()
                .0
                .iter()
                .map(|four| from_bytes(*four))
                .collect();
            let block = tiff(vec![(TIFF_IPTC, Value::Long(numbers))], little_endian);
            let exif = exif::Reader::new().read_raw(block).unwrap();
            let scratch = crate::scratch::Scratch::new();
            let empty = scratch.path().join("empty");
            std::fs::write(&empty, b"").unwrap();
            let found = of_file(&empty, false, Some(&exif), &TimeZone::UTC);
            assert_eq!(found.title, some("IPTC title"));
        }
    }

    #[test]
    fn an_exif_description_a_camera_writes_by_itself_is_none() {
        let description =
            |text: &str| read(b"", vec![(Tag::ImageDescription, ascii(text))]).description;
        for written in [
            "OLYMPUS DIGITAL CAMERA         ",
            "SONY DSC",
            "sony dsc",
            "KONICA MINOLTA DIGITAL CAMERA",
            "MINOLTA DIGITAL CAMERA",
            "SAMSUNG CAMERA PICTURES",
            "SAMSUNG",
            "DIGITAL CAMERA",
            "DCIM\\100MEDIA\\DJI_0001.JPG",
            "default",
            "   ",
        ] {
            assert_eq!(description(written), None, "{written}");
        }
        for kept in ["My SONY DSC", "Samsung building", "DCIM"] {
            assert_eq!(description(kept), some(kept));
        }
    }

    #[test]
    fn a_description_a_camera_writes_is_skipped_in_every_source_for_the_next() {
        let xmp = |text: &str| {
            packet("", &format!("<dc:description>{text}</dc:description>")).into_bytes()
        };
        let exif = |text: &str| vec![(Tag::ImageDescription, ascii(text))];
        let camera = "OLYMPUS DIGITAL CAMERA";
        let iptc = record(120, b"IPTC text");
        let by_camera = record(120, b"SONY DSC ");
        for (xmp, iptc, exif, description) in [
            (xmp(camera), &iptc, exif("EXIF text"), some("IPTC text")),
            (
                xmp(camera),
                &by_camera,
                exif("EXIF text"),
                some("EXIF text"),
            ),
            (xmp("XMP text"), &by_camera, exif(camera), some("XMP text")),
            (xmp(camera), &by_camera, exif(camera), None),
        ] {
            assert_eq!(read(&a_jpeg(&xmp, iptc), exif).description, description);
        }
    }

    #[test]
    fn a_tag_over_the_size_of_a_packet_is_none() {
        let limit = container::MAX_PACKET as usize;
        for (value, kept) in [
            (Value::Byte(vec![b' '; limit]), true),
            (Value::Byte(vec![b' '; limit + 1]), false),
            (Value::Undefined(vec![b' '; limit + 1], 0), false),
            (Value::Long(vec![0; limit / 4]), true),
            (Value::Long(vec![0; limit / 4 + 1]), false),
        ] {
            let block = tiff(vec![(TIFF_XMP, value)], true);
            let exif = exif::Reader::new().read_raw(block).unwrap();
            assert_eq!(tag_bytes(&exif, TIFF_XMP).is_some(), kept);
        }
    }

    #[test]
    fn exif_text_that_is_not_utf_8_is_latin_1() {
        let artist = Value::Ascii(vec![b" ".to_vec(), b"Zo\xEB".to_vec()]);
        assert_eq!(read(b"", vec![(Tag::Artist, artist)]).artist, some("Zoë"));
    }

    #[test]
    fn the_photoshop_sample_is_read_whole() {
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/media/photoshop.jpg");
        let exif = probe::read_exif(Path::new(path));
        assert_eq!(
            of_file(Path::new(path), false, exif.as_ref(), &TimeZone::UTC),
            Embedded {
                title: some("Test document title string for metadata-extractor"),
                description: some("Test description string for metadata-extractor"),
                artist: some("Test author string for metadata-extractor"),
                rating: None,
                date: at("2015-06-29T18:15:36+01:00"),
                keywords: vec!["test keyword 1".into(), "test keyword 2".into()],
            }
        );
    }
}
