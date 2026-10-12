//! `rtk amp ... ab`: interactive A/B toggle between two tuning events while
//! music plays, restoring the amp's original register values on exit.
//!
//! The state machine ([`run_ab`]) is generic over the bridge transport, the
//! key source and the output, so it is tested against a simulated codec; the
//! terminal handling ([`RawTerm`], [`TermKeys`]) is the only real-I/O part.

use std::collections::BTreeMap;
use std::io::{IsTerminal as _, Read as _, Write};
use std::sync::atomic::{AtomicBool, Ordering};

use anyhow::{Context as _, Result, bail};
use hda_bridge::{Bridge, CodecId, Transport};
use rtam::Tuning;
use rtkampi::{AmpChip, Event};

use crate::amp_cmd::{
    ApplyOpts, ApplyReport, OpRow, RegKey, apply, final_writes, prepare, session,
};

/// One keypress, or the lack of one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Key {
    /// Apply the event behind slot `a`.
    A,
    /// Apply the event behind slot `b`.
    B,
    Toggle,
    /// Restore the original snapshot and keep going.
    Original,
    Quit,
    Other,
    /// Nothing pressed within the poll interval (lets the stop flag be seen).
    Idle,
    /// The key source is exhausted.
    Eof,
}

pub trait Keys {
    fn next_key(&mut self) -> Key;
}

#[derive(Debug, Clone, Copy)]
pub struct AbOpts {
    pub force_ssid: bool,
    /// Hide which physical event a key applies until quit.
    pub blind: bool,
    /// With `blind`: `a` applies the second event and `b` the first.
    pub swap: bool,
}

#[derive(Debug, PartialEq, Eq)]
pub struct AbSummary {
    /// Event behind key `a`, then key `b`.
    pub mapping: [Event; 2],
    pub switches: usize,
    pub restored: bool,
    pub restore_mismatches: usize,
}

/// Resolves the `ab` arguments: `mode`, or two event names/numbers.
///
/// # Errors
/// Unknown events, a wrong argument count, equal events or `INIT`.
pub fn resolve_pair(args: &[String]) -> Result<(Event, Event)> {
    let pair = match args {
        [m] if m.eq_ignore_ascii_case("mode") => (Event::BASIC_MODE, Event::ADVANCE_MODE),
        [a, b] => (
            crate::parse_event(a).map_err(anyhow::Error::msg)?,
            crate::parse_event(b).map_err(anyhow::Error::msg)?,
        ),
        _ => bail!("ab takes `mode` or two events"),
    };
    if pair.0 == pair.1 {
        bail!("ab needs two different events");
    }
    if pair.0 == Event::INIT || pair.1 == Event::INIT {
        bail!("INIT starts with a reset write and cannot be A/B compared");
    }
    Ok(pair)
}

/// Which of the two events the register values currently correspond to.
fn active_side(
    chip: &AmpChip,
    tuning: &Tuning,
    events: [Event; 2],
    regs: &BTreeMap<RegKey, u32>,
) -> [bool; 2] {
    events.map(|e| {
        let w = final_writes(tuning, e);
        !w.is_empty()
            && w.iter()
                .all(|(k, &v)| regs.get(k) == Some(&chip.expected_readback(k.1, v)))
    })
}

fn describe(matches: [bool; 2], events: [Event; 2]) -> String {
    match matches {
        [true, false] => format!("A ({})", events[0]),
        [false, true] => format!("B ({})", events[1]),
        [true, true] => "both (the events leave the same values)".to_owned(),
        [false, false] => "neither".to_owned(),
    }
}

/// Writes the snapshot back and reads it again; returns the mismatch count.
fn restore<T: Transport>(
    bridge: &mut Bridge<T>,
    amps: &[crate::amp::Amp],
    original: &BTreeMap<RegKey, u32>,
) -> Result<usize> {
    let (bad, diff) = session(bridge, amps, |b| {
        let mut bad = 0;
        for (&(slave7, reg), &val) in original {
            let Some(amp) = amps.iter().find(|a| a.bus.slave7 == slave7) else {
                continue;
            };
            // e.g. a power register read as 0x61 is restored by writing 0x71
            b.amp_write(&amp.bus, reg, amp.chip.write_for_readback(reg, val))?;
            if b.amp_read(&amp.bus, reg)? != val {
                bad += 1;
            }
        }
        Ok(bad)
    })?;
    if let Some(note) = crate::probe::restore_note(&diff) {
        bail!("{note}");
    }
    Ok(bad)
}

/// [`prepare`] plus the chip the amps share.
fn prepare_with_chip(
    tuning: &Tuning,
    codec: CodecId,
    force_ssid: bool,
) -> Result<(Vec<crate::amp::Amp>, &'static AmpChip)> {
    let amps = prepare(tuning, codec, force_ssid)?;
    let chip = amps.first().context("the tuning lists no amp")?.chip;
    Ok((amps, chip))
}

/// Current values of every register either event writes.
fn snapshot<T: Transport>(
    bridge: &mut Bridge<T>,
    amps: &[crate::amp::Amp],
    tuning: &Tuning,
    events: [Event; 2],
) -> Result<BTreeMap<RegKey, u32>> {
    let touched: std::collections::BTreeSet<RegKey> = events
        .iter()
        .flat_map(|&e| final_writes(tuning, e).into_keys())
        .collect();
    let (regs, _) = session(bridge, amps, |b| {
        let mut regs = BTreeMap::new();
        for &(slave7, reg) in &touched {
            if let Some(amp) = amps.iter().find(|a| a.bus.slave7 == slave7) {
                regs.insert((slave7, reg), b.amp_read(&amp.bus, reg)?);
            }
        }
        Ok(regs)
    })?;
    Ok(regs)
}

fn banner(
    out: &mut impl Write,
    chip: &AmpChip,
    blind: bool,
    physical: [Event; 2],
    original: &BTreeMap<RegKey, u32>,
    tuning: &Tuning,
) {
    if blind {
        let _ = writeln!(
            out,
            "blind A/B: keys a/b apply two hidden events (mapping revealed at quit)"
        );
    } else {
        let _ = writeln!(
            out,
            "A = {}, B = {}; currently active: {}",
            physical[0],
            physical[1],
            describe(active_side(chip, tuning, physical, original), physical)
        );
    }
    let _ = writeln!(
        out,
        "keys: a/b apply, space toggles, o restores original, q quits"
    );
}

/// Runs the interactive loop. The original register values are written back
/// on quit, interrupt, end of input and on any error.
///
/// # Errors
/// Failed static checks or ID check, or a bridge error (after the restore
/// was attempted; a failed restore is named in the error).
#[expect(
    clippy::too_many_arguments,
    reason = "bridge, codec, tuning, events, options and the three I/O ends are all distinct inputs"
)]
pub fn run_ab<T: Transport>(
    bridge: &mut Bridge<T>,
    codec: CodecId,
    tuning: &Tuning,
    events: (Event, Event),
    opts: AbOpts,
    keys: &mut impl Keys,
    out: &mut impl Write,
    stop: &AtomicBool,
) -> Result<AbSummary> {
    let physical = [events.0, events.1];
    if physical.contains(&Event::INIT) {
        bail!("INIT starts with a reset write and cannot be A/B compared");
    }
    for e in physical {
        if crate::amp_cmd::event_ops(tuning, e).is_none() {
            bail!("the tuning has no EVENT {e} section");
        }
    }
    let (amps, chip) = prepare_with_chip(tuning, codec, opts.force_ssid)?;
    let original = snapshot(bridge, &amps, tuning, physical)?;

    let swapped = opts.blind && opts.swap; // slot 0 = key a, slot 1 = key b
    let slots = if swapped {
        [physical[1], physical[0]]
    } else {
        physical
    };
    let slot_names = ["a", "b"];
    let start = active_side(chip, tuning, slots, &original);
    banner(out, chip, opts.blind, physical, &original, tuning);

    let start_slot = match start {
        [true, false] => Some(0),
        [false, true] => Some(1),
        _ => None,
    };
    let mut current = start_slot;
    let mut switches = 0;
    let mut dirty = false;
    let mut failure: Option<anyhow::Error> = None;
    let mut do_restore = false;
    while !stop.load(Ordering::Relaxed) {
        let key = keys.next_key();
        let slot = match key {
            Key::A => 0,
            Key::B => 1,
            Key::Toggle => usize::from(current != Some(1)),
            Key::Original => {
                do_restore = true;
                0
            }
            Key::Quit | Key::Eof => break,
            Key::Idle | Key::Other => continue,
        };
        if do_restore {
            do_restore = false;
            match restore(bridge, &amps, &original) {
                Ok(bad) => {
                    let _ = writeln!(out, "original restored ({bad} mismatch(es))");
                    current = start_slot;
                    dirty = bad > 0;
                }
                Err(e) => {
                    failure = Some(e.context("restoring the original values"));
                    break;
                }
            }
            continue;
        }
        dirty = true;
        let event = slots[slot];
        let o = ApplyOpts {
            force_ssid: opts.force_ssid,
            ..ApplyOpts::default()
        };
        match apply(bridge, codec, tuning, &[event], o) {
            Ok(rep) => {
                switches += 1;
                current = Some(slot);
                let label = if opts.blind {
                    format!("slot {}", slot_names[slot])
                } else {
                    format!("{} = {event}", slot_names[slot].to_uppercase())
                };
                print_switch(out, &label, &rep, !opts.blind);
            }
            Err(e) => {
                failure = Some(e.context(format!("applying {event}")));
                break;
            }
        }
    }

    let restore_result = finish_restore(bridge, &amps, &original, dirty, out);
    let (restored, restore_mismatches, restore_err) = match restore_result {
        Ok(r) => (r.is_some(), r.unwrap_or(0), None),
        Err(e) => (false, 0, Some(e)),
    };
    if opts.blind {
        let _ = writeln!(out, "mapping: a = {}, b = {}", slots[0], slots[1]);
    }
    match (failure, restore_err) {
        (Some(e), Some(r)) => Err(e.context(format!("and restoring failed: {r:#}"))),
        (Some(e), None) => Err(e),
        (None, Some(r)) => Err(r.context("restoring the original values")),
        (None, None) => Ok(AbSummary {
            mapping: slots,
            switches,
            restored,
            restore_mismatches,
        }),
    }
}

fn print_switch(out: &mut impl Write, label: &str, rep: &ApplyReport, detail: bool) {
    let _ = writeln!(out, "{label}: {} mismatch(es)", rep.mismatches());
    if !detail {
        return;
    }
    for op in rep.events.iter().flat_map(|e| &e.ops) {
        if let OpRow::Write {
            slave7,
            reg,
            val,
            expected,
            readback: Some(r),
        } = op
            && r != expected
        {
            let _ = writeln!(
                out,
                "  MISMATCH s{slave7:#04x} {reg:#x}: wrote {val:#x}, read back {r:#x}"
            );
        }
    }
}

/// Final restore step: prints the outcome; `Ok(None)` when nothing was pending.
fn finish_restore<T: Transport>(
    bridge: &mut Bridge<T>,
    amps: &[crate::amp::Amp],
    original: &BTreeMap<RegKey, u32>,
    dirty: bool,
    out: &mut impl Write,
) -> Result<Option<usize>> {
    if !dirty {
        let _ = writeln!(out, "no changes pending, nothing to restore");
        return Ok(None);
    }
    match restore(bridge, amps, original) {
        Ok(0) => {
            let _ = writeln!(out, "restored original values, verified");
            Ok(Some(0))
        }
        Ok(bad) => {
            let _ = writeln!(
                out,
                "restored original values: {bad} MISMATCH(ES) on read-back"
            );
            Ok(Some(bad))
        }
        Err(e) => {
            let _ = writeln!(out, "RESTORE FAILED: {e:#}");
            Err(e)
        }
    }
}

// ------------------------------------------------------------- terminal

static STOP: AtomicBool = AtomicBool::new(false);

extern "C" fn on_signal(_: nix::libc::c_int) {
    STOP.store(true, Ordering::Relaxed);
}

/// Terminal in no-echo, non-canonical mode (output processing untouched,
/// signals disabled so Ctrl-C arrives as a key); the old mode returns on drop.
#[derive(Debug)]
pub struct RawTerm {
    saved: nix::sys::termios::Termios,
}

impl RawTerm {
    /// # Errors
    /// Stdin is not a terminal or its mode cannot be changed.
    pub fn enter() -> Result<Self> {
        use nix::sys::termios::{
            LocalFlags, SetArg, SpecialCharacterIndices as C, tcgetattr, tcsetattr,
        };
        let stdin = std::io::stdin();
        if !stdin.is_terminal() {
            bail!("ab needs an interactive terminal on stdin");
        }
        let saved = tcgetattr(&stdin).context("reading terminal mode")?;
        let mut raw = saved.clone();
        raw.local_flags
            .remove(LocalFlags::ICANON | LocalFlags::ECHO | LocalFlags::ISIG);
        raw.control_chars[C::VMIN as usize] = 0;
        raw.control_chars[C::VTIME as usize] = 1;
        tcsetattr(&stdin, SetArg::TCSANOW, &raw).context("setting terminal mode")?;
        Ok(Self { saved })
    }
}

impl Drop for RawTerm {
    fn drop(&mut self) {
        let _ = nix::sys::termios::tcsetattr(
            std::io::stdin(),
            nix::sys::termios::SetArg::TCSANOW,
            &self.saved,
        );
    }
}

/// Keys read from the raw terminal, polling every 100 ms.
#[derive(Debug, Default)]
pub struct TermKeys;

impl Keys for TermKeys {
    fn next_key(&mut self) -> Key {
        let mut b = [0u8; 1];
        let n = std::io::stdin().lock().read(&mut b);
        match n {
            Ok(1) => match b[0] {
                b'a' | b'A' => Key::A,
                b'b' | b'B' => Key::B,
                b' ' => Key::Toggle,
                b'o' | b'O' => Key::Original,
                b'q' | b'Q' | 3 | 4 => Key::Quit,
                _ => Key::Other,
            },
            Ok(_) => Key::Idle,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => Key::Idle,
            Err(_) => Key::Eof,
        }
    }
}

/// The real thing: raw terminal, SIGINT/SIGTERM handling, stdout.
///
/// # Errors
/// See [`run_ab`]; also a failed restore, or restore mismatches.
pub fn run_interactive<T: Transport>(
    bridge: &mut Bridge<T>,
    codec: CodecId,
    tuning: &Tuning,
    events: (Event, Event),
    opts: AbOpts,
) -> Result<()> {
    use nix::sys::signal::{SigHandler, Signal, signal};
    for sig in [Signal::SIGINT, Signal::SIGTERM] {
        // SAFETY: the handler only performs an atomic store, which is async-signal-safe.
        #[expect(unsafe_code, reason = "installing a flag-setting signal handler")]
        unsafe { signal(sig, SigHandler::Handler(on_signal)) }
            .with_context(|| format!("installing the {sig} handler"))?;
    }
    let term = RawTerm::enter()?;
    let summary = run_ab(
        bridge,
        codec,
        tuning,
        events,
        opts,
        &mut TermKeys,
        &mut std::io::stdout(),
        &STOP,
    );
    drop(term);
    let summary = summary?;
    if summary.restore_mismatches > 0 {
        bail!(
            "{} register(s) did not read back as the original",
            summary.restore_mismatches
        );
    }
    Ok(())
}

/// Coin flip for `--blind` (clock-based; unbiased listening needs no more).
#[must_use]
pub fn coin() -> bool {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .is_ok_and(|d| d.subsec_micros() % 2 == 1)
}

#[cfg(test)]
mod tests {
    use super::*;
    use hda_bridge::Verb;
    use hda_bridge::testing::SimCodec;
    use rtam::{Op, Section};
    use std::cell::{Cell, RefCell};
    use std::rc::Rc;

    const GAIN: u32 = 0xc012;
    const POWER: u32 = 0xc09c;

    fn w(reg: u32, val: u32) -> Op {
        Op::Write {
            slave7: 0x10,
            reg,
            val,
        }
    }

    fn tuning() -> Tuning {
        let ev = |event, ops| Section::Event { event, ops };
        Tuning {
            codec_ssid: 0x1462_131e,
            amp_type: 0x1316,
            addr_bytes: 4,
            data_bytes: 1,
            slaves7: vec![0x10],
            sections: vec![
                ev(Event::INIT, vec![w(0xc001, 1)]),
                ev(Event::BASIC_MODE, vec![w(GAIN, 0xef)]),
                ev(Event::ADVANCE_MODE, vec![w(GAIN, 0xf8), w(POWER, 0x70)]),
            ],
        }
    }

    type Sim = Rc<RefCell<SimCodec>>;

    fn sim(gain: u32) -> Sim {
        Rc::new(RefCell::new(
            SimCodec::alc274_rt1316()
                .with_reg(0x10, GAIN, gain)
                .with_reg(0x10, POWER, 0x61)
                .with_reg(0x10, 0xc001, 0),
        ))
    }

    /// Transport that fails exactly one verb once armed.
    struct Flaky {
        sim: Sim,
        armed: Rc<Cell<bool>>,
    }

    impl Transport for Flaky {
        fn exec(&mut self, v: Verb) -> std::io::Result<u32> {
            if self.armed.replace(false) {
                return Err(std::io::Error::other("injected"));
            }
            Ok(self.sim.borrow_mut().step(v))
        }
    }

    fn open(sim: &Sim, armed: &Rc<Cell<bool>>) -> (Bridge<Flaky>, CodecId) {
        Bridge::open(Flaky {
            sim: Rc::clone(sim),
            armed: Rc::clone(armed),
        })
        .unwrap()
    }

    struct Script {
        keys: Vec<Key>,
        pos: usize,
        before: Box<dyn FnMut(usize)>,
    }

    impl Script {
        fn new(keys: &[Key]) -> Self {
            Self {
                keys: keys.to_vec(),
                pos: 0,
                before: Box::new(|_| {}),
            }
        }
    }

    impl Keys for Script {
        fn next_key(&mut self) -> Key {
            (self.before)(self.pos);
            let k = self.keys.get(self.pos).copied().unwrap_or(Key::Eof);
            self.pos += 1;
            k
        }
    }

    const OPTS: AbOpts = AbOpts {
        force_ssid: false,
        blind: false,
        swap: false,
    };

    fn run(
        sim: &Sim,
        keys: &mut Script,
        opts: AbOpts,
        pair: (Event, Event),
    ) -> (Result<AbSummary>, String) {
        let armed = Rc::new(Cell::new(false));
        run_armed(sim, &armed, keys, opts, pair)
    }

    fn run_armed(
        sim: &Sim,
        armed: &Rc<Cell<bool>>,
        keys: &mut Script,
        opts: AbOpts,
        pair: (Event, Event),
    ) -> (Result<AbSummary>, String) {
        let (mut b, codec) = open(sim, armed);
        let mut out = Vec::new();
        let r = run_ab(
            &mut b,
            codec,
            &tuning(),
            pair,
            opts,
            keys,
            &mut out,
            &AtomicBool::new(false),
        );
        (r, String::from_utf8(out).unwrap())
    }

    struct StopAfterB<'a>(&'a AtomicBool, bool);
    impl Keys for StopAfterB<'_> {
        fn next_key(&mut self) -> Key {
            if self.1 {
                self.0.store(true, Ordering::Relaxed);
                Key::Idle
            } else {
                self.1 = true;
                Key::B
            }
        }
    }

    const MODE: (Event, Event) = (Event::BASIC_MODE, Event::ADVANCE_MODE);

    fn gain(s: &Sim) -> Option<u32> {
        s.borrow().reg(0x10, GAIN)
    }

    #[test]
    fn toggle_sequence_then_restore_on_quit() {
        let s = sim(0xef);
        let log = Rc::new(RefCell::new(Vec::new()));
        let mut keys = Script::new(&[Key::Toggle, Key::Toggle, Key::A, Key::B, Key::Quit]);
        let (l, s2) = (Rc::clone(&log), Rc::clone(&s));
        keys.before = Box::new(move |_| l.borrow_mut().push(gain(&s2)));
        // original is Basic (A): toggle -> B, toggle -> A, a, b
        let (r, out) = run(&s, &mut keys, OPTS, MODE);
        assert_eq!(
            *log.borrow(),
            [Some(0xef), Some(0xf8), Some(0xef), Some(0xef), Some(0xf8)]
        );
        let sum = r.unwrap();
        assert_eq!(
            (sum.switches, sum.restored, sum.restore_mismatches),
            (4, true, 0)
        );
        assert!(out.contains("currently active: A (BASIC_MODE)"), "{out}");
        assert!(out.contains("B = ADVANCE_MODE: 0 mismatch"), "{out}");
        assert!(out.contains("verified"), "{out}");
        assert_eq!(gain(&s), Some(0xef));
        assert_eq!(s.borrow().reg(0x10, POWER), Some(0x61));
    }

    #[test]
    fn nothing_applied_nothing_restored() {
        let s = sim(0x12);
        let (r, out) = run(
            &s,
            &mut Script::new(&[Key::Other, Key::Idle, Key::Quit]),
            OPTS,
            MODE,
        );
        assert!(!r.unwrap().restored);
        assert!(out.contains("active: neither"), "{out}");
        assert!(out.contains("nothing to restore"), "{out}");
    }

    #[test]
    fn original_key_restores_and_continues() {
        let s = sim(0x12);
        let mut keys = Script::new(&[Key::B, Key::Original, Key::Quit]);
        let log = Rc::new(RefCell::new(Vec::new()));
        let (l, s2) = (Rc::clone(&log), Rc::clone(&s));
        keys.before = Box::new(move |_| l.borrow_mut().push(gain(&s2)));
        let (r, out) = run(&s, &mut keys, OPTS, MODE);
        assert_eq!(*log.borrow(), [Some(0x12), Some(0xf8), Some(0x12)]);
        assert!(out.contains("original restored"), "{out}");
        r.unwrap();
        assert_eq!(gain(&s), Some(0x12));
    }

    #[test]
    fn stop_flag_and_eof_restore() {
        let s = sim(0xef);
        let (mut b, codec) = open(&s, &Rc::new(Cell::new(false)));
        let stop = AtomicBool::new(false);
        let mut out = Vec::new();
        let r = run_ab(
            &mut b,
            codec,
            &tuning(),
            MODE,
            OPTS,
            &mut StopAfterB(&stop, false),
            &mut out,
            &stop,
        )
        .unwrap();
        assert!(r.restored);
        assert_eq!(gain(&s), Some(0xef));
        let s = sim(0xef);
        let (r, _) = run(&s, &mut Script::new(&[Key::B]), OPTS, MODE);
        assert!(r.unwrap().restored);
        assert_eq!(gain(&s), Some(0xef));
    }

    #[test]
    fn restore_after_error() {
        let s = sim(0xef);
        let armed = Rc::new(Cell::new(false));
        let mut keys = Script::new(&[Key::B, Key::A, Key::Quit]);
        let a2 = Rc::clone(&armed);
        keys.before = Box::new(move |i| a2.set(i == 1));
        let (r, out) = run_armed(&s, &armed, &mut keys, OPTS, MODE);
        let err = format!("{:#}", r.unwrap_err());
        assert!(err.contains("applying BASIC_MODE"), "{err}");
        assert!(out.contains("restored original values, verified"), "{out}");
        assert_eq!(gain(&s), Some(0xef));
        assert_eq!(s.borrow().reg(0x10, POWER), Some(0x61));
    }

    #[test]
    fn blind_hides_then_reveals_mapping() {
        for swap in [false, true] {
            let s = sim(0xef);
            let opts = AbOpts {
                blind: true,
                swap,
                ..OPTS
            };
            let (r, out) = run(&s, &mut Script::new(&[Key::A, Key::Quit]), opts, MODE);
            let sum = r.unwrap();
            let (first, second) = if swap {
                (Event::ADVANCE_MODE, Event::BASIC_MODE)
            } else {
                MODE
            };
            assert_eq!(sum.mapping, [first, second]);
            assert!(out.contains("slot a: 0 mismatch"), "{out}");
            let (hidden, shown) = out.split_once("mapping:").unwrap();
            assert!(!hidden.contains("MODE"), "{out}");
            assert!(
                shown.contains(&format!("a = {first}, b = {second}")),
                "{out}"
            );
        }
    }

    #[test]
    fn refuses_bad_events_and_id_mismatch() {
        let s = sim(0xef);
        let (r, _) = run(
            &s,
            &mut Script::new(&[]),
            OPTS,
            (Event::INIT, Event::BASIC_MODE),
        );
        assert!(format!("{:#}", r.unwrap_err()).contains("INIT"));
        let (r, _) = run(
            &s,
            &mut Script::new(&[]),
            OPTS,
            (Event::PLAY, Event::BASIC_MODE),
        );
        assert!(format!("{:#}", r.unwrap_err()).contains("no EVENT PLAY"));
        assert!(resolve_pair(&["init".into(), "basic_mode".into()]).is_err());
        assert!(resolve_pair(&["nonsense".into(), "basic_mode".into()]).is_err());
        assert!(resolve_pair(&["basic_mode".into(), "basic_mode".into()]).is_err());
        assert_eq!(resolve_pair(&["mode".into()]).unwrap(), MODE);
        let bad = Rc::new(RefCell::new(
            s.borrow().clone().with_reg(0x10, 0xc170, 0x1234),
        ));
        let (r, out) = run(&bad, &mut Script::new(&[Key::B]), OPTS, MODE);
        assert!(format!("{:#}", r.unwrap_err()).contains("not a RT1316"));
        assert!(out.is_empty());
        assert_eq!(gain(&bad), Some(0xef));
    }
}
