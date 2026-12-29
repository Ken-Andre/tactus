//! A–B Practice Looper with pitch-preserving OLA time-stretch (50%–150%)
//! and semitone transposition (−12..+12 st).

use std::f32::consts::PI;

pub const OLA_WIN: usize = 2048;
pub const OLA_HALF: usize = OLA_WIN / 2;

pub struct ABLooper {
    buffer_l: Vec<f32>,
    buffer_r: Vec<f32>,
    sample_rate: f32,
    loop_a: usize,
    loop_b: usize,
    playing: bool,
    speed: f32,       // 0.50 .. 1.50
    semitones: i32,   // -12 .. +12
    // Dual-grain overlap-add phase & position
    read_pos: f64,
    grain_pos: [f64; 2],
    grain_phase: [usize; 2],
    hann: Vec<f32>,
}

impl ABLooper {
    pub fn new(sample_rate: f32) -> Self {
        let mut hann = vec![0.0_f32; OLA_WIN];
        for (i, h) in hann.iter_mut().enumerate() {
            *h = 0.5 * (1.0 - (2.0 * PI * i as f32 / (OLA_WIN - 1) as f32).cos());
        }
        Self {
            buffer_l: Vec::new(),
            buffer_r: Vec::new(),
            sample_rate: sample_rate.max(8_000.0),
            loop_a: 0,
            loop_b: 0,
            playing: false,
            speed: 0.75,
            semitones: 0,
            read_pos: 0.0,
            grain_pos: [0.0, 0.0],
            grain_phase: [0, OLA_HALF],
            hann,
        }
    }

    pub fn load_stereo(&mut self, left: Vec<f32>, right: Vec<f32>, sample_rate: f32) {
        let len = left.len().min(right.len());
        self.buffer_l = left;
        self.buffer_l.truncate(len);
        self.buffer_r = right;
        self.buffer_r.truncate(len);
        self.sample_rate = sample_rate.max(8_000.0);
        self.loop_a = (len as f32 * 0.25) as usize;
        self.loop_b = (len as f32 * 0.72) as usize;
        if self.loop_b <= self.loop_a + 1024 {
            self.loop_a = 0;
            self.loop_b = len;
        }
        self.read_pos = self.loop_a as f64;
        self.grain_pos = [self.loop_a as f64, self.loop_a as f64];
        self.grain_phase = [0, OLA_HALF];
    }

    pub fn set_playing(&mut self, playing: bool) {
        self.playing = playing;
    }

    pub fn is_playing(&self) -> bool {
        self.playing
    }

    pub fn set_loop_frac(&mut self, a_frac: f32, b_frac: f32) {
        let len = self.buffer_l.len();
        if len < 2048 {
            return;
        }
        let a = (a_frac.clamp(0.0, 0.96) * len as f32) as usize;
        let b = (b_frac.clamp(0.04, 1.0) * len as f32) as usize;
        let (lo, hi) = if a + 1024 < b { (a, b) } else { (a, (a + 1024).min(len)) };
        self.loop_a = lo;
        self.loop_b = hi;
        if self.read_pos < lo as f64 || self.read_pos >= hi as f64 {
            self.read_pos = lo as f64;
            self.grain_pos = [lo as f64, lo as f64];
        }
    }

    pub fn set_speed(&mut self, speed: f32) {
        self.speed = speed.clamp(0.5, 1.5);
    }

    pub fn set_semitones(&mut self, semitones: i32) {
        self.semitones = semitones.clamp(-12, 12);
    }

    pub fn playhead_frac(&self) -> f32 {
        let len = self.buffer_l.len();
        if len == 0 {
            0.0
        } else {
            (self.read_pos as f32 / len as f32).clamp(0.0, 1.0)
        }
    }

    pub fn duration_s(&self) -> f32 {
        self.buffer_l.len() as f32 / self.sample_rate
    }

    pub fn loop_times_s(&self) -> (f32, f32) {
        (
            self.loop_a as f32 / self.sample_rate,
            self.loop_b as f32 / self.sample_rate,
        )
    }

    pub fn buffer_len(&self) -> usize {
        self.buffer_l.len()
    }

    pub fn sample_envelope(&self, bins: usize) -> Vec<f32> {
        if self.buffer_l.is_empty() || bins == 0 {
            return vec![0.0; bins];
        }
        let n = self.buffer_l.len();
        let step = (n / bins).max(1);
        let mut out = Vec::with_capacity(bins);
        for i in 0..bins {
            let start = (i * n) / bins;
            let end = (start + step).min(n);
            let mut pk = 0.0_f32;
            for k in start..end {
                let v = self.buffer_l[k].abs().max(self.buffer_r[k].abs());
                if v > pk {
                    pk = v;
                }
            }
            out.push(pk.min(1.0));
        }
        out
    }

    #[inline]
    fn sample_linear(buf: &[f32], pos: f64, lo: usize, hi: usize) -> f32 {
        if hi <= lo + 1 || buf.is_empty() {
            return 0.0;
        }
        let span = (hi - lo) as f64;
        let wrapped = lo as f64 + (pos - lo as f64).rem_euclid(span);
        let idx = wrapped.floor() as usize;
        let frac = (wrapped - idx as f64) as f32;
        let i0 = idx.min(buf.len() - 1);
        let i1 = if i0 + 1 < hi && i0 + 1 < buf.len() {
            i0 + 1
        } else {
            lo.min(buf.len() - 1)
        };
        buf[i0] * (1.0 - frac) + buf[i1] * frac
    }

    #[inline]
    pub fn next_stereo(&mut self) -> (f32, f32) {
        if !self.playing || self.buffer_l.len() < 64 || self.loop_b <= self.loop_a + 16 {
            return (0.0, 0.0);
        }
        let pitch_ratio = 2.0_f64.powf(self.semitones as f64 / 12.0);
        let lo = self.loop_a;
        let hi = self.loop_b;
        let span = (hi - lo) as f64;

        // Direct path when both speed & pitch are neutral
        if (self.speed - 1.0).abs() < 0.005 && self.semitones == 0 {
            let l = Self::sample_linear(&self.buffer_l, self.read_pos, lo, hi);
            let r = Self::sample_linear(&self.buffer_r, self.read_pos, lo, hi);
            self.read_pos = lo as f64 + (self.read_pos - lo as f64 + 1.0).rem_euclid(span);
            return (l, r);
        }

        // Dual overlapping Hann grains (preserves pitch while changing speed, or shifts pitch cleanly)
        let mut out_l = 0.0_f32;
        let mut out_r = 0.0_f32;
        for g in 0..2 {
            let ph = self.grain_phase[g];
            let w = self.hann[ph];
            let p = self.grain_pos[g] + ph as f64 * pitch_ratio;
            out_l += Self::sample_linear(&self.buffer_l, p, lo, hi) * w;
            out_r += Self::sample_linear(&self.buffer_r, p, lo, hi) * w;

            let next_ph = ph + 1;
            if next_ph >= OLA_WIN {
                self.grain_phase[g] = 0;
                // WSOLA phase-aligned re-anchor: search nearby offset matching the current read continuation
                // so the overlapping Hann grains stay phase-coherent (click-free, exact pitch).
                let other = 1 - g;
                let target_pos = self.grain_pos[other] + self.grain_phase[other] as f64 * pitch_ratio;
                let ref_s = Self::sample_linear(&self.buffer_l, target_pos, lo, hi);
                let ref_n = Self::sample_linear(&self.buffer_l, target_pos + 2.0, lo, hi);
                let ref_p = Self::sample_linear(&self.buffer_l, target_pos - 2.0, lo, hi);
                let mut best_off = 0i32;
                let mut best_err = f32::INFINITY;
                let search = 320i32;
                for off in (-search..=search).step_by(2) {
                    let cand = self.read_pos + off as f64;
                    let c0 = Self::sample_linear(&self.buffer_l, cand, lo, hi);
                    let c1 = Self::sample_linear(&self.buffer_l, cand + 2.0, lo, hi);
                    let c2 = Self::sample_linear(&self.buffer_l, cand - 2.0, lo, hi);
                    let err = (c0 - ref_s).abs() + (c1 - ref_n).abs() + (c2 - ref_p).abs();
                    if err < best_err {
                        best_err = err;
                        best_off = off;
                    }
                }
                self.grain_pos[g] = self.read_pos + best_off as f64;
            } else {
                self.grain_phase[g] = next_ph;
            }
        }

        self.read_pos =
            lo as f64 + (self.read_pos - lo as f64 + self.speed as f64).rem_euclid(span);
        (out_l, out_r)
    }

    /// Offline render helper used for testing & WAV export verification.
    pub fn render_offline(&mut self, frames: usize) -> (Vec<f32>, Vec<f32>) {
        let was_playing = self.playing;
        self.playing = true;
        self.read_pos = self.loop_a as f64;
        self.grain_pos = [self.loop_a as f64, self.loop_a as f64];
        self.grain_phase = [0, OLA_HALF];
        let mut l = Vec::with_capacity(frames);
        let mut r = Vec::with_capacity(frames);
        for _ in 0..frames {
            let (sl, sr) = self.next_stereo();
            l.push(sl);
            r.push(sr);
        }
        self.playing = was_playing;
        (l, r)
    }
}
