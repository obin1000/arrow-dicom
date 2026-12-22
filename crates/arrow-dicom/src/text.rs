//! Decoding of text values, limited to character sets handled exactly.

use crate::Vr;

/// Outcome of interpreting a text value.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TextStatus {
    /// Decoded without loss.
    Ok,
    /// The bytes are not valid in the declared character set.
    InvalidBytes,
    /// The declared character set is not implemented for these bytes.
    UnsupportedCharset,
}

impl TextStatus {
    /// Value used in the `text_status` column.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Ok => "ok",
            Self::InvalidBytes => "invalid_bytes",
            Self::UnsupportedCharset => "unsupported_charset",
        }
    }
}

/// Character set in effect for a data set, from Specific Character Set (0008,0005).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Charset {
    /// Default repertoire: ASCII.
    #[default]
    Ascii,
    /// ISO_IR 100.
    Latin1,
    /// ISO_IR 192.
    Utf8,
    /// Not implemented, but plain ASCII bytes still mean ASCII.
    AsciiSuperset,
    /// Not implemented, and no byte can be trusted.
    Unsupported,
}

/// Terms in which bytes below 0x80 are ASCII until an escape sequence appears.
/// IR 13 is absent on purpose: it replaces the backslash and tilde.
const ASCII_SUPERSETS: &[&str] = &[
    "6", "58", "87", "100", "101", "109", "110", "126", "127", "138", "144", "148", "149", "159",
    "166", "203",
];

impl Charset {
    /// Interpret the value of Specific Character Set.
    pub fn from_value(value: &[u8]) -> Self {
        let Ok(value) = std::str::from_utf8(value) else {
            return Self::Unsupported;
        };
        let terms: Vec<&str> = value.split('\\').map(|t| t.trim_matches([' ', '\0'])).collect();
        match terms.as_slice() {
            ["" | "ISO_IR 6" | "ISO 2022 IR 6"] => Self::Ascii,
            ["ISO_IR 100" | "ISO 2022 IR 100"] => Self::Latin1,
            ["ISO_IR 192"] => Self::Utf8,
            terms if terms.iter().all(|t| is_ascii_superset(t)) => Self::AsciiSuperset,
            _ => Self::Unsupported,
        }
    }
}

fn is_ascii_superset(term: &str) -> bool {
    if matches!(term, "" | "GB18030" | "GBK") {
        return true;
    }
    term.strip_prefix("ISO_IR ")
        .or_else(|| term.strip_prefix("ISO 2022 IR "))
        .is_some_and(|number| ASCII_SUPERSETS.contains(&number))
}

/// Decode a text value, or return `None` if `vr` is not a text VR.
///
/// Trailing padding (spaces and NULs) is removed. Multiple values stay in one
/// string, separated by backslashes as in the file.
pub fn decode(vr: Vr, value: &[u8], charset: Charset) -> Option<(Option<String>, TextStatus)> {
    use Vr::*;
    let charset = match vr {
        Lo | Lt | Pn | Sh | St | Uc | Ut => charset,
        // Specific Character Set does not apply to these (PS3.5 6.1.2.3).
        Ae | As | Cs | Da | Ds | Dt | Is | Tm | Ui | Ur => Charset::Ascii,
        _ => return None,
    };
    // Safe for every charset here: none uses these bytes inside a character.
    let end = value.iter().rposition(|b| !matches!(b, b' ' | 0)).map_or(0, |i| i.saturating_add(1));
    let value = value.get(..end).unwrap_or_default();

    let plain = value.is_ascii() && !value.contains(&0x1B);
    let text = match charset {
        Charset::Unsupported if !value.is_empty() => Err(TextStatus::UnsupportedCharset),
        _ if plain => Ok(String::from_utf8_lossy(value).into_owned()),
        Charset::AsciiSuperset | Charset::Unsupported => Err(TextStatus::UnsupportedCharset),
        // Escape sequences switch character sets, which these three never do.
        _ if value.contains(&0x1B) => Err(TextStatus::InvalidBytes),
        Charset::Ascii => Err(TextStatus::InvalidBytes),
        Charset::Latin1 => Ok(value.iter().map(|&b| char::from(b)).collect()),
        Charset::Utf8 => {
            std::str::from_utf8(value).map(str::to_owned).map_err(|_| TextStatus::InvalidBytes)
        }
    };
    Some(match text {
        Ok(text) => (Some(text), TextStatus::Ok),
        Err(status) => (None, status),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pn(value: &[u8], charset: &[u8]) -> (Option<String>, TextStatus) {
        decode(Vr::Pn, value, Charset::from_value(charset)).unwrap()
    }

    #[test]
    fn decodes_supported_charsets() {
        let ok = |s: &str| (Some(s.to_owned()), TextStatus::Ok);
        assert_eq!(pn(b"Doe^Jane ", b""), ok("Doe^Jane"));
        assert_eq!(pn(b"M\xFCller", b"ISO_IR 100"), ok("Müller"));
        assert_eq!(pn("Müller\0".as_bytes(), b"ISO_IR 192"), ok("Müller"));
        assert_eq!(pn(b"Yamada", b"\\ISO 2022 IR 87"), ok("Yamada"));
    }

    #[test]
    fn reports_what_it_cannot_decode() {
        let bad = |status| (None, status);
        assert_eq!(pn(b"M\xFCller", b""), bad(TextStatus::InvalidBytes));
        assert_eq!(pn(b"M\xFCller", b"ISO_IR 192"), bad(TextStatus::InvalidBytes));
        assert_eq!(pn(b"\x1B$B;3", b"\\ISO 2022 IR 87"), bad(TextStatus::UnsupportedCharset));
        // In ISO_IR 13 the byte 0x5C is a yen sign, not a backslash.
        assert_eq!(pn(b"A\\B", b"ISO_IR 13"), bad(TextStatus::UnsupportedCharset));
        assert_eq!(pn(b"A", b"NONSENSE"), bad(TextStatus::UnsupportedCharset));
    }

    #[test]
    fn charset_does_not_apply_to_code_strings() {
        let result = decode(Vr::Cs, b"M\xFC", Charset::Latin1);
        assert_eq!(result, Some((None, TextStatus::InvalidBytes)));
        assert_eq!(decode(Vr::Us, b"\x01\x00", Charset::Ascii), None);
    }
}
