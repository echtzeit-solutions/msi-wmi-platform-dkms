//! A simulated Realtek codec with an I2C bridge and amps, for tests.
//!
//! Available with feature `testutil`. Mirrors behaviour observed on ALC274
//! hardware: the start bit self-clears when a transaction completes and absent
//! slaves read all-ones.

use std::collections::HashMap;

use crate::layout::{ALC225, BridgeLayout, CTRL_BUSY, CTRL_GO, Width};
use crate::verb::{CoefVerb, Verb, hi16, lo16};

#[derive(Debug, Clone)]
pub struct SimCodec {
    layout: &'static BridgeLayout,
    vendor_device: u32,
    subsystem: u32,
    busy: bool,
    index: u16,
    coefs: HashMap<u16, u16>,
    /// `(slave7, register) -> value`; a slave exists once it has any register.
    amp: HashMap<(u16, u32), u32>,
    /// `(slave7, register, written, stored)` for registers with write-only bits.
    readback: Vec<(u16, u32, u32, u32)>,
}

impl SimCodec {
    /// ALC274 (1462:131e) with an RT1316 at 7-bit 0x10 holding its ID registers.
    #[must_use]
    pub fn alc274_rt1316() -> Self {
        Self {
            layout: &ALC225,
            vendor_device: 0x10ec_0274,
            subsystem: 0x1462_131e,
            busy: false,
            index: 0,
            coefs: HashMap::new(),
            amp: [((0x10, 0xc170), 0x10ec), ((0x10, 0xc172), 0x1316)].into(),
            // Power register: bit 4 is a write strobe; off reads 0 (hardware).
            readback: vec![(0x10, 0xc09c, 0x71, 0x61), (0x10, 0xc09c, 0x70, 0x00)],
        }
    }

    #[must_use]
    pub const fn with_codec(mut self, vendor_device: u32, subsystem: u32) -> Self {
        self.vendor_device = vendor_device;
        self.subsystem = subsystem;
        self
    }

    /// Sets an amp register (creating the slave).
    #[must_use]
    pub fn with_reg(mut self, slave7: u16, reg: u32, value: u32) -> Self {
        self.amp.insert((slave7, reg), value);
        self
    }

    /// Sets a COEF to an initial value.
    #[must_use]
    pub fn with_coef(mut self, index: u16, value: u16) -> Self {
        self.coefs.insert(index, value);
        self
    }

    /// The control COEF always reads busy.
    #[must_use]
    pub const fn busy(mut self) -> Self {
        self.busy = true;
        self
    }

    /// Current value of an amp register.
    #[must_use]
    pub fn reg(&self, slave7: u16, reg: u32) -> Option<u32> {
        self.amp.get(&(slave7, reg)).copied()
    }

    fn coef(&self, index: u16) -> u16 {
        self.coefs.get(&index).copied().unwrap_or_default()
    }

    fn transaction(&mut self, ctrl_word: u16) {
        let c = self.layout.coef;
        let Some(ctrl) = self.layout.parse_ctrl(ctrl_word) else {
            return;
        };
        let slave = self.coef(c.slave);
        let hi = match (ctrl.addr, c.reg_hi) {
            (Width::Four, Some(r)) => u32::from(self.coef(r)) << 16,
            _ => 0,
        };
        let addr = hi | u32::from(self.coef(c.reg));
        let present = self.amp.keys().any(|(s, _)| *s == slave);
        if ctrl.read {
            let value = if present {
                self.amp.get(&(slave, addr)).copied().unwrap_or_default()
            } else {
                0xffff_ffff
            };
            self.coefs.insert(c.rdata_lo, lo16(value));
            self.coefs.insert(c.rdata_hi, hi16(value));
        } else if present {
            let data = u32::from(self.coef(c.wdata_hi)) << 16 | u32::from(self.coef(c.wdata_lo));
            let stored = self
                .readback
                .iter()
                .find(|&&(s, r, w, _)| (s, r, w) == (slave, addr, data))
                .map_or(data, |&(.., read)| read);
            self.amp.insert((slave, addr), stored);
        }
        self.coefs
            .insert(c.ctrl, ctrl_word & !self.layout.ctrl.start);
    }

    /// Answers one verb.
    pub fn step(&mut self, v: Verb) -> u32 {
        match (v.nid, v.cmd >> 8, v.coef()) {
            (0, 0xf00, _) => self.vendor_device,
            (1, 0xf20, _) => self.subsystem,
            (_, _, Some(CoefVerb::SetIndex(i))) => {
                self.index = i;
                0
            }
            (_, _, Some(CoefVerb::SetValue(value))) => {
                let index = self.index;
                self.coefs.insert(index, value);
                self.index += 1;
                if index == self.layout.coef.ctrl && value & CTRL_GO != 0 {
                    self.transaction(value);
                }
                0
            }
            (_, _, Some(CoefVerb::GetValue)) => {
                let busy = if self.busy && self.index == self.layout.coef.ctrl {
                    CTRL_BUSY
                } else {
                    0
                };
                u32::from(self.coef(self.index) | busy)
            }
            _ => 0,
        }
    }

    /// The simulator as a [`crate::Mock`] responder.
    pub fn into_fn(mut self) -> impl FnMut(Verb) -> u32 {
        move |v| self.step(v)
    }
}
