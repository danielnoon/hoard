//! Reads the `DESCRIPTION` of a FLAC's or an Ogg's Vorbis comments, which `ffprobe` names
//! `comment`, as it does a comment. The file is anyone's: every length it gives is checked,
//! comments that are not wanted are read past without being kept, and what does not parse
//! is not there.

use std::fs::File;
use std::io::{self, BufReader, Read, Seek, SeekFrom};
use std::path::Path;

use super::container::MAX_PACKET;
use super::{clean, text};

/// The most bytes one comment block may have, its pictures included.
const MAX_COMMENTS: u64 = 64 << 20;

/// How many blocks or pages one file is walked through.
const MAX_PARTS: u32 = 100_000;

/// The names of the comments looked for, with their `=`.
const DESCRIPTION: &[u8] = b"DESCRIPTION=";
const PICTURE: &[u8] = b"METADATA_BLOCK_PICTURE=";

/// The first non-blank `DESCRIPTION` of the FLAC or Ogg at `path`. Reads the file on this
/// thread.
pub fn description(path: &Path) -> Option<String> {
    read(BufReader::new(File::open(path).ok()?))
}

fn read(mut file: impl Read + Seek) -> Option<String> {
    let start = after_id3(&mut file)?;
    file.seek(SeekFrom::Start(start)).ok()?;
    match &array(&mut file)? {
        b"fLaC" => flac(&mut file),
        b"OggS" => ogg(&mut file),
        _ => None,
    }
}

/// Where the file starts: past an ID3v2 tag, when it has one.
fn after_id3(file: &mut impl Read) -> Option<u64> {
    let head: [u8; 10] = array(file)?;
    if !head.starts_with(b"ID3") {
        return Some(0);
    }
    // Four bytes of 7 bits each, and a footer of the header's length with its flag.
    let size = head[6..]
        .iter()
        .fold(0, |size, byte| size << 7 | u64::from(byte & 0x7F));
    let footer = if head[5] & 0x10 == 0 { 0 } else { 10 };
    Some(10 + size + footer)
}

fn array<const N: usize>(from: &mut impl Read) -> Option<[u8; N]> {
    let mut bytes = [0; N];
    from.read_exact(&mut bytes).ok()?;
    Some(bytes)
}

/// Reads past `count` bytes, which must be there.
fn skip(from: &mut impl Read, count: u64) -> Option<()> {
    (io::copy(&mut from.take(count), &mut io::sink()).ok()? == count).then_some(())
}

/// The description in the comment block that starts `block`, which ends at its end.
fn comments(block: impl Read) -> Option<String> {
    comments_within(block, MAX_COMMENTS)
}

/// [`comments`] of a block of at most `most` bytes.
fn comments_within(block: impl Read, most: u64) -> Option<String> {
    let mut block = block.take(most);
    let length = |block: &mut io::Take<_>| Some(u64::from(u32::from_le_bytes(array(block)?)));
    let vendor = length(&mut block)?;
    skip(&mut block, vendor)?;
    let count = length(&mut block)?;
    // The bytes of the block but for its pictures.
    let mut others = 8 + vendor;
    let mut found = None;
    for _ in 0..count {
        let size = length(&mut block)?;
        let mut name = Vec::new();
        (&mut block)
            .take(size.min(PICTURE.len() as u64))
            .read_to_end(&mut name)
            .ok()?;
        let rest = size - name.len() as u64;
        if name.eq_ignore_ascii_case(PICTURE) {
            skip(&mut block, rest)?;
            continue;
        }
        others += 4 + size;
        if others > MAX_PACKET {
            return None;
        }
        let described = name
            .get(..DESCRIPTION.len())
            .is_some_and(|name| name.eq_ignore_ascii_case(DESCRIPTION));
        if found.is_none() && described {
            let mut value = name.split_off(DESCRIPTION.len());
            (&mut block).take(rest).read_to_end(&mut value).ok()?;
            if value.len() as u64 != size - DESCRIPTION.len() as u64 {
                return None;
            }
            found = clean(&text(&value));
        } else {
            skip(&mut block, rest)?;
        }
    }
    found
}

/// The comment block of a FLAC is its metadata block of type 4.
fn flac(file: &mut (impl Read + Seek)) -> Option<String> {
    for _ in 0..MAX_PARTS {
        let [header, a, b, c] = array(file)?;
        let length = u32::from_be_bytes([0, a, b, c]);
        if header & 0x7F == 4 {
            return comments(file.take(u64::from(length)));
        }
        if header & 0x80 != 0 {
            break;
        }
        file.seek(SeekFrom::Current(length.into())).ok()?;
    }
    None
}

/// The comments of an Ogg are the second packet of its first stream that is Vorbis, Opus
/// or FLAC.
fn ogg(file: &mut (impl Read + Seek)) -> Option<String> {
    // Back to before the capture pattern that told the format.
    file.seek(SeekFrom::Current(-4)).ok()?;
    let mut packet = Packet {
        file,
        pages: 0,
        serial: None,
        lacing: Vec::new(),
        next: 0,
        left: 0,
        ended: false,
    };
    // The first page of every stream comes before any other page.
    let prefix: &[u8] = loop {
        let page = packet.page()?;
        if !page.first {
            return None;
        }
        packet.lacing = page.lacing;
        (packet.next, packet.ended) = (0, false);
        packet.serial = Some(page.serial);
        let mut head = Vec::new();
        (&mut packet).take(8).read_to_end(&mut head).ok()?;
        let prefix: Option<&[u8]> = if head.starts_with(b"\x01vorbis") {
            Some(b"\x03vorbis")
        } else if head.starts_with(b"OpusHead") {
            Some(b"OpusTags")
        } else if head.starts_with(b"\x7fFLAC") {
            Some(b"")
        } else {
            None
        };
        // Past what is left of the packet and of its page.
        io::copy(&mut packet, &mut io::sink()).ok()?;
        if let Some(prefix) = prefix {
            break prefix;
        }
        packet.serial = None;
        let left = packet.lacing[packet.next..]
            .iter()
            .map(|size| i64::from(*size))
            .sum();
        packet.file.seek(SeekFrom::Current(left)).ok()?;
    };
    packet.ended = false;
    if prefix.is_empty() {
        let [header, a, b, c] = array(&mut packet)?;
        if header & 0x7F != 4 {
            return None;
        }
        return comments(packet.take(u32::from_be_bytes([0, a, b, c]).into()));
    }
    let mut head = vec![0; prefix.len()];
    packet.read_exact(&mut head).ok()?;
    if head != prefix {
        return None;
    }
    comments(packet)
}

/// A page of an Ogg.
struct Page {
    first: bool,
    serial: u32,
    /// The sizes of its segments.
    lacing: Vec<u8>,
}

/// Reads one packet of the stream `serial` after the other, putting each together from
/// its pages by their lacing.
struct Packet<'a, F> {
    file: &'a mut F,
    pages: u32,
    serial: Option<u32>,
    /// The page's segments, and which comes next.
    lacing: Vec<u8>,
    next: usize,
    /// The bytes left of the segment being read.
    left: u8,
    /// Whether the packet's last segment is taken up.
    ended: bool,
}

impl<F: Read + Seek> Packet<'_, F> {
    /// The header of the page that starts here, leaving the file at its data.
    fn page(&mut self) -> Option<Page> {
        self.pages += 1;
        if self.pages > MAX_PARTS {
            return None;
        }
        let header: [u8; 27] = array(self.file)?;
        if !header.starts_with(b"OggS\0") {
            return None;
        }
        let mut lacing = vec![0; usize::from(header[26])];
        self.file.read_exact(&mut lacing).ok()?;
        Some(Page {
            first: header[5] & 2 != 0,
            serial: u32::from_le_bytes([header[14], header[15], header[16], header[17]]),
            lacing,
        })
    }
}

impl<F: Read + Seek> Read for Packet<'_, F> {
    /// The end is the packet's; a file that ends in it is an error.
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        let cut = || io::Error::from(io::ErrorKind::UnexpectedEof);
        while self.left == 0 {
            if self.ended {
                return Ok(0);
            }
            let Some(&size) = self.lacing.get(self.next) else {
                let page = self.page().ok_or_else(cut)?;
                if Some(page.serial) == self.serial {
                    (self.lacing, self.next) = (page.lacing, 0);
                } else {
                    let size = page.lacing.iter().map(|size| i64::from(*size)).sum();
                    self.file.seek(SeekFrom::Current(size))?;
                }
                continue;
            };
            self.next += 1;
            (self.left, self.ended) = (size, size < 255);
        }
        let wanted = buffer.len().min(usize::from(self.left));
        let read = self.file.read(&mut buffer[..wanted])?;
        if read == 0 && wanted > 0 {
            return Err(cut());
        }
        self.left -= read as u8;
        Ok(read)
    }
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;

    use super::*;

    fn found(file: &[u8]) -> Option<String> {
        read(Cursor::new(file))
    }

    /// A comment block of these comments, without a framing bit.
    fn block(comments: &[&[u8]]) -> Vec<u8> {
        let part = |bytes: &[u8]| [&(bytes.len() as u32).to_le_bytes()[..], bytes].concat();
        let mut block = part(b"a vendor");
        block.extend((comments.len() as u32).to_le_bytes());
        for comment in comments {
            block.extend(part(comment));
        }
        block
    }

    fn flac_block(last: bool, kind: u8, data: &[u8]) -> Vec<u8> {
        let length = (data.len() as u32).to_be_bytes();
        [&[u8::from(last) << 7 | kind][..], &length[1..], data].concat()
    }

    fn a_flac(comments: &[&[u8]]) -> Vec<u8> {
        [
            b"fLaC".to_vec(),
            flac_block(false, 0, &[0; 34]),
            flac_block(true, 4, &block(comments)),
        ]
        .concat()
    }

    /// Pages of the stream `serial` that hold `packet`, of `per_page` segments at most.
    fn pages(serial: u32, first: bool, packet: &[u8], per_page: usize) -> Vec<Vec<u8>> {
        let mut lacing = vec![255u8; packet.len() / 255];
        lacing.push((packet.len() % 255) as u8);
        let mut data = packet;
        lacing
            .chunks(per_page)
            .enumerate()
            .map(|(number, sizes)| {
                let size = sizes.iter().map(|size| usize::from(*size)).sum();
                let (page, rest) = data.split_at(size);
                data = rest;
                let mut header = b"OggS\0".to_vec();
                header.push(if first && number == 0 { 2 } else { 0 });
                header.extend([0; 8]);
                header.extend(serial.to_le_bytes());
                header.extend([0; 8]);
                header.push(sizes.len() as u8);
                [&header[..], sizes, page].concat()
            })
            .collect()
    }

    /// An Ogg of a stream of video, then one of sound whose first packet starts with
    /// `head` and whose second is `tags`, their pages in turns.
    fn an_ogg(head: &[u8], tags: &[u8], per_page: usize) -> Vec<u8> {
        let video = |packet: &[u8], first| pages(1, first, packet, 255).concat();
        let mut file = video(b"\x80theora and more", true);
        file.extend(pages(2, true, &[head, &[0; 20]].concat(), 255).concat());
        for page in pages(2, false, tags, per_page) {
            file.extend(page);
            file.extend(video(&[7; 300], false));
        }
        file
    }

    fn vorbis(comments: &[&[u8]]) -> Vec<u8> {
        let tags = [b"\x03vorbis".to_vec(), block(comments), vec![1]].concat();
        an_ogg(b"\x01vorbis", &tags, 1)
    }

    fn opus(comments: &[&[u8]]) -> Vec<u8> {
        let tags = [b"OpusTags".to_vec(), block(comments)].concat();
        an_ogg(b"OpusHead", &tags, 1)
    }

    fn ogg_flac(comments: &[&[u8]]) -> Vec<u8> {
        an_ogg(b"\x7fFLAC", &flac_block(true, 4, &block(comments)), 1)
    }

    /// Makes a file of these comments.
    type File = fn(&[&[u8]]) -> Vec<u8>;

    const FILES: [File; 4] = [a_flac, vorbis, opus, ogg_flac];

    /// Long enough to span pages.
    const LONG: [u8; 600] = [b'x'; 600];

    #[test]
    fn the_first_description_that_is_not_blank_is_read_from_each_kind_of_file() {
        let long = [&b"COMMENT="[..], &LONG].concat();
        for file in FILES {
            let comments: [&[u8]; 4] = [
                &long,
                b"description= ",
                b"Description= By the sea ",
                b"DESCRIPTION=Second",
            ];
            assert_eq!(found(&file(&comments)).as_deref(), Some("By the sea"));
            assert_eq!(
                found(&file(&[b"COMMENT=No", b"DESCRIPTIONS=No", b"X"])),
                None
            );
            assert_eq!(found(&file(&[])), None);
        }
    }

    #[test]
    fn a_picture_may_make_a_block_larger_and_nothing_else_may() {
        let limit = MAX_PACKET as usize;
        let picture = [PICTURE, &vec![b'A'; limit]].concat();
        let other = [&b"LYRICS="[..], &vec![b'A'; limit]].concat();
        // Within a page count that a FLAC's block and a real Ogg have.
        for file in [a_flac as File, vorbis_in_large_pages] {
            let comments: [&[u8]; 2] = [&picture, b"DESCRIPTION=Seen"];
            assert_eq!(found(&file(&comments)).as_deref(), Some("Seen"));
            let comments: [&[u8]; 2] = [&other, b"DESCRIPTION=Seen"];
            assert_eq!(found(&file(&comments)), None);
        }
    }

    fn vorbis_in_large_pages(comments: &[&[u8]]) -> Vec<u8> {
        let tags = [b"\x03vorbis".to_vec(), block(comments)].concat();
        an_ogg(b"\x01vorbis", &tags, 255)
    }

    /// An ID3v2 tag of `size` bytes, with a footer or not, then `file`.
    fn tagged(size: usize, footer: bool, file: &[u8]) -> Vec<u8> {
        let size_bytes = [21, 14, 7, 0].map(|shift| (size >> shift) as u8 & 0x7F);
        let mut tagged = b"ID3\x04\0".to_vec();
        tagged.push(if footer { 0x10 } else { 0 });
        tagged.extend(size_bytes);
        tagged.extend(vec![0xAA; size]);
        if footer {
            tagged.extend([0; 10]);
        }
        tagged.extend(file);
        tagged
    }

    #[test]
    fn a_file_that_starts_with_an_id3_tag_is_read_past_it() {
        for make in [a_flac as File, vorbis] {
            let file = make(&[b"DESCRIPTION=Seen"]);
            for (size, footer) in [(0, false), (5, false), (300, false), (300, true)] {
                let tagged = tagged(size, footer, &file);
                assert_eq!(found(&tagged).as_deref(), Some("Seen"), "{size} {footer}");
                for end in 0..tagged.len() {
                    let cut = found(&tagged[..end]);
                    assert!(cut.is_none() || cut.as_deref() == Some("Seen"), "{end}");
                }
            }
        }
    }

    #[test]
    fn a_block_of_more_than_its_bound_is_none_pictures_and_all() {
        let picture = [PICTURE, &[b'A'; 100]].concat();
        let block = block(&[&picture, b"DESCRIPTION=Seen"]);
        let length = block.len() as u64;
        let within = |most| comments_within(&block[..], most);
        assert_eq!(within(length).as_deref(), Some("Seen"));
        assert_eq!(within(length - 1), None);
    }

    #[test]
    fn a_file_that_is_cut_or_changed_gives_the_description_or_none() {
        for file in FILES {
            let long = [&b"COMMENT="[..], &LONG].concat();
            let comments: [&[u8]; 2] = [b"DESCRIPTION=Seen", &long];
            let file = file(&comments);
            for end in 0..file.len() {
                let cut = found(&file[..end]);
                assert!(cut.is_none() || cut.as_deref() == Some("Seen"), "{end}");
            }
            for at in 0..file.len() {
                for byte in [0, 1, 0x7F, 0xFF] {
                    let mut changed = file.clone();
                    changed[at] = byte;
                    let size = found(&changed).map_or(0, |text| text.len());
                    assert!(size <= 2 * file.len());
                }
            }
        }
    }
}
