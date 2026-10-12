//! Test helpers: tiny synthetic `RTKAMPI` payloads.

use rtkampi::{Event, Script};

fn rec(op: u32, reg: u32, val: u32) -> Vec<u8> {
    [op, reg, val, 0]
        .iter()
        .flat_map(|v| v.to_le_bytes())
        .collect()
}

/// An RT1316 script with one amp (slave 0x20 = 7-bit 0x10) and, per
/// `(event, writes)`, one section of plain register writes `(reg, value)`.
pub fn script(sections: &[(Event, &[(u32, u32)])]) -> Script {
    let mut p = vec![0u8; 0xc];
    p[..2].copy_from_slice(&0x10ec_u16.to_le_bytes());
    p[4..6].copy_from_slice(&0x1316_u16.to_le_bytes());
    p[9] = 0x20;
    p[0xb] = u8::try_from(sections.len()).expect("few sections");
    // Records start after the directory, rounded up to a 16-byte record.
    let mut next = (0xc + 8 * sections.len()).div_ceil(16);
    for (event, writes) in sections {
        p.push(0);
        p.push(0);
        p.extend(u16::try_from(next).expect("small").to_le_bytes());
        p.extend(event.0.to_le_bytes());
        next += writes.len() + 2;
    }
    p.resize((0xc + 8 * sections.len()).div_ceil(16) * 16, 0);
    for (_, writes) in sections {
        p.extend(rec(6 | 0x100, u32::from_le_bytes(*b"TEST"), 0));
        for &(reg, val) in *writes {
            p.extend(rec(1, reg, val));
        }
        p.extend(rec(7, 0, 0));
    }
    Script::parse(&p).expect("synthetic payload parses")
}
