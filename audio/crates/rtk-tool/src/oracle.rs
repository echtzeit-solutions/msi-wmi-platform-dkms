//! Compares the amp writes a DAT script implies with those seen in a capture.
//!
//! Both sides reduce to ordered `(slave, register, value)` writes; a longest
//! common subsequence aligns them so reordering, omissions and value changes
//! show up separately.

use std::collections::BTreeMap;
use std::fmt::Write as _;

use hda_bridge::Decoded;
use rtkampi::{BusOp, Event, OpKind, Script};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Write {
    /// 7-bit slave address as programmed into the bridge.
    pub slave: u16,
    pub addr: u32,
    pub data: u32,
}

/// Writes of `events` in script order; returns them and a count of other ops.
#[must_use]
pub fn expected(script: &Script, events: &[Event]) -> (Vec<Write>, BTreeMap<String, usize>) {
    let mut writes = Vec::new();
    let mut skipped = BTreeMap::new();
    for &event in events {
        for section in script.sections_for(event) {
            for op in section.lower(&script.slaves) {
                let other = match op {
                    BusOp::Write { slave7, addr, data } => {
                        writes.push(Write {
                            slave: slave7,
                            addr,
                            data,
                        });
                        continue;
                    }
                    BusOp::DelayMs(_) => OpKind::DelayMs.mnemonic(),
                    BusOp::Unsupported(op) => op.kind.mnemonic(),
                };
                *skipped.entry(other.to_owned()).or_default() += 1;
            }
        }
    }
    (writes, skipped)
}

/// Drops values so only the register sequence is compared (protocol check
/// independent of tuning-revision differences).
pub fn strip_values(writes: &mut [Write]) {
    for w in writes {
        w.data = 0;
    }
}

/// Bridge writes in capture order; `dedup` drops immediate repeats.
#[must_use]
pub fn observed(decoded: &[Decoded], dedup: bool) -> Vec<Write> {
    let mut out: Vec<Write> = decoded
        .iter()
        .filter_map(|d| match d {
            Decoded::I2c(t) if !t.ctrl.read => t.data.map(|data| Write {
                slave: t.slave,
                addr: t.addr,
                data,
            }),
            _ => None,
        })
        .collect();
    if dedup {
        out.dedup();
    }
    out
}

#[derive(Debug, Default)]
pub struct Alignment {
    pub matched: usize,
    /// Expected writes absent from the capture (index into expected).
    pub missing: Vec<(usize, Write)>,
    /// Captured writes the script does not produce (index into observed).
    pub extra: Vec<(usize, Write)>,
}

/// Longest-common-subsequence alignment.
#[must_use]
pub fn align(expected: &[Write], observed: &[Write]) -> Alignment {
    let (n_exp, n_obs) = (expected.len(), observed.len());
    let mut lcs = vec![vec![0u32; n_obs + 1]; n_exp + 1];
    for e in (0..n_exp).rev() {
        for o in (0..n_obs).rev() {
            lcs[e][o] = if expected[e] == observed[o] {
                lcs[e + 1][o + 1] + 1
            } else {
                lcs[e + 1][o].max(lcs[e][o + 1])
            };
        }
    }
    let mut out = Alignment::default();
    let (mut e, mut o) = (0, 0);
    while e < n_exp && o < n_obs {
        if expected[e] == observed[o] {
            out.matched += 1;
            e += 1;
            o += 1;
        } else if lcs[e + 1][o] >= lcs[e][o + 1] {
            out.missing.push((e, expected[e]));
            e += 1;
        } else {
            out.extra.push((o, observed[o]));
            o += 1;
        }
    }
    out.missing.extend((e..n_exp).map(|k| (k, expected[k])));
    out.extra.extend((o..n_obs).map(|k| (k, observed[k])));
    out
}

/// `part / whole` as a percentage with one decimal, in integer arithmetic.
fn percent(part: usize, whole: usize) -> String {
    let permille = (part * 1000).checked_div(whole).unwrap_or(0);
    format!("{}.{}%", permille / 10, permille % 10)
}

fn fmt_write(w: &Write) -> String {
    format!("slave {:#04x} {:#010x} = {:#x}", w.slave, w.addr, w.data)
}

/// Human-readable report; `show` limits listed differences per kind.
#[must_use]
pub fn render(
    exp: &[Write],
    obs: &[Write],
    skipped: &BTreeMap<String, usize>,
    a: &Alignment,
    show: usize,
) -> String {
    let mut s = String::new();
    let _ = writeln!(
        s,
        "expected {} writes, observed {}; matched {} ({} of expected, {} of observed)",
        exp.len(),
        obs.len(),
        a.matched,
        percent(a.matched, exp.len()),
        percent(a.matched, obs.len())
    );
    if !skipped.is_empty() {
        let _ = writeln!(s, "non-write ops in script: {skipped:?}");
    }
    // Same register on both sides with different values: tuning differences.
    let extra_by_reg: BTreeMap<(u16, u32), u32> = a
        .extra
        .iter()
        .map(|(_, w)| ((w.slave, w.addr), w.data))
        .collect();
    let changed: Vec<_> = a
        .missing
        .iter()
        .filter_map(|(_, w)| extra_by_reg.get(&(w.slave, w.addr)).map(|&d| (*w, d)))
        .collect();
    let _ = writeln!(
        s,
        "missing {}, extra {}, of which value-changed registers {}",
        a.missing.len(),
        a.extra.len(),
        changed.len()
    );
    for (w, d) in changed.iter().take(show) {
        let _ = writeln!(s, "  changed {} (capture {d:#x})", fmt_write(w));
    }
    for (i, w) in a.missing.iter().take(show) {
        let _ = writeln!(s, "  missing #{i}: {}", fmt_write(w));
    }
    for (j, w) in a.extra.iter().take(show) {
        let _ = writeln!(s, "  extra   #{j}: {}", fmt_write(w));
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    const fn w(addr: u32, data: u32) -> Write {
        Write {
            slave: 0x10,
            addr,
            data,
        }
    }

    #[test]
    fn aligns_with_gaps_and_changes() {
        let exp = [w(1, 1), w(2, 2), w(3, 3), w(4, 4)];
        let obs = [w(1, 1), w(3, 3), w(4, 5), w(9, 9)];
        let a = align(&exp, &obs);
        assert_eq!(a.matched, 2);
        assert_eq!(a.missing, [(1, w(2, 2)), (3, w(4, 4))]);
        assert_eq!(a.extra, [(2, w(4, 5)), (3, w(9, 9))]);
        let report = render(&exp, &obs, &BTreeMap::new(), &a, 10);
        assert!(report.contains("value-changed registers 1"), "{report}");
    }

    #[test]
    fn identical_sequences_fully_match() {
        let exp = [w(1, 1), w(2, 2)];
        let a = align(&exp, &exp);
        assert_eq!((a.matched, a.missing.len(), a.extra.len()), (2, 0, 0));
    }
}
