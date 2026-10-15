//! ALC274 vendor side: COEF registers on the vendor NIDs, the codec-internal I2C master
//! ("bridge"), and the hidden nodes Windows touches.
//!
//! COEF access: `SET_COEF_INDEX` (4-bit verb 0x5, 16-bit index), then `SET_PROC_COEF`
//! (4-bit verb 0x4, 16-bit value; the index auto-increments after a write) or `GET_PROC_COEF`
//! (12-bit verb 0xc00). Whether reads auto-increment on NID 0x20 is untested; every user
//! re-selects the index. The bridge transport itself is implemented in `hda-bridge`; this
//! module names and documents it.

use crate::s::{D, I, M, T, U, X};
use crate::{Access, RegDef, ValueDef, field, field_v, val};

/// Vendor and hidden nodes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum VendorNid {
    /// Vendor processing widget: the main COEF file and the I2C bridge.
    Coef = 0x20,
    /// ALC5505 companion DSP slot. Absent here (`GET_PARAMETER 0` returns 0); the 0x7ff
    /// "function reset" Windows sends first is a no-op.
    Alc5505Dsp = 0x51,
    /// Processing EQ block, left (coefex; see [`proc_eq`]). Used by the vendor driver on the
    /// ALC225 family; never written on MS-16V5. Present on this revision (measured 2026-10-15:
    /// idle `CTRL` = 0x0008, EQ off; `regmap/HW-EQ.md` §7).
    ProcEqL = 0x53,
    /// Processing EQ block, right (coefex; same layout as [`VendorNid::ProcEqL`]).
    ProcEqR = 0x54,
    /// Direct-drive headphone amp (coefex), headset paths only.
    HpAmp = 0x57,
    /// Headphone depop engine (coefex): idx 0 bit 15 starts, idx 1 bit 7 busy.
    HpDepop = 0x58,
    /// Codec 0x245 V/I block; never touched on ALC274.
    Alc245Vi = 0x5c,
}

/// Indices on NID 0x20 with known meaning.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(u16)]
pub enum Coef20 {
    ChipRev = 0x00,
    Misc07 = 0x07,
    AmpCtl = 0x10,
    LdoCtl = 0x1b,
    I2cSlave = 0x24,
    I2cRegHi = 0x25,
    I2cReg = 0x26,
    I2cWdataHi = 0x27,
    I2cWdataLo = 0x28,
    I2cCtrl = 0x29,
    I2cRdataHi = 0x2a,
    I2cRdataLo = 0x2b,
    SilenceDetect = 0x30,
    ViAltRoute = 0x31,
    PdCtl3b = 0x3b,
    UajCtl = 0x45,
    UajDetect = 0x46,
    UajAux = 0x49,
    JdCtl = 0x4a,
    UajMicVref = 0x6b,
    Coef6e = 0x6e,
    HpDepopMode = 0x6f,
    SdAmpCtl = 0x70,
    HwFeatureLevel = 0x82,
}

/// `AmpCtl` (COEF 0x10) bits.
pub mod amp_ctl {
    /// 1: the codec's master amp is controlled by COEF bit 14 (Windows); 0: by the pin EAPD verb
    /// (Linux clears it in `alc_fill_eapd_coef`).
    pub const EAPD_BY_COEF: u16 = 1 << 15;
    /// Amp on while `EAPD_BY_COEF` is set (Windows sets it after amp init and ~0.3 s after each
    /// D0, clears it before amp init and D3). Does not affect V/I.
    pub const AMP_ON: u16 = 1 << 14;
    /// Linux idle value on MS-16V5.
    pub const LINUX_IDLE: u16 = 0x0420;
    /// Windows values: driver start, then amp on.
    pub const WINDOWS_START: u16 = 0x8420;
    pub const WINDOWS_ON: u16 = 0xc420;
}

/// The I2C bridge control word (`I2cCtrl`, COEF 0x29) on the ALC225 family (225 256 274 287 296
/// 300 700).
pub mod i2c_ctrl {
    /// Set in every transaction and in the done status; behaves like a master enable.
    pub const EN: u16 = 1 << 15;
    /// Transfer in progress (read-only).
    pub const BUSY: u16 = 1 << 14;
    /// Bus clock field (bits 13:12); 3 in every observed word (driver parameter 1), 0x3000 is
    /// the idle default.
    pub const CLK_MASK: u16 = 0x3000;
    pub const CLK_SHIFT: u32 = 12;
    /// Start; self-clearing. Done = `START` and `BUSY` both clear.
    pub const START: u16 = 1 << 5;
    /// Read transaction.
    pub const READ: u16 = 1 << 4;
    /// Data width code (bits 3:2): 0 = 1 byte, 1 = 2 bytes, 3 = 4 bytes.
    pub const DATA_W_MASK: u16 = 0x000c;
    pub const DATA_W_SHIFT: u32 = 2;
    /// Address width code (bits 1:0): 0 = 1 byte, 1 = 2 bytes, 3 = 4 bytes.
    pub const ADDR_W_MASK: u16 = 0x0003;

    /// Width code for `bytes` (1, 2 or 4).
    #[must_use]
    pub const fn width_code(bytes: u8) -> Option<u16> {
        match bytes {
            1 => Some(0),
            2 => Some(1),
            4 => Some(3),
            _ => None,
        }
    }

    /// Bytes for a width code.
    #[must_use]
    pub const fn width_bytes(code: u16) -> Option<u8> {
        match code {
            0 => Some(1),
            1 => Some(2),
            3 => Some(4),
            _ => None,
        }
    }

    /// The control word that starts a transaction (clock code 3, as every observed word).
    #[must_use]
    pub const fn start_word(read: bool, addr_bytes: u8, data_bytes: u8) -> Option<u16> {
        let (Some(a), Some(d)) = (width_code(addr_bytes), width_code(data_bytes)) else {
            return None;
        };
        let rw = if read { READ } else { 0 };
        Some(EN | CLK_MASK | START | rw | (d << DATA_W_SHIFT) | a)
    }

    /// Whether a polled status word means the transaction finished.
    #[must_use]
    pub const fn is_done(status: u16) -> bool {
        status & (START | BUSY) == 0
    }
}

#[rustfmt::skip]
const WIDTH: &[ValueDef] = &[val(0, "1 byte", M), val(1, "2 bytes", M), val(3, "4 bytes", M.with(X))];

/// NID 0x20 COEF table.
#[rustfmt::skip]
pub static COEFS: &[RegDef] = &[
    RegDef {
        addr: Coef20::ChipRev as u32,
        name: "ChipRev",
        access: Access::ReadOnly,
        width: 16,
        doc: "Revision/variant code; Linux caches it (alc_get_coef0) and masks it per codec. Windows reads it once at driver start.",
        seen: &[("read", 0x1004)],
        fields: &[],
        src: U.with(T).with(I),
        evidence: "ALC274-COEF-VERBS §1.1",
    },
    RegDef {
        addr: 0x03,
        name: "Coef03",
        access: Access::ReadWrite,
        width: 16,
        doc: "Linux idle 0x0002 (\"power down control\" on ALC282/283). Flipping bits 11:8 broke the capture stream; bits 7:0 had no visible effect on the speaker/sense path. Windows clears bit 10 for its main-output power saving (Coef03 debug string).",
        seen: &[("linux idle", 0x0002)],
        fields: &[field("PD_HI", 11, 8, M, "flipping breaks capture (ADC power-down?)")],
        src: M.with(D).with(X),
        evidence: "bit-flip experiment 2026-10-13 (results-coef.jsonl), RTKVHD64-NAMES §5",
    },
    RegDef {
        addr: 0x05,
        name: "Coef05",
        access: Access::ReadWrite,
        width: 16,
        doc: "Linux idle 0x0700 (\"FIFO and filter clock\" on ALC282/283). Flipping bits 3:0, 11:8 or 15:12 broke the capture stream; bits 7:4 set cut the speaker drive by ~33-44 dB with crosstalk.",
        seen: &[("linux idle", 0x0700)],
        fields: &[field("B7_4", 7, 4, M, "set: speaker drive ~-40 dB, crosstalk")],
        src: M.with(I),
        evidence: "bit-flip experiment 2026-10-13 (results-coef.jsonl)",
    },
    RegDef {
        addr: Coef20::Misc07 as u32,
        name: "Misc07",
        access: Access::Unknown,
        width: 16,
        doc: "Read by Windows at every D0 while probing which COEF controls the master amp (bit 4 is the default candidate) and throws the value away: Alc_GetCoefEapdDesc reads it before switching to the 0x274 descriptor (index 0x10). Measured: setting bits 3:0 stops audio reaching the RT1316 (amp reports silence, sense zero), i.e. the codec's I2S output to the amp; setting bits 7:4 drops the speaker drive by ~31-44 dB.",
        seen: &[("read", 0x8200)],
        fields: &[
            field("B7_4", 7, 4, M, "set: speaker drive ~-35 dB"),
            field("I2S_OUT_CFG", 3, 0, M, "set: no audio reaches the RT1316"),
        ],
        src: M.with(T).with(X),
        evidence: "ALC274-COEF-VERBS §1.1, bit-flip experiment 2026-10-13 (results-coef.jsonl)",
    },
    RegDef {
        addr: 0x09,
        name: "Coef09",
        access: Access::ReadWrite,
        width: 16,
        doc: "Linux idle 0x0021. Flipping bits 7:4 puts the RT1316 into standby (status c09c = 0x01), a second amp-enable path; other nibbles no visible effect.",
        seen: &[("linux idle", 0x0021)],
        fields: &[field("AMP_EN2", 7, 4, M, "flipped: amp standby")],
        src: M,
        evidence: "bit-flip experiment 2026-10-13 (results-coef.jsonl)",
    },
    RegDef {
        addr: 0x0d,
        name: "Coef0d",
        access: Access::Mixed,
        width: 16,
        doc: "Linux idle 0x2420. Writing 1 to bits 7:6 disables the codec's I2S receive (the RT1316 sense return reads zero on ADC 0x07) and LATCHES: the bits stay set whatever is written afterwards. Neither an AFG function reset (verb 0x7ff on NID 0x01), an HDA controller rebind, a shutdown/cold start nor a Windows boot cleared them (the codec keeps its COEF file on standby power); an EC reset (power button held after shutdown) did. Windows was affected the same way: a forced R0 calibration locked to 0 because no sense data arrived (Windows test round 4). Never write them. Bit 5 reads back normally. The latching write was 0x24d0, which also set bit 4, so the triggering bit is not isolated. Upstream calls 0x0d \"Digital Misc control\" on ALC285 (bits 8 and 4 cleared around the HP depop calibration); in Realtek's ALC300/303 combo-jack code bits 7:6 = 01 is headset-detect mode, and unplug clears bits 11:10 before bits 7:6. A CMOS reset after failed POSTs also cleared the latch.",
        seen: &[("linux idle", 0x2420), ("latched", 0x24e0)],
        fields: &[
            field("I2S_RX_DIS", 7, 6, M.with(T), "write-1 latch: disables the I2S receive (sense return), on Linux and Windows; cleared only by an EC reset"),
            field("B5", 5, 5, M, "reads back as written"),
        ],
        src: M.with(T),
        evidence: "bit-flip experiment 2026-10-13 (results-coef.jsonl), Windows test round 4",
    },
    RegDef {
        addr: Coef20::AmpCtl as u32,
        name: "AmpCtl",
        access: Access::ReadWrite,
        width: 16,
        doc: "Master amp control: drives the RT1316's enable (standby) line. Upstream 394c97f8: Windows controls the master amp through a COEF, Linux through EAPD; alc_fill_eapd_coef clears bit 15 on 0x274. Measured: 0x8420 (COEF control, bit 14 clear) and 0x0400 (bit 5 clear) put the amp into standby; 0x0420, 0x4420 and 0xc420 play. Windows writes 0x8420 at start and toggles bit 14 around amp init and D0/D3. Not involved in V/I.",
        seen: &[("linux idle", 0x0420), ("windows start", 0x8420), ("windows on", 0xc420)],
        fields: &[
            field_v("EAPD_BY_COEF", 15, 15, U.with(T).with(X), "master amp by COEF (1) or by pin EAPD (0)", &[
                val(0, "pin EAPD", U), val(1, "COEF bit 14", U),
            ]),
            field("AMP_ON", 14, 14, M.with(T).with(X), "amp enable while EAPD_BY_COEF: 0x8420 puts the RT1316 into standby (status c09c = 0x01), 0xc420 plays"),
            field("B11_8", 11, 8, I, "differs between machines (0x4 here, 0xa on ASUS)"),
            field("B5", 5, 5, M, "must be set: 0x0400 also puts the amp into standby"),
        ],
        src: U.with(T).with(M),
        evidence: "ALC274-COEF-VERBS §1.1, VI-SENSE §7.4/§10",
    },
    RegDef {
        addr: 0x1a,
        name: "Coef1a",
        access: Access::Mixed,
        width: 16,
        doc: "Linux idle 0x83cb. Setting bits 15:12 (0x73cb, read back 0x830b) put the RT1316 into standby and it stayed there after the value was restored, through a driver rebind: speakers silent until an EC reset. Bits 7:4 set (0x8ccb) zeroed the sense data while playback continued. Never write the high nibble. Family evidence (decompile): every value Realtek writes to 0x1a has bit 15 set and none sets bits 14:13 (0x83cb on one machine, 0x8d0b/0x8f4b with a readback check on ALC245/285); 0x73cb did both. A CMOS reset also cleared the latch.",
        seen: &[("linux idle", 0x83cb)],
        fields: &[
            field("AMP_SD_LATCH", 15, 12, M, "written: amp held in standby until an EC reset"),
            field("B7_4", 7, 4, M, "set: sense data zero"),
        ],
        src: M,
        evidence: "bit-flip experiment 2026-10-13 (results-coef-fast.jsonl)",
    },
    RegDef {
        addr: Coef20::LdoCtl as u32,
        name: "LdoCtl",
        access: Access::ReadWrite,
        width: 16,
        doc: "LDO1/LDO2 power switches. AzCALC274_Constructor sets the per-codec LDO descriptor to index 0x1b, LDO1 mask 0x400, LDO2 mask 0x800; Alc274::LDO1LDO2Ctrl sets both on power-up (HardWareInit) and clears both on power-down. Both calls are gated by a per-machine config flag (cfg+0x938 bit 0) that is off here: the Windows boot trace never writes 0x1b. A second path clears only LDO1 when dev+0x41a8 bit 6 is set. Linux idle has both on. Not tried as a way to clear the 0x0d/0x1a latches.",
        seen: &[("linux idle", 0x4e4b)],
        fields: &[
            field("LDO2_ON", 11, 11, X.with(D), "LDO2 enable (descriptor mask 0x800)"),
            field("LDO1_ON", 10, 10, X.with(D), "LDO1 enable (descriptor mask 0x400)"),
        ],
        src: X.with(D),
        evidence: "co-RTKVHD64 c108/005a489c.c:128 (constructor), c108/005a9530.c Alc274_LDO1LDO2Ctrl, c108/005a66fc.c:190; strings Alc274::LDO1LDO2Ctrl, HardWareInit,PowerOn LDO1LDO2",
    },
    RegDef {
        addr: Coef20::I2cSlave as u32,
        name: "I2cSlave",
        access: Access::ReadWrite,
        width: 16,
        doc: "7-bit I2C target address (RT1316: 0x10). Vendor string I2CSlaveID_Idx names the index setting.",
        seen: &[("firmware/rt1316", 0x10)],
        fields: &[field("ADDR7", 6, 0, M.with(T).with(U), "")],
        src: M.with(T).with(U).with(D),
        evidence: "ALC274-COEF-VERBS §2.1",
    },
    RegDef {
        addr: Coef20::I2cRegHi as u32,
        name: "I2cRegHi",
        access: Access::ReadWrite,
        width: 16,
        doc: "Register address bits 31:16 (4-byte addresses). Windows never writes it on this machine (RT1316 addresses are below 0x10000). Vendor string I2CRegAdr_2_Idx.",
        seen: &[("idle", 0x0000)],
        fields: &[],
        src: U.with(D).with(X),
        evidence: "ALC274-COEF-VERBS §2.1",
    },
    RegDef {
        addr: Coef20::I2cReg as u32,
        name: "I2cReg",
        access: Access::ReadWrite,
        width: 16,
        doc: "Register address bits 15:0. Vendor string I2CRegAdr_Idx.",
        seen: &[("firmware residue", 0xc09c)],
        fields: &[],
        src: M.with(T).with(U).with(D),
        evidence: "ALC274-COEF-VERBS §2.1",
    },
    RegDef {
        addr: Coef20::I2cWdataHi as u32,
        name: "I2cWdataHi",
        access: Access::ReadWrite,
        width: 16,
        doc: "Write data bits 31:16. Vendor string I2CWriteData_H_Idx.",
        seen: &[],
        fields: &[],
        src: T.with(U).with(D),
        evidence: "ALC274-COEF-VERBS §2.1",
    },
    RegDef {
        addr: Coef20::I2cWdataLo as u32,
        name: "I2cWdataLo",
        access: Access::ReadWrite,
        width: 16,
        doc: "Write data bits 15:0. Vendor string I2CWriteData_L_Idx.",
        seen: &[],
        fields: &[],
        src: M.with(T).with(U).with(D),
        evidence: "ALC274-COEF-VERBS §2.1",
    },
    RegDef {
        addr: Coef20::I2cCtrl as u32,
        name: "I2cCtrl",
        access: Access::Mixed,
        width: 16,
        doc: "Control and status. Write 0xb023 = 1-byte write to a 4-byte address; 0xb033 / 0xb037 = 1- / 2-byte read. Poll until START and BUSY are clear (0xb034 has been read back with BUSY not yet set). An absent slave completes normally and reads 0xffff. Vendor string I2CCtrlReg_Idx.",
        seen: &[("write", 0xb023), ("read 1B", 0xb033), ("read 2B", 0xb037), ("done", 0xb003), ("idle default", 0x3000)],
        fields: &[
            field("EN", 15, 15, M.with(T).with(I), "set in every transaction and done status"),
            field("BUSY", 14, 14, M.with(T), "transfer in progress (read-only)"),
            field_v("CLK", 13, 12, T.with(X), "bus clock; driver param 1..4 maps to 3..0", &[val(3, "param 1", T)]),
            field("RSVD", 11, 6, T, "always 0"),
            field("START", 5, 5, M.with(T).with(U), "write 1 to start; clears when done"),
            field_v("READ", 4, 4, M.with(T).with(U), "", &[val(0, "write", M), val(1, "read", M)]),
            field_v("DATA_W", 3, 2, M.with(T), "data width", WIDTH),
            field_v("ADDR_W", 1, 0, M.with(T), "address width", WIDTH),
        ],
        src: M.with(T).with(U),
        evidence: "ALC274-COEF-VERBS §2.2",
    },
    RegDef {
        addr: Coef20::I2cRdataHi as u32,
        name: "I2cRdataHi",
        access: Access::ReadOnly,
        width: 16,
        doc: "Read data bits 31:16 (4-byte reads). Vendor string I2CReadData_H_Idx.",
        seen: &[],
        fields: &[],
        src: U.with(D).with(X),
        evidence: "ALC274-COEF-VERBS §2.1",
    },
    RegDef {
        addr: Coef20::I2cRdataLo as u32,
        name: "I2cRdataLo",
        access: Access::ReadOnly,
        width: 16,
        doc: "Read data bits 15:0. Vendor string I2CReadData_L_Idx.",
        seen: &[("absent slave", 0xffff)],
        fields: &[],
        src: M.with(T).with(U).with(D),
        evidence: "ALC274-COEF-VERBS §2.1",
    },
    RegDef {
        addr: 0x2f,
        name: "Coef2f",
        access: Access::Mixed,
        width: 16,
        doc: "Linux idle 0xe280, next to the I2C bridge window. Bits 6:4 read 1 (0xe2f0) since the RT1316 got stuck in standby (see Coef1a) and do not follow writes: most likely a status readback of the amp's enable/standby line rather than a control. Not to be written.",
        seen: &[("linux idle", 0xe280), ("amp stuck in standby", 0xe2f0)],
        fields: &[field("AMP_SD_STATUS", 6, 4, M.with(I), "1 while the amp is held in standby (inferred)")],
        src: M.with(I),
        evidence: "bit-flip experiment 2026-10-13 (results-coef-fast.jsonl)",
    },
    RegDef {
        addr: Coef20::SilenceDetect as u32,
        name: "SilenceDetect",
        access: Access::Mixed,
        width: 16,
        doc: "Codec silence detection: powers the speaker amp down after the output stays below a level for a time. Field names and encodings from the vendor driver's debug formatters (shared with its RT1308 silence-detect code). Every writer is gated off on this machine (needs HwFeatureLevel > 6 or a registry override); idle 0x1000 = off, -84 dB, 80 ms.",
        seen: &[("idle", 0x1000)],
        fields: &[
            field("SD_EN", 15, 15, X, "enable; set with bit 3 by the vendor init (0x8008)"),
            field_v("SD_LEVEL", 14, 12, D.with(X), "silence threshold", &[
                val(0, "-78 dB", D), val(1, "-84 dB", D), val(2, "-90 dB", D), val(3, "-102 dB", D),
                val(4, "-108 dB", D), val(5, "-114 dB", D), val(6, "-126 dB", D), val(7, "-132 dB", D),
            ]),
            field_v("SD_TIME", 10, 8, D.with(X), "detect time", &[
                val(0, "80 ms", D), val(1, "160 ms", D), val(2, "320 ms", D), val(3, "640 ms", D),
                val(4, "1.28 s", D), val(5, "2.56 s", D), val(6, "5.12 s", D), val(7, "0.16 ms (test)", D),
            ]),
            field("SD_B3", 3, 3, X, "set with SD_EN; printed as its own flag (auto power-down?)"),
            field("SD_STATUS", 1, 0, X, "status: amp reported off when SD_EN and both bits set"),
        ],
        src: D.with(X),
        evidence: "co-RTKVHD64 c108/5a8920.c:184-260 (AzCALC274_SilenceDetectCfgGetSet), c06/c5974.c:513/582; regmap/static/ALC274-COEF-REACHABLE.md §3",
    },
    RegDef {
        addr: Coef20::ViAltRoute as u32,
        name: "ViAltRoute",
        access: Access::ReadWrite,
        width: 16,
        doc: "Bit 14 switches the vendor driver's V/I capture to digital ADC 0x0a instead of 0x07 under SKU policy bits that this machine does not have.",
        seen: &[("idle", 0x8400)],
        fields: &[field("VI_ADC_0A", 14, 14, X, "alternate V/I route")],
        src: X.with(T),
        evidence: "VI-SENSE §5.2, ALC274-COEF-VERBS §1.1",
    },
    RegDef {
        addr: Coef20::PdCtl3b as u32,
        name: "PdCtl3b",
        access: Access::ReadWrite,
        width: 16,
        doc: "Bit 15 set at D3 and cleared at D0 on the vendor's combo-jack power branch (off here); idle bit 15 = 0 is the D0 value. The silence-detect init sets bits 15 and 3 (0x8008), also off here.",
        seen: &[("idle", 0x60d9)],
        fields: &[field("PD_B15", 15, 15, X.with(I), "deep power-down at D3 (inferred)")],
        src: X,
        evidence: "co-RTKVHD64 c108/5a66fc.c:280/356, 5a55d8.c:136; regmap/static/ALC274-COEF-REACHABLE.md",
    },
    RegDef {
        addr: Coef20::UajCtl as u32,
        name: "UajCtl",
        access: Access::ReadWrite,
        width: 16,
        doc: "Combo-jack (UAJ) mode. Linux headset-mode tables for 0x274 (only with a headset fixup; not active on 1462:131e).",
        seen: &[("idle", 0x5089)],
        fields: &[
            field_v("MODE", 15, 12, U, "", &[
                val(4, "hp / default / mic-in", U), val(5, "unplugged", U), val(0xd, "detect / CTIA", U), val(0xe, "OMTP", U),
            ]),
            field("STATE", 11, 8, U, "0 idle, 2 unplugged/default/detect, 6 mic-in/CTIA/OMTP"),
            field("B7_0", 7, 0, U, "0x89"),
        ],
        src: U,
        evidence: "ALC274-COEF-VERBS §1.1",
    },
    RegDef {
        addr: Coef20::UajDetect as u32,
        name: "UajDetect",
        access: Access::ReadOnly,
        width: 16,
        doc: "Headset type detection result (alc_determine_headset_type).",
        seen: &[("idle", 0x0004)],
        fields: &[field_v("TYPE", 7, 4, U, "", &[val(0xf, "CTIA headset", U)])],
        src: U,
        evidence: "ALC274-COEF-VERBS §1.1",
    },
    RegDef {
        addr: Coef20::JdCtl as u32,
        name: "JdCtl",
        access: Access::ReadWrite,
        width: 16,
        doc: "Jack detect control; bit 15 pulsed 1 -> 0 resets HP jack detect.",
        seen: &[("idle", 0x201b)],
        fields: &[field("HP_JD_RESET", 15, 15, U, "\"Reset HP JD\"")],
        src: U.with(X),
        evidence: "ALC274-COEF-VERBS §1.1",
    },
    RegDef {
        addr: Coef20::UajMicVref as u32,
        name: "UajMicVref",
        access: Access::ReadWrite,
        width: 16,
        doc: "Linux probe sets bits 4:3 (\"UAJ MIC Vref control by verb\"); the vendor driver sets the same bits. AzCALC274_HardWareInit reads it unconditionally at every D0 and keeps a copy, from which the combo-jack code restores bits 4:3 and the 15:12 state nibble.",
        seen: &[("idle (both OSes)", 0x4278)],
        fields: &[
            field("UAJ_STATE", 15, 12, U.with(X), "5 = unplugged"),
            field("VREF_BY_VERB", 4, 3, U.with(T), "3 = mic Vref controlled by verb"),
        ],
        src: U.with(T),
        evidence: "ALC274-COEF-VERBS §1.1",
    },
    RegDef {
        addr: Coef20::Coef6e as u32,
        name: "Coef6e",
        access: Access::ReadWrite,
        width: 16,
        doc: "Linux alc_fill_eapd_coef writes 0x0c25 at every init on 0x234/0x274 without reading it first. Meaning unknown; Windows does not write it on this SKU. 0x0c25 is a standard Realtek value: the vendor driver writes it, with 0x36/0x26 = 0x5757, on HP smart-amp machines. Safe to keep.",
        seen: &[("linux", 0x0c25)],
        fields: &[],
        src: U.with(X),
        evidence: "ALC274-COEF-VERBS §1.1",
    },
    RegDef {
        addr: Coef20::HpDepopMode as u32,
        name: "HpDepopMode",
        access: Access::ReadWrite,
        width: 16,
        doc: "Headphone depop mode (alc294_hp_init, boot and S4).",
        seen: &[("idle", 0x0c0b)],
        fields: &[field_v("MODE", 3, 0, U, "", &[val(0, "manual", U), val(0xb, "auto", U)])],
        src: U,
        evidence: "ALC274-COEF-VERBS §1.1",
    },
    RegDef {
        addr: Coef20::SdAmpCtl as u32,
        name: "SdAmpCtl",
        access: Access::ReadWrite,
        width: 16,
        doc: "Bit 0: silence detection controls the speaker amp (set while a stream is active and SD owns the amp). With bit 0 clear the vendor driver reports the amp state from AmpCtl bit 14. Gated off here.",
        seen: &[("idle", 0x8000)],
        fields: &[field("SD_OWNS_AMP", 0, 0, X, "")],
        src: X,
        evidence: "co-RTKVHD64 c108/5a8920.c:557 (AzCALC274_SilenceDetectAmpCtl), :175-212; regmap/static/ALC274-COEF-REACHABLE.md",
    },
    RegDef {
        addr: Coef20::HwFeatureLevel as u32,
        name: "HwFeatureLevel",
        access: Access::ReadOnly,
        width: 16,
        doc: "Read once by Windows (AzCALC274_Constructor), beyond the advertised ncoeff (130). A silicon feature level: above 5 sets a chip flag with no consumer found; above 6 marks the codec silence-detect capable (required by every SilenceDetect path). One OEM class also stores registry EnabledBy274Coe82 / SupportSilenceDetection from it. 4 here, so none applies.",
        seen: &[("read", 0x0004)],
        fields: &[],
        src: T.with(X).with(D),
        evidence: "co-RTKVHD64 c108/5a489c.c:136, b001/54c67c.c:1560-1590; regmap/static/ALC274-COEF-REACHABLE.md",
    },
];

/// Processing EQ block on coefex NIDs 0x53 (L) / 0x54 (R) of the ALC225 family.
///
/// Evidence (`regmap/HW-EQ.md` §2, §5.1): RTKVHD64's codec hardware-EQ object (`HwEq_*`, codec ids
/// 0x225/0x255/0x256 on these NIDs; 0x269/0x275 use NID 0x20 indices instead) and the `EqVol` object
/// (`EqVol_*`, COEF 0x82 > 5). ALC274 is in the same family and its chip object toggles
/// `CTRL.EQ_EN` (`AzCALC274_SetN53EqEnable`), but no path that runs on MS-16V5 touches the block
/// (COEF 0x82 = 4, no `RTHWEQ`/`RTEQVOLEX` data, no ALC274 entry in the `HwEq` tables). Upstream
/// Linux uses NID 0x53 idx 1 ("AGC MUX", ALC283) and idx 2 b15 (ALC225/256 init) only.
pub mod proc_eq {
    use crate::s::{I, U, X};
    use crate::{Access, RegDef, Sources, field};

    /// The two NIDs, left first.
    pub const NIDS: [u8; 2] = [0x53, 0x54];
    /// Control word (index 0 on NID 0x53).
    pub const CTRL: u16 = 0x00;
    /// `CTRL` b14: EQ enable. Cleared while coefficients are written, restored after.
    pub const EQ_EN: u16 = 1 << 14;
    /// `CTRL` b15: set after a coefficient load (update strobe, inferred).
    pub const UPDATE: u16 = 1 << 15;
    /// `CTRL` b11: set in the second enable step, cleared 10 ms before `EQ_EN` on disable
    /// (`EqVol`); role unknown.
    pub const CTRL_B11: u16 = 1 << 11;
    /// `EqVol` enable, step 1 (OR-ed into the saved control value): b15 b14 b10 b4:2.
    pub const EQVOL_ON_A: u16 = 0xc41c;
    /// `EqVol` enable, step 2, 10 ms later: b14 b11 b10 b4:2 (b15 dropped).
    pub const EQVOL_ON_B: u16 = 0x4c1c;

    /// 16-bit coefficients are Q2.13 (`HwEq_Q13ToDouble`: x * 2^-13).
    pub const Q13_ONE: i32 = 1 << 13;
    /// 32-bit split coefficients (band types 5/6) are x * 2^-25 (`HwEq_Q25ToDouble`).
    pub const Q25_ONE: i64 = 1 << 25;

    /// Band kinds in the vendor layout tables (`{u16 kind, u16 idx_a, idx_b, idx_c, i32 ok}`).
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    #[repr(u16)]
    pub enum BandKind {
        /// First-order shelf (pole, gain): dB = 20 log10(2g + 1), fc = atan((1-p)/(1+p)) fs/pi.
        Shelf1A = 1,
        /// First-order shelf, other direction.
        Shelf1B = 2,
        /// Three-coefficient band (reversed by `HwEq_RevBand3`).
        Band3 = 3,
        /// Second-order peaking band (three coefficients -> gain, fc, Q).
        Peak = 4,
        /// High halves of a 32-bit three-coefficient band.
        Hi32 = 5,
        /// Low halves of the same band.
        Lo32 = 6,
    }

    /// One band: kind and coefficient indices (0 = unused).
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub struct Band {
        pub kind: BandKind,
        pub idx: [u16; 3],
    }

    const fn b(kind: BandKind, a: u16, m: u16, c: u16) -> Band {
        Band {
            kind,
            idx: [a, m, c],
        }
    }

    /// Index layout the vendor driver uses for ALC225/ALC256 (table 0x196050), per NID.
    #[rustfmt::skip]
    pub static LAYOUT_ALC225_256: &[Band] = &[
        b(BandKind::Shelf1A, 0x03, 0, 0x04),
        b(BandKind::Hi32, 0x05, 0x07, 0x09),
        b(BandKind::Lo32, 0x06, 0x08, 0x0a),
        b(BandKind::Peak, 0x0f, 0x10, 0x11),
        b(BandKind::Peak, 0x12, 0x13, 0x14),
        b(BandKind::Peak, 0x15, 0x16, 0x17),
        b(BandKind::Peak, 0x18, 0x19, 0x1a),
        b(BandKind::Shelf1B, 0x1b, 0, 0x1c),
    ];

    /// Index layout for ALC255 (table 0x195ff0), per NID.
    #[rustfmt::skip]
    pub static LAYOUT_ALC255: &[Band] = &[
        b(BandKind::Shelf1A, 0x03, 0, 0x04),
        b(BandKind::Peak, 0x08, 0x09, 0x0a),
        b(BandKind::Peak, 0x0b, 0x0c, 0x0d),
        b(BandKind::Peak, 0x0e, 0x0f, 0x10),
        b(BandKind::Peak, 0x11, 0x12, 0x13),
        b(BandKind::Shelf1B, 0x14, 0, 0x15),
        b(BandKind::Band3, 0x05, 0x06, 0x07),
    ];

    /// Q2.13 word to a float.
    #[must_use]
    #[expect(
        clippy::cast_possible_wrap,
        reason = "reinterpreting the 16-bit register as two's complement"
    )]
    pub fn q13_to_f64(word: u16) -> f64 {
        f64::from(word as i16) / f64::from(Q13_ONE)
    }

    /// Float to Q2.13 the way the driver does (`HwEq_DoubleToQ13`: round half away, saturate).
    #[must_use]
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "saturated to the i16 range first"
    )]
    pub fn f64_to_q13(x: f64) -> u16 {
        let v = x * f64::from(Q13_ONE);
        if v >= 32766.5 {
            0x7fff
        } else if v <= -32767.5 {
            0x8000
        } else {
            v.round() as i16 as u16
        }
    }

    const SRC_CTRL: Sources = X.with(I);

    /// Known indices (same on 0x53 and 0x54 unless noted).
    #[rustfmt::skip]
    pub static COEFS: &[RegDef] = &[
        RegDef {
            addr: 0x00,
            name: "PEQ_CTRL",
            access: Access::ReadWrite,
            width: 16,
            doc: "NID 0x53 only. HwEq clears b14 before loading coefficients and restores it; EQVol sets b15 after loading and enables with 0xc41c then 0x4c1c (10 ms apart), disables b11 then b14 (10 ms apart). AzCALC274 chip slot 4 writes b14.",
            seen: &[],
            fields: &[
                field("UPDATE", 15, 15, SRC_CTRL, "set after a coefficient load and in enable step 1 (strobe?)"),
                field("EQ_EN", 14, 14, X, "processing EQ enable"),
                field("B11", 11, 11, X, "set in enable step 2, cleared first on disable (EQVol)"),
                field("B10", 10, 10, X, "set in both enable steps (EQVol)"),
                field("B4_2", 4, 2, X, "set in both enable steps (EQVol)"),
            ],
            src: SRC_CTRL,
            evidence: "regmap/HW-EQ.md §5.1 (HwEq_SetEnable 0x49068, EqVol_SetN53Enable 0x4e924c)",
        },
        RegDef {
            addr: 0x01,
            name: "PEQ_AGC_MUX",
            access: Access::ReadWrite,
            width: 16,
            doc: "Upstream ALC283 init: UPDATE_COEFEX(0x53, 0x01, 0x000f, 0x0008) /* AGC MUX */. Not used by the HwEq tables.",
            seen: &[],
            fields: &[field("AGC_MUX", 3, 0, U, "AGC mux select (ALC283)")],
            src: U,
            evidence: "linux alc269.c alc283_coefs",
        },
        RegDef {
            addr: 0x02,
            name: "PEQ_02",
            access: Access::ReadWrite,
            width: 16,
            doc: "Upstream ALC225/256 init pulses b15 (set, then clear: 'Clear bit').",
            seen: &[],
            fields: &[field("CLEAR", 15, 15, U, "pulsed at init")],
            src: U,
            evidence: "linux alc269.c (alc256/alc225 init)",
        },
        RegDef {
            addr: 0x03,
            name: "PEQ_SHELF1_P",
            access: Access::ReadWrite,
            width: 16,
            doc: "First shelf pole (Q2.13) on 225/255/256; EQVol writes it per channel.",
            seen: &[],
            fields: &[],
            src: X,
            evidence: "regmap/HW-EQ.md §5.1",
        },
        RegDef {
            addr: 0x04,
            name: "PEQ_SHELF1_G",
            access: Access::ReadWrite,
            width: 16,
            doc: "First shelf gain term g (Q2.13), dB = 20 log10(2g + 1).",
            seen: &[],
            fields: &[],
            src: X,
            evidence: "regmap/HW-EQ.md §5.1",
        },
        RegDef {
            addr: 0x1b,
            name: "PEQ_1B",
            access: Access::ReadWrite,
            width: 16,
            doc: "Last shelf pole on 225/256 (Shelf1B 0x1b/0x1c); EQVol writes 0x1b-0x1d.",
            seen: &[],
            fields: &[],
            src: X,
            evidence: "regmap/HW-EQ.md §5.1",
        },
        RegDef {
            addr: 0x1c,
            name: "PEQ_1C",
            access: Access::ReadWrite,
            width: 16,
            doc: "Last shelf gain term on 225/256.",
            seen: &[],
            fields: &[],
            src: X,
            evidence: "regmap/HW-EQ.md §5.1",
        },
        RegDef {
            addr: 0x1d,
            name: "PEQ_1D",
            access: Access::ReadWrite,
            width: 16,
            doc: "Written by EQVol after 0x1b/0x1c; outside the HwEq layouts (gain or volume word?).",
            seen: &[],
            fields: &[],
            src: X.with(I),
            evidence: "regmap/HW-EQ.md §5.1",
        },
    ];
}

/// Vendor/non-standard verbs.
pub mod verbs {
    /// 4-bit verbs (16-bit payload).
    pub const SET_COEF_INDEX: u16 = 0x5;
    pub const SET_PROC_COEF: u16 = 0x4;
    /// 12-bit verbs.
    pub const GET_COEF_INDEX: u16 = 0xd00;
    pub const GET_PROC_COEF: u16 = 0xc00;
    /// "Function reset" of the ALC5505 DSP on NID 0x51; Windows sends it first; no-op here.
    pub const CODEC_RESET: u16 = 0x7ff;
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::find;

    #[test]
    fn ctrl_words_match_trace() {
        assert_eq!(i2c_ctrl::start_word(false, 4, 1), Some(0xb023));
        assert_eq!(i2c_ctrl::start_word(true, 4, 1), Some(0xb033));
        assert_eq!(i2c_ctrl::start_word(true, 4, 2), Some(0xb037));
        assert_eq!(i2c_ctrl::start_word(true, 1, 2), Some(0xb034));
        assert_eq!(i2c_ctrl::start_word(true, 2, 2), Some(0xb035));
        assert!(i2c_ctrl::is_done(0xb003));
        assert!(!i2c_ctrl::is_done(0xb034));
        assert!(!i2c_ctrl::is_done(0xf023));
    }

    #[test]
    fn ctrl_decode() {
        let r = find(COEFS, Coef20::I2cCtrl as u32).expect("ctrl");
        let names: Vec<String> = r.decode(0xb037).map(|f| f.to_string()).collect();
        assert!(
            names.contains(&"READ[4:4]=0x1 (read)".to_string()),
            "{names:?}"
        );
        assert!(
            names.contains(&"DATA_W[3:2]=0x1 (2 bytes)".to_string()),
            "{names:?}"
        );
        assert_eq!(r.undocumented_mask(), 0);
    }

    #[test]
    fn table_sorted() {
        for w in COEFS.windows(2) {
            assert!(w[0].addr < w[1].addr);
        }
        for w in proc_eq::COEFS.windows(2) {
            assert!(w[0].addr < w[1].addr);
        }
    }

    #[test]
    fn proc_eq_format() {
        assert_eq!(proc_eq::f64_to_q13(1.0), 0x2000);
        assert_eq!(proc_eq::f64_to_q13(-0.5), 0xf000);
        assert_eq!(proc_eq::f64_to_q13(10.0), 0x7fff);
        assert!((proc_eq::q13_to_f64(0x2000) - 1.0).abs() < 1e-12);
        let ctrl = find(proc_eq::COEFS, u32::from(proc_eq::CTRL)).expect("ctrl");
        let f: Vec<_> = ctrl.decode(u32::from(proc_eq::EQVOL_ON_B)).collect();
        assert!(f.iter().any(|v| v.field.name == "EQ_EN" && v.value == 1));
        assert!(f.iter().any(|v| v.field.name == "UPDATE" && v.value == 0));
        // Every coefficient index used by a layout is unique within it.
        for l in [proc_eq::LAYOUT_ALC225_256, proc_eq::LAYOUT_ALC255] {
            let mut idx: Vec<u16> = l.iter().flat_map(|b| b.idx).filter(|&i| i != 0).collect();
            let n = idx.len();
            idx.sort_unstable();
            idx.dedup();
            assert_eq!(idx.len(), n);
        }
        assert_eq!(VendorNid::ProcEqL as u8, proc_eq::NIDS[0]);
    }
}
