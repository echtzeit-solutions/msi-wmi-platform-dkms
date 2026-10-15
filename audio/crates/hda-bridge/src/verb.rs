//! HDA codec verbs.
//!
//! `cmd` is the 20-bit verb+payload part of a codec command: `verb12 << 8 |
//! param8`, bit-identical to `verb4 << 16 | payload16` for 4-bit verbs. The
//! codec command word puts the NID at bit 20 ([`Verb::word`], as in kernel
//! traces); the hwdep `HDA_IOCTL_VERB_WRITE` ioctl and `hda-verb` put it at
//! bit 24 (`HDA_VERB()` in `include/sound/hda_hwdep.h`, [`Verb::hwdep_word`]).

use std::fmt;

use serde::Serialize;

/// Low 16 bits (bit-field split helper).
#[must_use]
pub const fn lo16(x: u32) -> u16 {
    (x & 0xffff) as u16
}

/// Bits 31..16.
#[must_use]
pub const fn hi16(x: u32) -> u16 {
    lo16(x >> 16)
}

/// Realtek vendor-processing widget that exposes the COEF register file.
pub const VENDOR_NID: u8 = 0x20;

pub const SET_COEF_INDEX: u16 = 0x500;
pub const SET_PROC_COEF: u16 = 0x400;
pub const GET_COEF_INDEX: u16 = 0xd00;
pub const GET_PROC_COEF: u16 = 0xc00;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
pub struct Verb {
    pub nid: u8,
    /// Verb and payload, 20 bits: `verb12 << 8 | param8` or `verb4 << 16 | payload16`.
    pub cmd: u32,
}

impl Verb {
    /// Builds a verb from `hda-verb` style arguments (`0x20 0x500 0x23`).
    #[must_use]
    pub const fn new(nid: u8, verb: u16, param: u16) -> Self {
        Self {
            nid,
            cmd: ((verb as u32) << 8 | param as u32) & 0xf_ffff,
        }
    }

    #[must_use]
    pub const fn set_coef_index(index: u16) -> Self {
        Self::new(VENDOR_NID, SET_COEF_INDEX, index)
    }

    #[must_use]
    pub const fn set_proc_coef(value: u16) -> Self {
        Self::new(VENDOR_NID, SET_PROC_COEF, value)
    }

    #[must_use]
    pub const fn get_proc_coef() -> Self {
        Self::new(VENDOR_NID, GET_PROC_COEF, 0)
    }

    /// Decodes a codec command word without codec address (`nid << 20 | cmd`).
    #[must_use]
    pub const fn from_word(word: u32) -> Self {
        Self {
            nid: lo16(word >> 20).to_le_bytes()[0] & 0x7f,
            cmd: word & 0xf_ffff,
        }
    }

    /// Codec command word without codec address (`nid << 20 | cmd`).
    #[must_use]
    pub const fn word(self) -> u32 {
        (self.nid as u32) << 20 | self.cmd
    }

    /// Word for the hwdep ioctl: `HDA_VERB(nid, verb, param)` = `nid << 24 | cmd`;
    /// the kernel splits it as `nid = w >> 24, verb = (w >> 8) & 0xffff, param = w & 0xff`.
    #[must_use]
    pub const fn hwdep_word(self) -> u32 {
        (self.nid as u32) << 24 | self.cmd
    }

    /// The 4-bit verb ID for 16-bit-payload verbs (`SET_COEF_INDEX` = 5).
    #[must_use]
    pub const fn verb4(self) -> u8 {
        hi16(self.cmd).to_le_bytes()[0]
    }

    /// The 16-bit payload of a 4-bit verb.
    #[must_use]
    pub const fn payload16(self) -> u16 {
        lo16(self.cmd)
    }

    /// Classifies vendor-widget COEF verbs; `None` for everything else.
    #[must_use]
    pub const fn coef(self) -> Option<CoefVerb> {
        if self.nid != VENDOR_NID {
            return None;
        }
        match (self.cmd >> 16, self.cmd >> 8) {
            (0x5, _) => Some(CoefVerb::SetIndex(self.payload16())),
            (0x4, _) => Some(CoefVerb::SetValue(self.payload16())),
            (_, 0xd00) => Some(CoefVerb::GetIndex),
            (_, 0xc00) => Some(CoefVerb::GetValue),
            _ => None,
        }
    }
}

impl fmt::Display for Verb {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{:#04x} {:#05x} {:#x}",
            self.nid,
            self.cmd >> 8,
            self.cmd & 0xff
        )
    }
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("expected `NID VERB PARAM` (hex or decimal), got {0:?}")]
pub struct ParseVerbError(String);

/// Parses `0x`-prefixed hex or decimal.
#[must_use]
pub fn parse_num(s: &str) -> Option<u32> {
    s.strip_prefix("0x")
        .or_else(|| s.strip_prefix("0X"))
        .map_or_else(|| s.parse().ok(), parse_hex)
}

/// Parses bare hex digits (no prefix, no sign, either case); `None` if empty or
/// wider than 32 bits.
#[must_use]
pub fn parse_hex(s: &str) -> Option<u32> {
    if s.is_empty() || !s.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    u32::from_str_radix(s, 16).ok()
}

/// Parses `hda-verb` argument triples such as `0x20 0x500 0x23`.
impl std::str::FromStr for Verb {
    type Err = ParseVerbError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let err = || ParseVerbError(s.to_owned());
        let mut it = s.split_whitespace().map(parse_num);
        let (Some(Some(nid)), Some(Some(verb)), Some(Some(param)), None) =
            (it.next(), it.next(), it.next(), it.next())
        else {
            return Err(err());
        };
        let nid = u8::try_from(nid).map_err(|_| err())?;
        let verb = u16::try_from(verb).map_err(|_| err())?;
        let param = u16::try_from(param).map_err(|_| err())?;
        Ok(Self::new(nid, verb, param))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CoefVerb {
    SetIndex(u16),
    SetValue(u16),
    GetIndex,
    GetValue,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hda_verb_notation_round_trips() {
        let v = Verb::new(0x20, 0x500, 0x23);
        assert_eq!(v.word(), 0x0205_0023);
        assert_eq!(v.coef(), Some(CoefVerb::SetIndex(0x23)));
        let v = Verb::new(0x20, 0x400, 0xb031);
        assert_eq!(v.word(), 0x0204_b031);
        assert_eq!(v.coef(), Some(CoefVerb::SetValue(0xb031)));
        assert_eq!(Verb::from_word(0x0204_b031), v);
        // HDA_VERB(0x20, 0x500, 0x23) from include/sound/hda_hwdep.h.
        assert_eq!(
            Verb::new(0x20, 0x500, 0x23).hwdep_word(),
            0x20 << 24 | 0x500 << 8 | 0x23
        );
        // The kernel's split recovers NID, 16-bit verb field and param.
        let w = v.hwdep_word();
        assert_eq!((w >> 24, (w >> 8) & 0xffff, w & 0xff), (0x20, 0x4b0, 0x31));
        assert_eq!(Verb::get_proc_coef().coef(), Some(CoefVerb::GetValue));
        assert_eq!(Verb::new(0x21, 0xf09, 0).coef(), None);
        assert_eq!("0x20 0x400 0xb031".parse(), Ok(v));
        assert!("0x20 0x400".parse::<Verb>().is_err());
        assert!("0x20 0x400 0x1 0x2".parse::<Verb>().is_err());
    }
}
