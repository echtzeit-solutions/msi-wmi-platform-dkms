//! `rtk amp`: apply the tuning file's event sequences to the live amp over the
//! hwdep bridge, exactly the ops the kernel driver would replay, so features
//! (modes, protection, power) can be A/B compared while audio plays.
//!
//! Everything here consumes a [`rtam::Tuning`]; where it came from (an RTAM
//! file or the DAT script) is decided by the caller. Not coordinated with the
//! kernel's `coef_mutex`: use it only while no driver touches the bridge.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::time::Duration;

use anyhow::{Context as _, Result, bail};
use hda_bridge::{Bridge, CodecId, CoefDiff, Transport};
use rtam::{Op, Section, Tuning};
use rtkampi::{AmpChip, Event};
use serde::Serialize;

use crate::amp::Amp;
use crate::probe::restore_note;
use crate::ssid;

/// `(slave7, register)`.
pub type RegKey = (u16, u32);

/// The tuning's own ops of `event`.
pub fn event_ops(tuning: &Tuning, event: Event) -> Option<&[Op]> {
    tuning.sections.iter().find_map(|s| match s {
        Section::Event { event: e, ops } if *e == event => Some(ops.as_slice()),
        _ => None,
    })
}

/// Last value each register is left with by `event`.
pub fn final_writes(tuning: &Tuning, event: Event) -> BTreeMap<RegKey, u32> {
    let mut m = BTreeMap::new();
    for op in event_ops(tuning, event).unwrap_or_default() {
        if let Op::Write { slave7, reg, val } = *op {
            m.insert((slave7, reg), val);
        }
    }
    m
}

/// Static checks against the chip table and the codec; touches no hardware.
/// Returns one [`Amp`] per tuning slave.
pub fn prepare(tuning: &Tuning, codec: CodecId, force_ssid: bool) -> Result<Vec<Amp>> {
    let chip: &'static AmpChip = rtkampi::chip(tuning.amp_type).with_context(|| {
        format!(
            "tuning amp type {:#06x} is not a known chip",
            tuning.amp_type
        )
    })?;
    if (chip.addr_bytes, chip.data_bytes) != (tuning.addr_bytes, tuning.data_bytes) {
        bail!(
            "tuning widths {}B/{}B differ from {} ({}B/{}B)",
            tuning.addr_bytes,
            tuning.data_bytes,
            chip.name,
            chip.addr_bytes,
            chip.data_bytes
        );
    }
    if tuning.codec_ssid != codec.subsystem && !force_ssid {
        bail!(
            "tuning is for SSID {} but the codec has {} (--force-ssid to override)",
            ssid::format(tuning.codec_ssid),
            ssid::format(codec.subsystem)
        );
    }
    for section in &tuning.sections {
        if let Section::Event { event, ops } = section {
            for op in ops {
                if let Op::Write { slave7, .. } = op
                    && !tuning.slaves7.contains(slave7)
                {
                    bail!(
                        "event {event} writes to slave {slave7:#04x}, not in the tuning's slaves"
                    );
                }
            }
        }
    }
    tuning
        .slaves7
        .iter()
        .map(|&s| Amp::with_id(chip, s))
        .collect()
}

/// Result of the in-session ID check; precondition failures are values so the
/// bridge COEFs are restored before they become errors.
enum Checked<R> {
    NoId,
    WrongChip { slave7: u16, vendor: u32 },
    Ok(R),
}

/// Runs `f` in one guarded session after verifying every amp's ID.
pub fn session<T: Transport, R>(
    bridge: &mut Bridge<T>,
    amps: &[Amp],
    f: impl FnOnce(&mut Bridge<T>) -> Result<R, hda_bridge::Error>,
) -> Result<(R, Vec<CoefDiff>)> {
    let guarded = bridge.guarded(|b| {
        for amp in amps {
            let Some((vendor, _)) = amp.read_id(b)? else {
                return Ok(Checked::NoId);
            };
            if !amp.is_expected(vendor) {
                return Ok(Checked::WrongChip {
                    slave7: amp.bus.slave7,
                    vendor,
                });
            }
        }
        f(b).map(Checked::Ok)
    })?;
    match guarded.value {
        Checked::NoId => bail!("chip has no known identification registers"),
        Checked::WrongChip { slave7, vendor } => {
            let name = amps.first().map_or("amp", |a| a.chip.name);
            bail!("slave {slave7:#04x} is not a {name} (vendor {vendor:#06x})")
        }
        Checked::Ok(r) => Ok((r, guarded.restore_diff)),
    }
}

// ---------------------------------------------------------------- status

/// One register the tuning's EVENT sections touch.
#[derive(Debug, Serialize)]
pub struct RegRow {
    pub slave7: u16,
    pub reg: u32,
    pub value: u32,
    /// `(event, final value it writes)`.
    pub targets: Vec<(String, u32)>,
}

#[derive(Debug, Serialize)]
pub struct Status {
    pub rows: Vec<RegRow>,
    pub mode: &'static str,
    pub power: &'static str,
    pub protection: &'static str,
    pub restore_diff: Vec<CoefDiff>,
}

/// Whether the registers look like the `a` or the `b` event: compared on the
/// registers both write with different values. `None` when undecidable.
fn classify(
    chip: &AmpChip,
    tuning: &Tuning,
    a: Event,
    b: Event,
    regs: &BTreeMap<RegKey, u32>,
) -> Option<bool> {
    let (wa, wb) = (final_writes(tuning, a), final_writes(tuning, b));
    let read = |k: &RegKey, v| chip.expected_readback(k.1, v);
    let distinct: Vec<_> = wa
        .iter()
        .filter_map(|(k, &va)| {
            wb.get(k)
                .map(|&vb| (k, read(k, va), read(k, vb)))
                .filter(|d| d.1 != d.2)
        })
        .collect();
    if distinct.is_empty() {
        return None;
    }
    let all = |pick: fn(&(&RegKey, u32, u32)) -> u32| {
        distinct.iter().all(|d| regs.get(d.0) == Some(&pick(d)))
    };
    match (all(|d| d.1), all(|d| d.2)) {
        (true, false) => Some(true),
        (false, true) => Some(false),
        _ => None,
    }
}

const fn label(v: Option<bool>, a: &'static str, b: &'static str) -> &'static str {
    match v {
        Some(true) => a,
        Some(false) => b,
        None => "unknown",
    }
}

/// Reads every register the tuning's EVENT sections write and derives the
/// amp's mode, power and protection state.
///
/// # Errors
/// A failed static check, ID mismatch, busy bridge or transport failure.
pub fn status<T: Transport>(
    bridge: &mut Bridge<T>,
    codec: CodecId,
    tuning: &Tuning,
    force_ssid: bool,
) -> Result<Status> {
    let amps = prepare(tuning, codec, force_ssid)?;
    let mut touched: BTreeMap<RegKey, Vec<(String, u32)>> = BTreeMap::new();
    for section in &tuning.sections {
        if let Section::Event { event, .. } = section {
            for (k, v) in final_writes(tuning, *event) {
                touched.entry(k).or_default().push((event.to_string(), v));
            }
        }
    }
    let (regs, restore_diff) = session(bridge, &amps, |b| {
        let mut regs = BTreeMap::new();
        for &(slave7, reg) in touched.keys() {
            let amp = amps.iter().find(|a| a.bus.slave7 == slave7);
            if let Some(amp) = amp {
                regs.insert((slave7, reg), b.amp_read(&amp.bus, reg)?);
            }
        }
        Ok(regs)
    })?;
    let chip = amps
        .first()
        .map_or_else(|| rtkampi::chip(tuning.amp_type), |a| Some(a.chip));
    let state = |a, b| chip.and_then(|c| classify(c, tuning, a, b, &regs));
    Ok(Status {
        mode: label(
            state(Event::BASIC_MODE, Event::ADVANCE_MODE),
            "Basic",
            "Advance",
        ),
        power: label(state(Event::POWERON, Event::POWEROFF), "on", "off"),
        protection: label(
            state(Event::PROTECTION_ON, Event::PROTECTION_OFF),
            "on",
            "off",
        ),
        rows: touched
            .into_iter()
            .filter_map(|((slave7, reg), targets)| {
                regs.get(&(slave7, reg)).map(|&value| RegRow {
                    slave7,
                    reg,
                    value,
                    targets,
                })
            })
            .collect(),
        restore_diff,
    })
}

impl Status {
    #[must_use]
    pub fn render(&self) -> String {
        let mut s = String::new();
        let mut slave = None;
        for r in &self.rows {
            if slave != Some(r.slave7) {
                slave = Some(r.slave7);
                let _ = writeln!(s, "slave {:#04x}:", r.slave7);
            }
            let targets: Vec<_> = r
                .targets
                .iter()
                .map(|(e, v)| format!("{e}={v:#x}"))
                .collect();
            let _ = writeln!(
                s,
                "  {:#06x} = {:#04x}   [{}]",
                r.reg,
                r.value,
                targets.join(" ")
            );
        }
        let _ = writeln!(
            s,
            "Mode: {}\nPower: {}\nProtection: {}",
            self.mode, self.power, self.protection
        );
        if let Some(note) = restore_note(&self.restore_diff) {
            let _ = writeln!(s, "{note}");
        }
        s
    }
}

// ----------------------------------------------------------------- apply

#[derive(Debug, Serialize)]
#[serde(tag = "op")]
pub enum OpRow {
    Write {
        slave7: u16,
        reg: u32,
        val: u32,
        /// What the register should read after the write (differs from
        /// `val` for registers with write-only bits).
        expected: u32,
        /// Value read back right after the write (`None` for dry runs).
        readback: Option<u32>,
    },
    Delay {
        ms: u16,
    },
}

#[derive(Debug, Serialize)]
pub struct Applied {
    pub event: String,
    pub ops: Vec<OpRow>,
}

#[derive(Debug, Serialize)]
pub struct ApplyReport {
    pub dry_run: bool,
    pub events: Vec<Applied>,
    pub restore_diff: Vec<CoefDiff>,
}

impl ApplyReport {
    /// Writes whose read-back differs from the written value.
    #[must_use]
    pub fn mismatches(&self) -> usize {
        self.events
            .iter()
            .flat_map(|e| &e.ops)
            .filter(
                |o| matches!(o, OpRow::Write { expected, readback: Some(r), .. } if r != expected),
            )
            .count()
    }

    #[must_use]
    pub fn render(&self) -> String {
        let mut s = String::new();
        for e in &self.events {
            let _ = writeln!(
                s,
                "{}{}:",
                if self.dry_run { "[dry-run] " } else { "" },
                e.event
            );
            for op in &e.ops {
                match op {
                    OpRow::Delay { ms } => {
                        let _ = writeln!(s, "  delay {ms} ms");
                    }
                    OpRow::Write {
                        slave7,
                        reg,
                        val,
                        expected,
                        readback,
                    } => {
                        let note = match readback {
                            Some(r) if r == expected && r != val => {
                                format!(" ok (reads {r:#x})")
                            }
                            Some(r) if r == expected => " ok".to_owned(),
                            Some(r) => format!(" MISMATCH read back {r:#x}"),
                            None => String::new(),
                        };
                        let _ = writeln!(s, "  W s{slave7:#04x} {reg:#x} = {val:#x}{note}");
                    }
                }
            }
        }
        if !self.dry_run {
            let _ = writeln!(s, "{} read-back mismatch(es)", self.mismatches());
        }
        if let Some(note) = restore_note(&self.restore_diff) {
            let _ = writeln!(s, "{note}");
        }
        s
    }
}

/// Applies each event's ops in order in one guarded session.
///
/// # Errors
/// A failed static check, a missing event section, `INIT` without
/// `allow_init`, ID mismatch, busy bridge or transport failure.
pub fn apply<T: Transport>(
    bridge: &mut Bridge<T>,
    codec: CodecId,
    tuning: &Tuning,
    events: &[Event],
    opts: ApplyOpts,
) -> Result<ApplyReport> {
    if events.contains(&Event::INIT) && !opts.allow_init {
        bail!("INIT starts with a reset write; pass --allow-init to apply it");
    }
    let amps = prepare(tuning, codec, opts.force_ssid)?;
    let plan: Vec<(Event, &[Op])> = events
        .iter()
        .map(|&e| {
            event_ops(tuning, e)
                .map(|ops| (e, ops))
                .with_context(|| format!("the tuning has no EVENT {e} section"))
        })
        .collect::<Result<_>>()?;
    if opts.dry_run {
        let events = plan
            .iter()
            .map(|&(e, ops)| Applied {
                event: e.to_string(),
                ops: ops
                    .iter()
                    .map(|&op| match op {
                        Op::Write { slave7, reg, val } => OpRow::Write {
                            slave7,
                            reg,
                            val,
                            expected: val,
                            readback: None,
                        },
                        Op::DelayMs(ms) => OpRow::Delay { ms },
                    })
                    .collect(),
            })
            .collect();
        return Ok(ApplyReport {
            dry_run: true,
            events,
            restore_diff: Vec::new(),
        });
    }
    let (events, restore_diff) = session(bridge, &amps, |b| {
        let mut done = Vec::new();
        for &(event, ops) in &plan {
            let mut rows = Vec::new();
            for &op in ops {
                match op {
                    Op::Write { slave7, reg, val } => {
                        let amp = amps.iter().find(|a| a.bus.slave7 == slave7);
                        let Some(amp) = amp else { continue };
                        b.amp_write(&amp.bus, reg, val)?;
                        let readback = Some(b.amp_read(&amp.bus, reg)?);
                        rows.push(OpRow::Write {
                            slave7,
                            reg,
                            val,
                            expected: amp.chip.expected_readback(reg, val),
                            readback,
                        });
                    }
                    Op::DelayMs(ms) => {
                        std::thread::sleep(Duration::from_millis(u64::from(ms)));
                        rows.push(OpRow::Delay { ms });
                    }
                }
            }
            done.push(Applied {
                event: event.to_string(),
                ops: rows,
            });
        }
        Ok(done)
    })?;
    Ok(ApplyReport {
        dry_run: false,
        events,
        restore_diff,
    })
}

#[derive(Debug, Clone, Copy, Default)]
pub struct ApplyOpts {
    pub dry_run: bool,
    pub allow_init: bool,
    pub force_ssid: bool,
}

/// The event an alias maps to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, clap::Subcommand)]
pub enum Alias {
    /// Switch amp mode.
    Mode {
        #[arg(value_enum)]
        to: ModeArg,
    },
    /// Switch the amp power state.
    Power {
        #[arg(value_enum)]
        to: OnOff,
    },
    /// Switch the amp's own protection.
    Protection {
        #[arg(value_enum)]
        to: OnOff,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, clap::ValueEnum)]
pub enum ModeArg {
    Basic,
    Advance,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, clap::ValueEnum)]
pub enum OnOff {
    On,
    Off,
}

impl Alias {
    #[must_use]
    pub const fn event(self) -> Event {
        match self {
            Self::Mode { to: ModeArg::Basic } => Event::BASIC_MODE,
            Self::Mode {
                to: ModeArg::Advance,
            } => Event::ADVANCE_MODE,
            Self::Power { to: OnOff::On } => Event::POWERON,
            Self::Power { to: OnOff::Off } => Event::POWEROFF,
            Self::Protection { to: OnOff::On } => Event::PROTECTION_ON,
            Self::Protection { to: OnOff::Off } => Event::PROTECTION_OFF,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use hda_bridge::testing::SimCodec;
    use hda_bridge::{Error, Mock};
    use std::cell::RefCell;
    use std::rc::Rc;

    const GAIN: u32 = 0xc012;
    const POWER: u32 = 0xc09c;
    const PROT: u32 = 0xc0a0;

    fn w(reg: u32, val: u32) -> Op {
        Op::Write {
            slave7: 0x10,
            reg,
            val,
        }
    }

    fn ev(event: Event, ops: Vec<Op>) -> Section {
        Section::Event { event, ops }
    }

    fn tuning() -> Tuning {
        Tuning {
            codec_ssid: 0x1462_131e,
            amp_type: 0x1316,
            addr_bytes: 4,
            data_bytes: 1,
            slaves7: vec![0x10],
            sections: vec![
                ev(Event::INIT, vec![w(0xc001, 1)]),
                ev(Event::BASIC_MODE, vec![w(GAIN, 0xef)]),
                ev(
                    Event::ADVANCE_MODE,
                    vec![w(GAIN, 0xf7), Op::DelayMs(1), w(GAIN, 0xf8)],
                ),
                ev(Event::POWERON, vec![w(POWER, 0x71)]),
                ev(Event::POWEROFF, vec![w(POWER, 0x70)]),
                ev(Event::PROTECTION_ON, vec![w(PROT, 3)]),
                ev(Event::PROTECTION_OFF, vec![w(PROT, 0)]),
            ],
        }
    }

    fn sim() -> Rc<RefCell<SimCodec>> {
        Rc::new(RefCell::new(
            SimCodec::alc274_rt1316()
                .with_reg(0x10, GAIN, 0xef)
                .with_reg(0x10, POWER, 0x61)
                .with_reg(0x10, PROT, 0)
                .with_reg(0x10, 0xc001, 0),
        ))
    }

    type Shared = Mock<Box<dyn FnMut(hda_bridge::Verb) -> u32>>;

    fn open(sim: &Rc<RefCell<SimCodec>>) -> (Bridge<Shared>, CodecId) {
        let s = Rc::clone(sim);
        let f: Box<dyn FnMut(hda_bridge::Verb) -> u32> = Box::new(move |v| s.borrow_mut().step(v));
        Bridge::open(Mock::new(f)).unwrap()
    }

    fn opts() -> ApplyOpts {
        ApplyOpts::default()
    }

    #[test]
    fn status_classifies() {
        let s = sim();
        let (mut b, codec) = open(&s);
        let st = status(&mut b, codec, &tuning(), false).unwrap();
        assert_eq!((st.mode, st.power, st.protection), ("Basic", "on", "off"));
        assert_eq!(st.rows.len(), 4);
        assert!(st.render().contains("Mode: Basic"));
        let s = Rc::new(RefCell::new(
            s.borrow()
                .clone()
                .with_reg(0x10, GAIN, 0xf8)
                .with_reg(0x10, POWER, 0x55),
        ));
        let (mut b, codec) = open(&s);
        let st = status(&mut b, codec, &tuning(), false).unwrap();
        assert_eq!((st.mode, st.power), ("Advance", "unknown"));
    }

    #[test]
    fn apply_writes_and_reads_back() {
        let s = sim();
        let (mut b, codec) = open(&s);
        let rep = apply(
            &mut b,
            codec,
            &tuning(),
            &[Event::ADVANCE_MODE, Event::POWEROFF],
            opts(),
        )
        .unwrap();
        assert_eq!(s.borrow().reg(0x10, GAIN), Some(0xf8));
        assert_eq!(s.borrow().reg(0x10, POWER), Some(0));
        assert_eq!(rep.mismatches(), 0);
        assert_eq!(rep.restore_diff, []);
        let st = status(&mut b, codec, &tuning(), false).unwrap();
        assert_eq!((st.mode, st.power), ("Advance", "off"));
    }

    #[test]
    fn report_flags_mismatch() {
        let rep = ApplyReport {
            dry_run: false,
            events: vec![Applied {
                event: "X".into(),
                ops: vec![OpRow::Write {
                    slave7: 0x10,
                    reg: 1,
                    val: 2,
                    expected: 2,
                    readback: Some(3),
                }],
            }],
            restore_diff: Vec::new(),
        };
        assert_eq!(rep.mismatches(), 1);
        assert!(rep.render().contains("MISMATCH"));
    }

    #[test]
    fn dry_run_touches_nothing() {
        let baseline = {
            let s = sim();
            let (b, _) = open(&s);
            b.into_transport().log.len()
        };
        let s = sim();
        let (mut b, codec) = open(&s);
        let rep = apply(
            &mut b,
            codec,
            &tuning(),
            &[Event::ADVANCE_MODE],
            ApplyOpts {
                dry_run: true,
                ..opts()
            },
        )
        .unwrap();
        assert!(rep.render().contains("[dry-run]"));
        assert_eq!(s.borrow().reg(0x10, GAIN), Some(0xef));
        assert_eq!(b.into_transport().log.len(), baseline);
    }

    #[test]
    fn refuses_init_without_flag() {
        let s = sim();
        let (mut b, codec) = open(&s);
        let err = apply(&mut b, codec, &tuning(), &[Event::INIT], opts()).unwrap_err();
        assert!(err.to_string().contains("--allow-init"), "{err}");
        assert_eq!(s.borrow().reg(0x10, 0xc001), Some(0));
        let allow = ApplyOpts {
            allow_init: true,
            ..opts()
        };
        apply(&mut b, codec, &tuning(), &[Event::INIT], allow).unwrap();
        assert_eq!(s.borrow().reg(0x10, 0xc001), Some(1));
    }

    #[test]
    fn refuses_missing_event() {
        let s = sim();
        let (mut b, codec) = open(&s);
        let err = apply(&mut b, codec, &tuning(), &[Event::PLAY], opts()).unwrap_err();
        assert!(err.to_string().contains("no EVENT PLAY"), "{err}");
    }

    #[test]
    fn refuses_wrong_chip_without_writing() {
        let s = sim();
        let new = s.borrow().clone().with_reg(0x10, 0xc170, 0x1234);
        s.replace(new);
        let (mut b, codec) = open(&s);
        let err = apply(&mut b, codec, &tuning(), &[Event::ADVANCE_MODE], opts()).unwrap_err();
        assert!(err.to_string().contains("not a RT1316"), "{err}");
        assert_eq!(s.borrow().reg(0x10, GAIN), Some(0xef));
        assert!(status(&mut b, codec, &tuning(), false).is_err());
    }

    #[test]
    fn refuses_busy_bridge() {
        let s = sim();
        let new = s.borrow().clone().busy();
        s.replace(new);
        let (mut b, codec) = open(&s);
        let err = apply(&mut b, codec, &tuning(), &[Event::ADVANCE_MODE], opts()).unwrap_err();
        assert!(matches!(
            err.downcast_ref::<Error>(),
            Some(Error::BridgeBusy { .. })
        ));
    }

    #[test]
    fn refuses_ssid_and_width_mismatch() {
        let s = sim();
        let (mut b, codec) = open(&s);
        let mut t = tuning();
        t.codec_ssid = 0x1234_5678;
        let err = apply(&mut b, codec, &t, &[Event::POWERON], opts()).unwrap_err();
        assert!(err.to_string().contains("--force-ssid"), "{err}");
        let forced = ApplyOpts {
            force_ssid: true,
            ..opts()
        };
        apply(&mut b, codec, &t, &[Event::POWEROFF], forced).unwrap();
        let mut t = tuning();
        t.data_bytes = 2;
        let err = status(&mut b, codec, &t, false).unwrap_err();
        assert!(err.to_string().contains("widths"), "{err}");
    }

    #[test]
    fn alias_events() {
        assert_eq!(
            Alias::Mode {
                to: ModeArg::Advance
            }
            .event(),
            Event::ADVANCE_MODE
        );
        assert_eq!(Alias::Power { to: OnOff::Off }.event(), Event::POWEROFF);
        assert_eq!(
            Alias::Protection { to: OnOff::On }.event(),
            Event::PROTECTION_ON
        );
    }
}
