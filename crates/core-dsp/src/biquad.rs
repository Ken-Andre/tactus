use std::f32::consts::PI;

use crate::sanitize;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BiquadKind {
    LowPass,
    HighPass,
    Peaking,
    LowShelf,
    HighShelf,
    Notch,
}

#[derive(Debug, Clone, Copy)]
pub struct Biquad {
    b0: f32,
    b1: f32,
    b2: f32,
    a1: f32,
    a2: f32,
    z1: f32,
    z2: f32,
}

impl Default for Biquad {
    fn default() -> Self {
        Self::identity()
    }
}

impl Biquad {
    pub const fn identity() -> Self {
        Self {
            b0: 1.0,
            b1: 0.0,
            b2: 0.0,
            a1: 0.0,
            a2: 0.0,
            z1: 0.0,
            z2: 0.0,
        }
    }

    pub fn reset(&mut self) {
        self.z1 = 0.0;
        self.z2 = 0.0;
    }

    pub fn set_params(
        &mut self,
        kind: BiquadKind,
        sample_rate: f32,
        freq_hz: f32,
        q: f32,
        gain_db: f32,
    ) {
        let sr = sample_rate.max(8_000.0);
        let fc = freq_hz.clamp(10.0, sr * 0.48);
        let q = q.clamp(0.1, 24.0);
        let w0 = 2.0 * PI * fc / sr;
        let cos_w0 = w0.cos();
        let sin_w0 = w0.sin();
        let alpha = sin_w0 / (2.0 * q);
        let a = 10.0_f32.powf(gain_db.clamp(-24.0, 24.0) / 40.0);

        let (b0, b1, b2, a0, a1, a2) = match kind {
            BiquadKind::LowPass => {
                let c = (1.0 - cos_w0) * 0.5;
                (c, 1.0 - cos_w0, c, 1.0 + alpha, -2.0 * cos_w0, 1.0 - alpha)
            }
            BiquadKind::HighPass => {
                let c = (1.0 + cos_w0) * 0.5;
                (c, -(1.0 + cos_w0), c, 1.0 + alpha, -2.0 * cos_w0, 1.0 - alpha)
            }
            BiquadKind::Peaking => (
                1.0 + alpha * a,
                -2.0 * cos_w0,
                1.0 - alpha * a,
                1.0 + alpha / a,
                -2.0 * cos_w0,
                1.0 - alpha / a,
            ),
            BiquadKind::LowShelf => {
                let sq = 2.0 * a.sqrt() * alpha;
                (
                    a * ((a + 1.0) - (a - 1.0) * cos_w0 + sq),
                    2.0 * a * ((a - 1.0) - (a + 1.0) * cos_w0),
                    a * ((a + 1.0) - (a - 1.0) * cos_w0 - sq),
                    (a + 1.0) + (a - 1.0) * cos_w0 + sq,
                    -2.0 * ((a - 1.0) + (a + 1.0) * cos_w0),
                    (a + 1.0) + (a - 1.0) * cos_w0 - sq,
                )
            }
            BiquadKind::HighShelf => {
                let sq = 2.0 * a.sqrt() * alpha;
                (
                    a * ((a + 1.0) + (a - 1.0) * cos_w0 + sq),
                    -2.0 * a * ((a - 1.0) + (a + 1.0) * cos_w0),
                    a * ((a + 1.0) + (a - 1.0) * cos_w0 - sq),
                    (a + 1.0) - (a - 1.0) * cos_w0 + sq,
                    2.0 * ((a - 1.0) - (a + 1.0) * cos_w0),
                    (a + 1.0) - (a - 1.0) * cos_w0 - sq,
                )
            }
            BiquadKind::Notch => (1.0, -2.0 * cos_w0, 1.0, 1.0 + alpha, -2.0 * cos_w0, 1.0 - alpha),
        };

        let inv = if a0.abs() > 1e-12 { 1.0 / a0 } else { 1.0 };
        self.b0 = b0 * inv;
        self.b1 = b1 * inv;
        self.b2 = b2 * inv;
        self.a1 = a1 * inv;
        self.a2 = a2 * inv;
    }

    #[inline]
    pub fn process_sample(&mut self, x: f32) -> f32 {
        let x = sanitize(x);
        let y = self.b0 * x + self.z1;
        self.z1 = sanitize(self.b1 * x - self.a1 * y + self.z2);
        self.z2 = sanitize(self.b2 * x - self.a2 * y);
        sanitize(y)
    }
}

/// 24 dB/oct Linkwitz-Riley stereo high-pass filter.
#[derive(Debug, Clone, Copy)]
pub struct Hpf24 {
    l1: Biquad,
    l2: Biquad,
    r1: Biquad,
    r2: Biquad,
    sample_rate: f32,
    enabled: bool,
}

impl Hpf24 {
    pub fn new(sample_rate: f32, freq_hz: f32, enabled: bool) -> Self {
        let mut h = Self {
            l1: Biquad::identity(),
            l2: Biquad::identity(),
            r1: Biquad::identity(),
            r2: Biquad::identity(),
            sample_rate,
            enabled,
        };
        h.update(freq_hz, enabled);
        h
    }

    pub fn update(&mut self, freq_hz: f32, enabled: bool) {
        self.enabled = enabled;
        let q = std::f32::consts::FRAC_1_SQRT_2;
        self.l1.set_params(BiquadKind::HighPass, self.sample_rate, freq_hz, q, 0.0);
        self.l2.set_params(BiquadKind::HighPass, self.sample_rate, freq_hz, q, 0.0);
        self.r1.set_params(BiquadKind::HighPass, self.sample_rate, freq_hz, q, 0.0);
        self.r2.set_params(BiquadKind::HighPass, self.sample_rate, freq_hz, q, 0.0);
    }

    pub fn reset(&mut self) {
        self.l1.reset();
        self.l2.reset();
        self.r1.reset();
        self.r2.reset();
    }

    #[inline]
    pub fn process_stereo(&mut self, l: f32, r: f32) -> (f32, f32) {
        if !self.enabled {
            return (sanitize(l), sanitize(r));
        }
        let ol = self.l2.process_sample(self.l1.process_sample(l));
        let or = self.r2.process_sample(self.r1.process_sample(r));
        (ol, or)
    }
}
