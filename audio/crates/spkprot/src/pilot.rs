use crate::PILOT_HZ;
use std::f64::consts::TAU;

/// Pilot configuration.
#[derive(Debug, Clone, PartialEq)]
pub struct PilotConfig {
    /// Sample rate of the playback stream.
    pub fs: u32,
    /// Level in dBFS (peak).
    pub level_dbfs: f64,
    /// Fade-in and fade-out length in milliseconds.
    pub fade_ms: f64,
    /// Total duration in seconds, including both fades.
    pub duration_s: f64,
}

impl PilotConfig {
    /// 48 kHz, -30 dBFS, 50 ms fades, given duration.
    #[must_use]
    pub const fn new(duration_s: f64) -> Self {
        Self {
            fs: 48_000,
            level_dbfs: -30.0,
            fade_ms: 50.0,
            duration_s,
        }
    }
}

/// 17.578125 Hz sine generator producing interleaved stereo f32 with raised-cosine fades.
///
/// Phase is continuous (the Windows generator wraps at `round(fs/f)` samples, which is a tiny
/// phase step; we do not copy that).
#[derive(Debug, Clone)]
pub struct Pilot {
    cfg: PilotConfig,
    n: u64,
    total: u64,
    fade: u64,
    amp: f64,
}

impl Pilot {
    /// Create a generator.
    #[must_use]
    pub fn new(cfg: PilotConfig) -> Self {
        let fs = f64::from(cfg.fs);
        let total = (cfg.duration_s * fs) as u64;
        let fade = ((cfg.fade_ms * 1e-3 * fs) as u64).min(total / 2);
        let amp = 10f64.powf(cfg.level_dbfs / 20.0);
        Self {
            cfg,
            n: 0,
            total,
            fade,
            amp,
        }
    }

    /// True once the whole burst has been produced.
    #[must_use]
    pub const fn is_done(&self) -> bool {
        self.n >= self.total
    }

    /// Fill `out` (interleaved L,R) with the next frames; remaining space is zeroed.
    /// Returns the number of frames of tone written.
    pub fn fill(&mut self, out: &mut [f32]) -> usize {
        let mut written = 0;
        for frame in out.chunks_exact_mut(2) {
            let s = if self.is_done() {
                0.0
            } else {
                written += 1;
                let t = self.n as f64 / f64::from(self.cfg.fs);
                let env = self.envelope();
                self.n += 1;
                (self.amp * env * (TAU * PILOT_HZ * t).sin()) as f32
            };
            frame[0] = s;
            frame[1] = s;
        }
        written
    }

    fn envelope(&self) -> f64 {
        let ramp = |k: u64| 0.5 - 0.5 * (std::f64::consts::PI * k as f64 / self.fade as f64).cos();
        if self.fade == 0 {
            1.0
        } else if self.n < self.fade {
            ramp(self.n)
        } else if self.n >= self.total - self.fade {
            ramp(self.total - self.n)
        } else {
            1.0
        }
    }

    /// Render the whole burst.
    #[must_use]
    pub fn render(mut self) -> Vec<f32> {
        let mut v = vec![0.0; 2 * self.total as usize];
        self.fill(&mut v);
        v
    }
}
