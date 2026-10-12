//! `rtk probe`: identify the codec and its hidden smart amp over hwdep.
//!
//! Staged so each step is only as invasive as needed:
//! 1. [`inspect`] identifies the codec and snapshots the bridge COEF window
//!    (get-verbs only, plus moving the COEF index pointer, which the kernel
//!    driver always sets before its own accesses);
//! 2. [`scan`] / [`regdump`] / [`crate::sentinel`] read (or, for the sentinel,
//!    write) amp registers; this writes bridge COEFs, so they run inside a
//!    snapshot/restore session and refuse to start on a busy bridge.

use std::fmt::Write as _;
use std::path::PathBuf;

use anyhow::{Context as _, Result};
use hda_bridge::layout::{CTRL_BUSY, for_codec};
use hda_bridge::{AmpBus, Bridge, CodecId, CoefDiff, Error, Hwdep, Transport};
use rtkampi::{AmpChip, Event, RegTargets, Script};
use serde::Serialize;

use crate::amp::Amp;
use crate::sentinel;
use crate::ssid;

/// First Realtek codec with a known bridge layout, from `/proc/asound`.
///
/// # Errors
/// No such codec, or `/proc/asound` unreadable.
pub fn find_device() -> Result<PathBuf> {
    Hwdep::discover()
        .context("reading /proc/asound")?
        .into_iter()
        .find(|&(_, id)| for_codec(id).is_some())
        .map(|(path, _)| path)
        .context("no Realtek codec with a known I2C bridge layout in /proc/asound")
}

#[derive(Debug, Serialize)]
pub struct Inspection {
    pub codec: CodecId,
    pub layout: &'static str,
    pub coefs: Vec<(u16, u16)>,
    pub ctrl_busy: bool,
}

/// Identification plus bridge COEF snapshot; never starts a transaction.
///
/// # Errors
/// Transport failures, or a codec without a known bridge layout.
pub fn inspect<T: Transport>(transport: T) -> Result<(Bridge<T>, Inspection)> {
    let (mut bridge, codec) = Bridge::open(transport).context("identifying codec")?;
    let snapshot = bridge.snapshot().context("reading bridge COEFs")?;
    let inspection = Inspection {
        codec,
        layout: bridge.layout().name,
        coefs: snapshot.values().to_vec(),
        ctrl_busy: snapshot.ctrl() & CTRL_BUSY != 0,
    };
    Ok((bridge, inspection))
}

/// `restore: DIFFERENCES ...` for bridge COEFs that did not come back.
#[must_use]
pub fn restore_note(diff: &[CoefDiff]) -> Option<String> {
    if diff.is_empty() {
        return None;
    }
    let list: Vec<_> = diff
        .iter()
        .map(|d| format!("{:#04x} {:#06x}->{:#06x}", d.index, d.before, d.after))
        .collect();
    Some(format!("restore: DIFFERENCES {}", list.join(", ")))
}

#[derive(Debug, Serialize)]
pub struct SlaveResult {
    pub slave7: u16,
    pub vendor: Option<u32>,
    pub device: Option<u32>,
    /// Control COEF after the ID reads (status bits for diagnosis).
    pub ctrl_after: u16,
    pub error: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct Scan {
    pub chip: &'static str,
    pub slaves: Vec<SlaveResult>,
    /// Bridge COEFs that differ after the restore, control excluded.
    pub restore_diff: Vec<CoefDiff>,
}

/// Slaves to try: the script's amps plus the chip's driver scan range.
#[must_use]
pub fn slaves_to_scan(chip: &AmpChip, script_slaves8: &[u8]) -> Vec<u16> {
    let mut slaves: Vec<u16> = script_slaves8.iter().map(|s| u16::from(s >> 1)).collect();
    if let Some(scan) = chip.scan {
        let (first, last) = scan.slaves7;
        slaves.extend(first..=last);
    }
    slaves.sort_unstable();
    slaves.dedup();
    slaves
}

/// Reads the ID registers of `chip` on each slave inside a restore session.
/// A busy bridge during the scan stops it and is recorded on that slave.
///
/// # Errors
/// Unknown widths/ID for the chip, a busy bridge before starting, or transport failures.
pub fn scan<T: Transport>(
    bridge: &mut Bridge<T>,
    chip: &'static AmpChip,
    slaves: &[u16],
) -> Result<Scan> {
    let amps = slaves
        .iter()
        .map(|&s| Amp::with_id(chip, s))
        .collect::<Result<Vec<_>>>()?;
    let ctrl_coef = bridge.layout().coef.ctrl;
    let guarded = bridge.guarded(|b| {
        let mut out = Vec::new();
        for amp in &amps {
            let id = amp.read_id(b);
            let ctrl_after = b.read_coef(ctrl_coef)?;
            let mut result = SlaveResult {
                slave7: amp.bus.slave7,
                vendor: None,
                device: None,
                ctrl_after,
                error: None,
            };
            match id {
                Ok(id) => {
                    result.vendor = id.map(|i| i.0);
                    result.device = id.and_then(|i| i.1);
                    out.push(result);
                }
                Err(Error::Busy { ctrl }) => {
                    result.error = Some(format!("busy (ctrl {ctrl:#06x})"));
                    out.push(result);
                    break;
                }
                Err(e) => return Err(e),
            }
        }
        Ok(out)
    })?;
    Ok(Scan {
        chip: chip.name,
        slaves: guarded.value,
        restore_diff: guarded.restore_diff,
    })
}

/// One amp register the scripts write, its targets and its current value.
#[derive(Debug, Serialize)]
pub struct RegRow {
    #[serde(flatten)]
    pub target: RegTargets,
    pub current: Option<u32>,
}

impl RegRow {
    /// The current value differs from the first (usually INIT) target.
    #[must_use]
    pub fn differs(&self) -> bool {
        self.current != self.target.targets.first().map(|t| t.1)
    }
}

#[derive(Debug, Serialize)]
pub struct RegDump {
    pub rows: Vec<RegRow>,
    pub restore_diff: Vec<CoefDiff>,
}

/// Reads the current value of every register `script` writes for `events`.
///
/// # Errors
/// Unsupported chip widths, a busy bridge, or transport failures.
pub fn regdump<T: Transport>(
    bridge: &mut Bridge<T>,
    chip: &'static AmpChip,
    script: &Script,
    events: &[Event],
) -> Result<RegDump> {
    let amp = Amp::new(chip, 0)?;
    let targets = script.writes(events);
    let guarded = bridge.guarded(|b| {
        targets
            .iter()
            .map(|t| {
                let bus = AmpBus {
                    slave7: t.slave7,
                    ..amp.bus
                };
                b.amp_read(&bus, t.addr)
            })
            .collect::<Result<Vec<_>, Error>>()
    })?;
    let rows = targets
        .into_iter()
        .zip(guarded.value)
        .map(|(target, now)| RegRow {
            target,
            current: Some(now),
        })
        .collect();
    Ok(RegDump {
        rows,
        restore_diff: guarded.restore_diff,
    })
}

/// Everything one `rtk probe` run found.
#[derive(Debug, Serialize)]
pub struct Probe {
    pub device: PathBuf,
    pub inspection: Inspection,
    pub amp: Option<String>,
    pub planned: Vec<u16>,
    /// Non-fatal problems, e.g. an unreadable DAT.
    pub warnings: Vec<String>,
    pub scan: Option<Scan>,
    pub regdump: Option<RegDump>,
    pub sentinel: Option<sentinel::Report>,
}

/// The report as pretty JSON or text.
///
/// # Errors
/// JSON serialisation failure.
pub fn render_all(probe: &Probe, json: bool) -> Result<String> {
    if json {
        return Ok(serde_json::to_string_pretty(probe)? + "\n");
    }
    let mut out = render(probe);
    if let Some(dump) = &probe.regdump {
        out.push_str(&render_regdump(dump));
    }
    if let Some(report) = &probe.sentinel {
        out.push_str(&report.render());
    }
    Ok(out)
}

/// Table of current values vs script targets; `*` marks registers whose
/// current value differs from the first (usually INIT) target.
fn render_regdump(dump: &RegDump) -> String {
    let mut s = String::new();
    let differ = dump.rows.iter().filter(|r| r.differs()).count();
    let _ = writeln!(
        s,
        "{} registers, {differ} differ from their first script target (*)",
        dump.rows.len()
    );
    for r in &dump.rows {
        let mark = if r.differs() { '*' } else { ' ' };
        let now = r
            .current
            .map_or_else(|| "-".to_owned(), |v| format!("{v:#04x}"));
        let targets: Vec<_> = r
            .target
            .targets
            .iter()
            .map(|(e, v)| format!("{e}={v:#04x}"))
            .collect();
        let _ = writeln!(
            s,
            "{mark} slave {:#04x} {:#06x}  now {now:>5}  {}",
            r.target.slave7,
            r.target.addr,
            targets.join(" ")
        );
    }
    if let Some(note) = restore_note(&dump.restore_diff) {
        let _ = writeln!(s, "{note}");
    }
    s
}

/// Header, bridge state and (if run) the scan.
fn render(p: &Probe) -> String {
    let ins = &p.inspection;
    let mut s = String::new();
    for w in &p.warnings {
        let _ = writeln!(s, "warning: {w}");
    }
    let _ = writeln!(
        s,
        "device {}  codec {}  subsystem {}  bridge layout {}",
        p.device.display(),
        ssid::format(ins.codec.vendor_device),
        ssid::format(ins.codec.subsystem),
        ins.layout
    );
    let coefs: Vec<_> = ins
        .coefs
        .iter()
        .map(|(i, v)| format!("{i:#04x}={v:#06x}"))
        .collect();
    let _ = writeln!(
        s,
        "bridge COEFs: {}  ({})",
        coefs.join(" "),
        if ins.ctrl_busy { "BUSY" } else { "idle" }
    );
    let _ = writeln!(
        s,
        "amp: {}",
        p.amp
            .as_deref()
            .unwrap_or("unknown (no DAT entry; use --amp)")
    );
    let Some(scan) = &p.scan else {
        let list: Vec<_> = p.planned.iter().map(|s| format!("{s:#04x}")).collect();
        let _ = writeln!(
            s,
            "scan not run; would read ID registers on slaves {} (rerun with --scan)",
            list.join(" ")
        );
        return s;
    };
    let layout = for_codec(ins.codec.vendor_device);
    for r in &scan.slaves {
        let opt = |v: Option<u32>| v.map_or_else(|| "-".to_owned(), |v| format!("{v:#06x}"));
        let state =
            layout
                .and_then(|l| l.parse_status(r.ctrl_after))
                .map_or("unrecognised", |st| match (st.busy, st.done) {
                    (true, _) => "busy",
                    (false, true) => "done",
                    (false, false) => "started",
                });
        let _ = writeln!(
            s,
            "  slave {:#04x}: vendor {} device {} ctrl {:#06x} ({state}){}",
            r.slave7,
            opt(r.vendor),
            opt(r.device),
            r.ctrl_after,
            r.error
                .as_deref()
                .map(|e| format!("  {e}"))
                .unwrap_or_default()
        );
    }
    match restore_note(&scan.restore_diff) {
        Some(note) => {
            let _ = writeln!(s, "{note}");
        }
        None => {
            let _ = writeln!(
                s,
                "restore: bridge COEFs back to their previous values (control excluded)"
            );
        }
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::script;
    use hda_bridge::testing::SimCodec;
    use hda_bridge::verb::CoefVerb;
    use hda_bridge::{Mock, Verb};

    fn open(sim: SimCodec) -> (Bridge<Mock<impl FnMut(Verb) -> u32>>, Inspection) {
        inspect(Mock::new(sim.into_fn())).unwrap()
    }

    #[test]
    fn inspect_uses_no_set_proc_coef() {
        let (bridge, ins) = open(SimCodec::alc274_rt1316());
        assert_eq!(
            (ins.codec.vendor_device, ins.layout, ins.ctrl_busy),
            (0x10ec_0274, "alc225", false)
        );
        let log = bridge.into_transport().log;
        assert!(
            !log.iter()
                .any(|v| matches!(v.coef(), Some(CoefVerb::SetValue(_))))
        );
    }

    #[test]
    fn scan_finds_rt1316_and_restores() {
        let chip = rtkampi::chip(0x1316).unwrap();
        let (mut bridge, _) = open(SimCodec::alc274_rt1316());
        let slaves = slaves_to_scan(chip, &[0x20]);
        assert_eq!(slaves, [0x10, 0x11, 0x12, 0x13]);
        let scan = scan(&mut bridge, chip, &slaves).unwrap();
        assert_eq!(
            (scan.slaves[0].vendor, scan.slaves[0].device),
            (Some(0x10ec), Some(0x1316))
        );
        assert!(
            scan.slaves[1..]
                .iter()
                .all(|r| r.vendor == Some(0xffff) && r.device.is_none())
        );
        assert_eq!(scan.restore_diff, []);
    }

    #[test]
    fn regdump_reads_registers_and_marks_differences() {
        let chip = rtkampi::chip(0x1316).unwrap();
        let sim = SimCodec::alc274_rt1316()
            .with_reg(0x10, 0xc001, 0x01)
            .with_reg(0x10, 0xc09c, 0x70);
        let (mut bridge, ins) = open(sim);
        let script = script(&[(Event::INIT, &[(0xc001, 0x01), (0xc09c, 0x71)])]);
        let dump = regdump(&mut bridge, chip, &script, &[Event::INIT]).unwrap();
        assert_eq!(
            dump.rows.iter().map(|r| r.current).collect::<Vec<_>>(),
            [Some(0x01), Some(0x70)]
        );
        assert_eq!(dump.restore_diff, []);
        let text = render_all(
            &Probe {
                device: "/dev/snd/hwC0D0".into(),
                inspection: ins,
                amp: None,
                planned: vec![],
                warnings: vec![],
                scan: None,
                regdump: Some(dump),
                sentinel: None,
            },
            false,
        )
        .unwrap();
        assert!(text.contains("1 differ"), "{text}");
        assert!(text.contains("* slave 0x10 0xc09c"), "{text}");
        assert!(text.contains("1462:131e"), "{text}");
    }

    /// `RTAIODAT=path cargo test -p rtk-tool -- --ignored`
    #[test]
    #[ignore = "needs a locally extracted RTAIODAT.DAT"]
    fn ms16v5_script_registers() {
        let data = std::fs::read(std::env::var("RTAIODAT").unwrap()).unwrap();
        let db = rtaiodat::Database::parse(&data).unwrap();
        let blob = db.blobs_for_ssid(0x1462_131e).next().unwrap();
        let section = db
            .sections(blob)
            .find(|s| s.kind().0 == rtaiodat::SectionKind::AmpScript)
            .unwrap();
        let script = Script::parse(section.payload).unwrap();
        let rows = script.writes(&[
            Event::INIT,
            Event::POWERON,
            Event::PROTECTION_ON,
            Event::BASIC_MODE,
            Event::ADVANCE_MODE,
        ]);
        assert!(rows.iter().all(|r| r.slave7 == 0x10));
        let pwr = rows.iter().find(|r| r.addr == 0xc09c).unwrap();
        assert_eq!(pwr.targets, [(Event::INIT, 0x71), (Event::POWERON, 0x71)]);
        assert!(rows.len() >= 39, "{}", rows.len());
    }

    #[test]
    fn refuses_busy_bridge() {
        let (mut bridge, ins) = open(SimCodec::alc274_rt1316().busy());
        assert!(ins.ctrl_busy);
        let err = scan(&mut bridge, rtkampi::chip(0x1316).unwrap(), &[0x10]).unwrap_err();
        assert!(matches!(
            err.downcast_ref::<Error>(),
            Some(Error::BridgeBusy { .. })
        ));
    }

    #[test]
    fn restore_note_lists_differences() {
        assert_eq!(restore_note(&[]), None);
        let d = CoefDiff {
            index: 0x6b,
            before: 1,
            after: 2,
        };
        assert_eq!(
            restore_note(&[d]).as_deref(),
            Some("restore: DIFFERENCES 0x6b 0x0001->0x0002")
        );
    }
}
