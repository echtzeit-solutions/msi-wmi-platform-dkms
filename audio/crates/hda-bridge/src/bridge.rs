//! Live bridge access over a [`Transport`]: busy polling, transactions, amp
//! register access and guarded sessions that restore the bridge COEF window.
//!
//! Ownership: a [`Bridge`] assumes no one else drives the bridge while a
//! session runs (userspace tools must not race the kernel driver). It does not
//! capture the COEF index pointer: every user, including the kernel driver,
//! sets it before each access. See `RTKAMPI-PROTOCOL.md`, *Concurrency*.

use std::io;

use serde::Serialize;

use crate::codec::{CodecId, identify};
use crate::layout::{BridgeLayout, CTRL_BUSY, Width, for_codec};
use crate::transport::Transport;
use crate::txn::{Encoder, RegHiPolicy, Transaction};
use crate::verb::{Verb, lo16};

/// Busy polls before giving up; the Windows driver uses 50.
const POLL_LIMIT: u32 = 50;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("bridge stayed busy (ctrl {ctrl:#06x})")]
    Busy { ctrl: u16 },
    #[error("bridge busy before the session (ctrl {ctrl:#06x}); not touching it")]
    BridgeBusy { ctrl: u16 },
    #[error("codec {0:#010x} has no known I2C bridge layout")]
    UnsupportedCodec(u32),
    #[error(transparent)]
    Io(#[from] io::Error),
}

/// Saved values of every bridge COEF of one layout (see [`Bridge::snapshot`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Snapshot {
    layout: &'static BridgeLayout,
    values: Vec<(u16, u16)>,
}

/// A bridge COEF whose value differs between two snapshots.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct CoefDiff {
    pub index: u16,
    pub before: u16,
    pub after: u16,
}

impl Snapshot {
    /// `(COEF index, value)` pairs in layout order.
    #[must_use]
    pub fn values(&self) -> &[(u16, u16)] {
        &self.values
    }

    #[must_use]
    pub fn get(&self, index: u16) -> Option<u16> {
        self.values
            .iter()
            .find(|(i, _)| *i == index)
            .map(|&(_, v)| v)
    }

    /// The control COEF's value.
    #[must_use]
    pub fn ctrl(&self) -> u16 {
        self.get(self.layout.coef.ctrl).unwrap_or_default()
    }

    /// Restorable entries (see [`BridgeLayout::is_restorable`]) that differ in `other`.
    #[must_use]
    pub fn diff(&self, other: &Self) -> Vec<CoefDiff> {
        debug_assert!(
            std::ptr::eq(self.layout, other.layout),
            "snapshots of different layouts"
        );
        self.values
            .iter()
            .zip(&other.values)
            .filter(|((i, a), (_, b))| self.layout.is_restorable(*i) && a != b)
            .map(|(&(index, before), &(_, after))| CoefDiff {
                index,
                before,
                after,
            })
            .collect()
    }
}

/// Result of a [`Bridge::guarded`] session.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Guarded<R> {
    pub value: R,
    /// Bridge COEFs not back at their previous value after the restore.
    pub restore_diff: Vec<CoefDiff>,
}

/// An amp on the bridge: 7-bit slave and its register/data widths.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct AmpBus {
    pub slave7: u16,
    pub addr: Width,
    pub data: Width,
}

#[derive(Debug)]
pub struct Bridge<T: Transport> {
    transport: T,
    encoder: Encoder,
}

impl<T: Transport> Bridge<T> {
    pub const fn new(transport: T, layout: &'static BridgeLayout) -> Self {
        Self {
            transport,
            encoder: Encoder::new(layout),
        }
    }

    /// Identifies the codec (get-verbs only) and picks its bridge layout.
    ///
    /// # Errors
    /// Transport failures or a codec without a known layout.
    pub fn open(mut transport: T) -> Result<(Self, CodecId), Error> {
        let codec = identify(&mut transport)?;
        let layout =
            for_codec(codec.vendor_device).ok_or(Error::UnsupportedCodec(codec.vendor_device))?;
        Ok((Self::new(transport, layout), codec))
    }

    #[must_use]
    pub const fn with_policy(mut self, policy: RegHiPolicy) -> Self {
        self.encoder = self.encoder.with_policy(policy);
        self
    }

    pub fn into_transport(self) -> T {
        self.transport
    }

    #[must_use]
    pub const fn layout(&self) -> &'static BridgeLayout {
        self.encoder.layout()
    }

    /// # Errors
    /// Transport failures.
    pub fn read_coef(&mut self, index: u16) -> Result<u16, Error> {
        self.transport.exec(Verb::set_coef_index(index))?;
        Ok(lo16(self.transport.exec(Verb::get_proc_coef())?))
    }

    /// Writes one COEF; drops the encoder's slave/bank cache since the write
    /// may change them.
    ///
    /// # Errors
    /// Transport failures.
    pub fn write_coef(&mut self, index: u16, value: u16) -> Result<(), Error> {
        self.encoder.invalidate();
        self.transport.exec(Verb::set_coef_index(index))?;
        self.transport.exec(Verb::set_proc_coef(value))?;
        Ok(())
    }

    /// Reads every bridge COEF so [`Self::restore`] can put them back.
    ///
    /// # Errors
    /// Transport failures.
    pub fn snapshot(&mut self) -> Result<Snapshot, Error> {
        let layout = self.layout();
        let values = layout
            .indices()
            .map(|i| Ok((i, self.read_coef(i)?)))
            .collect::<Result<_, Error>>()?;
        Ok(Snapshot { layout, values })
    }

    /// Restores a snapshot's restorable COEFs (no transaction is started).
    ///
    /// # Errors
    /// Transport failures.
    pub fn restore(&mut self, snapshot: &Snapshot) -> Result<(), Error> {
        for &(index, value) in snapshot
            .values
            .iter()
            .filter(|(i, _)| snapshot.layout.is_restorable(*i))
        {
            self.write_coef(index, value)?;
        }
        Ok(())
    }

    /// Runs `f` with the bridge COEFs saved before and restored after (even when
    /// `f` fails), refusing to start while the bridge is busy, and reports
    /// COEFs that did not return to their previous values.
    ///
    /// # Errors
    /// [`Error::BridgeBusy`] before starting, or the first error of `f`,
    /// the restore or the verification snapshot.
    pub fn guarded<R>(
        &mut self,
        f: impl FnOnce(&mut Self) -> Result<R, Error>,
    ) -> Result<Guarded<R>, Error> {
        let before = self.snapshot()?;
        if before.ctrl() & CTRL_BUSY != 0 {
            return Err(Error::BridgeBusy {
                ctrl: before.ctrl(),
            });
        }
        let result = f(self);
        let restored = self.restore(&before);
        let value = result?;
        restored?;
        let after = self.snapshot()?;
        Ok(Guarded {
            value,
            restore_diff: before.diff(&after),
        })
    }

    /// Polls the control COEF until no transaction is pending: start and busy both clear.
    ///
    /// Stricter than the Windows driver, which polls busy only. The codec clears start when a
    /// transaction completes (done status `0xb003`), so waiting for it as well costs nothing and
    /// covers the window before busy rises, in which a read would fetch stale data. That window
    /// has not been observed; this is defensive.
    ///
    /// # Errors
    /// [`Error::Busy`] if the control COEF keeps its start or busy bit set.
    pub fn wait_idle(&mut self) -> Result<(), Error> {
        let pending = CTRL_BUSY | self.layout().ctrl.start;
        let mut ctrl = 0;
        for _ in 0..POLL_LIMIT {
            ctrl = self.read_coef(self.layout().coef.ctrl)?;
            if ctrl & pending == 0 {
                return Ok(());
            }
        }
        Err(Error::Busy { ctrl })
    }

    /// Runs one transaction; reads come back with `data` filled in.
    ///
    /// # Errors
    /// Busy timeout or transport failure.
    pub fn exec(&mut self, txn: &Transaction) -> Result<Transaction, Error> {
        self.wait_idle()?;
        for verb in self.encoder.encode(txn) {
            self.transport.exec(verb)?;
        }
        if !txn.ctrl.read {
            return Ok(*txn);
        }
        self.wait_idle()?;
        let c = self.layout().coef;
        let lo = u32::from(self.read_coef(c.rdata_lo)?);
        let hi = if txn.ctrl.data == Width::Four {
            u32::from(self.read_coef(c.rdata_hi)?)
        } else {
            0
        };
        Ok(Transaction {
            data: Some(hi << 16 | lo),
            ..*txn
        })
    }

    /// Reads amp register `reg` (absent slaves typically read all-ones).
    ///
    /// # Errors
    /// Busy timeout or transport failure.
    pub fn amp_read(&mut self, amp: &AmpBus, reg: u32) -> Result<u32, Error> {
        let t = self.exec(&Transaction::read(amp.slave7, reg, amp.addr, amp.data))?;
        Ok(t.data.unwrap_or_default())
    }

    /// # Errors
    /// Busy timeout or transport failure.
    pub fn amp_write(&mut self, amp: &AmpBus, reg: u32, value: u32) -> Result<(), Error> {
        self.exec(&Transaction::write(
            amp.slave7, reg, value, amp.addr, amp.data,
        ))
        .map(|_| ())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layout::{ALC225, Ctrl};
    use crate::testing::SimCodec;
    use crate::transport::Mock;

    const AMP: AmpBus = AmpBus {
        slave7: 0x10,
        addr: Width::Four,
        data: Width::Two,
    };

    fn bridge(sim: SimCodec) -> Bridge<Mock<impl FnMut(Verb) -> u32>> {
        Bridge::open(Mock::new(sim.into_fn())).unwrap().0
    }

    #[test]
    fn opens_and_reads_vendor_id_with_scan_ctrl_word() {
        let mut b = bridge(SimCodec::alc274_rt1316());
        assert_eq!(b.amp_read(&AMP, 0xc170).unwrap(), 0x10ec);
        let log = b.into_transport().log;
        assert!(
            log.contains(&Verb::set_proc_coef(ALC225.ctrl_word(Ctrl::new(
                true,
                Width::Four,
                Width::Two
            ))))
        );
        assert!(log.contains(&Verb::set_proc_coef(0xb037)));
    }

    #[test]
    fn absent_slave_reads_all_ones() {
        let mut b = bridge(SimCodec::alc274_rt1316());
        assert_eq!(
            b.amp_read(
                &AmpBus {
                    slave7: 0x11,
                    ..AMP
                },
                0xc170
            )
            .unwrap(),
            0xffff
        );
    }

    #[test]
    fn guarded_restores_and_reports() {
        let mut b = bridge(SimCodec::alc274_rt1316());
        b.write_coef(ALC225.coef.slave, 0x55).unwrap();
        let g = b.guarded(|b| b.amp_read(&AMP, 0xc170)).unwrap();
        assert_eq!((g.value, g.restore_diff), (0x10ec, vec![]));
        assert_eq!(b.read_coef(ALC225.coef.slave).unwrap(), 0x55);
    }

    #[test]
    fn wait_idle_waits_for_start_to_clear() {
        // Start still set, busy not yet raised: a transaction is pending (Windows trace 0xb034).
        let mut b = bridge(SimCodec::alc274_rt1316().with_coef(ALC225.coef.ctrl, 0xb034));
        assert!(matches!(b.wait_idle(), Err(Error::Busy { ctrl: 0xb034 })));
        let mut b = bridge(SimCodec::alc274_rt1316().with_coef(ALC225.coef.ctrl, 0xb014));
        assert!(b.wait_idle().is_ok());
    }

    #[test]
    fn guarded_refuses_busy_bridge() {
        let mut b = bridge(SimCodec::alc274_rt1316().busy());
        assert!(matches!(
            b.guarded(|_| Ok(())),
            Err(Error::BridgeBusy { .. })
        ));
        assert!(matches!(b.wait_idle(), Err(Error::Busy { .. })));
    }

    #[test]
    fn amp_write_then_read_back() {
        let mut b = bridge(SimCodec::alc274_rt1316());
        let one = AmpBus {
            data: Width::One,
            ..AMP
        };
        b.amp_write(&one, 0xc012, 0xe7).unwrap();
        assert_eq!(b.amp_read(&one, 0xc012).unwrap(), 0xe7);
    }

    #[test]
    fn open_rejects_unknown_codec() {
        let sim = SimCodec::alc274_rt1316().with_codec(0x8086_281c, 0);
        assert!(matches!(
            Bridge::open(Mock::new(sim.into_fn())),
            Err(Error::UnsupportedCodec(_))
        ));
    }
}
