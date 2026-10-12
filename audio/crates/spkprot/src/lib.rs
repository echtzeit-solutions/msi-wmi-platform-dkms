//! Pure DSP for the Realtek speaker-protection DC-resistance (R0) measurement.
//!
//! Clean-room implementation of `audio/SPKPROT-R0.md` (estimator, gate, RSA encoding, channel
//! tag rotation) and the capture layout assumptions of `audio/VI-SENSE.md`. No I/O, no hardware.
//!
//! Units: the estimator consumes physical volts and amps (see [`Demux`], which applies the
//! `vSenseGainDb` / `iSenseGainDb` full-scale factors), so its output is directly in ohms.
#![allow(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "sample counts and rates are small; float/int conversions are intentional DSP arithmetic"
)]
#![allow(
    clippy::suboptimal_flops,
    reason = "formulas are written exactly as in SPKPROT-R0.md for auditability"
)]

mod biquad;
mod calib;
mod dcr;
mod demux;
mod params;
mod pilot;
mod rsa;

pub use biquad::Biquad;
pub use calib::{CalibrationResult, CalibrationSession};
pub use dcr::DcrEstimator;
pub use demux::{Demux, Feedback, FrameLayout, Signal};
pub use params::{PILOT_HZ, SpkParams};
pub use pilot::{Pilot, PilotConfig};
pub use rsa::{decode_rsa, encode_rsa, gate, temperature_from_r};

/// Errors from configuring the DSP blocks.
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum Error {
    /// The DCR estimator only supports 48000, 24000 and 12000 Hz.
    #[error("unsupported sample rate {0} Hz (DCR accepts 48000, 24000, 12000)")]
    SampleRate(u32),
    /// Speaker count must be 1..=4 and match the layout.
    #[error("invalid speaker count {0}")]
    Speakers(usize),
}
