//! `rtk`: inspect Realtek RTAIODAT tuning data and emit kernel tables.

mod ab_cmd;
mod amp;
mod amp_cmd;
mod capture;
mod census;
mod dump;
mod emit_c;
mod emit_fw;
mod eq;
mod etl_cmd;
mod inventory;
mod oracle;
mod probe;
mod regs_cmd;
mod select;
mod sentinel;
mod ssid;

use std::io::Write as _;
use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result, anyhow, bail};
use clap::{Parser, Subcommand};
use hda_bridge::verb::parse_num;
use rtaiodat::{Blob, Database};
use rtkampi::{AmpChip, Event, Script};

#[derive(Debug, Parser)]
#[command(name = "rtk", version, about)]
struct Cli {
    /// Path to the Realtek tuning database RTAIODAT.DAT (see audio/README.md for how to get it).
    #[arg(long, global = true, env = "RTAIODAT")]
    dat: Option<PathBuf>,
    /// Drive the bridge even if a kernel driver is bound to an amp (races its `coef_mutex`).
    #[arg(long, global = true)]
    force_bridge: bool,
    #[command(subcommand)]
    command: Command,
}

#[derive(Debug, Subcommand)]
enum Command {
    /// List all blobs with SSID ranges, sections and amp summary.
    Inventory {
        /// Only blobs whose name contains this text (case-insensitive).
        #[arg(long)]
        filter: Option<String>,
        #[arg(long)]
        json: bool,
    },
    /// Classify every blob (vendor, sections, decoded EQ curve, DRC, amp EQ).
    Census {
        /// Print the one-row-per-blob TSV instead of the summary.
        #[arg(long)]
        tsv: bool,
        /// Older DAT to compare blob contents with.
        #[arg(long)]
        compare: Option<PathBuf>,
    },
    /// Decode the EQ sections (RTEQEX*, RTHDAEQ*) of a blob by SSID or name.
    Eq {
        /// `1462:131e`, `0x1462131e`, `1462131e`, or a blob name.
        target: String,
        #[arg(long)]
        json: bool,
    },
    /// Decode a blob selected by SSID or name.
    Dump {
        /// `1462:131e`, `0x1462131e`, `1462131e`, or a blob name.
        target: String,
        #[arg(long)]
        json: bool,
    },
    /// Emit C tables for the kernel quirk.
    EmitC {
        /// `1462:131e`, `0x1462131e`, `1462131e`, or a blob name.
        target: String,
        /// C identifier prefix (default: `alc_rt<amp>_<ssid>`).
        #[arg(long)]
        prefix: Option<String>,
        /// Comma-separated event names or numbers.
        #[arg(long, value_delimiter = ',', value_parser = parse_event)]
        events: Vec<Event>,
        /// Comment out unsupported ops and conditional records instead of failing.
        #[arg(long)]
        skip_unsupported: bool,
        /// Index into the candidate list when several amp scripts match.
        #[arg(long)]
        pick: Option<usize>,
    },
    /// Emit the RTAM tuning firmware file for the kernel driver.
    EmitFw {
        /// `1462:131e`, `0x1462131e`, `1462131e`, or a blob name.
        target: String,
        /// Comma-separated event names or numbers (default: the eight events
        /// the kernel driver replays, see `rtam::DEFAULT_EVENTS`).
        #[arg(long, value_delimiter = ',', value_parser = parse_event)]
        events: Vec<Event>,
        /// Drop unsupported ops with a warning instead of failing.
        #[arg(long)]
        skip_unsupported: bool,
        /// Index into the candidate list when several amp scripts match.
        #[arg(long)]
        pick: Option<usize>,
        /// Output path (default: `<chip>-hda-<ssid>.bin` in the current directory).
        #[arg(short, long)]
        output: Option<PathBuf>,
    },
    /// Parse and pretty-print an RTAM tuning file.
    FwDump {
        /// Path of the tuning file.
        path: PathBuf,
    },
    /// Compare a blob's amp writes with a captured Windows verb trace.
    Oracle {
        /// `1462:131e`, `0x1462131e`, `1462131e`, or a blob name.
        target: String,
        /// Capture: `hda-verb` triples or `BANK ADDR HI LO STROBE` op table.
        capture: PathBuf,
        /// Bridge layout of the capturing codec, as codec ID (e.g. 0x10ec0298).
        #[arg(long, default_value = "0x10ec0298", value_parser = parse_codec)]
        codec: u32,
        /// Comma-separated events whose writes are expected (default: INIT).
        #[arg(long, value_delimiter = ',', value_parser = parse_event)]
        events: Vec<Event>,
        /// Collapse immediately repeated captured writes.
        #[arg(long)]
        dedup: bool,
        /// Compare register sequences only, ignoring values.
        #[arg(long)]
        addr_only: bool,
        /// Maximum differences listed per kind.
        #[arg(long, default_value_t = 20)]
        show: usize,
        /// Index into the candidate list when several amp scripts match.
        #[arg(long)]
        pick: Option<usize>,
    },
    /// Identify the codec and its hidden amp over hwdep (read-only unless --scan/--regdump).
    Probe(ProbeArgs),
    /// Live A/B: apply the tuning's event sequences to the amp over hwdep.
    ///
    /// Bypasses the kernel driver's `coef_mutex`: use only while no driver
    /// touches the bridge.
    Amp(AmpArgs),
    /// Decode an ETW trace (.etl) of RTKVHD64.sys: verbs, COEFs, amp I2C, V/I and stream state.
    Etl(etl_cmd::EtlArgs),
    /// Provenance-tagged register maps (RT1316, ALC274 COEFs): list them or annotate a dump.
    Regs(regs_cmd::RegsArgs),
}

#[derive(Debug, clap::Args)]
struct AmpArgs {
    /// hwdep node (default: first Realtek codec with a known bridge layout).
    #[arg(long)]
    device: Option<PathBuf>,
    /// RTAM tuning file (instead of building the tuning from the DAT).
    #[arg(long, conflicts_with_all = ["target", "pick"])]
    fw: Option<PathBuf>,
    /// Accept a tuning whose SSID differs from the codec's.
    #[arg(long, global = true)]
    force_ssid: bool,
    #[arg(long, global = true)]
    json: bool,
    /// `1462:131e`, `0x1462131e`, `1462131e`, or a blob name (from the DAT).
    #[arg(required_unless_present = "fw")]
    target: Option<String>,
    /// Index into the candidate list when several amp scripts match.
    #[arg(long)]
    pick: Option<usize>,
    #[command(flatten)]
    flags: ApplyFlags,
    #[command(subcommand)]
    action: AmpAction,
}

#[derive(Debug, Clone, clap::Args)]
struct ApplyFlags {
    /// Only print the ops; touch nothing.
    #[arg(long, global = true)]
    dry_run: bool,
    /// Allow INIT (it starts with a reset write).
    #[arg(long, global = true)]
    allow_init: bool,
}

#[derive(Debug, Subcommand)]
enum AmpAction {
    /// Read the registers the tuning touches and derive mode/power/protection.
    Status,
    /// Apply events (comma-separated names or numbers) in order.
    Apply {
        #[arg(value_delimiter = ',', value_parser = parse_event, required = true)]
        events: Vec<Event>,
    },
    /// Interactive A/B listening loop: a/b apply, space toggles, o restores
    /// the original values, q quits (and restores).
    Ab {
        /// `mode` (`BASIC_MODE` vs `ADVANCE_MODE`) or two events.
        #[arg(num_args = 1..=2, required = true)]
        events: Vec<String>,
        /// Randomise which event each key applies; revealed at quit.
        #[arg(long)]
        blind: bool,
    },
    #[command(flatten)]
    Alias(amp_cmd::Alias),
}

#[derive(Debug, clap::Args)]
struct ProbeArgs {
    /// hwdep node (default: first Realtek codec with a known bridge layout).
    #[arg(long)]
    device: Option<PathBuf>,
    /// Read the amp ID registers (writes bridge COEFs, restored afterwards).
    #[arg(long)]
    scan: bool,
    /// Read every amp register the DAT script writes and compare with its targets
    /// (writes bridge COEFs, restored afterwards; amp registers are only read).
    #[arg(long)]
    regdump: bool,
    /// Events whose registers --regdump covers.
    #[arg(long, value_delimiter = ',', value_parser = parse_event,
          default_value = "INIT,POWERON,PROTECTION_ON,BASIC_MODE,ADVANCE_MODE")]
    events: Vec<Event>,
    /// Suspend/resume sentinel on the amp gain register (see `sentinel.rs`):
    /// `set` lowers one channel's gain 8 steps, `check` classifies, `clear` restores.
    #[arg(long, value_enum)]
    sentinel: Option<sentinel::Action>,
    /// Amp type to scan for (e.g. 0x1316) when the DAT has no entry.
    #[arg(long, value_parser = parse_codec)]
    amp: Option<u32>,
    #[arg(long)]
    json: bool,
}

/// Parses a codec ID (`0x10ec0298` or decimal).
fn parse_codec(s: &str) -> Result<u32, String> {
    parse_num(s.trim()).ok_or_else(|| format!("bad codec id {s:?}"))
}

/// Parses an event by symbolic name (any case) or number.
fn parse_event(s: &str) -> Result<Event, String> {
    let s = s.trim();
    Event::from_name(s)
        .or_else(|| parse_num(s).map(Event))
        .ok_or_else(|| format!("unknown event \"{s}\""))
}

/// `events`, or `default` when none were given.
fn events_or(events: &[Event], default: &[Event]) -> Vec<Event> {
    if events.is_empty() {
        default.to_vec()
    } else {
        events.to_vec()
    }
}

/// Space/comma separated lowercase hex bytes.
fn hex_join(bytes: &[u8], sep: &str, prefix: &str) -> String {
    bytes
        .iter()
        .map(|b| format!("{prefix}{b:02x}"))
        .collect::<Vec<_>>()
        .join(sep)
}

/// `RT1316 (4-byte address, 1-byte data)` or `unknown (widths unverified)`.
fn chip_summary(script: &Script) -> String {
    script.chip().map_or_else(
        || "unknown (widths unverified)".to_owned(),
        |c| {
            format!(
                "{} ({}-byte address, {}-byte data)",
                c.name, c.addr_bytes, c.data_bytes
            )
        },
    )
}

/// Blobs selected by an SSID or a name, plus the SSID if one was given.
fn resolve<'d>(db: &'d Database<'_>, target: &str) -> Result<(Vec<&'d Blob>, Option<u32>)> {
    if let Ok(ssid) = ssid::parse(target) {
        let blobs: Vec<_> = db.blobs_for_ssid(ssid).collect();
        if !blobs.is_empty() {
            return Ok((blobs, Some(ssid)));
        }
    }
    match db.blob_by_name(target) {
        Some(b) => Ok((vec![b], None)),
        None => bail!("no blob matches SSID or name \"{target}\""),
    }
}

/// The amp script chosen for `target`, with the SSID it was found under.
fn select<'d>(
    db: &'d Database<'_>,
    target: &str,
    pick: Option<usize>,
) -> Result<(select::Candidate<'d>, Option<u32>)> {
    let (blobs, ssid) = resolve(db, target)?;
    let chosen = select::pick(select::candidates(db, &blobs)?, pick, target)?;
    let ssid = ssid.or_else(|| db.ssid_ranges(chosen.blob.index).next().map(|r| r.first));
    Ok((chosen, ssid))
}

fn emit(
    db: &Database<'_>,
    target: &str,
    prefix: Option<&str>,
    events: &[Event],
    skip: bool,
    pick: Option<usize>,
) -> Result<String> {
    let (chosen, ssid) = select(db, target, pick)?;
    let prefix = prefix.map_or_else(
        || emit_c::default_prefix(chosen.script.amp_type, ssid, &chosen.blob.name),
        str::to_owned,
    );
    emit_c::generate(&emit_c::Input {
        blob_name: &chosen.blob.name,
        ssid,
        script: &chosen.script,
        prefix: &prefix,
        events: &events_or(events, &emit_c::DEFAULT_EVENTS),
        skip_unsupported: skip,
    })
}

/// The amp script for `subsystem` from the DAT and where it came from.
/// `Ok(None)` when there is no DAT file or no script for the subsystem.
fn dat_script(dat: Option<&Path>, subsystem: u32) -> Result<Option<(Script, String)>> {
    let Some(dat) = dat else {
        return Ok(None);
    };
    with_db(dat, |db| {
        let blobs: Vec<_> = db.blobs_for_ssid(subsystem).collect();
        let cands = select::candidates(db, &blobs)?;
        if cands.is_empty() {
            return Ok(None);
        }
        let cand = select::pick(cands, None, &ssid::format(subsystem))?;
        let origin = format!("DAT blob {}", cand.blob.name);
        Ok(Some((cand.script, origin)))
    })
}

/// The amp a probe run works on, resolved once from `--amp` and the DAT.
struct Target {
    chip: Option<&'static AmpChip>,
    origin: Option<String>,
    slaves8: Vec<u8>,
}

impl Target {
    fn resolve(amp: Option<u32>, script: Option<&(Script, String)>) -> Result<Self> {
        let chip = match amp {
            Some(t) => {
                let t = u16::try_from(t).context("--amp out of range")?;
                Some(
                    rtkampi::chip(t)
                        .with_context(|| format!("no chip table entry for {t:#06x}"))?,
                )
            }
            None => script.and_then(|(s, _)| s.chip()),
        };
        let origin = chip.map(|c| match (script, amp) {
            (_, Some(_)) => format!("{} (--amp)", c.name),
            (Some((_, from)), None) => format!("{} from {from}", c.name),
            (None, None) => c.name.to_owned(),
        });
        Ok(Self {
            chip,
            origin,
            slaves8: script.map(|(s, _)| s.slaves.clone()).unwrap_or_default(),
        })
    }

    fn chip(&self) -> Result<&'static AmpChip> {
        self.chip.ok_or_else(|| {
            anyhow!("no known amp chip (no DAT entry for this subsystem; pass --amp)")
        })
    }
}

/// Refuses to touch the bridge while a kernel driver is bound to an amp,
/// unless `force`. Returns the warning to print when forced over a binding.
fn guard_bridge(bound: &[hda_bridge::BoundAmp], force: bool) -> Result<Option<String>> {
    if bound.is_empty() {
        return Ok(None);
    }
    let list = bound
        .iter()
        .map(|b| format!("{} (driver {})", b.device, b.driver))
        .collect::<Vec<_>>()
        .join(", ");
    if force {
        return Ok(Some(format!(
            "warning: --force-bridge: kernel driver bound to {list}; COEF writes may interleave with its own"
        )));
    }
    bail!(
        "kernel driver bound to {list}: hwdep bypasses its coef_mutex, so concurrent COEF \
         writes can land in the wrong amp register. Read registers via the driver's regmap \
         debugfs (/sys/kernel/debug/regmap/<auxdev>-rt1316-hda/registers), unbind or unload \
         snd_hda_scodec_rt1316, or pass --force-bridge to proceed anyway"
    )
}

/// [`guard_bridge`] against the real sysfs; the warning goes to stderr.
fn check_bridge(force: bool) -> Result<()> {
    let bound = hda_bridge::bound_amps_sysfs().context("reading /sys/bus/auxiliary/devices")?;
    if let Some(w) = guard_bridge(&bound, force)? {
        let _ = writeln!(std::io::stderr(), "{w}");
    }
    Ok(())
}

fn probe(dat: Option<&Path>, args: &ProbeArgs, force_bridge: bool) -> Result<String> {
    check_bridge(force_bridge)?;
    let device = args.device.clone().map_or_else(probe::find_device, Ok)?;
    let transport = hda_bridge::Hwdep::open(&device)
        .with_context(|| format!("opening {}", device.display()))?;
    let (mut bridge, inspection) = probe::inspect(transport)?;
    let mut warnings = Vec::new();
    let script = dat_script(dat, inspection.codec.subsystem).unwrap_or_else(|e| {
        warnings.push(format!("ignoring DAT script: {e:#}"));
        None
    });
    let target = Target::resolve(args.amp, script.as_ref())?;
    let planned = target
        .chip
        .map(|c| probe::slaves_to_scan(c, &target.slaves8))
        .unwrap_or_default();
    let scan = if args.scan {
        Some(probe::scan(&mut bridge, target.chip()?, &planned)?)
    } else {
        None
    };
    let regdump = if args.regdump {
        let (script, _) = script
            .as_ref()
            .context("--regdump needs the DAT script for this subsystem")?;
        Some(probe::regdump(
            &mut bridge,
            target.chip()?,
            script,
            &args.events,
        )?)
    } else {
        None
    };
    let sentinel = match args.sentinel {
        Some(action) => {
            let (script, _) = script
                .as_ref()
                .context("--sentinel needs the DAT script for this subsystem")?;
            let slave7 = target
                .slaves8
                .first()
                .map(|s| u16::from(s >> 1))
                .context("--sentinel needs the DAT script's amp slave")?;
            Some(sentinel::run(
                &mut bridge,
                target.chip()?,
                script,
                slave7,
                action,
            )?)
        }
        None => None,
    };
    probe::render_all(
        &probe::Probe {
            device,
            inspection,
            amp: target.origin,
            planned,
            warnings,
            scan,
            regdump,
            sentinel,
        },
        args.json,
    )
}

/// The tuning `rtk amp` applies: an RTAM file, or built from the DAT script
/// exactly as `emit-fw` would. Warnings are lines for the report.
fn amp_tuning(dat: Option<&Path>, args: &AmpArgs) -> Result<(rtam::Tuning, Vec<String>)> {
    if let Some(path) = &args.fw {
        let bytes = std::fs::read(path).with_context(|| format!("reading {}", path.display()))?;
        let tuning =
            rtam::Tuning::parse(&bytes).with_context(|| format!("parsing {}", path.display()))?;
        return Ok((tuning, Vec::new()));
    }
    let target = args
        .target
        .as_deref()
        .context("give --fw or an SSID/name")?;
    with_db(need_dat(dat)?, |db| {
        let (chosen, ssid) = select(db, target, args.pick)?;
        let ssid = ssid.context("need an SSID (give one, or a name that has an SSID range)")?;
        let (tuning, warnings) =
            rtam::Tuning::from_script(&chosen.script, ssid, &rtam::DEFAULT_EVENTS, true)?;
        Ok((
            tuning,
            warnings
                .into_iter()
                .map(|w| format!("warning: {w}"))
                .collect(),
        ))
    })
}

fn amp_command(dat: Option<&Path>, args: &AmpArgs, force_bridge: bool) -> Result<String> {
    let (tuning, warnings) = amp_tuning(dat, args)?;
    if !args.flags.dry_run {
        check_bridge(force_bridge)?;
    }
    let device = args.device.clone().map_or_else(probe::find_device, Ok)?;
    let transport = hda_bridge::Hwdep::open(&device)
        .with_context(|| format!("opening {}", device.display()))?;
    let (mut bridge, inspection) = probe::inspect(transport)?;
    let codec = inspection.codec;
    let mut out = warnings.join("\n");
    if !out.is_empty() {
        out.push('\n');
    }
    let json = args.json;
    let opts = amp_cmd::ApplyOpts {
        dry_run: args.flags.dry_run,
        allow_init: args.flags.allow_init,
        force_ssid: args.force_ssid,
    };
    let events = match &args.action {
        AmpAction::Ab { events, blind } => {
            if args.flags.dry_run || args.flags.allow_init || json {
                bail!("ab is interactive: --dry-run, --allow-init and --json do not apply");
            }
            let pair = ab_cmd::resolve_pair(events)?;
            let opts = ab_cmd::AbOpts {
                force_ssid: args.force_ssid,
                blind: *blind,
                swap: *blind && ab_cmd::coin(),
            };
            let _ = write!(std::io::stdout(), "{out}");
            ab_cmd::run_interactive(&mut bridge, codec, &tuning, pair, opts)?;
            return Ok(String::new());
        }
        AmpAction::Status => {
            let st = amp_cmd::status(&mut bridge, codec, &tuning, args.force_ssid)?;
            return Ok(if json {
                serde_json::to_string_pretty(&st)? + "\n"
            } else {
                out + &st.render()
            });
        }
        AmpAction::Apply { events } => events.clone(),
        AmpAction::Alias(alias) => vec![alias.event()],
    };
    let rep = amp_cmd::apply(&mut bridge, codec, &tuning, &events, opts)?;
    Ok(if json {
        serde_json::to_string_pretty(&rep)? + "\n"
    } else {
        out + &rep.render()
    })
}

fn census_out(db: &Database<'_>, old: Option<&Database<'_>>, tsv: bool) -> Result<String> {
    let (rows, removed) = census::census(db, old);
    if tsv {
        Ok(census::tsv(&rows))
    } else {
        census::summary(&rows, &removed)
    }
}

/// Every decoded EQ section of `blobs`, one record per line.
fn eq_dump(db: &Database<'_>, blobs: &[&Blob], json: bool) -> Result<String> {
    use std::fmt::Write as _;
    let mut out = String::new();
    let mut all = Vec::new();
    for blob in blobs {
        for s in db.sections(blob) {
            let Some(sec) = eq::decode(&s.tag, s.payload) else {
                continue;
            };
            writeln!(out, "{} {} {}", blob.name, s.tag, sec.format.name())?;
            for (i, r) in sec.records.iter().enumerate() {
                let f = eq::Features::of(r);
                writeln!(
                    out,
                    "  rec{i} mask={:#x} [{}] class={} pilot={:.1} dB  {}",
                    r.mask,
                    f.tags().join(","),
                    f.primary(),
                    f.pilot_db,
                    r.describe()
                )?;
            }
            all.push((blob.name.clone(), s.tag.clone(), sec));
        }
    }
    if json {
        return Ok(serde_json::to_string_pretty(&all)? + "\n");
    }
    Ok(out)
}

/// The `--dat` path, or an error saying how to supply it.
fn need_dat(dat: Option<&Path>) -> Result<&Path> {
    dat.context(
        "this command needs the Realtek tuning database: pass --dat PATH/RTAIODAT.DAT or set \
         RTAIODAT (audio/README.md explains where to get the file)",
    )
}

/// Loads the tuning database and hands it to `f`.
fn with_db<R>(path: &Path, f: impl FnOnce(&Database<'_>) -> Result<R>) -> Result<R> {
    let data = std::fs::read(path).with_context(|| format!("reading {}", path.display()))?;
    let db = Database::parse(&data).with_context(|| format!("parsing {}", path.display()))?;
    f(&db)
}

fn run(cli: &Cli) -> Result<String> {
    let dat = cli.dat.as_deref();
    match &cli.command {
        Command::Inventory { filter, json } => with_db(need_dat(dat)?, |db| {
            inventory::render(db, filter.as_deref(), *json)
        }),
        Command::Census { tsv, compare } => with_db(need_dat(dat)?, |db| {
            compare.as_ref().map_or_else(
                || census_out(db, None, *tsv),
                |old| with_db(old, |old| census_out(db, Some(old), *tsv)),
            )
        }),
        Command::Eq { target, json } => with_db(need_dat(dat)?, |db| {
            let (blobs, _) = resolve(db, target)?;
            eq_dump(db, &blobs, *json)
        }),
        Command::Dump { target, json } => with_db(need_dat(dat)?, |db| {
            let (blobs, _) = resolve(db, target)?;
            dump::render(db, &blobs, *json)
        }),
        Command::EmitC {
            target,
            prefix,
            events,
            skip_unsupported,
            pick,
        } => with_db(need_dat(dat)?, |db| {
            emit(
                db,
                target,
                prefix.as_deref(),
                events,
                *skip_unsupported,
                *pick,
            )
        }),
        Command::EmitFw {
            target,
            events,
            skip_unsupported,
            pick,
            output,
        } => with_db(need_dat(dat)?, |db| {
            let (chosen, ssid) = select(db, target, *pick)?;
            let ssid =
                ssid.context("emit-fw needs an SSID (give one, or a name that has an SSID range)")?;
            emit_fw::emit(
                &chosen.script,
                ssid,
                &events_or(events, &rtam::DEFAULT_EVENTS),
                *skip_unsupported,
                output.as_deref(),
            )
        }),
        Command::FwDump { path } => emit_fw::dump(path),
        Command::Oracle {
            target,
            capture,
            codec,
            events,
            dedup,
            addr_only,
            show,
            pick,
        } => with_db(need_dat(dat)?, |db| {
            let layout = hda_bridge::layout::for_codec(*codec)
                .ok_or_else(|| anyhow!("no bridge layout for codec {codec:#010x}"))?;
            let (chosen, ssid) = select(db, target, *pick)?;
            let events = events_or(events, &[Event::INIT]);
            let text = std::fs::read_to_string(capture)
                .with_context(|| format!("reading {}", capture.display()))?;
            let decoded = capture::decode(&text, layout)
                .with_context(|| format!("decoding {}", capture.display()))?;
            let (mut exp, skipped) = oracle::expected(&chosen.script, &events);
            let mut obs = oracle::observed(&decoded, *dedup);
            if *addr_only {
                oracle::strip_values(&mut exp);
                oracle::strip_values(&mut obs);
            }
            let alignment = oracle::align(&exp, &obs);
            Ok(format!(
                "blob {} (ssid {}), layout {}\n{}",
                chosen.blob.name,
                ssid.map_or_else(|| "?".to_owned(), ssid::format),
                layout.name,
                oracle::render(&exp, &obs, &skipped, &alignment, *show)
            ))
        }),
        Command::Probe(args) => probe(dat, args, cli.force_bridge),
        Command::Amp(args) => amp_command(dat, args, cli.force_bridge),
        Command::Etl(args) => etl_cmd::command(args),
        Command::Regs(args) => regs_cmd::command(args),
    }
}

fn main() -> std::process::ExitCode {
    let cli = Cli::parse();
    let result = run(&cli).and_then(|out| {
        std::io::stdout()
            .lock()
            .write_all(out.as_bytes())
            .context("writing stdout")
    });
    match result {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(e) => {
            let broken_pipe = e.chain().any(|c| {
                c.downcast_ref::<std::io::Error>()
                    .is_some_and(|io| io.kind() == std::io::ErrorKind::BrokenPipe)
            });
            if !broken_pipe {
                #[expect(clippy::print_stderr, reason = "top-level error report of the CLI")]
                {
                    eprintln!("rtk: {e:#}");
                }
            }
            std::process::ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A command run against a bridge with a transaction in flight must refuse
    /// with [`hda_bridge::Error::BridgeBusy`] instead of touching it.
    pub fn assert_bridge_busy<T: std::fmt::Debug>(r: Result<T>) {
        let err = r.expect_err("a busy bridge is refused");
        assert!(
            matches!(
                err.downcast_ref(),
                Some(hda_bridge::Error::BridgeBusy { .. })
            ),
            "{err:#}"
        );
    }

    /// The named sequences in `rtk_regs::rt1316::seq` (and the kernel table built from them)
    /// must equal the vendor tuning for 1462:131e:
    /// `RTAIODAT=path cargo test -p rtk-tool -- --ignored`.
    #[test]
    #[ignore = "needs a locally extracted RTAIODAT.DAT via env RTAIODAT"]
    fn named_sequences_match_vendor_dat() {
        use rtk_regs::rt1316::seq;
        use rtkampi::BusOp;

        let dat = PathBuf::from(std::env::var_os("RTAIODAT").expect("set RTAIODAT"));
        let (script, _) = dat_script(Some(&dat), 0x1462_131e)
            .expect("DAT parses")
            .expect("1462:131e has an amp script");
        let writes = |ev: Event| -> Vec<(u32, u8)> {
            script
                .lowered(ev)
                .map(|op| match op {
                    BusOp::Write { slave7, addr, data } => {
                        assert_eq!(slave7, u16::from(rtk_regs::rt1316::SLAVE7));
                        (addr, u8::try_from(data).expect("byte data"))
                    }
                    other => panic!("{ev}: unexpected {other:?}"),
                })
                .collect()
        };
        assert_eq!(writes(Event::INIT), seq::INIT);
        assert_eq!(writes(Event::POWERON), seq::POWER_ON);
        assert_eq!(writes(Event::POWEROFF), seq::POWER_OFF);
        assert_eq!(writes(Event::PROTECTION_ON), seq::PROTECTION);
        assert_eq!(writes(Event::PROTECTION_OFF), seq::PROTECTION);
        assert_eq!(writes(Event::BASIC_MODE), seq::BASIC_MODE);
        assert_eq!(writes(Event::ADVANCE_MODE), seq::ADVANCE_MODE);
    }

    #[test]
    fn events_by_name_and_number() {
        assert_eq!(parse_event("init_post"), Ok(Event::INIT_POST));
        assert_eq!(parse_event("0x1000"), Ok(Event::BASIC_MODE));
        assert_eq!(parse_event("3"), Ok(Event::POWERON));
        assert!(parse_event("nope").is_err());
    }

    #[test]
    fn cli_parses_events_codec_and_pick() {
        let cli = Cli::try_parse_from([
            "rtk",
            "--dat",
            "x.dat",
            "oracle",
            "t",
            "c.txt",
            "--events",
            "init,0x7,PLAY",
            "--codec",
            "0x10ec0225",
            "--pick",
            "2",
        ])
        .expect("parse");
        let Command::Oracle {
            events,
            codec,
            pick,
            ..
        } = cli.command
        else {
            panic!("not oracle")
        };
        assert_eq!(events, [Event::INIT, Event::INIT_POST, Event::PLAY]);
        assert_eq!((codec, pick), (0x10ec_0225, Some(2)));
        assert_eq!(cli.dat, Some(PathBuf::from("x.dat")));
        assert!(Cli::try_parse_from(["rtk", "emit-c", "t", "--events", "bogus"]).is_err());
    }

    #[test]
    fn bridge_guard_refuses_unless_forced() {
        let bound = [hda_bridge::BoundAmp {
            device: "snd_hda_codec_realtek_lib.rt1316-hda.1".into(),
            driver: "snd_hda_scodec_rt1316.rt1316-hda".into(),
        }];
        assert_eq!(guard_bridge(&[], false).unwrap(), None);
        let err = guard_bridge(&bound, false).unwrap_err().to_string();
        for needle in [
            "rt1316-hda.1",
            "snd_hda_scodec_rt1316",
            "regmap",
            "--force-bridge",
        ] {
            assert!(err.contains(needle), "{err}");
        }
        let warn = guard_bridge(&bound, true).unwrap().unwrap();
        assert!(warn.starts_with("warning:"), "{warn}");
    }

    #[test]
    fn amp_cli_forms() {
        let amp = |args: &[&str]| {
            let mut v = vec!["rtk", "amp"];
            v.extend(args);
            Cli::try_parse_from(v)
        };
        let Command::Amp(a) = amp(&["1462:131e", "--pick", "1", "status", "--json"])
            .unwrap()
            .command
        else {
            panic!("not amp")
        };
        assert_eq!(
            (a.target.as_deref(), a.pick, a.json),
            (Some("1462:131e"), Some(1), true)
        );
        let Command::Amp(a) = amp(&["--fw", "f.bin", "apply", "basic_mode,0x1001", "--dry-run"])
            .unwrap()
            .command
        else {
            panic!("not amp")
        };
        assert!(a.flags.dry_run && a.target.is_none());
        assert!(matches!(a.action, AmpAction::Apply { ref events } if events.len() == 2));
        let Command::Amp(a) = amp(&["--fw", "f.bin", "mode", "advance", "--allow-init"])
            .unwrap()
            .command
        else {
            panic!("not amp")
        };
        assert!(matches!(
            a.action,
            AmpAction::Alias(amp_cmd::Alias::Mode {
                to: amp_cmd::ModeArg::Advance
            })
        ));
        let Command::Amp(a) = amp(&["--fw", "f.bin", "ab", "mode", "--blind"])
            .unwrap()
            .command
        else {
            panic!("not amp")
        };
        assert!(
            matches!(a.action, AmpAction::Ab { ref events, blind: true } if events == &["mode"])
        );
        assert!(amp(&["--fw", "f", "ab", "play", "stop"]).is_ok());
        assert!(amp(&["--fw", "f", "ab"]).is_err());
        assert!(amp(&["status"]).is_err());
        assert!(amp(&["--fw", "f", "protection", "on", "--force-ssid"]).is_ok());
    }
}
