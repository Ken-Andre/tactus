//! ITU-R BS.1770-4 Loudness (LUFS-M, LUFS-S, double-gated LUFS-I, LRA) + Stereo 4x True-Peak (dBTP).

use serde::{Deserialize, Serialize};

use crate::biquad::{Biquad, BiquadKind};
use crate::dynamics::measure_true_peak_4x_linear;
use crate::lin_to_db;

const HIST_BINS: usize = 160; // -70.0 .. +10.0 LUFS @ 0.5 LU resolution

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
    pub lra_lu: f32,
}

/// Real-time stereo BS.1770-4 K-weighted loudness (absolute -70 LUFS + relative -10 LU gates) & 4x True-Peak meter.
pub struct LoudnessMeter {
    sample_rate: f32,
    shelf_l: Biquad,
    shelf_r: Biquad,
    hp_l: Biquad,
    hp_r: Biquad,
    block_len: usize, // 100 ms sub-block
    block_acc: f64,
    block_pos: usize,
    blocks_3s: [f64; 30],
    blocks_idx: usize,
    blocks_filled: usize,
    // Fixed zero-alloc histograms for 400 ms gating blocks (75% overlap = emitted every 100 ms)
    hist_count: [u64; HIST_BINS],
    hist_energy: [f64; HIST_BINS],
    // Recent samples for 4x True-Peak estimator
    tp_buf_l: Vec<f32>,
    tp_buf_r: Vec<f32>,
    snapshot: LoudnessSnapshot,
    // Sticky true-peak hold (cleared ONLY on reset())
    peak_hold_l: f32,
    peak_hold_r: f32,
    // Live decaying bar display peaks
    bar_l_db: f32,
    bar_r_db: f32,
}

impl LoudnessMeter {
    pub fn new(sample_rate: f32) -> Self {
        let sr = sample_rate.max(8_000.0);
        let mut shelf_l = Biquad::identity();
        let mut shelf_r = Biquad::identity();
        let mut hp_l = Biquad::identity();
        let mut hp_r = Biquad::identity();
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
            hist_count: [0; HIST_BINS],
            hist_energy: [0.0; HIST_BINS],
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
                lra_lu: 0.0,
            },
            peak_hold_l: -60.0,
            peak_hold_r: -60.0,
            bar_l_db: -60.0,
            bar_r_db: -60.0,
        }
    }

    pub fn set_sample_rate(&mut self, sample_rate: f32) {
        let sr = sample_rate.max(8_000.0);
        if (sr - self.sample_rate).abs() < 1.0 {
            return;
        }
        self.sample_rate = sr;
        self.block_len = ((sr * 0.1) as usize).max(64);
        self.shelf_l.set_params(BiquadKind::HighShelf, sr, 1681.974, 0.7071, 3.999);
        self.shelf_r.set_params(BiquadKind::HighShelf, sr, 1681.974, 0.7071, 3.999);
        self.hp_l.set_params(BiquadKind::HighPass, sr, 38.135, 0.5003, 0.0);
        self.hp_r.set_params(BiquadKind::HighPass, sr, 38.135, 0.5003, 0.0);
    }

    pub fn reset(&mut self) {
        self.block_acc = 0.0;
        self.block_pos = 0;
        self.blocks_3s = [0.0; 30];
        self.blocks_idx = 0;
        self.blocks_filled = 0;
        self.hist_count = [0; HIST_BINS];
        self.hist_energy = [0.0; HIST_BINS];
        self.peak_hold_l = -60.0;
        self.peak_hold_r = -60.0;
        self.bar_l_db = -60.0;
        self.bar_r_db = -60.0;
        self.snapshot = LoudnessSnapshot {
            true_peak_l_dbtp: -60.0,
            true_peak_r_dbtp: -60.0,
            true_peak_max_dbtp: -60.0,
            peak_l_db: -60.0,
            peak_r_db: -60.0,
            lufs_m: -70.0,
            lufs_s: -70.0,
            lufs_i: -70.0,
            lra_lu: 0.0,
        };
    }

    pub fn decay_bars(&mut self, db_step: f32) -> LoudnessSnapshot {
        self.bar_l_db = (self.bar_l_db - db_step).max(-60.0);
        self.bar_r_db = (self.bar_r_db - db_step).max(-60.0);
        self.snapshot.peak_l_db = self.bar_l_db;
        self.snapshot.peak_r_db = self.bar_r_db;
        self.snapshot.lufs_m = (self.snapshot.lufs_m - db_step * 0.5).max(-70.0);
        self.snapshot
    }

    pub fn sample_rate(&self) -> f32 {
        self.sample_rate
    }

    fn record_gated_block(&mut self, mean_sq_sum: f64) {
        let lufs = energy_to_lufs(mean_sq_sum);
        if lufs <= -70.0 {
            return;
        }
        let bin = (((lufs + 70.0) * 2.0).floor() as isize).clamp(0, HIST_BINS as isize - 1) as usize;
        self.hist_count[bin] += 1;
        self.hist_energy[bin] += mean_sq_sum;
    }

    fn compute_integrated_and_lra(&self) -> (f32, f32) {
        let mut abs_count = 0u64;
        let mut abs_energy = 0.0_f64;
        for i in 0..HIST_BINS {
            abs_count += self.hist_count[i];
            abs_energy += self.hist_energy[i];
        }
        if abs_count == 0 {
            return (-70.0, 0.0);
        }
        let ungated = energy_to_lufs(abs_energy / abs_count as f64);
        let rel_gate = ungated - 10.0;
        let min_bin = (((rel_gate + 70.0) * 2.0).ceil() as isize).clamp(0, HIST_BINS as isize - 1) as usize;
        let mut rel_count = 0u64;
        let mut rel_energy = 0.0_f64;
        for i in min_bin..HIST_BINS {
            rel_count += self.hist_count[i];
            rel_energy += self.hist_energy[i];
        }
        let lufs_i = if rel_count > 0 {
            energy_to_lufs(rel_energy / rel_count as f64)
        } else {
            ungated
        };

        // LRA (LU): 95th - 10th percentile above -20 LU relative gate
        let lra_gate = lufs_i - 20.0;
        let lra_min = (((lra_gate + 70.0) * 2.0).ceil() as isize).clamp(0, HIST_BINS as isize - 1) as usize;
        let mut lra_total = 0u64;
        for i in lra_min..HIST_BINS {
            lra_total += self.hist_count[i];
        }
        let lra_lu = if lra_total >= 4 {
            let target_10 = (lra_total as f64 * 0.10) as u64;
            let target_95 = (lra_total as f64 * 0.95) as u64;
            let mut acc = 0u64;
            let mut p10 = lufs_i;
            let mut p95 = lufs_i;
            let mut got10 = false;
            for i in lra_min..HIST_BINS {
                acc += self.hist_count[i];
                let lv = -70.0 + i as f32 * 0.5;
                if !got10 && acc >= target_10 {
                    p10 = lv;
                    got10 = true;
                }
                if acc >= target_95 {
                    p95 = lv;
                    break;
                }
            }
            (p95 - p10).max(0.0)
        } else {
            0.0
        };
        (lufs_i, lra_lu)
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
            if l.abs() > max_l { max_l = l.abs(); }
            if r.abs() > max_r { max_r = r.abs(); }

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
                // 400 ms block (4 overlapping 100 ms sub-blocks = 75% overlap per BS.1770-4)
                let m_cnt = self.blocks_filled.min(4);
                if m_cnt == 4 {
                    let mut sum4 = 0.0;
                    for k in 1..=4 {
                        sum4 += self.blocks_3s[(self.blocks_idx + 30 - k) % 30];
                    }
                    self.record_gated_block(sum4 * 0.25);
                }
            }
        }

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
        // Sticky True-Peak Hold (only cleared by reset())
        self.peak_hold_l = self.peak_hold_l.max(tp_l_db);
        self.peak_hold_r = self.peak_hold_r.max(tp_r_db);
        // Smooth live bars
        let cur_l = lin_to_db(max_l).clamp(-60.0, 6.0);
        let cur_r = lin_to_db(max_r).clamp(-60.0, 6.0);
        self.bar_l_db = cur_l.max(self.bar_l_db - 1.2);
        self.bar_r_db = cur_r.max(self.bar_r_db - 1.2);

        let m_count = self.blocks_filled.min(4);
        let lufs_m = if m_count > 0 {
            let mut sum = 0.0;
            for k in 1..=m_count {
                sum += self.blocks_3s[(self.blocks_idx + 30 - k) % 30];
            }
            energy_to_lufs(sum / m_count as f64)
        } else {
            energy_to_lufs(self.block_acc / self.block_pos.max(1) as f64)
        };

        let s_count = self.blocks_filled;
        let lufs_s = if s_count > 0 {
            let sum: f64 = self.blocks_3s[..s_count].iter().sum();
            energy_to_lufs(sum / s_count as f64)
        } else {
            lufs_m
        };

        let (lufs_i, lra_lu) = self.compute_integrated_and_lra();

        self.snapshot = LoudnessSnapshot {
            true_peak_l_dbtp: self.peak_hold_l,
            true_peak_r_dbtp: self.peak_hold_r,
            true_peak_max_dbtp: self.peak_hold_l.max(self.peak_hold_r),
            peak_l_db: self.bar_l_db,
            peak_r_db: self.bar_r_db,
            lufs_m,
            lufs_s,
            lufs_i,
            lra_lu,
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
