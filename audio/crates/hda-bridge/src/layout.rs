//! Per-codec COEF layouts of the Realtek codec-internal I2C master.
//!
//! As assigned by the Windows driver (`RTKVHD64.sys` `FUN_0004aba8`). The
//! control word is `GO | clock | start | (read) | address-width | data-width`;
//! the width codes and start bit differ between codec families. The start bit
//! self-clears when the transaction completes (ALC274 hardware: wrote `0xb037`,
//! read back `0xb017`; firmware leaves `0xb003` after its `0xb023` write).

use serde::Serialize;

use crate::verb::Verb;

pub const CTRL_GO: u16 = 0x8000;
pub const CTRL_BUSY: u16 = 0x4000;
const CTRL_CLOCK_MASK: u16 = 0x3000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
pub enum Width {
    One,
    Two,
    Four,
}

impl Width {
    pub const ALL: [Self; 3] = [Self::One, Self::Two, Self::Four];

    #[must_use]
    pub const fn bytes(self) -> u8 {
        match self {
            Self::One => 1,
            Self::Two => 2,
            Self::Four => 4,
        }
    }

    #[must_use]
    pub const fn from_bytes(bytes: u8) -> Option<Self> {
        match bytes {
            1 => Some(Self::One),
            2 => Some(Self::Two),
            4 => Some(Self::Four),
            _ => None,
        }
    }
}

/// I2C bus clock selector; the driver's parameter 1..=4 maps to bits 13:12 = 3..=0.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
pub struct Clock(u8);

impl Clock {
    /// The setting every observed Windows transaction uses (bits 13:12 = 3).
    pub const DEFAULT: Self = Self(1);

    /// # Errors
    /// Returns the rejected value when outside the driver's 1..=4 range.
    pub const fn new(param: u8) -> Result<Self, u8> {
        if param >= 1 && param <= 4 {
            Ok(Self(param))
        } else {
            Err(param)
        }
    }

    const fn bits(self) -> u16 {
        ((4 - self.0 as u16) << 12) & CTRL_CLOCK_MASK
    }

    const fn from_bits(ctrl: u16) -> Self {
        Self(4 - ((ctrl & CTRL_CLOCK_MASK) >> 12) as u8)
    }
}

/// Transaction shape encoded in the control word.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
pub struct Ctrl {
    pub read: bool,
    pub addr: Width,
    pub data: Width,
    pub clock: Clock,
}

impl Ctrl {
    #[must_use]
    pub const fn new(read: bool, addr: Width, data: Width) -> Self {
        Self {
            read,
            addr,
            data,
            clock: Clock::DEFAULT,
        }
    }

    /// Every read/width combination at `clock`.
    pub fn all(clock: Clock) -> impl Iterator<Item = Self> {
        [false, true].into_iter().flat_map(move |read| {
            Width::ALL.into_iter().flat_map(move |addr| {
                Width::ALL.into_iter().map(move |data| Self {
                    read,
                    addr,
                    data,
                    clock,
                })
            })
        })
    }
}

/// A control value read back from the codec (see [`BridgeLayout::parse_status`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
pub struct Status {
    pub ctrl: Ctrl,
    /// The start bit has self-cleared: the transaction completed.
    pub done: bool,
    pub busy: bool,
}

/// COEF indices of the bridge registers on the vendor widget.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Coefs {
    pub slave: u16,
    /// High 16 bits of a 4-byte register address; `None` if the layout has none.
    pub reg_hi: Option<u16>,
    pub reg: u16,
    pub wdata_hi: u16,
    pub wdata_lo: u16,
    pub ctrl: u16,
    pub rdata_hi: u16,
    pub rdata_lo: u16,
}

/// Control-word field values of a codec family.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct CtrlBits {
    /// Self-clearing start bit (0x20 on the ALC225 family, 0x10 otherwise).
    pub start: u16,
    pub read: u16,
    pub addr2: u16,
    pub addr4: u16,
    pub data2: u16,
    pub data4: u16,
}

const DEFAULT_CTRL: CtrlBits = CtrlBits {
    start: 0x10,
    read: 0x08,
    addr2: 0x01,
    addr4: 0x21,
    data2: 0x02,
    data4: 0x06,
};
const ALC225_CTRL: CtrlBits = CtrlBits {
    start: 0x20,
    read: 0x10,
    addr2: 0x01,
    addr4: 0x03,
    data2: 0x04,
    data4: 0x0c,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct BridgeLayout {
    pub name: &'static str,
    pub coef: Coefs,
    pub ctrl: CtrlBits,
}

/// ALC225/256/274/287/300 (the driver remaps 0x274, 0x296, 0x700 and 0x1220 to 0x225).
pub static ALC225: BridgeLayout = BridgeLayout {
    name: "alc225",
    coef: Coefs {
        slave: 0x24,
        reg_hi: Some(0x25),
        reg: 0x26,
        wdata_hi: 0x27,
        wdata_lo: 0x28,
        ctrl: 0x29,
        rdata_hi: 0x2a,
        rdata_lo: 0x2b,
    },
    ctrl: ALC225_CTRL,
};
/// ALC1220 variant of the 0x225 family (selected on the real codec ID).
pub static ALC1220: BridgeLayout = BridgeLayout {
    name: "alc1220",
    coef: Coefs {
        slave: 0x27,
        reg_hi: Some(0x28),
        reg: 0x29,
        wdata_hi: 0x2a,
        wdata_lo: 0x2b,
        ctrl: 0x2c,
        rdata_hi: 0x2d,
        rdata_lo: 0x2e,
    },
    ctrl: ALC225_CTRL,
};
/// ALC286/298.
pub static ALC298: BridgeLayout = BridgeLayout {
    name: "alc298",
    coef: Coefs {
        slave: 0x22,
        reg_hi: Some(0x89),
        reg: 0x23,
        wdata_hi: 0x24,
        wdata_lo: 0x25,
        ctrl: 0x26,
        rdata_hi: 0x27,
        rdata_lo: 0x28,
    },
    ctrl: DEFAULT_CTRL,
};
/// ALC275.
pub static ALC275: BridgeLayout = BridgeLayout {
    name: "alc275",
    coef: Coefs {
        slave: 0x37,
        reg_hi: None,
        reg: 0x38,
        wdata_hi: 0x2d,
        wdata_lo: 0x2e,
        ctrl: 0x2f,
        rdata_hi: 0x39,
        rdata_lo: 0x3a,
    },
    ctrl: DEFAULT_CTRL,
};

/// Layout for an HDA codec vendor/device ID (e.g. `0x10ec_0274`).
#[must_use]
pub fn for_codec(vendor_device: u32) -> Option<&'static BridgeLayout> {
    if vendor_device >> 16 != 0x10ec {
        return None;
    }
    match vendor_device & 0xffff {
        0x1220 => Some(&ALC1220),
        0x0225 | 0x0256 | 0x0274 | 0x0287 | 0x0296 | 0x0300 | 0x0700 => Some(&ALC225),
        0x0286 | 0x0298 => Some(&ALC298),
        0x0275 => Some(&ALC275),
        _ => None,
    }
}

impl BridgeLayout {
    /// Every COEF index that belongs to the bridge.
    pub fn indices(&self) -> impl Iterator<Item = u16> + use<> {
        let c = self.coef;
        [
            c.slave, c.reg, c.wdata_hi, c.wdata_lo, c.ctrl, c.rdata_hi, c.rdata_lo,
        ]
        .into_iter()
        .chain(c.reg_hi)
    }

    /// Whether writing `index` back restores state: the control COEF would start
    /// a transaction and the read-data COEFs are read-only results.
    #[must_use]
    pub const fn is_restorable(&self, index: u16) -> bool {
        let c = &self.coef;
        index != c.ctrl && index != c.rdata_hi && index != c.rdata_lo
    }

    /// Control word that starts a transaction.
    #[must_use]
    pub const fn ctrl_word(&self, c: Ctrl) -> u16 {
        let b = &self.ctrl;
        let addr = match c.addr {
            Width::One => 0,
            Width::Two => b.addr2,
            Width::Four => b.addr4,
        };
        let data = match c.data {
            Width::One => 0,
            Width::Two => b.data2,
            Width::Four => b.data4,
        };
        let read = if c.read { b.read } else { 0 };
        CTRL_GO | c.clock.bits() | b.start | read | addr | data
    }

    /// Inverse of [`Self::ctrl_word`] for *issued* words (start bit set);
    /// `None` otherwise. A search rather than a field decode because the width
    /// codes overlap.
    #[must_use]
    pub fn parse_ctrl(&self, word: u16) -> Option<Ctrl> {
        if word & CTRL_GO == 0 || word & self.ctrl.start == 0 {
            return None;
        }
        Ctrl::all(Clock::from_bits(word)).find(|&c| self.ctrl_word(c) == word)
    }

    /// Decodes a control value *read back* from the codec: the transaction
    /// shape plus whether it completed (start bit self-cleared) and the BUSY bit.
    #[must_use]
    pub fn parse_status(&self, word: u16) -> Option<Status> {
        let ctrl = self.parse_ctrl((word | self.ctrl.start) & !CTRL_BUSY)?;
        Some(Status {
            ctrl,
            done: word & self.ctrl.start == 0,
            busy: word & CTRL_BUSY != 0,
        })
    }

    /// Verbs for one row of a kernel-patch style mailbox table
    /// (`BANK ADDR HI LO STROBE`); a zero strobe is a plain COEF write `ADDR = LO`.
    #[must_use]
    pub fn mailbox_row(&self, bank: u16, addr: u16, hi: u16, lo: u16, strobe: u16) -> Vec<Verb> {
        if strobe == 0 {
            return vec![Verb::set_coef_index(addr), Verb::set_proc_coef(lo)];
        }
        let mut verbs = Vec::with_capacity(7);
        if let Some(reg_hi) = self.coef.reg_hi {
            verbs.extend([Verb::set_coef_index(reg_hi), Verb::set_proc_coef(bank)]);
        }
        verbs.push(Verb::set_coef_index(self.coef.reg));
        verbs.extend([addr, hi, lo, strobe].map(Verb::set_proc_coef));
        verbs
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn upstream_strobes_decode() {
        // Razer Blade 16 (2025) capture: 4-byte address, 1-byte data write.
        assert_eq!(
            ALC298.ctrl_word(Ctrl::new(false, Width::Four, Width::One)),
            0xb031
        );
        // Razer 2-/4-byte data variants seen in the same table.
        assert_eq!(
            ALC298.parse_ctrl(0xb033),
            Some(Ctrl::new(false, Width::Four, Width::Two))
        );
        assert_eq!(
            ALC298.parse_ctrl(0xb037),
            Some(Ctrl::new(false, Width::Four, Width::Four))
        );
        // Samsung ALC298 amps (upstream alc298_samsung_v2): 2-byte address write.
        assert_eq!(
            ALC298.parse_ctrl(0xb011),
            Some(Ctrl::new(false, Width::Two, Width::One))
        );
        // Completed words read back on ALC274 hardware (start bit self-cleared)
        // are statuses, not issued words.
        let done = |ctrl| {
            Some(Status {
                ctrl,
                done: true,
                busy: false,
            })
        };
        assert_eq!(
            ALC225.parse_status(0xb017),
            done(Ctrl::new(true, Width::Four, Width::Two))
        );
        assert_eq!(
            ALC225.parse_status(0xb003),
            done(Ctrl::new(false, Width::Four, Width::One))
        );
        assert_eq!(ALC225.parse_ctrl(0xb003), None);
        assert_eq!(
            ALC225.parse_status(0xf037),
            Some(Status {
                ctrl: Ctrl::new(true, Width::Four, Width::Two),
                done: false,
                busy: true
            })
        );
        // RT1316 ID read on ALC274 (driver amp scan).
        assert_eq!(
            ALC225.ctrl_word(Ctrl::new(true, Width::Four, Width::Two)),
            0xb037
        );
    }

    #[test]
    fn ctrl_round_trips() {
        for layout in [&ALC225, &ALC298, &ALC1220, &ALC275] {
            for c in Ctrl::all(Clock::DEFAULT) {
                assert_eq!(
                    layout.parse_ctrl(layout.ctrl_word(c)),
                    Some(c),
                    "{}",
                    layout.name
                );
            }
        }
        assert_eq!(ALC225.parse_ctrl(0x0021), None);
    }

    #[test]
    fn widths_and_clock() {
        assert_eq!(Width::from_bytes(4), Some(Width::Four));
        assert_eq!(Width::from_bytes(3), None);
        assert_eq!(Clock::new(4).map(Clock::bits), Ok(0));
        assert_eq!(Clock::new(0), Err(0));
        assert_eq!(Clock::from_bits(0x3000), Clock::DEFAULT);
    }

    #[test]
    fn codec_mapping_and_indices() {
        assert_eq!(for_codec(0x10ec_0274).map(|l| l.name), Some("alc225"));
        assert_eq!(for_codec(0x10ec_0298).map(|l| l.name), Some("alc298"));
        assert_eq!(for_codec(0x10ec_0269), None);
        assert_eq!(for_codec(0x8086_0274), None);
        assert_eq!(ALC225.indices().count(), 8);
        assert_eq!(ALC275.indices().count(), 7);
    }
}
