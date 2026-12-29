//! Finds a picture's XMP and IPTC in its file: a JPEG's segments, a PNG's and a WebP's
//! chunks, a HEIF's or an AVIF's items. The file is anyone's: every length it gives is
//! checked before it is used, only what is wanted is read, and what does not parse is
//! not there.

use std::io::{Read, Seek, SeekFrom};

/// The most bytes one packet may have: a larger one is none.
pub(super) const MAX_PACKET: u64 = 4 << 20;

/// How many segments, chunks or boxes one file is walked through: far more than any
/// picture has before its metadata.
const MAX_PARTS: u32 = 100_000;

/// What starts the data of a JPEG's APP1 segment that holds XMP.
const JPEG_XMP: &[u8] = b"http://ns.adobe.com/xap/1.0/\0";

/// What starts the data of a JPEG's APP13 segment that holds Photoshop's resources.
const JPEG_PHOTOSHOP: &[u8] = b"Photoshop 3.0\0";

/// The Photoshop resource that holds IPTC records.
const IPTC_RESOURCE: u64 = 0x0404;

/// The metadata found in a file, as it is stored there.
#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct Packets {
    pub xmp: Option<Vec<u8>>,
    pub iptc: Option<Vec<u8>>,
}

/// Reads the packets of a picture's file, whose format is told by its first bytes. A
/// TIFF's are tags of its EXIF and not looked for here.
pub(super) fn packets(mut file: impl Read + Seek) -> Packets {
    let mut head = Vec::new();
    if file.by_ref().take(12).read_to_end(&mut head).is_err() {
        return Packets::default();
    }
    if head.starts_with(&[0xFF, 0xD8]) {
        return jpeg(&mut file);
    }
    let xmp = if head.starts_with(b"\x89PNG\r\n\x1a\n") {
        png(&mut file)
    } else if head.starts_with(b"RIFF") && head.ends_with(b"WEBP") {
        webp(&mut file)
    } else if head.get(4..8) == Some(b"ftyp") {
        heif(&mut file)
    } else {
        None
    };
    Packets { xmp, iptc: None }
}

/// The `N` bytes at `at`; `None` when the file ends first.
fn array_at<const N: usize>(file: &mut (impl Read + Seek), at: u64) -> Option<[u8; N]> {
    let mut bytes = [0; N];
    file.seek(SeekFrom::Start(at)).ok()?;
    file.read_exact(&mut bytes).ok()?;
    Some(bytes)
}

/// The `length` bytes at `at`; `None` when they are more than a packet may have, or the
/// file ends first. Allocates no more than the file holds.
fn bytes_at(file: &mut (impl Read + Seek), at: u64, length: u64) -> Option<Vec<u8>> {
    if length > MAX_PACKET {
        return None;
    }
    let mut bytes = Vec::new();
    file.seek(SeekFrom::Start(at)).ok()?;
    file.by_ref().take(length).read_to_end(&mut bytes).ok()?;
    (bytes.len() as u64 == length).then_some(bytes)
}

fn jpeg(file: &mut (impl Read + Seek)) -> Packets {
    let mut xmp = None;
    // A resource may go on from one APP13 segment to the next.
    let mut resources = Vec::new();
    let mut at = 2;
    for _ in 0..MAX_PARTS {
        let Some([0xFF, marker, high, low]) = array_at(file, at) else {
            break;
        };
        let length = match marker {
            // A fill byte, then the markers that have no length.
            0xFF => {
                at += 1;
                continue;
            }
            0x01 | 0xD0..=0xD8 => {
                at += 2;
                continue;
            }
            // The end of the image, or the start of its scan.
            0xD9 | 0xDA => break,
            _ => u64::from(u16::from_be_bytes([high, low])),
        };
        if length < 2 {
            break;
        }
        if (marker == 0xE1 && xmp.is_none()) || marker == 0xED {
            let Some(data) = bytes_at(file, at + 4, length - 2) else {
                break;
            };
            if marker == 0xE1 {
                xmp = data.strip_prefix(JPEG_XMP).map(<[u8]>::to_vec);
            } else if let Some(part) = data.strip_prefix(JPEG_PHOTOSHOP)
                && (resources.len() + part.len()) as u64 <= MAX_PACKET
            {
                resources.extend_from_slice(part);
            }
        }
        at += 2 + length;
    }
    Packets {
        xmp,
        iptc: iptc_resource(&resources),
    }
}

/// The data of the IPTC resource among Photoshop's image resources: each a signature, an
/// ID, a name and data, the last two padded to an even length.
fn iptc_resource(resources: &[u8]) -> Option<Vec<u8>> {
    let mut bytes = Bytes(resources);
    loop {
        let signature = bytes.take(4)?;
        let id = bytes.uint(2)?;
        let name = bytes.uint(1)?;
        bytes.take(name | 1)?;
        let length = bytes.uint(4)?;
        let data = bytes.take(length)?;
        if signature == b"8BIM" && id == IPTC_RESOURCE {
            return Some(data.to_vec());
        }
        bytes.take(length % 2)?;
    }
}

fn png(file: &mut (impl Read + Seek)) -> Option<Vec<u8>> {
    let mut at = 8;
    for _ in 0..MAX_PARTS {
        let [a, b, c, d, kind @ ..] = array_at::<8>(file, at)?;
        let length = u64::from(u32::from_be_bytes([a, b, c, d]));
        if &kind == b"IEND" {
            return None;
        }
        if &kind == b"iTXt"
            && let Some(data) = bytes_at(file, at + 8, length)
            // The keyword, then the flag of a text that is not compressed.
            && let Some(rest) = data.strip_prefix(b"XML:com.adobe.xmp\0\0")
        {
            // The compression method, the language and the translated keyword.
            let mut parts = rest.get(1..)?.splitn(3, |byte| *byte == 0);
            return parts.nth(2).map(<[u8]>::to_vec);
        }
        // The length, the type and the checksum.
        at += 12 + length;
    }
    None
}

fn webp(file: &mut (impl Read + Seek)) -> Option<Vec<u8>> {
    let mut at = 12;
    for _ in 0..MAX_PARTS {
        let [kind @ .., a, b, c, d] = array_at::<8>(file, at)?;
        let length = u64::from(u32::from_le_bytes([a, b, c, d]));
        if &kind == b"XMP " {
            return bytes_at(file, at + 8, length);
        }
        at += 8 + length + length % 2;
    }
    None
}

/// A box of an ISO base media file: its type, and where its content starts and ends.
#[derive(Clone, Copy)]
struct Part {
    kind: [u8; 4],
    start: u64,
    end: u64,
}

/// The box at `at` in a parent, or a file, that ends at `end`; `None` when it does not
/// fit there.
fn box_at(file: &mut (impl Read + Seek), at: u64, end: u64) -> Option<Part> {
    let [a, b, c, d, kind @ ..] = array_at::<8>(file, at)?;
    let (header, size) = match u32::from_be_bytes([a, b, c, d]) {
        // To the end of what holds it.
        0 => (8, end.checked_sub(at)?),
        1 => (16, u64::from_be_bytes(array_at(file, at + 8)?)),
        size => (8, u64::from(size)),
    };
    let stop = at.checked_add(size)?;
    (size >= header && stop <= end).then_some(Part {
        kind,
        start: at + header,
        end: stop,
    })
}

/// The first box between `at` and `end` that `wanted` answers something for.
fn find_box<F: Read + Seek, T>(
    file: &mut F,
    mut at: u64,
    end: u64,
    mut wanted: impl FnMut(&mut F, Part) -> Option<T>,
) -> Option<T> {
    for _ in 0..MAX_PARTS {
        let found = box_at(file, at, end)?;
        if let Some(answer) = wanted(file, found) {
            return Some(answer);
        }
        at = found.end;
    }
    None
}

fn heif(file: &mut (impl Read + Seek)) -> Option<Vec<u8>> {
    let length = file.seek(SeekFrom::End(0)).ok()?;
    let meta = child(file, 0, length, b"meta")?;
    // A version and flags come before the boxes in it.
    let children = meta.start + 4;
    let items = child(file, children, meta.end, b"iinf")?;
    let locations = child(file, children, meta.end, b"iloc")?;

    let [version, ..] = array_at::<4>(file, items.start)?;
    let entries = items.start + if version == 0 { 6 } else { 8 };
    let item = find_box(file, entries, items.end, |file, entry| {
        if &entry.kind != b"infe" {
            return None;
        }
        xmp_item(&bytes_at(file, entry.start, entry.end - entry.start)?)
    })?;

    let locations = bytes_at(file, locations.start, locations.end - locations.start)?;
    let location = location(&locations, item)?;
    let within = match location.method {
        0 => (0, length),
        1 => {
            let data = child(file, children, meta.end, b"idat")?;
            (data.start, data.end)
        }
        // Inside another item.
        _ => return None,
    };
    let mut packet = Vec::new();
    for (offset, length) in location.extents {
        let start = within.0.checked_add(offset)?;
        if start.checked_add(length)? > within.1 || packet.len() as u64 + length > MAX_PACKET {
            return None;
        }
        packet.extend(bytes_at(file, start, length)?);
    }
    Some(packet)
}

/// Whether a HEIF's or an AVIF's primary item is shown turned a quarter, by its `irot`
/// property; `None` when the file is no HEIF, or does not parse.
pub(super) fn quarter_turned(mut file: impl Read + Seek) -> Option<bool> {
    if &array_at::<4>(&mut file, 4)? != b"ftyp" {
        return None;
    }
    let file = &mut file;
    let length = file.seek(SeekFrom::End(0)).ok()?;
    let meta = child(file, 0, length, b"meta")?;
    let children = meta.start + 4;
    let primary = child(file, children, meta.end, b"pitm")?;
    let primary = bytes_at(file, primary.start, primary.end - primary.start)?;
    let mut primary = Bytes(&primary);
    let version = primary.uint(1)?;
    primary.take(3)?;
    let primary = primary.uint(if version == 0 { 2 } else { 4 })?;

    // A file with no properties turns nothing.
    let Some(properties) = child(file, children, meta.end, b"iprp") else {
        return Some(false);
    };
    let Some(container) = child(file, properties.start, properties.end, b"ipco") else {
        return Some(false);
    };
    // The associations may be in several boxes.
    let mut at = properties.start;
    for _ in 0..MAX_PARTS {
        let Some(found) = box_at(file, at, properties.end) else {
            break;
        };
        at = found.end;
        if &found.kind != b"ipma" {
            continue;
        }
        let ipma = bytes_at(file, found.start, found.end - found.start)?;
        let Some(indexes) = associations(&ipma, primary)? else {
            continue;
        };
        let mut property = container.start;
        for index in 1..=MAX_PARTS {
            let Some(found) = box_at(file, property, container.end) else {
                break;
            };
            property = found.end;
            if &found.kind == b"irot" && indexes.contains(&u64::from(index)) {
                let [angle] = array_at::<1>(file, found.start)?;
                return Some(angle & 1 == 1);
            }
        }
        return Some(false);
    }
    Some(false)
}

/// The indexes of `item`'s properties in the content of an `ipma` box, `Some(None)` when
/// it is not in it; `None` when the box does not parse.
fn associations(ipma: &[u8], item: u64) -> Option<Option<Vec<u64>>> {
    let mut bytes = Bytes(ipma);
    let version = bytes.uint(1)?;
    let flags = bytes.uint(3)?;
    let wide = flags & 1 == 1;
    for _ in 0..bytes.uint(4)? {
        let id = bytes.uint(if version < 1 { 2 } else { 4 })?;
        let count = bytes.uint(1)?;
        let indexes = (0..count)
            // The top bit says the property is essential.
            .map(|_| match wide {
                true => Some(bytes.uint(2)? & 0x7FFF),
                false => Some(bytes.uint(1)? & 0x7F),
            })
            .collect::<Option<Vec<_>>>()?;
        if id == item {
            return Some(Some(indexes));
        }
    }
    Some(None)
}

/// The first box of the type `kind` between `at` and `end`.
fn child(file: &mut (impl Read + Seek), at: u64, end: u64, kind: &[u8; 4]) -> Option<Part> {
    find_box(file, at, end, |_, found| (&found.kind == kind).then_some(found))
}

/// The ID of the item that an `infe` box describes, when it holds XMP.
fn xmp_item(entry: &[u8]) -> Option<u64> {
    let mut bytes = Bytes(entry);
    let version = bytes.uint(1)?;
    bytes.take(3)?;
    let id = match version {
        2 => bytes.uint(2)?,
        3 => bytes.uint(4)?,
        // Older ones have no item type.
        _ => return None,
    };
    bytes.take(2)?;
    if bytes.take(4)? != b"mime" {
        return None;
    }
    // Its name, then its content type.
    let content_type = bytes.0.split(|byte| *byte == 0).nth(1)?;
    (content_type == b"application/rdf+xml").then_some(id)
}

/// Where an item's bytes are.
#[derive(Debug, PartialEq, Eq)]
struct Location {
    /// What the offsets count from: 0 the file, 1 the `idat` box.
    method: u64,
    /// Offsets and lengths, in order.
    extents: Vec<(u64, u64)>,
}

/// The location of `item` in the content of an `iloc` box.
fn location(iloc: &[u8], item: u64) -> Option<Location> {
    let mut bytes = Bytes(iloc);
    let version = bytes.uint(1)?;
    if version > 2 {
        return None;
    }
    bytes.take(3)?;
    let sizes = bytes.uint(2)?;
    let (offset_size, length_size) = (sizes >> 12, sizes >> 8 & 15);
    let base_size = sizes >> 4 & 15;
    let index_size = if version == 0 { 0 } else { sizes & 15 };
    let id_size = if version == 2 { 4 } else { 2 };
    let count = bytes.uint(id_size)?;
    for _ in 0..count {
        let id = bytes.uint(id_size)?;
        let method = if version == 0 { 0 } else { bytes.uint(2)? & 15 };
        let other_file = bytes.uint(2)? != 0;
        let base = bytes.uint(base_size)?;
        let extents = bytes.uint(2)?;
        if id != item {
            bytes.take(extents * (index_size + offset_size + length_size))?;
            continue;
        }
        if other_file {
            return None;
        }
        let extents = (0..extents)
            .map(|_| {
                bytes.take(index_size)?;
                let offset = base.checked_add(bytes.uint(offset_size)?)?;
                Some((offset, bytes.uint(length_size)?))
            })
            .collect::<Option<_>>()?;
        return Some(Location { method, extents });
    }
    None
}

/// Bytes read from the front, each read checked against what is left.
pub(super) struct Bytes<'a>(pub &'a [u8]);

impl<'a> Bytes<'a> {
    pub(super) fn take(&mut self, count: u64) -> Option<&'a [u8]> {
        let (taken, rest) = self.0.split_at_checked(usize::try_from(count).ok()?)?;
        self.0 = rest;
        Some(taken)
    }

    /// A big-endian number of `size` bytes, at most 8; of none, 0.
    pub(super) fn uint(&mut self, size: u64) -> Option<u64> {
        if size > 8 {
            return None;
        }
        let bytes = self.take(size)?;
        Some(
            bytes
                .iter()
                .fold(0, |number, byte| number << 8 | u64::from(*byte)),
        )
    }
}

#[cfg(test)]
pub(super) mod tests {
    use std::io::Cursor;

    use super::*;

    pub const XMP: &[u8] = b"<x:xmpmeta xmlns:x='adobe:ns:meta/'/>";

    fn found(file: &[u8]) -> Packets {
        packets(Cursor::new(file))
    }

    fn segment(marker: u8, parts: &[&[u8]]) -> Vec<u8> {
        let data = parts.concat();
        let length = u16::try_from(data.len() + 2).unwrap().to_be_bytes();
        [&[0xFF, marker, length[0], length[1]], &data[..]].concat()
    }

    fn resource(id: u16, name: &[u8], data: &[u8]) -> Vec<u8> {
        let mut out = b"8BIM".to_vec();
        out.extend(id.to_be_bytes());
        out.push(name.len() as u8);
        out.extend(name);
        if name.len().is_multiple_of(2) {
            out.push(0);
        }
        out.extend((data.len() as u32).to_be_bytes());
        out.extend(data);
        if !data.len().is_multiple_of(2) {
            out.push(0);
        }
        out
    }

    /// A JPEG with its XMP, and its IPTC cut in two segments.
    pub fn a_jpeg(xmp: &[u8], iptc: &[u8]) -> Vec<u8> {
        let resources = [
            resource(0x03ED, b"odd", &[1, 2, 3]),
            resource(0x0404, b"", iptc),
            resource(0x0425, b"", &[0; 16]),
        ]
        .concat();
        let (first, second) = resources.split_at(resources.len() / 2);
        [
            vec![0xFF, 0xD8],
            segment(0xE0, &[b"JFIF\0", &[1, 2, 0, 0, 1, 0, 1, 0, 0]]),
            segment(0xE1, &[b"Exif\0\0", &[0; 20]]),
            vec![0xFF],
            segment(0xE1, &[JPEG_XMP, xmp]),
            segment(0xED, &[JPEG_PHOTOSHOP, first]),
            segment(0xED, &[JPEG_PHOTOSHOP, second]),
            segment(0xDA, &[&[1, 1, 0]]),
            vec![7; 40],
            // In the scan, so not read.
            segment(0xE1, &[JPEG_XMP, b"no"]),
            vec![0xFF, 0xD9],
        ]
        .concat()
    }

    fn chunk(kind: &[u8; 4], data: &[u8]) -> Vec<u8> {
        let length = (data.len() as u32).to_be_bytes();
        [&length, &kind[..], data, &[0; 4]].concat()
    }

    pub fn a_png(xmp: &[u8]) -> Vec<u8> {
        [
            b"\x89PNG\r\n\x1a\n".to_vec(),
            chunk(b"IHDR", &[0; 13]),
            chunk(b"iTXt", b"Comment\0\0\0\0\0hello"),
            chunk(b"IDAT", &[9; 30]),
            chunk(
                b"iTXt",
                &[b"XML:com.adobe.xmp\0\0\0en\0XMP\0", xmp].concat(),
            ),
            chunk(b"IEND", b""),
        ]
        .concat()
    }

    pub fn a_webp(xmp: &[u8]) -> Vec<u8> {
        let chunk = |kind: &[u8; 4], data: &[u8]| {
            let mut out = [kind, &(data.len() as u32).to_le_bytes()[..], data].concat();
            if !data.len().is_multiple_of(2) {
                out.push(0);
            }
            out
        };
        let chunks = [
            chunk(b"VP8X", &[4, 0, 0, 0, 63, 0, 0, 47, 0, 0]),
            chunk(b"VP8 ", &[5; 31]),
            chunk(b"XMP ", xmp),
        ]
        .concat();
        let size = (chunks.len() as u32 + 4).to_le_bytes();
        [&b"RIFF"[..], &size, b"WEBP", &chunks].concat()
    }

    fn boxed(kind: &[u8; 4], parts: &[&[u8]]) -> Vec<u8> {
        let data = parts.concat();
        let size = (data.len() as u32 + 8).to_be_bytes();
        [&size, &kind[..], &data].concat()
    }

    const FTYP: &[u8] = b"\0\0\0\x14ftypheic\0\0\0\0mif1";

    /// The `iinf` of an item 1, a picture, and an item 2, XMP.
    fn items() -> Vec<u8> {
        boxed(
            b"iinf",
            &[
                &[0, 0, 0, 0, 0, 2],
                &boxed(b"infe", &[&[2, 0, 0, 0, 0, 1, 0, 0], b"hvc1\0"]),
                &boxed(
                    b"infe",
                    &[&[2, 0, 0, 0, 0, 2, 0, 0], b"mimeXMP\0application/rdf+xml\0"],
                ),
            ],
        )
    }

    /// A HEIF whose XMP is in its `mdat` in two extents, or else in its `idat`.
    pub fn a_heif(xmp: &[u8], in_idat: bool) -> Vec<u8> {
        let meta = |offset: u32| {
            let half = xmp.len() as u32 / 2;
            let mut iloc = vec![1, 0, 0, 0, 0x44, 0x00, 0, 2];
            iloc.extend([0, 1, 0, 0, 0, 0, 0, 1]);
            iloc.extend([0; 8]);
            iloc.extend([0, 2, 0, u8::from(in_idat), 0, 0, 0, 2]);
            for (at, length) in [(offset, half), (offset + half, xmp.len() as u32 - half)] {
                iloc.extend(at.to_be_bytes());
                iloc.extend(length.to_be_bytes());
            }
            let idat = if in_idat {
                [&[1, 2, 3], xmp].concat()
            } else {
                vec![0; 8]
            };
            boxed(
                b"meta",
                &[
                    &[0; 4],
                    &boxed(b"hdlr", &[&[0; 24]]),
                    &items(),
                    &boxed(b"idat", &[&idat]),
                    &boxed(b"iloc", &[&iloc]),
                ],
            )
        };
        let before = (FTYP.len() + meta(0).len() + 8) as u32;
        let meta = meta(if in_idat { 3 } else { before + 5 });
        let data: &[u8] = if in_idat { b"" } else { xmp };
        [FTYP, &meta, &boxed(b"mdat", &[b"hello", data, b"and more"])].concat()
    }

    fn only_xmp(xmp: &[u8]) -> Packets {
        Packets {
            xmp: Some(xmp.to_vec()),
            iptc: None,
        }
    }

    #[test]
    fn xmp_is_found_in_a_jpeg_a_png_a_webp_and_a_heif() {
        assert_eq!(
            found(&a_jpeg(XMP, b"some IPTC")),
            Packets {
                xmp: Some(XMP.to_vec()),
                iptc: Some(b"some IPTC".to_vec()),
            }
        );
        assert_eq!(found(&a_png(XMP)), only_xmp(XMP));
        assert_eq!(found(&a_webp(XMP)), only_xmp(XMP));
        assert_eq!(found(&a_heif(XMP, false)), only_xmp(XMP));
        assert_eq!(found(&a_heif(XMP, true)), only_xmp(XMP));
    }

    #[test]
    fn a_compressed_png_text_is_none() {
        let png = [
            b"\x89PNG\r\n\x1a\n".to_vec(),
            chunk(b"iTXt", b"XML:com.adobe.xmp\0\x01\0\0\0x\x9c"),
            chunk(b"IEND", b""),
        ]
        .concat();
        assert_eq!(found(&png), Packets::default());
    }

    #[test]
    fn the_committed_samples_packets_are_found() {
        let media = |name: &str| {
            let folder = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/media/");
            packets(std::fs::File::open(format!("{folder}{name}")).unwrap())
        };
        let starts = |packets: &Packets| {
            packets
                .xmp
                .as_ref()
                .is_some_and(|xmp| xmp.starts_with(b"<?xpacket begin="))
        };
        let photoshop = media("photoshop.jpg");
        assert!(starts(&photoshop));
        assert!(photoshop.iptc.unwrap().starts_with(b"\x1c\x01\x5a"));
        assert!(starts(&media("iphone.heic")));
        assert!(starts(&media("sequence.avif")));
        assert_eq!(media("libwebm.mkv"), Packets::default());
    }

    #[test]
    fn every_prefix_of_a_file_gives_the_whole_packet_or_none() {
        let media = |name: &str| {
            let folder = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/media/");
            let mut bytes = std::fs::read(format!("{folder}{name}")).unwrap();
            bytes.truncate(8192);
            bytes
        };
        for file in [
            a_jpeg(XMP, b"some IPTC"),
            a_png(XMP),
            a_webp(XMP),
            a_heif(XMP, false),
            a_heif(XMP, true),
            media("photoshop.jpg"),
            media("iphone.heic"),
            media("sequence.avif"),
        ] {
            let whole = found(&file);
            for end in 0..file.len() {
                let cut = found(&file[..end]);
                assert!(cut.xmp.is_none() || cut.xmp == whole.xmp, "{end}");
                assert!(cut.iptc.is_none() || cut.iptc == whole.iptc, "{end}");
            }
        }
    }

    #[test]
    fn every_byte_changed_ends_without_a_panic() {
        for file in [
            a_jpeg(XMP, b"some IPTC"),
            a_png(XMP),
            a_webp(XMP),
            a_heif(XMP, false),
            a_heif(XMP, true),
        ] {
            for at in 0..file.len() {
                for byte in [0, 1, 0x7F, 0xFF] {
                    let mut changed = file.clone();
                    changed[at] = byte;
                    let size = found(&changed).xmp.map_or(0, |xmp| xmp.len());
                    assert!(size <= file.len());
                }
            }
        }
    }

    #[test]
    fn an_item_is_described_by_an_infe_box_and_no_other() {
        let mut file = a_heif(XMP, false);
        let last = file.windows(4).rposition(|kind| kind == b"infe").unwrap();
        file[last..last + 4].copy_from_slice(b"free");
        assert_eq!(found(&file), Packets::default());
    }

    #[test]
    fn a_length_past_the_end_of_the_file_is_none() {
        let mut jpeg = vec![0xFF, 0xD8, 0xFF, 0xE1, 0xFF, 0xFF];
        jpeg.extend(JPEG_XMP);
        assert_eq!(found(&jpeg), Packets::default());
        let png = b"\x89PNG\r\n\x1a\n\xFF\xFF\xFF\xFFiTXtXML:com.adobe.xmp\0\0\0\0\0a";
        assert_eq!(found(png), Packets::default());
        let webp = b"RIFF\xFF\xFF\xFF\xFFWEBPXMP \xFF\xFF\xFF\xFFabc";
        assert_eq!(found(webp), Packets::default());
        for meta in [
            &b"\xFF\xFF\xFF\xFFmeta\0\0\0\0"[..],
            b"\0\0\0\x01meta\xFF\xFF\xFF\xFF\xFF\xFF\xFF\xFF\0\0\0\0",
        ] {
            assert_eq!(found(&[FTYP, meta].concat()), Packets::default());
        }
    }

    #[test]
    fn a_box_of_size_0_runs_to_the_end_and_one_of_size_1_has_a_long_size() {
        let file = a_heif(XMP, true);
        let meta = FTYP.len();
        let end = meta + u32::from_be_bytes(file[meta..meta + 4].try_into().unwrap()) as usize;
        // The meta box last, of size 0.
        let mut last = file[..end].to_vec();
        last[meta..meta + 4].fill(0);
        assert_eq!(found(&last), only_xmp(XMP));
        // The same with its size after its type.
        let long = [
            FTYP,
            b"\0\0\0\x01meta",
            &((end - meta + 8) as u64).to_be_bytes(),
            &file[meta + 8..end],
        ]
        .concat();
        assert_eq!(found(&long), only_xmp(XMP));
        // One whose size is less than its header ends the walk.
        for size in [2u8, 7] {
            let mut small = file.clone();
            small[meta..meta + 4].copy_from_slice(&[0, 0, 0, size]);
            assert_eq!(found(&small), Packets::default());
        }
    }

    #[test]
    fn a_packet_over_four_megabytes_is_none() {
        let limit = MAX_PACKET as usize;
        assert_eq!(
            found(&a_webp(&vec![b' '; limit])).xmp.map(|xmp| xmp.len()),
            Some(limit)
        );
        assert_eq!(found(&a_webp(&vec![b' '; limit + 1])), Packets::default());
        assert_eq!(
            found(&a_heif(&vec![b' '; limit + 1], false)),
            Packets::default()
        );
    }

    /// A HEIF whose primary item is `primary` and whose item 1 has the properties
    /// `associated`, 1-based indexes among a `colr`, an `irot` of `angle` and an `ispe`.
    fn a_turned_heif(primary: u32, angle: u8, associated: &[u16], version: u8, flags: u8) -> Vec<u8> {
        let id = |id: u32| {
            if version == 0 {
                (id as u16).to_be_bytes().to_vec()
            } else {
                id.to_be_bytes().to_vec()
            }
        };
        let mut ipma = vec![version, 0, 0, flags, 0, 0, 0, 2];
        ipma.extend(id(9));
        ipma.extend([1, if flags == 0 { 1 } else { 0 }]);
        if flags != 0 {
            ipma.push(1);
        }
        ipma.extend(id(1));
        ipma.push(associated.len() as u8);
        for index in associated {
            if flags == 0 {
                ipma.push(0x80 | *index as u8);
            } else {
                ipma.extend((0x8000 | index).to_be_bytes());
            }
        }
        let pitm = [&[version, 0, 0, 0][..], &id(primary)].concat();
        let ipco = boxed(
            b"ipco",
            &[
                &boxed(b"colr", &[b"nclx"]),
                &boxed(b"irot", &[&[angle]]),
                &boxed(b"ispe", &[&[0; 12]]),
            ],
        );
        let meta = boxed(
            b"meta",
            &[
                &[0; 4],
                &boxed(b"pitm", &[&pitm]),
                &boxed(b"iprp", &[&ipco, &boxed(b"ipma", &[&ipma])]),
            ],
        );
        [FTYP, &meta].concat()
    }

    #[test]
    fn a_quarter_turn_is_the_primary_items_irot() {
        let turned = |file: &[u8]| quarter_turned(Cursor::new(file));
        for (version, flags) in [(0, 0), (0, 1), (1, 0), (1, 1)] {
            for (angle, quarter) in [(0, false), (1, true), (2, false), (3, true)] {
                let file = a_turned_heif(1, angle, &[1, 2, 3], version, flags);
                assert_eq!(turned(&file), Some(quarter), "{version} {flags} {angle}");
            }
            // Not associated with the item, or with another index, or none.
            for associated in [&[1, 3][..], &[0], &[4]] {
                let file = a_turned_heif(1, 1, associated, version, flags);
                assert_eq!(turned(&file), Some(false), "{associated:?}");
            }
            assert_eq!(turned(&a_turned_heif(2, 1, &[2], version, flags)), Some(false));
        }
        // No `pitm`, no `ftyp`, and a cut file.
        assert_eq!(turned(&a_heif(XMP, false)), None);
        assert_eq!(turned(&a_jpeg(XMP, b"")), None);
        let file = a_turned_heif(1, 1, &[2], 0, 0);
        for end in 0..file.len() {
            assert!(matches!(turned(&file[..end]), None | Some(true)), "{end}");
        }
        for at in 0..file.len() {
            for byte in [0, 1, 0x7F, 0xFF] {
                let mut changed = file.clone();
                changed[at] = byte;
                turned(&changed);
            }
        }
    }

    #[test]
    fn a_location_box_that_claims_everything_and_holds_little_ends_soon() {
        // Items of no bytes at all in each extent, 65535 extents each.
        let mut iloc = vec![2, 0, 0, 0, 0, 0, 0xFF, 0xFF, 0xFF, 0xFF];
        for _ in 0..100_000 {
            iloc.extend([0, 0, 0, 1, 0, 0, 0, 0, 0xFF, 0xFF]);
        }
        assert_eq!(location(&iloc, 2), None);
        // An unknown version, and a number too wide.
        assert_eq!(location(&[3, 0, 0, 0, 0, 0, 0, 0, 0, 0], 0), None);
        assert_eq!(
            location(&[0, 0, 0, 0, 0xF0, 0, 0, 1, 0, 2, 0, 0, 0, 1], 2),
            None
        );
    }
}
