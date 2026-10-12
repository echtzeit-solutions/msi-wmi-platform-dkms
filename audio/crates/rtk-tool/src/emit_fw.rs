//! `rtk emit-fw` / `rtk fw-dump`: the RTAM tuning firmware file.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result};
use rtam::{Op, Section, Tuning};
use rtkampi::Script;

/// `<chip>-hda-<ssid>.bin`, e.g. `rt1316-hda-1462131e.bin`.
pub fn default_name(script: &Script, ssid: u32) -> String {
    let chip = script.chip().map_or_else(
        || format!("rt{:x}", script.amp_type),
        |c| c.name.to_ascii_lowercase(),
    );
    format!("{chip}-hda-{ssid:08x}.bin")
}

fn op_counts(ops: &[Op]) -> (usize, usize) {
    let writes = ops.iter().filter(|o| matches!(o, Op::Write { .. })).count();
    (writes, ops.len() - writes)
}

/// Builds the file, writes it and returns the summary.
pub fn emit(
    script: &Script,
    ssid: u32,
    events: &[rtkampi::Event],
    skip_unsupported: bool,
    output: Option<&Path>,
) -> Result<String> {
    let (tuning, warnings) = Tuning::from_script(script, ssid, events, skip_unsupported)?;
    let bytes = tuning.encode()?;
    let path = output.map_or_else(
        || PathBuf::from(default_name(script, ssid)),
        Path::to_path_buf,
    );
    std::fs::write(&path, &bytes).with_context(|| format!("writing {}", path.display()))?;
    let mut out = format!("wrote {} ({} bytes)\n", path.display(), bytes.len());
    out.push_str(&render(&tuning, &bytes, false)?);
    for w in &warnings {
        writeln!(out, "warning: {w}")?;
    }
    Ok(out)
}

/// Parses and pretty-prints a tuning file.
pub fn dump(path: &Path) -> Result<String> {
    let bytes = std::fs::read(path).with_context(|| format!("reading {}", path.display()))?;
    let tuning = Tuning::parse(&bytes).with_context(|| format!("parsing {}", path.display()))?;
    render(&tuning, &bytes, true)
}

fn render(t: &Tuning, bytes: &[u8], full: bool) -> Result<String> {
    let mut o = String::new();
    writeln!(
        o,
        "RTAM v{}: ssid {} amp {:#06x} addr {}B data {}B slaves {} size {} crc32 {:#010x}",
        rtam::VERSION,
        crate::ssid::format(t.codec_ssid),
        t.amp_type,
        t.addr_bytes,
        t.data_bytes,
        t.slaves7
            .iter()
            .map(|s| format!("{s:#04x}"))
            .collect::<Vec<_>>()
            .join(","),
        bytes.len(),
        stored_crc(bytes),
    )?;
    for (i, s) in t.sections.iter().enumerate() {
        match s {
            Section::Event { event, ops } => {
                let (w, d) = op_counts(ops);
                writeln!(o, "[{i}] EVENT {event}: {w} writes, {d} delays")?;
                if full {
                    list(&mut o, ops)?;
                }
            }
            Section::Biquad(ops) => {
                let (w, d) = op_counts(ops);
                writeln!(o, "[{i}] BIQUAD: {w} writes, {d} delays")?;
                if full {
                    list(&mut o, ops)?;
                }
            }
            Section::R0Limits(l) => {
                writeln!(o, "[{i}] R0_LIMITS: {} channel(s)", l.len())?;
                for &(ch, lo, hi) in l {
                    writeln!(
                        o,
                        "    ch{ch}: {}.{} - {}.{} ohm",
                        lo / 10,
                        lo % 10,
                        hi / 10,
                        hi % 10
                    )?;
                }
            }
        }
    }
    Ok(o)
}

fn list(o: &mut String, ops: &[Op]) -> Result<()> {
    for op in ops {
        match op {
            Op::Write { slave7, reg, val } => {
                writeln!(o, "    W s{slave7:#04x} {reg:#x} = {val:#x}")?;
            }
            Op::DelayMs(ms) => writeln!(o, "    delay {ms} ms")?,
        }
    }
    Ok(())
}

/// The CRC stored in the file header (0 if the file is too short).
fn stored_crc(bytes: &[u8]) -> u32 {
    bytes
        .get(12..16)
        .and_then(|b| <[u8; 4]>::try_from(b).ok())
        .map_or(0, u32::from_le_bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use rtkampi::Event;

    #[test]
    fn emit_then_dump() {
        let s = crate::testutil::script(&[
            (Event::INIT, &[(0xc001, 0x14)]),
            (Event::POWERON, &[(0xc09c, 0x71)]),
        ]);
        let dir = std::env::temp_dir().join(format!("rtk-fw-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("mkdir");
        let path = dir.join("t.bin");
        let out = emit(&s, 0x1462_131e, &rtam::DEFAULT_EVENTS, false, Some(&path)).expect("emit");
        assert!(
            out.contains("EVENT INIT: 1 writes") && out.contains("1462:131e"),
            "{out}"
        );
        let d = dump(&path).expect("dump");
        assert!(d.contains("W s0x10 0xc09c = 0x71"), "{d}");
        std::fs::remove_dir_all(&dir).expect("cleanup");
        assert_eq!(default_name(&s, 0x1462_131e), "rt1316-hda-1462131e.bin");
    }
}
