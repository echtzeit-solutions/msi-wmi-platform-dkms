/// Direct-form-II biquad with f64 state, `y = b*x - a*y` convention (a0 = 1).
#[derive(Debug, Clone, PartialEq)]
pub struct Biquad {
    b: [f64; 3],
    a: [f64; 2],
    w: [f64; 2],
}

impl Biquad {
    /// Build from explicit coefficients (`b0 b1 b2`, `a1 a2`).
    #[must_use]
    pub const fn new(b: [f64; 3], a: [f64; 2]) -> Self {
        Self { b, a, w: [0.0; 2] }
    }

    /// Band-pass per the spec: Q = f0/2 (2 Hz bandwidth), K = tan(pi f0/fs),
    /// `d = 1 + K/Q + K^2`, `b0 = (K/Q)/d`, `b1 = 0`, `b2 = -b0`,
    /// `a1 = 2(K^2-1)/d`, `a2 = (1 - K/Q + K^2)/d`.
    #[must_use]
    pub fn band_pass(f0: f64, fs: f64) -> Self {
        let q = f0 / 2.0;
        let k = (std::f64::consts::PI * f0 / fs).tan();
        let d = 1.0 + k / q + k * k;
        let b0 = (k / q) / d;
        Self::new(
            [b0, 0.0, -b0],
            [2.0 * (k * k - 1.0) / d, (1.0 - k / q + k * k) / d],
        )
    }

    /// Process one sample.
    pub fn process(&mut self, x: f64) -> f64 {
        let w0 = x - self.a[0] * self.w[0] - self.a[1] * self.w[1];
        let y = self.b[0] * w0 + self.b[1] * self.w[0] + self.b[2] * self.w[1];
        self.w[1] = self.w[0];
        self.w[0] = w0;
        y
    }

    /// Clear the state.
    pub const fn reset(&mut self) {
        self.w = [0.0; 2];
    }
}
