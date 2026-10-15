//! Synthetic modern-format `RTKAMPI` payloads, for tests.
//!
//! Available with feature `testutil`. Layout as [`Script::parse`] reads it: the
//! 12-byte header, one directory entry per section, then each section as a
//! header record, its records and an end record, starting at the first 16-byte
//! record boundary after the directory.

use crate::{
    DIR_ENTRY_LEN, Event, HEADER_LEN, OP_END, OP_SECTION, RECORD_LEN, Script, VENDOR_REALTEK,
};

/// One raw record `[op, reg, val, cond]`; `op` bits 8..16 are the record flags.
pub type Rec = [u32; 4];

/// Plain register write `reg = val`.
#[must_use]
pub const fn write(reg: u32, val: u32) -> Rec {
    [1, reg, val, 0]
}

/// One section of a synthetic payload.
#[derive(Debug, Clone, Copy)]
pub struct SectionSpec<'a> {
    pub event: Event,
    /// Directory byte 0: the amp the section targets (8-bit address), 0 for all.
    pub slave8: u8,
    pub tag: [u8; 4],
    /// Flags of the section header record (`op` bits 8..16).
    pub flags: u8,
    pub records: &'a [Rec],
}

impl<'a> SectionSpec<'a> {
    /// A section for all amps, tag `TEST`, no flags.
    #[must_use]
    pub const fn new(event: Event, records: &'a [Rec]) -> Self {
        Self {
            event,
            slave8: 0,
            tag: *b"TEST",
            flags: 0,
            records,
        }
    }
}

/// An RT1316 (`amp_type` 0x1316) payload with up to two amps at the 8-bit
/// addresses `slaves8` (header bytes 9 and 10).
///
/// # Panics
/// More than two slaves or more than 255 sections.
#[must_use]
pub fn payload(amp_count: u8, slaves8: &[u8], sections: &[SectionSpec<'_>]) -> Vec<u8> {
    let mut p = vec![0u8; HEADER_LEN];
    p[..2].copy_from_slice(&VENDOR_REALTEK.to_le_bytes());
    p[4..6].copy_from_slice(&0x1316_u16.to_le_bytes());
    p[8] = amp_count;
    assert!(slaves8.len() <= 2, "header holds two slave bytes here");
    p[9..9 + slaves8.len()].copy_from_slice(slaves8);
    p[0xb] = u8::try_from(sections.len()).expect("at most 255 sections");
    let first = (HEADER_LEN + DIR_ENTRY_LEN * sections.len()).div_ceil(RECORD_LEN);
    let mut next = first;
    for s in sections {
        p.push(s.slave8);
        p.push(0);
        p.extend(u16::try_from(next).expect("small payload").to_le_bytes());
        p.extend(s.event.0.to_le_bytes());
        next += s.records.len() + 2;
    }
    p.resize(first * RECORD_LEN, 0);
    let mut push = |r: Rec| p.extend(r.iter().flat_map(|w| w.to_le_bytes()));
    for s in sections {
        push([
            u32::from(OP_SECTION) | u32::from(s.flags) << 8,
            u32::from_le_bytes(s.tag),
            0,
            0,
        ]);
        s.records.iter().copied().for_each(&mut push);
        push([OP_END.into(), 0, 0, 0]);
    }
    p
}

/// An RT1316 script with one amp (8-bit 0x20 = 7-bit 0x10) and, per
/// `(event, writes)`, one section of plain register writes `(reg, value)`.
///
/// # Panics
/// If the payload does not parse (a bug in this module).
#[must_use]
pub fn script(sections: &[(Event, &[(u32, u32)])]) -> Script {
    let records: Vec<Vec<Rec>> = sections
        .iter()
        .map(|(_, w)| w.iter().map(|&(reg, val)| write(reg, val)).collect())
        .collect();
    let specs: Vec<SectionSpec<'_>> = sections
        .iter()
        .zip(&records)
        .map(|((event, _), r)| SectionSpec::new(*event, r))
        .collect();
    Script::parse(&payload(0, &[0x20], &specs)).expect("synthetic payload parses")
}
