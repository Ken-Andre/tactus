//! A–B Practice Looper with pitch-preserving OLA time-stretch (50%–150%)
//! and semitone transposition (−12..+12 st).

use std::f32::consts::PI;

pub const OLA_WIN: usize = 2048;
pub const OLA_HALF: usize = OLA_WIN / 2;

pub struct ABLooper {
    buffer_l: Vec<f32>,
    buffer_r: Vec<f32>,
    source_sample_rate: f32,
    output_sample_rate: f32,
    loop_a: usize,
    loop_b: usize,
    playing: bool,
    speed: f32,       // 0.25 .. 1.50
    semitones: i32,   // -12 .. +12
    read_pos: f64,
    grain_pos: [f64; 2],
    grain_phase: [usize; 2],
    hann: Vec<f32>,
}

impl ABLooper {
    pub fn new(output_sample_rate: f32) -> Self {
        let mut hann = vec![0.0_f32; OLA_WIN];
        for (i, h) in hann.iter_mut().enumerate() {
            *h = 0.5 * (1.0 - (2.0 * PI * i as f32 / (OLA_WIN - 1) as f32).cos());
        }
        let sr = output_sample_rate.max(8_000.0);
        Self {
            buffer_l: Vec::new(),
            buffer_r: Vec::new(),
            source_sample_rate: sr,
            output_sample_rate: sr,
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
        self.source_sample_rate = sample_rate.max(8_000.0);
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

    pub fn source_sample_rate(&self) -> f32 {
        self.source_sample_rate
    }

    pub fn set_output_sample_rate(&mut self, output_sample_rate: f32) {
        self.output_sample_rate = output_sample_rate.max(8_000.0);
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
        self.speed = speed.clamp(0.25, 1.5);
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
        self.buffer_l.len() as f32 / self.source_sample_rate
    }

    pub fn loop_times_s(&self) -> (f32, f32) {
        (
            self.loop_a as f32 / self.source_sample_rate,
            self.loop_b as f32 / self.source_sample_rate,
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
        let sr_ratio = (self.source_sample_rate / self.output_sample_rate) as f64;
        let pitch_ratio = 2.0_f64.powf(self.semitones as f64 / 12.0) * sr_ratio;
        let lo = self.loop_a;
        let hi = self.loop_b;
        let span = (hi - lo) as f64;

        // Direct path when speed, pitch & sample-rate match
        if (self.speed - 1.0).abs() < 0.005 && self.semitones == 0 && (sr_ratio - 1.0).abs() < 0.0005 {
            let l = Self::sample_linear(&self.buffer_l, self.read_pos, lo, hi);
            let r = Self::sample_linear(&self.buffer_r, self.read_pos, lo, hi);
            self.read_pos = lo as f64 + (self.read_pos - lo as f64 + 1.0).rem_euclid(span);
            return (l, r);
        }

        // Dual overlapping Hann grains with 64-sample SAD WSOLA alignment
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
                let other = 1 - g;
                let target_pos = self.grain_pos[other] + self.grain_phase[other] as f64 * pitch_ratio;
                let mut ref_win = [0.0_f32; 32];
                for (k, rv) in ref_win.iter_mut().enumerate() {
                    *rv = Self::sample_linear(&self.buffer_l, target_pos + (k * 2) as f64 * pitch_ratio, lo, hi);
                }
                let mut best_off = 0i32;
                let mut best_err = f32::INFINITY;
                for off in (-256..=256).step_by(2) {
                    let cand = self.read_pos + off as f64;
                    let mut err = 0.0_f32;
                    for (k, &rv) in ref_win.iter().enumerate() {
                        let cv = Self::sample_linear(&self.buffer_l, cand + (k * 2) as f64 * pitch_ratio, lo, hi);
                        err += (cv - rv).abs();
                        if err >= best_err {
                            break;
                        }
                    }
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
            lo as f64 + (self.read_pos - lo as f64 + self.speed as f64 * sr_ratio).rem_euclid(span);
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
