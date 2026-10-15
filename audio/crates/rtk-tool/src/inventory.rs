//! `rtk inventory`: one row per blob.

use std::fmt::Write as _;

use anyhow::Result;
use rtaiodat::{Blob, Database, SectionKind};
use rtkampi::Script;
use serde::Serialize;

use crate::{chip_summary, hex_join};

#[derive(Debug, Serialize)]
pub struct Row {
    index: u32,
    name: String,
    kind: u32,
    ssids: Vec<String>,
    sections: Vec<String>,
    amp: Option<String>,
}

/// One-line amp summary for an amp-script payload.
fn amp_summary(payload: &[u8]) -> String {
    match Script::parse(payload) {
        Ok(s) => format!(
            "RT{:x} {:?} slaves {} chip {}",
            s.amp_type,
            s.format,
            hex_join(&s.slaves, ",", "0x"),
            chip_summary(&s)
        ),
        Err(e) => format!("error: {e}"),
    }
}

fn row(db: &Database<'_>, blob: &Blob) -> Row {
    let sections: Vec<_> = db.sections(blob).collect();
    Row {
        index: blob.index,
        name: blob.name.clone(),
        kind: blob.kind,
        ssids: db.ssid_ranges(blob.index).map(|r| r.to_string()).collect(),
        sections: sections.iter().map(|s| s.tag.clone()).collect(),
        amp: sections
            .iter()
            .find(|s| s.kind().0 == SectionKind::AmpScript)
            .map(|s| amp_summary(s.payload)),
    }
}

/// Renders the inventory, optionally restricted to names containing `filter`.
///
/// # Errors
/// JSON serialisation or formatting failure.
pub fn render(db: &Database<'_>, filter: Option<&str>, json: bool) -> Result<String> {
    let needle = filter.map(str::to_ascii_lowercase);
    let rows: Vec<Row> = db
        .blobs()
        .iter()
        .filter(|b| {
            needle
                .as_ref()
                .is_none_or(|n| b.name.to_ascii_lowercase().contains(n))
        })
        .map(|b| row(db, b))
        .collect();
    if json {
        return Ok(serde_json::to_string_pretty(&rows)? + "\n");
    }
    let mut out = String::new();
    for r in &rows {
        write!(
            out,
            "{:>3}  {:<24} kind={}  [{}]  [{}]",
            r.index,
            r.name,
            r.kind,
            r.ssids.join(" "),
            r.sections.join(" ")
        )?;
        if let Some(a) = &r.amp {
            write!(out, "  {a}")?;
        }
        out.push('\n');
    }
    Ok(out)
}
