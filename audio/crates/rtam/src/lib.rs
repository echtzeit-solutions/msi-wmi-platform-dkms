//! RTAM tuning file v1: a small firmware blob for the `rt1316_hda` kernel
//! driver (`request_firmware()`). See `RTKAMPI-PROTOCOL.md`, section
//! "RTAM tuning file", for the byte layout. Everything is little endian.

use rtkampi::{BusOp, Event, OpKind, Script};
use serde::Serialize;

/// File magic.
pub const MAGIC: [u8; 4] = *b"RTAM";
/// The only supported format version.
pub const VERSION: u16 = 1;
/// Header length in bytes.
pub const HEADER_LEN: usize = 32;
/// Section header length in bytes.
pub const SECTION_HEADER_LEN: usize = 12;
/// Item length in bytes.
pub const ITEM_LEN: usize = 12;
/// Maximum whole-file size.
pub const MAX_TOTAL_LEN: usize = 65536;
/// Maximum number of sections.
pub const MAX_SECTIONS: usize = 64;
/// Maximum number of items per section.
pub const MAX_ITEMS: usize = 1024;
/// Maximum single delay in milliseconds.
pub const MAX_DELAY_MS: u16 = 100;
/// Maximum sum of the delays in one section (the kernel holds a lock meanwhile).
pub const MAX_SECTION_DELAY_MS: u32 = 500;
/// Maximum number of amp slaves.
pub const MAX_SLAVES: usize = 4;

/// Section kind: the bus ops of one event.
pub const KIND_EVENT: u16 = 1;
/// Section kind: biquad coefficient writes.
pub const KIND_BIQUAD: u16 = 2;
/// Section kind: speaker resistance limits.
pub const KIND_R0_LIMITS: u16 = 3;

/// Item op: register write.
pub const OP_WRITE: u8 = 1;
/// Item op: delay.
pub const OP_DELAY_MS: u8 = 2;
/// Item op: R0 limit of one channel.
pub const OP_LIMIT: u8 = 3;

/// Events produced when none are requested.
pub const DEFAULT_EVENTS: [Event; 8] = [
    Event::INIT,
    Event::INIT_POST,
    Event::POWERON,
    Event::POWEROFF,
    Event::PROTECTION_ON,
    Event::PROTECTION_OFF,
    Event::BASIC_MODE,
    Event::ADVANCE_MODE,
];

/// Encoding, parsing and conversion failures.
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum Error {
    /// The input is shorter than a structure it announces.
    #[error("truncated: need {need} bytes at offset {offset}, file has {len}")]
    Truncated {
        offset: usize,
        need: usize,
        len: usize,
    },
    /// Wrong magic.
    #[error("bad magic {0:02x?}")]
    BadMagic([u8; 4]),
    /// Unsupported version.
    #[error("unsupported version {0}")]
    BadVersion(u16),
    /// `header_len` is not 32.
    #[error("bad header_len {0}")]
    BadHeaderLen(u16),
    /// `total_len` disagrees with the file size or the limit.
    #[error("bad total_len {total} (file is {len} bytes, max {MAX_TOTAL_LEN})")]
    BadLength { total: usize, len: usize },
    /// CRC mismatch.
    #[error("crc mismatch: stored {stored:#010x}, computed {computed:#010x}")]
    BadCrc { stored: u32, computed: u32 },
    /// A reserved field is not zero.
    #[error("reserved field {0} is not zero")]
    ReservedNonZero(&'static str),
    /// Slave count outside 1..=4, or unused slave bytes not zero.
    #[error("bad slave list: {0}")]
    BadSlaves(String),
    /// Address or data width outside 1..=4.
    #[error("bad access width: addr_bytes {addr}, data_bytes {data}")]
    BadWidth { addr: u8, data: u8 },
    /// Too many sections.
    #[error("{0} sections (max {MAX_SECTIONS})")]
    TooManySections(usize),
    /// Too many items in one section.
    #[error("section {section}: {items} items (max {MAX_ITEMS})")]
    TooManyItems { section: usize, items: usize },
    /// Unknown section kind.
    #[error("section {section}: unknown kind {kind}")]
    UnknownKind { section: usize, kind: u16 },
    /// Unknown or misplaced item op.
    #[error("section {section}, item {item}: unknown op {op}")]
    UnknownOp { section: usize, item: usize, op: u8 },
    /// Delay above the limit.
    #[error("section {section}, item {item}: delay {ms} ms exceeds {MAX_DELAY_MS}")]
    DelayTooLong {
        section: usize,
        item: usize,
        ms: u32,
    },
    /// The delays of one section add up to more than the limit.
    #[error("section {section}: delays add up to {ms} ms, more than {MAX_SECTION_DELAY_MS}")]
    SectionDelayTooLong { section: usize, ms: u32 },
    /// A write targets a slave that is not in the header list.
    #[error("section {section}, item {item}: slave {slave7:#04x} is not in the header")]
    UnknownSlave {
        section: usize,
        item: usize,
        slave7: u16,
    },
    /// A register or value does not fit the chip's widths.
    #[error("section {section}, item {item}: {what} {value:#x} does not fit {bytes} byte(s)")]
    Overflow {
        section: usize,
        item: usize,
        what: &'static str,
        value: u32,
        bytes: u8,
    },
    /// A malformed item (non-zero flags / reserved / unused fields).
    #[error("section {section}, item {item}: {0}", .what)]
    BadItem {
        section: usize,
        item: usize,
        what: &'static str,
    },
    /// Trailing bytes after the last section.
    #[error("{0} trailing byte(s)")]
    Trailing(usize),
    /// Biquad or event section holds an R0 limit or vice versa, or similar.
    #[error("section {0}: contents do not match its kind")]
    KindMismatch(usize),
    /// Total length would exceed the limit.
    #[error("file would be {0} bytes (max {MAX_TOTAL_LEN})")]
    TooLarge(usize),
    /// The script's amp type has no chip table entry.
    #[error("amp type {0:#06x} is not a known chip; access widths unknown")]
    UnknownChip(u16),
    /// The script has no usable slave list.
    #[error("script has {0} slaves (need 1..=4)")]
    ScriptSlaves(usize),
    /// An op with no confirmed bus meaning in a requested event.
    #[error("event {event}: unsupported op {op}")]
    Unsupported { event: Event, op: String },
    /// A delay longer than allowed in a requested event.
    #[error("event {event}: delay {ms} ms exceeds {MAX_DELAY_MS}")]
    ScriptDelay { event: Event, ms: u32 },
    /// A value that does not fit its field.
    #[error("event {event}: {what} {value:#x} out of range")]
    ScriptRange {
        event: Event,
        what: &'static str,
        value: u32,
    },
}

/// One step of an event or biquad section.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum Op {
    /// Register write to a 7-bit slave.
    Write { slave7: u16, reg: u32, val: u32 },
    /// Wait.
    DelayMs(u16),
}

/// A tuning section.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub enum Section {
    /// The bus ops of one rtkampi event.
    Event { event: Event, ops: Vec<Op> },
    /// Biquad coefficient writes.
    Biquad(Vec<Op>),
    /// `(channel, lower, upper)` speaker resistance limits in 0.1 ohm.
    R0Limits(Vec<(u8, u16, u16)>),
}

/// A whole tuning file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Tuning {
    pub codec_ssid: u32,
    pub amp_type: u16,
    pub addr_bytes: u8,
    pub data_bytes: u8,
    /// 7-bit amp slave addresses, 1..=4.
    pub slaves7: Vec<u16>,
    pub sections: Vec<Section>,
}

/// IEEE 802.3 (zlib) CRC-32.
#[must_use]
pub fn crc32(data: &[u8]) -> u32 {
    const TABLE: [u32; 256] = {
        let mut t = [0u32; 256];
        let mut i = 0;
        while i < 256 {
            #[expect(clippy::cast_possible_truncation, reason = "i < 256")]
            let mut c = i as u32;
            let mut k = 0;
            while k < 8 {
                c = if c & 1 != 0 {
                    0xedb8_8320 ^ (c >> 1)
                } else {
                    c >> 1
                };
                k += 1;
            }
            t[i] = c;
            i += 1;
        }
        t
    };
    !data.iter().fold(!0u32, |c, &b| {
        TABLE[usize::from((c & 0xff) as u8 ^ b)] ^ (c >> 8)
    })
}

const fn fits(v: u32, bytes: u8) -> bool {
    bytes >= 4 || v >> (8 * bytes as u32) == 0
}

/// Little-endian reader over the file.
struct Reader<'a> {
    data: &'a [u8],
    pos: usize,
}

impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8], Error> {
        let end = self.pos.checked_add(n).filter(|&e| e <= self.data.len());
        let Some(end) = end else {
            return Err(Error::Truncated {
                offset: self.pos,
                need: n,
                len: self.data.len(),
            });
        };
        let s = &self.data[self.pos..end];
        self.pos = end;
        Ok(s)
    }
    fn u8(&mut self) -> Result<u8, Error> {
        Ok(self.take(1)?[0])
    }
    fn u16(&mut self) -> Result<u16, Error> {
        let b = self.take(2)?;
        Ok(u16::from_le_bytes([b[0], b[1]]))
    }
    fn u32(&mut self) -> Result<u32, Error> {
        let b = self.take(4)?;
        Ok(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }
}

fn len16(n: usize) -> u16 {
    u16::try_from(n).unwrap_or(u16::MAX)
}

impl Tuning {
    fn validate_header(&self) -> Result<(), Error> {
        if !(1..=4).contains(&self.addr_bytes) || !(1..=4).contains(&self.data_bytes) {
            return Err(Error::BadWidth {
                addr: self.addr_bytes,
                data: self.data_bytes,
            });
        }
        if !(1..=MAX_SLAVES).contains(&self.slaves7.len()) {
            return Err(Error::BadSlaves(format!("{} slaves", self.slaves7.len())));
        }
        if let Some(s) = self.slaves7.iter().find(|&&s| s > 0x7f) {
            return Err(Error::BadSlaves(format!("{s:#x} is not a 7-bit address")));
        }
        if self.sections.len() > MAX_SECTIONS {
            return Err(Error::TooManySections(self.sections.len()));
        }
        Ok(())
    }

    fn validate_ops(&self, section: usize, ops: &[Op]) -> Result<(), Error> {
        if ops.len() > MAX_ITEMS {
            return Err(Error::TooManyItems {
                section,
                items: ops.len(),
            });
        }
        let total: u32 = ops
            .iter()
            .map(|op| match *op {
                Op::DelayMs(ms) => u32::from(ms),
                Op::Write { .. } => 0,
            })
            .sum();
        if total > MAX_SECTION_DELAY_MS {
            return Err(Error::SectionDelayTooLong { section, ms: total });
        }
        for (item, op) in ops.iter().enumerate() {
            match *op {
                Op::DelayMs(ms) if ms > MAX_DELAY_MS => {
                    return Err(Error::DelayTooLong {
                        section,
                        item,
                        ms: u32::from(ms),
                    });
                }
                Op::DelayMs(_) => {}
                Op::Write { slave7, reg, val } => {
                    if !self.slaves7.contains(&slave7) {
                        return Err(Error::UnknownSlave {
                            section,
                            item,
                            slave7,
                        });
                    }
                    if !fits(reg, self.addr_bytes) {
                        return Err(Error::Overflow {
                            section,
                            item,
                            what: "reg",
                            value: reg,
                            bytes: self.addr_bytes,
                        });
                    }
                    if !fits(val, self.data_bytes) {
                        return Err(Error::Overflow {
                            section,
                            item,
                            what: "val",
                            value: val,
                            bytes: self.data_bytes,
                        });
                    }
                }
            }
        }
        Ok(())
    }

    fn validate(&self) -> Result<(), Error> {
        self.validate_header()?;
        for (i, s) in self.sections.iter().enumerate() {
            match s {
                Section::Event { ops, .. } | Section::Biquad(ops) => self.validate_ops(i, ops)?,
                Section::R0Limits(l) if l.len() > MAX_ITEMS => {
                    return Err(Error::TooManyItems {
                        section: i,
                        items: l.len(),
                    });
                }
                Section::R0Limits(_) => {}
            }
        }
        Ok(())
    }

    /// Serializes to the v1 file format.
    ///
    /// # Errors
    /// Any violated limit (see the format description).
    pub fn encode(&self) -> Result<Vec<u8>, Error> {
        self.validate()?;
        let mut out = Vec::new();
        out.extend(MAGIC);
        out.extend(VERSION.to_le_bytes());
        out.extend(len16(HEADER_LEN).to_le_bytes());
        out.extend([0u8; 4]); // total_len, patched below
        out.extend([0u8; 4]); // crc, patched below
        out.extend(self.codec_ssid.to_le_bytes());
        out.extend(self.amp_type.to_le_bytes());
        out.push(self.addr_bytes);
        out.push(self.data_bytes);
        out.push(u8::try_from(self.slaves7.len()).unwrap_or(u8::MAX));
        for i in 0..MAX_SLAVES {
            out.push(
                self.slaves7
                    .get(i)
                    .map_or(0, |&s| u8::try_from(s).unwrap_or(0)),
            );
        }
        out.push(0);
        out.extend(len16(self.sections.len()).to_le_bytes());
        for s in &self.sections {
            match s {
                Section::Event { event, ops } => {
                    section_header(&mut out, KIND_EVENT, event.0, ops.len());
                    for o in ops {
                        push_op(&mut out, *o);
                    }
                }
                Section::Biquad(ops) => {
                    section_header(&mut out, KIND_BIQUAD, 0, ops.len());
                    for o in ops {
                        push_op(&mut out, *o);
                    }
                }
                Section::R0Limits(l) => {
                    section_header(&mut out, KIND_R0_LIMITS, 0, l.len());
                    for &(ch, lo, hi) in l {
                        item(
                            &mut out,
                            OP_LIMIT,
                            0,
                            u32::from(ch),
                            u32::from(lo) | u32::from(hi) << 16,
                        );
                    }
                }
            }
        }
        if out.len() > MAX_TOTAL_LEN {
            return Err(Error::TooLarge(out.len()));
        }
        let total = u32::try_from(out.len()).map_err(|_| Error::TooLarge(out.len()))?;
        out[8..12].copy_from_slice(&total.to_le_bytes());
        let crc = crc32(&out);
        out[12..16].copy_from_slice(&crc.to_le_bytes());
        Ok(out)
    }

    /// Parses and strictly validates a v1 file.
    ///
    /// # Errors
    /// Any deviation from the format.
    pub fn parse(data: &[u8]) -> Result<Self, Error> {
        let mut r = Reader { data, pos: 0 };
        let magic: [u8; 4] = r.take(4)?.try_into().map_err(|_| Error::BadMagic([0; 4]))?;
        if magic != MAGIC {
            return Err(Error::BadMagic(magic));
        }
        let version = r.u16()?;
        if version != VERSION {
            return Err(Error::BadVersion(version));
        }
        let hl = r.u16()?;
        if usize::from(hl) != HEADER_LEN {
            return Err(Error::BadHeaderLen(hl));
        }
        let total = r.u32()? as usize;
        if total != data.len() || !(HEADER_LEN..=MAX_TOTAL_LEN).contains(&total) {
            return Err(Error::BadLength {
                total,
                len: data.len(),
            });
        }
        let stored = r.u32()?;
        let mut copy = data.to_vec();
        copy[12..16].fill(0);
        let computed = crc32(&copy);
        if stored != computed {
            return Err(Error::BadCrc { stored, computed });
        }
        let codec_ssid = r.u32()?;
        let amp_type = r.u16()?;
        let addr_bytes = r.u8()?;
        let data_bytes = r.u8()?;
        let n_slaves = usize::from(r.u8()?);
        let raw: [u8; 4] = r
            .take(4)?
            .try_into()
            .map_err(|_| Error::BadSlaves("short".into()))?;
        if r.u8()? != 0 {
            return Err(Error::ReservedNonZero("header.reserved"));
        }
        let n_sections = usize::from(r.u16()?);
        if !(1..=MAX_SLAVES).contains(&n_slaves) {
            return Err(Error::BadSlaves(format!("{n_slaves} slaves")));
        }
        if raw[n_slaves..].iter().any(|&b| b != 0) {
            return Err(Error::BadSlaves("unused slave bytes not zero".into()));
        }
        if raw[..n_slaves].iter().any(|&b| b > 0x7f) {
            return Err(Error::BadSlaves("slave is not a 7-bit address".into()));
        }
        let mut t = Self {
            codec_ssid,
            amp_type,
            addr_bytes,
            data_bytes,
            slaves7: raw[..n_slaves].iter().map(|&b| u16::from(b)).collect(),
            sections: Vec::new(),
        };
        if n_sections > MAX_SECTIONS {
            return Err(Error::TooManySections(n_sections));
        }
        t.validate_header()?;
        for si in 0..n_sections {
            let section = t.parse_section(&mut r, si)?;
            t.sections.push(section);
        }
        if r.pos != data.len() {
            return Err(Error::Trailing(data.len() - r.pos));
        }
        Ok(t)
    }

    fn parse_section(&self, r: &mut Reader<'_>, si: usize) -> Result<Section, Error> {
        let kind = r.u16()?;
        if r.u16()? != 0 {
            return Err(Error::ReservedNonZero("section.reserved"));
        }
        let event = r.u32()?;
        if r.u16()? != 0 {
            return Err(Error::ReservedNonZero("section.reserved2"));
        }
        let n = usize::from(r.u16()?);
        if !matches!(kind, KIND_EVENT | KIND_BIQUAD | KIND_R0_LIMITS) {
            return Err(Error::UnknownKind { section: si, kind });
        }
        if kind != KIND_EVENT && event != 0 {
            return Err(Error::ReservedNonZero("section.event"));
        }
        if n > MAX_ITEMS {
            return Err(Error::TooManyItems {
                section: si,
                items: n,
            });
        }
        let mut ops = Vec::new();
        let mut limits = Vec::new();
        for ii in 0..n {
            let op = r.u8()?;
            let bad = |what| Error::BadItem {
                section: si,
                item: ii,
                what,
            };
            if r.u8()? != 0 {
                return Err(bad("flags not zero"));
            }
            let slave7 = r.u16()?;
            let reg = r.u32()?;
            let val = r.u32()?;
            match (kind, op) {
                (KIND_EVENT | KIND_BIQUAD, OP_WRITE) => ops.push(Op::Write { slave7, reg, val }),
                (KIND_EVENT | KIND_BIQUAD, OP_DELAY_MS) => {
                    if slave7 != 0 || val != 0 {
                        return Err(bad("delay with non-zero slave or val"));
                    }
                    if reg > u32::from(MAX_DELAY_MS) {
                        return Err(Error::DelayTooLong {
                            section: si,
                            item: ii,
                            ms: reg,
                        });
                    }
                    ops.push(Op::DelayMs(u16::try_from(reg).unwrap_or(MAX_DELAY_MS)));
                }
                (KIND_R0_LIMITS, OP_LIMIT) => {
                    if slave7 != 0 {
                        return Err(bad("limit with non-zero slave"));
                    }
                    let ch = u8::try_from(reg).map_err(|_| bad("channel out of range"))?;
                    limits.push((ch, (val & 0xffff) as u16, (val >> 16) as u16));
                }
                _ => {
                    return Err(Error::UnknownOp {
                        section: si,
                        item: ii,
                        op,
                    });
                }
            }
        }
        self.validate_ops(si, &ops)?;
        Ok(match kind {
            KIND_EVENT => Section::Event {
                event: Event(event),
                ops,
            },
            KIND_BIQUAD => Section::Biquad(ops),
            _ => Section::R0Limits(limits),
        })
    }

    /// Builds a tuning from the bus ops of `events` in `script`.
    ///
    /// Events absent from the script are skipped. R0 limit records of the
    /// script (if any) become an `R0Limits` section. With `skip_unsupported`,
    /// ops without a bus meaning are dropped and reported in the returned
    /// warnings instead of failing.
    ///
    /// # Errors
    /// Unknown chip, unsupported ops (unless skipped), out-of-range values.
    pub fn from_script(
        script: &Script,
        codec_ssid: u32,
        events: &[Event],
        skip_unsupported: bool,
    ) -> Result<(Self, Vec<String>), Error> {
        let chip = script.chip().ok_or(Error::UnknownChip(script.amp_type))?;
        let slaves7: Vec<u16> = script.slaves.iter().map(|&s| u16::from(s >> 1)).collect();
        if !(1..=MAX_SLAVES).contains(&slaves7.len()) {
            return Err(Error::ScriptSlaves(slaves7.len()));
        }
        let mut warnings = Vec::new();
        let mut sections = Vec::new();
        for &event in events {
            if script.sections_for(event).next().is_none()
                || sections
                    .iter()
                    .any(|s| matches!(s, Section::Event { event: e, .. } if *e == event))
            {
                continue;
            }
            let mut ops = Vec::new();
            for bop in script.lowered(event) {
                match bop {
                    BusOp::Write { slave7, addr, data } => ops.push(Op::Write {
                        slave7,
                        reg: addr,
                        val: data,
                    }),
                    BusOp::DelayMs(ms) => match u16::try_from(ms) {
                        Ok(ms) if ms <= MAX_DELAY_MS => ops.push(Op::DelayMs(ms)),
                        _ => return Err(Error::ScriptDelay { event, ms }),
                    },
                    BusOp::Unsupported(op) if skip_unsupported => {
                        warnings.push(format!("event {event}: skipped unsupported op {op}"));
                    }
                    BusOp::Unsupported(op) => {
                        return Err(Error::Unsupported {
                            event,
                            op: op.to_string(),
                        });
                    }
                }
            }
            sections.push(Section::Event { event, ops });
        }
        if let Some(limits) = r0_limits(script) {
            sections.push(Section::R0Limits(limits));
        }
        let t = Self {
            codec_ssid,
            amp_type: script.amp_type,
            addr_bytes: chip.addr_bytes,
            data_bytes: chip.data_bytes,
            slaves7,
            sections,
        };
        t.validate()?;
        Ok((t, warnings))
    }
}

/// The first R0 limit record of the script: per channel `upper << 8 | lower`
/// packed two channels into the low 16 bits each (channel 0 in bytes 0/1).
fn r0_limits(script: &Script) -> Option<Vec<(u8, u16, u16)>> {
    let rec = script
        .sections
        .iter()
        .flat_map(|s| &s.records)
        .find(|r| r.op.kind == OpKind::R0Limits)?;
    let b = rec.op.reg.to_le_bytes();
    Some(vec![
        (0, u16::from(b[0]), u16::from(b[1])),
        (1, u16::from(b[2]), u16::from(b[3])),
    ])
}

fn section_header(out: &mut Vec<u8>, kind: u16, event: u32, n: usize) {
    out.extend(kind.to_le_bytes());
    out.extend(0u16.to_le_bytes());
    out.extend(event.to_le_bytes());
    out.extend(0u16.to_le_bytes());
    out.extend(len16(n).to_le_bytes());
}

fn item(out: &mut Vec<u8>, op: u8, slave7: u16, reg: u32, val: u32) {
    out.push(op);
    out.push(0);
    out.extend(slave7.to_le_bytes());
    out.extend(reg.to_le_bytes());
    out.extend(val.to_le_bytes());
}

fn push_op(out: &mut Vec<u8>, op: Op) {
    match op {
        Op::Write { slave7, reg, val } => item(out, OP_WRITE, slave7, reg, val),
        Op::DelayMs(ms) => item(out, OP_DELAY_MS, 0, u32::from(ms), 0),
    }
}

#[cfg(test)]
mod tests;
