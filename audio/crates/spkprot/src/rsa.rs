use crate::SpkParams;

/// Gate: accept `r` only inside `[0.6, 1.4] * nominal`.
#[must_use]
pub fn gate(r: f64, nominal_ohm: f64) -> Option<f64> {
    (r.is_finite() && r >= 0.6 * nominal_ohm && r <= 1.4 * nominal_ohm).then_some(r)
}

/// `floor(2^24 / ohm)` (with a 1e-12 relative nudge so decode-then-encode round-trips); 0 for non-positive or non-finite input.
#[must_use]
pub fn encode_rsa(ohm: f64) -> u32 {
    if !(ohm.is_finite() && ohm > 0.0) {
        return 0;
    }
    (16_777_216.0 / ohm * (1.0 + 1e-12))
        .floor()
        .min(f64::from(u32::MAX)) as u32
}

/// Inverse of [`encode_rsa`]; 0 decodes to 0.0 (not calibrated).
#[must_use]
pub fn decode_rsa(v: u32) -> f64 {
    if v == 0 {
        0.0
    } else {
        16_777_216.0 / f64::from(v)
    }
}

/// `T = Tref + (R/R0 - 1) / alpha`.
#[must_use]
pub fn temperature_from_r(r: f64, r0: f64, p: &SpkParams) -> f64 {
    p.t_ref_c + (r / r0 - 1.0) / p.alpha
}
