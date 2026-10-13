//! The RT1316 V/I sense stream as captured from codec ADC 0x07 (pin 0x18 -> selector 0x24 ->
//! ADC 0x07, format 0x0031: 48 kHz, 24 valid bits in S32, 2 channels).
//!
//! Measured on MS-16V5 (VI-SENSE §10): each sample carries a tag in bits 9:8 (the two LSBs of the
//! 24-bit word). Channel 0 alternates tag 0 / tag 2 frame by frame, channel 1 tag 1 / tag 3, so
//! one group of four tagged slots spans two 48 kHz frames and every signal runs at 24 kHz. The
//! order `[I0, I1, V0, V1]` is the vendor APO's map for model 0x3369 (`SEP_MapFeedbackChannels`,
//! decompiled) and agrees with the measured impedance (only this assignment gives ~5 ohm).
//! Data flows only while `rt1316::IV_TX_CTRL` bit 4 is set and the amplifier plays.

use crate::Sources;
use crate::s::{M, X};

/// What a tagged sample carries.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum ViTag {
    CurrentLeft = 0,
    CurrentRight = 1,
    VoltageLeft = 2,
    VoltageRight = 3,
}

impl ViTag {
    /// Evidence for the tag assignment.
    pub const SOURCES: Sources = M.with(X);

    /// The tag of a raw S32 sample.
    #[must_use]
    pub const fn of(sample: i32) -> Self {
        match (sample >> 8) & 3 {
            0 => Self::CurrentLeft,
            1 => Self::CurrentRight,
            2 => Self::VoltageLeft,
            _ => Self::VoltageRight,
        }
    }

    /// Whether this is a voltage sample.
    #[must_use]
    pub const fn is_voltage(self) -> bool {
        matches!(self, Self::VoltageLeft | Self::VoltageRight)
    }

    /// Speaker index (0 = left, 1 = right).
    #[must_use]
    pub const fn speaker(self) -> usize {
        (self as usize) & 1
    }
}

/// Splits a raw S32 sample into its tag and the signed 22-bit payload above it.
#[must_use]
pub const fn decode(sample: i32) -> (ViTag, i32) {
    (ViTag::of(sample), sample >> 10)
}

/// Full-scale gains of the sense paths (vendor tuning `SpkProtParam` +0x5c / +0x60, used by the
/// APO). Physical value = payload / 2^21 * 10^(dB/20).
pub const V_SENSE_GAIN_DB: f32 = 23.6;
pub const I_SENSE_GAIN_DB: f32 = 19.4;

/// Ratio of the full scales (15.14 V / 9.33 A): R = `VI_RATIO_SCALE` * |V| / |I| on raw payloads.
#[must_use]
pub fn vi_ratio_scale() -> f32 {
    10f32.powf((V_SENSE_GAIN_DB - I_SENSE_GAIN_DB) / 20.0)
}

/// Frames per tag group (a 4-slot group spans two stereo frames).
pub const FRAMES_PER_GROUP: usize = 2;
/// Capture sample rate and the resulting per-signal rate.
pub const CAPTURE_RATE: u32 = 48_000;
pub const SIGNAL_RATE: u32 = 24_000;
const _: () = assert!(SIGNAL_RATE as usize * FRAMES_PER_GROUP == CAPTURE_RATE as usize);
/// HDA stream format of ADC 0x07: PCM, 48 kHz base, x1, /1, 24 bits, 2 channels.
pub const STREAM_FORMAT: u16 = 0x0031;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decode_tags() {
        // ch0 samples from vi-sweep2: 0x0001f0 (tag 0), 0x00043a (tag 2), shifted into S32.
        assert_eq!(decode(0x0001_f000).0, ViTag::CurrentLeft);
        assert_eq!(decode(0x0004_3a00).0, ViTag::VoltageLeft);
        assert_eq!(decode(0x0000_d100).0, ViTag::CurrentRight);
        assert_eq!(decode(0x0004_2300).0, ViTag::VoltageRight);
        assert_eq!(decode(-1024).1, -1);
        assert!(ViTag::VoltageRight.is_voltage());
        assert_eq!(ViTag::VoltageRight.speaker(), 1);
    }

    #[test]
    fn ratio_scale() {
        assert!((vi_ratio_scale() - 1.622).abs() < 1e-3);
    }
}
