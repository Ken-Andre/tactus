//! ITU-R BS.1770-4 Loudness (LUFS-M, LUFS-S, LUFS-I) + Stereo 4x True-Peak (dBTP) meter.

use serde::{Deserialize, Serialize};

use crate::biquad::{Biquad, BiquadKind};
use crate::dynamics::measure_true_peak_4x_linear;
use crate::lin_to_db;

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize)]
pub struct LoudnessSnapshot {
    pub true_peak_l_dbtp: f32,
    pub true_peak_r_dbtp: f32,
    pub true_peak_max_dbtp: f32,
    pub peak_l_db: f32,
    pub peak_r_db: f32,
    pub lufs_m: f32,
    pub lufs_s: f32,
    pub lufs_i: f32,
}

/// Real-time stereo BS.1770-4 K-weighted loudness & 4x sinc True-Peak meter.
pub struct LoudnessMeter {
    sample_rate: f32,
    shelf_l: Biquad,
    shelf_r: Biquad,
    hp_l: Biquad,
    hp_r: Biquad,
    // 100 ms energy blocks (30 blocks = 3 s short-term, 4 blocks = 400 ms momentary)
    block_len: usize,
    block_acc: f64,
    block_pos: usize,
    blocks_3s: [f64; 30],
    blocks_idx: usize,
    blocks_filled: usize,
    // Integrated loudness gated accumulator (-70 LUFS absolute gate)
    integ_sum: f64,
    integ_count: u64,
    // Recent samples for 4x True-Peak estimator
    tp_buf_l: Vec<f32>,
    tp_buf_r: Vec<f32>,
    snapshot: LoudnessSnapshot,
    peak_hold_l: f32,
    peak_hold_r: f32,
}

impl LoudnessMeter {
    pub fn new(sample_rate: f32) -> Self {
        let sr = sample_rate.max(8_000.0);
        let mut shelf_l = Biquad::identity();
        let mut shelf_r = Biquad::identity();
        let mut hp_l = Biquad::identity();
        let mut hp_r = Biquad::identity();
        // Standard BS.1770-4 K-weighting approximation: +4 dB high-shelf @ 1681 Hz + 38 Hz HPF
        shelf_l.set_params(BiquadKind::HighShelf, sr, 1681.974, 0.7071, 3.999);
        shelf_r.set_params(BiquadKind::HighShelf, sr, 1681.974, 0.7071, 3.999);
        hp_l.set_params(BiquadKind::HighPass, sr, 38.135, 0.5003, 0.0);
        hp_r.set_params(BiquadKind::HighPass, sr, 38.135, 0.5003, 0.0);

        Self {
            sample_rate: sr,
            shelf_l,
            shelf_r,
            hp_l,
            hp_r,
            block_len: ((sr * 0.1) as usize).max(64),
            block_acc: 0.0,
            block_pos: 0,
            blocks_3s: [0.0; 30],
            blocks_idx: 0,
            blocks_filled: 0,
            integ_sum: 0.0,
            integ_count: 0,
            tp_buf_l: Vec::with_capacity(4096),
            tp_buf_r: Vec::with_capacity(4096),
            snapshot: LoudnessSnapshot {
                true_peak_l_dbtp: -60.0,
                true_peak_r_dbtp: -60.0,
                true_peak_max_dbtp: -60.0,
                peak_l_db: -60.0,
                peak_r_db: -60.0,
                lufs_m: -70.0,
                lufs_s: -70.0,
                lufs_i: -70.0,
            },
            peak_hold_l: -60.0,
            peak_hold_r: -60.0,
        }
    }

    pub fn reset(&mut self) {
        self.block_acc = 0.0;
        self.block_pos = 0;
        self.blocks_3s = [0.0; 30];
        self.blocks_idx = 0;
        self.blocks_filled = 0;
        self.integ_sum = 0.0;
        self.integ_count = 0;
        self.peak_hold_l = -60.0;
        self.peak_hold_r = -60.0;
    }

    pub fn sample_rate(&self) -> f32 {
        self.sample_rate
    }

    pub fn process_block(&mut self, left: &[f32], right: &[f32]) -> LoudnessSnapshot {
        let len = left.len().min(right.len());
        if len == 0 {
            return self.snapshot;
        }
        self.tp_buf_l.clear();
        self.tp_buf_r.clear();
        let cap = len.min(4096);
        self.tp_buf_l.extend_from_slice(&left[..cap]);
        self.tp_buf_r.extend_from_slice(&right[..cap]);

        let mut max_l = 0.0_f32;
        let mut max_r = 0.0_f32;

        for i in 0..len {
            let l = if left[i].is_finite() { left[i] } else { 0.0 };
            let r = if right[i].is_finite() { right[i] } else { 0.0 };
            if l.abs() > max_l {
                max_l = l.abs();
            }
            if r.abs() > max_r {
                max_r = r.abs();
            }

            let kl = self.hp_l.process_sample(self.shelf_l.process_sample(l)) as f64;
            let kr = self.hp_r.process_sample(self.shelf_r.process_sample(r)) as f64;
            self.block_acc += kl * kl + kr * kr;
            self.block_pos += 1;

            if self.block_pos >= self.block_len {
                let mean_sq = self.block_acc / self.block_len as f64;
                self.block_acc = 0.0;
                self.block_pos = 0;
                self.blocks_3s[self.blocks_idx] = mean_sq;
                self.blocks_idx = (self.blocks_idx + 1) % 30;
                if self.blocks_filled < 30 {
                    self.blocks_filled += 1;
                }

                // BS.1770 absolute gate at -70 LUFS
                let block_lufs = energy_to_lufs(mean_sq);
                if block_lufs > -70.0 {
                    self.integ_sum += mean_sq;
                    self.integ_count += 1;
                }
            }
        }

        // True Peak 4x estimation (pad small buffers slightly)
        let tp_l = if self.tp_buf_l.len() >= 24 {
            measure_true_peak_4x_linear(&self.tp_buf_l)
        } else {
            max_l
        };
        let tp_r = if self.tp_buf_r.len() >= 24 {
            measure_true_peak_4x_linear(&self.tp_buf_r)
        } else {
            max_r
        };

        let tp_l_db = lin_to_db(tp_l).clamp(-60.0, 6.0);
        let tp_r_db = lin_to_db(tp_r).clamp(-60.0, 6.0);
        self.peak_hold_l = (self.peak_hold_l - 0.35).max(tp_l_db);
        self.peak_hold_r = (self.peak_hold_r - 0.35).max(tp_r_db);

        // Momentary (last 4 blocks = 400 ms)
        let m_count = self.blocks_filled.min(4);
        let lufs_m = if m_count > 0 {
            let mut sum = 0.0;
            for k in 1..=m_count {
                let idx = (self.blocks_idx + 30 - k) % 30;
                sum += self.blocks_3s[idx];
            }
            energy_to_lufs(sum / m_count as f64)
        } else {
            energy_to_lufs(self.block_acc / self.block_pos.max(1) as f64)
        };

        // Short-term (last 30 blocks = 3 s)
        let s_count = self.blocks_filled;
        let lufs_s = if s_count > 0 {
            let mut sum = 0.0;
            for k in 0..s_count {
                sum += self.blocks_3s[k];
            }
            energy_to_lufs(sum / s_count as f64)
        } else {
            lufs_m
        };

        let lufs_i = if self.integ_count > 0 {
            energy_to_lufs(self.integ_sum / self.integ_count as f64)
        } else {
            -70.0
        };

        self.snapshot = LoudnessSnapshot {
            true_peak_l_dbtp: self.peak_hold_l,
            true_peak_r_dbtp: self.peak_hold_r,
            true_peak_max_dbtp: self.peak_hold_l.max(self.peak_hold_r),
            peak_l_db: lin_to_db(max_l).clamp(-60.0, 6.0),
            peak_r_db: lin_to_db(max_r).clamp(-60.0, 6.0),
            lufs_m,
            lufs_s,
            lufs_i,
        };
        self.snapshot
    }

    pub fn snapshot(&self) -> LoudnessSnapshot {
        self.snapshot
    }
}

#[inline]
fn energy_to_lufs(mean_sq_sum: f64) -> f32 {
    if mean_sq_sum <= 1e-10 {
        -70.0
    } else {
        (-0.691 + 10.0 * mean_sq_sum.log10()) as f32
    }
}
