//! Decoder and response model for the parametric EQ sections of `RTAIODAT.DAT`
//! (`RTEQEX%d` with `EQEX`/`EQX3`/`EQX4`/`EQX5` payloads, and `RTHDAEQ%d`).
//!
//! The driver only validates and forwards these records; the APO
//! (`RltkAPOU642.dll`) designs the filters. Layouts and filter math follow
//! `audio/regmap/DAT-CENSUS.md` §2 (APO functions cited there):
//! * peaking band: Regalia-Mitra/Zölzer second-order peak with the **bandwidth
//!   in Hz** (`FUN_1801588d0`), gain in 0.01 dB;
//! * shelves: first-order Zölzer low/high shelf (`FUN_180158420`/`FUN_1801581e0`);
//! * LPF/HPF: first-order bilinear sections, squared for "order 2"
//!   (`FUN_180158840`/`FUN_180158700`/`FUN_180158790`/`FUN_180158650`).

use std::f64::consts::PI;

use serde::Serialize;

/// Speaker protection pilot frequency (APO `SEP`), see `SPKPROT-R0.md`.
pub const PILOT_HZ: f64 = 17.578_125;
/// Rate the curves are evaluated at.
pub const FS: f64 = 48_000.0;

/// Filter type of one band.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum BandKind {
    Peak,
    LowShelf,
    HighShelf,
    LowPass,
    HighPass,
    /// A type code the APO does not handle (band ignored).
    Unknown(i32),
}

impl BandKind {
    /// `EQX3/4/5` per-band type code (`CascadedEQPlus`, `FUN_1804e2210`).
    const fn from_code(code: i32) -> Self {
        match code {
            0 => Self::Peak,
            1 => Self::LowShelf,
            2 => Self::HighShelf,
            3 => Self::LowPass,
            4 => Self::HighPass,
            c => Self::Unknown(c),
        }
    }

    #[must_use]
    pub const fn short(self) -> &'static str {
        match self {
            Self::Peak => "PK",
            Self::LowShelf => "LS",
            Self::HighShelf => "HS",
            Self::LowPass => "LP",
            Self::HighPass => "HP",
            Self::Unknown(_) => "??",
        }
    }
}

/// One parametric band as stored (integers) plus its decoded type.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Band {
    pub enabled: bool,
    pub kind: BandKind,
    /// 0.01 dB.
    pub gain_cdb: i32,
    pub freq_hz: i32,
    /// Bandwidth in Hz for peaks; ignored by the other types.
    pub bw_hz: i32,
    /// LPF/HPF order (1 or 2).
    pub order: u8,
}

impl Band {
    /// Quality factor of a peak (`f / bw`).
    #[must_use]
    pub fn q(&self) -> Option<f64> {
        (self.bw_hz > 0).then(|| f64::from(self.freq_hz) / f64::from(self.bw_hz))
    }

    /// Whether the APO would design this band (its range checks, at 48 kHz).
    #[must_use]
    pub fn valid(&self) -> bool {
        let freq_ok =
            self.freq_hz > 0 && self.freq_hz <= 20_000 && f64::from(self.freq_hz) < FS / 2.0;
        let gain_ok = (-3600..=1200).contains(&self.gain_cdb);
        match self.kind {
            BandKind::Peak => freq_ok && gain_ok && (0..=16_000).contains(&self.bw_hz),
            BandKind::LowShelf | BandKind::HighShelf => freq_ok && gain_ok,
            BandKind::LowPass | BandKind::HighPass => freq_ok,
            BandKind::Unknown(_) => false,
        }
    }

    /// Active: enabled, valid, and not an identity (0 dB peak/shelf).
    #[must_use]
    pub fn active(&self) -> bool {
        self.enabled
            && self.valid()
            && (matches!(self.kind, BandKind::LowPass | BandKind::HighPass) || self.gain_cdb != 0)
    }

    /// Second-order sections `(b, a)` with `a[0] = 1`, at `fs`.
    #[must_use]
    pub fn sections(&self, fs: f64) -> Vec<Sos> {
        if !self.active() {
            return Vec::new();
        }
        let g = f64::from(self.gain_cdb) / 100.0;
        let f = f64::from(self.freq_hz);
        match self.kind {
            BandKind::Peak => vec![peak(fs, f, f64::from(self.bw_hz), g)],
            BandKind::LowShelf => vec![low_shelf(fs, f, g)],
            BandKind::HighShelf => vec![high_shelf(fs, f, g)],
            BandKind::LowPass => vec![first_order(fs, f, false); usize::from(self.order.max(1))],
            BandKind::HighPass => vec![first_order(fs, f, true); usize::from(self.order.max(1))],
            BandKind::Unknown(_) => Vec::new(),
        }
    }
}

/// A biquad `H = (b0 + b1 z^-1 + b2 z^-2) / (1 + a1 z^-1 + a2 z^-2)`.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Sos {
    pub b: [f64; 3],
    pub a: [f64; 3],
}

impl Sos {
    pub const IDENTITY: Self = Self {
        b: [1.0, 0.0, 0.0],
        a: [1.0, 0.0, 0.0],
    };

    /// |H| at `f` Hz, in dB.
    #[must_use]
    pub fn db(&self, fs: f64, f: f64) -> f64 {
        let w = 2.0 * PI * f / fs;
        let eval = |c: &[f64; 3]| {
            let re = c[2].mul_add((2.0 * w).cos(), c[1].mul_add(w.cos(), c[0]));
            let im = -c[2].mul_add((2.0 * w).sin(), c[1] * w.sin());
            re.hypot(im)
        };
        20.0 * (eval(&self.b) / eval(&self.a)).log10()
    }
}

/// `tan(pi f / fs)`, the bilinear prewarp of all APO designs.
fn prewarp(fs: f64, f: f64) -> f64 {
    (PI * f / fs).tan()
}

fn peak(fs: f64, fc: f64, bw: f64, g_db: f64) -> Sos {
    let lin = 10f64.powf(g_db / 20.0);
    let tw = prewarp(fs, bw);
    let al = if g_db >= 0.0 {
        (tw - 1.0) / (tw + 1.0)
    } else {
        (tw - lin) / (tw + lin)
    };
    let dd = -(2.0 * PI * fc / fs).cos();
    let kk = (1.0 + al) * (lin - 1.0) / 2.0;
    Sos {
        b: [1.0 + kk, dd * (1.0 - al), -al - kk],
        a: [1.0, dd * (1.0 - al), -al],
    }
}

fn low_shelf(fs: f64, fc: f64, g_db: f64) -> Sos {
    let lin = 10f64.powf(g_db / 20.0);
    let tw = prewarp(fs, fc);
    let al = if g_db >= 0.0 {
        (tw - 1.0) / (tw + 1.0)
    } else {
        (tw - lin) / (tw + lin)
    };
    let kk = (1.0 + al) * (lin - 1.0) / 2.0;
    Sos {
        b: [1.0 + kk, al + kk, 0.0],
        a: [1.0, al, 0.0],
    }
}

fn high_shelf(fs: f64, fc: f64, g_db: f64) -> Sos {
    let lin = 10f64.powf(g_db / 20.0);
    let tw = prewarp(fs, fc) * if g_db >= 0.0 { 1.0 } else { lin };
    let al = (tw - 1.0) / (tw + 1.0);
    let kk = (1.0 - al) * (lin - 1.0) / 2.0;
    Sos {
        b: [1.0 + kk, al - kk, 0.0],
        a: [1.0, al, 0.0],
    }
}

/// First-order bilinear low-pass (`high = false`) or high-pass.
fn first_order(fs: f64, fc: f64, high: bool) -> Sos {
    let t = prewarp(fs, fc);
    let a = (t - 1.0) / (t + 1.0);
    let b = if high {
        [(1.0 - a) / 2.0, -(1.0 - a) / 2.0, 0.0]
    } else {
        [f64::midpoint(1.0, a), f64::midpoint(1.0, a), 0.0]
    };
    Sos {
        b,
        a: [1.0, a, 0.0],
    }
}

/// Payload format of an EQ section.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize)]
pub enum Format {
    /// `EQEX`: 4 x 0x80 records (mask, low shelf, 9 peaks, HPF).
    Eqex,
    /// `EQX3`: 4 x 0xb0 `CascadedEQPlus` records (10 typed bands).
    Eqx3,
    /// `EQX4`: same layout as `EQX3`; the driver flags it differently.
    Eqx4,
    /// `EQX5`: 2 x 0x200 records (31 typed bands).
    Eqx5,
    /// `RTHDAEQ`: one 0x88 record in the `EQEX` layout plus a 0x24 tail.
    HdaEq,
}

impl Format {
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Eqex => "EQEX",
            Self::Eqx3 => "EQX3",
            Self::Eqx4 => "EQX4",
            Self::Eqx5 => "EQX5",
            Self::HdaEq => "HDAEQ",
        }
    }
}

/// One channel/stage record.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Record {
    pub mask: u32,
    /// `EQEX`/`RTHDAEQ` stage 0 (mask bit 0): first-order low shelf of
    /// `pre_gain` 0.01 dB at `x` Hz (inferred, see the doc).
    pub pre_gain_cdb: Option<i32>,
    pub x_hz: Option<i32>,
    /// `EQEX`/`RTHDAEQ` words 30/31: HPF slope (0 off, -20 first order,
    /// < -20 second order, in the APO's thresholds) and corner (inferred).
    pub hpf_slope: Option<i32>,
    pub hpf_hz: Option<i32>,
    pub bands: Vec<Band>,
    /// Words after the bands that are not decoded.
    pub tail: Vec<i32>,
}

impl Record {
    /// Every designed section, in processing order (stage 0, HPF, bands).
    #[must_use]
    pub fn sections(&self, fs: f64) -> Vec<Sos> {
        let mut out = Vec::new();
        if self.mask & 1 != 0
            && let (Some(g), Some(x)) = (self.pre_gain_cdb, self.x_hz)
            && g != 0
            && (50..=2000).contains(&x)
        {
            out.push(low_shelf(fs, f64::from(x), f64::from(g) / 100.0));
        }
        if let Some(sec) = self.hpf_sections(fs) {
            out.extend(sec);
        }
        out.extend(self.bands.iter().flat_map(|b| b.sections(fs)));
        out
    }

    fn hpf_sections(&self, fs: f64) -> Option<Vec<Sos>> {
        let (slope, f) = (self.hpf_slope?, self.hpf_hz?);
        if slope >= 0 || f <= 0 || f64::from(f) >= fs / 2.0 {
            return None;
        }
        let order = if slope < -20 { 2 } else { 1 };
        Some(vec![first_order(fs, f64::from(f), true); order])
    }

    /// Anything that changes the signal.
    #[must_use]
    pub fn active(&self) -> bool {
        !self.sections(FS).is_empty()
    }

    /// Compact band list, e.g. `HP150 PK-11.0@580/322 HS+6.0@6000`.
    #[must_use]
    pub fn describe(&self) -> String {
        let mut parts = Vec::new();
        if self.mask & 1 != 0
            && let (Some(g), Some(x)) = (self.pre_gain_cdb, self.x_hz)
            && g != 0
        {
            parts.push(format!("LS{:+.1}@{x}", f64::from(g) / 100.0));
        }
        if let (Some(s), Some(f)) = (self.hpf_slope, self.hpf_hz)
            && s < 0
        {
            parts.push(format!("HP{f}/{}", if s < -20 { 2 } else { 1 }));
        }
        for b in self.bands.iter().filter(|b| b.active()) {
            let g = f64::from(b.gain_cdb) / 100.0;
            parts.push(match b.kind {
                BandKind::Peak => format!("PK{g:+.1}@{}/{}", b.freq_hz, b.bw_hz),
                BandKind::LowShelf | BandKind::HighShelf => {
                    format!("{}{g:+.1}@{}", b.kind.short(), b.freq_hz)
                }
                _ => format!("{}{}/{}", b.kind.short(), b.freq_hz, b.order),
            });
        }
        parts.join(" ")
    }
}

/// A decoded EQ section.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct EqSection {
    pub format: Format,
    pub records: Vec<Record>,
}

impl EqSection {
    /// The speaker-voicing records (L, R): `EQEX` 0/1, `EQX3/4` 0/1, `EQX5` 0/1,
    /// `RTHDAEQ` 0.
    #[must_use]
    pub fn voicing(&self) -> &[Record] {
        let n = if self.format == Format::HdaEq { 1 } else { 2 };
        &self.records[..n.min(self.records.len())]
    }

    /// `EQX3/4` records 2/3 (second cascade: graphic EQ, inferred).
    #[must_use]
    pub fn second_stage(&self) -> &[Record] {
        match self.format {
            Format::Eqx3 | Format::Eqx4 => &self.records[2..],
            _ => &[],
        }
    }
}

fn words(bytes: &[u8]) -> Vec<i32> {
    bytes
        .chunks_exact(4)
        .map(|c| i32::from_le_bytes([c[0], c[1], c[2], c[3]]))
        .collect()
}

/// Mask word as stored (bit pattern).
const fn mask_of(w: i32) -> u32 {
    u32::from_le_bytes(w.to_le_bytes())
}

/// `EQEX`-layout record: mask, pre-gain, x, 9 peaks at word 3, HPF at 30/31.
fn eqex_record(w: &[i32]) -> Record {
    let mask = mask_of(w[0]);
    let bands = (0..9)
        .map(|i| Band {
            enabled: mask >> (i + 1) & 1 != 0,
            kind: BandKind::Peak,
            gain_cdb: w[3 + 3 * i],
            freq_hz: w[4 + 3 * i],
            bw_hz: w[5 + 3 * i],
            order: 2,
        })
        .collect();
    Record {
        mask,
        pre_gain_cdb: Some(w[1]),
        x_hz: Some(w[2]),
        hpf_slope: w.get(30).copied(),
        hpf_hz: w.get(31).copied(),
        bands,
        tail: w.get(32..).map(<[i32]>::to_vec).unwrap_or_default(),
    }
}

/// Typed-band record (`EQX3/4/5`): mask, `n` bands, `n` types, LPF order
/// selector, HPF order selector, one unknown word.
fn typed_record(w: &[i32], n: usize) -> Record {
    let mask = mask_of(w[0]);
    let types = &w[1 + 3 * n..=4 * n];
    let order = |sel: i32| if sel == 1 { 2 } else { 1 };
    let (lp, hp) = (order(w[1 + 4 * n]), order(w[2 + 4 * n]));
    let bands = (0..n)
        .map(|i| {
            let kind = BandKind::from_code(types[i]);
            Band {
                enabled: mask >> i & 1 != 0,
                kind,
                gain_cdb: w[1 + 3 * i],
                freq_hz: w[2 + 3 * i],
                bw_hz: w[3 + 3 * i],
                order: if kind == BandKind::LowPass { lp } else { hp },
            }
        })
        .collect();
    Record {
        mask,
        pre_gain_cdb: None,
        x_hz: None,
        hpf_slope: None,
        hpf_hz: None,
        bands,
        tail: w[1 + 4 * n..].to_vec(),
    }
}

/// Decodes an `RTEQEX*` or `RTHDAEQ*` payload; `None` for other tags or
/// unknown layouts.
#[must_use]
pub fn decode(tag: &str, payload: &[u8]) -> Option<EqSection> {
    let upper = tag.to_ascii_uppercase();
    if upper.starts_with("RTHDAEQ") {
        let w = words(payload);
        return (w.len() >= 34).then(|| EqSection {
            format: Format::HdaEq,
            records: vec![eqex_record(&w)],
        });
    }
    if !upper.starts_with("RTEQEX") || payload.len() < 8 {
        return None;
    }
    let (magic, body) = payload.split_at(4);
    let declared = u32::from_le_bytes([body[0], body[1], body[2], body[3]]);
    let body = &body[4..];
    if usize::try_from(declared).ok()? != body.len() {
        return None;
    }
    let (format, rec_len, count) = match (magic, body.len()) {
        (b"EQEX", 0x200) => (Format::Eqex, 0x80, 4),
        (b"EQX3", 0x2c0) => (Format::Eqx3, 0xb0, 4),
        (b"EQX4", 0x2c0) => (Format::Eqx4, 0xb0, 4),
        (b"EQX5", 0x400) => (Format::Eqx5, 0x200, 2),
        _ => return None,
    };
    let records = body
        .chunks_exact(rec_len)
        .take(count)
        .map(|r| {
            let w = words(r);
            match format {
                Format::Eqex | Format::HdaEq => eqex_record(&w),
                Format::Eqx3 | Format::Eqx4 => typed_record(&w, 10),
                Format::Eqx5 => typed_record(&w, 31),
            }
        })
        .collect();
    Some(EqSection { format, records })
}

/// Curve features of a record, all in dB relative to the 300 Hz-3 kHz median
/// unless noted.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Features {
    /// Median of the response over 300 Hz-3 kHz (absolute dB).
    pub ref_db: f64,
    /// Absolute response at the 17.578 Hz pilot.
    pub pilot_db: f64,
    pub at_20: f64,
    pub at_60: f64,
    /// Largest boost in 40-250 Hz.
    pub bass_max: f64,
    /// Largest boost / deepest cut in 2-12 kHz.
    pub treble_max: f64,
    pub treble_min: f64,
    pub at_14k: f64,
    /// Lowest frequency (scanning down from 300 Hz) still within -3 dB.
    pub low_corner_hz: Option<f64>,
    /// Peak bands with cut >= 3 dB and Q >= 4.
    pub notches: usize,
    /// Peak bands with cut >= 3 dB, Q < 4, centre 250 Hz-4 kHz.
    pub mid_cuts: usize,
    /// Max |response| over 20 Hz-20 kHz (absolute).
    pub max_abs: f64,
    /// Highest explicit high-pass corner (HP band or `EQEX` HPF), Hz.
    pub hpf_hz: Option<i32>,
}

/// 1/12-octave grid 20 Hz-20 kHz.
fn grid() -> impl Iterator<Item = f64> {
    (0..=120).map(|i| 20.0 * (f64::from(i) / 12.0).exp2())
}

fn median(mut v: Vec<f64>) -> f64 {
    v.sort_by(f64::total_cmp);
    v.get(v.len() / 2).copied().unwrap_or(0.0)
}

impl Features {
    #[must_use]
    pub fn of(rec: &Record) -> Self {
        let secs = rec.sections(FS);
        let h = |f: f64| secs.iter().map(|s| s.db(FS, f)).sum::<f64>();
        let ref_db = median(
            grid()
                .filter(|f| (300.0..=3000.0).contains(f))
                .map(h)
                .collect(),
        );
        let rel = |f: f64| h(f) - ref_db;
        let over = |lo: f64, hi: f64| grid().filter(move |f| (lo..=hi).contains(f)).map(rel);
        let low_corner_hz = grid()
            .filter(|&f| f <= 300.0)
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .take_while(|&f| rel(f) > -3.0)
            .last();
        let cuts = rec
            .bands
            .iter()
            .filter(|b| b.active() && b.kind == BandKind::Peak && b.gain_cdb <= -300);
        let notches = cuts
            .clone()
            .filter(|b| b.q().is_some_and(|q| q >= 4.0))
            .count();
        let mid_cuts = cuts
            .filter(|b| b.q().is_none_or(|q| q < 4.0) && (250..=4000).contains(&b.freq_hz))
            .count();
        let hpf_hz = rec
            .bands
            .iter()
            .filter(|b| b.active() && b.kind == BandKind::HighPass)
            .map(|b| b.freq_hz)
            .chain(rec.hpf_sections(FS).and(rec.hpf_hz))
            .max();
        Self {
            hpf_hz,
            ref_db,
            pilot_db: h(PILOT_HZ),
            at_20: rel(20.0),
            at_60: rel(60.0),
            bass_max: over(40.0, 250.0).fold(f64::MIN, f64::max),
            treble_max: over(2000.0, 12_000.0).fold(f64::MIN, f64::max),
            treble_min: over(2000.0, 12_000.0).fold(f64::MAX, f64::min),
            at_14k: rel(14_000.0),
            low_corner_hz,
            notches,
            mid_cuts,
            max_abs: grid().map(|f| h(f).abs()).fold(0.0, f64::max),
        }
    }

    /// Category tags (see the doc's classification scheme).
    #[must_use]
    pub fn tags(&self) -> Vec<&'static str> {
        if self.max_abs < 0.5 && self.pilot_db.abs() < 0.5 {
            return vec!["flat"];
        }
        let mut t = Vec::new();
        if self.ref_db >= 3.0 {
            t.push("gain+");
        } else if self.ref_db <= -3.0 {
            t.push("gain-");
        }
        if self.at_60 <= -6.0 || self.hpf_hz.is_some_and(|f| f >= 60) {
            t.push("lowcut");
        } else if self.at_20 <= -3.0 || self.hpf_hz.is_some() {
            t.push("subsonic");
        }
        let bass = self.bass_max >= 3.0;
        let treble = self.treble_max >= 3.0;
        if bass && treble {
            t.push("loudness");
        } else if bass {
            t.push("bass+");
        } else if treble {
            t.push("treble+");
        }
        if self.mid_cuts > 0 {
            t.push("midcut");
        }
        if self.notches > 0 {
            t.push("notch");
        }
        if self.at_14k <= -6.0 {
            t.push("treble-");
        }
        if t.is_empty() {
            t.push("mild");
        }
        t
    }

    /// One primary class per curve: the first matching tag in priority order.
    #[must_use]
    pub fn primary(&self) -> &'static str {
        const ORDER: [&str; 12] = [
            "flat", "lowcut", "loudness", "bass+", "midcut", "treble+", "notch", "subsonic",
            "treble-", "gain+", "gain-", "mild",
        ];
        let tags = self.tags();
        ORDER
            .into_iter()
            .find(|o| tags.contains(o))
            .unwrap_or("mild")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn le(w: &[i32]) -> Vec<u8> {
        w.iter().flat_map(|v| v.to_le_bytes()).collect()
    }

    fn eqex_payload(rec: &[i32]) -> Vec<u8> {
        let mut r = rec.to_vec();
        r.resize(32, 0);
        let mut p = b"EQEX".to_vec();
        p.extend(0x200u32.to_le_bytes());
        for _ in 0..4 {
            p.extend(le(&r));
        }
        p
    }

    #[test]
    fn peak_has_gain_at_centre_and_unity_far_away() {
        let s = peak(FS, 1000.0, 200.0, -6.0);
        assert!((s.db(FS, 1000.0) + 6.0).abs() < 1e-9);
        assert!(s.db(FS, 50.0).abs() < 0.05);
        let s = peak(FS, 1000.0, 200.0, 6.0);
        assert!((s.db(FS, 1000.0) - 6.0).abs() < 1e-9);
    }

    #[test]
    fn shelves_and_first_order_filters() {
        let ls = low_shelf(FS, 200.0, 6.0);
        assert!((ls.db(FS, 1.0) - 6.0).abs() < 0.01);
        assert!(ls.db(FS, 20_000.0).abs() < 0.05);
        let hs = high_shelf(FS, 5000.0, -6.0);
        assert!((hs.db(FS, 23_999.0) + 6.0).abs() < 0.01);
        assert!(hs.db(FS, 20.0).abs() < 0.01);
        let hp = first_order(FS, 100.0, true);
        assert!((hp.db(FS, 100.0) + 3.0103).abs() < 0.01);
        let lp = first_order(FS, 1000.0, false);
        assert!((lp.db(FS, 1000.0) + 3.0103).abs() < 0.01);
        assert!(lp.db(FS, 10.0).abs() < 1e-3);
    }

    #[test]
    fn decodes_eqex_layout() {
        // mask: stage 0 + band 0 + band 2; HPF -40 / 120 Hz.
        let mut rec = vec![
            0b1011, 600, 300, -600, 120, 100, 0, 400, 200, -900, 1600, 60,
        ];
        rec.resize(30, 0);
        rec.extend([-40, 120]);
        let sec = decode("RTEQEX0", &eqex_payload(&rec)).unwrap();
        assert_eq!(sec.format, Format::Eqex);
        assert_eq!(sec.records.len(), 4);
        let r = &sec.records[0];
        assert_eq!((r.pre_gain_cdb, r.x_hz), (Some(600), Some(300)));
        assert_eq!((r.hpf_slope, r.hpf_hz), (Some(-40), Some(120)));
        assert!(r.bands[0].enabled && !r.bands[1].enabled && r.bands[2].enabled);
        assert_eq!(r.bands[2].freq_hz, 1600);
        assert_eq!(
            r.describe(),
            "LS+6.0@300 HP120/2 PK-6.0@120/100 PK-9.0@1600/60"
        );
        let f = Features::of(r);
        assert_eq!(f.notches, 1);
        assert!(f.tags().contains(&"lowcut"));
        assert!(f.pilot_db < -20.0);
    }

    #[test]
    fn decodes_typed_layout() {
        // EQX3 record: HP 150 (band 0, type 4, order 2), peak -11 dB at 580 Hz.
        let mut w = vec![0b11, 0, 150, 79, -1100, 580, 322];
        w.resize(31, 0);
        let mut types = vec![4, 0];
        types.resize(10, 0);
        w.extend(types);
        w.extend([0, 1, 0]);
        assert_eq!(w.len(), 44);
        let mut p = b"EQX3".to_vec();
        p.extend(0x2c0u32.to_le_bytes());
        for _ in 0..4 {
            p.extend(le(&w));
        }
        let sec = decode("RTEQEX1", &p).unwrap();
        let r = &sec.voicing()[0];
        assert_eq!(r.bands[0].kind, BandKind::HighPass);
        assert_eq!(r.bands[0].order, 2);
        assert_eq!(r.describe(), "HP150/2 PK-11.0@580/322");
        let hp: f64 = r.bands[0]
            .sections(FS)
            .iter()
            .map(|s| s.db(FS, 150.0))
            .sum();
        assert!((hp + 6.02).abs() < 0.01);
        assert_eq!(sec.second_stage().len(), 2);
    }

    #[test]
    fn rejects_unknown_payloads() {
        assert!(decode("RTEQEX0", b"EQX9\0\0\0\0").is_none());
        assert!(decode("RTKAMPI", &[0; 16]).is_none());
        let mut p = eqex_payload(&[]);
        p.truncate(100);
        assert!(decode("RTEQEX0", &p).is_none());
    }

    #[test]
    fn flat_record_classifies_flat() {
        let sec = decode("RTEQEX0", &eqex_payload(&[0, 0, 100])).unwrap();
        assert!(!sec.records[0].active());
        assert_eq!(Features::of(&sec.records[0]).primary(), "flat");
    }
}
