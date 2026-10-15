//! `rtk census`: one classified row per blob (vendor, section kinds, decoded
//! EQ curve class, DRC, amp-script EQ), a TSV and a statistics summary.
//! Method and confidence: `audio/regmap/DAT-CENSUS.md`.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fmt::Write as _;

use anyhow::Result;
use rtaiodat::{Blob, Database, Section};
use rtkampi::{Event, Script};
use serde::Serialize;

use crate::eq::{self, EqSection, FS, Features, PILOT_HZ, Sos};

/// Coarse section family, from the tag (case-insensitive prefix).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize)]
pub enum Family {
    Eq,
    HdaEq,
    Drc,
    MbDrc,
    EqVol,
    HwEq,
    ObEq,
    Amp,
    SpkProt,
    MicEq,
    MicAr,
    Licence,
    Eds,
    HdaSe,
    Voice,
    Other,
}

impl Family {
    const PREFIXES: [(&'static str, Self); 21] = [
        ("RTEQEX", Self::Eq),
        ("RTEQVOLEX", Self::EqVol),
        ("RTHDAEQ", Self::HdaEq),
        ("RTKHDRC", Self::Drc),
        ("RTMBDRC", Self::MbDrc),
        ("RTHWEQ", Self::HwEq),
        ("RTOBEQ", Self::ObEq),
        ("RTKAMPI", Self::Amp),
        ("RTSPKPT", Self::SpkProt),
        ("RTMICEQ", Self::MicEq),
        ("RTMICA", Self::MicAr),
        ("GEN3P", Self::Licence),
        ("GEN4P", Self::Licence),
        ("EDS", Self::Eds),
        ("RTKHDASE", Self::HdaSe),
        ("BABBLE", Self::Voice),
        ("BSS", Self::Voice),
        ("CONF", Self::Voice),
        ("RTPL", Self::Other),
        ("RTAMPCFG", Self::Other),
        ("RTKHDAUD", Self::Other),
    ];

    #[must_use]
    pub fn of(tag: &str) -> Self {
        let upper = tag.to_ascii_uppercase();
        // RTEQVOLEX must win over RTEQEX: longest prefix first.
        Self::PREFIXES
            .iter()
            .filter(|(p, _)| upper.starts_with(p))
            .max_by_key(|(p, _)| p.len())
            .map_or(Self::Other, |&(_, f)| f)
    }
}

/// Vendor from the blob name (prefix word, or a leading 4-hex-digit PCI
/// vendor ID), else from the SSID vendor ID.
#[must_use]
pub fn vendor(name: &str, ssid_vendor: Option<u16>) -> String {
    // (prefix, vendor): prefixes of up to two letters must match the whole
    // leading word, longer ones (and any ending in `*`) match its start.
    const NAMES: [(&str, &str); 39] = [
        ("asus", "ASUS"),
        ("lenovo", "Lenovo"),
        ("leno", "Lenovo"),
        ("levnovo", "Lenovo"),
        ("yoga", "Lenovo"),
        ("lv", "Lenovo"),
        ("y", "Lenovo"),
        ("l", "Lenovo"),
        ("acer", "Acer"),
        ("hp*", "HP"),
        ("pav", "HP"),
        ("dell", "Dell"),
        ("bc", "Dell"),
        ("d", "Dell"),
        ("msi", "MSI"),
        ("huawei", "Huawei"),
        ("razer", "Razer"),
        ("ss", "Samsung"),
        ("clevo", "Clevo"),
        ("cleco", "Clevo"),
        ("lg", "LG"),
        ("tongfang", "Tongfang"),
        ("tf", "Tongfang"),
        ("paga", "Pegatron"),
        ("pegatron", "Pegatron"),
        ("gb", "Gigabyte"),
        ("gigabyte", "Gigabyte"),
        ("ecs", "ECS"),
        ("mitac", "Mitac"),
        ("getac", "Getac"),
        ("emdoor", "Emdoor"),
        ("quanta", "Quanta"),
        ("intel", "Intel"),
        ("inventec", "Inventec"),
        ("medion", "Medion"),
        ("sony", "Sony"),
        ("vaio", "Sony"),
        ("tsb", "Toshiba"),
        ("mi", "Xiaomi"),
    ];
    let lower = name.to_ascii_lowercase();
    let word: String = lower
        .chars()
        .take_while(char::is_ascii_alphabetic)
        .collect();
    let hit = NAMES.iter().find(|(p, _)| match p.strip_suffix('*') {
        Some(stem) => word.starts_with(stem),
        None if p.len() <= 2 => word == *p,
        None => word.starts_with(p),
    });
    if let Some((_, v)) = hit {
        return (*v).to_owned();
    }
    let from_hex = name
        .get(..4)
        .and_then(|h| u16::from_str_radix(h, 16).ok())
        .map(ssid_vendor_name)
        .filter(|v| *v != "other");
    if let Some(v) = from_hex {
        return v.to_owned();
    }
    ssid_vendor.map_or_else(|| "unknown".to_owned(), |v| ssid_vendor_name(v).to_owned())
}

/// PCI subsystem vendor IDs seen in the DAT.
#[must_use]
pub const fn ssid_vendor_name(v: u16) -> &'static str {
    match v {
        0x1043 => "ASUS",
        0x17aa => "Lenovo",
        0x1025 => "Acer",
        0x103c => "HP",
        0x1028 => "Dell",
        0x1462 => "MSI",
        0x19e5 => "Huawei",
        0x1a58 => "Razer",
        0x144d => "Samsung",
        0x1558 => "Clevo",
        0x1458 => "Gigabyte",
        0x1b0a => "Pegatron",
        0x1d05 => "Tongfang",
        0x1854 => "LG",
        0x10ec => "Realtek-ref",
        0x1019 => "ECS",
        0x1071 => "Mitac",
        0x1179 => "Toshiba",
        0x2782 => "Emdoor",
        0x1c6c => "Weibu",
        0x8086 => "Intel",
        0x152d => "Quanta",
        0x1e50 => "IP3",
        0x1d72 => "Xiaomi",
        0x1170 => "Inventec",
        0x1e39 => "Medion",
        0x14c0 => "Compal",
        0x1297 => "Shuttle",
        0x10cf => "Fujitsu",
        0x104d => "Sony",
        0x17c0 => "Wistron",
        0x1849 => "ASRock",
        0x1734 => "Fujitsu-Siemens",
        0x105b => "Foxconn",
        0x17ff => "BenQ",
        0x1022 => "AMD",
        _ => "other",
    }
}

/// `DrcT` summary: enabled sub-records out of all (word 0 == 1).
fn drc_enabled(payload: &[u8]) -> Option<(usize, usize)> {
    let body = payload.strip_prefix(b"DrcT")?;
    let rec = body.get(8..)?;
    let words: Vec<u32> = rec
        .chunks_exact(4)
        .map(|c| u32::from_le_bytes([c[0], c[1], c[2], c[3]]))
        .collect();
    let recs: Vec<_> = words.chunks_exact(21).collect();
    Some((recs.iter().filter(|r| r[0] == 1).count(), recs.len()))
}

/// RT1316/RT1318 biquad slots: `(name, first register)`.
const BQ_SLOTS: [(&str, u32); 8] = [
    ("L1", 0xc203),
    ("L2", 0xc217),
    ("R1", 0xc22b),
    ("R2", 0xc23f),
    ("L3", 0xc303),
    ("L4", 0xc317),
    ("R3", 0xc32b),
    ("R4", 0xc33f),
];
const Q27: f64 = 134_217_728.0;

/// One programmed amp biquad.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct AmpBiquad {
    pub slave7: u16,
    pub slot: &'static str,
    pub sos: Sos,
    /// `LP`, `HP`, or `EQ` (anything else), with the -3 dB corner for LP/HP.
    pub kind: &'static str,
    pub corner_hz: Option<f64>,
    pub pilot_db: f64,
}

impl AmpBiquad {
    fn describe(&self) -> String {
        let order = if self.sos.b[2].abs() > 1e-9 { 2 } else { 1 };
        self.corner_hz.map_or_else(
            || {
                format!(
                    "{:02x}:{}=EQ dc{:+.1}/ny{:+.1}",
                    self.slave7,
                    self.slot,
                    self.sos.db(FS, 1.0),
                    self.sos.db(FS, 23_999.0)
                )
            },
            |c| {
                format!(
                    "{:02x}:{}={}{order}@{c:.0}",
                    self.slave7, self.slot, self.kind
                )
            },
        )
    }
}

fn be_word(bytes: &BTreeMap<u32, u8>, base: u32, default: u32) -> Option<i32> {
    let any = (base..base + 4).any(|a| bytes.contains_key(&a));
    let d = default.to_be_bytes();
    let w = [0, 1, 2, 3].map(|i| bytes.get(&(base + i)).copied().unwrap_or(d[i as usize]));
    any.then(|| i32::from_be_bytes(w))
}

/// -3 dB corner (relative to the passband) by a 1/48-octave scan.
fn corner(sos: &Sos, lowpass: bool) -> Option<f64> {
    let pass = if lowpass {
        sos.db(FS, 1.0)
    } else {
        sos.db(FS, 23_999.0)
    };
    let grid = (0..=480).map(|i| 10.0 * (f64::from(i) / 48.0).exp2());
    let below = |f: f64| sos.db(FS, f) < pass - 3.0;
    if lowpass {
        grid.into_iter().find(|&f| below(f))
    } else {
        grid.into_iter().take_while(|&f| below(f)).last()
    }
}

fn biquad(
    slave7: u16,
    slot: &'static str,
    base: u32,
    bytes: &BTreeMap<u32, u8>,
) -> Option<AmpBiquad> {
    let words: Vec<Option<i32>> = (0..5)
        .map(|i| be_word(bytes, base + 4 * i, if i == 0 { 0x0800_0000 } else { 0 }))
        .collect();
    if words.iter().all(Option::is_none) {
        return None;
    }
    let c: Vec<f64> = words
        .iter()
        .enumerate()
        .map(|(i, w)| f64::from(w.unwrap_or(if i == 0 { 0x0800_0000 } else { 0 })) / Q27)
        .collect();
    let sos = Sos {
        b: [c[0], c[1], c[2]],
        a: [1.0, c[3], c[4]],
    };
    if sos == Sos::IDENTITY {
        return None;
    }
    let dc = (sos.b.iter().sum::<f64>()) / (sos.a.iter().sum::<f64>());
    let ny = (sos.b[0] - sos.b[1] + sos.b[2]) / (sos.a[0] - sos.a[1] + sos.a[2]);
    let (kind, corner_hz) = if dc.abs() < 0.05 && (ny - 1.0).abs() < 0.1 {
        ("HP", corner(&sos, false))
    } else if ny.abs() < 0.05 && (dc - 1.0).abs() < 0.1 {
        ("LP", corner(&sos, true))
    } else {
        ("EQ", None)
    };
    Some(AmpBiquad {
        slave7,
        slot,
        pilot_db: sos.db(FS, PILOT_HZ),
        sos,
        kind,
        corner_hz,
    })
}

/// Amp-script facts of one `RTKAMPI` section.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct AmpInfo {
    pub amp_type: u16,
    pub amp_count: u8,
    pub slaves: Vec<u8>,
    pub events: Vec<String>,
    pub biquads: Vec<AmpBiquad>,
    /// `c261-c270` gain words written.
    pub gains: bool,
    /// `c380-c3a3` writes, `addr=value`.
    pub drc: Vec<String>,
    /// `c200`/`c202` values written (`addr=value@event`).
    pub eq_ctrl: Vec<String>,
}

impl AmpInfo {
    /// Worst (most negative) per-channel cascade at the pilot.
    #[must_use]
    pub fn pilot_db(&self) -> Option<f64> {
        let mut per: BTreeMap<(u16, char), f64> = BTreeMap::new();
        for b in &self.biquads {
            let ch = b.slot.chars().next().unwrap_or('?');
            *per.entry((b.slave7, ch)).or_default() += b.pilot_db;
        }
        per.values().copied().reduce(f64::min)
    }

    fn of(script: &Script) -> Self {
        let mut events: Vec<Event> = Vec::new();
        for s in &script.sections {
            if !events.contains(&s.event) {
                events.push(s.event);
            }
        }
        events.sort_by_key(|e| u8::from(*e != Event::INIT));
        let writes = script.writes(&events);
        let mut per_slave: BTreeMap<u16, BTreeMap<u32, u8>> = BTreeMap::new();
        let mut drc = Vec::new();
        let mut eq_ctrl = Vec::new();
        let mut gains = false;
        // RT1318 uses c2xx/c3xx for other controls (Razer scripts): RT1316 only.
        let byte_chip = script.amp_type == 0x1316;
        for w in writes
            .iter()
            .filter(|w| byte_chip && (0xc200..=0xc3a3).contains(&w.addr))
        {
            let Some(&(_, val)) = w.targets.first() else {
                continue;
            };
            let byte = u8::try_from(val & 0xff).unwrap_or_default();
            match w.addr {
                0xc200 | 0xc202 => eq_ctrl.extend(
                    w.targets
                        .iter()
                        .map(|(e, v)| format!("{:x}={v:02x}@{}", w.addr, e.name().unwrap_or("?"))),
                ),
                0xc261..=0xc270 => gains = true,
                0xc380..=0xc3a3 => drc.push(format!("{:02x}:{:x}={byte:02x}", w.slave7, w.addr)),
                _ => {}
            }
            per_slave.entry(w.slave7).or_default().insert(w.addr, byte);
        }
        let biquads = per_slave
            .iter()
            .flat_map(|(&s, bytes)| {
                BQ_SLOTS
                    .iter()
                    .filter_map(move |&(slot, base)| biquad(s, slot, base, bytes))
            })
            .collect();
        Self {
            amp_type: script.amp_type,
            amp_count: script.amp_count,
            slaves: script.slaves.clone(),
            events: events
                .iter()
                .map(|e| {
                    e.name()
                        .map_or_else(|| format!("{:#x}", e.0), str::to_owned)
                })
                .collect(),
            biquads,
            gains,
            drc,
            eq_ctrl,
        }
    }
}

/// The decoded EQ curve of a blob's first `RTEQEX` (or `RTHDAEQ`) section.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct EqInfo {
    pub tag: String,
    pub format: eq::Format,
    pub desc_l: String,
    pub lr_same: bool,
    pub second_stage_active: bool,
    pub features: Features,
    pub tags: Vec<&'static str>,
    pub primary: &'static str,
}

impl EqInfo {
    fn of(tag: &str, sec: &EqSection) -> Self {
        let v = sec.voicing();
        let l = &v[0];
        let features = Features::of(l);
        Self {
            tag: tag.to_owned(),
            format: sec.format,
            desc_l: l.describe(),
            lr_same: v.get(1).is_none_or(|r| r.sections(FS) == l.sections(FS)),
            second_stage_active: sec.second_stage().iter().any(eq::Record::active),
            tags: features.tags(),
            primary: features.primary(),
            features,
        }
    }
}

/// One census row.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Row {
    pub index: u32,
    pub name: String,
    pub vendor: String,
    pub ssid_vendor: Option<u16>,
    pub ssids: Vec<String>,
    pub kind: u32,
    /// `same`, `changed`, `new` against the comparison DAT (if given).
    pub status: Option<&'static str>,
    pub tags: Vec<String>,
    pub families: BTreeMap<Family, usize>,
    pub eq_formats: Vec<eq::Format>,
    pub eq: Option<EqInfo>,
    pub hdaeq: Option<EqInfo>,
    /// `(enabled, total)` sub-records of the first `RTKHDRC`.
    pub drc: Option<(usize, usize)>,
    pub amps: Vec<AmpInfo>,
}

impl Row {
    fn count(&self, f: Family) -> usize {
        self.families.get(&f).copied().unwrap_or(0)
    }

    #[must_use]
    pub fn amp_label(&self) -> String {
        self.amps
            .first()
            .map(|a| format!("RT{:x}x{}", a.amp_type, a.amp_count))
            .unwrap_or_default()
    }

    /// Any voicing EQ the APO applies (non-flat decoded curve).
    #[must_use]
    pub fn voiced(&self) -> bool {
        self.eq
            .iter()
            .chain(&self.hdaeq)
            .any(|e| e.primary != "flat")
    }
}

fn sections_of<'a>(db: &Database<'a>, blob: &Blob) -> Vec<Section<'a>> {
    db.sections(blob).collect()
}

fn row(db: &Database<'_>, blob: &Blob) -> Row {
    let sections = sections_of(db, blob);
    let ranges: Vec<_> = db.ssid_ranges(blob.index).collect();
    let ssid_vendor = ranges
        .first()
        .and_then(|r| u16::try_from(r.first >> 16).ok());
    let mut families = BTreeMap::new();
    for s in &sections {
        *families.entry(Family::of(&s.tag)).or_insert(0) += 1;
    }
    let mut eqs: Vec<(String, EqSection)> = sections
        .iter()
        .filter(|s| Family::of(&s.tag) == Family::Eq)
        .filter_map(|s| eq::decode(&s.tag, s.payload).map(|e| (s.tag.clone(), e)))
        .collect();
    eqs.sort_by(|a, b| a.0.len().cmp(&b.0.len()).then(a.0.cmp(&b.0)));
    let eq_formats: BTreeSet<_> = eqs.iter().map(|(_, e)| e.format).collect();
    let hdaeq = sections
        .iter()
        .find(|s| Family::of(&s.tag) == Family::HdaEq)
        .and_then(|s| eq::decode(&s.tag, s.payload).map(|e| EqInfo::of(&s.tag, &e)));
    Row {
        index: blob.index,
        name: blob.name.clone(),
        vendor: vendor(&blob.name, ssid_vendor),
        ssid_vendor,
        ssids: ranges.iter().map(ToString::to_string).collect(),
        kind: blob.kind,
        status: None,
        tags: sections.iter().map(|s| s.tag.clone()).collect(),
        families,
        eq_formats: eq_formats.into_iter().collect(),
        eq: eqs.first().map(|(t, e)| EqInfo::of(t, e)),
        hdaeq,
        drc: sections
            .iter()
            .find(|s| Family::of(&s.tag) == Family::Drc)
            .and_then(|s| drc_enabled(s.payload)),
        amps: sections
            .iter()
            .filter(|s| Family::of(&s.tag) == Family::Amp)
            .filter_map(|s| Script::parse(s.payload).ok())
            .map(|s| AmpInfo::of(&s))
            .collect(),
    }
}

/// Blob identity for the DAT comparison: lowercase name plus occurrence.
fn keys(db: &Database<'_>) -> Vec<(String, usize)> {
    let mut seen: HashMap<String, usize> = HashMap::new();
    db.blobs()
        .iter()
        .map(|b| {
            let n = b.name.to_ascii_lowercase();
            let c = seen.entry(n.clone()).or_insert(0);
            *c += 1;
            (n, *c)
        })
        .collect()
}

/// Census of `db`, optionally compared with `old`; returns rows and the
/// names only `old` has.
#[must_use]
pub fn census(db: &Database<'_>, old: Option<&Database<'_>>) -> (Vec<Row>, Vec<String>) {
    let mut rows: Vec<Row> = db.blobs().iter().map(|b| row(db, b)).collect();
    let Some(old) = old else {
        return (rows, Vec::new());
    };
    let old_map: HashMap<(String, usize), &[u8]> = keys(old)
        .into_iter()
        .zip(old.blobs())
        .map(|(k, b)| (k, old.blob_data(b)))
        .collect();
    let new_keys = keys(db);
    for ((k, blob), row) in new_keys.iter().zip(db.blobs()).zip(&mut rows) {
        row.status = Some(match old_map.get(k) {
            None => "new",
            Some(d) if *d == db.blob_data(blob) => "same",
            Some(_) => "changed",
        });
    }
    let new_set: BTreeSet<_> = new_keys.into_iter().collect();
    let removed = keys(old)
        .into_iter()
        .zip(old.blobs())
        .filter(|(k, _)| !new_set.contains(k))
        .map(|(_, b)| b.name.clone())
        .collect();
    (rows, removed)
}

fn opt(v: Option<f64>) -> String {
    v.map_or_else(|| "-".to_owned(), |x| format!("{x:.1}"))
}

const TSV_HEADER: &str = "index\tname\tvendor\tssid_vendor\tssids\tkind\tstatus_vs_2022\tamp\tamp_slaves\tamp_events\tamp_biquads\tamp_bq_pilot_db\tamp_eq_ctrl\tamp_drc\tamp_gains\tspkpt\teq_sections\teq_formats\teq_tag\teq_class\teq_tags\teq_curve_L\teq_lr_same\teq_stage2_active\teq_pilot_db\teq_low_corner_hz\teq_bass_max_db\teq_treble_max_db\thdaeq_class\thdaeq_curve\tdrc_sections\tdrc_enabled\tmbdrc\teqvol\thweq\tmiceq\tmicar\tlicence\teds\thdase\tvoice\tother_tags";

/// One TSV line per row.
#[must_use]
pub fn tsv(rows: &[Row]) -> String {
    let mut out = String::from(TSV_HEADER);
    out.push('\n');
    for r in rows {
        let amp = r.amps.first();
        let other: Vec<_> = r
            .tags
            .iter()
            .filter(|t| Family::of(t) == Family::Other)
            .cloned()
            .collect();
        let cols = [
            r.index.to_string(),
            r.name.clone(),
            r.vendor.clone(),
            r.ssid_vendor
                .map_or_else(|| "-".to_owned(), |v| format!("{v:04x}")),
            r.ssids.join(" "),
            r.kind.to_string(),
            r.status.unwrap_or("-").to_owned(),
            r.amp_label(),
            amp.map(|a| crate::hex_join(&a.slaves, ",", "0x"))
                .unwrap_or_default(),
            amp.map(|a| a.events.join(",")).unwrap_or_default(),
            amp.map(|a| {
                a.biquads
                    .iter()
                    .map(AmpBiquad::describe)
                    .collect::<Vec<_>>()
                    .join(" ")
            })
            .unwrap_or_default(),
            opt(amp.and_then(AmpInfo::pilot_db)),
            amp.map(|a| a.eq_ctrl.join(" ")).unwrap_or_default(),
            amp.map(|a| a.drc.join(" ")).unwrap_or_default(),
            amp.map_or(String::new(), |a| u8::from(a.gains).to_string()),
            r.count(Family::SpkProt).to_string(),
            r.count(Family::Eq).to_string(),
            r.eq_formats
                .iter()
                .map(|f| f.name())
                .collect::<Vec<_>>()
                .join(","),
            r.eq.as_ref().map(|e| e.tag.clone()).unwrap_or_default(),
            r.eq.as_ref()
                .map(|e| e.primary.to_owned())
                .unwrap_or_default(),
            r.eq.as_ref().map(|e| e.tags.join(",")).unwrap_or_default(),
            r.eq.as_ref().map(|e| e.desc_l.clone()).unwrap_or_default(),
            r.eq.as_ref()
                .map(|e| u8::from(e.lr_same).to_string())
                .unwrap_or_default(),
            r.eq.as_ref()
                .map(|e| u8::from(e.second_stage_active).to_string())
                .unwrap_or_default(),
            r.eq.as_ref()
                .map(|e| format!("{:.1}", e.features.pilot_db))
                .unwrap_or_default(),
            r.eq.as_ref()
                .map(|e| opt(e.features.low_corner_hz))
                .unwrap_or_default(),
            r.eq.as_ref()
                .map(|e| format!("{:.1}", e.features.bass_max))
                .unwrap_or_default(),
            r.eq.as_ref()
                .map(|e| format!("{:.1}", e.features.treble_max))
                .unwrap_or_default(),
            r.hdaeq
                .as_ref()
                .map(|e| e.primary.to_owned())
                .unwrap_or_default(),
            r.hdaeq
                .as_ref()
                .map(|e| e.desc_l.clone())
                .unwrap_or_default(),
            r.count(Family::Drc).to_string(),
            r.drc.map(|(e, n)| format!("{e}/{n}")).unwrap_or_default(),
            r.count(Family::MbDrc).to_string(),
            r.count(Family::EqVol).to_string(),
            r.count(Family::HwEq).to_string(),
            r.count(Family::MicEq).to_string(),
            r.count(Family::MicAr).to_string(),
            r.count(Family::Licence).to_string(),
            r.count(Family::Eds).to_string(),
            r.count(Family::HdaSe).to_string(),
            r.count(Family::Voice).to_string(),
            other.join(","),
        ];
        let cols: Vec<String> = cols
            .iter()
            .map(|c| c.replace(['\t', '\n', '\r'], " "))
            .collect();
        out.push_str(&cols.join("\t"));
        out.push('\n');
    }
    out
}

/// Counter keyed by label, printed in descending order.
#[derive(Debug, Default)]
struct Tally(BTreeMap<String, usize>);

impl Tally {
    fn add(&mut self, k: impl Into<String>) {
        *self.0.entry(k.into()).or_insert(0) += 1;
    }

    fn render(&self, limit: usize) -> String {
        let mut v: Vec<_> = self.0.iter().collect();
        v.sort_by(|a, b| b.1.cmp(a.1).then(a.0.cmp(b.0)));
        v.iter()
            .take(limit)
            .map(|(k, n)| format!("{k} {n}"))
            .collect::<Vec<_>>()
            .join(", ")
    }
}

fn pct(n: usize, d: usize) -> String {
    if d == 0 {
        return "-".to_owned();
    }
    let p = (n * 1000 + d / 2) / d;
    format!("{}.{}%", p / 10, p % 10)
}

fn median(mut v: Vec<f64>) -> Option<f64> {
    v.sort_by(f64::total_cmp);
    v.get(v.len() / 2).copied()
}

/// Statistics summary (Markdown-ish tables).
///
/// # Errors
/// Formatting failure only.
pub fn summary(rows: &[Row], removed: &[String]) -> Result<String> {
    let mut o = String::new();
    let n = rows.len();
    writeln!(o, "blobs: {n}")?;
    let mut status = Tally::default();
    for r in rows {
        status.add(r.status.unwrap_or("-"));
    }
    writeln!(
        o,
        "status vs old DAT: {}; removed: {} ({})",
        status.render(5),
        removed.len(),
        removed.join(" ")
    )?;

    let fams = [
        ("EQ", Family::Eq),
        ("HDAEQ", Family::HdaEq),
        ("DRC", Family::Drc),
        ("MBDRC", Family::MbDrc),
        ("EQVOL", Family::EqVol),
        ("HWEQ", Family::HwEq),
        ("AMP", Family::Amp),
        ("SPKPT", Family::SpkProt),
        ("MICEQ", Family::MicEq),
        ("MICAR", Family::MicAr),
        ("LIC", Family::Licence),
        ("EDS", Family::Eds),
        ("HDASE", Family::HdaSe),
        ("VOICE", Family::Voice),
    ];
    writeln!(o, "\n## blobs carrying each family")?;
    for (name, f) in fams {
        writeln!(
            o,
            "{name}: {}",
            rows.iter().filter(|r| r.count(f) > 0).count()
        )?;
    }

    summary_vendors(&mut o, rows)?;
    summary_eq(&mut o, rows)?;
    summary_amps(&mut o, rows)?;
    summary_msi(&mut o, rows)?;
    summary_rt1316(&mut o, rows)?;
    Ok(o)
}

fn summary_vendors(o: &mut String, rows: &[Row]) -> std::fmt::Result {
    let mut by_vendor: BTreeMap<&str, Vec<&Row>> = BTreeMap::new();
    for r in rows {
        by_vendor.entry(r.vendor.as_str()).or_default().push(r);
    }
    let mut vendors: Vec<_> = by_vendor.iter().collect();
    vendors.sort_by_key(|v| std::cmp::Reverse(v.1.len()));
    writeln!(
        o,
        "\n## per vendor (blobs; % with family; voiced = non-flat decoded EQ)"
    )?;
    writeln!(
        o,
        "| vendor | blobs | EQ | voiced | DRC | AMP | SPKPT | MIC | LIC | EDS | top EQ classes |"
    )?;
    writeln!(o, "|---|---|---|---|---|---|---|---|---|---|---|")?;
    for (v, rs) in vendors.iter().take(25) {
        let c = |f: Family| pct(rs.iter().filter(|r| r.count(f) > 0).count(), rs.len());
        let mut classes = Tally::default();
        for r in rs.iter().filter_map(|r| r.eq.as_ref()) {
            classes.add(r.primary);
        }
        writeln!(
            o,
            "| {v} | {} | {} | {} | {} | {} | {} | {} | {} | {} | {} |",
            rs.len(),
            c(Family::Eq),
            pct(rs.iter().filter(|r| r.voiced()).count(), rs.len()),
            c(Family::Drc),
            c(Family::Amp),
            c(Family::SpkProt),
            pct(
                rs.iter()
                    .filter(|r| r.count(Family::MicEq) + r.count(Family::MicAr) > 0)
                    .count(),
                rs.len()
            ),
            c(Family::Licence),
            c(Family::Eds),
            classes.render(4)
        )?;
    }

    Ok(())
}

fn summary_eq(o: &mut String, rows: &[Row]) -> std::fmt::Result {
    let eqs: Vec<&EqInfo> = rows.iter().filter_map(|r| r.eq.as_ref()).collect();
    writeln!(
        o,
        "\n## EQ classes (first RTEQEX section, left voicing record; {} blobs)",
        eqs.len()
    )?;
    let mut prim = Tally::default();
    let mut tags = Tally::default();
    let mut fmt = Tally::default();
    for e in &eqs {
        prim.add(e.primary);
        for t in &e.tags {
            tags.add(*t);
        }
        fmt.add(e.format.name());
    }
    writeln!(o, "formats: {}", fmt.render(10))?;
    writeln!(o, "primary: {}", prim.render(20))?;
    writeln!(o, "tags (multi-label): {}", tags.render(20))?;
    let active: Vec<_> = eqs.iter().filter(|e| e.primary != "flat").collect();
    let corners: Vec<f64> = active
        .iter()
        .filter(|e| e.tags.contains(&"lowcut"))
        .filter_map(|e| e.features.low_corner_hz)
        .collect();
    writeln!(
        o,
        "lowcut corner (-3 dB) median {} Hz, n={}; L!=R {}; stage-2 (EQX3/4 rec 2/3) active {}",
        opt(median(corners.clone())),
        corners.len(),
        active.iter().filter(|e| !e.lr_same).count(),
        eqs.iter().filter(|e| e.second_stage_active).count()
    )?;
    let pilots: Vec<f64> = active.iter().map(|e| e.features.pilot_db).collect();
    writeln!(
        o,
        "pilot (17.578 Hz) of non-flat curves: median {} dB; <= -6 dB: {}; <= -20 dB: {}",
        opt(median(pilots.clone())),
        pilots.iter().filter(|&&p| p <= -6.0).count(),
        pilots.iter().filter(|&&p| p <= -20.0).count()
    )?;
    let mut hda = Tally::default();
    for r in rows.iter().filter_map(|r| r.hdaeq.as_ref()) {
        hda.add(r.primary);
    }
    writeln!(o, "RTHDAEQ classes: {}", hda.render(10))?;
    let mut drc = Tally::default();
    for r in rows.iter().filter_map(|r| r.drc) {
        drc.add(format!("{}/{}", r.0, r.1));
    }
    writeln!(o, "DrcT enabled sub-records: {}", drc.render(10))?;

    Ok(())
}

fn summary_amps(o: &mut String, rows: &[Row]) -> std::fmt::Result {
    let amps: Vec<(&Row, &AmpInfo)> = rows
        .iter()
        .flat_map(|r| r.amps.iter().map(move |a| (r, a)))
        .collect();
    let mut types = Tally::default();
    let mut bq = Tally::default();
    for (_, a) in &amps {
        types.add(format!("RT{:x}x{}", a.amp_type, a.amp_count));
        if !a.biquads.is_empty() {
            let kinds: BTreeSet<_> = a.biquads.iter().map(|b| b.kind).collect();
            bq.add(format!(
                "RT{:x}:{}",
                a.amp_type,
                kinds.into_iter().collect::<Vec<_>>().join("+")
            ));
        }
    }
    writeln!(
        o,
        "\n## amp scripts ({} RTKAMPI sections in {} blobs)",
        amps.len(),
        rows.iter().filter(|r| !r.amps.is_empty()).count()
    )?;
    writeln!(o, "types: {}", types.render(20))?;
    writeln!(o, "with biquads: {}", bq.render(20))?;
    writeln!(
        o,
        "with DRC c380+: {}; with gains c261+: {}",
        amps.iter().filter(|(_, a)| !a.drc.is_empty()).count(),
        amps.iter().filter(|(_, a)| a.gains).count()
    )?;

    Ok(())
}

fn summary_msi(o: &mut String, rows: &[Row]) -> std::fmt::Result {
    writeln!(o, "\n## MSI (vendor MSI or SSID 1462:*)")?;
    let msi: Vec<&Row> = rows
        .iter()
        .filter(|r| r.vendor == "MSI" || r.ssid_vendor == Some(0x1462))
        .collect();
    let mut msi_tags = Tally::default();
    for r in &msi {
        let fams: BTreeSet<_> = r.families.keys().copied().collect();
        msi_tags.add(format!("{fams:?}"));
    }
    writeln!(
        o,
        "{} blobs; family sets: {}",
        msi.len(),
        msi_tags.render(12)
    )?;
    writeln!(
        o,
        "voiced: {}; with amp biquads: {}",
        msi.iter().filter(|r| r.voiced()).count(),
        msi.iter()
            .filter(|r| r.amps.iter().any(|a| !a.biquads.is_empty()))
            .count()
    )?;
    for r in msi.iter().filter(|r| {
        r.voiced()
            || r.amps
                .iter()
                .any(|a| !a.biquads.is_empty() || !a.drc.is_empty())
    }) {
        writeln!(
            o,
            "  {} [{}] {} eq={} {} | amp {}",
            r.name,
            r.ssids.join(" "),
            r.amp_label(),
            r.eq.as_ref()
                .or(r.hdaeq.as_ref())
                .map_or("-", |e| e.primary),
            r.eq.as_ref()
                .or(r.hdaeq.as_ref())
                .map(|e| e.desc_l.as_str())
                .unwrap_or_default(),
            r.amps
                .iter()
                .flat_map(|a| a
                    .biquads
                    .iter()
                    .map(AmpBiquad::describe)
                    .chain(a.drc.iter().cloned()))
                .collect::<Vec<_>>()
                .join(" ")
        )?;
    }

    Ok(())
}

fn summary_rt1316(o: &mut String, rows: &[Row]) -> std::fmt::Result {
    writeln!(o, "\n## RT1316 blobs")?;
    let rt: Vec<&Row> = rows
        .iter()
        .filter(|r| r.amps.iter().any(|a| a.amp_type == 0x1316))
        .collect();
    let mut rv = Tally::default();
    for r in &rt {
        rv.add(r.vendor.clone());
    }
    writeln!(o, "{} blobs; vendors: {}", rt.len(), rv.render(10))?;
    writeln!(
        o,
        "voiced in DAT: {}; amp biquads: {}; amp DRC: {}; RTSPKPT: {}",
        rt.iter().filter(|r| r.voiced()).count(),
        rt.iter()
            .filter(|r| r.amps.iter().any(|a| !a.biquads.is_empty()))
            .count(),
        rt.iter()
            .filter(|r| r.amps.iter().any(|a| !a.drc.is_empty()))
            .count(),
        rt.iter().filter(|r| r.count(Family::SpkProt) > 0).count()
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn families_and_vendors() {
        assert_eq!(Family::of("RTEQVOLEX"), Family::EqVol);
        assert_eq!(Family::of("RTEQEX3"), Family::Eq);
        assert_eq!(Family::of("Gen3p1pk"), Family::Licence);
        assert_eq!(Family::of("RTMICA"), Family::MicAr);
        assert_eq!(Family::of("rtmbdrc"), Family::MbDrc);
        assert_eq!(Family::of("10C3EQ"), Family::Other);
        assert_eq!(vendor("MSI_131E", Some(0x1462)), "MSI");
        assert_eq!(vendor("Acer_112F", None), "Acer");
        assert_eq!(vendor("SS_C0E6_Nike2H", Some(0x144d)), "Samsung");
        assert_eq!(vendor("1458A0C3", Some(0x1458)), "Gigabyte");
        assert_eq!(vendor("Foo", None), "unknown");
        assert_eq!(vendor("DELLBC_0B2A", None), "Dell");
        assert_eq!(vendor("HPEnvy14", None), "HP");
        assert_eq!(vendor("17AA2260", None), "Lenovo");
        assert_eq!(vendor("MI_1709", None), "Xiaomi");
        assert_eq!(vendor("Mitac_A121", Some(0x1071)), "Mitac");
    }

    #[test]
    fn drct_counts_enabled_records() {
        let mut p = b"DrcT".to_vec();
        p.extend(0xcu32.to_le_bytes());
        p.extend(0x348u32.to_le_bytes());
        for i in 0..10u32 {
            let mut rec = [0u32; 21];
            rec[0] = u32::from((2..6).contains(&i));
            p.extend(rec.iter().flat_map(|w| w.to_le_bytes()));
        }
        assert_eq!(drc_enabled(&p), Some((4, 10)));
        assert_eq!(drc_enabled(b"nope"), None);
    }

    #[test]
    fn decodes_amp_lowpass_biquad() {
        // MSI_131D amp 0x20 L1 (RT1316-REGISTERS.md §8): 2nd-order low-pass.
        let words: [u32; 5] = [
            0x0061_d238,
            0x00c3_a470,
            0x0061_d238,
            0xf5a6_8ecf,
            0x03e0_ba11,
        ];
        let bytes: BTreeMap<u32, u8> = words
            .iter()
            .flat_map(|w| w.to_be_bytes())
            .zip(0xc203..)
            .map(|(b, a)| (a, b))
            .collect();
        let bq = biquad(0x10, "L1", 0xc203, &bytes).unwrap();
        assert_eq!(bq.kind, "LP");
        let c = bq.corner_hz.unwrap();
        assert!((2000.0..5000.0).contains(&c), "{c}");
        assert!(bq.pilot_db.abs() < 0.1);
        assert!(biquad(0x10, "L2", 0xc217, &bytes).is_none());
    }
}
