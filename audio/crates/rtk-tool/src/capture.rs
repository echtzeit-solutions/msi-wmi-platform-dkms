//! Reference captures of Windows codec traffic, decoded into bridge transactions.
//!
//! Two text formats, one record per line (`#` comments allowed):
//! - `hda-verb` triples `NID VERB PARAM` (e.g. the Litesung Blade 16 script);
//! - mailbox op tables `BANK ADDR HI LO STROBE` (the upstream Razer Blade 16
//!   2025 patch), where a zero strobe is a plain COEF write `ADDR = LO`.
//!
//! Op tables are re-synthesised into the verb stream the kernel patch sends so
//! both formats go through the same [`Decoder`].

use anyhow::{Context as _, Result, bail};
use hda_bridge::verb::parse_num;
use hda_bridge::{BridgeLayout, Decoded, Decoder, Verb};

/// One numeric field of an op-table row.
fn field(s: &str) -> Result<u16> {
    parse_num(s)
        .and_then(|v| u16::try_from(v).ok())
        .with_context(|| format!("bad number {s:?}"))
}

fn op_row(fields: &[&str], layout: &BridgeLayout) -> Result<Vec<Verb>> {
    let v = fields
        .iter()
        .map(|f| field(f))
        .collect::<Result<Vec<_>>>()?;
    let [bank, addr, hi, lo, strobe] = v[..] else {
        bail!("expected 5 fields, got {}", v.len());
    };
    if strobe == 0 && (hi != 0 || bank != 0) {
        bail!("plain COEF write with non-zero bank/hi");
    }
    Ok(layout.mailbox_row(bank, addr, hi, lo, strobe))
}

/// Parses a capture and decodes it with `layout`.
///
/// # Errors
/// Malformed lines (with line number) or mixed formats.
pub fn decode(text: &str, layout: &'static BridgeLayout) -> Result<Vec<Decoded>> {
    let mut decoder = Decoder::new(layout);
    let mut out = Vec::new();
    for (n, line) in text.lines().enumerate() {
        let line = line.split('#').next().unwrap_or_default().trim();
        if line.is_empty() {
            continue;
        }
        let fields: Vec<&str> = line.split_whitespace().collect();
        let verbs = match fields.len() {
            3 => vec![line.parse::<Verb>()?],
            5 => op_row(&fields, layout)?,
            k => bail!("line {}: expected 3 or 5 fields, got {k}", n + 1),
        };
        out.extend(verbs.into_iter().filter_map(|v| decoder.feed(v, None)));
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use hda_bridge::layout::ALC298;

    #[test]
    fn op_table_and_verbs_decode_identically() {
        let table = "# alc298_rb16_amp_init\n0x0000 0x0022 0x0000 0x0010 0x0000\n0x0000 0xea00 0x0000 0x0047 0xb031\n";
        let verbs = "0x20 0x500 0x22\n0x20 0x400 0x10\n0x20 0x500 0x89\n0x20 0x400 0x0\n0x20 0x500 0x23\n0x20 0x400 0xea00\n0x20 0x400 0x0\n0x20 0x400 0x47\n0x20 0x400 0xb031\n";
        let a = decode(table, &ALC298).unwrap();
        let b = decode(verbs, &ALC298).unwrap();
        assert_eq!(a, b);
        let Decoded::I2c(t) = &a[0] else {
            panic!("{a:?}")
        };
        assert_eq!((t.slave, t.addr, t.data), (0x10, 0xea00, Some(0x47)));
    }

    #[test]
    fn rejects_malformed_lines() {
        assert!(decode("0x20 0x500", &ALC298).is_err());
        assert!(decode("0x1 0x10 0x0 0x1 0x0", &ALC298).is_err());
    }
}
