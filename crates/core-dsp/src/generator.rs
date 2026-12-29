use std::f32::consts::TAU;

use serde::{Deserialize, Serialize};

use crate::db_to_lin;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum SignalKind {
    PinkNoise,
    WhiteNoise,
    Sine,
    Sweep,
    PolarityPulse,
}

impl SignalKind {
    pub fn from_index(i: i32) -> Self {
        match i {
            1 => Self::WhiteNoise,
            2 => Self::Sine,
            3 => Self::Sweep,
            4 => Self::PolarityPulse,
            _ => Self::PinkNoise,
        }
    }
}

/// Zero-allocation calibrated test-signal generator.
pub struct SignalGenerator {
    sample_rate: f32,
    phase: f32,
    freq_hz: f32,
    gain_lin: f32,
    kind: SignalKind,
    rng: u32,
    pink: [f32; 3],
    pos: usize,
}

impl SignalGenerator {
    pub fn new(sample_rate: f32) -> Self {
        Self {
            sample_rate: sample_rate.max(8_000.0),
            phase: 0.0,
            freq_hz: 1000.0,
            gain_lin: db_to_lin(-20.0),
            kind: SignalKind::PinkNoise,
            rng: 0x1357_9BDF,
            pink: [0.0; 3],
            pos: 0,
        }
    }

    pub fn configure(&mut self, kind: SignalKind, freq_hz: f32, level_dbfs: f32) {
        self.kind = kind;
        self.freq_hz = freq_hz.clamp(20.0, self.sample_rate * 0.46);
        self.gain_lin = db_to_lin(level_dbfs.clamp(-60.0, 0.0));
    }

    pub fn reset(&mut self) {
        self.phase = 0.0;
        self.pos = 0;
        self.pink = [0.0; 3];
    }

    #[inline]
    fn next_white(&mut self) -> f32 {
        let mut x = self.rng;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.rng = x;
        (x as f32 / u32::MAX as f32) * 2.0 - 1.0
    }

    #[inline]
    pub fn next_sample(&mut self) -> f32 {
        let raw = match self.kind {
            SignalKind::Sine => {
                let s = (self.phase * TAU).sin();
                self.phase = (self.phase + self.freq_hz / self.sample_rate).fract();
                s
            }
            SignalKind::WhiteNoise => self.next_white() * 0.5,
            SignalKind::PinkNoise => {
                let w = self.next_white() * 0.25;
                self.pink[0] = 0.997 * self.pink[0] + w * 0.029;
                self.pink[1] = 0.985 * self.pink[1] + w * 0.032;
                self.pink[2] = 0.950 * self.pink[2] + w * 0.048;
                (self.pink[0] + self.pink[1] + self.pink[2] + w * 0.28) * 1.4
            }
            SignalKind::Sweep => {
                let frac = (self.pos as f32 / (self.sample_rate * 4.0)).fract();
                let f = 20.0 * (1000.0_f32).powf(frac);
                self.pos = self.pos.wrapping_add(1);
                let s = (self.phase * TAU).sin();
                self.phase = (self.phase + f / self.sample_rate).fract();
                s
            }
            SignalKind::PolarityPulse => {
                let period = (self.sample_rate * 0.5) as usize;
                let p = self.pos % period.max(1);
                self.pos = self.pos.wrapping_add(1);
                if p < 24 {
                    (1.0 - p as f32 / 24.0).powi(2)
                } else {
                    0.0
                }
            }
        };
        raw * self.gain_lin
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TimeSignature {
    TwoFour,
    ThreeFour,
    FourFour,
    SixEight,
}

impl TimeSignature {
    pub fn from_index(i: i32) -> Self {
        match i {
            0 => Self::TwoFour,
            1 => Self::ThreeFour,
            2 => Self::FourFour,
            _ => Self::SixEight,
        }
    }

    pub fn beats_per_bar(self) -> usize {
        match self {
            Self::TwoFour => 2,
            Self::ThreeFour => 3,
            Self::FourFour => 4,
            Self::SixEight => 6,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Subdivision {
    Quarter,
    Eighth,
    Triplet,
}

impl Subdivision {
    pub fn from_index(i: i32) -> Self {
        match i {
            1 => Self::Eighth,
            2 => Self::Triplet,
            _ => Self::Quarter,
        }
    }

    pub fn ticks_per_beat(self) -> usize {
        match self {
            Self::Quarter => 1,
            Self::Eighth => 2,
            Self::Triplet => 3,
        }
    }
}

/// Crisp sample-accurate metronome with compound 6/8 secondary accent (beat 4) & subdivisions.
pub struct MetronomeEngine {
    sample_rate: f32,
    bpm: f32,
    sig: TimeSignature,
    subdiv: Subdivision,
    sample_in_tick: usize,
    beat_index: usize,
    sub_index: usize,
    click_env: f32,
    click_freq: f32,
    click_phase: f32,
    active: bool,
}

impl MetronomeEngine {
    pub fn new(sample_rate: f32) -> Self {
        Self {
            sample_rate: sample_rate.max(8_000.0),
            bpm: 96.0,
            sig: TimeSignature::SixEight,
            subdiv: Subdivision::Eighth,
            sample_in_tick: 0,
            beat_index: 0,
            sub_index: 0,
            click_env: 0.0,
            click_freq: 1400.0,
            click_phase: 0.0,
            active: false,
        }
    }

    pub fn configure(&mut self, active: bool, bpm: f32, sig: TimeSignature) {
        self.configure_full(active, bpm, sig, self.subdiv);
    }

    pub fn configure_full(
        &mut self,
        active: bool,
        bpm: f32,
        sig: TimeSignature,
        subdiv: Subdivision,
    ) {
        let was_active = self.active;
        self.active = active;
        self.bpm = bpm.clamp(40.0, 220.0);
        self.sig = sig;
        self.subdiv = subdiv;
        if active && !was_active {
            self.sample_in_tick = 0;
            self.beat_index = 0;
            self.sub_index = 0;
            self.trigger_click(2);
        }
    }

    /// level: 2 = beat 1 (vermilion), 1 = secondary accent (6/8 beat 4), 0 = normal beat, 3 = subdivision
    fn trigger_click(&mut self, level: u8) {
        match level {
            2 => {
                self.click_env = 0.90;
                self.click_freq = 1760.0;
            }
            1 => {
                self.click_env = 0.70;
                self.click_freq = 1396.9;
            }
            0 => {
                self.click_env = 0.48;
                self.click_freq = 1046.5;
            }
            _ => {
                self.click_env = 0.20;
                self.click_freq = 2093.0;
            }
        }
        self.click_phase = 0.0;
    }

    pub fn current_beat(&self) -> usize {
        self.beat_index
    }

    #[inline]
    pub fn next_sample(&mut self) -> f32 {
        if !self.active {
            return 0.0;
        }
        let ticks = self.subdiv.ticks_per_beat();
        let spb = ((60.0 / self.bpm) * self.sample_rate).round().max(200.0);
        let spt = (spb / ticks as f32).round().max(100.0) as usize;
        self.sample_in_tick += 1;
        if self.sample_in_tick >= spt {
            self.sample_in_tick = 0;
            self.sub_index = (self.sub_index + 1) % ticks;
            if self.sub_index == 0 {
                self.beat_index = (self.beat_index + 1) % self.sig.beats_per_bar();
                let lvl = if self.beat_index == 0 {
                    2
                } else if self.sig == TimeSignature::SixEight && self.beat_index == 3 {
                    1
                } else {
                    0
                };
                self.trigger_click(lvl);
            } else {
                self.trigger_click(3);
            }
        }
        let s = (self.click_phase * TAU).sin() * self.click_env;
        self.click_phase = (self.click_phase + self.click_freq / self.sample_rate).fract();
        self.click_env *= (-1.0 / (0.011 * self.sample_rate)).exp();
        s * 0.50
    }
}

/// Polyphonic warm harmonic chord/note audition synth (up to 6 simultaneous voices).
pub struct ChordSynth {
    sample_rate: f32,
    freqs: [f32; 6],
    phases: [f32; 6],
    count: usize,
    env: f32,
}

impl ChordSynth {
    pub fn new(sample_rate: f32) -> Self {
        Self {
            sample_rate: sample_rate.max(8_000.0),
            freqs: [0.0; 6],
            phases: [0.0; 6],
            count: 0,
            env: 0.0,
        }
    }

    pub fn trigger(&mut self, freqs_hz: &[f32]) {
        self.count = freqs_hz.len().min(6);
        for i in 0..self.count {
            self.freqs[i] = freqs_hz[i].clamp(50.0, 4_000.0);
            self.phases[i] = 0.0;
        }
        self.env = 0.9;
    }

    #[inline]
    pub fn next_sample(&mut self) -> f32 {
        if self.count == 0 || self.env < 1e-4 {
            return 0.0;
        }
        let mut sum = 0.0_f32;
        for i in 0..self.count {
            let p = self.phases[i];
            let s = (p * TAU).sin() * 0.72 + (p * 2.0 * TAU).sin() * 0.20 + (p * 3.0 * TAU).sin() * 0.08;
            sum += s;
            self.phases[i] = (p + self.freqs[i] / self.sample_rate).fract();
        }
        self.env *= (-1.0 / (0.85 * self.sample_rate)).exp();
        (sum / self.count.max(1) as f32) * self.env * 0.36
    }
}

/// Continuous warm harmonic drone locked to a Circle-of-Fifths tonic (e.g. D2 = 73.42 Hz).
pub struct DroneSynth {
    sample_rate: f32,
    active: bool,
    base_freq_hz: f32,
    phase_root: f32,
    phase_fifth: f32,
    phase_oct: f32,
    gain: f32,
}

impl DroneSynth {
    pub fn new(sample_rate: f32) -> Self {
        Self {
            sample_rate: sample_rate.max(8_000.0),
            active: false,
            base_freq_hz: 73.416, // D2
            phase_root: 0.0,
            phase_fifth: 0.0,
            phase_oct: 0.0,
            gain: 0.0,
        }
    }

    pub fn configure(&mut self, active: bool, freq_hz: f32) {
        self.active = active;
        self.base_freq_hz = freq_hz.clamp(45.0, 260.0);
    }

    #[inline]
    pub fn next_sample(&mut self) -> f32 {
        let target = if self.active { 0.22 } else { 0.0 };
        self.gain += (target - self.gain) * 0.002;
        if self.gain < 1e-4 {
            return 0.0;
        }
        let f = self.base_freq_hz;
        let s1 = (self.phase_root * TAU).sin() * 0.58 + (self.phase_root * 2.0 * TAU).sin() * 0.14;
        let s2 = (self.phase_fifth * TAU).sin() * 0.18;
        let s3 = (self.phase_oct * TAU).sin() * 0.10;
        self.phase_root = (self.phase_root + f / self.sample_rate).fract();
        self.phase_fifth = (self.phase_fifth + (f * 1.498_307) / self.sample_rate).fract();
        self.phase_oct = (self.phase_oct + (f * 2.0) / self.sample_rate).fract();
        (s1 + s2 + s3) * self.gain
    }
}

/// Guided vocalise generator locked to the singer's measured tessiture MIDI range.
pub struct VocalisePlayer {
    sample_rate: f32,
    active: bool,
    program: usize, // 0=Sirène, 1=Gamme sur « ou », 2=Arpège majeur, 3=Trille de lèvres
    low_midi: f32,
    high_midi: f32,
    pos_s: f32,
    duration_s: f32,
    phase: f32,
    current_freq_hz: f32,
}

impl VocalisePlayer {
    pub fn new(sample_rate: f32) -> Self {
        Self {
            sample_rate: sample_rate.max(8_000.0),
            active: false,
            program: 0,
            low_midi: 48.0,  // C3
            high_midi: 60.0, // C4
            pos_s: 0.0,
            duration_s: 8.0,
            phase: 0.0,
            current_freq_hz: 220.0,
        }
    }

    pub fn start(&mut self, program: usize, low_midi: f32, high_midi: f32) {
        self.program = program % 4;
        self.low_midi = low_midi.clamp(36.0, 72.0);
        self.high_midi = high_midi.max(self.low_midi + 7.0).clamp(48.0, 84.0);
        self.pos_s = 0.0;
        self.duration_s = match self.program {
            0 => 8.0,
            1 => 8.0,
            2 => 6.4,
            _ => 6.0,
        };
        self.active = true;
    }

    pub fn stop(&mut self) {
        self.active = false;
    }

    pub fn is_active(&self) -> bool {
        self.active
    }

    pub fn current_freq_hz(&self) -> f32 {
        self.current_freq_hz
    }

    #[inline]
    pub fn next_sample(&mut self) -> f32 {
        if !self.active {
            return 0.0;
        }
        let t = self.pos_s / self.duration_s;
        if t >= 1.0 {
            self.active = false;
            return 0.0;
        }
        let midi = match self.program {
            0 => {
                // Sirène ascendante puis descendante fluide
                let tri = if t < 0.5 { t * 2.0 } else { (1.0 - t) * 2.0 };
                self.low_midi + (self.high_midi - self.low_midi) * tri
            }
            1 => {
                // Gamme majeure 1-2-3-4-5-4-3-2-1
                const SCALE: [f32; 9] = [0.0, 2.0, 4.0, 5.0, 7.0, 5.0, 4.0, 2.0, 0.0];
                let idx = ((t * SCALE.len() as f32).floor() as usize).min(SCALE.len() - 1);
                self.low_midi + SCALE[idx]
            }
            2 => {
                // Arpège majeur 1-3-5-8-5-3-1
                const ARP: [f32; 8] = [0.0, 4.0, 7.0, 12.0, 12.0, 7.0, 4.0, 0.0];
                let idx = ((t * ARP.len() as f32).floor() as usize).min(ARP.len() - 1);
                self.low_midi + ARP[idx]
            }
            _ => {
                // Trille de lèvres (ondulation rapide autour de la quinte)
                let base = self.low_midi + 7.0 * (if t < 0.5 { t * 2.0 } else { 2.0 - t * 2.0 });
                base + (self.pos_s * TAU * 16.0).sin() * 0.35
            }
        };

        let freq = 440.0 * 2.0_f32.powf((midi - 69.0) / 12.0);
        self.current_freq_hz = freq;
        let fade = (t * 25.0).min(1.0) * ((1.0 - t) * 25.0).min(1.0);
        let s = (self.phase * TAU).sin() * 0.72 + (self.phase * 2.0 * TAU).sin() * 0.18;
        self.phase = (self.phase + freq / self.sample_rate).fract();
        self.pos_s += 1.0 / self.sample_rate;
        s * fade * 0.28
    }
}
