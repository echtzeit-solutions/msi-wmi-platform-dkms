//! Choosing the one amp script a command operates on.

use anyhow::{Context as _, Result, bail};
use rtaiodat::{Blob, Database, SectionKind};
use rtkampi::Script;

/// An amp-script section of some blob.
#[derive(Debug)]
pub struct Candidate<'d> {
    pub blob: &'d Blob,
    /// Section tag as stored (e.g. `RTKAMPI`, `RTKAMPI1`).
    pub tag: String,
    pub script: Script,
}

/// All amp-script sections of `blobs`, decoded.
///
/// # Errors
/// A script section that fails to parse.
pub fn candidates<'d>(db: &Database<'_>, blobs: &[&'d Blob]) -> Result<Vec<Candidate<'d>>> {
    let mut out = Vec::new();
    for &blob in blobs {
        for s in db.sections(blob) {
            if s.kind().0 != SectionKind::AmpScript {
                continue;
            }
            let script = Script::parse(s.payload)
                .with_context(|| format!("parsing {} of blob \"{}\"", s.tag, blob.name))?;
            out.push(Candidate {
                blob,
                tag: s.tag,
                script,
            });
        }
    }
    Ok(out)
}

/// The single candidate, or the one at `pick`.
///
/// # Errors
/// No candidate; several candidates without `pick`; `pick` out of range.
pub fn pick<'d>(
    mut cands: Vec<Candidate<'d>>,
    pick: Option<usize>,
    target: &str,
) -> Result<Candidate<'d>> {
    let list = |cands: &[Candidate<'_>]| {
        cands
            .iter()
            .enumerate()
            .map(|(i, c)| format!("  {i}: blob \"{}\" section {}", c.blob.name, c.tag))
            .collect::<Vec<_>>()
            .join("\n")
    };
    match (cands.len(), pick) {
        (0, _) => bail!("no blob for \"{target}\" has an amp script section"),
        (1, None) => Ok(cands.remove(0)),
        (n, None) => bail!(
            "{n} amp scripts match \"{target}\"; choose one with --pick <N>:\n{}",
            list(&cands)
        ),
        (n, Some(i)) if i < n => Ok(cands.remove(i)),
        (n, Some(i)) => bail!(
            "--pick {i} out of range, {n} amp scripts match \"{target}\":\n{}",
            list(&cands)
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rtkampi::Format;

    fn cand<'a>(blob: &'a Blob, tag: &str) -> Candidate<'a> {
        Candidate {
            blob,
            tag: tag.to_owned(),
            script: Script {
                format: Format::Modern,
                vendor: 0x10ec,
                amp_type: 0x1316,
                variant: 0,
                amp_count: 1,
                slaves: vec![0x40],
                sections: Vec::new(),
            },
        }
    }

    fn blob(name: &str) -> Blob {
        Blob {
            index: 0,
            offset: 0,
            kind: 0,
            size: 0,
            name: name.to_owned(),
        }
    }

    #[test]
    fn ambiguity_is_an_error_listing_candidates() {
        let (a, b) = (blob("A"), blob("B"));
        let err = pick(vec![cand(&a, "RTKAMPI"), cand(&b, "RTKAMPI1")], None, "x")
            .expect_err("ambiguous");
        let msg = err.to_string();
        assert!(
            msg.contains("--pick") && msg.contains("0: blob \"A\" section RTKAMPI\n"),
            "{msg}"
        );
        assert!(msg.contains("1: blob \"B\" section RTKAMPI1"), "{msg}");
    }

    #[test]
    fn single_or_picked_candidate_is_selected() {
        let (a, b) = (blob("A"), blob("B"));
        assert_eq!(
            pick(vec![cand(&a, "T")], None, "x").expect("one").blob.name,
            "A"
        );
        let two = vec![cand(&a, "T"), cand(&b, "T")];
        assert_eq!(pick(two, Some(1), "x").expect("picked").blob.name, "B");
        assert!(pick(vec![cand(&a, "T")], Some(1), "x").is_err());
        assert!(pick(Vec::new(), None, "x").is_err());
    }
}
