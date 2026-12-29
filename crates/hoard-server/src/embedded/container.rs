//! Finds XMP and IPTC in a file: a JPEG's segments, a PNG's and a WebP's chunks, a
//! HEIF's or an AVIF's items, a GIF's application extension, a video's boxes; and how a
//! HEIF or an AVIF is turned. The file is anyone's: every length it gives is checked
//! before it is used, only what is wanted is read, and what does not parse is not there.

use std::io::{BufReader, Read, Seek, SeekFrom};

/// The most bytes one packet may have: a larger one is none.
pub(super) const MAX_PACKET: u64 = 4 << 20;

/// How many segments, chunks or boxes one file is walked through: far more than any
/// picture has before its metadata.
const MAX_PARTS: u32 = 100_000;

/// What starts the data of a JPEG's APP1 segment that holds XMP.
const JPEG_XMP: &[u8] = b"http://ns.adobe.com/xap/1.0/\0";

/// What starts the data of a JPEG's APP1 segment that holds a part of extended XMP.
const JPEG_EXTENSION: &[u8] = b"http://ns.adobe.com/xmp/extension/\0";

/// What starts the data of a JPEG's APP13 segment that holds Photoshop's resources.
const JPEG_PHOTOSHOP: &[u8] = b"Photoshop 3.0\0";

/// The Photoshop resource that holds IPTC records.
const IPTC_RESOURCE: u64 = 0x0404;

/// The usertype of an MP4's `uuid` box that holds XMP.
const XMP_UUID: [u8; 16] = [
    0xBE, 0x7A, 0xCF, 0xCB, 0x97, 0xA9, 0x42, 0xE8, 0x9C, 0x71, 0x99, 0x94, 0x91, 0xE3, 0xAF, 0xAC,
];

/// What starts a GIF's application extension that holds XMP, and the length of the magic
/// trailer that ends it.
const GIF_XMP: &[u8] = b"XMP DataXMP";
const GIF_TRAILER: u64 = 258;

/// How many sub-blocks of a GIF are walked through: each is a byte at least, and a
/// packet's text is read as sub-blocks of its own.
const MAX_SUB_BLOCKS: u32 = 4 << 20;

/// The metadata found in a file, as it is stored there.
#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct Packets {
    pub xmp: Option<Vec<u8>>,
    pub iptc: Option<Vec<u8>>,
    /// The parts of a JPEG's extended XMP, of every GUID, in the file's order.
    parts: Vec<ExtensionPart>,
}

/// A part of an extended XMP packet.
#[derive(Debug, PartialEq, Eq)]
struct ExtensionPart {
    guid: [u8; 32],
    /// The length of the whole packet, and where this part goes in it.
    whole: u32,
    offset: u32,
    /// Where its bytes are in the file, and how many.
    at: u64,
    length: u64,
}

impl Packets {
    /// Only `xmp`, when there is one.
    pub(super) fn of_xmp(xmp: Option<Vec<u8>>) -> Packets {
        Packets {
            xmp,
            ..Packets::default()
        }
    }

    /// The extended XMP packet of the GUID `guid`, read from the `file` whose packets
    /// these are; `None` when a part of it is missing, or it is more than a packet may
    /// have.
    pub(super) fn extended(&self, file: &mut (impl Read + Seek), guid: &str) -> Option<Vec<u8>> {
        let mut parts: Vec<_> = self
            .parts
            .iter()
            .filter(|part| part.guid == guid.as_bytes())
            .collect();
        parts.sort_by_key(|part| part.offset);
        let whole = u64::from(parts.first()?.whole);
        if whole > MAX_PACKET {
            return None;
        }
        // All there, each in its place, before any is read.
        let mut length = 0;
        for part in &parts {
            if u64::from(part.whole) != whole || u64::from(part.offset) != length {
                return None;
            }
            length += part.length;
        }
        if length != whole {
            return None;
        }
        let mut packet = Vec::new();
        for part in parts {
            packet.extend(bytes_at(file, part.at, part.length)?);
        }
        Some(packet)
    }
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
    } else if head.starts_with(b"GIF8") {
        gif(&mut file)
    } else if head.starts_with(b"RIFF") && head.ends_with(b"WEBP") {
        webp(&mut file)
    } else if head.get(4..8) == Some(b"ftyp") {
        heif(&mut file)
    } else {
        None
    };
    Packets::of_xmp(xmp)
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
    let mut parts = Vec::new();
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
        if marker == 0xE1 || marker == 0xED {
            let Some(data) = bytes_at(file, at + 4, length - 2) else {
                break;
            };
            if marker == 0xE1 {
                if let Some(part) = data.strip_prefix(JPEG_EXTENSION) {
                    // It ends where its segment does.
                    parts.extend(extension_part(part, at + 2 + length));
                } else if xmp.is_none() {
                    xmp = data.strip_prefix(JPEG_XMP).map(<[u8]>::to_vec);
                }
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
        parts,
    }
}

/// The part of extended XMP in the data of its segment, after what starts it; the segment
/// ends at `end`.
fn extension_part(data: &[u8], end: u64) -> Option<ExtensionPart> {
    let mut bytes = Bytes(data);
    let guid = bytes.take(32)?.try_into().ok()?;
    let whole = u32::try_from(bytes.uint(4)?).ok()?;
    let offset = u32::try_from(bytes.uint(4)?).ok()?;
    let length = bytes.0.len() as u64;
    Some(ExtensionPart {
        guid,
        whole,
        offset,
        at: end - length,
        length,
    })
}

/// A GIF's XMP is in an application extension before its first image, whole and not in
/// sub-blocks: a trailer after it lets one that reads sub-blocks find its end.
fn gif(file: &mut (impl Read + Seek)) -> Option<Vec<u8>> {
    // The header, then the logical screen with its flag of a palette.
    let [flags] = array_at::<1>(file, 10)?;
    let palette = if flags & 0x80 == 0 {
        0
    } else {
        3 << ((flags & 7) + 1)
    };
    file.seek(SeekFrom::Start(13 + palette)).ok()?;
    // The sub-blocks are small and many.
    let mut file = BufReader::new(file);
    let mut left = MAX_SUB_BLOCKS;
    for _ in 0..MAX_PARTS {
        let mut head = [0; 3];
        file.read_exact(&mut head).ok()?;
        // Anything but an extension, an image among it, ends the search.
        let [0x21, label, size] = head else {
            return None;
        };
        if size == 0 {
            continue;
        }
        let mut first = vec![0; usize::from(size)];
        file.read_exact(&mut first).ok()?;
        if label == 0xFF && first == GIF_XMP {
            let start = file.stream_position().ok()?;
            let walked = sub_blocks(&mut file, MAX_PACKET + GIF_TRAILER, &mut left)?;
            return bytes_at(&mut file, start, walked.checked_sub(GIF_TRAILER)?);
        }
        sub_blocks(&mut file, u64::MAX, &mut left)?;
    }
    None
}

/// Walks the sub-blocks of a GIF from here past their empty one, and answers how many
/// bytes that is; `None` when more than `limit` of them, or more than `left` sub-blocks.
fn sub_blocks(file: &mut BufReader<impl Read + Seek>, limit: u64, left: &mut u32) -> Option<u64> {
    let mut walked = 0;
    loop {
        *left = left.checked_sub(1)?;
        let mut size = [0];
        file.read_exact(&mut size).ok()?;
        let [size] = size;
        walked += 1 + u64::from(size);
        if walked > limit {
            return None;
        }
        if size == 0 {
            return Some(walked);
        }
        // Within the buffer, when it can be.
        file.seek_relative(size.into()).ok()?;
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

/// The XMP of a video of the MP4 family: a top-level `uuid` box, else `moov` / `udta` /
/// `XMP_`.
pub(super) fn video_xmp(mut file: impl Read + Seek) -> Option<Vec<u8>> {
    let file = &mut file;
    let length = file.seek(SeekFrom::End(0)).ok()?;
    let whole = find_box(file, 0, length, |file, found| {
        let start = found.start.checked_add(16)?;
        (&found.kind == b"uuid" && start <= found.end && array_at(file, found.start)? == XMP_UUID)
            .then_some(Part { start, ..found })
    });
    let packet = match whole {
        Some(packet) => packet,
        None => {
            let moov = child(file, 0, length, b"moov")?;
            let udta = child(file, moov.start, moov.end, b"udta")?;
            child(file, udta.start, udta.end, b"XMP_")?
        }
    };
    bytes_at(file, packet.start, packet.end - packet.start)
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
    find_box(file, at, end, |_, found| {
        (&found.kind == kind).then_some(found)
    })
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

    /// An animated WebP with its XMP.
    pub fn an_animated_webp(xmp: &[u8]) -> Vec<u8> {
        let chunk = |kind: &[u8; 4], data: &[u8]| {
            let mut out = [kind, &(data.len() as u32).to_le_bytes()[..], data].concat();
            if !data.len().is_multiple_of(2) {
                out.push(0);
            }
            out
        };
        let chunks = [
            chunk(b"VP8X", &[6, 0, 0, 0, 63, 0, 0, 47, 0, 0]),
            chunk(b"ANIM", &[0; 6]),
            chunk(b"ANMF", &[3; 33]),
            chunk(b"ANMF", &[3; 33]),
            chunk(b"XMP ", xmp),
        ]
        .concat();
        let size = (chunks.len() as u32 + 4).to_le_bytes();
        [&b"RIFF"[..], &size, b"WEBP", &chunks].concat()
    }

    /// The extension that holds a GIF's XMP, with the trailer that makes it sub-blocks.
    fn gif_xmp(xmp: &[u8]) -> Vec<u8> {
        let trailer: Vec<u8> = [1].into_iter().chain((0..=255).rev()).chain([0]).collect();
        [&b"\x21\xFF\x0BXMP DataXMP"[..], xmp, &trailer].concat()
    }

    /// A GIF with a palette of two colours, a comment, its XMP and one image.
    pub fn a_gif(xmp: &[u8]) -> Vec<u8> {
        [
            &b"GIF89a\x01\0\x01\0\x80\0\0"[..],
            &[0; 6],
            b"\x21\xFE\x05hello\0",
            &gif_xmp(xmp),
            b"\x2C\0\0\0\0\x01\0\x01\0\0\x02\x02\x44\x01\0\x3B",
        ]
        .concat()
    }

    /// The usertype of a `uuid` box that holds XMP.
    const XMP_UUID: &[u8] = b"\xBE\x7A\xCF\xCB\x97\xA9\x42\xE8\x9C\x71\x99\x94\x91\xE3\xAF\xAC";

    /// An MP4 with its XMP in a `uuid` box after its data.
    pub fn an_mp4(xmp: &[u8]) -> Vec<u8> {
        [
            boxed(b"ftyp", &[b"isom\0\0\0\0"]),
            boxed(b"moov", &[&boxed(b"mvhd", &[&[0; 20]])]),
            boxed(b"mdat", &[&[5; 40]]),
            boxed(b"uuid", &[&[1; 16], b"not this one"]),
            boxed(b"uuid", &[XMP_UUID, xmp]),
        ]
        .concat()
    }

    /// A MOV with its XMP in the user data of its `moov`.
    pub fn a_mov(xmp: &[u8]) -> Vec<u8> {
        let udta = boxed(
            b"udta",
            &[
                &boxed(b"\xA9nam", &[b"name"]),
                &boxed(b"XMP_", &[xmp]),
                &[0; 4],
            ],
        );
        [
            boxed(b"ftyp", &[b"qt  \0\0\0\0"]),
            boxed(b"wide", &[]),
            boxed(b"mdat", &[&[5; 40]]),
            boxed(b"moov", &[&boxed(b"mvhd", &[&[0; 20]]), &udta]),
        ]
        .concat()
    }

    /// An APP1 segment that holds a part of extended XMP.
    fn extension(guid: &[u8], whole: usize, offset: usize, part: &[u8]) -> Vec<u8> {
        let whole = (whole as u32).to_be_bytes();
        let offset = (offset as u32).to_be_bytes();
        segment(0xE1, &[JPEG_EXTENSION, guid, &whole, &offset, part])
    }

    pub const GUID: &str = "0123456789ABCDEF0123456789ABCDEF";

    /// A JPEG with its XMP and, under [`GUID`], an extended packet in two parts, the
    /// second first, among parts of another.
    pub fn a_jpeg_extended(xmp: &[u8], extended: &[u8]) -> Vec<u8> {
        let half = extended.len() / 2;
        let other = b"FEDCBA9876543210FEDCBA9876543210";
        [
            vec![0xFF, 0xD8],
            segment(0xE1, &[JPEG_XMP, xmp]),
            extension(GUID.as_bytes(), extended.len(), half, &extended[half..]),
            extension(other, 3, 0, b"old"),
            extension(GUID.as_bytes(), extended.len(), 0, &extended[..half]),
            vec![0xFF, 0xD9],
        ]
        .concat()
    }

    #[test]
    fn stale_parts_of_another_guid_do_not_count_against_the_named_packet() {
        let mut file = vec![0xFF, 0xD8];
        let stale = b"FEDCBA9876543210FEDCBA9876543210";
        for number in 0..100 {
            file.extend(extension(stale, 6_000_000, number * 60_000, &[7; 60_000]));
        }
        file.extend(extension(GUID.as_bytes(), 4, 0, b"real"));
        assert_eq!(reassembled(&file, GUID), Some(b"real".to_vec()));
    }

    /// A file that counts how often it is read and sought.
    struct Counted<'a>(Cursor<&'a [u8]>, u32);

    impl Read for Counted<'_> {
        fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
            self.1 += 1;
            self.0.read(buffer)
        }
    }

    impl Seek for Counted<'_> {
        fn seek(&mut self, to: SeekFrom) -> std::io::Result<u64> {
            self.1 += 1;
            self.0.seek(to)
        }
    }

    /// A GIF whose comment of `count` sub-blocks of one byte comes before its XMP.
    fn a_gif_after_sub_blocks(count: u32, xmp: &[u8]) -> Vec<u8> {
        let mut file = a_gif(xmp);
        let comment = file.windows(2).position(|w| w == b"\x21\xFE").unwrap();
        let blocks = b"\x01x".repeat(count as usize);
        file.splice(comment + 2..comment + 2, blocks);
        file
    }

    #[test]
    fn a_gifs_sub_blocks_cost_reads_by_their_size_not_their_number() {
        let file = a_gif_after_sub_blocks(100_000, XMP);
        let mut counted = Counted(Cursor::new(&file), 0);
        assert_eq!(packets(&mut counted), only_xmp(XMP));
        assert!(counted.1 < 100, "{}", counted.1);
    }

    #[test]
    fn a_gifs_packet_and_its_sub_blocks_are_bounded() {
        let limit = MAX_PACKET as usize;
        let size = |file: &[u8]| found(file).xmp.map(|xmp| xmp.len());
        assert_eq!(size(&a_gif(&vec![b' '; limit])), Some(limit));
        assert_eq!(size(&a_gif(&vec![b' '; limit + 1])), None);
        assert_eq!(
            found(&a_gif_after_sub_blocks(MAX_SUB_BLOCKS, XMP)),
            Packets::default()
        );
    }

    #[test]
    fn the_associations_may_be_in_several_boxes_and_there_may_be_no_properties() {
        let ipma = |id: u16, index: u8| {
            let data = [
                &[0, 0, 0, 0, 0, 0, 0, 1][..],
                &id.to_be_bytes(),
                &[1, index],
            ]
            .concat();
            boxed(b"ipma", &[&data])
        };
        let heif = |boxes: &[&[u8]]| {
            let pitm = boxed(b"pitm", &[&[0, 0, 0, 0, 0, 1]]);
            let meta = boxed(b"meta", &[&[0; 4], &pitm, &boxes.concat()]);
            [FTYP, &meta].concat()
        };
        let turned = |file: &[u8]| quarter_turned(Cursor::new(file));
        let ipco = boxed(b"ipco", &[&boxed(b"irot", &[&[1]])]);
        let second = boxed(b"iprp", &[&ipco, &ipma(9, 1), &ipma(1, 1)]);
        assert_eq!(turned(&heif(&[&second])), Some(true));
        assert_eq!(turned(&heif(&[])), Some(false));
    }

    #[test]
    fn a_gifs_and_an_animated_webps_xmp_is_found() {
        assert_eq!(found(&a_gif(XMP)), only_xmp(XMP));
        assert_eq!(found(&an_animated_webp(XMP)), only_xmp(XMP));
        // After the first image it is not looked for.
        let mut late = a_gif(XMP);
        let image = late.iter().rposition(|byte| *byte == 0x2C).unwrap();
        let extension = late.windows(3).position(|w| w == b"\x21\xFF\x0B").unwrap();
        let extension: Vec<u8> = late.drain(extension..image).collect();
        late.pop();
        late.extend(extension);
        late.push(0x3B);
        assert_eq!(found(&late), Packets::default());
    }

    #[test]
    fn an_mp4s_and_a_movs_xmp_is_in_a_uuid_box_or_the_user_data() {
        let video = |file: &[u8]| video_xmp(Cursor::new(file));
        assert_eq!(video(&an_mp4(XMP)), Some(XMP.to_vec()));
        assert_eq!(video(&a_mov(XMP)), Some(XMP.to_vec()));
        // The top level's comes first.
        let both = [a_mov(b"of the user data"), boxed(b"uuid", &[XMP_UUID, XMP])].concat();
        assert_eq!(video(&both), Some(XMP.to_vec()));
        assert_eq!(video(&a_heif(XMP, false)), None);
    }

    /// The extended packet of `guid` in `file`.
    fn reassembled(file: &[u8], guid: &str) -> Option<Vec<u8>> {
        let mut file = Cursor::new(file);
        packets(&mut file).extended(&mut file, guid)
    }

    #[test]
    fn extended_xmp_is_the_named_guids_parts_all_of_them_or_none() {
        let extended = b"the whole extended packet";
        let file = a_jpeg_extended(XMP, extended);
        assert_eq!(reassembled(&file, GUID), Some(extended.to_vec()));
        assert_eq!(
            reassembled(&file, "FEDCBA9876543210FEDCBA9876543210"),
            Some(b"old".to_vec())
        );
        assert_eq!(reassembled(&file, "0123"), None);
        // A part missing, one twice, and a length that is not the parts'.
        let part = |whole, offset, bytes: &[u8]| {
            let guid = GUID.as_bytes();
            [vec![0xFF, 0xD8], extension(guid, whole, offset, bytes)].concat()
        };
        for file in [part(4, 0, b"ab"), part(4, 2, b"cd"), part(1, 0, b"ab")] {
            assert_eq!(reassembled(&file, GUID), None);
        }
        let twice = [part(4, 0, b"ab"), extension(GUID.as_bytes(), 4, 0, b"ab")].concat();
        assert_eq!(reassembled(&twice, GUID), None);
        // Over a packet's size.
        let limit = MAX_PACKET as usize;
        let chunks = vec![7u8; limit + 1];
        let mut big = vec![0xFF, 0xD8];
        for (number, chunk) in chunks.chunks(60_000).enumerate() {
            big.extend(extension(
                GUID.as_bytes(),
                limit + 1,
                number * 60_000,
                chunk,
            ));
        }
        assert_eq!(reassembled(&big, GUID), None);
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
            ..Packets::default()
        }
    }

    #[test]
    fn xmp_is_found_in_a_jpeg_a_png_a_webp_and_a_heif() {
        assert_eq!(
            found(&a_jpeg(XMP, b"some IPTC")),
            Packets {
                xmp: Some(XMP.to_vec()),
                iptc: Some(b"some IPTC".to_vec()),
                ..Packets::default()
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
            a_gif(XMP),
            an_animated_webp(XMP),
            a_jpeg_extended(XMP, b"extended"),
            media("photoshop.jpg"),
            media("iphone.heic"),
            media("sequence.avif"),
        ] {
            let whole = found(&file);
            for end in 0..file.len() {
                let cut = found(&file[..end]);
                assert!(cut.xmp.is_none() || cut.xmp == whole.xmp, "{end}");
                assert!(cut.iptc.is_none() || cut.iptc == whole.iptc, "{end}");
                let part = reassembled(&file[..end], GUID);
                assert!(part.is_none() || part == reassembled(&file, GUID), "{end}");
            }
        }
        for file in [an_mp4(XMP), a_mov(XMP)] {
            let video = |file: &[u8]| video_xmp(Cursor::new(file));
            for end in 0..file.len() {
                let cut = video(&file[..end]);
                assert!(cut.is_none() || cut.as_deref() == Some(XMP), "{end}");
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
            a_gif(XMP),
            a_jpeg_extended(XMP, b"extended"),
            an_mp4(XMP),
            a_mov(XMP),
        ] {
            for at in 0..file.len() {
                for byte in [0, 1, 0x7F, 0xFF] {
                    let mut changed = file.clone();
                    changed[at] = byte;
                    let packets = found(&changed);
                    reassembled(&changed, GUID);
                    let size = packets.xmp.map_or(0, |xmp| xmp.len());
                    assert!(size <= file.len());
                    let video = video_xmp(Cursor::new(&changed));
                    assert!(video.map_or(0, |xmp| xmp.len()) <= file.len());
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
    fn a_turned_heif(
        primary: u32,
        angle: u8,
        associated: &[u16],
        version: u8,
        flags: u8,
    ) -> Vec<u8> {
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
            assert_eq!(
                turned(&a_turned_heif(2, 1, &[2], version, flags)),
                Some(false)
            );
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
