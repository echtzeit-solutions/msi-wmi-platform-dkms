/// Pilot / DCR centre frequency in Hz (`SPKPROT-R0.md` section 2).
pub const PILOT_HZ: f64 = 17.578_125;

/// RTSPKPT-derived parameters (`SpkProtParam`), defaults are the MS-16V5 (`MSI_131E`) values.
#[derive(Debug, Clone, PartialEq)]
pub struct SpkParams {
    /// Nominal voice-coil resistance in ohms (+0x40). Basis of the gate.
    pub nominal_ohm: f64,
    /// V-sense gain in dB (+0x5c); 23.6 dB is 15.14 V full scale.
    pub v_gain_db: f64,
    /// I-sense gain in dB (+0x60); 19.4 dB is 9.33 A full scale.
    pub i_gain_db: f64,
    /// Voice-coil temperature coefficient per degree C (+0x84).
    pub alpha: f64,
    /// Reference temperature in degrees C (+0x8c).
    pub t_ref_c: f64,
    /// Model id (+0x0c); 0x2789/0x278a select a 46.875 Hz band.
    pub model_id: u32,
    /// Algorithm mode (+0x10); sets the low-pass shift.
    pub algo_mode: u32,
    /// Seconds of data before [`crate::DcrEstimator::estimate`] returns a value.
    pub warmup_s: f64,
}

impl Default for SpkParams {
    fn default() -> Self {
        Self {
            nominal_ohm: 4.0,
            v_gain_db: 23.6,
            i_gain_db: 19.4,
            alpha: 0.00358,
            t_ref_c: 25.0,
            model_id: 0x3369,
            algo_mode: 4,
            warmup_s: 1.0,
        }
    }
}

impl SpkParams {
    /// Volts at digital full scale.
    #[must_use]
    pub fn v_full_scale(&self) -> f64 {
        10f64.powf(self.v_gain_db / 20.0)
    }

    /// Amps at digital full scale.
    #[must_use]
    pub fn i_full_scale(&self) -> f64 {
        10f64.powf(self.i_gain_db / 20.0)
    }

    /// Band-pass centre frequency for this model.
    #[must_use]
    pub const fn dcr_freq_hz(&self) -> f64 {
        if self.model_id == 0x2789 || self.model_id == 0x278a {
            46.875
        } else {
            crate::PILOT_HZ
        }
    }
}
