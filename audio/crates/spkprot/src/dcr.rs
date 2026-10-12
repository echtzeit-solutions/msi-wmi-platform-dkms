use crate::{Biquad, Error, SpkParams};

/// One signal chain: two band-pass sections, rectifier, trapezoidal one-pole low-pass.
#[derive(Debug, Clone)]
struct Chain {
    bp: [Biquad; 2],
    alpha: f64,
    prev_x: f64,
    y: f64,
}

impl Chain {
    fn new(f0: f64, fs: f64, shift: i32) -> Self {
        Self {
            bp: [Biquad::band_pass(f0, fs), Biquad::band_pass(f0, fs)],
            alpha: 2f64.powi(-shift),
            prev_x: 0.0,
            y: 0.0,
        }
    }

    fn process(&mut self, x: f64) -> f64 {
        let mid = self.bp[0].process(x);
        let x = self.bp[1].process(mid).abs();
        self.y = self.alpha / 2.0 * (x + self.prev_x) + (1.0 - self.alpha) * self.y;
        self.prev_x = x;
        self.y
    }
}

const SLOT: usize = 12;

/// Per-speaker DC-resistance estimator (`SPKPROT-R0.md` section 2).
///
/// Inputs are volts and amps; output is ohms. The ratio is refreshed every
/// `((fs/100)*14/32) * 12` samples (52.5 ms at 48 kHz) from the 12 most recent envelope samples.
#[derive(Debug, Clone)]
pub struct DcrEstimator {
    v: Chain,
    i: Chain,
    ring: [(f64, f64); SLOT],
    pos: usize,
    since_update: usize,
    period: usize,
    seen: usize,
    warmup: usize,
    value: f64,
    valid: bool,
    hold: bool,
}

impl DcrEstimator {
    /// Create an estimator for `fs` of 48000, 24000 or 12000 Hz.
    ///
    /// # Errors
    /// [`Error::SampleRate`] for any other rate.
    pub fn new(params: &SpkParams, fs: u32) -> Result<Self, Error> {
        let rate_shift = match fs {
            48_000 => 0,
            24_000 => 1,
            12_000 => 2,
            _ => return Err(Error::SampleRate(fs)),
        };
        let base: i32 = if params.algo_mode < 50 {
            13
        } else {
            i32::try_from(params.algo_mode.saturating_sub(46).min(23)).unwrap_or(23)
        };
        let shift = base - rate_shift;
        let f0 = params.dcr_freq_hz();
        let fsf = f64::from(fs);
        let blocks = (fs / 100 * 14) / 32;
        Ok(Self {
            v: Chain::new(f0, fsf, shift),
            i: Chain::new(f0, fsf, shift),
            ring: [(0.0, 0.0); SLOT],
            pos: 0,
            since_update: 0,
            period: blocks as usize * SLOT,
            seen: 0,
            warmup: (params.warmup_s * fsf) as usize,
            value: params.nominal_ohm,
            valid: false,
            hold: false,
        })
    }

    /// Freeze or resume the estimator (`SpkRuntimeCfg.hold`).
    pub const fn set_hold(&mut self, hold: bool) {
        self.hold = hold;
    }

    /// Feed matching blocks of volts and amps. Extra samples of the longer slice are ignored.
    pub fn push_block(&mut self, v: &[f32], i: &[f32]) {
        if self.hold {
            return;
        }
        for (&vs, &is) in v.iter().zip(i) {
            let ve = self.v.process(f64::from(vs));
            let ie = self.i.process(f64::from(is));
            self.ring[self.pos] = (ve, ie);
            self.pos = (self.pos + 1) % SLOT;
            self.seen += 1;
            self.since_update += 1;
            if self.since_update >= self.period {
                self.since_update = 0;
                self.value =
                    self.ring.iter().map(|&(a, b)| a / (b + 1e-10)).sum::<f64>() / SLOT as f64;
                self.valid = self.seen >= self.warmup;
            }
        }
    }

    /// Latest ratio in ohms, or `None` until the warm-up has elapsed and an update happened.
    #[must_use]
    pub const fn estimate(&self) -> Option<f64> {
        if self.valid { Some(self.value) } else { None }
    }
}
