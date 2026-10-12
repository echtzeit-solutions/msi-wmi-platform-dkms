//! `rtk dump`: decode a blob.

use std::fmt::Write as _;

use anyhow::{Context as _, Result};
use rtaiodat::{Blob, Database, SectionKind};
use rtkampi::Script;
use serde::Serialize;

use crate::{chip_summary, hex_join};

/// What a section's payload decoded to.
#[derive(Debug, Serialize)]
#[serde(tag = "payload", rename_all = "snake_case")]
enum Payload {
    Amp(Script),
    Raw { head_hex: String },
}

#[derive(Debug, Serialize)]
struct SectionDump {
    tag: String,
    len: usize,
    offset: usize,
    checksum: u32,
    #[serde(flatten)]
    payload: Payload,
}

#[derive(Debug, Serialize)]
struct BlobDump<'a> {
    #[serde(flatten)]
    blob: &'a Blob,
    ssids: Vec<String>,
    sections: Vec<SectionDump>,
}

fn collect<'a>(db: &Database<'_>, blob: &'a Blob) -> Result<BlobDump<'a>> {
    let sections = db
        .sections(blob)
        .map(|s| {
            let payload = if s.kind().0 == SectionKind::AmpScript {
                Payload::Amp(
                    Script::parse(s.payload)
                        .with_context(|| format!("parsing {} payload", s.tag))?,
                )
            } else {
                Payload::Raw {
                    head_hex: hex_join(&s.payload[..s.payload.len().min(32)], " ", ""),
                }
            };
            Ok(SectionDump {
                tag: s.tag.clone(),
                len: s.payload.len(),
                offset: s.offset,
                checksum: s.checksum,
                payload,
            })
        })
        .collect::<Result<_>>()?;
    Ok(BlobDump {
        blob,
        ssids: db.ssid_ranges(blob.index).map(|r| r.to_string()).collect(),
        sections,
    })
}

fn text(d: &BlobDump<'_>, out: &mut String) -> Result<()> {
    let b = d.blob;
    writeln!(
        out,
        "blob {} \"{}\" kind={} offset={:#x} size={:#x}",
        b.index, b.name, b.kind, b.offset, b.size
    )?;
    writeln!(out, "ssid: {}", d.ssids.join(" "))?;
    for s in &d.sections {
        writeln!(
            out,
            "section {} len={:#x} offset={:#x} checksum={:#010x}",
            s.tag, s.len, s.offset, s.checksum
        )?;
        let script = match &s.payload {
            Payload::Raw { head_hex } => {
                writeln!(out, "  {head_hex}")?;
                continue;
            }
            Payload::Amp(script) => script,
        };
        writeln!(
            out,
            "  RT{:x} format={:?} vendor={:#06x} variant={:#x} slaves={} chip={}",
            script.amp_type,
            script.format,
            script.vendor,
            script.variant,
            hex_join(&script.slaves, ",", "0x"),
            chip_summary(script)
        )?;
        for sec in &script.sections {
            let slave = sec
                .slave8
                .map_or_else(|| "all".to_owned(), |b| format!("{b:#04x}"));
            writeln!(
                out,
                "  event {} ({:#x}) tag={} slave={slave} flags={:#x} records={}",
                sec.event,
                sec.event.0,
                sec.tag_str(),
                sec.flags,
                sec.records.len()
            )?;
            for r in &sec.records {
                writeln!(out, "    {r}")?;
            }
        }
    }
    Ok(())
}

/// Renders the dump of every blob in `blobs`.
///
/// # Errors
/// Decoding or formatting failure.
pub fn render(db: &Database<'_>, blobs: &[&Blob], json: bool) -> Result<String> {
    let dumps: Vec<BlobDump<'_>> = blobs
        .iter()
        .map(|b| collect(db, b))
        .collect::<Result<_>>()?;
    if json {
        return Ok(serde_json::to_string_pretty(&dumps)? + "\n");
    }
    let mut out = String::new();
    for d in &dumps {
        text(d, &mut out)?;
    }
    Ok(out)
}
