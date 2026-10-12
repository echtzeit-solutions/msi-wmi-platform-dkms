use crate::{DcrEstimator, Error, SpkParams, encode_rsa, gate};

/// Outcome of a calibration session.
#[derive(Debug, Clone, PartialEq)]
pub struct CalibrationResult {
    /// Gated R per speaker in ohms, `None` if missing or out of gate.
    pub per_speaker: Vec<Option<f64>>,
    /// `floor(2^24/R)` per speaker, 0 where rejected.
    pub rsa: Vec<u32>,
}

/// Feeds blocks for a fixed duration, then yields the gated, encoded result.
#[derive(Debug, Clone)]
pub struct CalibrationSession {
    est: Vec<DcrEstimator>,
    nominal: f64,
    needed: usize,
    fed: usize,
}

impl CalibrationSession {
    /// Start a session of `duration_s` seconds (spec default 3 s) for `n_spk` speakers.
    ///
    /// # Errors
    /// Propagates [`Error`] from the estimator and rejects `n_spk == 0`.
    pub fn new(params: &SpkParams, fs: u32, n_spk: usize, duration_s: f64) -> Result<Self, Error> {
        if n_spk == 0 {
            return Err(Error::Speakers(n_spk));
        }
        let est = (0..n_spk)
            .map(|_| DcrEstimator::new(params, fs))
            .collect::<Result<_, _>>()?;
        Ok(Self {
            est,
            nominal: params.nominal_ohm,
            needed: (duration_s * f64::from(fs)) as usize,
            fed: 0,
        })
    }

    /// Default 3 s session.
    ///
    /// # Errors
    /// See [`Self::new`].
    pub fn with_default_duration(params: &SpkParams, fs: u32, n_spk: usize) -> Result<Self, Error> {
        Self::new(params, fs, n_spk, 3.0)
    }

    /// Push per-speaker blocks (as from [`crate::Demux`]). Ignored once complete.
    pub fn push_block(&mut self, v: &[Vec<f32>], i: &[Vec<f32>]) {
        if self.is_complete() {
            return;
        }
        let mut len = 0;
        for (e, (vs, is)) in self.est.iter_mut().zip(v.iter().zip(i)) {
            e.push_block(vs, is);
            len = vs.len().min(is.len());
        }
        self.fed += len;
    }

    /// True once the configured duration has been fed.
    #[must_use]
    pub const fn is_complete(&self) -> bool {
        self.fed >= self.needed
    }

    /// Gate and encode the current estimates.
    #[must_use]
    pub fn finish(&self) -> CalibrationResult {
        let per_speaker: Vec<Option<f64>> = self
            .est
            .iter()
            .map(|e| e.estimate().and_then(|r| gate(r, self.nominal)))
            .collect();
        let rsa = per_speaker
            .iter()
            .map(|r| r.map_or(0, encode_rsa))
            .collect();
        CalibrationResult { per_speaker, rsa }
    }
}
