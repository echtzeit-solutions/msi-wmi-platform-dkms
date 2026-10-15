//! Named register sequences for the MS-16V5 (SSID 1462:131e): the vendor `INIT`, power, mode
//! and protection events, composed from field constants instead of raw bytes.
//!
//! The kernel side codec driver (`rt1316_hda.c`, `rt1316_init_seq`) carries the same table with
//! the same names; the test in `rtk-tool` checks [`INIT`] against the vendor tuning data.
//! Bits only ever seen set by the vendor (no measured effect) are grouped as `*_VENDOR`.

use super::addr;

/// One byte write to the amplifier.
pub type Write = (u32, u8);

/// Register addresses of the init sequence that [`addr`] does not name.
pub mod reg {
    pub const CLK2: u32 = 0xc003;
    pub const CLK3: u32 = 0xc004;
    pub const CLK4: u32 = 0xc005;
    pub const CLK5: u32 = 0xc006;
    pub const CLK6: u32 = 0xc007;
    pub const CLK7: u32 = 0xc008;
    pub const CLK8: u32 = 0xc009;
    pub const CLK_EN1: u32 = 0xc00a;
    pub const CLK_EN6: u32 = 0xc00f;
    pub const I_SENSE_CFG: u32 = 0xc020;
    pub const I_SENSE_C022: u32 = 0xc022;
    pub const V_SENSE_CFG: u32 = 0xc023;
    pub const V_SENSE_C025: u32 = 0xc025;
    pub const CTRL_C050: u32 = 0xc050;
    pub const CTRL_C051: u32 = 0xc051;
    pub const CTRL_C052: u32 = 0xc052;
    pub const CTRL_C053: u32 = 0xc053;
    pub const CTRL_C054: u32 = 0xc054;
    pub const SIL_DET: u32 = 0xc093;
    pub const SIL_DET2: u32 = 0xcf02;
    pub const MUTE_C0A2: u32 = 0xc0a2;
    pub const SENSE_CFG_L: u32 = 0xc602;
    pub const SENSE_CFG_R: u32 = 0xc603;
    pub const PROT_C60B: u32 = 0xc60b;
    pub const PROT_C60C: u32 = 0xc60c;
    pub const PATH_C612: u32 = 0xc612;
    pub const PROT_C614: u32 = 0xc614;
    pub const PROT_C615: u32 = 0xc615;
    pub const PROT_C616: u32 = 0xc616;
    pub const PROT_C617: u32 = 0xc617;
    pub const ANA_C730: u32 = 0xc730;
    pub const D101: u32 = 0xd101;
}

/// `CLK1`: PLL input BCLK1, system clock MCLK (RT1318 encodings, unverified on RT1316).
pub mod clk1 {
    pub const PLL_IN_BCLK1: u8 = 1 << 4;
    pub const SYSCLK_MCLK: u8 = 4;
}

/// `CLK3`: both AD stereo filter dividers at code 1.
pub const CLK3_AD_STO_DIV2: u8 = 0x11;
/// `CLK6`: sense ADC divider enable (clear: I at half frequency, V lost).
pub const CLK6_DIV_EN: u8 = 1 << 4;
pub const CLK6_VENDOR: u8 = 1 << 0;
/// `CLK7`: I and V sense filter clock ratio 1 (0x22 on dual-amp SKUs).
pub const CLK7_DIV1: u8 = 0x11;

/// `CLK_EN1` block enables.
pub mod clk_en1 {
    /// Clearing either bit stops the playback path.
    pub const PLAY: u8 = (1 << 7) | (1 << 4);
    /// Clearing either bit zeroes the sense output.
    pub const SENSE: u8 = (1 << 6) | (1 << 3);
}

/// `CLK_EN2` clock enables.
pub mod clk_en2 {
    pub const VENDOR: u8 = (1 << 7) | (1 << 5) | (1 << 4) | 0x07;
    /// Set by `PROTECTION_ON`/`OFF`.
    pub const PROT: u8 = 1 << 3;
}

/// `CLK_EN6` block enables.
pub mod clk_en6 {
    /// Clear: V lost, I replaced by an internal ~7.9 kHz signal.
    pub const V_SENSE: u8 = 1 << 7;
    pub const PLAY: u8 = (1 << 5) | (1 << 0);
    pub const SENSE: u8 = 1 << 4;
    pub const VENDOR: u8 = (1 << 6) | 0x06;
}

/// `I_SENSE_C022` / `V_SENSE_C025`: bit 7 clear or bit 5 set corrupts the sense data.
pub const SENSE_C02X_VENDOR: u8 = (1 << 7) | (1 << 6) | (1 << 4) | 0x06;

/// `DAI_CTRL1`: sense transmit interface.
pub mod dai_ctrl1 {
    pub const TX_FMT: u8 = 1 << 7;
    pub const VENDOR: u8 = 1 << 2;
    pub const TX_I_EN: u8 = 1 << 1;
    pub const TX_V_EN: u8 = 1 << 0;
}

/// `IV_TX_CTRL` slot fields; the enable is [`super::iv_tx::SENSE_EN`].
pub mod iv_tx_slot {
    /// I sense in slots 0/1 (bits 3:2 = 0).
    pub const I_SLOT0: u8 = 0;
    /// V sense in slots 0/1 (bits 1:0 = 1).
    pub const V_SLOT0: u8 = 1;
}

/// `SIL_DET` bit 7: silence detection enable. Disabling silence detection takes both
/// writes of [`SILENCE_DETECT_OFF`]; with it on, a low tone after silence stays muted.
pub const SIL_DET_EN: u8 = 1 << 7;
/// `SIL_DET2` bit 4: set (with `SIL_DET_EN` clear) to turn silence detection off.
pub const SIL_DET2_OFF: u8 = 1 << 4;
pub const PWR_STATUS_VENDOR: u8 = 1 << 7;
pub const MUTE_C0A2_VENDOR: u8 = 1 << 0;
/// `SENSE_CFG_L/R` bits 2:0 = 7: normal I sense.
pub const SENSE_CFG_I_NORMAL: u8 = 0x07;
/// `IV_MIX`: all four path switches on (bits 3:0 clear, inverted), bits 7:4 as vendor.
pub const IV_MIX_VENDOR: u8 = 0xf0;

/// `PROT_C60B`.
pub mod prot_c60b {
    /// Both set: real V/I; clearing either injects an internal ~10 kHz signal.
    pub const SENSE_SRC: u8 = 0xc0;
    pub const VENDOR: u8 = 0x3f;
}

/// `PROT_C60C` per-channel output drive.
pub mod prot_c60c {
    pub const R_DRIVE: u8 = 1 << 2;
    pub const L_DRIVE: u8 = 1 << 1;
    pub const VENDOR: u8 = (1 << 5) | (1 << 4) | (1 << 0);
}

/// `PROT_EN`: bit 2 = full output (clear: about 6.3 dB lower), bit 0 vendor.
pub const PROT_EN_ON: u8 = (1 << 2) | (1 << 0);

/// `PATH_C612`.
pub mod path_c612 {
    /// Clear: no audio reaches the amplifier.
    pub const RX_EN: u8 = 1 << 4;
    pub const VENDOR: u8 = 0x06;
}

/// Gain presets of the vendor tuning for 1462:131e (`BASIC_MODE`, `ADVANCE_MODE`).
pub const GAIN_BASIC: u8 = 0xef;
pub const GAIN_ADVANCE: u8 = 0xf7;

/// `DAI_CTRL1` value of the sense transmit setup.
pub const DAI_CTRL1_TX: u8 =
    dai_ctrl1::TX_FMT | dai_ctrl1::VENDOR | dai_ctrl1::TX_I_EN | dai_ctrl1::TX_V_EN;
/// `IV_TX_CTRL` value of the sense transmit setup.
pub const IV_TX_CTRL_TX: u8 = super::iv_tx::SENSE_EN | iv_tx_slot::I_SLOT0 | iv_tx_slot::V_SLOT0;

/// The vendor `INIT`, in the vendor's order. It ends with the amplifier switched on.
#[rustfmt::skip]
pub static INIT: &[Write] = &[
    (addr::RESET, 0x01),
    (addr::CLK1, clk1::PLL_IN_BCLK1 | clk1::SYSCLK_MCLK),
    (reg::CLK2, 0x00),
    (reg::CLK3, CLK3_AD_STO_DIV2),
    (reg::CLK4, 0x00),
    (reg::CLK5, 0x00),
    (reg::CLK6, CLK6_DIV_EN | CLK6_VENDOR),
    (reg::CLK7, CLK7_DIV1),
    (reg::CLK8, 0x00),
    (reg::ANA_C730, 0x06),
    (reg::PATH_C612, path_c612::RX_EN | path_c612::VENDOR),
    (reg::CLK_EN6, clk_en6::V_SENSE | clk_en6::PLAY | clk_en6::SENSE | clk_en6::VENDOR),
    (reg::CLK_EN1, clk_en1::PLAY | clk_en1::SENSE),
    (addr::CLK_EN2, clk_en2::VENDOR),
    (reg::PROT_C60B, prot_c60b::SENSE_SRC | prot_c60b::VENDOR),
    (reg::PROT_C60C, prot_c60c::R_DRIVE | prot_c60c::L_DRIVE | prot_c60c::VENDOR),
    (addr::IV_MIX, IV_MIX_VENDOR),
    (reg::I_SENSE_CFG, 0x00),
    (reg::I_SENSE_C022, SENSE_C02X_VENDOR),
    (reg::V_SENSE_CFG, 0x00),
    (reg::V_SENSE_C025, SENSE_C02X_VENDOR),
    (reg::SENSE_CFG_L, SENSE_CFG_I_NORMAL),
    (reg::SENSE_CFG_R, SENSE_CFG_I_NORMAL),
    (reg::D101, 0x00),
    (reg::SIL_DET, SIL_DET_EN),
    (addr::DAI_CTRL1, DAI_CTRL1_TX),
    (addr::IV_TX_CTRL, IV_TX_CTRL_TX),
    (reg::PROT_C614, 0x20),
    (reg::PROT_C615, 0x0a),
    (reg::PROT_C616, 0x02),
    (reg::PROT_C617, 0x00),
    (reg::CTRL_C050, 0x80),
    (reg::CTRL_C051, 0x7f),
    (reg::CTRL_C052, 0x00),
    (reg::CTRL_C053, 0x70),
    (reg::CTRL_C054, 0x00),
    (reg::MUTE_C0A2, MUTE_C0A2_VENDOR),
    (addr::PWR_STATUS, PWR_STATUS_VENDOR),
    (addr::PWR_CTRL, super::pwr::ON),
];

/// `POWERON` / `POWEROFF`.
pub static POWER_ON: &[Write] = &[(addr::PWR_CTRL, super::pwr::ON)];
pub static POWER_OFF: &[Write] = &[(addr::PWR_CTRL, super::pwr::OFF)];

/// `PROTECTION_ON`; the vendor `PROTECTION_OFF` writes the same bytes.
#[rustfmt::skip]
pub static PROTECTION: &[Write] =
    &[(addr::CLK_EN2, clk_en2::VENDOR | clk_en2::PROT), (addr::PROT_EN, PROT_EN_ON)];

/// Silence detection off and on again, as the vendor driver's `RtkAmp_SetSilenceDetect` does
/// around an R0 calibration (measured: both writes are needed).
#[rustfmt::skip]
pub static SILENCE_DETECT_OFF: &[Write] = &[(reg::SIL_DET, 0x00), (reg::SIL_DET2, SIL_DET2_OFF)];
#[rustfmt::skip]
pub static SILENCE_DETECT_ON: &[Write] = &[(reg::SIL_DET, SIL_DET_EN), (reg::SIL_DET2, 0x00)];

/// `BASIC_MODE`: sense transmit setup and the Basic gain.
#[rustfmt::skip]
pub static BASIC_MODE: &[Write] = &[
    (addr::DAI_CTRL1, DAI_CTRL1_TX),
    (addr::IV_TX_CTRL, IV_TX_CTRL_TX),
    (addr::DAC_GAIN_L, GAIN_BASIC),
    (addr::DAC_GAIN_R, GAIN_BASIC),
];

/// `ADVANCE_MODE`: as Basic with the gain 3 dB higher.
#[rustfmt::skip]
pub static ADVANCE_MODE: &[Write] = &[
    (addr::DAI_CTRL1, DAI_CTRL1_TX),
    (addr::IV_TX_CTRL, IV_TX_CTRL_TX),
    (addr::DAC_GAIN_L, GAIN_ADVANCE),
    (addr::DAC_GAIN_R, GAIN_ADVANCE),
];

#[cfg(test)]
mod tests {
    use super::*;
    use crate::find;
    use crate::rt1316::{REGS, WRITABLE};

    /// The `INIT` bytes of the vendor tuning for 1462:131e (`rtk fw-dump`), as a fixed
    /// reference for builds without the DAT.
    #[rustfmt::skip]
    const VENDOR_INIT: &[Write] = &[
        (0x0000, 0x01), (0xc001, 0x14), (0xc003, 0x00), (0xc004, 0x11), (0xc005, 0x00),
        (0xc006, 0x00), (0xc007, 0x11), (0xc008, 0x11), (0xc009, 0x00), (0xc730, 0x06),
        (0xc612, 0x16), (0xc00f, 0xf7), (0xc00a, 0xd8), (0xc00b, 0xb7), (0xc60b, 0xff),
        (0xc60c, 0x37), (0xc605, 0xf0), (0xc020, 0x00), (0xc022, 0xd6), (0xc023, 0x00),
        (0xc025, 0xd6), (0xc602, 0x07), (0xc603, 0x07), (0xd101, 0x00), (0xc093, 0x80),
        (0xc090, 0x87), (0xc091, 0x11), (0xc614, 0x20), (0xc615, 0x0a), (0xc616, 0x02),
        (0xc617, 0x00), (0xc050, 0x80), (0xc051, 0x7f), (0xc052, 0x00), (0xc053, 0x70),
        (0xc054, 0x00), (0xc0a2, 0x01), (0xc09d, 0x80), (0xc09c, 0x71),
    ];

    #[test]
    fn init_matches_vendor_bytes() {
        assert_eq!(INIT, VENDOR_INIT);
    }

    #[test]
    fn events_match_vendor_bytes() {
        assert_eq!(PROTECTION, &[(0xc00b, 0xbf), (0xc60e, 0x05)]);
        assert_eq!(
            BASIC_MODE,
            &[
                (0xc090, 0x87),
                (0xc091, 0x11),
                (0xc012, 0xef),
                (0xc013, 0xef)
            ]
        );
        assert_eq!(
            ADVANCE_MODE,
            &[
                (0xc090, 0x87),
                (0xc091, 0x11),
                (0xc012, 0xf7),
                (0xc013, 0xf7)
            ]
        );
        assert_eq!(POWER_ON, &[(0xc09c, 0x71)]);
        assert_eq!(POWER_OFF, &[(0xc09c, 0x70)]);
    }

    #[test]
    fn every_register_is_mapped() {
        for &(reg, _) in INIT.iter().chain(PROTECTION).chain(ADVANCE_MODE) {
            assert!(find(REGS, reg).is_some(), "{reg:#06x} not in REGS");
        }
    }

    /// Bits that are tested read-only must not be set by a named value.
    #[test]
    fn no_value_sets_read_only_bits() {
        for &(reg, val) in INIT.iter().chain(PROTECTION) {
            if let Some(&(_, tested, rw)) = WRITABLE.iter().find(|w| w.0 == reg) {
                let ro = tested & !rw;
                assert_eq!(
                    val & ro,
                    0,
                    "{reg:#06x}={val:#04x} sets read-only bits {ro:#04x}"
                );
            }
        }
    }
}
