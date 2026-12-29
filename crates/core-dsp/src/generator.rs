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

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ChannelRoute {
    Stereo,
    LeftOnly,
    RightOnly,
    InvertRight,
}

impl ChannelRoute {
    pub fn from_index(i: i32) -> Self {
        match i {
            1 => Self::LeftOnly,
            2 => Self::RightOnly,
            3 => Self::InvertRight,
            _ => Self::Stereo,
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
    route: ChannelRoute,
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
            route: ChannelRoute::Stereo,
            rng: 0x1357_9BDF,
            pink: [0.0; 3],
            pos: 0,
        }
    }

    pub fn set_route(&mut self, route: ChannelRoute) {
        self.route = route;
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
            SignalKind::WhiteNoise => self.next_white(),
            SignalKind::PinkNoise => {
                let w = self.next_white() * 0.25;
                self.pink[0] = 0.997 * self.pink[0] + w * 0.029;
                self.pink[1] = 0.985 * self.pink[1] + w * 0.032;
                self.pink[2] = 0.950 * self.pink[2] + w * 0.048;
                ((self.pink[0] + self.pink[1] + self.pink[2] + w * 0.28) * 3.1).clamp(-1.0, 1.0)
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

    #[inline]
    pub fn next_stereo(&mut self) -> (f32, f32) {
        let s = self.next_sample();
        match self.route {
            ChannelRoute::Stereo => (s, s),
            ChannelRoute::LeftOnly => (s, 0.0),
            ChannelRoute::RightOnly => (0.0, s),
            ChannelRoute::InvertRight => (s, -s),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TimeSignature {
    TwoFour,
    ThreeFour,
    FourFour,
    SixEight,
    FiveFour,
    SevenEight,
}

impl TimeSignature {
    pub fn from_index(i: i32) -> Self {
        match i {
            0 => Self::TwoFour,
            1 => Self::ThreeFour,
            2 => Self::FourFour,
            3 => Self::SixEight,
            4 => Self::FiveFour,
            5 => Self::SevenEight,
            _ => Self::SixEight,
        }
    }

    pub fn beats_per_bar(self) -> usize {
        match self {
            Self::TwoFour => 2,
            Self::ThreeFour => 3,
            Self::FourFour => 4,
            Self::SixEight => 6,
            Self::FiveFour => 5,
            Self::SevenEight => 7,
        }
    }
}

pub fn tempo_marking_fr(bpm: f32) -> &'static str {
    if bpm < 60.0 {
        "Largo"
    } else if bpm < 76.0 {
        "Adagio"
    } else if bpm < 100.0 {
        "Andante"
    } else if bpm < 118.0 {
        "Moderato"
    } else if bpm < 144.0 {
        "Allegro"
    } else if bpm < 172.0 {
        "Vivace"
    } else {
        "Presto"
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

/// Crisp sample-accurate metronome with compound 6/8, 5/4, 7/8, custom accents, speed trainer & gap mode.
pub struct MetronomeEngine {
    sample_rate: f32,
    bpm: f32,
    sig: TimeSignature,
    subdiv: Subdivision,
    sample_in_tick: usize,
    beat_index: usize,
    sub_index: usize,
    bar_count: u32,
    beat_accents: [u8; 8], // 0=Muet, 1=Normal, 2=Moyen, 3=Fort
    trainer_enabled: bool,
    trainer_step_bpm: f32,
    trainer_every_bars: u32,
    trainer_target_bpm: f32,
    gap_play_bars: u32,
    gap_mute_bars: u32,
    gap_muted_now: bool,
    click_env: f32,
    click_freq: f32,
    click_phase: f32,
    active: bool,
}

impl MetronomeEngine {
    pub fn default_accents(sig: TimeSignature) -> [u8; 8] {
        let mut a = [1u8; 8];
        a[0] = 3;
        match sig {
            TimeSignature::SixEight => a[3] = 2,
            TimeSignature::FiveFour => a[3] = 2,
            TimeSignature::SevenEight => {
                a[2] = 2;
                a[4] = 2;
            }
            _ => {}
        }
        a
    }

    pub fn new(sample_rate: f32) -> Self {
        Self {
            sample_rate: sample_rate.max(8_000.0),
            bpm: 96.0,
            sig: TimeSignature::SixEight,
            subdiv: Subdivision::Eighth,
            sample_in_tick: 0,
            beat_index: 0,
            sub_index: 0,
            bar_count: 1,
            beat_accents: Self::default_accents(TimeSignature::SixEight),
            trainer_enabled: false,
            trainer_step_bpm: 2.0,
            trainer_every_bars: 4,
            trainer_target_bpm: 132.0,
            gap_play_bars: 3,
            gap_mute_bars: 0,
            gap_muted_now: false,
            click_env: 0.0,
            click_freq: 1400.0,
            click_phase: 0.0,
            active: false,
        }
    }

    pub fn set_beat_accents(&mut self, accents: [u8; 8]) {
        self.beat_accents = accents;
    }

    pub fn set_trainer(
        &mut self,
        enabled: bool,
        step_bpm: f32,
        every_bars: u32,
        target_bpm: f32,
        gap_play_bars: u32,
        gap_mute_bars: u32,
    ) {
        self.trainer_enabled = enabled;
        self.trainer_step_bpm = step_bpm.clamp(1.0, 20.0);
        self.trainer_every_bars = every_bars.clamp(1, 32);
        self.trainer_target_bpm = target_bpm.clamp(40.0, 220.0);
        self.gap_play_bars = gap_play_bars.clamp(1, 16);
        self.gap_mute_bars = gap_mute_bars.min(8);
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
        let sig_changed = self.sig != sig;
        self.active = active;
        self.bpm = bpm.clamp(40.0, 220.0);
        self.sig = sig;
        self.subdiv = subdiv;
        if sig_changed {
            self.beat_accents = Self::default_accents(sig);
            self.beat_index %= sig.beats_per_bar();
        }
        if active && !was_active {
            self.sample_in_tick = 0;
            self.beat_index = 0;
            self.sub_index = 0;
            self.bar_count = 1;
            self.gap_muted_now = false;
            self.trigger_beat_accent(self.beat_accents[0]);
        }
    }

    /// level: 3=Fort (beat 1), 2=Moyen, 1=Normal, 0=Muet, 4=Subdivision
    fn trigger_beat_accent(&mut self, level: u8) {
        if self.gap_muted_now {
            self.click_env = 0.0;
            return;
        }
        match level {
            0 => {
                self.click_env = 0.0;
                return;
            }
            3 => {
                self.click_env = 0.90;
                self.click_freq = 1760.0;
            }
            2 => {
                self.click_env = 0.70;
                self.click_freq = 1396.9;
            }
            1 => {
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

    pub fn current_bar(&self) -> u32 {
        self.bar_count
    }

    pub fn current_bpm(&self) -> f32 {
        self.bpm
    }

    pub fn is_gap_muted(&self) -> bool {
        self.gap_muted_now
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
                if self.beat_index == 0 {
                    let completed = self.bar_count;
                    self.bar_count = self.bar_count.saturating_add(1);
                    if self.trainer_enabled
                        && self.trainer_every_bars > 0
                        && completed % self.trainer_every_bars == 0
                        && self.bpm < self.trainer_target_bpm
                    {
                        self.bpm = (self.bpm + self.trainer_step_bpm).min(self.trainer_target_bpm);
                    }
                    if self.gap_mute_bars > 0 {
                        let cycle = self.gap_play_bars + self.gap_mute_bars;
                        let phase_bar = (self.bar_count.saturating_sub(1)) % cycle;
                        self.gap_muted_now = phase_bar >= self.gap_play_bars;
                    } else {
                        self.gap_muted_now = false;
                    }
                }
                let lvl = self.beat_accents[self.beat_index.min(7)];
                self.trigger_beat_accent(lvl);
            } else {
                self.trigger_beat_accent(4);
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
    gain: f32,
}

impl DroneSynth {
    pub fn new(sample_rate: f32) -> Self {
        Self {
            sample_rate: sample_rate.max(8_000.0),
            active: false,
            base_freq_hz: 73.416, // D2
            phase_root: 0.0,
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
        let p = self.phase_root;
        let s = (p * TAU).sin() * 0.66
            + (p * 2.0 * TAU).sin() * 0.20
            + (p * 3.0 * TAU).sin() * 0.10
            + (p * 4.0 * TAU).sin() * 0.04;
        self.phase_root = (p + self.base_freq_hz / self.sample_rate).fract();
        s * self.gain
    }
}

/// Guided vocalise generator (8 exercises) locked to the singer's measured tessiture MIDI range.
pub struct VocalisePlayer {
    sample_rate: f32,
    active: bool,
    program: usize, // 0..7
    low_midi: f32,
    high_midi: f32,
    pos_s: f32,
    duration_s: f32,
    looping: bool,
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
            looping: false,
            phase: 0.0,
            current_freq_hz: 220.0,
        }
    }

    pub fn start(&mut self, program: usize, low_midi: f32, high_midi: f32) {
        self.start_with_options(program, low_midi, high_midi, 96.0, false);
    }

    pub fn start_with_options(
        &mut self,
        program: usize,
        low_midi: f32,
        high_midi: f32,
        tempo_bpm: f32,
        looping: bool,
    ) {
        self.program = program % 8;
        self.low_midi = low_midi.clamp(36.0, 72.0);
        self.high_midi = high_midi.max(self.low_midi + 7.0).clamp(48.0, 84.0);
        self.pos_s = 0.0;
        let base_dur = match self.program {
            0 => 8.0,
            1 => 8.0,
            2 => 6.4,
            3 => 6.0,
            4 => 7.2,
            5 => 6.8,
            6 => 7.6,
            _ => 8.4,
        };
        let scale = (96.0 / tempo_bpm.clamp(50.0, 160.0)).clamp(0.55, 1.9);
        self.duration_s = base_dur * scale;
        self.looping = looping;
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

    pub fn progress_frac(&self) -> f32 {
        if !self.active {
            0.0
        } else {
            (self.pos_s / self.duration_s.max(0.1)).clamp(0.0, 1.0)
        }
    }

    #[inline]
    pub fn next_sample(&mut self) -> f32 {
        if !self.active {
            return 0.0;
        }
        let mut t = self.pos_s / self.duration_s.max(0.1);
        if t >= 1.0 {
            if self.looping {
                self.pos_s = 0.0;
                t = 0.0;
            } else {
                self.active = false;
                return 0.0;
            }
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
            3 => {
                // Trille de lèvres (ondulation rapide autour de la quinte)
                let base = self.low_midi + 7.0 * (if t < 0.5 { t * 2.0 } else { 2.0 - t * 2.0 });
                base + (self.pos_s * TAU * 16.0).sin() * 0.35
            }
            4 => {
                // Tierces brisées 1-3-2-4-3-5-4-6-5-3-1
                const PAT: [f32; 11] = [0.0, 4.0, 2.0, 5.0, 4.0, 7.0, 5.0, 9.0, 7.0, 4.0, 0.0];
                let idx = ((t * PAT.len() as f32).floor() as usize).min(PAT.len() - 1);
                self.low_midi + PAT[idx]
            }
            5 => {
                // Quinte tenue + staccato 5-5-5-3-1
                const PAT: [f32; 8] = [7.0, 7.0, 7.0, 7.0, 7.0, 4.0, 2.0, 0.0];
                let idx = ((t * PAT.len() as f32).floor() as usize).min(PAT.len() - 1);
                self.low_midi + PAT[idx]
            }
            6 => {
                // Octave et neuvième 1-5-8-9-8-5-1
                const PAT: [f32; 7] = [0.0, 7.0, 12.0, 14.0, 12.0, 7.0, 0.0];
                let idx = ((t * PAT.len() as f32).floor() as usize).min(PAT.len() - 1);
                self.low_midi + PAT[idx]
            }
            _ => {
                // Chromatique lent 0..7..0
                const PAT: [f32; 15] = [
                    0.0, 1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 6.0, 5.0, 4.0, 3.0, 2.0, 1.0, 0.0,
                ];
                let idx = ((t * PAT.len() as f32).floor() as usize).min(PAT.len() - 1);
                self.low_midi + PAT[idx]
            }
        };

        let freq = 440.0 * 2.0_f32.powf((midi - 69.0) / 12.0);
        self.current_freq_hz = freq;
        let fade = (t * 25.0).min(1.0) * ((1.0 - t) * 25.0).min(1.0);
        let staccato_env = if self.program == 5 && t > 0.45 && t < 0.85 {
            let local = (t * 8.0).fract();
            if local < 0.65 { 1.0 } else { 0.15 }
        } else {
            1.0
        };
        let s = (self.phase * TAU).sin() * 0.72 + (self.phase * 2.0 * TAU).sin() * 0.18;
        self.phase = (self.phase + freq / self.sample_rate).fract();
        self.pos_s += 1.0 / self.sample_rate;
        s * fade * staccato_env * 0.28
    }
}
