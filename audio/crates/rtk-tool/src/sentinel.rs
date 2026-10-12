//! A harmless sentinel on the amp to learn what happens to its state across
//! suspend/resume: the first gain register is lowered by 8 steps below the
//! `BasicMode` value (RT1316: 0xef -> 0xe7; Windows' `AdvanceMode` raises it,
//! so lower is quieter). After resume the register tells whether the amp kept
//! its state, was re-initialised, or came back with chip defaults.

use std::fmt::Write as _;

use anyhow::{Context as _, Result, bail};
use hda_bridge::{Bridge, CoefDiff, Transport};
use rtkampi::{AmpChip, Event, Script};
use serde::Serialize;

use crate::amp::Amp;
use crate::probe::restore_note;

/// Gain steps the sentinel sits below the baseline.
const STEPS: u32 = 8;

#[derive(Debug, Clone, Copy, PartialEq, Eq, clap::ValueEnum)]
pub enum Action {
    /// Write the sentinel (requires the baseline value).
    Set,
    /// Read and classify without writing.
    Check,
    /// Put the baseline back (requires the sentinel value).
    Clear,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum Verdict {
    /// Sentinel still present: the amp kept power and state.
    Retained,
    /// Baseline value: re-initialised (or never set).
    Baseline,
    /// Anything else, e.g. a chip reset default.
    Other(u32),
}

#[derive(Debug, Serialize)]
pub struct Report {
    /// The gain register used.
    pub reg: u32,
    pub before: u32,
    pub after: u32,
    pub verdict: Verdict,
    pub restore_diff: Vec<CoefDiff>,
}

impl Report {
    #[must_use]
    pub fn render(&self) -> String {
        let mut s = format!(
            "sentinel {:#06x}: before {:#04x} after {:#04x} -> {:?}\n",
            self.reg, self.before, self.after, self.verdict
        );
        if let Some(note) = restore_note(&self.restore_diff) {
            let _ = writeln!(s, "{note}");
        }
        s
    }
}

/// What one session found; precondition failures are values so the restore
/// still happens before they become errors.
enum Outcome {
    NoId,
    WrongChip { vendor: u32 },
    Unexpected { before: u32, expected: u32 },
    ReadBack { wrote: u32, after: u32 },
    Done { before: u32, after: u32 },
}

/// Runs `action` on `slave7` in one bridge session, refusing unless the chip
/// ID matches. The baseline is the script's `BasicMode` value of the chip's
/// first gain register.
///
/// # Errors
/// Chip without ID or gain registers, a script without a baseline, ID
/// mismatch, an unexpected register value for set/clear, a failed read-back,
/// a busy bridge, or transport failures.
pub fn run<T: Transport>(
    bridge: &mut Bridge<T>,
    chip: &'static AmpChip,
    script: &Script,
    slave7: u16,
    action: Action,
) -> Result<Report> {
    let amp = Amp::with_id(chip, slave7)?;
    let reg = *amp
        .chip
        .gain_regs
        .first()
        .with_context(|| format!("{} has no known gain register", amp.chip.name))?;
    let baseline = script
        .first_write(Event::BASIC_MODE, slave7, reg)
        .with_context(|| {
            format!("the script has no BASIC_MODE write to {reg:#06x} on slave {slave7:#04x}")
        })?;
    let sentinel = baseline
        .checked_sub(STEPS)
        .with_context(|| format!("baseline {baseline:#04x} is below {STEPS} gain steps"))?;

    let guarded = bridge.guarded(|b| {
        let Some((vendor, _)) = amp.read_id(b)? else {
            return Ok(Outcome::NoId);
        };
        if !amp.is_expected(vendor) {
            return Ok(Outcome::WrongChip { vendor });
        }
        let before = b.amp_read(&amp.bus, reg)?;
        let (wanted, write) = match action {
            Action::Check => (before, None),
            Action::Set => (baseline, Some(sentinel)),
            Action::Clear => (sentinel, Some(baseline)),
        };
        if before != wanted {
            return Ok(Outcome::Unexpected {
                before,
                expected: wanted,
            });
        }
        let Some(value) = write else {
            return Ok(Outcome::Done {
                before,
                after: before,
            });
        };
        b.amp_write(&amp.bus, reg, value)?;
        let after = b.amp_read(&amp.bus, reg)?;
        Ok(if after == value {
            Outcome::Done { before, after }
        } else {
            Outcome::ReadBack {
                wrote: value,
                after,
            }
        })
    })?;
    match guarded.value {
        Outcome::NoId => bail!("{} has no known identification registers", amp.chip.name),
        Outcome::WrongChip { vendor } => bail!(
            "slave {slave7:#04x} is not a {} (vendor {vendor:#06x})",
            amp.chip.name
        ),
        Outcome::Unexpected { before, expected } => {
            bail!("{reg:#06x} holds {before:#04x}; {action:?} expects {expected:#04x}")
        }
        Outcome::ReadBack { wrote, after } => {
            bail!("read-back {after:#04x} after writing {wrote:#04x} to {reg:#06x}")
        }
        Outcome::Done { before, after } => Ok(Report {
            reg,
            before,
            after,
            verdict: match after {
                v if v == sentinel => Verdict::Retained,
                v if v == baseline => Verdict::Baseline,
                v => Verdict::Other(v),
            },
            restore_diff: guarded.restore_diff,
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::script;
    use hda_bridge::testing::SimCodec;
    use hda_bridge::{Error, Mock};

    const REG: u32 = 0xc012;
    const BASELINE: u32 = 0xef;
    const SENTINEL: u32 = 0xe7;

    fn act_on(sim: SimCodec, action: Action) -> Result<Report> {
        let (mut bridge, _) = Bridge::open(Mock::new(sim.into_fn()))?;
        let script = script(&[(Event::BASIC_MODE, &[(REG, BASELINE)])]);
        run(
            &mut bridge,
            rtkampi::chip(0x1316).unwrap(),
            &script,
            0x10,
            action,
        )
    }

    fn act(initial: u32, action: Action) -> Result<Report> {
        act_on(
            SimCodec::alc274_rt1316().with_reg(0x10, REG, initial),
            action,
        )
    }

    #[test]
    fn set_check_clear() {
        let set = act(BASELINE, Action::Set).unwrap();
        assert_eq!(
            (set.before, set.after, set.verdict),
            (BASELINE, SENTINEL, Verdict::Retained)
        );
        assert_eq!(set.restore_diff, []);
        assert_eq!(
            act(SENTINEL, Action::Check).unwrap().verdict,
            Verdict::Retained
        );
        assert_eq!(
            act(BASELINE, Action::Check).unwrap().verdict,
            Verdict::Baseline
        );
        assert_eq!(
            act(0xff, Action::Check).unwrap().verdict,
            Verdict::Other(0xff)
        );
        assert_eq!(
            act(SENTINEL, Action::Clear).unwrap().verdict,
            Verdict::Baseline
        );
    }

    #[test]
    fn refuses_unexpected_values() {
        assert!(act(0xf7, Action::Set).is_err());
        assert!(act(BASELINE, Action::Clear).is_err());
    }

    #[test]
    fn refuses_other_chip_without_writing() {
        let sim = SimCodec::alc274_rt1316()
            .with_reg(0x10, 0xc170, 0x1234)
            .with_reg(0x10, REG, BASELINE);
        let err = act_on(sim, Action::Set).unwrap_err();
        assert!(err.to_string().contains("not a RT1316"), "{err}");
    }

    #[test]
    fn refuses_busy_bridge() {
        let sim = SimCodec::alc274_rt1316()
            .with_reg(0x10, REG, BASELINE)
            .busy();
        let err = act_on(sim, Action::Set).unwrap_err();
        assert!(matches!(
            err.downcast_ref::<Error>(),
            Some(Error::BridgeBusy { .. })
        ));
    }

    #[test]
    fn refuses_script_without_baseline() {
        let (mut bridge, _) = Bridge::open(Mock::new(SimCodec::alc274_rt1316().into_fn())).unwrap();
        let empty = script(&[(Event::INIT, &[(REG, 1)])]);
        let chip = rtkampi::chip(0x1316).unwrap();
        assert!(run(&mut bridge, chip, &empty, 0x10, Action::Check).is_err());
    }
}
