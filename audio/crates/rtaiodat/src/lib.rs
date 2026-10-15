//! Parser for `RTAIODAT.DAT`, the per-model tuning database shipped with the
//! Realtek HD Audio Windows driver (format described in `audio/RTKAMPI-PROTOCOL.md`).
//!
//! Layout: a 16-byte `MDTR` header, `n_index` 28-byte index records mapping
//! subsystem-ID ranges to blob numbers, `n_blobs` 28-byte blob records, then the
//! blob payloads. Each blob is a sequence of tagged sections (`RTKAMPI`,
//! `RTSPKPT`, `RTEQEX0`, ...).

use serde::Serialize;

pub const MAGIC: [u8; 4] = *b"MDTR";
const HEADER_LEN: usize = 16;
const RECORD_LEN: usize = 28;
const SECTION_HEADER_LEN: usize = 0x24;
const TAG_LEN: usize = 16;

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum Error {
    #[error("bad magic {0:02x?}, expected \"MDTR\"")]
    BadMagic([u8; 4]),
    #[error("header declares {declared:#x} bytes but file has {actual:#x}")]
    SizeMismatch { declared: u32, actual: usize },
    #[error("truncated: {need:#x} bytes needed at offset {offset:#x}")]
    Truncated { offset: usize, need: usize },
    #[error("blob {index} \"{name}\" ({offset:#x}+{size:#x}) lies outside the file")]
    BlobOutOfRange {
        index: u32,
        name: String,
        offset: u32,
        size: u32,
    },
}

/// Inclusive range of PCI/codec subsystem IDs (`vendor << 16 | device`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct SsidRange {
    pub first: u32,
    pub last: u32,
}

impl SsidRange {
    #[must_use]
    pub fn contains(&self, ssid: u32) -> bool {
        (self.first..=self.last).contains(&ssid)
    }
}

/// `vvvv:dddd`, or `vvvv:dddd-vvvv:dddd` for ranges.
impl std::fmt::Display for SsidRange {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let one = |s: u32| format!("{:04x}:{:04x}", s >> 16, s & 0xffff);
        if self.first == self.last {
            f.write_str(&one(self.first))
        } else {
            write!(f, "{}-{}", one(self.first), one(self.last))
        }
    }
}

/// What a section holds, from its tag (case-insensitive, numeric suffix aside).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
pub enum SectionKind {
    /// `RTKAMPI`: smart-amp script.
    AmpScript,
    /// `RTSPKPT`: speaker-protection model.
    SpeakerProtection,
    /// `RTEQEX`, `RTHDAEQ`: playback EQ.
    Eq,
    /// `RTKHDRC`, `rtmbdrc`: dynamic range compression.
    Drc,
    /// `RTMICEQ`, `RTMICAR`: microphone processing.
    Mic,
    Other,
}

impl SectionKind {
    const PREFIXES: [(&'static str, Self); 8] = [
        ("RTKAMPI", Self::AmpScript),
        ("RTSPKPT", Self::SpeakerProtection),
        ("RTEQEX", Self::Eq),
        ("RTHDAEQ", Self::Eq),
        ("RTKHDRC", Self::Drc),
        ("RTMBDRC", Self::Drc),
        ("RTMICEQ", Self::Mic),
        ("RTMICAR", Self::Mic),
    ];
}

impl Section<'_> {
    /// Kind and numeric suffix (`RTKAMPI1` -> `(AmpScript, Some(1))`).
    #[must_use]
    pub fn kind(&self) -> (SectionKind, Option<u32>) {
        let upper = self.tag.to_ascii_uppercase();
        SectionKind::PREFIXES
            .iter()
            .find_map(|(prefix, kind)| {
                let rest = upper.strip_prefix(prefix)?;
                (rest.is_empty() || rest.bytes().all(|b| b.is_ascii_digit()))
                    .then(|| (*kind, rest.parse().ok()))
            })
            .unwrap_or((SectionKind::Other, None))
    }
}

/// Maps up to two subsystem-ID ranges to a blob.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct IndexEntry {
    pub ranges: Vec<SsidRange>,
    /// Blob number; equals the driver's `AIODatTableIndex` registry value.
    pub blob: u32,
    /// Purpose unknown (monotonic-ish, 0x2a4..0x2474 in the 2022 database).
    pub reference: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Blob {
    pub index: u32,
    pub offset: u32,
    pub kind: u32,
    pub size: u32,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Section<'a> {
    pub tag: String,
    /// Opaque per-section value at header offset 0x1c (hash or version).
    pub checksum: u32,
    /// Offset of the section header within its blob.
    pub offset: usize,
    pub payload: &'a [u8],
}

pub struct Database<'a> {
    data: &'a [u8],
    index: Vec<IndexEntry>,
    blobs: Vec<Blob>,
}

impl std::fmt::Debug for Database<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Database")
            .field("len", &self.data.len())
            .field("index", &self.index.len())
            .field("blobs", &self.blobs.len())
            .finish()
    }
}

fn u32_at(data: &[u8], offset: usize) -> Result<u32, Error> {
    data.get(offset..offset + 4)
        .and_then(|b| <[u8; 4]>::try_from(b).ok())
        .map(u32::from_le_bytes)
        .ok_or(Error::Truncated { offset, need: 4 })
}

fn records(data: &[u8], start: usize, count: u32) -> Result<impl Iterator<Item = &[u8]>, Error> {
    let len = count as usize * RECORD_LEN;
    let table = data.get(start..start + len).ok_or(Error::Truncated {
        offset: start,
        need: len,
    })?;
    Ok(table
        .as_chunks::<RECORD_LEN>()
        .0
        .iter()
        .map(<[u8; RECORD_LEN]>::as_slice))
}

/// Field `field` of a record already known to be long enough.
const fn le32(rec: &[u8], field: usize) -> u32 {
    u32::from_le_bytes(rec.as_chunks::<4>().0[field])
}

impl<'a> Database<'a> {
    /// Parses the header and both tables; payloads are only validated for bounds.
    ///
    /// # Errors
    /// Fails on a wrong magic, a size field that disagrees with `data.len()`,
    /// truncated tables, or a blob that points outside the file.
    pub fn parse(data: &'a [u8]) -> Result<Self, Error> {
        let magic = data
            .get(..4)
            .and_then(|b| <[u8; 4]>::try_from(b).ok())
            .ok_or(Error::Truncated {
                offset: 0,
                need: HEADER_LEN,
            })?;
        if magic != MAGIC {
            return Err(Error::BadMagic(magic));
        }
        let declared = u32_at(data, 4)?;
        if declared as usize != data.len() {
            return Err(Error::SizeMismatch {
                declared,
                actual: data.len(),
            });
        }
        let n_index = u32_at(data, 8)?;
        let n_blobs = u32_at(data, 12)?;

        let index = records(data, HEADER_LEN, n_index)?
            .map(|r| IndexEntry {
                ranges: [(le32(r, 0), le32(r, 1)), (le32(r, 2), le32(r, 3))]
                    .into_iter()
                    .filter(|&(first, _)| first != 0)
                    .map(|(first, last)| SsidRange { first, last })
                    .collect(),
                blob: le32(r, 5),
                reference: le32(r, 6),
            })
            .collect();

        let blob_table = HEADER_LEN + n_index as usize * RECORD_LEN;
        let blobs = records(data, blob_table, n_blobs)?
            .zip(0..)
            .map(|(r, index)| {
                let name = &r[12..28];
                let name = &name[..name.iter().position(|&b| b == 0).unwrap_or(name.len())];
                let blob = Blob {
                    index,
                    offset: le32(r, 0),
                    kind: le32(r, 1),
                    size: le32(r, 2),
                    name: String::from_utf8_lossy(name).into_owned(),
                };
                if blob.offset as usize + blob.size as usize > data.len() {
                    return Err(Error::BlobOutOfRange {
                        index,
                        name: blob.name,
                        offset: blob.offset,
                        size: blob.size,
                    });
                }
                Ok(blob)
            })
            .collect::<Result<_, _>>()?;

        Ok(Self { data, index, blobs })
    }

    #[must_use]
    pub fn index(&self) -> &[IndexEntry] {
        &self.index
    }

    #[must_use]
    pub fn blobs(&self) -> &[Blob] {
        &self.blobs
    }

    #[must_use]
    pub fn blob(&self, index: u32) -> Option<&Blob> {
        self.blobs.get(index as usize)
    }

    #[must_use]
    pub fn blob_by_name(&self, name: &str) -> Option<&Blob> {
        self.blobs
            .iter()
            .find(|b| b.name.eq_ignore_ascii_case(name))
    }

    /// Blobs whose index entry covers `ssid`, in index order.
    pub fn blobs_for_ssid(&self, ssid: u32) -> impl Iterator<Item = &Blob> {
        self.index
            .iter()
            .filter(move |e| e.ranges.iter().any(|r| r.contains(ssid)))
            .filter_map(|e| self.blob(e.blob))
    }

    /// Subsystem-ID ranges that select `blob`.
    pub fn ssid_ranges(&self, blob: u32) -> impl Iterator<Item = SsidRange> {
        self.index
            .iter()
            .filter(move |e| e.blob == blob)
            .flat_map(|e| e.ranges.iter().copied())
    }

    #[must_use]
    pub fn blob_data(&self, blob: &Blob) -> &'a [u8] {
        &self.data[blob.offset as usize..(blob.offset + blob.size) as usize]
    }

    #[must_use]
    pub fn sections(&self, blob: &Blob) -> Sections<'a> {
        Sections {
            data: self.blob_data(blob),
            pos: 0,
        }
    }
}

/// Iterator over the tagged sections of a blob. Stops at the first header that
/// does not carry a plausible tag or whose length overruns the blob.
#[derive(Debug)]
pub struct Sections<'a> {
    data: &'a [u8],
    pos: usize,
}

/// UTF-16LE code units of `bytes`; a trailing odd byte is ignored.
pub fn utf16le_units(bytes: &[u8]) -> impl Iterator<Item = u16> + '_ {
    bytes
        .as_chunks::<2>()
        .0
        .iter()
        .map(|&c| u16::from_le_bytes(c))
}

/// NUL-terminated UTF-16LE string at the start of `bytes`; invalid surrogates
/// become U+FFFD.
#[must_use]
pub fn utf16z_lossy(bytes: &[u8]) -> String {
    char::decode_utf16(utf16le_units(bytes).take_while(|&u| u != 0))
        .map(|r| r.unwrap_or(char::REPLACEMENT_CHARACTER))
        .collect()
}

fn decode_tag(raw: &[u8]) -> Option<String> {
    let tag = utf16z_lossy(raw);
    (!tag.is_empty() && tag.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')).then_some(tag)
}

impl<'a> Iterator for Sections<'a> {
    type Item = Section<'a>;

    fn next(&mut self) -> Option<Section<'a>> {
        let header = self.data.get(self.pos..self.pos + SECTION_HEADER_LEN)?;
        let tag = decode_tag(&header[..TAG_LEN])?;
        let checksum = le32(header, 7);
        let len = le32(header, 8) as usize;
        let start = self.pos + SECTION_HEADER_LEN;
        let payload = self.data.get(start..start + len)?;
        let section = Section {
            tag,
            checksum,
            offset: self.pos,
            payload,
        };
        self.pos = start + len;
        Some(section)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn section(tag: &str, payload: &[u8]) -> Vec<u8> {
        let mut s: Vec<u8> = tag.encode_utf16().flat_map(u16::to_le_bytes).collect();
        s.resize(0x1c, 0);
        s.extend(0x1d76_708c_u32.to_le_bytes());
        s.extend(le(payload.len()));
        s.extend(payload);
        s
    }

    fn le(n: usize) -> [u8; 4] {
        u32::try_from(n).unwrap().to_le_bytes()
    }

    fn build(index: &[[u32; 7]], blobs: &[(&str, u32, Vec<u8>)]) -> Vec<u8> {
        let mut out = MAGIC.to_vec();
        out.extend([0u8; 4]);
        out.extend(le(index.len()));
        out.extend(le(blobs.len()));
        for v in index.iter().flatten() {
            out.extend(v.to_le_bytes());
        }
        let mut offset = HEADER_LEN + (index.len() + blobs.len()) * RECORD_LEN;
        for (name, kind, body) in blobs {
            out.extend(le(offset));
            out.extend(kind.to_le_bytes());
            out.extend(le(body.len()));
            let mut n = name.as_bytes().to_vec();
            n.resize(16, 0);
            out.extend(n);
            offset += body.len();
        }
        for (_, _, body) in blobs {
            out.extend(body);
        }
        let len = le(out.len());
        out[4..8].copy_from_slice(&len);
        out
    }

    fn sample() -> Vec<u8> {
        let msi = [
            section("RTSPKPT", &[1, 2, 3, 4]),
            section("RTKAMPI", &[0xec, 0x10]),
        ]
        .concat();
        build(
            &[
                [0x1043_1483, 0x1043_1483, 0, 0, 0, 0, 0x1948],
                [0, 0, 0x1462_131e, 0x1462_131e, 0, 1, 0x2463],
                [0x1d05_1121, 0x1d05_1123, 0, 0, 0, 0, 0x194a],
            ],
            &[
                ("ASUS1483", 1, section("RTEQEX0", &[9; 8])),
                ("MSI_131E", 3, msi),
            ],
        )
    }

    #[test]
    fn parses_tables() {
        let data = sample();
        let db = Database::parse(&data).unwrap();
        assert_eq!(db.index().len(), 3);
        assert_eq!(db.blobs()[1].name, "MSI_131E");
        assert_eq!(db.blobs()[1].kind, 3);
        assert_eq!(
            db.index()[1].ranges,
            vec![SsidRange {
                first: 0x1462_131e,
                last: 0x1462_131e
            }]
        );
        assert_eq!(db.index()[1].reference, 0x2463);
    }

    #[test]
    fn looks_up_by_ssid_range_and_name() {
        let data = sample();
        let db = Database::parse(&data).unwrap();
        let names: Vec<_> = db
            .blobs_for_ssid(0x1462_131e)
            .map(|b| b.name.as_str())
            .collect();
        assert_eq!(names, ["MSI_131E"]);
        let names: Vec<_> = db
            .blobs_for_ssid(0x1d05_1122)
            .map(|b| b.name.as_str())
            .collect();
        assert_eq!(names, ["ASUS1483"]);
        assert!(db.blobs_for_ssid(0x1234_5678).next().is_none());
        assert_eq!(db.blob_by_name("msi_131e").unwrap().index, 1);
        assert_eq!(db.ssid_ranges(0).count(), 2);
    }

    #[test]
    fn iterates_sections() {
        let data = sample();
        let db = Database::parse(&data).unwrap();
        let blob = db.blob_by_name("MSI_131E").unwrap();
        let sections: Vec<_> = db.sections(blob).collect();
        assert_eq!(sections.len(), 2);
        assert_eq!(sections[0].tag, "RTSPKPT");
        assert_eq!(sections[0].payload, [1, 2, 3, 4]);
        assert_eq!(sections[0].checksum, 0x1d76_708c);
        assert_eq!(sections[1].tag, "RTKAMPI");
        assert_eq!(sections[1].offset, SECTION_HEADER_LEN + 4);
        assert_eq!(sections[1].payload, [0xec, 0x10]);
    }

    #[test]
    fn classifies_sections_and_formats_ranges() {
        let s = |tag: &str| {
            Section {
                tag: tag.into(),
                checksum: 0,
                offset: 0,
                payload: &[],
            }
            .kind()
        };
        assert_eq!(s("RTKAMPI"), (SectionKind::AmpScript, None));
        assert_eq!(s("RTKAMPI1"), (SectionKind::AmpScript, Some(1)));
        assert_eq!(s("rtmbdrc"), (SectionKind::Drc, None));
        assert_eq!(s("RTEQEX13"), (SectionKind::Eq, Some(13)));
        assert_eq!(s("RTKAMPIX"), (SectionKind::Other, None));
        assert_eq!(
            SsidRange {
                first: 0x1462_131e,
                last: 0x1462_131e
            }
            .to_string(),
            "1462:131e"
        );
        assert_eq!(
            SsidRange {
                first: 0x1d05_1121,
                last: 0x1d05_1123
            }
            .to_string(),
            "1d05:1121-1d05:1123"
        );
    }

    #[test]
    fn stops_at_untagged_padding() {
        let mut body = section("RTEQEX0", &[7]);
        body.extend([0xcd; 0x40]);
        let data = build(&[], &[("X", 1, body)]);
        let db = Database::parse(&data).unwrap();
        assert_eq!(db.sections(&db.blobs()[0]).count(), 1);
    }

    #[test]
    fn rejects_bad_input() {
        let mut data = sample();
        assert!(matches!(
            Database::parse(&data[..10]),
            Err(Error::SizeMismatch { .. } | Error::Truncated { .. })
        ));
        data[0] = b'X';
        assert!(matches!(Database::parse(&data), Err(Error::BadMagic(_))));
        let mut data = sample();
        data.push(0);
        assert!(matches!(
            Database::parse(&data),
            Err(Error::SizeMismatch { .. })
        ));
    }

    /// Runs against a locally extracted database: `RTAIODAT=path cargo test -- --ignored`.
    #[test]
    #[ignore = "needs a locally extracted RTAIODAT.DAT"]
    fn real_database() {
        let path = std::env::var("RTAIODAT").expect("set RTAIODAT to the extracted RTAIODAT.DAT");
        let data = std::fs::read(path).unwrap();
        let db = Database::parse(&data).unwrap();
        let blobs = db.blobs();
        assert!(
            blobs
                .windows(2)
                .all(|w| w[0].offset + w[0].size == w[1].offset)
        );
        let msi = db
            .blobs_for_ssid(0x1462_131e)
            .next()
            .expect("MS-16V5 entry");
        assert!(db.sections(msi).any(|s| s.tag == "RTKAMPI"));
    }
}
