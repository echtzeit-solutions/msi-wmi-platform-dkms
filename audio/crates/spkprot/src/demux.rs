use crate::{Error, SpkParams};

/// Logical signal carried by a capture channel.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Signal {
    /// Current sense of speaker n.
    I(usize),
    /// Voltage sense of speaker n.
    V(usize),
}

/// Capture frame layout. Data-driven so it can be corrected after a hardware capture.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FrameLayout {
    /// Model 0x3369: logical order `[I0..In, V0..Vn]`, rotated by the tag `r` in bits 8..10 of
    /// the first sample: logical channel L sits at frame position `(L - r) mod 2n`.
    Tagged,
    /// Fixed order: `channels[p]` says what frame position `p` carries.
    Fixed(Vec<Signal>),
}

/// Result of demuxing: per speaker volts and amps.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Feedback {
    /// Volts, indexed by speaker.
    pub v: Vec<Vec<f32>>,
    /// Amps, indexed by speaker.
    pub i: Vec<Vec<f32>>,
}

/// Interleaved V/I frame demultiplexer.
#[derive(Debug, Clone)]
pub struct Demux {
    layout: FrameLayout,
    n_spk: usize,
    v_scale: f64,
    i_scale: f64,
    last_r: usize,
}

impl Demux {
    /// Create a demuxer for `n_spk` speakers (frames have `2*n_spk` channels).
    ///
    /// # Errors
    /// [`Error::Speakers`] if `n_spk` is not 1..=4 or a fixed layout does not cover all signals.
    pub fn new(layout: FrameLayout, n_spk: usize, params: &SpkParams) -> Result<Self, Error> {
        if !(1..=4).contains(&n_spk) {
            return Err(Error::Speakers(n_spk));
        }
        if let FrameLayout::Fixed(c) = &layout {
            let ok = c.len() == 2 * n_spk
                && (0..n_spk).all(|s| c.contains(&Signal::I(s)) && c.contains(&Signal::V(s)));
            if !ok {
                return Err(Error::Speakers(n_spk));
            }
        }
        Ok(Self {
            layout,
            n_spk,
            v_scale: params.v_full_scale(),
            i_scale: params.i_full_scale(),
            last_r: 0,
        })
    }

    /// Channels per frame.
    #[must_use]
    pub const fn channels(&self) -> usize {
        2 * self.n_spk
    }

    /// Rotation used for the most recent block.
    #[must_use]
    pub const fn rotation(&self) -> usize {
        self.last_r
    }

    /// Demux 24-in-32 (left-justified) samples. Trailing partial frames are ignored.
    pub fn demux_i32(&mut self, samples: &[i32]) -> Feedback {
        let nch = self.channels();
        let frames = samples.len() / nch;
        if frames >= 3 {
            let r = ((samples[0] >> 8) & 7) as usize;
            self.last_r = if r >= nch { 0 } else { r };
        }
        self.split(frames, |idx| f64::from(samples[idx]) / 2_147_483_648.0)
    }

    /// Demux float samples. The tag is recovered as `floor(x * 2^31)` (needs a 24-bit-clean
    /// source; f32 cannot carry the low bits, so for f32 captures prefer a [`FrameLayout::Fixed`]).
    pub fn demux_f32(&mut self, samples: &[f32]) -> Feedback {
        let nch = self.channels();
        let frames = samples.len() / nch;
        if frames >= 3 {
            let w = (f64::from(samples[0]) * 2_147_483_648.0)
                .floor()
                .clamp(-2_147_483_648.0, 2_147_483_647.0) as i32;
            let r = ((w >> 8) & 7) as usize;
            self.last_r = if r >= nch { 0 } else { r };
        }
        self.split(frames, |idx| f64::from(samples[idx]))
    }

    fn position(&self, sig: Signal) -> usize {
        let nch = self.channels();
        match &self.layout {
            FrameLayout::Tagged => {
                let logical = match sig {
                    Signal::I(s) => s,
                    Signal::V(s) => self.n_spk + s,
                };
                (logical + nch - self.last_r) % nch
            }
            FrameLayout::Fixed(c) => c.iter().position(|&x| x == sig).unwrap_or(0),
        }
    }

    fn split(&self, frames: usize, get: impl Fn(usize) -> f64) -> Feedback {
        let nch = self.channels();
        let mut out = Feedback {
            v: vec![Vec::with_capacity(frames); self.n_spk],
            i: vec![Vec::with_capacity(frames); self.n_spk],
        };
        for s in 0..self.n_spk {
            let (pv, pi) = (self.position(Signal::V(s)), self.position(Signal::I(s)));
            for f in 0..frames {
                out.v[s].push((get(f * nch + pv) * self.v_scale) as f32);
                out.i[s].push((get(f * nch + pi) * self.i_scale) as f32);
            }
        }
        out
    }
}
