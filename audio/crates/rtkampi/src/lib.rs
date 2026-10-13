//! Decoder for `RTKAMPI` payloads found in Realtek's `RTAIODAT.DAT` tuning DB.
//!
//! An `RTKAMPI` payload is a small script that the Windows driver runs against
//! a hidden smart amplifier (RT1316 / RT1308) reached through the HDA codec's
//! I2C bridge. It consists of a 12-byte header, a directory of event-keyed
//! sections, and 16-byte records addressed by record index.
//!
//! # Legacy `AMPI` format
//!
//! Older payloads (amp type `0x1305`) start with ASCII `AMPI` instead of the
//! u16 vendor id `0x10ec` and are parsed as [`Format::Legacy`]. Differences:
//!
//! * the directory is identical, but `first` is a **byte offset** into the
//!   payload (modern: a record index, multiplied by 16 once while parsing);
//! * records are 8 bytes: `{u16 op_word, u16 a, u16 b, u16 cond}`; the op is
//!   the low byte of `op_word`, flags the high byte;
//! * only slave bytes 9 and 0xa are used (bytes 2 and 3 belong to the magic),
//!   byte 8 is the amp count;
//! * the section header record (op 6) carries its 4-char tag in `a`,`b`
//!   (e.g. `C1R0`, `1A48`) and the end record (op 7) carries `ENDD`;
//! * op 1 writes 8-bit register `a & 0xff` with 16-bit value `b`; op 2 is an
//!   indirect write ([`OpKind::IndirectWrite`]): register `0x6a` receives `a`,
//!   then register `0x6c` receives `b`; ops 4/5 map to
//!   [`OpKind::WriteVar`]/[`OpKind::WriteVarPaged`]; op `0x80` is [`OpKind::R0Limits`]
//!   (`a | b << 16`); any other op aborts the section in the driver, so it is
//!   decoded as [`OpKind::Unknown`] and ends the section.
//!
//! Bridge widths differ by [`Script::format`]: legacy amps use a 1-byte
//! register address and 2-byte data, modern RT1316 a 4-byte address and
//! 1-byte data.
//!
//! [`Script::parse`] decodes everything eagerly; [`Section::lower`] turns a
//! section into bus-level [`BusOp`]s, and [`chip`] describes the amp's bridge
//! widths and identification registers.

use std::fmt;

use rtk_regs::Sources;
use serde::Serialize;

const HEADER_LEN: usize = 0xc;
const DIR_ENTRY_LEN: usize = 8;
const RECORD_LEN: usize = 16;
const LEGACY_RECORD_LEN: usize = 8;
const OP_SECTION: u8 = 6;
const OP_END: u8 = 7;
const VENDOR_REALTEK: u16 = 0x10ec;
/// Legacy indirect-write registers: index, then value.
const INDIRECT_INDEX_REG: u32 = 0x6a;
const INDIRECT_VALUE_REG: u32 = 0x6c;

/// Parse failures.
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum Error {
    /// The payload ends before a structure does.
    #[error("truncated: {need:#x} bytes needed at offset {offset:#x}")]
    Truncated { offset: usize, need: usize },
    /// A modern payload's vendor id is not `0x10ec`.
    #[error("unexpected vendor id {0:#06x}")]
    BadVendor(u16),
    /// A directory entry does not point at an op-6 record.
    #[error("record at offset {offset:#x} is not a section header (op {op:#x})")]
    MissingSectionHeader { offset: usize, op: u8 },
    /// The section runs off the end of the payload without an op-7 record.
    #[error("section at offset {offset:#x} has no end record")]
    MissingEnd { offset: usize },
}

/// Payload layout, which also determines the amp bridge access widths.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
pub enum Format {
    /// `0x10ec` header, 16-byte records; 4-byte register address, 1-byte data.
    Modern,
    /// `AMPI` header, 8-byte records; 1-byte register address, 2-byte data.
    Legacy,
}

impl Format {
    /// Record length in bytes.
    const fn record_len(self) -> usize {
        match self {
            Self::Modern => RECORD_LEN,
            Self::Legacy => LEGACY_RECORD_LEN,
        }
    }
}

/// A driver event that selects a section (`Event(0)` is `INIT`, ...).
///
/// The id is the Windows driver's smart-amp command (`sac`): two name tables in RTKVHD64.sys
/// (`e`-prefixed and plain) give every value, so all names here are vendor strings. See
/// [`Event::sources`] for the evidence per event.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize)]
pub struct Event(pub u32);

impl Event {
    pub const INIT: Self = Self(0);
    pub const PLAY: Self = Self(1);
    pub const STOP: Self = Self(2);
    pub const POWERON: Self = Self(3);
    pub const POWEROFF: Self = Self(4);
    pub const PAUSE_MUTE: Self = Self(5);
    pub const UNPAUSE_UNMUTE: Self = Self(6);
    pub const INIT_POST: Self = Self(7);
    pub const FORCE_POWEROFF: Self = Self(8);
    pub const FORCE_RESTORE: Self = Self(9);
    pub const VOL_MUTE: Self = Self(0xa);
    pub const VOL_UNMUTE: Self = Self(0xb);
    pub const UNINSTALL: Self = Self(0xc);
    pub const R0_CAL_A: Self = Self(0xd);
    pub const R0_CAL_B: Self = Self(0xe);
    pub const R0_CAL_PRE_A: Self = Self(0xf);
    pub const PROTECTION_ON: Self = Self(0x10);
    pub const PROTECTION_OFF: Self = Self(0x11);
    /// `SACmdCount`: one past the last command; never in a DAT.
    pub const SA_CMD_COUNT: Self = Self(0x12);
    /// `SACmdINVALID`.
    pub const SA_CMD_INVALID: Self = Self(0x13);
    pub const BASIC_MODE: Self = Self(0x1000);
    pub const ADVANCE_MODE: Self = Self(0x1001);
    /// `eAMP_EXTRAINFO`: carries the op-0x80 R0 limits record, read outside the interpreter.
    pub const AMP_EXTRAINFO: Self = Self(0x1002);
    /// Mode events the driver picks at 88.2/96 kHz and 176.4/192 kHz (when hi-res modes are on).
    pub const BASIC_MODE_96K: Self = Self(0x1003);
    pub const ADVANCE_MODE_96K: Self = Self(0x1004);
    pub const BASIC_MODE_192K: Self = Self(0x1005);
    pub const ADVANCE_MODE_192K: Self = Self(0x1006);
    pub const BASIC_MODE_TYPE1: Self = Self(0x1010);
    pub const ADVANCE_MODE_TYPE1: Self = Self(0x1011);
    pub const BASIC_MODE_TYPE2: Self = Self(0x1012);
    pub const ADVANCE_MODE_TYPE2: Self = Self(0x1013);
    pub const BASIC_MODE_TYPE3: Self = Self(0x1014);
    pub const ADVANCE_MODE_TYPE3: Self = Self(0x1015);
    pub const ROTATE_MODE_0: Self = Self(0x1020);
    pub const ROTATE_MODE_90: Self = Self(0x1021);
    pub const ROTATE_MODE_180: Self = Self(0x1022);
    pub const ROTATE_MODE_270: Self = Self(0x1023);
    pub const AMP_GLOBAL_INFO: Self = Self(0x1100);

    /// The single source of event names.
    const NAMED: &'static [(Self, &'static str)] = &[
        (Self::INIT, "INIT"),
        (Self::PLAY, "PLAY"),
        (Self::STOP, "STOP"),
        (Self::POWERON, "POWERON"),
        (Self::POWEROFF, "POWEROFF"),
        (Self::PAUSE_MUTE, "PAUSE_MUTE"),
        (Self::UNPAUSE_UNMUTE, "UNPAUSE_UNMUTE"),
        (Self::INIT_POST, "INIT_POST"),
        (Self::FORCE_POWEROFF, "FORCE_POWEROFF"),
        (Self::FORCE_RESTORE, "FORCE_RESTORE"),
        (Self::VOL_MUTE, "VOL_MUTE"),
        (Self::VOL_UNMUTE, "VOL_UNMUTE"),
        (Self::UNINSTALL, "UNINSTALL"),
        (Self::R0_CAL_A, "R0_CAL_A"),
        (Self::R0_CAL_B, "R0_CAL_B"),
        (Self::R0_CAL_PRE_A, "R0_CAL_PRE_A"),
        (Self::PROTECTION_ON, "PROTECTION_ON"),
        (Self::PROTECTION_OFF, "PROTECTION_OFF"),
        (Self::SA_CMD_COUNT, "SA_CMD_COUNT"),
        (Self::SA_CMD_INVALID, "SA_CMD_INVALID"),
        (Self::BASIC_MODE, "BASIC_MODE"),
        (Self::ADVANCE_MODE, "ADVANCE_MODE"),
        (Self::AMP_EXTRAINFO, "AMP_EXTRAINFO"),
        (Self::BASIC_MODE_96K, "BASIC_MODE_96K"),
        (Self::ADVANCE_MODE_96K, "ADVANCE_MODE_96K"),
        (Self::BASIC_MODE_192K, "BASIC_MODE_192K"),
        (Self::ADVANCE_MODE_192K, "ADVANCE_MODE_192K"),
        (Self::BASIC_MODE_TYPE1, "BASIC_MODE_TYPE1"),
        (Self::ADVANCE_MODE_TYPE1, "ADVANCE_MODE_TYPE1"),
        (Self::BASIC_MODE_TYPE2, "BASIC_MODE_TYPE2"),
        (Self::ADVANCE_MODE_TYPE2, "ADVANCE_MODE_TYPE2"),
        (Self::BASIC_MODE_TYPE3, "BASIC_MODE_TYPE3"),
        (Self::ADVANCE_MODE_TYPE3, "ADVANCE_MODE_TYPE3"),
        (Self::ROTATE_MODE_0, "ROTATE_MODE_0"),
        (Self::ROTATE_MODE_90, "ROTATE_MODE_90"),
        (Self::ROTATE_MODE_180, "ROTATE_MODE_180"),
        (Self::ROTATE_MODE_270, "ROTATE_MODE_270"),
        (Self::AMP_GLOBAL_INFO, "AMP_GLOBAL_INFO"),
    ];

    /// Evidence for this event's name and use. Every listed name is a vendor debug string next
    /// to its value in decompiled code; events that occur in the vendor tuning data or were
    /// seen executing in a Windows trace say so.
    #[must_use]
    pub const fn sources(&self) -> Sources {
        let mut s = if self.name().is_some() {
            Sources::DEBUG_STRING.with(Sources::DECOMPILED)
        } else {
            Sources::NONE
        };
        if matches!(self.0, 0 | 3 | 4 | 0xd | 0xe | 0x10 | 0x11 | 0x1000..=0x1002) {
            s = s.with(Sources::VENDOR_DATA);
        }
        if matches!(self.0, 0 | 3 | 4 | 0x10 | 0x1001) {
            s = s.with(Sources::WIN_TRACE);
        }
        s
    }

    /// Symbolic name of a known event.
    #[must_use]
    pub const fn name(&self) -> Option<&'static str> {
        let mut i = 0;
        while i < Self::NAMED.len() {
            if Self::NAMED[i].0.0 == self.0 {
                return Some(Self::NAMED[i].1);
            }
            i += 1;
        }
        None
    }

    /// Looks an event up by its symbolic name, ignoring ASCII case.
    #[must_use]
    pub fn from_name(name: &str) -> Option<Self> {
        Self::NAMED
            .iter()
            .find(|(_, n)| n.eq_ignore_ascii_case(name))
            .map(|&(e, _)| e)
    }
}

impl fmt::Display for Event {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.name() {
            Some(n) => f.write_str(n),
            None => write!(f, "{:#x}", self.0),
        }
    }
}

/// What an operation does (the record's op code, decoded per [`Format`]).
///
/// Semantics come from the Windows interpreter (`ExecRtkScript`, RTKVHD64.sys 6.0.9334.1). The
/// R0 ops (`Read`, `R0Calibrate`, `WriteIfR0`, `T0Check`, `ReadOcp`) only act for amp types
/// 0x1011 and 0x1308; RT1316 scripts use `Write` and `DelayMs` only. A newer DAT (6.0.9782.1)
/// adds ops 0x16, 0x18, 0x1a and 0x1b, which 9334 does not know: an unknown op ends the section
/// there. They occur only in RT1318 R0-calibration scripts (per-channel R0 read/restore at 0xddc5 /
/// 0xddb5, a 2-byte value from 0xdc49 written to 0xdb93 / 0xdd93), never in RT1316 ones. See [`OpKind::sources`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize)]
#[non_exhaustive]
pub enum OpKind {
    /// `reg = val`.
    Write,
    /// Op 2 (both formats): register 0x6a = `reg`, then register 0x6c = `val`.
    IndirectWrite,
    /// `reg` is the delay in ms; `val` is ignored.
    DelayMs,
    /// Op 4: only with section flag 0x100, repeats the previous record's write.
    WriteVar,
    /// Op 5: as `WriteVar`, as an indirect write.
    WriteVarPaged,
    /// Op 0xa / 0xb: read `reg` into the driver's R0 high (0xa) / low (0xb) word.
    Read(u8),
    /// Op 0xc / 0xd: read `reg` into registry value `<prefix>_VBatteryVoltage` (0xc) /
    /// `<prefix>_ClockDetect` (0xd).
    ReadLog(u8),
    /// Op 0xf: read `reg` into registry value `<prefix>_#<val as %04x>`.
    ReadLogTagged,
    /// Op 0xe: combine the R0 words, convert (`ohmX10 = 2^24 / R0 * 10`), check the
    /// `AMP_EXTRAINFO` limits and store `RSA%x_R0_*` registry values.
    R0Calibrate,
    /// Op 0x10: codec GPIO switch, index `val & 0xf`, on if `val & 0xf0 != 0`.
    CodecGpio,
    /// Op 0x11 / 0x12: if an R0 is known, write its high (0x11) / low (0x12) word to `reg`.
    WriteIfR0(u8),
    /// Op 0x13 (amp type 0x1011): write the stored `<prefix>_T0` x 4 to `reg` if T0 <= 100.
    T0Check,
    /// Op 0x14: read `reg` into registry value `RSA_ICVer`.
    ReadIcVersion,
    /// Op 0x15: read `reg` into `<prefix>_OCP_Value` (and `<prefix>_OCP` for type 0x1011).
    ReadOcp,
    /// Op 0x80: `reg` packs per-channel lower/upper limits (ohm x 10), one
    /// `(lower, upper)` byte pair per channel, channel 0 in the low bytes.
    R0Limits,
    /// Any other op code.
    Unknown(u8),
}

impl OpKind {
    /// Modern op-code table.
    const fn decode_modern(code: u8) -> Self {
        match code {
            1 => Self::Write,
            2 => Self::IndirectWrite,
            3 => Self::DelayMs,
            4 => Self::WriteVar,
            5 => Self::WriteVarPaged,
            0xa | 0xb => Self::Read(code),
            0xc | 0xd => Self::ReadLog(code),
            0xe => Self::R0Calibrate,
            0xf => Self::ReadLogTagged,
            0x10 => Self::CodecGpio,
            0x11 | 0x12 => Self::WriteIfR0(code),
            0x13 => Self::T0Check,
            0x14 => Self::ReadIcVersion,
            0x15 => Self::ReadOcp,
            0x80 => Self::R0Limits,
            _ => Self::Unknown(code),
        }
    }

    /// Legacy op-code table (any other op aborts the section in the driver).
    const fn decode_legacy(code: u8) -> Self {
        match code {
            1 => Self::Write,
            2 => Self::IndirectWrite,
            3 => Self::DelayMs,
            4 => Self::WriteVar,
            5 => Self::WriteVarPaged,
            0x80 => Self::R0Limits,
            _ => Self::Unknown(code),
        }
    }

    const fn decode(format: Format, code: u8) -> Self {
        match format {
            Format::Modern => Self::decode_modern(code),
            Format::Legacy => Self::decode_legacy(code),
        }
    }

    /// Evidence for the op's semantics: string-anchored where the interpreter formats a registry
    /// value name next to it, otherwise decompiled code; `Write`/`DelayMs` are also confirmed by
    /// the Windows trace (every INIT write and delay matched).
    #[must_use]
    pub const fn sources(self) -> Sources {
        match self {
            Self::Write | Self::DelayMs => {
                Sources::DECOMPILED.with(Sources::WIN_TRACE).with(Sources::VENDOR_DATA)
            }
            Self::ReadLog(_)
            | Self::ReadLogTagged
            | Self::R0Calibrate
            | Self::T0Check
            | Self::ReadIcVersion
            | Self::ReadOcp => Sources::DEBUG_STRING.with(Sources::DECOMPILED),
            Self::R0Limits => Sources::DECOMPILED.with(Sources::VENDOR_DATA),
            Self::IndirectWrite
            | Self::WriteVar
            | Self::WriteVarPaged
            | Self::Read(_)
            | Self::CodecGpio
            | Self::WriteIfR0(_) => Sources::DECOMPILED,
            Self::Unknown(_) => Sources::NONE,
        }
    }

    /// Short mnemonic; kinds that carry a code print it after this in [`Op`]'s `Display`.
    #[must_use]
    pub const fn mnemonic(self) -> &'static str {
        match self {
            Self::Write => "W",
            Self::IndirectWrite => "WI",
            Self::DelayMs => "DELAY",
            Self::WriteVar => "WV",
            Self::WriteVarPaged => "WVP",
            Self::Read(_) => "R",
            Self::ReadLog(_) => "RL",
            Self::ReadLogTagged => "RLT",
            Self::R0Calibrate => "R0CAL",
            Self::CodecGpio => "GPIO",
            Self::WriteIfR0(_) => "WIFR0.",
            Self::T0Check => "T0CHK",
            Self::ReadIcVersion => "ICVER",
            Self::ReadOcp => "OCP",
            Self::R0Limits => "R0LIM",
            Self::Unknown(_) => "?",
        }
    }
}

/// A decoded script operation: kind plus the record's two operands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize)]
pub struct Op {
    pub kind: OpKind,
    pub reg: u32,
    pub val: u32,
}

impl Op {
    /// The delay in ms for [`OpKind::DelayMs`].
    #[must_use]
    pub const fn ms(&self) -> Option<u32> {
        match self.kind {
            OpKind::DelayMs => Some(self.reg),
            _ => None,
        }
    }
}

impl fmt::Display for Op {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (m, reg, val) = (self.kind.mnemonic(), self.reg, self.val);
        match self.kind {
            OpKind::Write
            | OpKind::IndirectWrite
            | OpKind::WriteVar
            | OpKind::WriteVarPaged => write!(f, "{m} {reg:#x}={val:#x}"),
            OpKind::DelayMs if val == 0 => write!(f, "DELAY {reg}ms"),
            OpKind::DelayMs => write!(f, "DELAY {reg}ms val={val:#x}"),
            OpKind::Read(c) | OpKind::ReadLog(c) => write!(f, "{m}{c:x} {reg:#x} val={val:#x}"),
            OpKind::WriteIfR0(c) => write!(f, "{m}{c:x} {reg:#x}={val:#x}"),
            OpKind::R0Limits => write!(f, "{m} {reg:#010x} val={val:#x}"),
            OpKind::Unknown(c) => write!(f, "?{c:#x} {reg:#x} {val:#x}"),
            OpKind::ReadLogTagged
            | OpKind::R0Calibrate
            | OpKind::CodecGpio
            | OpKind::T0Check
            | OpKind::ReadIcVersion
            | OpKind::ReadOcp => write!(f, "{m} {reg:#x} val={val:#x}"),
        }
    }
}

/// An operation plus its channel/variant condition mask (raw).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
pub struct Record {
    pub op: Op,
    pub cond: u32,
}

impl fmt::Display for Record {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.op)?;
        if self.cond != 0 {
            write!(f, " cond={:#x}", self.cond)?;
        }
        Ok(())
    }
}

/// A bus-level step produced by [`Section::lower`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum BusOp {
    /// One bridge write to a 7-bit slave.
    Write { slave7: u16, addr: u32, data: u32 },
    /// Wait; emitted once per record, not per target.
    DelayMs(u32),
    /// An op (or conditional record) with no confirmed bus meaning.
    Unsupported(Op),
}

/// A decoded section: header record plus operations up to the end record.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Section {
    pub event: Event,
    /// 4-character ASCII tag from the section header (e.g. `INIT`, `C1R0`).
    pub tag: [u8; 4],
    /// Flags byte of the section header record.
    pub flags: u8,
    /// Unknown second byte of the directory entry (usually 0).
    pub dir_flags: u8,
    /// Target amp slave (8-bit form); `None` means all amps.
    pub slave8: Option<u8>,
    pub records: Vec<Record>,
}

impl Section {
    /// The tag as text (lossy for non-ASCII bytes).
    #[must_use]
    pub fn tag_str(&self) -> String {
        String::from_utf8_lossy(&self.tag).into_owned()
    }

    /// Lowers the records to bus operations.
    ///
    /// Targets are [`Section::slave8`] if set, else all `script_slaves8`
    /// (see [`Script::slaves`]), each converted to 7-bit (`>> 1`).
    /// * `Write` becomes one [`BusOp::Write`] per target.
    /// * `IndirectWrite` becomes two writes per target: register `0x6a` =
    ///   `reg`, then `0x6c` = `val`.
    /// * `DelayMs` becomes a single [`BusOp::DelayMs`].
    /// * Everything else, including every record with a non-zero `cond`,
    ///   becomes one [`BusOp::Unsupported`].
    pub fn lower<'a>(&'a self, script_slaves8: &'a [u8]) -> impl Iterator<Item = BusOp> + 'a {
        let targets = self
            .slave8
            .as_ref()
            .map_or(script_slaves8, std::slice::from_ref);
        self.records.iter().flat_map(move |r| {
            let n = lowered_len(r, targets.len());
            (0..n).map(move |i| lowered_nth(r, targets, i))
        })
    }
}

/// Number of bus ops a record lowers to.
const fn lowered_len(r: &Record, targets: usize) -> usize {
    if r.cond != 0 {
        return 1;
    }
    match r.op.kind {
        OpKind::Write => targets,
        OpKind::IndirectWrite => 2 * targets,
        _ => 1,
    }
}

fn lowered_nth(r: &Record, targets: &[u8], i: usize) -> BusOp {
    let write = |t: usize, addr, data| BusOp::Write {
        slave7: u16::from(targets[t] >> 1),
        addr,
        data,
    };
    if r.cond != 0 {
        return BusOp::Unsupported(r.op);
    }
    match r.op.kind {
        OpKind::Write => write(i, r.op.reg, r.op.val),
        OpKind::IndirectWrite if i % 2 == 0 => write(i / 2, INDIRECT_INDEX_REG, r.op.reg),
        OpKind::IndirectWrite => write(i / 2, INDIRECT_VALUE_REG, r.op.val),
        OpKind::DelayMs => BusOp::DelayMs(r.op.reg),
        _ => BusOp::Unsupported(r.op),
    }
}

/// One register written by a set of events, with every value it is given.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RegTargets {
    pub slave7: u16,
    pub addr: u32,
    /// `(event, value)` in write order.
    pub targets: Vec<(Event, u32)>,
}

/// A parsed `RTKAMPI` payload with all sections decoded.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Script {
    pub format: Format,
    pub vendor: u16,
    pub amp_type: u16,
    pub variant: u16,
    pub amp_count: u8,
    /// Amp I2C slave addresses (8-bit form), unused slots dropped.
    pub slaves: Vec<u8>,
    /// Sections in directory order.
    pub sections: Vec<Section>,
}

/// Raw bridge access parameters of a supported amp chip.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct AmpChip {
    pub amp_type: u16,
    pub name: &'static str,
    /// Register address width in bytes.
    pub addr_bytes: u8,
    /// Data width in bytes.
    pub data_bytes: u8,
    /// How the driver scans for and identifies the chip, if known.
    pub scan: Option<ScanInfo>,
    /// Power/enable register toggled by the POWERON/POWEROFF sections, if known.
    pub power_reg: Option<u32>,
    /// Per-channel gain registers written by the mode sections
    /// (`BASIC_MODE`/`ADVANCE_MODE`). The registers are chip facts; their
    /// values are per-SSID DAT data and are NOT chip constants.
    pub gain_regs: &'static [u32],
    /// Registers that do not read back what was written:
    /// `(register, written, read back)`.
    pub readback: &'static [(u32, u32, u32)],
}

impl AmpChip {
    /// The value `reg` reads back after `written` was written to it.
    #[must_use]
    pub fn expected_readback(&self, reg: u32, written: u32) -> u32 {
        self.readback
            .iter()
            .find(|&&(r, w, _)| r == reg && w == written)
            .map_or(written, |&(_, _, read)| read)
    }

    /// The value to write so that `reg` reads back as `read` (inverse of
    /// [`Self::expected_readback`]); used to restore read snapshots.
    #[must_use]
    pub fn write_for_readback(&self, reg: u32, read: u32) -> u32 {
        self.readback
            .iter()
            .find(|&&(r, _, rd)| r == reg && rd == read)
            .map_or(read, |&(_, written, _)| written)
    }
}

/// The driver's amp scan: where it looks and what it reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct ScanInfo {
    pub id: ChipId,
    /// Inclusive 7-bit slave range the driver scans.
    pub slaves7: (u16, u16),
}

/// Identification reads of the driver's amp scan.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct ChipId {
    /// Register that reads back [`Self::vendor`].
    pub vendor_reg: u32,
    pub vendor: u16,
    /// Register holding the device ID (e.g. `0x1316`), if known.
    pub device_reg: Option<u32>,
    /// Data width of the identification reads (differs from normal writes).
    pub data_bytes: u8,
}

/// Known amp chips. RT1308 (`0x1308`) is deliberately absent: its bridge
/// widths are unverified (only the scan slaves 0x38..=0x3b, register 0x7c
/// are known from the driver).
const CHIPS: &[AmpChip] = &[
    // Windows driver amp scan: slaves 0x10..=0x13, register 0xc170 = 0x10ec.
    AmpChip {
        amp_type: 0x1316,
        name: "RT1316",
        addr_bytes: 4,
        data_bytes: 1,
        scan: Some(ScanInfo {
            id: ChipId {
                vendor_reg: 0xc170,
                vendor: 0x10ec,
                device_reg: Some(0xc172),
                data_bytes: 2,
            },
            slaves7: (0x10, 0x13),
        }),
        power_reg: Some(0xc09c),
        gain_regs: &[0xc012, 0xc013],
        // Bit 4 of the power register is a write strobe that reads as 0;
        // off reads 0 (MS-16V5, 2026-10-12).
        readback: &[(0xc09c, 0x71, 0x61), (0xc09c, 0x70, 0x00)],
    },
    // Validated against Razer Blade 16 captures (control word 0xb031).
    AmpChip {
        amp_type: 0x1318,
        name: "RT1318",
        addr_bytes: 4,
        data_bytes: 1,
        scan: None,
        power_reg: None,
        gain_regs: &[],
        readback: &[],
    },
    // Legacy format; driver FUN_0004cab8.
    AmpChip {
        amp_type: 0x1305,
        name: "RT1305",
        addr_bytes: 1,
        data_bytes: 2,
        scan: None,
        power_reg: None,
        gain_regs: &[],
        readback: &[],
    },
];

/// Looks up an amp chip by the script header's `amp_type`.
#[must_use]
pub fn chip(amp_type: u16) -> Option<&'static AmpChip> {
    CHIPS.iter().find(|c| c.amp_type == amp_type)
}

fn le16(d: &[u8], off: usize) -> Result<u16, Error> {
    d.get(off..off + 2)
        .map(|b| u16::from_le_bytes([b[0], b[1]]))
        .ok_or(Error::Truncated {
            offset: off,
            need: 2,
        })
}

fn le32(d: &[u8], off: usize) -> Result<u32, Error> {
    d.get(off..off + 4)
        .map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
        .ok_or(Error::Truncated {
            offset: off,
            need: 4,
        })
}

/// A record before op decoding, widened to the modern field sizes.
struct Raw {
    code: u8,
    flags: u8,
    a: u32,
    b: u32,
    cond: u32,
}

fn raw_record(d: &[u8], format: Format, o: usize) -> Result<Raw, Error> {
    match format {
        Format::Modern => {
            let [code, flags, ..] = le32(d, o)?.to_le_bytes();
            Ok(Raw {
                code,
                flags,
                a: le32(d, o + 4)?,
                b: le32(d, o + 8)?,
                cond: le32(d, o + 12)?,
            })
        }
        Format::Legacy => {
            let [code, flags] = le16(d, o)?.to_le_bytes();
            Ok(Raw {
                code,
                flags,
                a: u32::from(le16(d, o + 2)?),
                b: u32::from(le16(d, o + 4)?),
                cond: u32::from(le16(d, o + 6)?),
            })
        }
    }
}

/// Builds an [`Op`] from a raw record, applying the legacy operand quirks.
const fn make_op(format: Format, r: &Raw) -> Op {
    let kind = OpKind::decode(format, r.code);
    let (reg, val) = match (format, kind) {
        (Format::Legacy, OpKind::Write | OpKind::WriteVar | OpKind::WriteVarPaged) => {
            (r.a & 0xff, r.b)
        }
        (Format::Legacy, OpKind::R0Limits) => (r.a | r.b << 16, 0),
        _ => (r.a, r.b),
    };
    Op { kind, reg, val }
}

/// Parses the section whose header record is at byte offset `start`.
fn parse_section(
    d: &[u8],
    format: Format,
    start: usize,
    slave8: u8,
    dir_flags: u8,
    event: Event,
) -> Result<Section, Error> {
    let stride = format.record_len();
    let head = raw_record(d, format, start)?;
    if head.code != OP_SECTION {
        return Err(Error::MissingSectionHeader {
            offset: start,
            op: head.code,
        });
    }
    let mut records = Vec::new();
    let mut pos = start + stride;
    loop {
        if pos + stride > d.len() {
            return Err(Error::MissingEnd { offset: start });
        }
        let r = raw_record(d, format, pos)?;
        if r.code == OP_END {
            break;
        }
        let op = make_op(format, &r);
        records.push(Record { op, cond: r.cond });
        // Legacy: an unknown op aborts the section in the driver.
        if format == Format::Legacy && matches!(op.kind, OpKind::Unknown(_)) {
            break;
        }
        pos += stride;
    }
    // Modern: tag = u32 `a`; legacy: `a` and `b` hold the 4 tag bytes.
    let tag = match format {
        Format::Modern => head.a.to_le_bytes(),
        Format::Legacy => {
            let [t0, t1, ..] = head.a.to_le_bytes();
            let [t2, t3, ..] = head.b.to_le_bytes();
            [t0, t1, t2, t3]
        }
    };
    Ok(Section {
        event,
        tag,
        flags: head.flags,
        dir_flags,
        slave8: (slave8 != 0).then_some(slave8),
        records,
    })
}

impl Script {
    /// Parses an `RTKAMPI` payload, decoding every section.
    ///
    /// # Errors
    /// [`Error::BadVendor`] if a modern payload's vendor id is not `0x10ec`,
    /// [`Error::Truncated`] if data is too short,
    /// [`Error::MissingSectionHeader`] / [`Error::MissingEnd`] for malformed sections.
    pub fn parse(payload: &[u8]) -> Result<Self, Error> {
        if payload.len() < HEADER_LEN {
            return Err(Error::Truncated {
                offset: 0,
                need: HEADER_LEN,
            });
        }
        let (format, vendor) = if payload.starts_with(b"AMPI") {
            (Format::Legacy, 0)
        } else {
            let vendor = le16(payload, 0)?;
            if vendor != VENDOR_REALTEK {
                return Err(Error::BadVendor(vendor));
            }
            (Format::Modern, vendor)
        };
        let slave_pos: &[usize] = match format {
            Format::Modern => &[9, 10, 2, 3],
            Format::Legacy => &[9, 10],
        };
        let slaves = slave_pos
            .iter()
            .map(|&i| payload[i])
            .filter(|&b| b != 0)
            .collect();
        let sections = (0..usize::from(payload[0xb]))
            .map(|k| {
                let o = HEADER_LEN + k * DIR_ENTRY_LEN;
                let b = payload.get(o..o + DIR_ENTRY_LEN).ok_or(Error::Truncated {
                    offset: o,
                    need: DIR_ENTRY_LEN,
                })?;
                let first = usize::from(u16::from_le_bytes([b[2], b[3]]));
                // Modern: record index; legacy: already a byte offset.
                let start = match format {
                    Format::Modern => first * RECORD_LEN,
                    Format::Legacy => first,
                };
                let event = Event(u32::from_le_bytes([b[4], b[5], b[6], b[7]]));
                parse_section(payload, format, start, b[0], b[1], event)
            })
            .collect::<Result<Vec<_>, Error>>()?;
        Ok(Self {
            format,
            vendor,
            amp_type: le16(payload, 4)?,
            variant: le16(payload, 6)?,
            amp_count: payload[8],
            slaves,
            sections,
        })
    }

    /// The first section bound to `event`, if any.
    #[must_use]
    pub fn section(&self, event: Event) -> Option<&Section> {
        self.sections.iter().find(|s| s.event == event)
    }

    /// All sections bound to `event`, in directory order.
    pub fn sections_for(&self, event: Event) -> impl Iterator<Item = &Section> {
        self.sections.iter().filter(move |s| s.event == event)
    }

    /// Lowers every section bound to `event` (in directory order) with this
    /// script's slaves; see [`Section::lower`].
    pub fn lowered(&self, event: Event) -> impl Iterator<Item = BusOp> + '_ {
        self.sections_for(event)
            .flat_map(move |s| s.lower(&self.slaves))
    }

    /// Distinct `(slave7, register)` pairs written by `events`, in
    /// first-write order, each with its `(event, value)` targets.
    #[must_use]
    pub fn writes(&self, events: &[Event]) -> Vec<RegTargets> {
        let mut rows: Vec<RegTargets> = Vec::new();
        for &event in events {
            for op in self.lowered(event) {
                let BusOp::Write { slave7, addr, data } = op else {
                    continue;
                };
                let target = (event, data);
                match rows
                    .iter_mut()
                    .find(|r| (r.slave7, r.addr) == (slave7, addr))
                {
                    Some(row) => row.targets.push(target),
                    None => rows.push(RegTargets {
                        slave7,
                        addr,
                        targets: vec![target],
                    }),
                }
            }
        }
        rows
    }

    /// Value of the first lowered write to `addr` on `slave7` in `event`.
    #[must_use]
    pub fn first_write(&self, event: Event, slave7: u16, addr: u32) -> Option<u32> {
        self.lowered(event).find_map(|op| match op {
            BusOp::Write {
                slave7: s,
                addr: a,
                data,
            } if (s, a) == (slave7, addr) => Some(data),
            _ => None,
        })
    }

    /// The amp chip described by [`Script::amp_type`], if known.
    #[must_use]
    pub fn chip(&self) -> Option<&'static AmpChip> {
        chip(self.amp_type)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rec(op: u32, reg: u32, val: u32, cond: u32) -> Vec<u8> {
        [op, reg, val, cond]
            .iter()
            .flat_map(|v| v.to_le_bytes())
            .collect()
    }

    /// Header + 2-entry dir (records 1.. start at index 2) + records.
    fn synthetic() -> Vec<u8> {
        let mut p = vec![0u8; HEADER_LEN];
        p[..2].copy_from_slice(&0x10ec_u16.to_le_bytes());
        p[4..6].copy_from_slice(&0x1316_u16.to_le_bytes());
        p[9] = 0x20;
        p[0xb] = 2;
        for (s8, rec_idx, ev) in [(0u8, 2u16, 0u32), (0x20, 6, 0x1002)] {
            p.push(s8);
            p.push(0);
            p.extend(rec_idx.to_le_bytes());
            p.extend(ev.to_le_bytes());
        }
        p.resize(32, 0);
        p.extend(rec(6 | 0x100, u32::from_le_bytes(*b"INIT"), 0, 0));
        p.extend(rec(1, 0xc001, 0x14, 0));
        p.extend(rec(3, 10, 0, 3));
        p.extend(rec(7, 0, 0, 0));
        p.extend(rec(6, u32::from_le_bytes(*b"C1R0"), 0, 0));
        p.extend(rec(0x80, 0x3719_3719, 0, 0));
        p.extend(rec(0x99, 1, 2, 0));
        p.extend(rec(7, 0, 0, 0));
        p
    }

    fn op(kind: OpKind, reg: u32, val: u32) -> Op {
        Op { kind, reg, val }
    }

    fn parse(p: &[u8]) -> Script {
        Script::parse(p).unwrap_or_else(|e| panic!("{e}"))
    }

    #[test]
    fn parses_synthetic() {
        let s = parse(&synthetic());
        assert_eq!(s.format, Format::Modern);
        assert_eq!(s.amp_type, 0x1316);
        assert_eq!(s.amp_count, 0);
        assert_eq!(s.slaves, [0x20]);
        assert_eq!(s.sections.len(), 2);
        let init = s.section(Event::INIT).unwrap_or_else(|| panic!("no INIT"));
        assert_eq!(init.tag, *b"INIT");
        assert_eq!(init.flags, 1);
        assert_eq!(init.dir_flags, 0);
        assert_eq!(init.slave8, None);
        assert_eq!(init.records.len(), 2);
        assert_eq!(init.records[0].op.to_string(), "W 0xc001=0x14");
        assert_eq!(init.records[1].op, op(OpKind::DelayMs, 10, 0));
        assert_eq!(init.records[1].op.ms(), Some(10));
        assert_eq!(init.records[0].op.ms(), None);
        assert_eq!(init.records[1].cond, 3);
        let r0 = s
            .section(Event::AMP_EXTRAINFO)
            .unwrap_or_else(|| panic!("no R0"));
        assert_eq!(r0.slave8, Some(0x20));
        assert_eq!(r0.records[0].op, op(OpKind::R0Limits, 0x3719_3719, 0));
        assert_eq!(r0.records[1].op, op(OpKind::Unknown(0x99), 1, 2));
        assert!(s.section(Event::PLAY).is_none());
        assert_eq!(s.sections_for(Event::INIT).count(), 1);
        assert_eq!(s.chip().map(|c| c.name), Some("RT1316"));
    }

    #[test]
    fn legacy_and_short() {
        assert!(matches!(
            Script::parse(b"AMPI\x05\x13rest"),
            Err(Error::Truncated { .. })
        ));
        assert!(matches!(
            Script::parse(&[0x10, 0xec]),
            Err(Error::Truncated { .. })
        ));
        let mut p = synthetic();
        p[0] = 0x11;
        assert!(matches!(Script::parse(&p), Err(Error::BadVendor(_))));
    }

    #[test]
    fn truncated_directory() {
        let p = synthetic();
        assert!(matches!(
            Script::parse(&p[..0x14]),
            Err(Error::Truncated { .. })
        ));
    }

    #[test]
    fn missing_end_and_header() {
        let p = synthetic();
        assert_eq!(
            Script::parse(&p[..p.len() - 16]),
            Err(Error::MissingEnd { offset: 6 * 16 })
        );
        let mut p = synthetic();
        p[0xc + 2] = 3; // INIT now points at a plain write record
        assert_eq!(
            Script::parse(&p),
            Err(Error::MissingSectionHeader { offset: 48, op: 1 })
        );
        let mut p = synthetic();
        p[0xc + 2] = 200; // far out of range
        assert!(matches!(Script::parse(&p), Err(Error::Truncated { .. })));
    }

    fn lrec(op: u16, a: u16, b: u16, cond: u16) -> Vec<u8> {
        [op, a, b, cond]
            .iter()
            .flat_map(|v| v.to_le_bytes())
            .collect()
    }

    fn tag_ab(t: [u8; 4]) -> (u16, u16) {
        (
            u16::from_le_bytes([t[0], t[1]]),
            u16::from_le_bytes([t[2], t[3]]),
        )
    }

    /// Legacy header, 2-entry dir, sections at byte offsets 0x20 and 0x48.
    fn legacy_synthetic() -> Vec<u8> {
        let mut p = b"AMPI".to_vec();
        p.extend([0x05, 0x13, 0x0b, 0x00, 1, 0x20, 0x22, 2]);
        for (s8, off, ev) in [(0x20u8, 0x20u16, 0u32), (0, 0x48, 0x1002)] {
            p.push(s8);
            p.push(0);
            p.extend(off.to_le_bytes());
            p.extend(ev.to_le_bytes());
        }
        p.resize(0x20, 0);
        let (a, b) = tag_ab(*b"INIT");
        p.extend(lrec(6, a, b, 0));
        p.extend(lrec(1, 0x1c2, 0xbeef, 0));
        p.extend(lrec(2, 0x5d, 0x95c2, 0));
        p.extend(lrec(3, 20, 0, 1));
        p.extend(lrec(7, 0x4e45, 0x4444, 0));
        assert_eq!(p.len(), 0x48);
        let (a, b) = tag_ab(*b"C1R0");
        p.extend(lrec(6 | 0x100, a, b, 0));
        p.extend(lrec(0x80, 0x7d19, 0x7d19, 0));
        p.extend(lrec(0x42, 1, 2, 0));
        p.extend(lrec(1, 1, 1, 0)); // after the abort: never reached
        p
    }

    #[test]
    fn parses_legacy_synthetic() {
        let s = parse(&legacy_synthetic());
        assert_eq!(s.format, Format::Legacy);
        assert_eq!(s.amp_type, 0x1305);
        assert_eq!(s.variant, 0x0b);
        assert_eq!(s.amp_count, 1);
        assert_eq!(s.slaves, [0x20, 0x22]);
        let init = s.section(Event::INIT).unwrap_or_else(|| panic!("no INIT"));
        assert_eq!(init.tag, *b"INIT");
        assert_eq!(init.slave8, Some(0x20));
        let ops: Vec<_> = init.records.iter().map(ToString::to_string).collect();
        // Register is truncated to 8 bits, value stays 16 bits.
        assert_eq!(
            ops,
            ["W 0xc2=0xbeef", "WI 0x5d=0x95c2", "DELAY 20ms cond=0x1"]
        );
        assert_eq!(init.records[2].cond, 1);
        let r0 = s
            .section(Event::AMP_EXTRAINFO)
            .unwrap_or_else(|| panic!("no R0"));
        assert_eq!((r0.tag, r0.flags, r0.slave8), (*b"C1R0", 1, None));
        assert_eq!(r0.records.len(), 2);
        assert_eq!(r0.records[0].op, op(OpKind::R0Limits, 0x7d19_7d19, 0));
        assert_eq!(r0.records[1].op.kind, OpKind::Unknown(0x42));
        assert_eq!(s.chip().map(|c| c.name), Some("RT1305"));
    }

    #[test]
    fn legacy_errors() {
        let p = legacy_synthetic();
        assert_eq!(
            Script::parse(&p[..0x40]),
            Err(Error::MissingEnd { offset: 0x20 })
        );
        let mut p = legacy_synthetic();
        p[0xc + 2] = 0x28; // INIT now points at a write record
        assert_eq!(
            Script::parse(&p),
            Err(Error::MissingSectionHeader {
                offset: 0x28,
                op: 1
            })
        );
    }

    #[test]
    fn event_names() {
        assert_eq!(Event::PROTECTION_ON.name(), Some("PROTECTION_ON"));
        assert_eq!(Event(0x77).name(), None);
        assert_eq!(Event(0x77).to_string(), "0x77");
        assert_eq!(Event::from_name("nope"), None);
        for &(e, n) in Event::NAMED {
            assert_eq!(e.name(), Some(n));
            assert_eq!(Event::from_name(n), Some(e));
            assert_eq!(Event::from_name(&n.to_ascii_lowercase()), Some(e));
        }
    }

    #[test]
    fn chips() {
        let c = chip(0x1316).unwrap_or_else(|| panic!("no RT1316"));
        assert_eq!((c.addr_bytes, c.data_bytes), (4, 1));
        assert_eq!(
            c.scan
                .map(|s| (s.id.vendor_reg, s.id.device_reg, s.slaves7)),
            Some((0xc170, Some(0xc172), (0x10, 0x13)))
        );
        assert_eq!(c.power_reg, Some(0xc09c));
        assert_eq!(c.gain_regs, [0xc012, 0xc013]);
        let c = chip(0x1318).unwrap_or_else(|| panic!("no RT1318"));
        assert_eq!((c.scan, c.power_reg, c.gain_regs), (None, None, &[][..]));
        let c = chip(0x1305).unwrap_or_else(|| panic!("no RT1305"));
        assert_eq!((c.addr_bytes, c.data_bytes), (1, 2));
        assert!(chip(0x1308).is_none());
    }

    fn section_of(records: &[Record], slave8: Option<u8>) -> Section {
        Section {
            event: Event::INIT,
            tag: *b"INIT",
            flags: 0,
            dir_flags: 0,
            slave8,
            records: records.to_vec(),
        }
    }

    fn w(slave7: u16, addr: u32, data: u32) -> BusOp {
        BusOp::Write { slave7, addr, data }
    }

    #[test]
    fn lowering() {
        let rec = |kind, reg, val, cond| Record {
            op: op(kind, reg, val),
            cond,
        };
        let recs = [
            rec(OpKind::Write, 0xc001, 0x14, 0),
            rec(OpKind::IndirectWrite, 0x5d, 0x95c2, 0),
            rec(OpKind::DelayMs, 10, 0, 0),
            rec(OpKind::ReadLog(0xc), 1, 2, 0),
            rec(OpKind::Write, 3, 4, 1),
            rec(OpKind::R0Limits, 0x3719_3719, 0, 0),
        ];
        // All script slaves.
        let sec = section_of(&recs, None);
        let ops: Vec<_> = sec.lower(&[0x20, 0x22]).collect();
        assert_eq!(
            ops,
            [
                w(0x10, 0xc001, 0x14),
                w(0x11, 0xc001, 0x14),
                w(0x10, 0x6a, 0x5d),
                w(0x10, 0x6c, 0x95c2),
                w(0x11, 0x6a, 0x5d),
                w(0x11, 0x6c, 0x95c2),
                BusOp::DelayMs(10),
                BusOp::Unsupported(recs[3].op),
                BusOp::Unsupported(recs[4].op),
                BusOp::Unsupported(recs[5].op),
            ]
        );
        // Section-pinned slave ignores the script's list.
        let sec = section_of(&recs[..1], Some(0x22));
        assert_eq!(
            sec.lower(&[0x20]).collect::<Vec<_>>(),
            [w(0x11, 0xc001, 0x14)]
        );
    }

    #[test]
    fn lowers_parsed_legacy() {
        let s = parse(&legacy_synthetic());
        let init = s.section(Event::INIT).unwrap_or_else(|| panic!("no INIT"));
        let ops: Vec<_> = init.lower(&s.slaves).collect();
        assert_eq!(ops.len(), 4);
        assert_eq!(ops[0], w(0x10, 0xc2, 0xbeef));
        assert!(matches!(ops[3], BusOp::Unsupported(_)));
    }

    fn script_with(sections: Vec<Section>, slaves: Vec<u8>) -> Script {
        Script {
            format: Format::Modern,
            vendor: VENDOR_REALTEK,
            amp_type: 0x1316,
            variant: 0,
            amp_count: 2,
            slaves,
            sections,
        }
    }

    fn sec_ev(event: Event, slave8: Option<u8>, writes: &[(u32, u32)]) -> Section {
        let recs: Vec<_> = writes
            .iter()
            .map(|&(reg, val)| Record {
                op: op(OpKind::Write, reg, val),
                cond: 0,
            })
            .collect();
        Section {
            event,
            ..section_of(&recs, slave8)
        }
    }

    fn two_event_script() -> Script {
        script_with(
            vec![
                sec_ev(Event::INIT, None, &[(0x10, 1), (0x20, 2)]),
                sec_ev(Event::INIT, Some(0x22), &[(0x30, 3)]),
                sec_ev(Event::POWERON, None, &[(0x20, 9), (0x10, 8), (0x10, 7)]),
                sec_ev(Event::PLAY, None, &[(0x40, 4)]),
            ],
            vec![0x20, 0x22],
        )
    }

    #[test]
    fn script_lowered() {
        let s = two_event_script();
        let ops: Vec<_> = s.lowered(Event::INIT).collect();
        assert_eq!(
            ops,
            [
                w(0x10, 0x10, 1),
                w(0x11, 0x10, 1),
                w(0x10, 0x20, 2),
                w(0x11, 0x20, 2),
                w(0x11, 0x30, 3),
            ]
        );
        assert_eq!(s.lowered(Event::STOP).count(), 0);
    }

    #[test]
    fn script_writes() {
        let s = two_event_script();
        let rows = s.writes(&[Event::INIT, Event::POWERON]);
        let keys: Vec<_> = rows.iter().map(|r| (r.slave7, r.addr)).collect();
        assert_eq!(
            keys,
            [
                (0x10, 0x10),
                (0x11, 0x10),
                (0x10, 0x20),
                (0x11, 0x20),
                (0x11, 0x30)
            ]
        );
        assert_eq!(
            rows[0].targets,
            [(Event::INIT, 1), (Event::POWERON, 8), (Event::POWERON, 7)]
        );
        assert_eq!(
            rows[1].targets,
            [(Event::INIT, 1), (Event::POWERON, 8), (Event::POWERON, 7)]
        );
        assert_eq!(rows[2].targets, [(Event::INIT, 2), (Event::POWERON, 9)]);
        assert_eq!(rows[4].targets, [(Event::INIT, 3)]);
        assert!(s.writes(&[Event::STOP]).is_empty());
    }

    #[test]
    fn script_first_write() {
        let s = two_event_script();
        assert_eq!(s.first_write(Event::POWERON, 0x10, 0x10), Some(8));
        assert_eq!(s.first_write(Event::POWERON, 0x11, 0x20), Some(9));
        assert_eq!(s.first_write(Event::INIT, 0x10, 0x30), None);
        assert_eq!(s.first_write(Event::INIT, 0x11, 0x30), Some(3));
        assert_eq!(s.first_write(Event::STOP, 0x10, 0x10), None);
    }

    #[test]
    fn serde_numeric_events() {
        let json = |r: serde_json::Result<String>| r.unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(json(serde_json::to_string(&Event::INIT_POST)), "7");
        assert_eq!(
            json(serde_json::to_string(&w(0x10, 0xc001, 0x14))),
            r#"{"Write":{"slave7":16,"addr":49153,"data":20}}"#
        );
    }

    #[test]
    fn event_names_and_sources() {
        assert_eq!(Event(0x1002).name(), Some("AMP_EXTRAINFO"));
        assert_eq!(Event::from_name("advance_mode_192k"), Some(Event(0x1006)));
        assert_eq!(Event(0x1023).to_string(), "ROTATE_MODE_270");
        let adv = Event::ADVANCE_MODE.sources();
        assert!(adv.contains(Sources::DEBUG_STRING) && adv.contains(Sources::WIN_TRACE));
        assert!(Event(0x4242).sources().is_empty());
        assert!(OpKind::Write.sources().contains(Sources::WIN_TRACE));
        assert!(!OpKind::CodecGpio.sources().upstreamable());
    }
}
