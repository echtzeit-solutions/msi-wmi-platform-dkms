//! Synthetic speaker (R + L) driven by pilot, noise and multitone.
#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_possible_wrap,
    clippy::cast_precision_loss,
    clippy::suboptimal_flops,
    clippy::float_cmp,
    clippy::unwrap_used,
    clippy::many_single_char_names,
    reason = "synthetic test signals"
)]
use spkprot::{
    CalibrationSession, Demux, FrameLayout, Pilot, PilotConfig, Signal, SpkParams, decode_rsa,
    encode_rsa, gate, temperature_from_r,
};
use std::f64::consts::TAU;

struct Lcg(u64);
impl Lcg {
    fn next(&mut self) -> f64 {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        ((self.0 >> 11) as f64 / (1u64 << 53) as f64) * 2.0 - 1.0
    }
}

/// Returns (volts, amps) for drive `v` through R + L (exact first-order discretisation).
fn speaker(v: &[f64], r: f64, l: f64, fs: f64) -> (Vec<f32>, Vec<f32>) {
    let a = (-r / l / fs).exp();
    let mut i = 0.0;
    let mut vo = Vec::new();
    let mut io = Vec::new();
    for &x in v {
        i = a * i + (1.0 - a) / r * x;
        vo.push(x as f32);
        io.push(i as f32);
    }
    (vo, io)
}

fn pilot(fs: u32, secs: f64) -> Vec<f64> {
    let p = Pilot::new(PilotConfig {
        fs,
        level_dbfs: -30.0,
        fade_ms: 50.0,
        duration_s: secs,
    })
    .render();
    p.chunks(2).map(|f| f64::from(f[0]) * 5.0).collect()
}

fn noise(fs: f64, secs: f64) -> Vec<f64> {
    let mut g = Lcg(7);
    let mut brown = 0.0;
    (0..(fs * secs) as usize)
        .map(|_| {
            let w = g.next();
            brown = 0.995 * brown + 0.05 * w;
            0.7 * brown + 0.3 * w
        })
        .collect()
}

fn multitone(fs: f64, secs: f64) -> Vec<f64> {
    let tones = [
        (55.0, 1.0),
        (110.0, 0.8),
        (440.0, 0.6),
        (1000.0, 0.4),
        (17.2, 0.1),
        (18.1, 0.1),
        (2500.0, 0.2),
    ];
    (0..(fs * secs) as usize)
        .map(|n| {
            tones
                .iter()
                .map(|&(f, a)| a * (TAU * f * n as f64 / fs).sin())
                .sum::<f64>()
                * 0.5
        })
        .collect()
}

fn run(fs: u32, drive: &[f64], r: f64) -> Option<f64> {
    let (v, i) = speaker(drive, r, 50e-6, f64::from(fs));
    let mut s = CalibrationSession::with_default_duration(&SpkParams::default(), fs, 1).unwrap();
    for (vc, ic) in v.chunks(480).zip(i.chunks(480)) {
        s.push_block(&[vc.to_vec()], &[ic.to_vec()]);
    }
    assert!(s.is_complete());
    s.finish().per_speaker[0]
}

#[test]
fn estimates_within_one_percent() {
    for fs in [48_000_u32, 24_000, 12_000] {
        let f = f64::from(fs);
        for r in [4.56, 4.33] {
            for (name, d) in [
                ("pilot", pilot(fs, 3.0)),
                ("noise", noise(f, 3.0)),
                ("multi", multitone(f, 3.0)),
            ] {
                let e = run(fs, &d, r).unwrap();
                let err = (e / r - 1.0).abs() * 100.0;
                eprintln!("fs={fs} R={r} {name}: {e:.4} ({err:.3}%)");
                assert!(err < 1.0, "fs={fs} r={r} {name}: {e}");
            }
        }
    }
}

#[test]
fn gate_rejects() {
    assert!(gate(1.0, 4.0).is_none());
    assert!(gate(10.0, 4.0).is_none());
    assert!(gate(f64::NAN, 4.0).is_none());
    assert!(gate(4.5, 4.0).is_some());
    assert_eq!(run(48_000, &pilot(48_000, 3.0), 1.0), None);
    let (v, i) = speaker(&pilot(48_000, 3.0), 10.0, 50e-6, 48_000.0);
    let mut s =
        CalibrationSession::with_default_duration(&SpkParams::default(), 48_000, 1).unwrap();
    s.push_block(&[v], &[i]);
    let res = s.finish();
    assert_eq!(res.per_speaker, vec![None]);
    assert_eq!(res.rsa, vec![0]);
}

#[test]
fn rsa_round_trip() {
    assert!((decode_rsa(0x0038_275e) - 4.559).abs() < 2e-3);
    assert!((decode_rsa(0x003b_1420) - 4.333).abs() < 2e-3);
    for v in [0x0038_275e_u32, 0x003b_1420] {
        assert_eq!(encode_rsa(decode_rsa(v)), v);
    }
    assert_eq!(decode_rsa(0), 0.0);
    let p = SpkParams::default();
    assert!((temperature_from_r(4.56, 4.56, &p) - 25.0).abs() < 1e-12);
    assert!((temperature_from_r(4.56 * 1.0358, 4.56, &p) - 35.0).abs() < 1e-9);
}

fn tagged(r: i32, ch: [i32; 4]) -> Vec<i32> {
    // logical channels [I0, I1, V0, V1]; frame position p holds logical (p + r) % 4
    let mut out = Vec::new();
    for f in 0..4 {
        for p in 0..4 {
            let mut x = ch[(p + r as usize) % 4] + f;
            x = (x << 8) & !0x7ff;
            if f == 0 && p == 0 {
                x |= r << 8;
            }
            out.push(x);
        }
    }
    out
}

#[test]
fn demux_tag_rotation() {
    let p = SpkParams::default();
    let ch = [1000, 2000, 3000, 4000];
    for r in 0..4 {
        let mut d = Demux::new(FrameLayout::Tagged, 2, &p).unwrap();
        let fb = d.demux_i32(&tagged(r, ch));
        assert_eq!(d.rotation(), r as usize);
        let scale = |x: i32, fsv: f64| (f64::from(x << 8) / 2_147_483_648.0 * fsv) as f32;
        for (s, (i_raw, v_raw)) in [(ch[0], ch[2]), (ch[1], ch[3])].into_iter().enumerate() {
            let tol = 1e-3;
            assert!(
                (fb.i[s][1] - scale(i_raw + 1, p.i_full_scale())).abs() < tol,
                "r={r} s={s}"
            );
            assert!(
                (fb.v[s][1] - scale(v_raw + 1, p.v_full_scale())).abs() < tol,
                "r={r} s={s}"
            );
        }
    }
    // tag >= 2*nSpk resets to 0 for 2 speakers (r=4..7)
    let mut d = Demux::new(FrameLayout::Tagged, 2, &p).unwrap();
    let mut x = tagged(0, ch);
    x[0] |= 5 << 8;
    d.demux_i32(&x);
    assert_eq!(d.rotation(), 0);
}

#[test]
fn demux_fixed_and_f32() {
    let p = SpkParams::default();
    let lay = FrameLayout::Fixed(vec![Signal::V(0), Signal::I(0)]);
    let mut d = Demux::new(lay, 1, &p).unwrap();
    let fb = d.demux_f32(&[0.5, 0.25, 0.5, 0.25, 0.5, 0.25]);
    assert!((f64::from(fb.v[0][0]) - 0.5 * p.v_full_scale()).abs() < 1e-5);
    assert!((f64::from(fb.i[0][0]) - 0.25 * p.i_full_scale()).abs() < 1e-5);
    assert!(Demux::new(FrameLayout::Fixed(vec![Signal::V(0)]), 1, &p).is_err());
}

#[test]
fn pilot_fade_has_no_steps() {
    let out = Pilot::new(PilotConfig::new(1.0)).render();
    assert_eq!(out.len(), 96_000);
    let peak = 10f32.powf(-30.0 / 20.0);
    let mut max_step = 0.0_f32;
    for w in out.chunks(2).collect::<Vec<_>>().windows(2) {
        max_step = max_step.max((w[1][0] - w[0][0]).abs());
        assert!((w[0][0] - w[0][1]).abs() < f32::EPSILON);
    }
    assert!(max_step < peak * 0.01, "step {max_step}");
    assert!(out[0].abs() < 1e-6 && out[out.len() - 1].abs() < 1e-3);
    assert!(out.iter().fold(0.0_f32, |a, &x| a.max(x.abs())) <= peak * 1.0001);
}
