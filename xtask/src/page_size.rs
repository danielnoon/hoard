//! The 16 KB page-size check on an APK, read directly from its bytes.
//!
//! Android devices with 16 KB pages load a native library only if every `LOAD` segment
//! is aligned to 16 KB, and they map an uncompressed library straight out of the APK
//! only if it starts on a 16 KB boundary inside the archive. This module checks both for
//! each `lib/<abi>/*.so` in the APK, the way `zipalign -c -P 16` and `llvm-readelf -l`
//! do, without needing either tool. Design: docs/design/android.md, "16 KB page size".

/// The page size the libraries must suit.
pub const PAGE: u64 = 16 * 1024;

/// What the check found for one packaged library.
#[derive(Debug, PartialEq, Eq)]
pub struct Library {
    /// The path inside the APK, such as `lib/arm64-v8a/libhoard_core.so`.
    pub path: String,
    pub verdict: Verdict,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Verdict {
    /// Stored on a 16 KB boundary; the smallest `LOAD` alignment is given.
    Aligned { min_load_align: u64 },
    /// A 32-bit library. Android's 16 KB requirement covers 64-bit libraries only.
    Exempt32Bit,
    /// Stored compressed, so it is extracted at install and cannot be mapped from the
    /// APK. The Android plugin stores libraries uncompressed for `minSdk` 23 and later,
    /// so this means the build changed.
    Compressed,
    /// Stored uncompressed at an offset that is not a multiple of 16 KB.
    Misplaced { offset: u64 },
    /// A `LOAD` segment aligned to less than 16 KB.
    SmallLoadAlign { align: u64 },
    /// Not a readable 64-bit little-endian ELF file.
    Unreadable(String),
}

impl Verdict {
    pub fn passes(&self) -> bool {
        matches!(self, Verdict::Aligned { .. } | Verdict::Exempt32Bit)
    }
}

/// Checks every native library in an APK. Fails only when the APK itself cannot be
/// read; each library's own result is in its [`Verdict`].
pub fn check_apk(apk: &[u8]) -> Result<Vec<Library>, String> {
    let mut libraries = Vec::new();
    for entry in zip_entries(apk)? {
        if !is_native_library(&entry.name) {
            continue;
        }
        let verdict = library_verdict(apk, &entry)?;
        libraries.push(Library {
            path: entry.name,
            verdict,
        });
    }
    Ok(libraries)
}

/// `lib/<abi>/<name>.so`, the only place Android loads native libraries from.
fn is_native_library(name: &str) -> bool {
    let mut parts = name.split('/');
    matches!(
        (parts.next(), parts.next(), parts.next(), parts.next()),
        (Some("lib"), Some(abi), Some(file), None) if !abi.is_empty() && file.ends_with(".so")
    )
}

fn library_verdict(apk: &[u8], entry: &ZipEntry) -> Result<Verdict, String> {
    const STORED: u16 = 0;
    if entry.method != STORED {
        return Ok(Verdict::Compressed);
    }
    let offset = data_offset(apk, entry)?;
    let end = offset
        .checked_add(u64::from(entry.size))
        .filter(|&end| end <= apk.len() as u64)
        .ok_or_else(|| format!("{}: its data runs past the end of the APK", entry.name))?;
    let elf = &apk[offset as usize..end as usize];
    Ok(match elf_load_alignments(elf) {
        Err(why) => Verdict::Unreadable(why),
        Ok(Elf::Bits32) => Verdict::Exempt32Bit,
        Ok(Elf::Bits64 { min_load_align }) => {
            if offset % PAGE != 0 {
                Verdict::Misplaced { offset }
            } else if min_load_align < PAGE {
                Verdict::SmallLoadAlign {
                    align: min_load_align,
                }
            } else {
                Verdict::Aligned { min_load_align }
            }
        }
    })
}

// ---------------------------------------------------------------------------------
// Zip: just enough to find each entry's name, method and where its data starts.
// Layout: PKWARE APPNOTE.TXT, sections 4.3.7 (local header), 4.3.12 (central
// directory header) and 4.3.16 (end of central directory record).
// ---------------------------------------------------------------------------------

struct ZipEntry {
    name: String,
    method: u16,
    size: u32,
    local_header: u32,
}

fn zip_entries(zip: &[u8]) -> Result<Vec<ZipEntry>, String> {
    const END_SIGNATURE: u32 = 0x0605_4b50;
    const CENTRAL_SIGNATURE: u32 = 0x0201_4b50;
    const END_LEN: usize = 22;
    const MAX_COMMENT: usize = 0xffff;

    // The end record is the last thing in the file, followed only by its comment, so
    // a signature is the record only if its comment length reaches the end exactly.
    let earliest = zip.len().saturating_sub(END_LEN + MAX_COMMENT);
    let end = (earliest..=zip.len().saturating_sub(END_LEN))
        .rev()
        .find(|&at| {
            u32_at(zip, at) == Some(END_SIGNATURE)
                && u16_at(zip, at + 20)
                    .is_some_and(|comment| at + END_LEN + usize::from(comment) == zip.len())
        })
        .ok_or("not a zip archive: no end of central directory record")?;
    let count = u16_at(zip, end + 10).ok_or("truncated end record")?;
    let central = u32_at(zip, end + 16).ok_or("truncated end record")?;
    if count == 0xffff || central == 0xffff_ffff {
        return Err("a zip64 archive, which this check does not read".to_owned());
    }

    let mut entries = Vec::with_capacity(count.into());
    let mut at = central as usize;
    for _ in 0..count {
        if u32_at(zip, at) != Some(CENTRAL_SIGNATURE) {
            return Err(format!("no central directory header at offset {at}"));
        }
        let field = |offset: usize| u16_at(zip, at + offset).ok_or("truncated central directory");
        let method = field(10)?;
        let name_len = usize::from(field(28)?);
        let extra_len = usize::from(field(30)?);
        let comment_len = usize::from(field(32)?);
        let size = u32_at(zip, at + 20).ok_or("truncated central directory")?;
        let local_header = u32_at(zip, at + 42).ok_or("truncated central directory")?;
        if size == u32::MAX || local_header == u32::MAX {
            return Err("an entry with zip64 fields, which this check does not read".to_owned());
        }
        let name = zip
            .get(at + 46..at + 46 + name_len)
            .ok_or("truncated central directory")?;
        entries.push(ZipEntry {
            name: String::from_utf8_lossy(name).into_owned(),
            method,
            size,
            local_header,
        });
        at += 46 + name_len + extra_len + comment_len;
    }
    Ok(entries)
}

/// Where an entry's data starts: after its local header, whose name and extra field
/// can differ in length from the central directory's copy.
fn data_offset(zip: &[u8], entry: &ZipEntry) -> Result<u64, String> {
    const LOCAL_SIGNATURE: u32 = 0x0403_4b50;
    let at = entry.local_header as usize;
    if u32_at(zip, at) != Some(LOCAL_SIGNATURE) {
        return Err(format!("{}: no local header at offset {at}", entry.name));
    }
    let truncated = || format!("{}: truncated local header", entry.name);
    let name_len = u16_at(zip, at + 26).ok_or_else(truncated)?;
    let extra_len = u16_at(zip, at + 28).ok_or_else(truncated)?;
    Ok(at as u64 + 30 + u64::from(name_len) + u64::from(extra_len))
}

// ---------------------------------------------------------------------------------
// ELF: the class, and the alignment of each LOAD program header.
// Layout: the System V ABI's ELF-64 object file format.
// ---------------------------------------------------------------------------------

enum Elf {
    Bits32,
    Bits64 { min_load_align: u64 },
}

fn elf_load_alignments(elf: &[u8]) -> Result<Elf, String> {
    const PT_LOAD: u32 = 1;
    if elf.get(..4) != Some(b"\x7fELF") {
        return Err("not an ELF file".to_owned());
    }
    match elf.get(4) {
        Some(1) => return Ok(Elf::Bits32),
        Some(2) => {}
        other => return Err(format!("unknown ELF class {other:?}")),
    }
    if elf.get(5) != Some(&1) {
        return Err("not little-endian".to_owned());
    }
    let truncated = || "truncated ELF header".to_owned();
    let table =
        usize::try_from(u64_at(elf, 0x20).ok_or_else(truncated)?).map_err(|_| truncated())?;
    let entry_size = usize::from(u16_at(elf, 0x36).ok_or_else(truncated)?);
    if entry_size < 0x38 {
        return Err(format!(
            "program headers of {entry_size} bytes, too small for ELF-64"
        ));
    }
    let count = usize::from(u16_at(elf, 0x38).ok_or_else(truncated)?);

    let mut min_load_align = None;
    for index in 0..count {
        let header = table + index * entry_size;
        let truncated = || format!("truncated program header {index}");
        if u32_at(elf, header).ok_or_else(truncated)? == PT_LOAD {
            let align = u64_at(elf, header + 0x30).ok_or_else(truncated)?;
            min_load_align = Some(min_load_align.map_or(align, |min: u64| min.min(align)));
        }
    }
    let min_load_align = min_load_align.ok_or("no LOAD segment")?;
    Ok(Elf::Bits64 { min_load_align })
}

fn bytes_at<const N: usize>(data: &[u8], at: usize) -> Option<[u8; N]> {
    data.get(at..at.checked_add(N)?)?.try_into().ok()
}

fn u16_at(data: &[u8], at: usize) -> Option<u16> {
    bytes_at(data, at).map(u16::from_le_bytes)
}

fn u32_at(data: &[u8], at: usize) -> Option<u32> {
    bytes_at(data, at).map(u32::from_le_bytes)
}

fn u64_at(data: &[u8], at: usize) -> Option<u64> {
    bytes_at(data, at).map(u64::from_le_bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    const PT_LOAD: u32 = 1;
    const PT_DYNAMIC: u32 = 2;

    /// A minimal 64-bit little-endian ELF file: a header and the given program headers
    /// as `(type, align)`.
    fn elf64(segments: &[(u32, u64)]) -> Vec<u8> {
        let mut elf = vec![0u8; 64];
        elf[..4].copy_from_slice(b"\x7fELF");
        elf[4] = 2; // ELFCLASS64
        elf[5] = 1; // little-endian
        elf[6] = 1; // version
        elf[0x20..0x28].copy_from_slice(&64u64.to_le_bytes()); // e_phoff
        elf[0x36..0x38].copy_from_slice(&56u16.to_le_bytes()); // e_phentsize
        elf[0x38..0x3a].copy_from_slice(&(segments.len() as u16).to_le_bytes()); // e_phnum
        for &(kind, align) in segments {
            let mut header = vec![0u8; 56];
            header[..4].copy_from_slice(&kind.to_le_bytes());
            header[0x30..0x38].copy_from_slice(&align.to_le_bytes());
            elf.extend(header);
        }
        elf
    }

    fn elf32() -> Vec<u8> {
        let mut elf = vec![0u8; 52];
        elf[..4].copy_from_slice(b"\x7fELF");
        elf[4] = 1; // ELFCLASS32
        elf[5] = 1;
        elf
    }

    struct Entry {
        name: &'static str,
        data: Vec<u8>,
        /// 0 is stored, 8 is deflate. The data is not actually compressed: the check
        /// must refuse a compressed library without reading it.
        method: u16,
        /// Where the data should start in the archive; padding goes in the local
        /// header's extra field, as zipalign does. `None` leaves no padding.
        data_at: Option<u64>,
    }

    fn stored(name: &'static str, data: Vec<u8>) -> Entry {
        Entry {
            name,
            data,
            method: 0,
            data_at: None,
        }
    }

    fn stored_at(name: &'static str, data: Vec<u8>, data_at: u64) -> Entry {
        Entry {
            data_at: Some(data_at),
            ..stored(name, data)
        }
    }

    /// Writes a zip archive the way an APK is laid out: local headers and data, then
    /// the central directory and its end record.
    fn zip(entries: &[Entry]) -> Vec<u8> {
        let mut out = Vec::new();
        let mut central = Vec::new();
        for entry in entries {
            let offset = out.len() as u32;
            let name = entry.name.as_bytes();
            let header_end = out.len() as u64 + 30 + name.len() as u64;
            let padding = match entry.data_at {
                Some(at) => usize::try_from(at - header_end).expect("data_at is after the header"),
                None => 0,
            };
            let size = entry.data.len() as u32;

            out.extend(0x04034b50u32.to_le_bytes());
            out.extend(20u16.to_le_bytes()); // version needed
            out.extend(0u16.to_le_bytes()); // flags
            out.extend(entry.method.to_le_bytes());
            out.extend([0u8; 8]); // time, date, crc
            out.extend(size.to_le_bytes()); // compressed size
            out.extend(size.to_le_bytes()); // uncompressed size
            out.extend((name.len() as u16).to_le_bytes());
            out.extend((padding as u16).to_le_bytes());
            out.extend(name);
            out.extend(vec![0u8; padding]);
            out.extend(&entry.data);

            central.extend(0x02014b50u32.to_le_bytes());
            central.extend(20u16.to_le_bytes()); // version made by
            central.extend(20u16.to_le_bytes()); // version needed
            central.extend(0u16.to_le_bytes()); // flags
            central.extend(entry.method.to_le_bytes());
            central.extend([0u8; 8]); // time, date, crc
            central.extend(size.to_le_bytes());
            central.extend(size.to_le_bytes());
            central.extend((name.len() as u16).to_le_bytes());
            central.extend(0u16.to_le_bytes()); // extra length
            central.extend(0u16.to_le_bytes()); // comment length
            central.extend([0u8; 8]); // disk, internal and external attributes
            central.extend(offset.to_le_bytes());
            central.extend(name);
        }
        let central_offset = out.len() as u32;
        let central_size = central.len() as u32;
        out.extend(central);
        out.extend(0x06054b50u32.to_le_bytes());
        out.extend([0u8; 4]); // disk numbers
        out.extend((entries.len() as u16).to_le_bytes());
        out.extend((entries.len() as u16).to_le_bytes());
        out.extend(central_size.to_le_bytes());
        out.extend(central_offset.to_le_bytes());
        out.extend(0u16.to_le_bytes()); // comment length
        out
    }

    fn verdicts(apk: &[u8]) -> Vec<(String, Verdict)> {
        check_apk(apk)
            .expect("the APK is readable")
            .into_iter()
            .map(|library| (library.path, library.verdict))
            .collect()
    }

    const LIB: &str = "lib/arm64-v8a/libhoard_core.so";

    #[test]
    fn an_aligned_library_passes() {
        let apk = zip(&[
            stored("AndroidManifest.xml", vec![1, 2, 3]),
            stored_at(
                LIB,
                elf64(&[(PT_LOAD, 0x4000), (PT_DYNAMIC, 8), (PT_LOAD, 0x10000)]),
                PAGE,
            ),
        ]);
        assert_eq!(
            verdicts(&apk),
            [(
                LIB.to_owned(),
                Verdict::Aligned {
                    min_load_align: 0x4000
                }
            )]
        );
    }

    #[test]
    fn a_load_segment_aligned_to_4_kb_fails() {
        let apk = zip(&[stored_at(
            LIB,
            elf64(&[(PT_LOAD, 0x4000), (PT_LOAD, 0x1000)]),
            PAGE,
        )]);
        let found = verdicts(&apk);
        assert_eq!(
            found,
            [(LIB.to_owned(), Verdict::SmallLoadAlign { align: 0x1000 })]
        );
        assert!(!found[0].1.passes());
    }

    #[test]
    fn a_library_stored_off_a_16_kb_boundary_fails() {
        let apk = zip(&[stored_at(LIB, elf64(&[(PT_LOAD, 0x4000)]), 4096)]);
        let found = verdicts(&apk);
        assert_eq!(
            found,
            [(LIB.to_owned(), Verdict::Misplaced { offset: 4096 })]
        );
        assert!(!found[0].1.passes());
    }

    #[test]
    fn a_compressed_library_fails() {
        let apk = zip(&[Entry {
            method: 8,
            ..stored_at(LIB, elf64(&[(PT_LOAD, 0x4000)]), PAGE)
        }]);
        let found = verdicts(&apk);
        assert_eq!(found, [(LIB.to_owned(), Verdict::Compressed)]);
        assert!(!found[0].1.passes());
    }

    #[test]
    fn a_32_bit_library_is_exempt() {
        let path = "lib/armeabi-v7a/libhoard_core.so";
        let apk = zip(&[stored_at(path, elf32(), 100)]);
        assert_eq!(verdicts(&apk), [(path.to_owned(), Verdict::Exempt32Bit)]);
    }

    #[test]
    fn a_library_with_no_load_segment_is_unreadable() {
        let apk = zip(&[stored_at(LIB, elf64(&[(PT_DYNAMIC, 8)]), PAGE)]);
        assert!(matches!(verdicts(&apk)[..], [(_, Verdict::Unreadable(_))]));
    }

    #[test]
    fn a_library_that_is_not_elf_is_unreadable() {
        let apk = zip(&[stored_at(LIB, b"not an ELF file".to_vec(), PAGE)]);
        assert!(matches!(verdicts(&apk)[..], [(_, Verdict::Unreadable(_))]));
    }

    #[test]
    fn files_outside_lib_are_ignored() {
        let apk = zip(&[
            stored("classes.dex", vec![0; 10]),
            stored("assets/lib/arm64-v8a/fake.so", vec![0; 10]),
            stored("lib/arm64-v8a/README", vec![0; 10]),
        ]);
        assert_eq!(verdicts(&apk), []);
    }

    #[test]
    fn every_library_gets_a_verdict_in_archive_order() {
        let other = "lib/arm64-v8a/libjnidispatch.so";
        let apk = zip(&[
            stored_at(LIB, elf64(&[(PT_LOAD, 0x4000)]), PAGE),
            stored_at(other, elf64(&[(PT_LOAD, 0x1000)]), 3 * PAGE),
        ]);
        assert_eq!(
            verdicts(&apk),
            [
                (
                    LIB.to_owned(),
                    Verdict::Aligned {
                        min_load_align: 0x4000
                    }
                ),
                (other.to_owned(), Verdict::SmallLoadAlign { align: 0x1000 }),
            ]
        );
    }

    #[test]
    fn a_file_that_is_not_a_zip_is_an_error() {
        assert!(check_apk(b"definitely not a zip archive").is_err());
        assert!(check_apk(&[]).is_err());
    }

    #[test]
    fn an_end_signature_inside_the_archive_comment_is_not_taken_for_the_end_record() {
        let mut apk = zip(&[stored_at(LIB, elf64(&[(PT_LOAD, 0x4000)]), PAGE)]);
        // A comment that starts with what looks like an empty end record.
        let comment = [&0x06054b50u32.to_le_bytes()[..], &[0u8; 18], b"tail"].concat();
        let length_at = apk.len() - 2;
        apk[length_at..].copy_from_slice(&(comment.len() as u16).to_le_bytes());
        apk.extend(comment);
        assert_eq!(
            verdicts(&apk),
            [(
                LIB.to_owned(),
                Verdict::Aligned {
                    min_load_align: 0x4000
                }
            )]
        );
    }

    #[test]
    fn an_entry_with_zip64_fields_is_an_error_that_says_so() {
        let mut apk = zip(&[stored_at(LIB, elf64(&[(PT_LOAD, 0x4000)]), PAGE)]);
        let central = apk
            .windows(4)
            .position(|window| window == 0x02014b50u32.to_le_bytes())
            .expect("a central directory header");
        apk[central + 42..central + 46].copy_from_slice(&u32::MAX.to_le_bytes());
        let error = check_apk(&apk).unwrap_err();
        assert!(error.contains("zip64"), "{error}");
    }

    #[test]
    fn a_program_header_size_too_small_for_elf64_is_unreadable() {
        let mut elf = elf64(&[(PT_LOAD, 0x4000)]);
        elf[0x36..0x38].copy_from_slice(&0u16.to_le_bytes());
        let apk = zip(&[stored_at(LIB, elf, PAGE)]);
        assert!(matches!(verdicts(&apk)[..], [(_, Verdict::Unreadable(_))]));
    }
}
