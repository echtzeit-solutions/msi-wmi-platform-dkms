//! Parsing and formatting of PCI/codec subsystem IDs (`vendor << 16 | device`).

use std::fmt;

/// Why a string is not an SSID.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ParseError {
    /// Not one of `1462:131e`, `0x1462131e`, `1462131e`.
    Malformed(String),
}

impl fmt::Display for ParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Malformed(s) => write!(
                f,
                "\"{s}\" is not an SSID (expected 1462:131e, 0x1462131e or 1462131e)"
            ),
        }
    }
}

impl std::error::Error for ParseError {}

fn hex(s: &str, min: usize, max: usize) -> Option<u32> {
    if !(min..=max).contains(&s.len()) || !s.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    u32::from_str_radix(s, 16).ok()
}

/// Parses `1462:131e`, `0x1462131e` or `1462131e` (case-insensitive hex).
///
/// # Errors
/// [`ParseError::Malformed`] when the text matches none of the three forms.
pub fn parse(s: &str) -> Result<u32, ParseError> {
    let t = s.trim();
    let value = if let Some((v, d)) = t.split_once(':') {
        hex(v, 4, 4).zip(hex(d, 4, 4)).map(|(v, d)| v << 16 | d)
    } else if let Some(rest) = t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) {
        hex(rest, 1, 8)
    } else {
        hex(t, 8, 8)
    };
    value.ok_or_else(|| ParseError::Malformed(s.to_owned()))
}

/// Formats as `1462:131e`.
#[must_use]
pub fn format(ssid: u32) -> String {
    format!("{:04x}:{:04x}", ssid >> 16, ssid & 0xffff)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_all_forms() {
        assert_eq!(parse("1462:131e"), Ok(0x1462_131e));
        assert_eq!(parse("1462:131E"), Ok(0x1462_131e));
        assert_eq!(parse("0x1462131e"), Ok(0x1462_131e));
        assert_eq!(parse("1462131e"), Ok(0x1462_131e));
        assert_eq!(parse("0x10"), Ok(0x10));
    }

    #[test]
    fn rejects_garbage() {
        for bad in [
            "",
            "MSI_13",
            "1462:13",
            "1462:131g",
            "0x",
            "0x123456789",
            "1462131",
            "a:b:c",
        ] {
            assert!(parse(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn formats() {
        assert_eq!(format(0x1462_131e), "1462:131e");
        assert_eq!(format(0x0000_0a0b), "0000:0a0b");
    }
}
