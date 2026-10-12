//! I2C transactions on the codec bridge.
//!
//! [`Encoder`] produces the verb stream the Windows driver emits (batched,
//! relying on COEF index auto-increment after each `SET_PROC_COEF`);
//! [`Decoder`] turns any verb stream (captures, traces) back into transactions.

use std::collections::HashMap;

use serde::Serialize;

use crate::layout::{BridgeLayout, CTRL_BUSY, CTRL_GO, Ctrl, Width};
use crate::verb::{CoefVerb, Verb, hi16, lo16};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Transaction {
    /// Slave value as written to the slave COEF (the driver uses 7-bit addresses).
    pub slave: u16,
    pub addr: u32,
    pub ctrl: Ctrl,
    /// Write payload, or the read result once known.
    pub data: Option<u32>,
}

impl Transaction {
    #[must_use]
    pub const fn write(
        slave: u16,
        addr: u32,
        data: u32,
        addr_width: Width,
        data_width: Width,
    ) -> Self {
        Self {
            slave,
            addr,
            ctrl: Ctrl::new(false, addr_width, data_width),
            data: Some(data),
        }
    }

    #[must_use]
    pub const fn read(slave: u16, addr: u32, addr_width: Width, data_width: Width) -> Self {
        Self {
            slave,
            addr,
            ctrl: Ctrl::new(true, addr_width, data_width),
            data: None,
        }
    }
}

/// When the encoder writes the high-address COEF.
///
/// The Windows batched path (`FUN_0004b748`) only writes it for 4-byte data;
/// both Razer Blade 16 captures write it for every 4-byte-address transaction.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum RegHiPolicy {
    Never,
    /// Matches the observed Windows traffic (default).
    #[default]
    AddrFour,
    /// Literal reading of the decompiled batched path.
    DataFour,
    Always,
}

impl RegHiPolicy {
    const fn applies(self, ctrl: Ctrl) -> bool {
        match self {
            Self::Never => false,
            Self::AddrFour => matches!(ctrl.addr, Width::Four),
            Self::DataFour => matches!(ctrl.data, Width::Four),
            Self::Always => true,
        }
    }
}

/// Encodes transactions, eliding slave and bank writes the codec already
/// holds. Single owner of that cache: call [`Self::invalidate`] whenever
/// anything else touches the bridge COEFs.
#[derive(Debug, Clone)]
pub struct Encoder {
    layout: &'static BridgeLayout,
    policy: RegHiPolicy,
    slave: Option<u16>,
    reg_hi: Option<u16>,
}

impl Encoder {
    #[must_use]
    pub const fn new(layout: &'static BridgeLayout) -> Self {
        Self {
            layout,
            policy: RegHiPolicy::AddrFour,
            slave: None,
            reg_hi: None,
        }
    }

    #[must_use]
    pub const fn with_policy(mut self, policy: RegHiPolicy) -> Self {
        self.policy = policy;
        self
    }

    #[must_use]
    pub const fn layout(&self) -> &'static BridgeLayout {
        self.layout
    }

    /// Forgets cached slave/bank values.
    pub const fn invalidate(&mut self) {
        self.slave = None;
        self.reg_hi = None;
    }

    /// Verbs that start `txn`. Reads end at the control write; polling and
    /// fetching the result need a live transport ([`crate::Bridge`]).
    #[must_use]
    pub fn encode(&mut self, txn: &Transaction) -> Vec<Verb> {
        let c = self.layout.coef;
        let mut out = Vec::new();
        if self.slave != Some(txn.slave) {
            out.extend([
                Verb::set_coef_index(c.slave),
                Verb::set_proc_coef(txn.slave),
            ]);
            self.slave = Some(txn.slave);
        }
        let hi = hi16(txn.addr);
        if let Some(idx) = c.reg_hi
            && self.policy.applies(txn.ctrl)
            && self.reg_hi != Some(hi)
        {
            out.extend([Verb::set_coef_index(idx), Verb::set_proc_coef(hi)]);
            self.reg_hi = Some(hi);
        }
        let mut words = vec![(c.reg, lo16(txn.addr))];
        if !txn.ctrl.read {
            let data = txn.data.unwrap_or(0);
            words.extend([(c.wdata_hi, hi16(data)), (c.wdata_lo, lo16(data))]);
        }
        words.push((c.ctrl, self.layout.ctrl_word(txn.ctrl)));
        let mut index = None;
        for (idx, value) in words {
            if index != Some(idx) {
                out.push(Verb::set_coef_index(idx));
            }
            out.push(Verb::set_proc_coef(value));
            index = Some(idx + 1);
        }
        out
    }
}

/// One item of a decoded verb stream.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub enum Decoded {
    /// A bridge transaction started by a GO write (reads carry no data yet).
    I2c(Transaction),
    /// A read whose result was fetched from the read-data COEFs.
    ReadDone(Transaction),
    /// A COEF write outside the bridge register window.
    Coef { index: u16, value: u16 },
    /// A COEF read with a known response, outside the bridge window.
    CoefRead { index: u16, value: u16 },
    /// Any other verb (pin, amp, EAPD, GPIO, ...).
    Verb(Verb),
}

/// Replays a verb stream against a model of the COEF register file.
#[derive(Debug)]
pub struct Decoder {
    layout: &'static BridgeLayout,
    index: Option<u16>,
    coefs: HashMap<u16, u16>,
    pending_read: Option<Transaction>,
}

impl Decoder {
    #[must_use]
    pub fn new(layout: &'static BridgeLayout) -> Self {
        Self {
            layout,
            index: None,
            coefs: HashMap::new(),
            pending_read: None,
        }
    }

    fn coef(&self, idx: u16) -> u16 {
        self.coefs.get(&idx).copied().unwrap_or(0)
    }

    fn started(&mut self, value: u16) -> Option<Decoded> {
        let c = self.layout.coef;
        let ctrl = self.layout.parse_ctrl(value)?;
        let hi = match (ctrl.addr, c.reg_hi) {
            (Width::Four, Some(r)) => u32::from(self.coef(r)) << 16,
            _ => 0,
        };
        let txn = Transaction {
            slave: self.coef(c.slave),
            addr: hi | u32::from(self.coef(c.reg)),
            ctrl,
            data: (!ctrl.read)
                .then(|| u32::from(self.coef(c.wdata_hi)) << 16 | u32::from(self.coef(c.wdata_lo))),
        };
        self.pending_read = ctrl.read.then_some(txn);
        Some(Decoded::I2c(txn))
    }

    /// Completes a pending read once its low (and, for 4-byte data, high) word was read.
    fn read_result(&mut self, idx: u16) -> Option<Decoded> {
        let c = self.layout.coef;
        let txn = self.pending_read?;
        let four = txn.ctrl.data == Width::Four;
        if !(idx == c.rdata_lo && !four || idx == c.rdata_hi) {
            return None;
        }
        let hi = if four {
            u32::from(self.coef(c.rdata_hi)) << 16
        } else {
            0
        };
        self.pending_read = None;
        Some(Decoded::ReadDone(Transaction {
            data: Some(hi | u32::from(self.coef(c.rdata_lo))),
            ..txn
        }))
    }

    /// Feeds one verb; `response` is the codec's answer when the stream has it.
    pub fn feed(&mut self, verb: Verb, response: Option<u32>) -> Option<Decoded> {
        let Some(coef) = verb.coef() else {
            return Some(Decoded::Verb(verb));
        };
        let c = self.layout.coef;
        match coef {
            CoefVerb::SetIndex(idx) => {
                self.index = Some(idx);
                None
            }
            CoefVerb::SetValue(value) => {
                let idx = self.index?;
                self.coefs.insert(idx, value);
                self.index = Some(idx + 1);
                if idx == c.ctrl && value & CTRL_GO != 0 {
                    return self.started(value);
                }
                (!self.layout.indices().any(|i| i == idx))
                    .then_some(Decoded::Coef { index: idx, value })
            }
            CoefVerb::GetIndex | CoefVerb::GetValue => {
                let (idx, value) = (self.index?, lo16(response?));
                self.coefs.insert(idx, value);
                if idx == c.ctrl && value & CTRL_BUSY == 0 {
                    return None;
                }
                if idx == c.rdata_lo || idx == c.rdata_hi {
                    return self.read_result(idx);
                }
                (!self.layout.indices().any(|i| i == idx))
                    .then_some(Decoded::CoefRead { index: idx, value })
            }
        }
    }

    /// Decodes a whole stream without responses.
    pub fn decode(&mut self, verbs: impl IntoIterator<Item = Verb>) -> Vec<Decoded> {
        verbs
            .into_iter()
            .filter_map(|v| self.feed(v, None))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layout::{ALC225, ALC275, ALC298};

    const fn w41(addr: u32, data: u32) -> Transaction {
        Transaction::write(0x10, addr, data, Width::Four, Width::One)
    }

    fn hv(v: &[Verb]) -> Vec<(u16, u16)> {
        v.iter()
            .map(|v| (lo16(v.cmd >> 8) & 0xf00, v.payload16()))
            .collect()
    }

    #[test]
    fn encodes_razer_style_write() {
        let mut e = Encoder::new(&ALC298);
        let first = e.encode(&w41(0xc000, 0x01));
        // slave, bank (reg_hi), then index 0x23 + addr, hi, lo, strobe.
        assert_eq!(
            hv(&first),
            [
                (0x500, 0x22),
                (0x400, 0x10),
                (0x500, 0x89),
                (0x400, 0),
                (0x500, 0x23),
                (0x400, 0xc000),
                (0x400, 0),
                (0x400, 1),
                (0x400, 0xb031)
            ]
        );
        let second = e.encode(&w41(0xea00, 0x47));
        assert_eq!(
            hv(&second),
            [
                (0x500, 0x23),
                (0x400, 0xea00),
                (0x400, 0),
                (0x400, 0x47),
                (0x400, 0xb031)
            ]
        );
        e.invalidate();
        assert_eq!(e.encode(&w41(0xea00, 0x47)).len(), first.len());
    }

    #[test]
    fn reg_hi_policy() {
        let mut data_four = Encoder::new(&ALC298).with_policy(RegHiPolicy::DataFour);
        assert!(
            !data_four
                .encode(&w41(0xc000, 1))
                .contains(&Verb::set_coef_index(0x89))
        );
        let mut never = Encoder::new(&ALC298).with_policy(RegHiPolicy::Never);
        let wide = Transaction::write(0x10, 0x4100_1888, 0, Width::Four, Width::Four);
        assert!(!never.encode(&wide).contains(&Verb::set_coef_index(0x89)));
    }

    #[test]
    fn mailbox_rows_match_encoder() {
        let mut e = Encoder::new(&ALC298);
        let mut row = ALC298.mailbox_row(0, 0x0022, 0, 0x10, 0);
        row.extend(ALC298.mailbox_row(0, 0xea00, 0, 0x47, 0xb031));
        assert_eq!(
            Decoder::new(&ALC298).decode(row),
            Decoder::new(&ALC298).decode(e.encode(&w41(0xea00, 0x47)))
        );
    }

    #[test]
    fn non_contiguous_layout_sets_each_index() {
        let mut e = Encoder::new(&ALC275);
        let v = e.encode(&Transaction::write(
            0x10,
            0x12,
            0x34,
            Width::Two,
            Width::One,
        ));
        assert_eq!(v.iter().filter(|v| v.verb4() == 5).count(), 3);
    }

    #[test]
    fn decode_inverts_encode() {
        for layout in [&ALC225, &ALC298, &ALC275] {
            let aw = if layout.coef.reg_hi.is_some() {
                Width::Four
            } else {
                Width::Two
            };
            let txns = [
                Transaction::write(0x10, 0xc001, 0x14, aw, Width::One),
                Transaction::write(0x10, 0xc004, 0x11, aw, Width::One),
                Transaction::write(0x11, 0xc004, 0x11, aw, Width::One),
            ];
            let mut e = Encoder::new(layout);
            let verbs: Vec<_> = txns.iter().flat_map(|t| e.encode(t)).collect();
            let expected: Vec<_> = txns.iter().map(|t| Decoded::I2c(*t)).collect();
            assert_eq!(
                Decoder::new(layout).decode(verbs),
                expected,
                "{}",
                layout.name
            );
        }
    }

    #[test]
    fn decodes_read_with_responses() {
        let mut e = Encoder::new(&ALC225);
        let read = Transaction::read(0x10, 0xc170, Width::Four, Width::Two);
        let mut d = Decoder::new(&ALC225);
        let started: Vec<_> = e
            .encode(&read)
            .into_iter()
            .filter_map(|v| d.feed(v, None))
            .collect();
        assert_eq!(started, [Decoded::I2c(read)]);
        assert_eq!(d.feed(Verb::set_coef_index(ALC225.coef.ctrl), None), None);
        assert_eq!(d.feed(Verb::get_proc_coef(), Some(0x3037)), None);
        assert_eq!(
            d.feed(Verb::set_coef_index(ALC225.coef.rdata_lo), None),
            None
        );
        assert_eq!(
            d.feed(Verb::get_proc_coef(), Some(0x10ec)),
            Some(Decoded::ReadDone(Transaction {
                data: Some(0x10ec),
                ..read
            }))
        );
    }

    #[test]
    fn passes_through_unrelated_verbs_and_coefs() {
        let pin = Verb::new(0x17, 0x707, 0x40);
        let verbs = [pin, Verb::set_coef_index(0x6f), Verb::set_proc_coef(0xb)];
        assert_eq!(
            Decoder::new(&ALC225).decode(verbs),
            [
                Decoded::Verb(pin),
                Decoded::Coef {
                    index: 0x6f,
                    value: 0xb
                }
            ]
        );
        let mut d = Decoder::new(&ALC225);
        d.feed(Verb::set_coef_index(0x6f), None);
        assert_eq!(
            d.feed(Verb::get_proc_coef(), Some(0xb)),
            Some(Decoded::CoefRead {
                index: 0x6f,
                value: 0xb
            })
        );
    }
}
