//! Pure Rust Radix-2 Cooley-Tukey FFT (`8192` pts, Hann window) for RTA & chroma analysis.
//! Zero heap allocations inside `push_and_compute` / `compute_magnitude_db`.

use std::f32::consts::TAU;

pub const FFT_SIZE: usize = 8192;
pub const RTA_BINS: usize = 160;

pub struct RtaAnalyzer {
    sample_rate: f32,
    window: Vec<f32>,
    ring: Vec<f32>,
    ring_pos: usize,
    re: Vec<f32>,
    im: Vec<f32>,
    mag_db: Vec<f32>,
    live_curve: [f32; RTA_BINS],
    peak_curve: [f32; RTA_BINS],
    snap_a: Option<[f32; RTA_BINS]>,
    snap_b: Option<[f32; RTA_BINS]>,
    smoothing_mode: u8, // 0=1/12 oct, 1=1/6 oct, 2=1/3 oct
    bin_freqs: Vec<f32>,
    rta_freqs: [f32; RTA_BINS],
    bit_rev: Vec<usize>,
    twiddle_cos: Vec<f32>,
    twiddle_sin: Vec<f32>,
}

impl RtaAnalyzer {
    pub fn new(sample_rate: f32) -> Self {
        let sr = sample_rate.max(8_000.0);
        let n = FFT_SIZE;
        let mut window = vec![0.0_f32; n];
        let mut win_sum = 0.0_f32;
        for (i, w) in window.iter_mut().enumerate() {
            let v = 0.5 * (1.0 - (TAU * i as f32 / (n - 1) as f32).cos());
            *w = v;
            win_sum += v;
        }
        // Coherent gain compensation so a 0 dBFS sine reads ~0 dB
        let inv_gain = 2.0 / win_sum.max(1.0);
        for w in &mut window {
            *w *= inv_gain;
        }

        let log_n = n.trailing_zeros() as usize;
        let mut bit_rev = vec![0usize; n];
        for (i, br) in bit_rev.iter_mut().enumerate() {
            let mut x = i;
            let mut r = 0usize;
            for _ in 0..log_n {
                r = (r << 1) | (x & 1);
                x >>= 1;
            }
            *br = r;
        }

        let half = n / 2;
        let mut twiddle_cos = vec![0.0_f32; half];
        let mut twiddle_sin = vec![0.0_f32; half];
        for k in 0..half {
            let ang = -TAU * k as f32 / n as f32;
            twiddle_cos[k] = ang.cos();
            twiddle_sin[k] = ang.sin();
        }

        let mut bin_freqs = vec![0.0_f32; half + 1];
        for (k, f) in bin_freqs.iter_mut().enumerate() {
            *f = k as f32 * sr / n as f32;
        }

        let mut rta_freqs = [0.0_f32; RTA_BINS];
        for (i, rf) in rta_freqs.iter_mut().enumerate() {
            let t = i as f32 / (RTA_BINS - 1) as f32;
            *rf = 20.0 * (1000.0_f32).powf(t); // 20 Hz .. 20 kHz
        }

        Self {
            sample_rate: sr,
            window,
            ring: vec![0.0_f32; n],
            ring_pos: 0,
            re: vec![0.0_f32; n],
            im: vec![0.0_f32; n],
            mag_db: vec![-90.0_f32; half + 1],
            live_curve: [-90.0; RTA_BINS],
            peak_curve: [-90.0; RTA_BINS],
            snap_a: None,
            snap_b: None,
            smoothing_mode: 0,
            bin_freqs,
            rta_freqs,
            bit_rev,
            twiddle_cos,
            twiddle_sin,
        }
    }

    pub fn set_sample_rate(&mut self, sample_rate: f32) {
        let sr = sample_rate.max(8_000.0);
        if (sr - self.sample_rate).abs() < 1.0 {
            return;
        }
        self.sample_rate = sr;
        let n = FFT_SIZE as f32;
        for (k, f) in self.bin_freqs.iter_mut().enumerate() {
            *f = k as f32 * sr / n;
        }
    }

    pub fn reset_peak_hold(&mut self) {
        self.peak_curve = self.live_curve;
    }

    pub fn set_smoothing(&mut self, mode: u8) {
        self.smoothing_mode = mode.min(2);
    }

    pub fn save_snapshot(&mut self, slot: usize) {
        if slot == 0 {
            self.snap_a = Some(self.live_curve);
        } else {
            self.snap_b = Some(self.live_curve);
        }
    }

    pub fn snapshot(&self, slot: usize) -> Option<&[f32; RTA_BINS]> {
        if slot == 0 {
            self.snap_a.as_ref()
        } else {
            self.snap_b.as_ref()
        }
    }

    /// Detect top 3 narrow feedback-prone peaks > +6 dB above their local +/- 6-bin neighborhood.
    pub fn detect_feedback_peaks(&self) -> Vec<(f32, f32)> {
        let mut cands = Vec::new();
        for i in 6..(RTA_BINS - 6) {
            let v = self.live_curve[i];
            if v < -50.0 {
                continue;
            }
            if v <= self.live_curve[i - 1] || v < self.live_curve[i + 1] {
                continue;
            }
            let neigh = 0.5 * (self.live_curve[i - 6] + self.live_curve[i + 6]);
            if v - neigh >= 6.0 {
                cands.push((self.rta_freqs[i], v));
            }
        }
        cands.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
        cands.truncate(3);
        cands
    }

    pub fn decay_live(&mut self, db_step: f32) {
        for v in &mut self.live_curve {
            *v = (*v - db_step).max(-90.0);
        }
    }

    pub fn push_samples(&mut self, samples: &[f32]) {
        let n = FFT_SIZE;
        for &s in samples {
            self.ring[self.ring_pos] = if s.is_finite() { s } else { 0.0 };
            self.ring_pos = (self.ring_pos + 1) & (n - 1);
        }
    }

    pub fn compute(&mut self) {
        let n = FFT_SIZE;
        // Fill bit-reversed arrays from circular buffer
        for i in 0..n {
            let src_idx = (self.ring_pos + i) & (n - 1);
            let dst = self.bit_rev[i];
            self.re[dst] = self.ring[src_idx] * self.window[i];
            self.im[dst] = 0.0;
        }

        // Iterative Cooley-Tukey butterfly
        let mut size = 2;
        while size <= n {
            let half = size / 2;
            let step = n / size;
            let mut start = 0;
            while start < n {
                for j in 0..half {
                    let tw = j * step;
                    let wr = self.twiddle_cos[tw];
                    let wi = self.twiddle_sin[tw];
                    let a = start + j;
                    let b = a + half;
                    let tr = wr * self.re[b] - wi * self.im[b];
                    let ti = wr * self.im[b] + wi * self.re[b];
                    self.re[b] = self.re[a] - tr;
                    self.im[b] = self.im[a] - ti;
                    self.re[a] += tr;
                    self.im[a] += ti;
                }
                start += size;
            }
            size <<= 1;
        }

        let half = n / 2;
        for k in 0..=half {
            let mag = (self.re[k] * self.re[k] + self.im[k] * self.im[k]).sqrt();
            self.mag_db[k] = if mag > 1e-5 {
                (20.0 * mag.log10()).clamp(-90.0, 6.0)
            } else {
                -90.0
            };
        }

        // Map to 160 log-spaced RTA bins (20 Hz..20 kHz) with selectable fractional-octave smoothing
        let bin_hz = self.sample_rate / n as f32;
        let (lo_mul, hi_mul) = match self.smoothing_mode {
            1 => (0.8909_f32, 1.1225_f32), // 1/6 oct
            2 => (0.7937_f32, 1.2599_f32), // 1/3 oct
            _ => (0.9439_f32, 1.0595_f32), // 1/12 oct
        };
        for i in 0..RTA_BINS {
            let fc = self.rta_freqs[i];
            let f_lo = fc * lo_mul;
            let f_hi = fc * hi_mul;
            let k0 = ((f_lo / bin_hz).floor() as usize).clamp(1, half);
            let k1 = ((f_hi / bin_hz).ceil() as usize).clamp(k0, half);

            let mut best = -90.0_f32;
            for k in k0..=k1 {
                if self.mag_db[k] > best {
                    best = self.mag_db[k];
                }
            }
            // Linear interpolation fallback when narrow low-frequency bands fall between bins
            if k0 == k1 {
                let kf = (fc / bin_hz).clamp(1.0, (half - 1) as f32);
                let ki = kf.floor() as usize;
                let frac = kf - ki as f32;
                let interp = self.mag_db[ki] * (1.0 - frac) + self.mag_db[ki + 1] * frac;
                if interp > best {
                    best = interp;
                }
            }

            // Smooth ballistics
            let prev = self.live_curve[i];
            let smoothed = if best > prev {
                prev * 0.25 + best * 0.75
            } else {
                prev * 0.72 + best * 0.28
            };
            self.live_curve[i] = smoothed.clamp(-90.0, 0.0);

            // Peak hold with very gentle falloff
            if self.live_curve[i] >= self.peak_curve[i] {
                self.peak_curve[i] = self.live_curve[i];
            } else {
                self.peak_curve[i] = (self.peak_curve[i] - 0.18).max(self.live_curve[i]);
            }
        }
    }

    pub fn live_curve(&self) -> &[f32; RTA_BINS] {
        &self.live_curve
    }

    pub fn peak_curve(&self) -> &[f32; RTA_BINS] {
        &self.peak_curve
    }

    pub fn rta_freqs(&self) -> &[f32; RTA_BINS] {
        &self.rta_freqs
    }

    pub fn db_at_freq(&self, freq_hz: f32) -> f32 {
        let f = freq_hz.clamp(20.0, 20_000.0);
        let t = (f / 20.0).log10() / 3.0;
        let idx = (t * (RTA_BINS - 1) as f32).round() as usize;
        self.live_curve[idx.min(RTA_BINS - 1)]
    }

    /// Returns exact dominant frequency in Hz and magnitude in dBFS using parabolic interpolation.
    pub fn dominant_freq_hz(&self) -> (f32, f32) {
        let half = FFT_SIZE / 2;
        let mut best_k = 1usize;
        let mut best_db = -90.0_f32;
        for k in 1..half {
            if self.mag_db[k] > best_db {
                best_db = self.mag_db[k];
                best_k = k;
            }
        }
        let refined = if best_k > 1 && best_k + 1 < half {
            let a = self.mag_db[best_k - 1];
            let b = self.mag_db[best_k];
            let c = self.mag_db[best_k + 1];
            let denom = a - 2.0 * b + c;
            if denom.abs() > 1e-6 {
                best_k as f32 + 0.5 * (a - c) / denom
            } else {
                best_k as f32
            }
        } else {
            best_k as f32
        };
        (refined * self.sample_rate / FFT_SIZE as f32, best_db)
    }

    /// Compute 12-class chroma energy vector (C=0..B=11) from current FFT frame.
    pub fn chroma(&self) -> [f32; 12] {
        let mut out = [0.0_f32; 12];
        let half = FFT_SIZE / 2;
        for k in 2..half {
            let f = self.bin_freqs[k];
            if !(65.0..=2_200.0).contains(&f) {
                continue;
            }
            let db = self.mag_db[k];
            if db <= -65.0 {
                continue;
            }
            let lin = 10.0_f32.powf(db * 0.05);
            let midi = 69.0 + 12.0 * (f / 440.0).log2();
            let pc = (midi.round() as i32).rem_euclid(12) as usize;
            out[pc] += lin * lin;
        }
        let max_v = out.iter().copied().fold(0.0_f32, f32::max);
        if max_v > 1e-12 {
            for v in &mut out {
                *v = (*v / max_v).sqrt();
            }
        }
        out
    }
}
