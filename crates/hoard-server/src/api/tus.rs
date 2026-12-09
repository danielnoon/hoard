//! The small parts of the tus protocol the upload endpoints are built from: header
//! values read and written, which have no need of the server (docs/design/server.md).

/// The one protocol version the server speaks.
pub const VERSION: &str = "1.0.0";
/// The extensions it offers.
pub const EXTENSIONS: &str = "creation,termination,expiration";
/// The content type of a PATCH's body.
pub const OFFSET_CONTENT_TYPE: &str = "application/offset+octet-stream";

/// A non-negative integer as `Upload-Length` and `Upload-Offset` write one: decimal digits
/// only, no sign, no space.
pub fn number(text: &str) -> Option<u64> {
    if text.is_empty() || !text.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    text.parse().ok()
}

/// Whether `text` is an `Upload-Metadata` value: comma-separated pairs of a key and,
/// after one space, a base64 value; the value may be left out. A key is non-empty
/// printable ASCII with no space, and no key is given twice. The empty header is valid.
pub fn metadata_is_valid(text: &str) -> bool {
    if text.is_empty() {
        return true;
    }
    let mut keys = std::collections::HashSet::new();
    text.split(',').all(|pair| {
        let (key, value) = match pair.split_once(' ') {
            Some((key, value)) => (key, Some(value)),
            None => (pair, None),
        };
        !key.is_empty()
            && key.bytes().all(|byte| byte.is_ascii_graphic())
            && keys.insert(key)
            // The value may be empty, as tus-js-client sends it.
            && value.is_none_or(|value| value.is_empty() || decode_base64(value).is_some())
    })
}

/// Decodes standard-alphabet base64 with its padding; anything else is `None`.
pub fn decode_base64(text: &str) -> Option<Vec<u8>> {
    let bytes = text.as_bytes();
    if bytes.is_empty() || !bytes.len().is_multiple_of(4) {
        return None;
    }
    let padding = bytes.iter().rev().take_while(|byte| **byte == b'=').count();
    if padding > 2 {
        return None;
    }
    let data = &bytes[..bytes.len() - padding];
    let mut decoded = Vec::with_capacity(bytes.len() / 4 * 3);
    let (mut accumulator, mut bits) = (0u32, 0u32);
    for byte in data {
        let value = match byte {
            b'A'..=b'Z' => byte - b'A',
            b'a'..=b'z' => byte - b'a' + 26,
            b'0'..=b'9' => byte - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            _ => return None,
        };
        accumulator = accumulator << 6 | u32::from(value);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            decoded.push((accumulator >> bits) as u8);
            accumulator &= (1 << bits) - 1;
        }
    }
    Some(decoded)
}

/// A time as RFC 9110's IMF-fixdate, such as `Sun, 06 Nov 1994 08:49:37 GMT`, from
/// milliseconds since the Unix epoch.
pub fn http_date(milliseconds: i64) -> String {
    const DAYS: [&str; 7] = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
    const MONTHS: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    let seconds = milliseconds.div_euclid(1000);
    let days = seconds.div_euclid(86_400);
    let in_day = seconds.rem_euclid(86_400);
    // The civil date from the day count, after Howard Hinnant's `civil_from_days`.
    let shifted = days + 719_468;
    let era = shifted.div_euclid(146_097);
    let day_of_era = shifted.rem_euclid(146_097);
    let year_of_era =
        (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_index = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * month_index + 2) / 5 + 1;
    let month = if month_index < 10 {
        month_index + 3
    } else {
        month_index - 9
    };
    let year = year_of_era + era * 400 + i64::from(month <= 2);
    // 1970-01-01 was a Thursday.
    let weekday = (days + 4).rem_euclid(7) as usize;
    format!(
        "{}, {day:02} {} {year:04} {:02}:{:02}:{:02} GMT",
        DAYS[weekday],
        MONTHS[month as usize - 1],
        in_day / 3600,
        in_day % 3600 / 60,
        in_day % 60
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_are_digits_only() {
        assert_eq!(number("0"), Some(0));
        assert_eq!(number("12345"), Some(12345));
        assert_eq!(number("18446744073709551615"), Some(u64::MAX));
        for bad in [
            "",
            "-1",
            "+1",
            " 1",
            "1 ",
            "1.5",
            "0x10",
            "18446744073709551616",
        ] {
            assert_eq!(number(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn base64_decodes_the_standard_alphabet_with_padding() {
        assert_eq!(decode_base64("aGVsbG8=").unwrap(), b"hello");
        assert_eq!(decode_base64("aGVsbG8h").unwrap(), b"hello!");
        assert_eq!(decode_base64("aGk=").unwrap(), b"hi");
        assert_eq!(decode_base64("aA==").unwrap(), b"h");
        assert_eq!(decode_base64("+/+/").unwrap(), [0xfb, 0xff, 0xbf]);
        for bad in [
            "",
            "aGk",
            "aGk==",
            "a===",
            "aG=k",
            "aGk-",
            "aG k",
            "====",
            "aGVsbG8==",
        ] {
            assert_eq!(decode_base64(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn metadata_is_pairs_of_a_key_and_base64() {
        for good in [
            "",
            "filename aGVsbG8=",
            "filename aGVsbG8=,is_confidential",
            "filename",
            "filename ,filetype aW1hZ2UvcG5n",
            "a aA==,b aA==,c",
        ] {
            assert!(metadata_is_valid(good), "{good:?}");
        }
        for bad in [
            ",",
            " aGk=",
            "a aA==,a aA==",
            "a !!!!",
            "a aA==,",
            "a  aA==",
            "ke\ty aA==",
        ] {
            assert!(!metadata_is_valid(bad), "{bad:?}");
        }
    }

    #[test]
    fn dates_are_imf_fixdate() {
        assert_eq!(http_date(0), "Thu, 01 Jan 1970 00:00:00 GMT");
        assert_eq!(http_date(784_111_777_000), "Sun, 06 Nov 1994 08:49:37 GMT");
        // The milliseconds are dropped, not rounded.
        assert_eq!(http_date(784_111_777_999), "Sun, 06 Nov 1994 08:49:37 GMT");
        assert_eq!(http_date(951_782_400_000), "Tue, 29 Feb 2000 00:00:00 GMT");
        assert_eq!(
            http_date(1_709_164_799_000),
            "Wed, 28 Feb 2024 23:59:59 GMT"
        );
        assert_eq!(
            http_date(1_709_164_800_000),
            "Thu, 29 Feb 2024 00:00:00 GMT"
        );
        assert_eq!(
            http_date(4_102_444_799_000),
            "Thu, 31 Dec 2099 23:59:59 GMT"
        );
        assert_eq!(http_date(-1000), "Wed, 31 Dec 1969 23:59:59 GMT");
    }
}
