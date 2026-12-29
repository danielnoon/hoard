//! Whether a JPEG XL picture was stored without loss, read from its own header
//! (docs/design/server.md, "Converting"): `ffprobe` does not say.
//!
//! A codestream's `xyb_encoded` bit is set when its pixels are XYB-encoded, which is
//! lossy; a container's `jbrd` box holds the data to rebuild a JPEG, so its picture was
//! stored with loss too. The fields before `xyb_encoded` are read by the bit layout of
//! ISO/IEC 18181-1 (libjxl's `lib/jxl/headers.cc` and `image_metadata.cc`).

use std::io::{Read, Seek, SeekFrom};

/// How much of a codestream [`lossless`] reads.
pub const HEAD: usize = 64 * 1024;

/// The container's signature box.
const CONTAINER: &[u8] = b"\0\0\0\x0cJXL \r\n\x87\n";

/// A bare codestream's signature.
const CODESTREAM: &[u8] = b"\xff\x0a";

/// The most boxes a container is walked through.
const MAX_BOXES: usize = 10_000;

/// Whether the JPEG XL `file` was stored without loss: `Some(false)` when its pixels are
/// XYB-encoded or its container holds a `jbrd` box, `Some(true)` otherwise, `None` when
/// it cannot be read or does not parse. A container is walked box by box, at most
/// [`MAX_BOXES`] of them; of the codestream at most [`HEAD`] bytes are read.
pub fn lossless(mut file: impl Read + Seek) -> Option<bool> {
    let start = read_up_to(&mut file, CONTAINER.len())?;
    let codestream = if start == CONTAINER {
        match in_boxes(&mut file)? {
            InBoxes::Jpeg => return Some(false),
            InBoxes::Codestream(codestream) => codestream,
        }
    } else {
        file.seek(SeekFrom::Start(0)).ok()?;
        read_up_to(&mut file, HEAD)?
    };
    let header = codestream.strip_prefix(CODESTREAM)?;
    xyb_encoded(header).map(|xyb| !xyb)
}

/// The next `length` bytes of `file`, or fewer where it ends first.
fn read_up_to(file: &mut impl Read, length: usize) -> Option<Vec<u8>> {
    let mut bytes = Vec::new();
    file.take(length as u64).read_to_end(&mut bytes).ok()?;
    Some(bytes)
}

/// What a container's boxes hold first.
enum InBoxes {
    /// A `jbrd` box: the picture is a recompressed JPEG.
    Jpeg,
    /// The start of the codestream: the `jxlc` box's, or the first `jxlp` box's after
    /// its index.
    Codestream(Vec<u8>),
}

/// Walks a container's boxes after the signature to a `jbrd` box or the codestream;
/// `None` when the file ends first or there are too many.
fn in_boxes(file: &mut (impl Read + Seek)) -> Option<InBoxes> {
    for _ in 0..MAX_BOXES {
        let start = read_up_to(file, 8)?;
        let size = u32::from_be_bytes(start.get(0..4)?.try_into().ok()?);
        let kind: [u8; 4] = start.get(4..8)?.try_into().ok()?;
        let (header, end) = match size {
            // To the end of the file.
            0 => (8, u64::MAX),
            1 => (
                16,
                u64::from_be_bytes(read_up_to(file, 8)?.try_into().ok()?),
            ),
            size => (8, u64::from(size)),
        };
        let body = end.checked_sub(header)?;
        let head = usize::try_from(body).map_or(HEAD, |body| body.min(HEAD));
        match &kind {
            b"jbrd" => return Some(InBoxes::Jpeg),
            b"jxlc" => return read_up_to(file, head).map(InBoxes::Codestream),
            b"jxlp" => {
                let mut part = read_up_to(file, head)?;
                (part.len() >= 4).then(|| part.drain(..4))?;
                return Some(InBoxes::Codestream(part));
            }
            _ => {}
        }
        file.seek(SeekFrom::Current(i64::try_from(body).ok()?))
            .ok()?;
    }
    None
}

/// Reads the bits of a codestream, least significant first.
struct Bits<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl Bits<'_> {
    fn bit(&mut self) -> Option<bool> {
        let byte = self.bytes.get(self.at / 8)?;
        let bit = byte >> (self.at % 8) & 1;
        self.at += 1;
        Some(bit == 1)
    }

    /// `n` bits, at most 32, the first read the least significant.
    fn bits(&mut self, n: u32) -> Option<u32> {
        let mut value = 0u32;
        for i in 0..n {
            value |= u32::from(self.bit()?) << i;
        }
        Some(value)
    }

    /// The format's `U32`: two bits choose one of four distributions.
    fn u32(&mut self, choices: [Dist; 4]) -> Option<u32> {
        match choices[self.bits(2)? as usize] {
            Dist::Val(value) => Some(value),
            Dist::Bits(n, offset) => self.bits(n)?.checked_add(offset),
        }
    }
}

/// One of a `U32`'s distributions: a constant, or `n` bits added to an offset.
#[derive(Clone, Copy)]
enum Dist {
    Val(u32),
    Bits(u32, u32),
}

use Dist::{Bits as B, Val as V};

/// Reads the SizeHeader and the ImageMetadata up to `xyb_encoded`, which it answers.
fn xyb_encoded(header: &[u8]) -> Option<bool> {
    let mut bits = Bits {
        bytes: header,
        at: 0,
    };
    size_header(&mut bits)?;
    // ImageMetadata.
    let all_default = bits.bit()?;
    if all_default {
        // Its default is XYB.
        return Some(true);
    }
    let extra_fields = bits.bit()?;
    if extra_fields {
        bits.bits(3)?; // orientation
        if bits.bit()? {
            size_header(&mut bits)?; // intrinsic size
        }
        if bits.bit()? {
            preview_header(&mut bits)?;
        }
        if bits.bit()? {
            animation_header(&mut bits)?;
        }
    }
    bit_depth(&mut bits)?;
    bits.bit()?; // modular_16_bit_buffer_sufficient
    let extra_channels = bits.u32([V(0), V(1), B(4, 2), B(12, 1)])?;
    for _ in 0..extra_channels {
        extra_channel_info(&mut bits)?;
    }
    bits.bit()
}

fn size_header(bits: &mut Bits<'_>) -> Option<()> {
    let small = bits.bit()?;
    let size = [B(9, 1), B(13, 1), B(18, 1), B(30, 1)];
    if small {
        bits.bits(5)?;
    } else {
        bits.u32(size)?;
    }
    let ratio = bits.bits(3)?;
    if ratio == 0 {
        if small {
            bits.bits(5)?;
        } else {
            bits.u32(size)?;
        }
    }
    Some(())
}

fn preview_header(bits: &mut Bits<'_>) -> Option<()> {
    let div8 = bits.bit()?;
    let size = if div8 {
        [V(16), V(32), B(5, 1), B(9, 33)]
    } else {
        [B(6, 1), B(8, 65), B(10, 321), B(12, 1345)]
    };
    bits.u32(size)?;
    if bits.bits(3)? == 0 {
        bits.u32(size)?;
    }
    Some(())
}

fn animation_header(bits: &mut Bits<'_>) -> Option<()> {
    bits.u32([V(100), V(1000), B(10, 1), B(30, 1)])?; // ticks per second, numerator
    bits.u32([V(1), V(1001), B(8, 1), B(10, 1)])?; // and denominator
    bits.u32([V(0), B(3, 0), B(16, 0), B(32, 0)])?; // loops
    bits.bit()?; // have_timecodes
    Some(())
}

fn bit_depth(bits: &mut Bits<'_>) -> Option<()> {
    let floating = bits.bit()?;
    if floating {
        bits.u32([V(32), V(16), V(24), B(6, 1)])?;
        bits.bits(4)?; // exponent bits
    } else {
        bits.u32([V(8), V(10), V(12), B(6, 1)])?;
    }
    Some(())
}

/// An extra channel's type that is alpha, a spot colour, a colour filter array.
const ALPHA: u32 = 0;
const SPOT_COLOUR: u32 = 2;
const CFA: u32 = 5;

fn extra_channel_info(bits: &mut Bits<'_>) -> Option<()> {
    if bits.bit()? {
        // All default: an 8-bit alpha channel.
        return Some(());
    }
    let kind = bits.u32([V(0), V(1), B(4, 2), B(6, 18)])?;
    bit_depth(bits)?;
    bits.u32([V(0), V(3), V(4), B(3, 1)])?; // dim_shift
    let name = bits.u32([V(0), B(4, 0), B(5, 16), B(10, 48)])?;
    for _ in 0..name {
        bits.bits(8)?;
    }
    match kind {
        ALPHA => {
            bits.bit()?; // alpha_associated
        }
        SPOT_COLOUR => {
            for _ in 0..4 {
                bits.bits(16)?;
            }
        }
        CFA => {
            bits.u32([V(1), B(2, 0), B(4, 3), B(8, 19)])?;
        }
        _ => {}
    }
    Some(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// [`super::lossless`] of the bytes `head`.
    fn lossless(head: &[u8]) -> Option<bool> {
        super::lossless(std::io::Cursor::new(head))
    }

    /// Writes bits least significant first, as the format reads them.
    #[derive(Default)]
    struct Writer {
        bytes: Vec<u8>,
        at: usize,
    }

    impl Writer {
        fn bit(&mut self, bit: bool) -> &mut Self {
            if self.at.is_multiple_of(8) {
                self.bytes.push(0);
            }
            if bit {
                *self.bytes.last_mut().unwrap() |= 1 << (self.at % 8);
            }
            self.at += 1;
            self
        }

        fn bits(&mut self, n: u32, value: u32) -> &mut Self {
            for i in 0..n {
                self.bit(value >> i & 1 == 1);
            }
            self
        }

        /// A `U32` whose distribution `selector` holds `n` bits of `value`.
        fn u32(&mut self, selector: u32, n: u32, value: u32) -> &mut Self {
            self.bits(2, selector).bits(n, value)
        }

        fn codestream(&self) -> Vec<u8> {
            let mut bytes = CODESTREAM.to_vec();
            bytes.extend(&self.bytes);
            bytes
        }
    }

    /// A small square SizeHeader, then ImageMetadata that is not all default with
    /// `extra` fields or none, 8 bits a channel, `channels` extra channels written by the
    /// closure, then `xyb_encoded`, and a few bytes of what follows.
    fn header(
        extra: bool,
        channels: u32,
        write_channels: impl Fn(&mut Writer),
        xyb: bool,
    ) -> Writer {
        let mut w = Writer::default();
        w.bit(true).bits(5, 7).bits(3, 1); // small, 64 high, ratio 1:1
        w.bit(false).bit(extra);
        if extra {
            w.bits(3, 5); // orientation 6
            w.bit(true); // intrinsic size, not small: 1000 by 800
            w.bit(false).u32(0, 9, 999).bits(3, 0).u32(0, 9, 799);
            w.bit(true); // a preview, div8, 16 by 16
            w.bit(true).u32(0, 0, 0).bits(3, 1);
            w.bit(true); // an animation: 1000/1001 ticks, 3 loops, no timecodes
            w.u32(1, 0, 0).u32(1, 0, 0).u32(1, 3, 3).bit(false);
        }
        w.bit(false).u32(0, 0, 0); // integer samples, 8 bits
        w.bit(true); // modular_16_bit_buffer_sufficient
        match channels {
            0 => w.u32(0, 0, 0),
            1 => w.u32(1, 0, 0),
            n => w.u32(2, 4, n - 2),
        };
        write_channels(&mut w);
        w.bit(xyb);
        w.bits(16, 0xbeef);
        w
    }

    fn plain(xyb: bool) -> Vec<u8> {
        header(false, 0, |_| {}, xyb).codestream()
    }

    fn boxed(kind: &[u8; 4], body: &[u8]) -> Vec<u8> {
        let mut bytes = u32::try_from(8 + body.len())
            .unwrap()
            .to_be_bytes()
            .to_vec();
        bytes.extend(kind);
        bytes.extend(body);
        bytes
    }

    fn container(boxes: &[Vec<u8>]) -> Vec<u8> {
        let mut bytes = CONTAINER.to_vec();
        bytes.extend(boxed(b"ftyp", b"jxl \0\0\0\0jxl "));
        boxes.iter().for_each(|b| bytes.extend(b));
        bytes
    }

    #[test]
    fn a_bare_codestream_is_lossless_unless_xyb_encoded() {
        assert_eq!(lossless(&plain(false)), Some(true));
        assert_eq!(lossless(&plain(true)), Some(false));
    }

    #[test]
    fn metadata_all_default_is_xyb_encoded() {
        let mut w = Writer::default();
        w.bit(true).bits(5, 7).bits(3, 1).bit(true).bits(8, 0);
        assert_eq!(lossless(&w.codestream()), Some(false));
    }

    #[test]
    fn the_fields_before_xyb_encoded_are_read_past() {
        let channels = |w: &mut Writer| {
            w.bit(true); // all default: alpha
            // Alpha, 10 bits, no shift, named "a", not associated.
            w.bit(false)
                .u32(0, 0, 0)
                .bit(false)
                .u32(1, 0, 0)
                .u32(0, 0, 0);
            w.u32(1, 4, 1).bits(8, u32::from(b'a')).bit(false);
            // A spot colour of 8 bits, shift 3, no name, its four F16s.
            w.bit(false)
                .u32(2, 4, 0)
                .bit(false)
                .u32(0, 0, 0)
                .u32(1, 0, 0);
            w.u32(0, 0, 0)
                .bits(16, 1)
                .bits(16, 2)
                .bits(16, 3)
                .bits(16, 4);
            // A colour filter array of 32-bit floats, its channel 7.
            w.bit(false).u32(2, 4, 3).bit(true).u32(0, 0, 0).bits(4, 7);
            w.u32(0, 0, 0).u32(0, 0, 0).u32(2, 4, 4);
        };
        for xyb in [false, true] {
            let codestream = header(true, 4, channels, xyb).codestream();
            assert_eq!(lossless(&codestream), Some(!xyb), "xyb {xyb}");
        }
        // A large size header with ratio 0.
        let mut w = Writer::default();
        w.bit(false)
            .u32(3, 30, 70_000)
            .bits(3, 0)
            .u32(2, 18, 99_999);
        w.bit(false)
            .bit(false)
            .bit(false)
            .u32(3, 6, 15)
            .bit(true)
            .u32(0, 0, 0);
        w.bit(false).bits(8, 0);
        assert_eq!(lossless(&w.codestream()), Some(true));
    }

    #[test]
    fn a_container_holds_its_codestream_in_a_jxlc_or_the_first_jxlp_box() {
        for xyb in [false, true] {
            let jxlc = container(&[boxed(b"Exif", b"\0\0\0\0MM"), boxed(b"jxlc", &plain(xyb))]);
            assert_eq!(lossless(&jxlc), Some(!xyb));
            let mut first = 0u32.to_be_bytes().to_vec();
            first.extend(plain(xyb));
            let mut last = 0x8000_0001u32.to_be_bytes().to_vec();
            last.extend(b"rest");
            let jxlp = container(&[boxed(b"jxlp", &first), boxed(b"jxlp", &last)]);
            assert_eq!(lossless(&jxlp), Some(!xyb));
        }
    }

    #[test]
    fn a_container_with_a_jbrd_box_is_a_recompressed_jpeg() {
        let jpeg = container(&[
            boxed(b"jbrd", b"reconstruction"),
            boxed(b"jxlc", &plain(false)),
        ]);
        assert_eq!(lossless(&jpeg), Some(false));
    }

    #[test]
    fn a_codestream_past_the_first_64_kib_is_judged_by_its_header() {
        let padding = boxed(b"Exif", &vec![0; HEAD + 100]);
        for xyb in [false, true] {
            let file = container(&[padding.clone(), boxed(b"jxlc", &plain(xyb))]);
            assert_eq!(lossless(&file), Some(!xyb));
        }
        let jpeg = container(&[padding, boxed(b"jbrd", b"x")]);
        assert_eq!(lossless(&jpeg), Some(false));
    }

    #[test]
    fn a_container_of_endless_boxes_cannot_tell() {
        let boxes = vec![boxed(b"free", b""); MAX_BOXES];
        let mut boxes = boxes;
        boxes.push(boxed(b"jxlc", &plain(false)));
        assert_eq!(lossless(&container(&boxes)), None);
    }

    #[test]
    fn a_header_that_ends_early_cannot_tell() {
        let whole = header(
            true,
            4,
            |w| {
                w.bit(true).bit(true).bit(true).bit(true);
            },
            false,
        )
        .codestream();
        assert_eq!(lossless(&whole), Some(true));
        // Cut before xyb_encoded.
        for cut in [0, 1, 2, 3, 5, whole.len() - 3] {
            assert_eq!(lossless(&whole[..cut]), None, "cut at {cut}");
        }
        let boxes = container(&[boxed(b"jxlc", &plain(false))]);
        assert_eq!(lossless(&boxes[..CONTAINER.len() + 10]), None);
        assert_eq!(lossless(b"not a JPEG XL at all"), None);
    }
}
