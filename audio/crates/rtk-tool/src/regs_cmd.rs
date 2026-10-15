//! `rtk regs`: print the provenance-tagged register maps and annotate register dumps with them.

use anyhow::{Context, Result, bail};
use hda_bridge::verb::parse_hex;
use rtk_regs::{Confidence, RegDef, alc274, find, rt1316};
use std::fmt::Write as _;
use std::path::PathBuf;

#[derive(Debug, Clone, Copy, PartialEq, Eq, clap::ValueEnum)]
enum Chip {
    /// RT1316 amplifier registers (byte registers, `c09c`-style addresses).
    Rt1316,
    /// ALC274 NID 0x20 COEFs (16-bit values).
    Alc274,
}

impl Chip {
    const fn table(self) -> &'static [RegDef] {
        match self {
            Self::Rt1316 => rt1316::REGS,
            Self::Alc274 => alc274::COEFS,
        }
    }
}

#[derive(Debug, clap::Args)]
pub struct RegsArgs {
    #[command(subcommand)]
    cmd: RegsCmd,
}

#[derive(Debug, clap::Subcommand)]
enum RegsCmd {
    /// Print a register map with confidence and sources per register and field.
    List {
        #[arg(value_enum)]
        chip: Chip,
        /// Only claims at least this strong.
        #[arg(long, value_enum)]
        min: Option<Level>,
        /// Mark claims that rest on decompiled code or inference alone.
        #[arg(long)]
        upstreamable: bool,
        #[arg(long)]
        json: bool,
    },
    /// Decode a dump: `addr: val` lines (amp regmap/ampdump) or `idx val` lines (COEF dumps).
    Annotate {
        #[arg(value_enum)]
        chip: Chip,
        path: PathBuf,
        /// Also print registers the map does not know.
        #[arg(long)]
        all: bool,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, clap::ValueEnum)]
enum Level {
    Inferred,
    DecompileOnly,
    Corroborated,
    Named,
    Confirmed,
}

impl Level {
    const fn confidence(self) -> Confidence {
        match self {
            Self::Inferred => Confidence::Inferred,
            Self::DecompileOnly => Confidence::DecompileOnly,
            Self::Corroborated => Confidence::Corroborated,
            Self::Named => Confidence::Named,
            Self::Confirmed => Confidence::Confirmed,
        }
    }
}

pub fn command(args: &RegsArgs) -> Result<String> {
    match &args.cmd {
        RegsCmd::List {
            chip,
            min,
            upstreamable,
            json,
        } => {
            let min = min.map_or(Confidence::Unknown, Level::confidence);
            let (chip, upstreamable) = (*chip, *upstreamable);
            let regs: Vec<&RegDef> = chip
                .table()
                .iter()
                .filter(|r| r.src.confidence() >= min)
                .collect();
            if *json {
                Ok(serde_json::to_string_pretty(&regs)? + "\n")
            } else {
                Ok(list(&regs, upstreamable))
            }
        }
        RegsCmd::Annotate { chip, path, all } => {
            let text = std::fs::read_to_string(path)
                .with_context(|| format!("reading {}", path.display()))?;
            annotate(chip.table(), &text, *all)
        }
    }
}

const fn mark(src: rtk_regs::Sources, upstreamable: bool) -> &'static str {
    if upstreamable && !src.upstreamable() {
        " [not upstreamable]"
    } else {
        ""
    }
}

fn list(regs: &[&RegDef], upstreamable: bool) -> String {
    let mut o = String::new();
    for r in regs {
        let _ = writeln!(
            o,
            "{:#06x} {:<14} {:<12} {}{}",
            r.addr,
            r.name,
            r.src.confidence().to_string(),
            r.src,
            mark(r.src, upstreamable)
        );
        let _ = writeln!(o, "       {}", r.doc);
        if !r.seen.is_empty() {
            let seen: Vec<String> = r.seen.iter().map(|(l, v)| format!("{l} {v:#x}")).collect();
            let _ = writeln!(o, "       seen: {}", seen.join(", "));
        }
        for f in r.fields {
            let vals: Vec<String> = f
                .values
                .iter()
                .map(|v| format!("{}={}", v.value, v.name))
                .collect();
            let _ = writeln!(
                o,
                "       [{}:{}] {:<14} {:<12} {}{}{}{}",
                f.msb,
                f.lsb,
                f.name,
                f.src.confidence().to_string(),
                f.src,
                mark(f.src, upstreamable),
                if f.doc.is_empty() {
                    String::new()
                } else {
                    format!(" - {}", f.doc)
                },
                if vals.is_empty() {
                    String::new()
                } else {
                    format!(" {{{}}}", vals.join(", "))
                },
            );
        }
        let _ = writeln!(o, "       evidence: {}", r.evidence);
    }
    o
}

/// Parses `addr: val` or `addr val` (hex, optional `0x`).
fn parse_line(line: &str) -> Option<(u32, u32)> {
    let mut it = line
        .split(|c: char| c == ':' || c.is_whitespace())
        .filter(|s| !s.is_empty());
    let h = |s: &str| parse_hex(s.strip_prefix("0x").unwrap_or(s));
    Some((h(it.next()?)?, h(it.next()?)?))
}

fn annotate(table: &'static [RegDef], text: &str, all: bool) -> Result<String> {
    let mut o = String::new();
    let lines: Vec<(u32, u32)> = text.lines().filter_map(parse_line).collect();
    if lines.is_empty() {
        bail!("no `addr: value` lines found");
    }
    let byte_dump = lines.iter().all(|&(_, v)| v <= 0xff);
    for &(addr, value) in &lines {
        let Some(r) = find(table, addr) else {
            if all {
                let _ = writeln!(o, "{addr:#06x} = {value:#06x}  (not in map)");
            }
            continue;
        };
        // A byte-wise dump of a big-endian 16-bit register (the RT1316 ID words).
        let value = match lines.iter().find(|&&(a, _)| a == addr + 1) {
            Some(&(_, lo)) if r.width == 16 && byte_dump => value << 8 | lo,
            _ => value,
        };
        let note = r.seen.iter().find(|(_, v)| *v == value).map_or_else(
            || " (value not seen before)".to_string(),
            |(l, _)| format!(" (= {l})"),
        );
        let _ = writeln!(
            o,
            "{addr:#06x} {:<14} = {value:#06x}{note}  [{}]",
            r.name,
            r.src.confidence()
        );
        for fv in r.decode(value) {
            let _ = writeln!(o, "       {fv}");
        }
        let extra = value & r.undocumented_mask();
        if !r.fields.is_empty() && extra != 0 {
            let _ = writeln!(o, "       undocumented bits set: {extra:#x}");
        }
    }
    Ok(o)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_both_dump_styles() {
        assert_eq!(parse_line("c091: 11"), Some((0xc091, 0x11)));
        assert_eq!(parse_line("10 0420"), Some((0x10, 0x420)));
        assert_eq!(parse_line("# comment"), None);
    }

    #[test]
    fn annotates_power_status() {
        let out = annotate(
            rt1316::REGS,
            "c09c: 71\nc091: 01\nc170: 10\nc171: ec\nffff: 00\n",
            false,
        )
        .expect("annotate");
        assert!(out.contains("VENDOR_ID      = 0x10ec"), "{out}");
        assert!(out.contains("PWR_CTRL"), "{out}");
        assert!(out.contains("SIG[4:4]=0x1"), "{out}");
        assert!(
            out.contains("SENSE_EN[4:4]=0x0 (sense output zero)"),
            "{out}"
        );
        assert!(!out.contains("0xffff"), "{out}");
    }

    #[test]
    fn lists_with_marks() {
        let regs: Vec<&RegDef> = alc274::COEFS.iter().collect();
        let out = list(&regs, true);
        assert!(out.contains("I2cCtrl"));
        assert!(out.contains("[not upstreamable]"), "{out}");
    }
}
