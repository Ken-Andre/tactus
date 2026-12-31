use crate::{biquad::Hpf24, db_to_lin, lin_to_db, sanitize};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LimiterMode {
    Live,
    StudioExport,
}

#[derive(Debug, Clone, Copy)]
struct Sinc4xPeakEstimator {
    hist: [f32; 17],
}

impl Default for Sinc4xPeakEstimator {
    fn default() -> Self {
        Self { hist: [0.0; 17] }
    }
}

/// Precomputed normalized 17-tap Hann-windowed sinc coefficients for 4x inter-sample phases (0.25, 0.50, 0.75).
/// Eliminates ~9.8M sin/cos calls/sec on the real-time audio thread.
const SINC4X_COEFFS: [[f32; 17]; 3] = [
    [
        -0.000516, 0.002975, -0.008657, 0.019363, -0.037995, 0.070671, -0.135561, 0.340110,
        0.903647, -0.194507, 0.090624, -0.046840, 0.023232, -0.010326, 0.003686, -0.000908,
        0.000000,
    ],
    [
        0.000000, -0.001715, 0.006753, -0.016969, 0.035870, -0.068613, 0.130491, -0.273822,
        0.636620, 0.636620, -0.273822, 0.130491, -0.068613, 0.035870, -0.016969, 0.006753,
        -0.001715,
    ],
    [
        0.000000, -0.000908, 0.003686, -0.010326, 0.023232, -0.046840, 0.090624, -0.194507,
        0.903647, 0.340110, -0.135561, 0.070671, -0.037995, 0.019363, -0.008657, 0.002975,
        -0.000516,
    ],
];

impl Sinc4xPeakEstimator {
    #[inline]
    fn reset(&mut self) {
        self.hist = [0.0; 17];
    }

    #[inline]
    fn push_and_peak4x(&mut self, x: f32) -> f32 {
        for i in 0..16 {
            self.hist[i] = self.hist[i + 1];
        }
        self.hist[16] = sanitize(x);

        let mut peak = self.hist[8].abs().max(self.hist[16].abs());
        for coeffs in &SINC4X_COEFFS {
            let mut acc = 0.0_f32;
            for idx in 0..17 {
                acc += self.hist[idx] * coeffs[idx];
            }
            peak = peak.max(acc.abs());
        }
        peak
    }
}

/// True-peak lookahead master limiter with strict ordering:
/// `Hpf24 -> 4x Hann-windowed Sinc Detector -> Sliding-Window Min Gain -> Linear Attack`.
pub struct TruePeakMasterLimiter {
    sample_rate: f32,
    ceiling_lin: f32,
    release_coeff: f32,
    lookahead_samples: usize,
    subsonic_hpf: Hpf24,
    est_l: Sinc4xPeakEstimator,
    est_r: Sinc4xPeakEstimator,
    delay_l: Vec<f32>,
    delay_r: Vec<f32>,
    req_gains: Vec<f32>,
    pos: usize,
    env_gain: f32,
    release_gain: f32,
    last_gr_db: f32,
}

impl TruePeakMasterLimiter {
    pub fn new(
        sample_rate: f32,
        mode: LimiterMode,
        ceiling_dbtp: f32,
        hpf_hz: f32,
        hpf_enabled: bool,
    ) -> Self {
        let sr = sample_rate.max(8_000.0);
        let max_la = ((0.004 * sr).round() as usize).max(16);
        let mut lim = Self {
            sample_rate: sr,
            ceiling_lin: db_to_lin(ceiling_dbtp - 0.10),
            release_coeff: (-1.0 / (0.080 * sr)).exp(),
            lookahead_samples: 0,
            subsonic_hpf: Hpf24::new(sr, hpf_hz, hpf_enabled),
            est_l: Sinc4xPeakEstimator::default(),
            est_r: Sinc4xPeakEstimator::default(),
            delay_l: vec![0.0; max_la + 4],
            delay_r: vec![0.0; max_la + 4],
            req_gains: vec![1.0; max_la + 4],
            pos: 0,
            env_gain: 1.0,
            release_gain: 1.0,
            last_gr_db: 0.0,
        };
        lim.set_mode(mode);
        lim.set_ceiling_dbtp(ceiling_dbtp);
        lim
    }

    pub fn set_mode(&mut self, mode: LimiterMode) {
        let la_s = match mode {
            // Live lookahead cleanly exceeds the 8-sample sinc detector group delay
            LimiterMode::Live => 0.00045,
            LimiterMode::StudioExport => 0.002,
        };
        let cap = self.delay_l.len().saturating_sub(2);
        self.lookahead_samples = ((la_s * self.sample_rate).round() as usize).clamp(16, cap);
        self.reset();
    }

    pub fn set_ceiling_dbtp(&mut self, ceiling_dbtp: f32) {
        let c = ceiling_dbtp.clamp(-12.0, -0.1);
        self.ceiling_lin = db_to_lin(c - 0.10);
    }

    pub fn set_release_ms(&mut self, release_ms: f32) {
        let rel_s = release_ms.clamp(10.0, 500.0) * 0.001;
        self.release_coeff = (-1.0 / (rel_s * self.sample_rate)).exp();
    }

    pub fn reset(&mut self) {
        self.subsonic_hpf.reset();
        self.est_l.reset();
        self.est_r.reset();
        self.delay_l.fill(0.0);
        self.delay_r.fill(0.0);
        self.req_gains.fill(1.0);
        self.pos = 0;
        self.env_gain = 1.0;
        self.release_gain = 1.0;
        self.last_gr_db = 0.0;
    }

    #[inline]
    pub fn process_stereo(&mut self, l: f32, r: f32) -> (f32, f32) {
        let (fl, fr) = self.subsonic_hpf.process_stereo(l, r);
        let peak4x = self.est_l.push_and_peak4x(fl).max(self.est_r.push_and_peak4x(fr));
        let target_gain = if peak4x > self.ceiling_lin {
            (self.ceiling_lin / peak4x).clamp(0.0, 1.0)
        } else {
            1.0
        };

        let ring_len = self.lookahead_samples + 2;
        let write_idx = self.pos;
        self.delay_l[write_idx] = fl;
        self.delay_r[write_idx] = fr;
        self.req_gains[write_idx] = target_gain;

        let mut window_min = 1.0_f32;
        for i in 0..ring_len {
            let g = self.req_gains[i];
            if g < window_min {
                window_min = g;
            }
        }

        if window_min < self.release_gain {
            self.release_gain = window_min;
        } else {
            self.release_gain =
                self.release_coeff * self.release_gain + (1.0 - self.release_coeff) * window_min;
            if self.release_gain > window_min {
                self.release_gain = window_min;
            }
        }

        let max_down = 1.0 / self.lookahead_samples.max(1) as f32;
        if self.release_gain < self.env_gain {
            self.env_gain = (self.env_gain - max_down).max(self.release_gain);
        } else {
            self.env_gain = self.release_gain;
        }

        let read_idx = (write_idx + 1) % ring_len;
        let dl = self.delay_l[read_idx];
        let dr = self.delay_r[read_idx];
        let dpk = dl.abs().max(dr.abs());
        let imm = if dpk > self.ceiling_lin {
            self.ceiling_lin / dpk
        } else {
            1.0
        };
        let gain = self.env_gain.min(imm).clamp(0.0, 1.0);
        self.last_gr_db = -lin_to_db(gain.max(1e-6));
        self.pos = read_idx;
        (sanitize(dl * gain), sanitize(dr * gain))
    }

    pub fn last_gain_reduction_db(&self) -> f32 {
        self.last_gr_db
    }
}

/// Offline 4x windowed-sinc true-peak measurement (skips slice edges to avoid Gibbs cliff).
pub fn measure_true_peak_4x_linear(samples: &[f32]) -> f32 {
    if samples.is_empty() {
        return 0.0;
    }
    const HALF_TAPS: isize = 8;
    let n = samples.len() as isize;
    let start = HALF_TAPS.min(n);
    let end = (n - HALF_TAPS).max(start);
    let mut peak = 0.0_f32;
    for i in start..end {
        peak = peak.max(samples[i as usize].abs());
        for &phase in &[0.25_f32, 0.5_f32, 0.75_f32] {
            let mut acc = 0.0_f32;
            let mut wsum = 0.0_f32;
            for k in -HALF_TAPS..=HALF_TAPS {
                let x = samples[(i + k) as usize];
                let t = k as f32 - phase;
                let sinc = if t.abs() < 1e-6 {
                    1.0
                } else {
                    let pt = std::f32::consts::PI * t;
                    pt.sin() / pt
                };
                let win = 0.5 * (1.0 + (std::f32::consts::PI * t / (HALF_TAPS as f32 + 1.0)).cos());
                let w = sinc * win;
                acc += x * w;
                wsum += w;
            }
            if wsum.abs() > 1e-6 {
                peak = peak.max((acc / wsum).abs());
            }
        }
    }
    peak
}
