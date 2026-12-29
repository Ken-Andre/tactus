use serde::{Deserialize, Serialize};

const NOTE_NAMES_FR: [&str; 12] = [
    "Do", "Do#", "Ré", "Ré#", "Mi", "Fa", "Fa#", "Sol", "Sol#", "La", "La#", "Si",
];
const NOTE_NAMES_INTL: [&str; 12] = [
    "C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B",
];

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PitchResult {
    pub freq_hz: f32,
    pub midi_note: u8,
    pub note_name_fr: String,
    pub note_name_intl: String,
    pub octave: i32,
    pub cents_off: f32,
    pub confidence: f32,
    pub voice_range: String,
}

/// Zero-allocation YIN fundamental pitch detector suited to voice & monophonic instruments.
pub struct YinPitchDetector {
    sample_rate: f32,
    max_tau: usize,
    min_tau: usize,
    diff: Vec<f32>,
    cmndf: Vec<f32>,
}

impl YinPitchDetector {
    pub fn new(sample_rate: f32) -> Self {
        let sr = sample_rate.max(8_000.0);
        let min_tau = (sr / 1_100.0).floor() as usize; // ~C6
        let max_tau = (sr / 65.0).ceil() as usize;     // ~C2
        Self {
            sample_rate: sr,
            min_tau: min_tau.max(2),
            max_tau: max_tau.max(16),
            diff: vec![0.0; max_tau + 4],
            cmndf: vec![1.0; max_tau + 4],
        }
    }

    pub fn detect(&mut self, samples: &[f32], threshold: f32) -> Option<PitchResult> {
        let needed = self.max_tau * 2;
        if samples.len() < needed {
            return None;
        }
        let win = self.max_tau;
        self.diff[0] = 0.0;
        self.cmndf[0] = 1.0;

        // Check minimum RMS energy to reject silence.
        let rms: f32 = (samples[..win].iter().map(|s| s * s).sum::<f32>() / win as f32).sqrt();
        if rms < 0.005 {
            return None;
        }

        let mut running_sum = 0.0_f32;
        for tau in 1..=self.max_tau {
            let mut sum = 0.0_f32;
            for i in 0..win {
                let delta = samples[i] - samples[i + tau];
                sum += delta * delta;
            }
            self.diff[tau] = sum;
            running_sum += sum;
            self.cmndf[tau] = if running_sum > 1e-12 {
                sum * tau as f32 / running_sum
            } else {
                1.0
            };
        }

        let mut best_tau = None;
        let thr = threshold.clamp(0.05, 0.35);
        for tau in self.min_tau..self.max_tau {
            if self.cmndf[tau] < thr {
                let mut t = tau;
                while t + 1 < self.max_tau && self.cmndf[t + 1] < self.cmndf[t] {
                    t += 1;
                }
                best_tau = Some(t);
                break;
            }
        }
        let tau = best_tau?;
        let conf = (1.0 - self.cmndf[tau]).clamp(0.0, 1.0);

        // Parabolic interpolation for sub-sample accuracy (< 1 cent).
        let refined = if tau > 1 && tau + 1 < self.max_tau {
            let s0 = self.cmndf[tau - 1];
            let s1 = self.cmndf[tau];
            let s2 = self.cmndf[tau + 1];
            let denom = 2.0 * (2.0 * s1 - s2 - s0);
            if denom.abs() > 1e-6 {
                tau as f32 + (s2 - s0) / denom
            } else {
                tau as f32
            }
        } else {
            tau as f32
        };

        let freq = self.sample_rate / refined.max(1.0);
        Some(freq_to_note(freq, conf))
    }
}

pub fn freq_to_note(freq_hz: f32, confidence: f32) -> PitchResult {
    let f = freq_hz.clamp(20.0, 12_000.0);
    let midi_f = 69.0 + 12.0 * (f / 440.0).log2();
    let midi_round = midi_f.round() as i32;
    let cents = (midi_f - midi_round as f32) * 100.0;
    let pc = midi_round.rem_euclid(12) as usize;
    let octave = (midi_round / 12) - 1;
    PitchResult {
        freq_hz: f,
        midi_note: midi_round.clamp(0, 127) as u8,
        note_name_fr: NOTE_NAMES_FR[pc].to_string(),
        note_name_intl: NOTE_NAMES_INTL[pc].to_string(),
        octave,
        cents_off: cents,
        confidence,
        voice_range: classify_voice_range(f).to_string(),
    }
}

pub fn classify_voice_range(freq_hz: f32) -> &'static str {
    if freq_hz < 130.81 {
        "Basse (E2–E4)"
    } else if freq_hz < 174.61 {
        "Baryton (A2–A4)"
    } else if freq_hz < 220.0 {
        "Ténor (C3–C5)"
    } else if freq_hz < 293.66 {
        "Alto (F3–F5)"
    } else if freq_hz < 392.0 {
        "Mezzo-soprano (A3–A5)"
    } else {
        "Soprano (C4–C6)"
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VoiceMetrics {
    pub vibrato_rate_hz: f32,
    pub vibrato_depth_cents: f32,
    pub stability_pct: f32,
    pub detected_key_fr: String,
}

/// Analyze recent `(midi_float, abs_cents_off)` pitch samples for vibrato, stability, and key.
pub fn analyze_voice_history(history_midi: &[(f32, f32)], update_hz: f32) -> VoiceMetrics {
    let valid: Vec<(f32, f32)> = history_midi
        .iter()
        .copied()
        .filter(|&(m, _)| m >= 30.0 && m.is_finite())
        .collect();
    if valid.len() < 6 {
        return VoiceMetrics {
            vibrato_rate_hz: 0.0,
            vibrato_depth_cents: 0.0,
            stability_pct: 0.0,
            detected_key_fr: "—".into(),
        };
    }

    // Pitch-class histogram -> best major key match
    let mut hist = [0.0_f32; 12];
    let mut in_tune = 0usize;
    for &(m, c) in &valid {
        let pc = (m.round() as i32).rem_euclid(12) as usize;
        hist[pc] += 1.0;
        if c.abs() <= 15.0 {
            in_tune += 1;
        }
    }
    const MAJOR: [usize; 7] = [0, 2, 4, 5, 7, 9, 11];
    let mut best_key = 0usize;
    let mut best_score = -1.0_f32;
    for r in 0..12 {
        let s: f32 = MAJOR.iter().map(|&iv| hist[(r + iv) % 12]).sum();
        if s > best_score {
            best_score = s;
            best_key = r;
        }
    }

    // Vibrato rate & depth on the detrended residual over the latest window (up to 60 samples)
    let tail_start = valid.len().saturating_sub(60);
    let tail = &valid[tail_start..];
    let mean_m = tail.iter().map(|&(m, _)| m).sum::<f32>() / tail.len() as f32;
    let mut dev_sq = 0.0_f32;
    let mut crossings = 0usize;
    let mut prev_sign = tail[0].0 - mean_m;
    for &(m, _) in &tail[1..] {
        let d = m - mean_m;
        dev_sq += d * d;
        if (prev_sign <= 0.0 && d > 0.0) || (prev_sign >= 0.0 && d < 0.0) {
            crossings += 1;
        }
        prev_sign = d;
    }
    let dur_s = (tail.len() as f32 / update_hz.max(1.0)).max(0.1);
    let vibrato_rate_hz = (crossings as f32 * 0.5) / dur_s;
    let rms_semi = (dev_sq / (tail.len() - 1).max(1) as f32).sqrt();
    let vibrato_depth_cents = (rms_semi * 1.4142 * 100.0).clamp(0.0, 250.0);
    let stability_pct = (in_tune as f32 / valid.len() as f32 * 100.0).clamp(0.0, 100.0);

    VoiceMetrics {
        vibrato_rate_hz: if vibrato_depth_cents >= 6.0 {
            vibrato_rate_hz.clamp(0.0, 14.0)
        } else {
            0.0
        },
        vibrato_depth_cents,
        stability_pct,
        detected_key_fr: format!("{} majeur", NOTE_NAMES_FR[best_key]),
    }
}

/// Stereo phase correlation `(-1.0 .. +1.0)` and L/R energy balance `(-1.0 .. +1.0)`.
pub fn stereo_phase_correlation(left: &[f32], right: &[f32]) -> (f32, f32) {
    let n = left.len().min(right.len());
    if n == 0 {
        return (1.0, 0.0);
    }
    let mut num = 0.0_f64;
    let mut den_l = 0.0_f64;
    let mut den_r = 0.0_f64;
    for i in 0..n {
        let l = if left[i].is_finite() { left[i] as f64 } else { 0.0 };
        let r = if right[i].is_finite() { right[i] as f64 } else { 0.0 };
        num += l * r;
        den_l += l * l;
        den_r += r * r;
    }
    let denom = (den_l * den_r).sqrt();
    let corr = if denom > 1e-12 {
        (num / denom).clamp(-1.0, 1.0) as f32
    } else {
        1.0
    };
    let rms_l = (den_l / n as f64).sqrt();
    let rms_r = (den_r / n as f64).sqrt();
    let bal_den = rms_l + rms_r;
    let balance = if bal_den > 1e-9 {
        ((rms_r - rms_l) / bal_den).clamp(-1.0, 1.0) as f32
    } else {
        0.0
    };
    (corr, balance)
}
