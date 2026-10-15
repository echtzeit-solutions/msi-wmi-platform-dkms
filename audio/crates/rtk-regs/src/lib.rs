//! Register and command maps for Realtek HDA codecs with a smart amplifier behind the codec's
//! I2C master, with the evidence behind every claim.
//!
//! * [`rt1316`]: the RT1316 smart amplifier. The register map is the chip's and applies to any
//!   board with an RT1316 (`SoundWire` or behind an HDA codec); the 7-bit address 0x10 and the
//!   sequences in [`rt1316::seq`] are the vendor tuning of the MSI GS66 12UHS (1462:131e).
//! * [`alc274`]: ALC274/ALC225-family vendor COEFs on NID 0x20, the I2C bridge control word and
//!   vendor nodes; generic to codecs with that bridge, observed on an ALC274.
//! * [`vi`]: the RT1316 V/I sense stream format (chip-generic); the codec ADC it arrives on
//!   (0x07) is this board's routing.
//! * [`windows`]: the Realtek Windows driver's registry/IOCTL protocol around the amp (for
//!   reading Windows state); generic to that driver family.
//!
//! Every register, field and value carries [`Sources`]: which kinds of evidence support it.
//! [`Sources::confidence`] condenses that into a [`Confidence`], and [`Sources::upstreamable`]
//! tells whether a claim stands without decompiled vendor code (needed for anything that goes
//! into kernel patches or their changelogs). The tables are data, not drivers: they describe what
//! is known and leave I/O to `hda-bridge` and the kernel.
//!
//! Primary references (repository paths): `audio/VI-SENSE.md` §10 (measurements),
//! `audio/WINDOWS-TRACE.md` and `VI-SENSE.md` §7 (Windows trace), and the research notes the
//! tables were built from (`regmap/RT1316-REGISTERS.md`, `regmap/ALC274-COEF-VERBS.md`,
//! `regmap/RTKVHD64-NAMES.md` under `audio/`, summarised in `audio/REGISTERS.md`).

pub mod alc274;
pub mod rt1316;
pub mod vi;
pub mod windows;

use serde::Serialize;
use std::fmt;

/// Kinds of evidence, as a bit set. Combine with `|`.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct Sources(u16);

impl Sources {
    /// No evidence: a placeholder name for an address that exists.
    pub const NONE: Self = Self(0);
    /// Observed on this machine: an A/B experiment, a readback or a status change we caused.
    pub const MEASURED: Self = Self(1 << 0);
    /// Seen in a runtime trace of the Windows driver (ETW/WPP, Process Monitor): what it does,
    /// not why.
    pub const WIN_TRACE: Self = Self(1 << 1);
    /// Linux source or commit message (much of it written by Realtek).
    pub const UPSTREAM: Self = Self(1 << 2);
    /// Values in the vendor tuning data (RTAIODAT), across SKUs.
    pub const VENDOR_DATA: Self = Self(1 << 3);
    /// Named or encoded the same way in a sibling chip's driver (RT1318, RT1308, RT1305, ...).
    pub const SIBLING: Self = Self(1 << 4);
    /// A string in a vendor binary printed or used right next to the value (debug format,
    /// registry value name).
    pub const DEBUG_STRING: Self = Self(1 << 5);
    /// Decompiled vendor code, without a string anchoring the meaning.
    pub const DECOMPILED: Self = Self(1 << 6);
    /// Reasoned from patterns in the other evidence; nothing names it.
    pub const INFERRED: Self = Self(1 << 7);

    #[rustfmt::skip]
    const NAMES: [(Self, &'static str); 8] = [
        (Self::MEASURED, "measured"),
        (Self::WIN_TRACE, "win-trace"),
        (Self::UPSTREAM, "upstream"),
        (Self::VENDOR_DATA, "vendor-data"),
        (Self::SIBLING, "sibling"),
        (Self::DEBUG_STRING, "debug-string"),
        (Self::DECOMPILED, "decompiled"),
        (Self::INFERRED, "inferred"),
    ];

    /// Union of two sets (`const` form of `|`).
    #[must_use]
    pub const fn with(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    /// Whether every kind in `other` is present.
    #[must_use]
    pub const fn contains(self, other: Self) -> bool {
        self.0 & other.0 == other.0
    }

    /// Whether no kind is present.
    #[must_use]
    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }

    /// The strongest claim the evidence supports.
    #[must_use]
    pub const fn confidence(self) -> Confidence {
        if self.0 & Self::MEASURED.0 != 0 {
            Confidence::Confirmed
        } else if self.0 & (Self::UPSTREAM.0 | Self::DEBUG_STRING.0) != 0 {
            Confidence::Named
        } else if self.0 & (Self::WIN_TRACE.0 | Self::VENDOR_DATA.0 | Self::SIBLING.0) != 0 {
            Confidence::Corroborated
        } else if self.0 & Self::DECOMPILED.0 != 0 {
            Confidence::DecompileOnly
        } else if self.0 & Self::INFERRED.0 != 0 {
            Confidence::Inferred
        } else {
            Confidence::Unknown
        }
    }

    /// Whether the claim stands without decompiled vendor code.
    #[must_use]
    pub const fn upstreamable(self) -> bool {
        self.0 & !(Self::DECOMPILED.0 | Self::INFERRED.0) != 0
    }

    /// Names of the kinds present, strongest first.
    pub fn names(self) -> impl Iterator<Item = &'static str> {
        Self::NAMES
            .into_iter()
            .filter(move |(s, _)| self.contains(*s))
            .map(|(_, n)| n)
    }
}

impl Serialize for Sources {
    /// As the list of kind names, e.g. `["measured", "upstream"]`.
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_seq(self.names())
    }
}

impl std::ops::BitOr for Sources {
    type Output = Self;
    fn bitor(self, rhs: Self) -> Self {
        self.with(rhs)
    }
}

impl fmt::Debug for Sources {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.is_empty() {
            return f.write_str("none");
        }
        let mut first = true;
        for n in self.names() {
            if !first {
                f.write_str("+")?;
            }
            f.write_str(n)?;
            first = false;
        }
        Ok(())
    }
}

impl fmt::Display for Sources {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(self, f)
    }
}

/// How far a claim can be trusted, derived from [`Sources`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
pub enum Confidence {
    /// Nothing supports it beyond the address existing.
    Unknown,
    /// Pattern reasoning only.
    Inferred,
    /// Rests on decompiled vendor code alone.
    DecompileOnly,
    /// Consistent behaviour in traces, vendor data or a sibling chip, but nobody names it.
    Corroborated,
    /// Named by upstream Linux or by a vendor debug string.
    Named,
    /// Verified on this hardware.
    Confirmed,
}

impl fmt::Display for Confidence {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Unknown => "unknown",
            Self::Inferred => "inferred",
            Self::DecompileOnly => "decompile-only",
            Self::Corroborated => "corroborated",
            Self::Named => "named",
            Self::Confirmed => "confirmed",
        })
    }
}

/// How a register behaves on access.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
pub enum Access {
    /// Reads back what was written.
    ReadWrite,
    /// Hardware state; writes are ignored or unknown.
    ReadOnly,
    /// Written bits and read bits mean different things (control on write, status on read).
    WriteControlReadStatus,
    /// Some bits read back, others are hardware status.
    Mixed,
    /// Write-only or self-clearing.
    WriteOnly,
    /// Not established.
    Unknown,
}

/// A symbolic value of a field.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct ValueDef {
    pub value: u32,
    pub name: &'static str,
    pub src: Sources,
}

/// A bit field of a register.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct FieldDef {
    pub name: &'static str,
    /// Highest bit (inclusive).
    pub msb: u8,
    /// Lowest bit (inclusive).
    pub lsb: u8,
    pub doc: &'static str,
    pub values: &'static [ValueDef],
    pub src: Sources,
}

impl FieldDef {
    /// Mask of the field within the register.
    #[must_use]
    pub const fn mask(&self) -> u32 {
        let width = self.msb - self.lsb + 1;
        let ones = if width >= 32 {
            u32::MAX
        } else {
            (1u32 << width) - 1
        };
        ones << self.lsb
    }

    /// The field's value in `reg`.
    #[must_use]
    pub const fn get(&self, reg: u32) -> u32 {
        (reg & self.mask()) >> self.lsb
    }

    /// The symbolic name of `value`, if the table has one.
    #[must_use]
    pub fn value_name(&self, value: u32) -> Option<&'static ValueDef> {
        self.values.iter().find(|v| v.value == value)
    }
}

/// A register: address, behaviour, the values seen, and its fields.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct RegDef {
    pub addr: u32,
    pub name: &'static str,
    pub access: Access,
    /// Width of the register in bits (8 for the RT1316 byte registers, 16 for COEFs).
    pub width: u8,
    pub doc: &'static str,
    /// Notable observed values: `(label, value)`, e.g. `("firmware", 0x01)`, `("windows", 0x11)`.
    pub seen: &'static [(&'static str, u32)],
    pub fields: &'static [FieldDef],
    pub src: Sources,
    /// Where the evidence is written up (document and section).
    pub evidence: &'static str,
}

impl RegDef {
    /// Decodes `value` field by field.
    pub fn decode(&self, value: u32) -> impl Iterator<Item = FieldValue> + '_ {
        self.fields.iter().map(move |f| {
            let v = f.get(value);
            FieldValue {
                field: f,
                value: v,
                name: f.value_name(v),
            }
        })
    }

    /// Bits that no field covers.
    #[must_use]
    pub fn undocumented_mask(&self) -> u32 {
        let all = if self.width >= 32 {
            u32::MAX
        } else {
            (1u32 << self.width) - 1
        };
        self.fields.iter().fold(all, |m, f| m & !f.mask())
    }
}

/// One decoded field.
#[derive(Debug, Clone, Copy)]
pub struct FieldValue {
    pub field: &'static FieldDef,
    pub value: u32,
    pub name: Option<&'static ValueDef>,
}

impl fmt::Display for FieldValue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let d = self.field;
        write!(f, "{}[{}:{}]={:#x}", d.name, d.msb, d.lsb, self.value)?;
        if let Some(n) = self.name {
            write!(f, " ({})", n.name)?;
        }
        Ok(())
    }
}

/// Looks `addr` up in a table.
#[must_use]
pub fn find(table: &'static [RegDef], addr: u32) -> Option<&'static RegDef> {
    table.iter().find(|r| r.addr == addr)
}

// Shorthands for the tables. `S` keeps the long tables readable.
pub(crate) mod s {
    use super::Sources;
    pub const M: Sources = Sources::MEASURED;
    pub const T: Sources = Sources::WIN_TRACE;
    pub const U: Sources = Sources::UPSTREAM;
    pub const V: Sources = Sources::VENDOR_DATA;
    pub const B: Sources = Sources::SIBLING;
    pub const D: Sources = Sources::DEBUG_STRING;
    pub const X: Sources = Sources::DECOMPILED;
    pub const I: Sources = Sources::INFERRED;
    pub const N: Sources = Sources::NONE;
}

/// `const` constructor for a field without symbolic values.
pub(crate) const fn field(
    name: &'static str,
    msb: u8,
    lsb: u8,
    src: Sources,
    doc: &'static str,
) -> FieldDef {
    FieldDef {
        name,
        msb,
        lsb,
        doc,
        values: &[],
        src,
    }
}

/// `const` constructor for a field with symbolic values.
pub(crate) const fn field_v(
    name: &'static str,
    msb: u8,
    lsb: u8,
    src: Sources,
    doc: &'static str,
    values: &'static [ValueDef],
) -> FieldDef {
    FieldDef {
        name,
        msb,
        lsb,
        doc,
        values,
        src,
    }
}

/// `const` constructor for a symbolic value.
pub(crate) const fn val(value: u32, name: &'static str, src: Sources) -> ValueDef {
    ValueDef { value, name, src }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn confidence_order() {
        assert_eq!((s::M | s::X).confidence(), Confidence::Confirmed);
        assert_eq!((s::D | s::X).confidence(), Confidence::Named);
        assert_eq!(s::T.confidence(), Confidence::Corroborated);
        assert_eq!(s::X.confidence(), Confidence::DecompileOnly);
        assert_eq!(s::I.confidence(), Confidence::Inferred);
        assert_eq!(s::N.confidence(), Confidence::Unknown);
    }

    #[test]
    fn upstreamable() {
        assert!(!(s::X | s::I).upstreamable());
        assert!((s::X | s::T).upstreamable());
        assert!(!s::N.upstreamable());
    }

    #[test]
    fn field_mask() {
        let f = field("x", 6, 4, s::N, "");
        assert_eq!(f.mask(), 0x70);
        assert_eq!(f.get(0x5f), 5);
        assert_eq!(field("w", 31, 0, s::N, "").mask(), u32::MAX);
    }

    #[test]
    fn sources_display() {
        assert_eq!((s::M | s::U).to_string(), "measured+upstream");
        assert_eq!(s::N.to_string(), "none");
    }
}
