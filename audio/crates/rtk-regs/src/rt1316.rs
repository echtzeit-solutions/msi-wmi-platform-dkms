//! RT1316 smart amplifier, reached over the ALC274's I2C master (7-bit slave 0x10).
//!
//! Byte-wide registers with 4-byte addresses; the bridge carries 1-byte data except for the
//! big-endian ID words (`0xc170`, `0xc172`, read with 2-byte data). Upstream Linux knows the
//! chip only as a `SoundWire` part (`rt1316-sdw.c`, magic "blind writes", no field names), so
//! names here come from sibling drivers, vendor strings, vendor tuning data or our own
//! measurements, as tagged.
//!
//! Event sequences (`INIT`, `POWERON`, `BASIC_MODE`/`ADVANCE_MODE`, ...) live in the vendor tuning data and
//! are decoded by the `rtkampi` crate; this module describes the registers they touch.

use crate::s::{B, I, M, N, T, U, V, X};
use crate::{Access, RegDef, ValueDef, field, field_v, val};

pub mod seq;

/// 7-bit I2C slave address on MS-16V5 (Windows scans 0x10..=0x13; dual-amp SKUs add 0x12).
pub const SLAVE7: u8 = 0x10;

/// Register addresses with confirmed or named meaning.
pub mod addr {
    /// Written 0x01 first in every vendor INIT; reads 0. Reset or bus-mode register.
    pub const RESET: u32 = 0x0000;
    /// Soft reset (write 0x02); upstream `rt1316_io_init`.
    pub const SW_RESET: u32 = 0xc000;
    /// Clock source select (RT1318 `CLK1` layout).
    pub const CLK1: u32 = 0xc001;
    /// Clock-enable bits; bit 3 is set by `PROTECTION_ON`.
    pub const CLK_EN2: u32 = 0xc00b;
    /// DAC volume change mode (immediate / zero cross / soft ramp).
    pub const DAC_VOL_CTL: u32 = 0xc010;
    /// Left DAC gain code, 0.375 dB per step.
    pub const DAC_GAIN_L: u32 = 0xc012;
    /// Right DAC gain code.
    pub const DAC_GAIN_R: u32 = 0xc013;
    /// Interface/slot config, part 1 (I2S RX side).
    pub const DAI_CTRL1: u32 = 0xc090;
    /// Interface config part 2; bit 4 enables the V/I sense output.
    pub const IV_TX_CTRL: u32 = 0xc091;
    /// Power control on write, power/signal status on read.
    pub const PWR_CTRL: u32 = 0xc09c;
    /// Power-good flags (bits 2:0).
    pub const PWR_STATUS: u32 = 0xc09d;
    /// Vendor ID word, big-endian (`0x10ec`).
    pub const VENDOR_ID: u32 = 0xc170;
    /// Device ID word, big-endian (`0x1316`).
    pub const DEVICE_ID: u32 = 0xc172;
    /// Chip revision.
    pub const VERSION_ID: u32 = 0xc174;
    /// I/V sense mixer: four inverted path switches.
    pub const IV_MIX: u32 = 0xc605;
    /// Protection control (vendor `PROTECTION_ON`/`OFF` and upstream write 0x05).
    pub const PROT_EN: u32 = 0xc60e;
    /// I-tag slots of the sense stream (SDW-region register, live default 0x01).
    pub const IV_TAG_I: u32 = 0x3004;
    /// V-tag slots of the sense stream (live default 0x23).
    pub const IV_TAG_V: u32 = 0x3005;
}

/// Power control write values (`PWR_CTRL`). Never read-modify-write this register: reads return
/// status, not the written bits.
pub mod pwr {
    /// Amplifier on (vendor POWERON, INIT).
    pub const ON: u8 = 0x71;
    /// Amplifier off (vendor POWEROFF).
    pub const OFF: u8 = 0x70;
    /// Read: amplifier powered (bit 0; reads 0x61/0x71 on, 0x00 off).
    pub const ST_ON: u8 = 0x01;
    /// Read: bits 6:5 set while powered.
    pub const ST_ACTIVE: u8 = 0x60;
    /// Read: bit 4 set while a non-zero signal plays (0x71 tone vs 0x61 digital silence).
    pub const ST_SIGNAL: u8 = 0x10;
}

/// `IV_TX_CTRL` bits.
pub mod iv_tx {
    /// Sense output enable: 0 keeps the I/V samples at zero (firmware leaves 0x01).
    pub const SENSE_EN: u8 = 0x10;
}

/// `IV_MIX` switches; each bit set means the path is **off** (inverted switch).
pub mod iv_mix {
    pub const I_RIGHT_OFF: u8 = 1 << 0;
    pub const V_RIGHT_OFF: u8 = 1 << 1;
    pub const I_LEFT_OFF: u8 = 1 << 2;
    pub const V_LEFT_OFF: u8 = 1 << 3;
    /// All four sense paths on, as vendor INIT writes it.
    pub const ALL_ON_INIT: u8 = 0xf0;
}

/// DAC volume change mode, `DAC_VOL_CTL[7:6]`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum DacVolMode {
    Immediate = 0,
    ZeroCross = 1,
    ZeroCrossSoftRamp = 2,
}

/// Speaker-protection pilot frequency: the tone the amp adds itself with `CLK_EN2` (c00b) bit 3,
/// and the one the Windows APO (`SEP`) measures R0 at; 48 kHz / 2730.67, i.e. 3 cycles per
/// 8192 samples.
pub const PILOT_HZ: f64 = 17.578_125;

/// DAC gain step in dB per code (`DAC_GAIN_L/R`), measured.
pub const DAC_GAIN_STEP_DB: f32 = 0.375;

/// Gain difference in dB between two `DAC_GAIN` codes (relative scale is measured; the
/// absolute 0 dB point is not).
#[must_use]
pub fn gain_delta_db(from: u8, to: u8) -> f32 {
    (f32::from(to) - f32::from(from)) * DAC_GAIN_STEP_DB
}

#[rustfmt::skip]
const CLK_DIV: &[ValueDef] = &[val(0, "/1", B), val(1, "/2", B), val(2, "/4", B), val(3, "/8", B)];

#[rustfmt::skip]
const ON_OFF_INV: &[ValueDef] = &[val(0, "on", U.with(M)), val(1, "off", U)];

/// The register table.
#[rustfmt::skip]
pub static REGS: &[RegDef] = &[
    RegDef {
        addr: addr::RESET,
        name: "RESET",
        access: Access::WriteOnly,
        width: 8,
        doc: "First write of every vendor INIT (0x01, all 271 SKU INITs). Reads 0. Reset or I2C-mode select; not in upstream tables.",
        seen: &[("vendor INIT", 0x01), ("cold read", 0x00)],
        fields: &[field("bit0", 0, 0, V, "written 1")],
        src: V.with(T),
        evidence: "RT1316-REGISTERS §1",
    },
    RegDef {
        addr: 0x2232,
        name: "SDW_2232",
        access: Access::Unknown,
        width: 8,
        doc: "SoundWire IP register; upstream writes 0x80 in its \"for IV sense\" group. SDW-only: live 0x00 while I2S V/I works. Meaning unknown.",
        seen: &[("live", 0x00), ("upstream sdw", 0x80)],
        fields: &[],
        src: U.with(M),
        evidence: "RT1316-REGISTERS §2 (rt1316-sdw.c:124), regmap/static/RT1316-PROPOSED-REGDEFS.tsv",
    },
    RegDef {
        addr: 0x2f0a,
        name: "SDW_2F0A",
        access: Access::Unknown,
        width: 8,
        doc: "SoundWire IP register, upstream readable; upstream writes 0x00. Meaning unknown.",
        seen: &[("live", 0x01), ("upstream sdw", 0x00)],
        fields: &[],
        src: U,
        evidence: "RT1316-REGISTERS §2 (rt1316-sdw.c:90,147), regmap/static/RT1316-PROPOSED-REGDEFS.tsv",
    },
    RegDef {
        addr: 0x2f36,
        name: "SDW_2F36",
        access: Access::Unknown,
        width: 8,
        doc: "SoundWire IP register, upstream readable; upstream writes 0x8e. Meaning unknown.",
        seen: &[("live", 0x8e), ("upstream sdw", 0x8e)],
        fields: &[],
        src: U,
        evidence: "RT1316-REGISTERS §2 (rt1316-sdw.c:93,148), regmap/static/RT1316-PROPOSED-REGDEFS.tsv",
    },
    RegDef {
        addr: 0x2f55,
        name: "SDW_2F55",
        access: Access::Unknown,
        width: 8,
        doc: "SoundWire IP register; upstream writes 0x03 (rt1017 0x02, rt1318 0x22). Meaning unknown.",
        seen: &[("live", 0x00), ("upstream sdw", 0x03)],
        fields: &[],
        src: U.with(B),
        evidence: "RT1316-REGISTERS §2 (rt1316-sdw.c:117; rt1017-sdca-sdw.c:130; rt1318-sdw.c:159), regmap/static/RT1316-PROPOSED-REGDEFS.tsv",
    },
    RegDef {
        addr: addr::IV_TAG_I,
        name: "IV_TAG_I",
        access: Access::ReadWrite,
        width: 8,
        doc: "Tag numbers stamped into the sense samples' low bits. Live 0x01 matches the measured stream (I left = 0, I right = 1). Upstream names it \"Left V/I Tag\" (SDW blind write 0xa0), which does not fit the I2S data. Never written on this machine, so whether it drives the I2S tags is untested. The SoundWire-region registers (0x2f00-0x2f60, 0x3000-0x3220, 0xd000-0xd004) read over I2C and do not change between idle and playback (2026-10-13), so they hold configuration, not status.",
        seen: &[("live", 0x01), ("upstream sdw", 0xa0)],
        fields: &[
            field("TAG_EN", 7, 7, U.with(I), "set by the SoundWire path; probably tag insertion enable there"),
            field("I_LEFT_TAG", 6, 4, U.with(M), "3-bit tag; measured tag 0 = I left"),
            field("I_RIGHT_TAG", 2, 0, U.with(M), "3-bit tag; measured tag 1 = I right"),
        ],
        src: U.with(M).with(I),
        evidence: "RT1316-REGISTERS §2, VI-SENSE §10.1",
    },
    RegDef {
        addr: addr::IV_TAG_V,
        name: "IV_TAG_V",
        access: Access::ReadWrite,
        width: 8,
        doc: "As IV_TAG_I for the voltage samples. Live 0x23: V left = 2, V right = 3, as measured.",
        seen: &[("live", 0x23), ("upstream sdw", 0xb1)],
        fields: &[
            field("TAG_EN", 7, 7, U.with(I), "see IV_TAG_I"),
            field("V_LEFT_TAG", 6, 4, U.with(M), "measured tag 2 = V left"),
            field("V_RIGHT_TAG", 2, 0, U.with(M), "measured tag 3 = V right"),
        ],
        src: U.with(M).with(I),
        evidence: "RT1316-REGISTERS §2, VI-SENSE §10.1",
    },
    RegDef {
        addr: 0x3101,
        name: "SDW_3101",
        access: Access::Unknown,
        width: 8,
        doc: "SoundWire IP register; upstream writes 0x00 in its \"for IV sense\" group. Meaning unknown.",
        seen: &[("live", 0x00), ("upstream sdw", 0x00)],
        fields: &[],
        src: U,
        evidence: "RT1316-REGISTERS §2 (rt1316-sdw.c:129), regmap/static/RT1316-PROPOSED-REGDEFS.tsv",
    },
    RegDef {
        addr: 0x3202,
        name: "SDW_3202",
        access: Access::Unknown,
        width: 8,
        doc: "SoundWire IP register; upstream writes 0x02 (rt1318 default 0x00). Meaning unknown.",
        seen: &[("live", 0x00), ("upstream sdw", 0x02)],
        fields: &[],
        src: U.with(B),
        evidence: "RT1316-REGISTERS §2 (rt1316-sdw.c:119; rt1318-sdw.c:166), regmap/static/RT1316-PROPOSED-REGDEFS.tsv",
    },
    RegDef {
        addr: 0x3206,
        name: "SDW_3206",
        access: Access::Unknown,
        width: 8,
        doc: "SoundWire data-port register (inside the 0x3203-0x320e block); upstream default 0x00, upstream writes 0x80, rt1017 the same. Meaning unknown.",
        seen: &[("live", 0x00), ("upstream default", 0x00), ("upstream sdw", 0x80)],
        fields: &[],
        src: U.with(B),
        evidence: "RT1316-REGISTERS §2 (rt1316-sdw.c:24,94; rt1017-sdca-sdw.c:131), regmap/static/RT1316-PROPOSED-REGDEFS.tsv",
    },
    RegDef {
        addr: 0x3211,
        name: "SDW_3211",
        access: Access::Unknown,
        width: 8,
        doc: "SoundWire IP register; upstream writes 0x0b. Meaning unknown.",
        seen: &[("live", 0x09), ("upstream sdw", 0x0b)],
        fields: &[],
        src: U,
        evidence: "RT1316-REGISTERS §2 (rt1316-sdw.c:95), regmap/static/RT1316-PROPOSED-REGDEFS.tsv",
    },
    RegDef {
        addr: 0x3216,
        name: "SDW_3216",
        access: Access::Unknown,
        width: 8,
        doc: "SoundWire IP register; upstream writes 0x06. Meaning unknown.",
        seen: &[("live", 0x0a), ("upstream sdw", 0x06)],
        fields: &[],
        src: U,
        evidence: "RT1316-REGISTERS §2 (rt1316-sdw.c:96), regmap/static/RT1316-PROPOSED-REGDEFS.tsv",
    },
    RegDef {
        addr: 0x3217,
        name: "SDW_3217",
        access: Access::Unknown,
        width: 8,
        doc: "SoundWire IP register; upstream writes 0xb5. Meaning unknown.",
        seen: &[("live", 0x55), ("upstream sdw", 0xb5)],
        fields: &[],
        src: U,
        evidence: "RT1316-REGISTERS §2 (rt1316-sdw.c:118), regmap/static/RT1316-PROPOSED-REGDEFS.tsv",
    },
    RegDef {
        addr: addr::SW_RESET,
        name: "SW_RESET",
        access: Access::WriteOnly,
        width: 8,
        doc: "Soft reset: write 0x02 (upstream rt1316_io_init, rt1017 the same). Not used by the vendor driver.",
        seen: &[("live", 0x00)],
        fields: &[field("SOFT_RESET", 1, 1, U, "write 1 to reset")],
        src: U.with(B),
        evidence: "RT1316-REGISTERS §3",
    },
    RegDef {
        addr: addr::CLK1,
        name: "CLK1",
        access: Access::ReadWrite,
        width: 8,
        doc: "Clock sources. Field layout and encodings from RT1318 CLK1, unverified for RT1316: under them the I2S value 0x14 reads as PLL input BCLK1, SYSCLK MCLK (this board has no amp MCLK, so the encoding probably differs). Upstream SoundWire writes 0x45.",
        seen: &[("vendor INIT (all SKUs)", 0x14), ("upstream sdw", 0x45)],
        fields: &[
            field_v("PLL_IN", 6, 4, B, "PLL input", &[
                val(0, "BCLK0", B), val(1, "BCLK1", B), val(2, "RC", B), val(3, "MCLK", B),
                val(4, "SDW1", B), val(5, "SDW2", B), val(6, "SDW3", B), val(7, "SDW4", B),
            ]),
            field_v("SYSCLK", 2, 0, B, "system clock", &[
                val(0, "BCLK", B), val(1, "SDW", B), val(2, "PLL2F", B), val(3, "PLL2B", B),
                val(4, "MCLK", B), val(5, "RC1", B), val(6, "RC2", B), val(7, "RC3", B),
            ]),
        ],
        src: B.with(V),
        evidence: "RT1316-REGISTERS §3 (rt1318.h)",
    },
    RegDef {
        addr: 0xc002,
        name: "CLK_C002",
        access: Access::Unknown,
        width: 8,
        doc: "In the clock block; upstream default 0x00. Never written by the vendor driver; not covered by the bit experiments. Meaning unknown.",
        seen: &[("live", 0x00), ("upstream default", 0x00)],
        fields: &[],
        src: U,
        evidence: "RT1316-REGISTERS §3 (rt1316-sdw.c:26), regmap/static/RT1316-PROPOSED-REGDEFS.tsv",
    },
    RegDef {
        addr: 0xc003,
        name: "CLK2",
        access: Access::ReadWrite,
        width: 8,
        doc: "Dividers (RT1318 CLK2 layout).",
        seen: &[("vendor INIT", 0x00)],
        fields: &[
            field_v("DIV_AP", 5, 4, B, "audio processing clock divider", CLK_DIV),
            field_v("DIV_DAMOD", 1, 0, B, "DA modulator clock divider", CLK_DIV),
        ],
        src: B.with(V),
        evidence: "RT1316-REGISTERS §3",
    },
    RegDef {
        addr: 0xc004,
        name: "CLK3",
        access: Access::ReadWrite,
        width: 8,
        doc: "AD stereo filter dividers (RT1318 CLK3 layout).",
        seen: &[("vendor INIT", 0x11)],
        fields: &[
            field("AD_STO1_DIV", 6, 4, B, "log2 of the divider"),
            field("AD_STO2_DIV", 2, 0, B, "log2 of the divider"),
        ],
        src: B.with(V),
        evidence: "RT1316-REGISTERS §3",
    },
    RegDef {
        addr: 0xc005,
        name: "CLK4",
        access: Access::ReadWrite,
        width: 8,
        doc: "Vendor INIT 0x00. RT1318 CLK4: AD analog stereo dividers. Not flipped.",
        seen: &[("vendor INIT", 0x00)],
        fields: &[],
        src: V.with(B),
        evidence: "RT1316-REGISTERS §3",
    },
    RegDef {
        addr: 0xc006,
        name: "CLK5",
        access: Access::ReadWrite,
        width: 8,
        doc: "Vendor INIT 0x00. RT1318 CLK5: FIFO in/out dividers. Not flipped.",
        seen: &[("vendor INIT", 0x00)],
        fields: &[],
        src: V.with(B),
        evidence: "RT1316-REGISTERS §3",
    },
    RegDef {
        addr: 0xc007,
        name: "CLK6",
        access: Access::ReadWrite,
        width: 8,
        doc: "Sense ADC / decimation clock dividers (RT1318 CLK6). 0x11 on single-amp SKUs, 0x22 on dual-amp SKUs. Measured: changing the fields scales the apparent frequency of the sensed stimulus (a 1 kHz tone shows at 4/8/1.5/6 kHz for MODE_HI 1/2/3/4; at 500 Hz with bit 4 clear), i.e. the sense sampling clock changes, not a gain. Values other than the vendor ones corrupt the sense data.",
        seen: &[("vendor INIT 1 amp", 0x11), ("vendor INIT 2 amps", 0x22)],
        fields: &[
            field_v("DIV_HI", 7, 5, M.with(B), "divider; 0 = vendor setting", &[
                val(0, "normal", M), val(1, "V at 4x frequency, I corrupt", M), val(2, "V at 8x, I corrupt", M),
                val(3, "V at 1.5x, I corrupt", M), val(4, "V at 6x, I corrupt", M), val(5, "V/I corrupt", M),
                val(6, "V lost", M), val(7, "all sense output zero", M),
            ]),
            field("DIV_EN", 4, 4, M, "clear: I at 0.5x frequency, V lost"),
            field_v("DIV_LO", 3, 1, M.with(B), "divider; 0 and 6 give clean V", &[
                val(0, "normal", M), val(1, "V corrupt (low-frequency garbage)", M), val(2, "V corrupt", M),
                val(3, "V corrupt", M), val(4, "V corrupt", M), val(5, "V corrupt", M), val(6, "normal", M), val(7, "V lost", M),
            ]),
            field("B0", 0, 0, M, "no visible effect when cleared"),
        ],
        src: M.with(B).with(V).with(U),
        evidence: "RT1316-REGISTERS §3, bit-flip experiment 2026-10-13 (results.jsonl, results-round2.jsonl; spectral peaks)",
    },
    RegDef {
        addr: 0xc008,
        name: "CLK7",
        access: Access::ReadWrite,
        width: 8,
        doc: "Sense filter clock ratios (RT1318 CLK7), one nibble per quantity: 0x11 single amp, 0x22 dual amp. Codes 1, 2, 3 give clean data; every other code turns that quantity into broadband garbage (peaks near 10 kHz), with no clean level change, so these are clock/divider ratios, not a range select.",
        seen: &[("vendor INIT 1 amp", 0x11), ("vendor INIT 2 amps", 0x22)],
        fields: &[
            field_v("I_DIV", 7, 4, M.with(B), "I sense filter clock ratio", &[
                val(1, "normal", M.with(V)), val(2, "normal", M.with(V)), val(3, "normal", M),
            ]),
            field_v("V_DIV", 3, 0, M.with(B), "V sense filter clock ratio", &[
                val(1, "normal", M.with(V)), val(2, "normal", M.with(V)), val(3, "normal", M),
            ]),
        ],
        src: M.with(B).with(V).with(U),
        evidence: "RT1316-REGISTERS §3, bit-flip experiment 2026-10-13 (spectral peaks of results-round2 captures)",
    },
    RegDef {
        addr: 0xc009,
        name: "CLK8",
        access: Access::ReadWrite,
        width: 8,
        doc: "Vendor INIT 0x00; upstream writes it in its \"for IV sense\" group. Not flipped.",
        seen: &[("vendor INIT", 0x00)],
        fields: &[],
        src: V.with(U),
        evidence: "RT1316-REGISTERS §3",
    },
    RegDef {
        addr: 0xc00a,
        name: "CLK_EN1",
        access: Access::ReadWrite,
        width: 8,
        doc: "Block clock / path enables (vendor INIT 0xd8). Measured by clearing single bits during playback: bits 7 and 4 stop the playback path (amp reports silence), bits 6 and 3 stop only the sense output; bit 5 has no effect; bits 2:0 are read-only.",
        seen: &[("vendor INIT", 0xd8), ("live", 0xd8)],
        fields: &[
            field("PLAY_EN7", 7, 7, M, "clear: no audio reaches the amp, sense zero"),
            field("SENSE_EN6", 6, 6, M, "clear: sense output zero, playback continues"),
            field("B5", 5, 5, M, "no visible effect"),
            field("PLAY_EN4", 4, 4, M, "clear: no audio reaches the amp, sense zero"),
            field("SENSE_EN3", 3, 3, M, "clear: sense output zero, playback continues"),
            field("RO", 2, 0, M, "read-only, reads 0"),
        ],
        src: M.with(V),
        evidence: "RT1316-REGISTERS §3, bit-flip experiment 2026-10-13 (results-rx.jsonl)",
    },
    RegDef {
        addr: addr::CLK_EN2,
        name: "CLK_EN2",
        access: Access::ReadWrite,
        width: 8,
        doc: "Clock enables. Firmware leaves 0xa7, vendor INIT writes 0xb7, PROTECTION_ON/OFF write 0xbf (identical bytes in both events). Bit 4 is not needed for V/I (data with 0xa7, c091 A/B run). Setting bit 3 and/or 4 during a -30 dBFS tone changed nothing observable; with bit 3 set (0xbf, vendor PROTECTION_ON) a 1 kHz tone stepped up to -3 dBFS stayed within 0.1 dB of the bit-clear run. The protection it enables evidently acts on temperature/excursion conditions, not on level alone.",
        seen: &[("firmware", 0xa7), ("vendor INIT", 0xb7), ("vendor PRON/PROF", 0xbf), ("upstream sdw", 0x30)],
        fields: &[
            field("EN7", 7, 7, V, "set in every observed value"),
            field("EN5", 5, 5, V, "set in every observed value"),
            field("EN4", 4, 4, V.with(M), "set by INIT; reads back; V/I works without it"),
            field("EN_PROT", 3, 3, V.with(M).with(I), "set by PROTECTION_ON; reads back; probably clocks the on-chip protection block"),
            field("EN2_0", 2, 0, V, "all set in every observed value"),
        ],
        src: V.with(M).with(T),
        evidence: "RT1316-REGISTERS §3, VI-SENSE §10",
    },
    RegDef {
        addr: 0xc00c,
        name: "CLK_C00C",
        access: Access::Unknown,
        width: 8,
        doc: "In the clock-enable range; upstream default 0x00. Untested; meaning unknown.",
        seen: &[("live", 0x00), ("upstream default", 0x00)],
        fields: &[],
        src: U,
        evidence: "RT1316-REGISTERS §3 (rt1316-sdw.c:36), regmap/static/RT1316-PROPOSED-REGDEFS.tsv",
    },
    RegDef {
        addr: 0xc00d,
        name: "CLK_C00D",
        access: Access::Unknown,
        width: 8,
        doc: "In the clock-enable range; upstream default 0x00. Untested; meaning unknown.",
        seen: &[("live", 0x00), ("upstream default", 0x00)],
        fields: &[],
        src: U,
        evidence: "RT1316-REGISTERS §3 (rt1316-sdw.c:37), regmap/static/RT1316-PROPOSED-REGDEFS.tsv",
    },
    RegDef {
        addr: 0xc00e,
        name: "CLK_C00E",
        access: Access::Unknown,
        width: 8,
        doc: "In the clock-enable range; upstream default 0x00. Untested; meaning unknown.",
        seen: &[("live", 0x00), ("upstream default", 0x00)],
        fields: &[],
        src: U,
        evidence: "RT1316-REGISTERS §3 (rt1316-sdw.c:38), regmap/static/RT1316-PROPOSED-REGDEFS.tsv",
    },
    RegDef {
        addr: 0xc00f,
        name: "CLK_EN6",
        access: Access::ReadWrite,
        width: 8,
        doc: "More block enables (vendor INIT 0xf7; upstream SoundWire writes 0x01). Measured: bits 5 and 0 clear stop the playback path; bit 4 clear stops the sense output; bit 7 clear removes V and replaces I with a ~7.9 kHz internal signal; bits 6, 2, 1 have no visible effect; bit 3 is read-only.",
        seen: &[("vendor INIT", 0xf7)],
        fields: &[
            field("V_SENSE_EN", 7, 7, M, "clear: V lost, I replaced by a ~7.9 kHz signal"),
            field("B6", 6, 6, M, "no visible effect"),
            field("PLAY_EN5", 5, 5, M, "clear: no audio reaches the amp, sense zero"),
            field("SENSE_EN4", 4, 4, M, "clear: sense output zero, playback continues"),
            field("RO3", 3, 3, M, "read-only, reads 0"),
            field("B2_1", 2, 1, M, "no visible effect"),
            field("PLAY_EN0", 0, 0, M, "clear: no audio reaches the amp, sense zero"),
        ],
        src: M.with(V),
        evidence: "RT1316-REGISTERS §3, bit-flip experiment 2026-10-13 (results-rx.jsonl)",
    },
    RegDef {
        addr: addr::DAC_VOL_CTL,
        name: "DAC_VOL_CTL",
        access: Access::ReadWrite,
        width: 8,
        doc: "How gain changes take effect. Upstream \"DAC Output Vol Control\" enum, our \"RT1316 DAC Volume Ramp\". Not written on MS-16V5 (0xa5 default); 123 other SKUs write 0x65.",
        seen: &[("default", 0xa5), ("other SKUs", 0x65)],
        fields: &[
            field_v("MODE", 7, 6, U, "", &[
                val(0, "immediately", U), val(1, "zero crossing", U), val(2, "zero crossing + soft ramp", U),
            ]),
            field("RATE", 5, 0, N, "0x25 on every observed value; ramp rate?"),
        ],
        src: U.with(V),
        evidence: "RT1316-REGISTERS §4",
    },
    RegDef {
        addr: 0xc011,
        name: "DAC_C011",
        access: Access::Unknown,
        width: 8,
        doc: "Upstream default 0x00; upstream writes 0x00 in its \"for IV sense\" group. Untested; meaning unknown.",
        seen: &[("live", 0x00), ("upstream default", 0x00), ("upstream sdw", 0x00)],
        fields: &[],
        src: U,
        evidence: "RT1316-REGISTERS §4 (rt1316-sdw.c:41,126), regmap/static/RT1316-PROPOSED-REGDEFS.tsv",
    },
    RegDef {
        addr: addr::DAC_GAIN_L,
        name: "DAC_GAIN_L",
        access: Access::ReadWrite,
        width: 8,
        doc: "Left digital gain code, 0.375 dB/step (Basic 0xef, Advance 0xf7 = +3 dB, chip default 0xff), confirmed on the speaker voltage via V sense: codes 239 -> 216 -> 192 give -8.6 / -17.6 dB. Only scales the output; does not gate V/I. The kernel interlock caps it at the Basic code.",
        seen: &[("default", 0xff), ("vendor BASIC", 0xef), ("vendor ADVANCE", 0xf7)],
        fields: &[field("GAIN", 7, 0, M.with(V), "code; dB = code * 0.375 + offset (offset unmeasured)")],
        src: M.with(V).with(T),
        evidence: "RT1316-REGISTERS §4, VI-SENSE §10",
    },
    RegDef {
        addr: addr::DAC_GAIN_R,
        name: "DAC_GAIN_R",
        access: Access::ReadWrite,
        width: 8,
        doc: "Right digital gain code, as DAC_GAIN_L.",
        seen: &[("default", 0xff), ("vendor BASIC", 0xef), ("vendor ADVANCE", 0xf7)],
        fields: &[field("GAIN", 7, 0, M.with(V), "code")],
        src: M.with(V).with(T),
        evidence: "RT1316-REGISTERS §4",
    },
    RegDef {
        addr: 0xc020,
        name: "I_SENSE_CFG",
        access: Access::ReadWrite,
        width: 8,
        doc: "I-sense chain control (vendor INIT and upstream \"for IV sense\" write 0x00). Measured by single-bit flips during playback with spectral checks: bits 1:0 select which speaker feeds each I channel, bit 7 is a real gain step, bits 5/4 switch the left/right I off. The V counterpart is 0xc023. The earlier reading of c020-c025 as two 24-bit trim words is superseded.",
        seen: &[("vendor INIT", 0x00), ("live", 0x00)],
        fields: &[
            field("I_BOOST", 7, 7, M, "set: I data ~+50..+60 dB (both channels)"),
            field("RO", 6, 6, M, "read-only"),
            field("I_LEFT_OFF", 5, 5, M, "set: left I lost"),
            field("I_RIGHT_OFF", 4, 4, M, "set: right I lost"),
            field("B3_2", 3, 2, M, "small (~1-2 dB) or no visible effect"),
            field_v("I_SRC", 1, 0, M, "I sense channel source", &[
                val(0, "normal (left->left, right->right)", M), val(1, "left/right sources swapped", M),
                val(2, "right channel carries the left speaker", M),
            ]),
        ],
        src: M.with(V).with(U),
        evidence: "bit-flip experiment 2026-10-13 (results-more-*.jsonl)",
    },
    RegDef {
        addr: 0xc021,
        name: "I_SENSE_C021",
        access: Access::Mixed,
        width: 8,
        doc: "Live 0x13, never written by the vendor. Writable mask 0x17; flipping the writable bits had no visible effect.",
        seen: &[("live", 0x13)],
        fields: &[],
        src: M,
        evidence: "bit-flip experiment 2026-10-13 (results-more-*.jsonl)",
    },
    RegDef {
        addr: 0xc022,
        name: "I_SENSE_C022",
        access: Access::Mixed,
        width: 8,
        doc: "Vendor INIT 0xd6 (upstream too). Setting bit 5 or clearing bit 7 corrupts the I data (broadband noise, no tone left; the earlier '+dB' reading was the noise floor rising); bit 6 no visible effect; bit 3 read-only.",
        seen: &[("vendor INIT", 0xd6)],
        fields: &[
            field("B7", 7, 7, M.with(V), "clear: I data corrupt"),
            field("B5", 5, 5, M, "set: I data corrupt"),
            field("RO3", 3, 3, M, "read-only"),
            field("B6", 6, 6, M.with(V), "set by INIT; no visible effect when cleared"),
            field("B4", 4, 4, M.with(V), "set by INIT; no visible effect when cleared"),
            field("B2_0", 2, 0, M.with(V), "INIT 0b110; no visible effect when flipped"),
        ],
        src: M.with(V).with(U),
        evidence: "bit-flip experiment 2026-10-13 (results-more-*.jsonl)",
    },
    RegDef {
        addr: 0xc023,
        name: "V_SENSE_CFG",
        access: Access::ReadWrite,
        width: 8,
        doc: "V-sense chain control (vendor INIT and upstream write 0x00), the counterpart of I_SENSE_CFG; measured by single-bit flips.",
        seen: &[("vendor INIT", 0x00), ("live", 0x00)],
        fields: &[
            field("V_BOOST", 7, 7, M, "set: V data ~+50..+60 dB (both channels)"),
            field("RO", 6, 6, M, "read-only"),
            field("V_LEFT_OFF", 5, 5, M, "set: left V lost"),
            field("V_RIGHT_OFF", 4, 4, M, "set: right V lost"),
            field("B3_2", 3, 2, M, "small (~1-2 dB) or no visible effect"),
            field_v("V_SRC", 1, 0, M, "V sense channel source", &[
                val(0, "normal (left->left, right->right)", M), val(1, "left/right sources swapped", M),
                val(2, "right channel carries the left speaker", M),
            ]),
        ],
        src: M.with(V).with(U),
        evidence: "bit-flip experiment 2026-10-13 (results-more-*.jsonl)",
    },
    RegDef {
        addr: 0xc024,
        name: "V_SENSE_C024",
        access: Access::Mixed,
        width: 8,
        doc: "Live 0x13, never written by the vendor. Writable mask 0x17; no visible effect.",
        seen: &[("live", 0x13)],
        fields: &[],
        src: M,
        evidence: "bit-flip experiment 2026-10-13 (results-more-*.jsonl)",
    },
    RegDef {
        addr: 0xc025,
        name: "V_SENSE_C025",
        access: Access::Mixed,
        width: 8,
        doc: "Vendor INIT 0xd6. Setting bit 5 or clearing bit 7 corrupts the V data (broadband noise, no tone left); bit 6 no visible effect; bit 3 read-only.",
        seen: &[("vendor INIT", 0xd6)],
        fields: &[
            field("B7", 7, 7, M.with(V), "clear: V data corrupt"),
            field("B5", 5, 5, M, "set: V data corrupt"),
            field("RO3", 3, 3, M, "read-only"),
            field("B6", 6, 6, M.with(V), "set by INIT; no visible effect when cleared"),
            field("B4", 4, 4, M.with(V), "set by INIT; no visible effect when cleared"),
            field("B2_0", 2, 0, M.with(V), "INIT 0b110; no visible effect when flipped"),
        ],
        src: M.with(V).with(U),
        evidence: "bit-flip experiment 2026-10-13 (results-more-*.jsonl)",
    },
    RegDef {
        addr: 0xc031,
        name: "SPK_MUTE",
        access: Access::ReadWrite,
        width: 8,
        doc: "Per-speaker mute (live 0x00, never written by the vendor). Setting bit 3 mutes the left speaker (V ~-53 dB), bit 2 the right (V ~-36 dB); bit 6 and the others no visible effect.",
        seen: &[("live", 0x00)],
        fields: &[
            field("MUTE_L", 3, 3, M, "set: left speaker muted"),
            field("MUTE_R", 2, 2, M, "set: right speaker muted"),
        ],
        src: M,
        evidence: "bit-flip experiment 2026-10-13 (results-more-*.jsonl)",
    },
    RegDef {
        addr: 0xc033,
        name: "PATH_C033",
        access: Access::Mixed,
        width: 8,
        doc: "Live 0x01. Setting bit 5 stops audio reaching the amp (status 'silent', sense zero). Writable mask 0x77; other bits no visible effect.",
        seen: &[("live", 0x01)],
        fields: &[field("PLAY_DIS", 5, 5, M, "set: no audio reaches the amp")],
        src: M,
        evidence: "bit-flip experiment 2026-10-13 (results-more-*.jsonl)",
    },
    RegDef {
        addr: 0xc034,
        name: "PATH_C034",
        access: Access::Mixed,
        width: 8,
        doc: "Live 0x27. Setting bit 7 stops audio reaching the amp. Bit 3 read-only; other bits no visible effect.",
        seen: &[("live", 0x27)],
        fields: &[field("PLAY_DIS", 7, 7, M, "set: no audio reaches the amp")],
        src: M,
        evidence: "bit-flip experiment 2026-10-13 (results-more-*.jsonl)",
    },
    RegDef {
        addr: 0xc050,
        name: "CTRL_C050",
        access: Access::ReadWrite,
        width: 8,
        doc: "Vendor INIT writes c050-c054 = 80 7f 00 70 00 (two SKUs differ in c051/c053). Upstream SoundWire writes 0x83. Flipping any single bit of c050-c054 had no visible effect at -30 dBFS (all bits writable).",
        seen: &[("vendor INIT", 0x80)],
        fields: &[],
        src: V,
        evidence: "RT1316-REGISTERS §5, bit-flip experiment 2026-10-13 (results-rx.jsonl)",
    },
    RegDef {
        addr: 0xc051,
        name: "CTRL_C051",
        access: Access::ReadWrite,
        width: 8,
        doc: "Vendor INIT 0x7f (part of the ctrl group). Every bit writable; flipping single bits had no visible effect at -48 dBFS.",
        seen: &[("vendor INIT", 0x7f)],
        fields: &[],
        src: M.with(V),
        evidence: "bit-flip experiment 2026-10-13 (results-rx.jsonl / results.jsonl)",
    },
    RegDef {
        addr: 0xc052,
        name: "CTRL_C052",
        access: Access::ReadWrite,
        width: 8,
        doc: "Vendor INIT 0x00 (part of the ctrl group). Every bit writable; flipping single bits had no visible effect at -48 dBFS.",
        seen: &[("vendor INIT", 0x00)],
        fields: &[],
        src: M.with(V),
        evidence: "bit-flip experiment 2026-10-13 (results-rx.jsonl / results.jsonl)",
    },
    RegDef {
        addr: 0xc053,
        name: "CTRL_C053",
        access: Access::ReadWrite,
        width: 8,
        doc: "Vendor INIT 0x70 (part of the ctrl group). Every bit writable; flipping single bits had no visible effect at -48 dBFS.",
        seen: &[("vendor INIT", 0x70)],
        fields: &[],
        src: M.with(V),
        evidence: "bit-flip experiment 2026-10-13 (results-rx.jsonl / results.jsonl)",
    },
    RegDef {
        addr: 0xc054,
        name: "CTRL_C054",
        access: Access::ReadWrite,
        width: 8,
        doc: "Vendor INIT 0x00 (part of the ctrl group). Every bit writable; flipping single bits had no visible effect at -48 dBFS.",
        seen: &[("vendor INIT", 0x00)],
        fields: &[],
        src: M.with(V),
        evidence: "bit-flip experiment 2026-10-13 (results-rx.jsonl / results.jsonl)",
    },
    RegDef {
        addr: 0xc070,
        name: "RX_DATA_SEL_C070",
        access: Access::Unknown,
        width: 8,
        doc: "Candidate RX channel select, by RT1308-SDW analogy only (its RX select sits at 0xc000 | DATA_PATH << 4 with LR/LL/RL/RR encodings). Reads 0; never bit-tested.",
        seen: &[("live", 0x00)],
        fields: &[field("RX_SEL", 1, 0, B, "candidate L/R select (rt1308: LR, LL, RL, RR); untested")],
        src: B,
        evidence: "RT1316-REGISTERS §5 (rt1308-sdw.c:375-383), regmap/static/RT1316-PROPOSED-REGDEFS.tsv",
    },
    RegDef {
        addr: 0xc080,
        name: "STATUS_C080",
        access: Access::Unknown,
        width: 8,
        doc: "Constant 0x40 in every captured state (643 status samples across the bit and loud tests). Never written by anyone; candidate status/ADC readback, meaning unknown.",
        seen: &[("live", 0x40)],
        fields: &[],
        src: M,
        evidence: "RT1316-REGISTERS §5, bit-flip experiment 2026-10-13, loudness test 2026-10-13, regmap/static/RT1316-PROPOSED-REGDEFS.tsv",
    },
    RegDef {
        addr: 0xc081,
        name: "STATUS_C081",
        access: Access::Unknown,
        width: 8,
        doc: "Constant 0x2f in every captured state, as STATUS_C080. Meaning unknown.",
        seen: &[("live", 0x2f)],
        fields: &[],
        src: M,
        evidence: "RT1316-REGISTERS §5, bit-flip experiment 2026-10-13, loudness test 2026-10-13, regmap/static/RT1316-PROPOSED-REGDEFS.tsv",
    },
    RegDef {
        addr: 0xc082,
        name: "STATUS_C082",
        access: Access::ReadOnly,
        width: 8,
        doc: "Status. Bit 7 follows CLK_EN2 bit 3 (the PROTECTION_ON clock enable): 0xbb with c00b = 0xaf/0xbf, 0x3b with c00b = 0xa7/0xb7. The other bits read 0x3b throughout; their meaning is unknown.",
        seen: &[("c00b bit 3 clear", 0x3b), ("c00b bit 3 set", 0xbb)],
        fields: &[field("PROT_ACTIVE", 7, 7, M.with(I), "reads 1 while CLK_EN2 bit 3 is set; probably a protection-active flag")],
        src: M.with(I),
        evidence: "bit-flip experiment 2026-10-13 (results.jsonl, variants c00b=af/bf vs b7), regmap/static/RT1316-PROPOSED-REGDEFS.tsv",
    },
    RegDef {
        addr: 0xc083,
        name: "STATUS_C083",
        access: Access::Unknown,
        width: 8,
        doc: "Constant 0x02 in every captured state, as STATUS_C080. Meaning unknown.",
        seen: &[("live", 0x02)],
        fields: &[],
        src: M,
        evidence: "RT1316-REGISTERS §5, bit-flip experiment 2026-10-13, loudness test 2026-10-13, regmap/static/RT1316-PROPOSED-REGDEFS.tsv",
    },
    RegDef {
        addr: addr::DAI_CTRL1,
        name: "DAI_CTRL1",
        access: Access::ReadWrite,
        width: 8,
        doc: "Sense transmit interface (I2S/TDM TX) configuration; playback is not affected by any bit. 0x87 on single-amp machines (also the firmware value); dual-amp SKUs write 0x8f for the first amp and 0x9f for the second (which then transmits in the other slot pair). Upstream SoundWire writes 0xb0. Measured with single-bit changes from 0x87.",
        seen: &[("firmware", 0x87), ("vendor single amp", 0x87), ("vendor dual amp #1", 0x8f), ("vendor dual amp #2", 0x9f)],
        fields: &[
            field("TX_FMT", 7, 7, M.with(V), "clear: frame misaligned (all four tags on both channels); 1 in every I2S config"),
            field("B6", 6, 6, M, "set: I left partly displaced"),
            field("TX_SLOT_OFS", 5, 4, M.with(V), "non-zero moves the sense data out of slots 0/1 (zeros in a 2-slot capture); the second amp of a pair uses 1"),
            field("TDM4", 3, 3, V.with(M), "set by every dual-amp (4-slot) SKU, which leave IV_TX_CTRL bit 4 clear: probably the 4-slot sense mode; no effect in a 2-slot capture"),
            field("B2", 2, 2, M, "no visible effect when cleared"),
            field("TX_I_EN", 1, 1, M, "clear removes the I sense slots"),
            field("TX_V_EN", 0, 0, M, "clear removes the V sense slots"),
        ],
        src: M.with(V).with(T).with(B),
        evidence: "RT1316-REGISTERS §6, bit-flip experiment 2026-10-13, RT1316-RE-CORROBORATION (RT1308 IV_SENSE = 0x87010000)",
    },
    RegDef {
        addr: addr::IV_TX_CTRL,
        name: "IV_TX_CTRL",
        access: Access::ReadWrite,
        width: 8,
        doc: "Sense output control (with DAI_CTRL1 the top bytes of RT1308's IV_SENSE layout, 0x87 0x01). Bit 4 enables the V/I sense data in the 2-slot single-amp layout used here: with 0x01 (firmware) the samples are exact zeros, with 0x11 (vendor INIT and both mode events) they carry live V/I. Dual-amp SKUs never set bit 4 (0x01 / 0x0b) and set DAI_CTRL1 bit 3 instead, so 4-slot setups enable sense differently. Bits 3:0 place I and V in the transmit frame.",
        seen: &[("firmware", 0x01), ("vendor INIT/MODE", 0x11), ("vendor dual amp #2", 0x0b)],
        fields: &[
            field_v("SENSE_EN", 4, 4, M.with(V).with(T), "V/I sense output enable", &[
                val(0, "sense output zero", M), val(1, "sense output live", M),
            ]),
            field("I_SLOT", 3, 2, M.with(V), "I sense transmit slot select: 0 = slots 0/1; other values drop I from our slots (second amp of a pair: 2)"),
            field("V_SLOT", 1, 0, M.with(V), "V sense transmit slot select: 1 = slots 0/1; 0 or 3 drop V (second amp of a pair: 3)"),
            field("RO", 7, 5, M, "read-only, reads 0"),
        ],
        src: M.with(V).with(T).with(B),
        evidence: "VI-SENSE §10, RT1316-REGISTERS §6, bit-flip experiment 2026-10-13, RT1316-RE-CORROBORATION",
    },
    RegDef {
        addr: 0xc093,
        name: "SIL_DET",
        access: Access::Mixed,
        width: 8,
        doc: "Silence detection, first half (the second is SIL_DET2 = cf02 bit 4). With it on, after digital silence the amp keeps its output muted until content of roughly 70 Hz or more arrives; a low tone alone (e.g. a 17.6 Hz R0 pilot) never reaches the speaker. Measured 2026-10-14: clearing bit 7 alone changes nothing; bit 7 clear plus cf02 bit 4 set lets a tone from silence through from 17.6 Hz up (VI-SENSE.md 10.4). Vendor INIT writes 0x80; the vendor driver's RtkAmp_SetSilenceDetect writes c093 = 0x80 / cf02 = 0x00 (on) and c093 = 0x00 / cf02 = 0x10 (off), the latter around every R0 calibration, so that its low-frequency measurement reaches the speaker. Reads 0x87 idle and with digital silence, 0x81 while a tone plays.",
        seen: &[("vendor INIT", 0x80), ("idle/silence", 0x87), ("tone", 0x81)],
        fields: &[
            field("SIL_DET_EN", 7, 7, M.with(V).with(X).with(B).with(T), "silence detection enable (reads back); clearing it alone does not disable the mute, see SIL_DET2 bit 4"),
            field("SILENT", 2, 1, M, "both set while the input is silent, clear with signal"),
            field("B0", 0, 0, M, "always 1"),
        ],
        src: M.with(V).with(B).with(X).with(T),
        evidence: "register snapshots 2026-10-13, regmap/RT1316-RE-CORROBORATION.md, winout2 RtkAudioTrace.etl 170.6 s / 176.2 s",
    },
    RegDef {
        addr: 0xc094,
        name: "TX_DAC_SLOT_C094",
        access: Access::Mixed,
        width: 8,
        doc: "Live 0x10, never written by the vendor. Two 3-bit fields (writable mask 0x77) in the shape of RT1318 TDM_CTRL9 TX_L_DAC1_1[6:4]; RT1308's I2S_TX_DAC_SET follows IV_SENSE. Candidate TX DAC slot select by those analogies only: changing it live had no effect on 2-slot playback.",
        seen: &[("live", 0x10)],
        fields: &[
            field("SLOT_HI", 6, 4, B.with(M), "3-bit field, live 1; no visible effect when changed"),
            field("SLOT_LO", 2, 0, B.with(M), "3-bit field, live 0; no visible effect when changed"),
        ],
        src: B.with(M),
        evidence: "RT1316-REGISTERS §6 (rt1318.h:276-279; rt1308.h:38-39), bit-flip experiment 2026-10-13, regmap/static/RT1316-PROPOSED-REGDEFS.tsv",
    },
    RegDef {
        addr: 0xc09a,
        name: "SENSE_TX_C09A",
        access: Access::Mixed,
        width: 8,
        doc: "Live 0x30, never written by the vendor. Sense transmit mapping: setting bit 0 or 1 drops V and puts I in all slots (I appears at half its frequency: twice the sample rate); setting bit 2 swaps the two sense channels (channel 0 then carries tags 1/3); bit 3 read-only; bits 4-7 no visible effect.",
        seen: &[("live", 0x30)],
        fields: &[
            field("RO3", 3, 3, M, "read-only"),
            field("CH_SWAP", 2, 2, M, "set: sense channels swapped"),
            field("I_ONLY", 1, 0, M, "set: V dropped, I in all slots at double rate"),
        ],
        src: M,
        evidence: "bit-flip experiment 2026-10-13 (results-more-b.jsonl)",
    },
    RegDef {
        addr: addr::PWR_CTRL,
        name: "PWR_CTRL",
        access: Access::WriteControlReadStatus,
        width: 8,
        doc: "Write 0x71 = on, 0x70 = off (vendor POWERON/POWEROFF; 5 SKUs use 0x7b/0x7a, upstream SoundWire 0x7b). Reads are status: 0x00 off, 0x61 on and silent, 0x71 on with signal. Never read-modify-write.",
        seen: &[("read off", 0x00), ("read on, silent", 0x61), ("read on, signal", 0x71), ("write on", 0x71), ("write off", 0x70)],
        fields: &[
            field_v("ON", 0, 0, M.with(V), "write: amplifier on; read: powered", &[val(0, "off", M), val(1, "on", M)]),
            field("SIG", 4, 4, M, "read: non-zero signal present (write: always 1)"),
            field("ACTIVE", 6, 5, M.with(V), "read: set while powered (write: always 11)"),
            field("OPT3_1", 3, 1, V.with(U), "write: bits 3 and 1 set by upstream SDW and 5 SKUs; meaning unknown"),
        ],
        src: M.with(V).with(T),
        evidence: "VI-SENSE §5.3/§7.2, register snapshots 2026-10-13",
    },
    RegDef {
        addr: addr::PWR_STATUS,
        name: "PWR_STATUS",
        access: Access::Mixed,
        width: 8,
        doc: "Vendor INIT writes 0x80. Bits 2:0 read 7 only while the amplifier is powered.",
        seen: &[("vendor INIT", 0x80), ("off", 0x80), ("on", 0x87)],
        fields: &[
            field("B7", 7, 7, V, "written 1"),
            field("PWR_GOOD", 2, 0, M, "per-block power-good flags, all set while on"),
        ],
        src: M.with(V),
        evidence: "RT1316-REGISTERS §6, register snapshots 2026-10-13",
    },
    RegDef {
        addr: 0xc0a0,
        name: "PATH_STATUS",
        access: Access::ReadOnly,
        width: 8,
        doc: "Never written. 0x21 off, 0x63 on and silent, 0x62 on with signal.",
        seen: &[("off", 0x21), ("on, silent", 0x63), ("on, signal", 0x62)],
        fields: &[
            field("ACTIVE6", 6, 6, M, "set while powered"),
            field("B5", 5, 5, M, "always 1"),
            field("ACTIVE1", 1, 1, M, "set while powered"),
            field("SILENT", 0, 0, M, "set unless a signal plays"),
        ],
        src: M,
        evidence: "register snapshots 2026-10-13",
    },
    RegDef {
        addr: 0xc0a2,
        name: "MUTE_C0A2",
        access: Access::ReadWrite,
        width: 8,
        doc: "Vendor INIT 0x01. Setting bit 1, 4 or 5 attenuates the speaker drive by ~35-53 dB (a mute/standby) and clears PWR_CTRL status bit 6 (reads 0x31). Bits 0, 2, 3 have no visible effect; bits 7:6 are read-only.",
        seen: &[("vendor INIT", 0x01)],
        fields: &[
            field("RO", 7, 6, M, "read-only"),
            field("MUTE5", 5, 5, M, "set: output ~-40 dB"),
            field("MUTE4", 4, 4, M, "set: output ~-40 dB"),
            field("B3_2", 3, 2, M, "no visible effect"),
            field("MUTE1", 1, 1, M, "set: output ~-35 dB"),
            field("B0", 0, 0, M.with(V), "set by INIT; no visible effect when cleared"),
        ],
        src: M.with(V),
        evidence: "bit-flip experiment 2026-10-13 (results-rx.jsonl)",
    },
    RegDef {
        addr: 0xc0a3,
        name: "PWR_CTRL2",
        access: Access::Unknown,
        width: 8,
        doc: "Same 0x7x pattern as PWR_CTRL; upstream SoundWire writes 0x71, vendor never writes it. Live 0x70 while V/I works, so not needed for I2S.",
        seen: &[("live", 0x70), ("upstream sdw", 0x71)],
        fields: &[],
        src: U.with(M),
        evidence: "RT1316-REGISTERS §6",
    },
    RegDef {
        addr: 0xc0b0,
        name: "SENSE_MODE_C0B0",
        access: Access::ReadWrite,
        width: 8,
        doc: "Live 0x00 (vendor never writes it; upstream SoundWire writes 0x77 \"for IV sense\"). Setting any of bits 2:0 drops V and puts I in all slots at double rate (I-only test mode); any of bits 6:4 raises V by a real ~+45 dB; bits 3 and 7 no visible effect. Keep 0 for I2S.",
        seen: &[("live", 0x00), ("upstream sdw", 0x77)],
        fields: &[
            field("V_MODE", 6, 4, M.with(U), "non-zero: V raised ~+45 dB"),
            field("I_MODE", 2, 0, M.with(U), "non-zero: I-only sense at double rate"),
        ],
        src: M.with(U),
        evidence: "bit-flip experiment 2026-10-13 (results-more-b.jsonl)",
    },
    RegDef {
        addr: addr::VENDOR_ID,
        name: "VENDOR_ID",
        access: Access::ReadOnly,
        width: 16,
        doc: "0x10ec, big-endian; read as one 2-byte transaction. The vendor driver's amp scan and ours check it.",
        seen: &[("read", 0x10ec)],
        fields: &[],
        src: M.with(T),
        evidence: "RT1316-REGISTERS §7",
    },
    RegDef {
        addr: addr::DEVICE_ID,
        name: "DEVICE_ID",
        access: Access::ReadOnly,
        width: 16,
        doc: "0x1316, big-endian.",
        seen: &[("read", 0x1316)],
        fields: &[],
        src: M.with(T),
        evidence: "RT1316-REGISTERS §7",
    },
    RegDef {
        addr: addr::VERSION_ID,
        name: "VERSION_ID",
        access: Access::ReadOnly,
        width: 8,
        doc: "Chip revision (0x02 here; RT1308 calls version 2 VER_C).",
        seen: &[("read", 0x02)],
        fields: &[],
        src: M.with(B).with(I),
        evidence: "RT1316-REGISTERS §7",
    },
    RegDef {
        addr: 0xc200,
        name: "EQ_CTRL1",
        access: Access::ReadWrite,
        width: 8,
        doc: "109 SKUs write 0xc0 in INIT; MS-16V5 leaves 0x40. EQ/biquad control.",
        seen: &[("live", 0x40), ("other SKUs", 0xc0)],
        fields: &[],
        src: V.with(I),
        evidence: "RT1316-REGISTERS §8",
    },
    RegDef {
        addr: 0xc201,
        name: "EQ_STATUS",
        access: Access::ReadOnly,
        width: 8,
        doc: "Volatile upstream; 0x80 in every capture. No DAT script writes it. Possibly an EQ/coefficient-update status; no commit register has been found, so coefficients are written with the EQ disabled and enabled last.",
        seen: &[("live", 0x80)],
        fields: &[],
        src: U.with(M).with(I),
        evidence: "RT1316-REGISTERS §8, regmap/HW-EQ.md §5.2",
    },
    RegDef {
        addr: 0xc202,
        name: "EQ_EN",
        access: Access::ReadWrite,
        width: 8,
        doc: "Biquad bank enables. 65 SKUs set 0xc0 in POWERON and 0x00 in POWEROFF. MS-16V5: 0 (EQ off, coefficients identity). Biquads are 5 x 32-bit big-endian Q4.27 words (b0 b1 b2 a1 a2, 20-byte stride) at c203 (L1), c217 (L2), c22b (R1), c23f (R2), c303..c352 (second bank); gains at c261-c270; DRC records at c380-c3a3.",
        seen: &[("live", 0x00), ("other SKUs on", 0xc0)],
        fields: &[field("BANK_EN", 7, 6, V.with(I), "one enable per bank or channel")],
        src: V.with(I),
        evidence: "RT1316-REGISTERS §8",
    },
    RegDef {
        addr: 0xc388,
        name: "DRC1_L_MODE",
        access: Access::ReadWrite,
        width: 8,
        doc: "Last byte of the 9-byte DRC1 record for L (c380-c388: two BE16 times, 0, two thresholds, mode). 39 SKUs write only this byte (0x02 or 0x04); Acer writes the full record with mode 0x02. 0 here (DRC off). Windows' DRC for this SKU runs in the APO, not here.",
        seen: &[("live", 0x00), ("other SKUs", 0x02), ("other SKUs", 0x04)],
        fields: &[],
        src: V.with(I),
        evidence: "RT1316-REGISTERS §8, regmap/HW-EQ.md §5.2",
    },
    RegDef {
        addr: 0xc391,
        name: "DRC1_R_MODE",
        access: Access::ReadWrite,
        width: 8,
        doc: "R copy of DRC1_L_MODE (record c389-c391).",
        seen: &[("live", 0x00), ("other SKUs", 0x02), ("other SKUs", 0x04)],
        fields: &[],
        src: V.with(I),
        evidence: "RT1316-REGISTERS §8, regmap/HW-EQ.md §5.2",
    },
    RegDef {
        addr: 0xc400,
        name: "MEAS_C400",
        access: Access::Unknown,
        width: 8,
        doc: "Constant 0x40 in every captured state; upstream readable. Meaning unknown.",
        seen: &[("live", 0x40)],
        fields: &[],
        src: M.with(U),
        evidence: "RT1316-REGISTERS §9, loudness test 2026-10-13, regmap/static/RT1316-PROPOSED-REGDEFS.tsv",
    },
    RegDef {
        addr: 0xc401,
        name: "MEAS_C401",
        access: Access::Unknown,
        width: 8,
        doc: "Constant 0x0c in every captured state. Meaning unknown.",
        seen: &[("live", 0x0c)],
        fields: &[],
        src: M,
        evidence: "RT1316-REGISTERS §9, loudness test 2026-10-13, regmap/static/RT1316-PROPOSED-REGDEFS.tsv",
    },
    RegDef {
        addr: 0xc402,
        name: "MEAS_C402",
        access: Access::Unknown,
        width: 8,
        doc: "Constant 0x80, the same as c404 and c406. Meaning unknown.",
        seen: &[("live", 0x80)],
        fields: &[],
        src: M,
        evidence: "RT1316-REGISTERS §9, loudness test 2026-10-13, regmap/static/RT1316-PROPOSED-REGDEFS.tsv",
    },
    RegDef {
        addr: 0xc404,
        name: "MEAS_C404",
        access: Access::Unknown,
        width: 8,
        doc: "Constant 0x80, as MEAS_C402. Meaning unknown.",
        seen: &[("live", 0x80)],
        fields: &[],
        src: M,
        evidence: "RT1316-REGISTERS §9, loudness test 2026-10-13, regmap/static/RT1316-PROPOSED-REGDEFS.tsv",
    },
    RegDef {
        addr: 0xc406,
        name: "MEAS_C406",
        access: Access::Unknown,
        width: 8,
        doc: "Constant 0x80, as MEAS_C402. Meaning unknown.",
        seen: &[("live", 0x80)],
        fields: &[],
        src: M,
        evidence: "RT1316-REGISTERS §9, loudness test 2026-10-13, regmap/static/RT1316-PROPOSED-REGDEFS.tsv",
    },
    RegDef {
        addr: 0xc408,
        name: "MEAS_C408",
        access: Access::Unknown,
        width: 8,
        doc: "High byte of the 16-bit pair c408-c409 = 0x02e1, constant under load (polling, bit and loud tests). Meaning unknown.",
        seen: &[("live", 0x02)],
        fields: &[],
        src: M,
        evidence: "RT1316-REGISTERS §9, register snapshots 2026-10-13/poll-temp.txt, bit-flip experiment 2026-10-13, regmap/static/RT1316-PROPOSED-REGDEFS.tsv",
    },
    RegDef {
        addr: 0xc409,
        name: "MEAS_C409",
        access: Access::Unknown,
        width: 8,
        doc: "Low byte of c408-c409 = 0x02e1, constant under load. Meaning unknown.",
        seen: &[("live", 0xe1)],
        fields: &[],
        src: M,
        evidence: "RT1316-REGISTERS §9, register snapshots 2026-10-13/poll-temp.txt, bit-flip experiment 2026-10-13, regmap/static/RT1316-PROPOSED-REGDEFS.tsv",
    },
    RegDef {
        addr: 0xc40b,
        name: "MEAS_C40B",
        access: Access::Unknown,
        width: 8,
        doc: "Constant 0x01 in every captured state. Meaning unknown.",
        seen: &[("live", 0x01)],
        fields: &[],
        src: M,
        evidence: "RT1316-REGISTERS §9, loudness test 2026-10-13, regmap/static/RT1316-PROPOSED-REGDEFS.tsv",
    },
    RegDef {
        addr: 0xc40d,
        name: "MEAS_C40D",
        access: Access::ReadOnly,
        width: 8,
        doc: "0x3a (58). Constant in every state measured: 90 s of polling, idle, digital silence, a 1 kHz tone up to -3 dBFS, PROTECTION_ON and 3 min of -12 dBFS pink noise plus cool-down (voice coils warmed < 1 K). No vendor code (RTKVHD64, APO, DAT) reads it. Not a live measurement at these levels; more likely a static trim. Do not call it a temperature: whether it tracks die temperature under real thermal load is untested.",
        seen: &[("live", 0x3a)],
        fields: &[],
        src: M.with(X).with(I),
        evidence: "RT1316-REGISTERS §9, register snapshots 2026-10-13/poll-temp.txt, loudness test 2026-10-13, regmap/static/RT1316-PROPOSED-REGDEFS.tsv",
    },
    RegDef {
        addr: 0xc427,
        name: "MEAS_C427",
        access: Access::ReadOnly,
        width: 8,
        doc: "c427-c428 = 0xff 0x1f, marked volatile upstream, yet constant in every measured state (idle to -3 dBFS, 3 min pink noise). Saturated or idle code; meaning unknown. The second byte is MEAS_C427_LO.",
        seen: &[("live", 0xff)],
        fields: &[],
        src: U.with(I),
        evidence: "RT1316-REGISTERS §9",
    },
    RegDef {
        addr: 0xc428,
        name: "MEAS_C427_LO",
        access: Access::ReadOnly,
        width: 8,
        doc: "Second byte of c427-c428 (0x1f), marked volatile upstream; constant in every measured state. Meaning unknown.",
        seen: &[("live", 0x1f)],
        fields: &[],
        src: U.with(M),
        evidence: "RT1316-REGISTERS §9 (rt1316-sdw.c:174), loudness test 2026-10-13, regmap/static/RT1316-PROPOSED-REGDEFS.tsv",
    },
    RegDef {
        addr: 0xc602,
        name: "SENSE_CFG_L",
        access: Access::ReadWrite,
        width: 8,
        doc: "Left I-sense configuration (vendor INIT and upstream \"for IV sense\" write 0x07); c603 is the right channel. Clearing bit 0, 1 or 2 corrupts the left I data (no tone left; the dB drop read earlier was the tone vanishing into noise); V and playback are unaffected. Bits 4:3 no visible effect; bits 7:5 read-only.",
        seen: &[("vendor INIT", 0x07)],
        fields: &[
            field("RO", 7, 5, M, "read-only"),
            field("B4_3", 4, 3, M, "no visible effect"),
            field("I_CFG", 2, 0, M.with(V).with(U), "7 = normal; other values corrupt the I sense data"),
        ],
        src: M.with(V).with(U),
        evidence: "RT1316-REGISTERS §10, bit-flip experiment 2026-10-13 (results-rx.jsonl)",
    },
    RegDef {
        addr: 0xc603,
        name: "SENSE_CFG_R",
        access: Access::ReadWrite,
        width: 8,
        doc: "Right I-sense configuration, as SENSE_CFG_L (clearing bit 0, 1 or 2 corrupts the right I data).",
        seen: &[("vendor INIT", 0x07)],
        fields: &[
            field("RO", 7, 5, M, "read-only"),
            field("B4_3", 4, 3, M, "no visible effect"),
            field("I_CFG", 2, 0, M.with(V).with(U), "7 = normal"),
        ],
        src: M.with(V).with(U),
        evidence: "bit-flip experiment 2026-10-13 (results-rx.jsonl)",
    },
    RegDef {
        addr: addr::IV_MIX,
        name: "IV_MIX",
        access: Access::ReadWrite,
        width: 8,
        doc: "I/V sense mixer. Bits 3:0 are inverted path switches (upstream \"Isense/Vsense Mixer Switch\", our \"RT1316 Isense/Vsense Switch\"); vendor INIT writes 0xf0 (all on). Bits 7:4 set by INIT, meaning unknown (default 0x30).",
        seen: &[("default", 0x30), ("vendor INIT", 0xf0)],
        fields: &[
            field("B7_6", 7, 6, V, "set by vendor INIT"),
            field("B5_4", 5, 4, U, "set by default"),
            field_v("V_LEFT_OFF", 3, 3, U, "", ON_OFF_INV),
            field_v("I_LEFT_OFF", 2, 2, U, "", ON_OFF_INV),
            field_v("V_RIGHT_OFF", 1, 1, U, "", ON_OFF_INV),
            field_v("I_RIGHT_OFF", 0, 0, U, "", ON_OFF_INV),
        ],
        src: U.with(V).with(M),
        evidence: "RT1316-REGISTERS §10 (rt1316-sdw.c kcontrols)",
    },
    RegDef {
        addr: 0xc60b,
        name: "PROT_C60B",
        access: Access::ReadWrite,
        width: 8,
        doc: "Vendor INIT 0xff, upstream SoundWire 0x10. Clearing bit 7 or bit 6 (or writing 0x00) replaces the sense content with an internal ~10 kHz signal on both V and left I (probably a sense self-test source); bit 0 clear has no visible effect.",
        seen: &[("vendor INIT", 0xff), ("upstream sdw", 0x10)],
        fields: &[
            field("SENSE_SRC", 7, 6, M, "both set: real V/I; clearing either injects an internal ~10 kHz signal"),
            field("B5_1", 5, 1, V, "set by INIT; not flipped individually"),
            field("B0", 0, 0, M.with(V), "set by INIT; no visible effect when cleared"),
        ],
        src: M.with(V).with(U),
        evidence: "RT1316-REGISTERS §10, bit-flip experiment 2026-10-13",
    },
    RegDef {
        addr: 0xc60c,
        name: "PROT_C60C",
        access: Access::ReadWrite,
        width: 8,
        doc: "Per-channel output drive bits (vendor INIT 0x37). Writable mask 0x37: bits 3, 6, 7 read 0. Clearing bit 1 (left) or bit 2 (right) drops that speaker's voltage by ~18 dB and current by ~30 dB at -30 dBFS, independent per channel. Bits 0, 4, 5 show no effect. (An earlier reading as a limiter threshold is superseded.)",
        seen: &[("vendor INIT", 0x37)],
        fields: &[
            field("RO7_6", 7, 6, M, "read-only"),
            field("B5", 5, 5, M.with(V), "set by INIT; no effect when cleared"),
            field("B4", 4, 4, M.with(V), "set by INIT; no effect when cleared"),
            field("RO3", 3, 3, M, "read-only"),
            field("R_DRIVE", 2, 2, M, "clear: right speaker ~-18 dB V / ~-30 dB I"),
            field("L_DRIVE", 1, 1, M, "clear: left speaker ~-18 dB V / ~-30 dB I"),
            field("B0", 0, 0, M.with(V), "set by INIT; no effect when cleared"),
        ],
        src: M.with(V),
        evidence: "RT1316-REGISTERS §10, bit-flip experiment 2026-10-13 (results-round2.jsonl)",
    },
    RegDef {
        addr: addr::PROT_EN,
        name: "PROT_EN",
        access: Access::ReadWrite,
        width: 8,
        doc: "Protection/output control: vendor PROTECTION_ON/OFF, upstream and firmware all use 0x05. Clearing bit 2 lowers the speaker drive (V and I) by ~6.3 dB; bits 0, 3 and 6 show no effect at -30 dBFS; bits 1 and 7 are read-only.",
        seen: &[("firmware", 0x05), ("vendor PRON/PROF", 0x05), ("upstream sdw", 0x05)],
        fields: &[
            field("RO7", 7, 7, M, "read-only"),
            field("OUT_6DB", 2, 2, M, "clear: output ~6.3 dB lower"),
            field("RO1", 1, 1, M, "read-only"),
            field("B0", 0, 0, M.with(V), "set in every observed value; no effect when cleared at -30 dBFS"),
        ],
        src: M.with(V).with(U).with(T),
        evidence: "RT1316-REGISTERS §10, bit-flip experiment 2026-10-13",
    },
    RegDef {
        addr: 0xc60f,
        name: "OUT_GAIN_C60F",
        access: Access::Mixed,
        width: 8,
        doc: "Output gain steps (live 0x01, never written by the vendor): setting bit 2 raises both speakers by ~+3 dB, bit 3 by ~+6 dB (V and I together, so the drive itself). Writable mask 0x1f; bits 7:5 read-only.",
        seen: &[("live", 0x01)],
        fields: &[
            field("RO", 7, 5, M, "read-only"),
            field("GAIN_6DB", 3, 3, M, "set: output ~+6 dB"),
            field("GAIN_3DB", 2, 2, M, "set: output ~+3 dB"),
        ],
        src: M,
        evidence: "bit-flip experiment 2026-10-13 (results-more-b.jsonl)",
    },
    RegDef {
        addr: 0xc612,
        name: "PATH_C612",
        access: Access::Mixed,
        width: 8,
        doc: "Vendor INIT 0x16. Clearing bit 4 makes the amp see silence (status 'silent', sense output zero) while playback runs: a playback data-path enable. Bit 5 is read-only.",
        seen: &[("vendor INIT", 0x16)],
        fields: &[
            field("RO5", 5, 5, M, "read-only"),
            field("RX_EN", 4, 4, M, "clear: no audio reaches the amp"),
            field("B2_1", 2, 1, V, "set by INIT; not flipped individually"),
        ],
        src: M.with(V),
        evidence: "bit-flip experiment 2026-10-13",
    },
    RegDef {
        addr: 0xc614,
        name: "PROT_C614",
        access: Access::ReadWrite,
        width: 8,
        doc: "c614-c617 = 20 0a 02 00, written identically by vendor INIT and upstream SoundWire. Changing c614/c615/c616 (to 0x00 and other values) had no observable effect at -30 dBFS; c614 bit 6 is read-only.",
        seen: &[("vendor INIT", 0x20)],
        fields: &[],
        src: V.with(U),
        evidence: "RT1316-REGISTERS §10, bit-flip experiment 2026-10-13",
    },
    RegDef {
        addr: 0xc615,
        name: "PROT_C615",
        access: Access::ReadWrite,
        width: 8,
        doc: "Vendor INIT 0x0a (part of the prot group). Every bit writable; flipping single bits had no visible effect at -48 dBFS.",
        seen: &[("vendor INIT", 0x0a)],
        fields: &[],
        src: M.with(V),
        evidence: "bit-flip experiment 2026-10-13 (results-rx.jsonl / results.jsonl)",
    },
    RegDef {
        addr: 0xc616,
        name: "PROT_C616",
        access: Access::ReadWrite,
        width: 8,
        doc: "Vendor INIT 0x02 (part of the prot group). Every bit writable; flipping single bits had no visible effect at -48 dBFS.",
        seen: &[("vendor INIT", 0x02)],
        fields: &[],
        src: M.with(V),
        evidence: "bit-flip experiment 2026-10-13 (results-rx.jsonl / results.jsonl)",
    },
    RegDef {
        addr: 0xc617,
        name: "PROT_C617",
        access: Access::ReadWrite,
        width: 8,
        doc: "Vendor INIT 0x00 (part of the prot group). Every bit writable; flipping single bits had no visible effect at -48 dBFS.",
        seen: &[("vendor INIT", 0x00)],
        fields: &[],
        src: M.with(V),
        evidence: "bit-flip experiment 2026-10-13 (results-rx.jsonl / results.jsonl)",
    },
    RegDef {
        addr: 0xc710,
        name: "PLL_C710",
        access: Access::ReadWrite,
        width: 8,
        doc: "c710-c715 = 17 80 26 06 80 06: the bytes the RT1308 SoundWire driver writes to its PLL_1/PLL_2. Firmware and upstream blind write agree; do not touch. Nibble flips across c700-c7b4: c700 bits 7:4 stop the amp's input and sense (clock/PLL enables); c730-c732 change the sense data (sense ADC analog block); everything else in c702-c7b4 had no visible effect, with many read-only bits (see rt1316::WRITABLE). No register in c000-c7b4 swaps the playback channels.",
        seen: &[("live", 0x17)],
        fields: &[],
        src: B.with(U).with(I),
        evidence: "RT1316-REGISTERS §11, bit-flip experiment 2026-10-13 (results-c7xx.jsonl)",
    },
    RegDef {
        addr: 0xc730,
        name: "ANA_C730",
        access: Access::ReadWrite,
        width: 8,
        doc: "Vendor INIT 0x06 (first byte of the c730-c735 block, live 06 00 3e 80 80 06): the sense ADC analog block. Nibble flips in c730-c732 lower or remove V/I (V lost with the high nibble of c730/c731, -20..-34 dB with the low nibble of c731); playback unaffected.",
        seen: &[("vendor INIT", 0x06)],
        fields: &[],
        src: M.with(V),
        evidence: "RT1316-REGISTERS §11, bit-flip experiment 2026-10-13 (results-c7xx.jsonl)",
    },
    RegDef {
        addr: 0xcf00,
        name: "SCRATCH_CF00",
        access: Access::Unknown,
        width: 8,
        doc: "Upstream readable; live 0x00. Named by analogy with rt1308-sdw, which uses cf01 as a driver-owned scratch/hibernation flag. cf02 (SIL_DET2) shows the range is not plain scratch, so the name is weak.",
        seen: &[("live", 0x00)],
        fields: &[],
        src: U.with(B),
        evidence: "RT1316-REGISTERS §12 (rt1316-sdw.c:151; rt1308-sdw.c), regmap/static/RT1316-PROPOSED-REGDEFS.tsv",
    },
    RegDef {
        addr: 0xcf01,
        name: "SCRATCH_CF01",
        access: Access::Unknown,
        width: 8,
        doc: "As SCRATCH_CF00. rt1308-sdw writes its cf01 = 0x01 after init and reads it to skip re-init; a candidate state-loss sentinel if RT1316 keeps the same scratch (untested).",
        seen: &[("live", 0x00)],
        fields: &[],
        src: B,
        evidence: "RT1316-REGISTERS §12 (rt1308-sdw.c io_init \"regmap_write(0xcf01, 0x01)\"), regmap/static/RT1316-PROPOSED-REGDEFS.tsv",
    },
    RegDef {
        addr: 0xcf02,
        name: "SIL_DET2",
        access: Access::Mixed,
        width: 8,
        doc: "Bit 7 set while a signal plays (0x80 during the tone, 0x00 otherwise). The vendor driver writes 0x00 with silence detection on and 0x10 with it off (RtkAmp_SetSilenceDetect), so bit 4 is a silence-detect related control. Measured 2026-10-14: c093 = 0x00 alone does not disable the gate, c093 = 0x00 plus cf02 = 0x10 does (VI-SENSE.md 10.4).",
        seen: &[("idle/silence", 0x00), ("tone", 0x80), ("windows, silence detect off", 0x10)],
        fields: &[
            field("SIG", 7, 7, M, "signal present"),
            field("SIL_DET_OFF", 4, 4, M.with(X).with(T), "1 (with SIL_DET bit 7 clear) turns silence detection off: measured, after digital silence a tone below ~62 Hz then reaches the speaker; with silence detection on it stays muted until >= 70 Hz content arrives. Windows sets it during R0 calibration"),
        ],
        src: M.with(X).with(T),
        evidence: "register snapshots 2026-10-13, regmap/RT1316-RE-CORROBORATION.md",
    },
    RegDef {
        addr: 0xcf03,
        name: "SCRATCH_CF03",
        access: Access::Unknown,
        width: 8,
        doc: "As SCRATCH_CF00.",
        seen: &[("live", 0x00)],
        fields: &[],
        src: U.with(B),
        evidence: "RT1316-REGISTERS §12 (rt1316-sdw.c:151), regmap/static/RT1316-PROPOSED-REGDEFS.tsv",
    },
    RegDef {
        addr: 0xd001,
        name: "SDW_D001",
        access: Access::Unknown,
        width: 8,
        doc: "SoundWire-region register. Upstream writes d001-d004 = 03 bf 03 bf (two 16-bit 0x03bf values); live d001-d003 = 03 ff 03. Meaning unknown.",
        seen: &[("live", 0x03), ("upstream sdw", 0x03)],
        fields: &[],
        src: U.with(M),
        evidence: "RT1316-REGISTERS §2 (rt1316-sdw.c:138-141), regmap/static/RT1316-PROPOSED-REGDEFS.tsv",
    },
    RegDef {
        addr: 0xd002,
        name: "SDW_D002",
        access: Access::Unknown,
        width: 8,
        doc: "As SDW_D001; upstream writes 0xbf, live 0xff.",
        seen: &[("live", 0xff), ("upstream sdw", 0xbf)],
        fields: &[],
        src: U.with(M),
        evidence: "RT1316-REGISTERS §2 (rt1316-sdw.c:138-141), regmap/static/RT1316-PROPOSED-REGDEFS.tsv",
    },
    RegDef {
        addr: 0xd003,
        name: "SDW_D003",
        access: Access::Unknown,
        width: 8,
        doc: "As SDW_D001; upstream writes 0x03, live 0x03.",
        seen: &[("live", 0x03), ("upstream sdw", 0x03)],
        fields: &[],
        src: U.with(M),
        evidence: "RT1316-REGISTERS §2 (rt1316-sdw.c:138-141), regmap/static/RT1316-PROPOSED-REGDEFS.tsv",
    },
    RegDef {
        addr: 0xd101,
        name: "D101",
        access: Access::ReadWrite,
        width: 8,
        doc: "Interface/standby control (vendor INIT 0x00; upstream SoundWire 0xf0, rt1017 0xa0). Measured: bit 5 set shuts the amp down (PWR_CTRL reads 0x01, PATH_STATUS 0x21); bit 7 set stops audio reaching the amp; bit 6 set: the sense data is frequency-scaled (a 1 kHz stimulus shows at 2.5-6 kHz), i.e. an interface clock/rate change; bit 4 no visible effect; bits 3:0 read-only. Upstream's 0xf0 (SoundWire) would disable the I2S path, as expected.",
        seen: &[("vendor INIT", 0x00), ("upstream sdw", 0xf0)],
        fields: &[
            field("I2S_RX_DIS", 7, 7, M, "set: no audio reaches the amp"),
            field("RATE6", 6, 6, M, "set: sense data frequency-scaled (1 kHz shows at 2.5-6 kHz): an interface clock/rate change"),
            field("STANDBY", 5, 5, M, "set: amp shuts down"),
            field("B4", 4, 4, M, "no visible effect"),
            field("RO", 3, 0, M, "read-only"),
        ],
        src: M.with(V).with(U),
        evidence: "RT1316-REGISTERS §12, bit-flip experiment 2026-10-13 (results-rx.jsonl)",
    },
    RegDef {
        addr: 0xd102,
        name: "STATUS_D102",
        access: Access::ReadOnly,
        width: 8,
        doc: "Marked volatile upstream (hardware-updated status); upstream default 0x30, live 0x30. Meaning unknown.",
        seen: &[("live", 0x30), ("upstream default", 0x30)],
        fields: &[],
        src: U,
        evidence: "RT1316-REGISTERS §12 (rt1316-sdw.c:60,175), regmap/static/RT1316-PROPOSED-REGDEFS.tsv",
    },
    // SDCA controls (upstream rt1316-sdw.c, function "smart amp"; addresses from SDW_SDCA_CTL). Not
    // known to be reachable or meaningful through the I2C bridge.
    RegDef {
        addr: 0x4100_0189,
        name: "SDCA_FU21_MUTE_L",
        access: Access::Unknown,
        width: 8,
        doc: "SDCA FU21 left DAC mute (upstream DAPM \"DAC Switch\", inverted). SoundWire only; I2C reachability untested.",
        seen: &[("upstream default", 0x01)],
        fields: &[field_v("MUTE", 0, 0, U, "", &[val(0, "unmuted", U), val(1, "muted", U)])],
        src: U,
        evidence: "RT1316-REGISTERS §2 (rt1316-sdw.c:62), regmap/static/RT1316-PROPOSED-REGDEFS.tsv",
    },
    RegDef {
        addr: 0x4100_018a,
        name: "SDCA_FU21_MUTE_R",
        access: Access::Unknown,
        width: 8,
        doc: "SDCA FU21 right DAC mute, as SDCA_FU21_MUTE_L.",
        seen: &[("upstream default", 0x01)],
        fields: &[field_v("MUTE", 0, 0, U, "", &[val(0, "unmuted", U), val(1, "muted", U)])],
        src: U,
        evidence: "RT1316-REGISTERS §2 (rt1316-sdw.c:63), regmap/static/RT1316-PROPOSED-REGDEFS.tsv",
    },
    RegDef {
        addr: 0x4100_1208,
        name: "SDCA_XU24_BYPASS",
        access: Access::Unknown,
        width: 8,
        doc: "SDCA XU24 DSP bypass; upstream default 1, upstream blind write 0 (DSP not bypassed). SoundWire only; I2C reachability untested.",
        seen: &[("upstream default", 0x01), ("upstream sdw", 0x00)],
        fields: &[field_v("BYPASS", 0, 0, U, "", &[val(0, "DSP in path", U), val(1, "bypassed", U)])],
        src: U,
        evidence: "RT1316-REGISTERS §2 (rt1316-sdw.c:64,121), regmap/static/RT1316-PROPOSED-REGDEFS.tsv",
    },
    RegDef {
        addr: 0x4100_1888,
        name: "SDCA_PDE23_REQ_PS",
        access: Access::Unknown,
        width: 8,
        doc: "SDCA PDE23 requested power state of the class-D path (PS0 on play, PS3 off). The RT1318 INIT in the vendor DAT writes 0x41001888 = 0. SoundWire only; I2C reachability untested.",
        seen: &[("upstream default", 0x03)],
        fields: &[field_v("REQ_PS", 1, 0, U, "requested power state", &[val(0, "PS0", U), val(3, "PS3", U)])],
        src: U.with(V),
        evidence: "RT1316-REGISTERS §2 (rt1316-sdw.c:65; ampi-raw-msupdate.tsv 0x1318 INIT), regmap/static/RT1316-PROPOSED-REGDEFS.tsv",
    },
    RegDef {
        addr: 0x4100_1908,
        name: "SDCA_PDE27_REQ_PS",
        access: Access::Unknown,
        width: 8,
        doc: "SDCA PDE27 requested power state. SoundWire only; I2C reachability untested.",
        seen: &[("upstream default", 0x03)],
        fields: &[field_v("REQ_PS", 1, 0, U, "requested power state", &[val(0, "PS0", U), val(3, "PS3", U)])],
        src: U,
        evidence: "RT1316-REGISTERS §2 (rt1316-sdw.c:157), regmap/static/RT1316-PROPOSED-REGDEFS.tsv",
    },
    RegDef {
        addr: 0x4100_1988,
        name: "SDCA_PDE22_REQ_PS",
        access: Access::Unknown,
        width: 8,
        doc: "SDCA PDE22 requested power state. SoundWire only; I2C reachability untested.",
        seen: &[("upstream default", 0x03)],
        fields: &[field_v("REQ_PS", 1, 0, U, "requested power state", &[val(0, "PS0", U), val(3, "PS3", U)])],
        src: U,
        evidence: "RT1316-REGISTERS §2 (rt1316-sdw.c:66), regmap/static/RT1316-PROPOSED-REGDEFS.tsv",
    },
    RegDef {
        addr: 0x4100_1a08,
        name: "SDCA_PDE24_REQ_PS",
        access: Access::Unknown,
        width: 8,
        doc: "SDCA PDE24 requested power state of the I/V sense supply (upstream DAPM \"PDE 24\"). SoundWire only; I2C reachability untested.",
        seen: &[("upstream default", 0x03)],
        fields: &[field_v("REQ_PS", 1, 0, U, "requested power state", &[val(0, "PS0", U), val(3, "PS3", U)])],
        src: U,
        evidence: "RT1316-REGISTERS §2 (rt1316-sdw.c:67), regmap/static/RT1316-PROPOSED-REGDEFS.tsv",
    },
    RegDef {
        addr: 0x4108_0100,
        name: "SDCA_UDMPU21_CLUSTER",
        access: Access::Unknown,
        width: 8,
        doc: "SDCA UDMPU21 cluster, upstream kcontrol \"RX Channel Select\": the only named RX channel select for this chip. Its existence is upstream; its effect on I2S is unknown. The Windows driver cannot address it (its amp write path takes a 16-bit register), and reachability over the I2C bridge is untested.",
        seen: &[("upstream default", 0x00)],
        fields: &[field_v("RX_CH_SEL", 7, 0, U, "output channels from the received L/R", &[
            val(0, "L,R", U), val(1, "L,L", U), val(2, "L,R", U), val(3, "L,L+R", U), val(4, "R,L", U),
            val(5, "R,R", U), val(6, "R,L+R", U), val(7, "L+R,L", U), val(8, "L+R,R", U), val(9, "L+R,L+R", U),
        ])],
        src: U.with(X),
        evidence: "RT1316-REGISTERS §2 (rt1316-sdw.c:68,153,413; RTKVHD64 RtkAmp_AmpWrite), regmap/static/RT1316-PROPOSED-REGDEFS.tsv",
    },
];

/// Measured write behaviour from the single-bit experiments: `(address, bits tested, bits that
/// read back as written)`. Tested bits that did not read back are read-only.
#[rustfmt::skip]
pub static WRITABLE: &[(u32, u8, u8)] = &[
    (0xc007, 0xff, 0xff),
    (0xc008, 0xff, 0xff),
    (0xc00a, 0xff, 0xf8),
    (0xc00b, 0x18, 0x18),
    (0xc00f, 0xff, 0xf7),
    (0xc014, 0xff, 0xff),
    (0xc015, 0xff, 0xff),
    (0xc016, 0xff, 0xff),
    (0xc017, 0xff, 0xff),
    (0xc020, 0xff, 0xbf),
    (0xc021, 0xff, 0x17),
    (0xc022, 0xff, 0xf7),
    (0xc023, 0xff, 0xbf),
    (0xc024, 0xff, 0x17),
    (0xc025, 0xff, 0xf7),
    (0xc030, 0xff, 0x77),
    (0xc031, 0xff, 0xff),
    (0xc032, 0xbf, 0x37),
    (0xc033, 0xff, 0x77),
    (0xc034, 0xff, 0xf7),
    (0xc050, 0xff, 0xff),
    (0xc051, 0xff, 0xff),
    (0xc052, 0xff, 0xff),
    (0xc053, 0xff, 0xff),
    (0xc054, 0xff, 0xff),
    (0xc055, 0xff, 0x00),
    (0xc060, 0xff, 0x67),
    (0xc073, 0xff, 0x00),
    (0xc090, 0xff, 0xff),
    (0xc091, 0xef, 0x0f),
    (0xc094, 0xff, 0x77),
    (0xc09a, 0xff, 0xf7),
    (0xc0a2, 0xff, 0x3f),
    (0xc0b0, 0xff, 0xff),
    (0xc102, 0xff, 0xf8),
    (0xc106, 0xff, 0xff),
    (0xc200, 0xff, 0x70),
    (0xc201, 0xff, 0x00),
    (0xc202, 0xff, 0xff),
    (0xc602, 0xff, 0x1f),
    (0xc603, 0xff, 0x1f),
    (0xc604, 0xff, 0x0f),
    (0xc606, 0xff, 0x7f),
    (0xc607, 0xff, 0x0f),
    (0xc608, 0xff, 0x7f),
    (0xc609, 0xff, 0xff),
    (0xc60a, 0xff, 0xff),
    (0xc60b, 0xff, 0xff),
    (0xc60c, 0xff, 0x37),
    (0xc60d, 0xff, 0x7f),
    (0xc60e, 0xcf, 0x4d),
    (0xc60f, 0xff, 0x1f),
    (0xc610, 0xff, 0xff),
    (0xc611, 0xff, 0x0f),
    (0xc612, 0x30, 0x10),
    (0xc613, 0xff, 0x3f),
    (0xc614, 0x60, 0x20),
    (0xc615, 0x1a, 0x1a),
    (0xc616, 0x06, 0x06),
    (0xc617, 0xff, 0xff),
    (0xd101, 0xff, 0xf0),
];

/// Registers where every writable bit was flipped during playback with no visible effect on the
/// speaker drive, the V/I sense data or the status registers (at -48 dBFS effective level).
#[rustfmt::skip]
pub const NO_VISIBLE_EFFECT: &[u32] = &[
    0xc014, 0xc015, 0xc016, 0xc017, 0xc021, 0xc024, 0xc030, 0xc032, 0xc050, 0xc051, 0xc052, 0xc053,
    0xc054, 0xc055, 0xc060, 0xc073, 0xc094, 0xc102, 0xc106, 0xc200, 0xc201, 0xc202, 0xc606, 0xc607,
    0xc608, 0xc609, 0xc60a, 0xc60d, 0xc610, 0xc611, 0xc613, 0xc617,
];

/// Multi-byte blocks that are better described as a whole.
#[rustfmt::skip]
pub static BLOCKS: &[(u32, u32, &str, crate::Sources)] = &[
    (0x3203, 0x320e, "SoundWire data-port block, upstream readable (rt1318: 0x3203 = SAPU_SM, default 0x01)", U.with(B)),
    (0xc203, 0xc252, "biquads L1 L2 R1 R2: 5 x BE32 Q4.27 (b0 b1 b2 a1 a2) each", V.with(M)),
    (0xc261, 0xc270, "four BE32 Q4.27 gains (pre/post L/R?)", V.with(I)),
    (0xc303, 0xc352, "second biquad bank L3 L4 R3 R4", V.with(I)),
    (0xc380, 0xc3a3, "DRC records, 9 bytes each (DRC1 L/R, DRC2 L/R)", V.with(I)),
    (0xc700, 0xc7b4, "PLL/analog blocks, 6 bytes at a 0x10 stride", B.with(I)),
];

/// The EQ/DRC block (`0xc200-0xc3a3`): layout and coefficient format.
///
/// Evidence (`regmap/HW-EQ.md` §5.2, `RT1316-REGISTERS.md` §8): the format is fixed by vendor data
/// (decoded SKU filters have exact DC/Nyquist gain) and upstream's
/// `soc_sdw_rt_amp_coeff_tables.h`; the L/R and bank roles are inferred. On MS-16V5 Windows
/// writes nothing here (identity biquads, `EQ_EN` = 0): its voicing runs in the APO.
pub mod eq {
    use crate::Sources;
    use crate::s::{I, M, U, V};

    /// 1.0 in Q4.27.
    pub const Q4_27_ONE: u32 = 0x0800_0000;
    /// Bytes per biquad: five big-endian 32-bit words `b0 b1 b2 a1 a2`.
    pub const BQ_STRIDE: u32 = 20;
    /// Byte registers of one 32-bit word; written most significant byte first.
    pub const WORD_BYTES: u32 = 4;

    /// One biquad slot: first register, name, evidence.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub struct Slot {
        pub base: u32,
        pub name: &'static str,
        pub src: Sources,
    }

    /// Biquad slots, transfer function `(b0 + b1 z^-1 + b2 z^-2) / (1 + a1 z^-1 + a2 z^-2)`.
    #[rustfmt::skip]
    pub static BIQUADS: &[Slot] = &[
        Slot { base: 0xc203, name: "BQ_L1", src: V.with(M) },
        Slot { base: 0xc217, name: "BQ_L2", src: V.with(I) },
        Slot { base: 0xc22b, name: "BQ_R1", src: V.with(I) },
        Slot { base: 0xc23f, name: "BQ_R2", src: V.with(I) },
        Slot { base: 0xc303, name: "BQ_L3", src: V.with(I) },
        Slot { base: 0xc317, name: "BQ_L4", src: I },
        Slot { base: 0xc32b, name: "BQ_R3", src: V.with(I) },
        Slot { base: 0xc33f, name: "BQ_R4", src: I },
    ];

    /// Q4.27 gain words (BE32), probably pre-L, pre-R, post-L, post-R (RT1308 has
    /// `BQ_PRE_VOL_L/R`, `BQ_POST_VOL_L/R`).
    #[rustfmt::skip]
    pub static GAINS: &[Slot] = &[
        Slot { base: 0xc261, name: "EQ_GAIN0", src: V.with(I) },
        Slot { base: 0xc265, name: "EQ_GAIN1", src: V.with(I) },
        Slot { base: 0xc269, name: "EQ_GAIN2", src: V.with(I) },
        Slot { base: 0xc26d, name: "EQ_GAIN3", src: V.with(I) },
    ];

    /// 9-byte DRC records: BE16 time, BE16 time, BE16 0, threshold, threshold, mode.
    #[rustfmt::skip]
    pub static DRC: &[Slot] = &[
        Slot { base: 0xc380, name: "DRC1_L", src: V.with(I) },
        Slot { base: 0xc389, name: "DRC1_R", src: V.with(I) },
        Slot { base: 0xc392, name: "DRC2_L", src: V.with(I) },
        Slot { base: 0xc39b, name: "DRC2_R", src: V.with(I) },
    ];
    /// Bytes per DRC record.
    pub const DRC_LEN: u32 = 9;

    /// Control bytes: `EQ_CTRL1` (vendor INIT 0xc0, default 0x40), `EQ_EN` (b7/b6, vendor POWERON 0xc0).
    pub const EQ_CTRL1: u32 = 0xc200;
    pub const EQ_EN: u32 = 0xc202;
    /// Sample rate the vendor coefficients are designed for (the amp runs at 48 kHz here).
    pub const DESIGN_RATE_HZ: u32 = 48_000;
    /// Evidence of the coefficient format itself.
    pub const FORMAT_SRC: Sources = V.with(U).with(M);

    /// Q4.27 word to a float.
    #[must_use]
    #[expect(
        clippy::cast_possible_wrap,
        reason = "reinterpreting the 32-bit word as two's complement"
    )]
    pub fn q4_27_to_f64(word: u32) -> f64 {
        f64::from(word as i32) / f64::from(Q4_27_ONE)
    }

    /// Float to a Q4.27 word, rounding to nearest; `None` outside [-16, 16).
    #[must_use]
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "range-checked against i32 first"
    )]
    pub fn f64_to_q4_27(x: f64) -> Option<u32> {
        let v = (x * f64::from(Q4_27_ONE)).round();
        if !(f64::from(i32::MIN)..=f64::from(i32::MAX)).contains(&v) {
            return None;
        }
        Some(v as i64 as i32 as u32)
    }

    /// Register image of one biquad `[b0, b1, b2, a1, a2]`, in write order (address `base + i`).
    #[must_use]
    pub fn biquad_bytes(c: [f64; 5]) -> Option<[u8; BQ_STRIDE as usize]> {
        let mut out = [0u8; BQ_STRIDE as usize];
        for (i, x) in c.iter().enumerate() {
            out[i * 4..i * 4 + 4].copy_from_slice(&f64_to_q4_27(*x)?.to_be_bytes());
        }
        Some(out)
    }

    /// Inverse of [`biquad_bytes`].
    #[must_use]
    pub fn biquad_from_bytes(b: &[u8; BQ_STRIDE as usize]) -> [f64; 5] {
        let mut c = [0.0; 5];
        for (i, x) in c.iter_mut().enumerate() {
            *x = q4_27_to_f64(u32::from_be_bytes(b.as_chunks::<4>().0[i]));
        }
        c
    }

    /// The identity biquad (power-on default of every slot).
    pub const IDENTITY: [f64; 5] = [1.0, 0.0, 0.0, 0.0, 0.0];
}

/// Register writes that come from upstream's `SoundWire` setup and must not be copied to the I2S
/// configuration.
#[rustfmt::skip]
pub const SDW_ONLY_WRITES: &[(u32, u8)] = &[
    (0x2232, 0x80), (0xc001, 0x45), (0xc00b, 0x30), (0xc00f, 0x01), (0xc050, 0x83), (0xc090, 0xb0),
    (0xc09c, 0x7b), (0xc0a3, 0x71), (0xc0b0, 0x77), (0xc60b, 0x10), (0xd101, 0xf0), (0xd103, 0x9b),
];

#[cfg(test)]
mod tests {
    use super::*;
    use crate::find;

    #[test]
    fn sense_enable_decodes() {
        let r = find(REGS, addr::IV_TX_CTRL).expect("c091 in table");
        let f: Vec<_> = r.decode(0x11).collect();
        assert_eq!(f[0].field.name, "SENSE_EN");
        assert_eq!(f[0].value, 1);
        assert_eq!(f[0].name.map(|v| v.name), Some("sense output live"));
        assert_eq!(u32::from(iv_tx::SENSE_EN), 1 << f[0].field.lsb);
    }

    #[test]
    fn power_status() {
        assert_eq!(0x71 & pwr::ST_SIGNAL, pwr::ST_SIGNAL);
        assert_eq!(0x61 & pwr::ST_SIGNAL, 0);
        assert_eq!(0x61 & (pwr::ST_ON | pwr::ST_ACTIVE), 0x61);
    }

    #[test]
    fn table_sorted_unique_and_fields_fit() {
        for w in REGS.windows(2) {
            assert!(
                w[0].addr < w[1].addr,
                "{:#x} !< {:#x}",
                w[0].addr,
                w[1].addr
            );
        }
        for r in REGS {
            let mut seen = 0u32;
            for f in r.fields {
                assert!(f.msb >= f.lsb, "{} {}", r.name, f.name);
                assert!(f.msb < r.width, "{} {}", r.name, f.name);
                assert_eq!(seen & f.mask(), 0, "{} {} overlaps", r.name, f.name);
                seen |= f.mask();
            }
        }
    }

    #[test]
    fn read_only_fields_match_measured_masks() {
        for w in WRITABLE.windows(2) {
            assert!(w[0].0 < w[1].0);
        }
        for &(addr, tested, writable) in WRITABLE {
            let Some(r) = find(REGS, addr) else { continue };
            for f in r.fields.iter().filter(|f| f.name.starts_with("RO")) {
                let m = u8::try_from(f.mask()).expect("byte register");
                assert_eq!(
                    m & tested & writable,
                    0,
                    "{} {} claims RO but bits read back",
                    r.name,
                    f.name
                );
            }
        }
    }

    #[test]
    fn protection_active_flag_decodes() {
        let r = find(REGS, 0xc082).expect("c082 in table");
        for (value, active) in [(0x3b, 0), (0xbb, 1)] {
            let f: Vec<_> = r.decode(value).collect();
            assert_eq!(f[0].field.name, "PROT_ACTIVE");
            assert_eq!(f[0].value, active);
        }
    }

    #[test]
    fn eq_layout_and_format() {
        // Slots are contiguous 20-byte biquads inside the documented blocks.
        for w in eq::BIQUADS.windows(2) {
            assert!(w[0].base < w[1].base);
        }
        assert_eq!(eq::BIQUADS[1].base - eq::BIQUADS[0].base, eq::BQ_STRIDE);
        assert_eq!(eq::BIQUADS[3].base + eq::BQ_STRIDE - 1, 0xc252);
        assert_eq!(eq::BIQUADS[7].base + eq::BQ_STRIDE - 1, 0xc352);
        assert_eq!(eq::DRC[3].base + eq::DRC_LEN - 1, 0xc3a3);
        assert_eq!(eq::GAINS[3].base + 3, 0xc270);
        // Identity: b0 = 0x08000000 big endian, rest zero (the live default).
        let id = eq::biquad_bytes(eq::IDENTITY).expect("in range");
        assert_eq!(&id[..4], &[0x08, 0, 0, 0]);
        assert!(id[4..].iter().all(|&b| b == 0));
        // Round trip of a synthetic 2nd-order low-pass (RBJ, 1 kHz, Q 0.707, 48 kHz): DC gain 1.
        let w0 = 2.0 * std::f64::consts::PI * 1000.0 / 48_000.0;
        let alpha = w0.sin() / (2.0 * 0.707);
        let a0 = 1.0 + alpha;
        let b0 = (1.0 - w0.cos()) / 2.0 / a0;
        let c = [b0, 2.0 * b0, b0, -2.0 * w0.cos() / a0, (1.0 - alpha) / a0];
        let back = eq::biquad_from_bytes(&eq::biquad_bytes(c).expect("in range"));
        let dc = (back[0] + back[1] + back[2]) / (1.0 + back[3] + back[4]);
        assert!((dc - 1.0).abs() < 1e-5, "dc {dc}");
        assert_eq!(eq::f64_to_q4_27(-1.0), Some(0xf800_0000));
        assert_eq!(eq::f64_to_q4_27(16.0), None);
        assert!(find(REGS, 0xc201).is_some() && find(REGS, 0xc388).is_some());
    }

    #[test]
    fn gain_step() {
        assert!((gain_delta_db(0xef, 0xf7) - 3.0).abs() < 1e-6);
    }
}
