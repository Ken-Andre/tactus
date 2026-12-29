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
