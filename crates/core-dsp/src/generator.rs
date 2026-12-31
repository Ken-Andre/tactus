use std::f32::consts::TAU;

use serde::{Deserialize, Serialize};

use crate::biquad::{Biquad, BiquadKind};
use crate::db_to_lin;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum SignalKind {
    PinkNoise,
    WhiteNoise,
    BrownNoise,
    PinkSub,
    PinkMid,
    Sine,
    Sweep,
    PolarityPulse,
    DualSineImd,
    Square,
}

impl SignalKind {
    pub fn from_index(i: i32) -> Self {
        match i {
            1 => Self::WhiteNoise,
            2 => Self::BrownNoise,
            3 => Self::PinkSub,
            4 => Self::PinkMid,
            5 => Self::Sine,
            6 => Self::Sweep,
            7 => Self::PolarityPulse,
            8 => Self::DualSineImd,
            9 => Self::Square,
            _ => Self::PinkNoise,
        }
    }

    pub fn is_tonal(self) -> bool {
        matches!(self, Self::Sine | Self::Square)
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

/// Zero-allocation calibrated test-signal generator with 7-pole Paul Kellet pink filter,
/// band-limited sub/mid pink noise, SMPTE IMD, asymmetric polarity pulse & 15 ms anti-click ramp.
pub struct SignalGenerator {
    sample_rate: f32,
    phase: f32,
    phase2: f32,
    freq_hz: f32,
    target_gain: f32,
    env_gain: f32,
    ramp_coeff: f32,
    kind: SignalKind,
    route: ChannelRoute,
    rng: u32,
    pk: [f32; 7],
    brown: f32,
    bp_sub_lp: Biquad,
    bp_sub_hp: Biquad,
    bp_mid_lp: Biquad,
    bp_mid_hp: Biquad,
    pos: usize,
}

impl SignalGenerator {
    pub fn new(sample_rate: f32) -> Self {
        let sr = sample_rate.max(8_000.0);
        let mut bp_sub_lp = Biquad::identity();
        let mut bp_sub_hp = Biquad::identity();
        let mut bp_mid_lp = Biquad::identity();
        let mut bp_mid_hp = Biquad::identity();
        bp_sub_hp.set_params(BiquadKind::HighPass, sr, 30.0, 0.707, 0.0);
        bp_sub_lp.set_params(BiquadKind::LowPass, sr, 120.0, 0.707, 0.0);
        bp_mid_hp.set_params(BiquadKind::HighPass, sr, 200.0, 0.707, 0.0);
        bp_mid_lp.set_params(BiquadKind::LowPass, sr, 2000.0, 0.707, 0.0);
        let target = db_to_lin(-20.0);
        Self {
            sample_rate: sr,
            phase: 0.0,
            phase2: 0.0,
            freq_hz: 1000.0,
            target_gain: target,
            env_gain: target,
            ramp_coeff: 1.0 - (-1.0 / (0.005 * sr)).exp(),
            kind: SignalKind::PinkNoise,
            route: ChannelRoute::Stereo,
            rng: 0x1357_9BDF,
            pk: [0.0; 7],
            brown: 0.0,
            bp_sub_lp,
            bp_sub_hp,
            bp_mid_lp,
            bp_mid_hp,
            pos: 0,
        }
    }

    pub fn set_route(&mut self, route: ChannelRoute) {
        self.route = route;
    }

    pub fn configure(&mut self, kind: SignalKind, freq_hz: f32, level_dbfs: f32) {
        self.kind = kind;
        self.freq_hz = freq_hz.clamp(20.0, self.sample_rate * 0.46);
        self.target_gain = db_to_lin(level_dbfs.clamp(-60.0, 0.0));
    }

    pub fn reset(&mut self) {
        self.phase = 0.0;
        self.phase2 = 0.0;
        self.pos = 0;
        self.pk = [0.0; 7];
        self.brown = 0.0;
        self.env_gain = self.target_gain;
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

    /// 7-pole Paul Kellet pink noise filter (~ +/-0.05 dB accuracy across 20 Hz..20 kHz).
    #[inline]
    fn next_pink_kellet(&mut self) -> f32 {
        let w = self.next_white();
        self.pk[0] = 0.99886 * self.pk[0] + w * 0.0555179;
        self.pk[1] = 0.99332 * self.pk[1] + w * 0.0750759;
        self.pk[2] = 0.96900 * self.pk[2] + w * 0.1538520;
        self.pk[3] = 0.86650 * self.pk[3] + w * 0.3104856;
        self.pk[4] = 0.55000 * self.pk[4] + w * 0.5329522;
        self.pk[5] = -0.7616 * self.pk[5] - w * 0.0168980;
        let out = self.pk[0] + self.pk[1] + self.pk[2] + self.pk[3] + self.pk[4] + self.pk[5] + self.pk[6] + w * 0.5362;
        self.pk[6] = w * 0.115926;
        (out * 0.132).clamp(-1.0, 1.0)
    }

    #[inline]
    pub fn next_sample(&mut self) -> f32 {
        self.env_gain += (self.target_gain - self.env_gain) * self.ramp_coeff;
        let raw = match self.kind {
            SignalKind::Sine => {
                let s = (self.phase * TAU).sin();
                self.phase = (self.phase + self.freq_hz / self.sample_rate).fract();
                s
            }
            SignalKind::Square => {
                let s = if self.phase < 0.5 { 0.85 } else { -0.85 };
                self.phase = (self.phase + self.freq_hz / self.sample_rate).fract();
                s
            }
            SignalKind::WhiteNoise => self.next_white(),
            SignalKind::BrownNoise => {
                let w = self.next_white();
                self.brown = (self.brown + 0.02 * w) / 1.02;
                (self.brown * 3.5).clamp(-1.0, 1.0)
            }
            SignalKind::PinkNoise => self.next_pink_kellet(),
            SignalKind::PinkSub => {
                let p = self.next_pink_kellet();
                (self.bp_sub_lp.process_sample(self.bp_sub_hp.process_sample(p)) * 2.2).clamp(-1.0, 1.0)
            }
            SignalKind::PinkMid => {
                let p = self.next_pink_kellet();
                (self.bp_mid_lp.process_sample(self.bp_mid_hp.process_sample(p)) * 1.8).clamp(-1.0, 1.0)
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
                // Strongly asymmetric positive pulse for unambiguous acoustic polarity detection
                let period = (self.sample_rate * 0.5) as usize;
                let p = self.pos % period.max(1);
                self.pos = self.pos.wrapping_add(1);
                if p < 6 {
                    1.0
                } else if p < 48 {
                    let t = (p - 6) as f32 / 42.0;
                    (1.0 - t).powi(2) * 0.85
                } else if p < 120 {
                    -0.12 * (1.0 - (p - 48) as f32 / 72.0)
                } else {
                    0.0
                }
            }
            SignalKind::DualSineImd => {
                // SMPTE IMD: 60 Hz (4) + 7000 Hz (1)
                let s1 = (self.phase * TAU).sin() * 0.8;
                let s2 = (self.phase2 * TAU).sin() * 0.2;
                self.phase = (self.phase + 60.0 / self.sample_rate).fract();
                self.phase2 = (self.phase2 + 7000.0 / self.sample_rate).fract();
                s1 + s2
            }
        };
        raw * self.env_gain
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

    pub fn to_num_denom(self) -> (u8, u8) {
        match self {
            Self::TwoFour => (2, 4),
            Self::ThreeFour => (3, 4),
            Self::FourFour => (4, 4),
            Self::SixEight => (6, 8),
            Self::FiveFour => (5, 4),
            Self::SevenEight => (7, 8),
        }
    }

    pub fn beats_per_bar(self) -> usize {
        self.to_num_denom().0 as usize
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

pub fn tempo_marking_fr(bpm: f32) -> &'static str {
    if bpm < 52.0 {
        "Largo"
    } else if bpm < 72.0 {
        "Adagio"
    } else if bpm < 98.0 {
        "Andante"
    } else if bpm < 118.0 {
        "Moderato"
    } else if bpm < 144.0 {
        "Allegro"
    } else if bpm < 176.0 {
        "Vivace"
    } else {
        "Presto"
    }
}

/// Sample-accurate, drift-free (`f64`) modular metronome supporting free numerator/denominator
/// (`1..=16 / 2, 4, 8, 16`), exact compound `/8` timing, custom per-beat accents, swing,
/// 5 click timbres, speed trainer & gap trainer.
pub struct MetronomeEngine {
    sample_rate: f64,
    bpm: f32,
    numerator: u8,
    denominator: u8,
    subdiv: Subdivision,
    swing_pct: f32, // 50.0 .. 75.0
    timbre: u8,     // 0=Woodblock, 1=Rimshot, 2=Cloche, 3=Mécanique, 4=Sinus
    acc_samples: f64,
    beat_index: usize,
    sub_index: usize,
    bar_count: u32,
    beat_accents: [u8; 16],
    trainer_enabled: bool,
    trainer_step_bpm: f32,
    trainer_every_bars: u32,
    trainer_target_bpm: f32,
    gap_play_bars: u32,
    gap_mute_bars: u32,
    gap_muted_now: bool,
    click_env: f32,
    click_decay: f32,
    click_freq: f32,
    click_phase: f32,
    active: bool,
}

impl MetronomeEngine {
    pub fn default_accents_meter(num: u8, denom: u8) -> [u8; 16] {
        let mut a = [1u8; 16];
        a[0] = 3;
        if denom == 8 && num >= 6 && num % 3 == 0 {
            let mut k = 3;
            while k < num as usize && k < 16 {
                a[k] = 2;
                k += 3;
            }
        } else if num == 5 {
            a[3] = 2;
        } else if num == 7 {
            a[2] = 2;
            a[4] = 2;
        }
        a
    }

    pub fn default_accents(sig: TimeSignature) -> [u8; 16] {
        let (n, d) = sig.to_num_denom();
        Self::default_accents_meter(n, d)
    }

    pub fn new(sample_rate: f32) -> Self {
        let sr = sample_rate.max(8_000.0) as f64;
        Self {
            sample_rate: sr,
            bpm: 96.0,
            numerator: 6,
            denominator: 8,
            subdiv: Subdivision::Quarter,
            swing_pct: 50.0,
            timbre: 0,
            acc_samples: 0.0,
            beat_index: 0,
            sub_index: 0,
            bar_count: 1,
            beat_accents: Self::default_accents_meter(6, 8),
            trainer_enabled: false,
            trainer_step_bpm: 2.0,
            trainer_every_bars: 4,
            trainer_target_bpm: 132.0,
            gap_play_bars: 3,
            gap_mute_bars: 0,
            gap_muted_now: false,
            click_env: 0.0,
            click_decay: (-1.0 / (0.011 * sr as f32)).exp(),
            click_freq: 1400.0,
            click_phase: 0.0,
            active: false,
        }
    }

    pub fn set_beat_accents(&mut self, accents: [u8; 16]) {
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
        self.trainer_target_bpm = target_bpm.clamp(20.0, 300.0);
        self.gap_play_bars = gap_play_bars.clamp(1, 16);
        self.gap_mute_bars = gap_mute_bars.min(8);
    }

    pub fn configure(&mut self, active: bool, bpm: f32, sig: TimeSignature) {
        self.configure_full(active, bpm, sig, self.subdiv);
    }

    pub fn configure_full(&mut self, active: bool, bpm: f32, sig: TimeSignature, subdiv: Subdivision) {
        let (n, d) = sig.to_num_denom();
        self.configure_meter(active, bpm, n, d, subdiv, self.swing_pct, self.timbre);
    }

    #[allow(clippy::too_many_arguments)]
    pub fn configure_meter(
        &mut self,
        active: bool,
        bpm: f32,
        numerator: u8,
        denominator: u8,
        subdiv: Subdivision,
        swing_pct: f32,
        timbre: u8,
    ) {
        let was_active = self.active;
        let num = numerator.clamp(1, 16);
        let den = match denominator {
            2 | 4 | 8 | 16 => denominator,
            _ => 4,
        };
        let meter_changed = self.numerator != num || self.denominator != den;
        self.active = active;
        self.bpm = bpm.clamp(20.0, 300.0);
        self.numerator = num;
        self.denominator = den;
        self.subdiv = subdiv;
        self.swing_pct = swing_pct.clamp(50.0, 75.0);
        self.timbre = timbre.min(4);
        if meter_changed {
            self.beat_accents = Self::default_accents_meter(num, den);
            self.beat_index %= num as usize;
        }
        if active && !was_active {
            self.acc_samples = 0.0;
            self.beat_index = 0;
            self.sub_index = 0;
            self.bar_count = 1;
            self.gap_muted_now = false;
            self.trigger_beat_accent(self.beat_accents[0]);
        }
    }

    fn trigger_beat_accent(&mut self, level: u8) {
        if self.gap_muted_now || level == 0 {
            self.click_env = 0.0;
            return;
        }
        let (base_freq, base_env, decay_s) = match self.timbre {
            0 => (1180.0_f32, 0.90_f32, 0.010_f32), // Woodblock
            1 => (1520.0, 0.85, 0.008),             // Rimshot
            2 => (2200.0, 0.72, 0.024),             // Cloche
            3 => (880.0, 0.92, 0.006),              // Mécanique
            _ => (1046.5, 0.78, 0.014),             // Sinus
        };
        let (mul_f, mul_e) = match level {
            3 => (1.50, 1.00),
            2 => (1.25, 0.76),
            1 => (1.00, 0.52),
            _ => (1.85, 0.24),
        };
        self.click_freq = base_freq * mul_f;
        self.click_env = base_env * mul_e;
        self.click_decay = (-1.0 / (decay_s * self.sample_rate as f32)).exp();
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

    /// Exact step duration in samples using `f64` (zero drift).
    /// - `/4`: 1 step = 1 quarter note (`60/bpm`)
    /// - `/2`: 1 step = 1 half note (`120/bpm`)
    /// - `/8`: compound `6/8, 9/8, 12/8` => 1 eighth = dotted quarter / 3 (`20/bpm`); simple `5/8, 7/8` => `30/bpm`
    /// - `/16`: 1 step = 1 sixteenth (`15/bpm`)
    fn step_samples(&self) -> f64 {
        let base_unit_s = match self.denominator {
            2 => 120.0 / self.bpm as f64,
            8 if self.numerator >= 6 && self.numerator % 3 == 0 => 20.0 / self.bpm as f64,
            8 => 30.0 / self.bpm as f64,
            16 => 15.0 / self.bpm as f64,
            _ => 60.0 / self.bpm as f64,
        };
        let ticks = self.subdiv.ticks_per_beat() as f64;
        let frac = if self.subdiv == Subdivision::Eighth {
            let sw = self.swing_pct as f64 / 100.0;
            if self.sub_index == 0 { sw } else { 1.0 - sw }
        } else {
            1.0 / ticks
        };
        (base_unit_s * frac * self.sample_rate).max(120.0)
    }

    #[inline]
    pub fn next_sample(&mut self) -> f32 {
        if !self.active {
            return 0.0;
        }
        let ticks = self.subdiv.ticks_per_beat();
        self.acc_samples += 1.0;
        let target = self.step_samples();
        if self.acc_samples >= target {
            self.acc_samples -= target;
            self.sub_index = (self.sub_index + 1) % ticks;
            if self.sub_index == 0 {
                self.beat_index = (self.beat_index + 1) % self.numerator.max(1) as usize;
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
                let lvl = self.beat_accents[self.beat_index.min(15)];
                self.trigger_beat_accent(lvl);
            } else {
                self.trigger_beat_accent(4);
            }
        }
        let p = self.click_phase;
        let wave = match self.timbre {
            0 => (p * TAU).sin() * 0.8 + (p * 2.7 * TAU).sin() * 0.25,
            1 => (p * TAU).sin() * 0.6 + (p * 4.1 * TAU).sin() * 0.4,
            2 => (p * TAU).sin() * 0.65 + (p * 2.0 * TAU).sin() * 0.25 + (p * 3.0 * TAU).sin() * 0.15,
            3 => if p < 0.5 { 0.8 } else { -0.8 },
            _ => (p * TAU).sin(),
        };
        let s = wave * self.click_env;
        self.click_phase = (p + self.click_freq / self.sample_rate as f32).fract();
        self.click_env *= self.click_decay;
        s * 0.50
    }
}

/// Polyphonic warm harmonic chord/note audition synth with 3 ms attack ramp (zero click)
/// and sample-accurate sequence player for progressions & scales.
pub struct ChordSynth {
    sample_rate: f32,
    freqs: [f32; 6],
    phases: [f32; 6],
    count: usize,
    env: f32,
    target_env: f32,
    attack_step: f32,
    decay_coeff: f32,
    // Built-in sequence player (progressions / scales)
    seq_steps: Vec<([f32; 6], usize)>,
    seq_idx: usize,
    seq_step_samples: usize,
    seq_pos: usize,
    seq_loop: bool,
    seq_playing: bool,
}

impl ChordSynth {
    pub fn new(sample_rate: f32) -> Self {
        let sr = sample_rate.max(8_000.0);
        Self {
            sample_rate: sr,
            freqs: [0.0; 6],
            phases: [0.0; 6],
            count: 0,
            env: 0.0,
            target_env: 0.0,
            attack_step: 1.0 / (0.003 * sr).max(1.0),
            decay_coeff: (-1.0 / (0.85 * sr)).exp(),
            seq_steps: Vec::new(),
            seq_idx: 0,
            seq_step_samples: (sr * 0.65) as usize,
            seq_pos: 0,
            seq_loop: false,
            seq_playing: false,
        }
    }

    pub fn trigger(&mut self, freqs_hz: &[f32]) {
        self.count = freqs_hz.len().min(6);
        for i in 0..self.count {
            self.freqs[i] = freqs_hz[i].clamp(25.0, 4_000.0);
        }
        let decay_s = if self.count == 1 && self.freqs[0] < 90.0 {
            1.8
        } else {
            0.85
        };
        self.decay_coeff = (-1.0 / (decay_s * self.sample_rate)).exp();
        self.target_env = 0.9;
    }

    pub fn start_sequence(&mut self, steps: Vec<([f32; 6], usize)>, step_ms: u32, looping: bool) {
        if steps.is_empty() {
            self.seq_playing = false;
            return;
        }
        self.seq_steps = steps;
        self.seq_idx = 0;
        self.seq_step_samples = ((step_ms.clamp(120, 4000) as f32 * 0.001) * self.sample_rate) as usize;
        self.seq_pos = 0;
        self.seq_loop = looping;
        self.seq_playing = true;
        let (f, n) = self.seq_steps[0];
        self.trigger(&f[..n.min(6)]);
    }

    pub fn stop_sequence(&mut self) {
        self.seq_playing = false;
        self.seq_steps.clear();
    }

    pub fn is_sequence_playing(&self) -> bool {
        self.seq_playing
    }

    #[inline]
    pub fn next_sample(&mut self) -> f32 {
        if self.seq_playing && !self.seq_steps.is_empty() {
            self.seq_pos += 1;
            if self.seq_pos >= self.seq_step_samples {
                self.seq_pos = 0;
                self.seq_idx += 1;
                if self.seq_idx >= self.seq_steps.len() {
                    if self.seq_loop {
                        self.seq_idx = 0;
                    } else {
                        self.seq_playing = false;
                    }
                }
                if self.seq_playing {
                    let (f, n) = self.seq_steps[self.seq_idx];
                    self.trigger(&f[..n.min(6)]);
                }
            }
        }
        if self.count == 0 || (self.env < 1e-4 && self.target_env <= 0.0) {
            return 0.0;
        }
        if self.target_env > 0.0 {
            self.env = (self.env + self.attack_step).min(self.target_env);
            if self.env >= self.target_env {
                self.target_env = 0.0;
            }
        } else {
            self.env *= self.decay_coeff;
        }
        let mut sum = 0.0_f32;
        for i in 0..self.count {
            let p = self.phases[i];
            let s = (p * TAU).sin() * 0.72 + (p * 2.0 * TAU).sin() * 0.20 + (p * 3.0 * TAU).sin() * 0.08;
            sum += s;
            self.phases[i] = (p + self.freqs[i] / self.sample_rate).fract();
        }
        (sum / self.count.max(1) as f32) * self.env * 0.36
    }
}

/// Continuous warm harmonic drone (pure integer harmonics so YIN tracks exact fundamental).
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
            base_freq_hz: 73.416,
            phase_root: 0.0,
            gain: 0.0,
        }
    }

    pub fn configure(&mut self, active: bool, freq_hz: f32) {
        self.active = active;
        self.base_freq_hz = freq_hz.clamp(25.0, 260.0);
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

/// 24 structured vocal exercises across 5 categories `(category, title, description)`.
pub const VOCALISE_CATALOG: [(&str, &str, &str); 24] = [
    // 0..5 SOVT / Souffle
    ("SOVT", "1. Sirène douce", "Glissando continu 1→8→1"),
    ("SOVT", "2. Trille de lèvres (5te)", "Souffle régulier 1→5→1"),
    ("SOVT", "3. Trille de lèvres (8ve)", "Transition registres 1→8→1"),
    ("SOVT", "4. Humming « mmm »", "Résonance masque 5-4-3-2-1"),
    ("SOVT", "5. Paille / « vvv »", "Pression sous-glottique 1-3-5-3-1"),
    // 5..10 Échauffement
    ("Échauff.", "6. Cinq-sons lié", "Legato 1-2-3-4-5-4-3-2-1"),
    ("Échauff.", "7. Gamme majeure complète", "Octave 1→8→1 sur « ou »"),
    ("Échauff.", "8. Arpège majeur (8ve)", "1-3-5-8-5-3-1 souple"),
    ("Échauff.", "9. Tierce tenue « ma »", "Stabilité 1-2-3-3-3-2-1"),
    ("Échauff.", "10. Quinte ouverte « no »", "1-5-4-3-2-1 posé"),
    // 10..15 Agilité
    ("Agilité", "11. Tierces brisées", "1-3-2-4-3-5-4-6-5-3-1"),
    ("Agilité", "12. Arpège neuvième", "1-3-5-8-9-8-5-3-1"),
    ("Agilité", "13. Rossini rapide", "1-3-5-8-7-5-4-2-1"),
    ("Agilité", "14. Staccato quinte", "Attaques nettes 5-5-5-3-1"),
    ("Agilité", "15. Triolet agile", "1-2-3-2-3-4-3-4-5-3-1"),
    // 15..20 Justesse & Chœur
    ("Justesse", "16. Tierce maj. vs min.", "Contraste 1-3-1-b3-1"),
    ("Justesse", "17. Quarte juste", "Ancrage 1-4-4-1"),
    ("Justesse", "18. Quinte juste pure", "1-5-8-5-1"),
    ("Justesse", "19. Sixte majeure", "Ouverture 1-6-5-3-1"),
    ("Justesse", "20. Chromatique lent", "Demi-tons 0→7→0"),
    // 20..24 Cool-down
    ("Retour", "21. Soupir descendant", "Glissando doux 8→1"),
    ("Retour", "22. Descente « you »", "8-7-6-5-4-3-2-1 relâché"),
    ("Retour", "23. Quinte descendante", "5-4-3-2-1 léger"),
    ("Retour", "24. Bourdon bouche fermée", "Tenue grave stable"),
];

/// Guided vocalise player (24 exercises) with live option updates and optional semitone modulation.
pub struct VocalisePlayer {
    sample_rate: f32,
    active: bool,
    program: usize, // 0..23
    low_midi: f32,
    high_midi: f32,
    mod_offset: i32,
    mod_dir: i32,
    modulate: bool,
    pos_s: f32,
    base_dur_s: f32,
    tempo_bpm: f32,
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
            low_midi: 48.0,
            high_midi: 60.0,
            mod_offset: 0,
            mod_dir: 1,
            modulate: false,
            pos_s: 0.0,
            base_dur_s: 7.0,
            tempo_bpm: 96.0,
            duration_s: 7.0,
            looping: false,
            phase: 0.0,
            current_freq_hz: 220.0,
        }
    }

    pub fn start(&mut self, program: usize, low_midi: f32, high_midi: f32) {
        self.start_with_options(program, low_midi, high_midi, 96.0, false);
    }

    pub fn start_with_options(&mut self, program: usize, low_midi: f32, high_midi: f32, tempo_bpm: f32, looping: bool) {
        self.start_full(program, low_midi, high_midi, tempo_bpm, looping, false);
    }

    pub fn start_full(&mut self, program: usize, low_midi: f32, high_midi: f32, tempo_bpm: f32, looping: bool, modulate: bool) {
        self.program = program % VOCALISE_CATALOG.len();
        self.low_midi = low_midi.clamp(36.0, 72.0);
        self.high_midi = high_midi.max(self.low_midi + 7.0).clamp(48.0, 84.0);
        self.mod_offset = 0;
        self.mod_dir = 1;
        self.modulate = modulate;
        self.pos_s = 0.0;
        self.tempo_bpm = tempo_bpm.clamp(50.0, 160.0);
        self.base_dur_s = 6.8 + ((self.program % 4) as f32) * 0.45;
        self.duration_s = self.base_dur_s * (96.0 / self.tempo_bpm).clamp(0.55, 1.9);
        self.looping = looping;
        self.active = true;
    }

    pub fn update_options(&mut self, program: usize, low_midi: f32, high_midi: f32, tempo_bpm: f32, looping: bool, modulate: bool) {
        self.program = program % VOCALISE_CATALOG.len();
        self.low_midi = low_midi.clamp(36.0, 72.0);
        self.high_midi = high_midi.max(self.low_midi + 7.0).clamp(48.0, 84.0);
        self.tempo_bpm = tempo_bpm.clamp(50.0, 160.0);
        let new_dur = self.base_dur_s * (96.0 / self.tempo_bpm).clamp(0.55, 1.9);
        if self.duration_s > 0.1 {
            self.pos_s = (self.pos_s / self.duration_s) * new_dur;
        }
        self.duration_s = new_dur;
        self.looping = looping;
        self.modulate = modulate;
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
        if !self.active { 0.0 } else { (self.pos_s / self.duration_s.max(0.1)).clamp(0.0, 1.0) }
    }

    #[inline]
    pub fn next_sample(&mut self) -> f32 {
        if !self.active {
            return 0.0;
        }
        let mut t = self.pos_s / self.duration_s.max(0.1);
        if t >= 1.0 {
            if self.modulate {
                let max_up = ((self.high_midi - self.low_midi - 7.0).max(0.0) as i32).min(8);
                let next = self.mod_offset + self.mod_dir;
                if next > max_up {
                    self.mod_dir = -1;
                    self.mod_offset = (max_up - 1).max(0);
                } else if next < 0 {
                    if self.looping {
                        self.mod_dir = 1;
                        self.mod_offset = 0;
                    } else {
                        self.active = false;
                        return 0.0;
                    }
                } else {
                    self.mod_offset = next;
                }
                self.pos_s = 0.0;
                t = 0.0;
            } else if self.looping {
                self.pos_s = 0.0;
                t = 0.0;
            } else {
                self.active = false;
                return 0.0;
            }
        }

        let base = self.low_midi + self.mod_offset as f32;
        let step_pick = |pat: &[f32]| -> f32 {
            let idx = ((t * pat.len() as f32).floor() as usize).min(pat.len() - 1);
            base + pat[idx]
        };

        let midi = match self.program {
            0 => base + (self.high_midi - self.low_midi).min(12.0) * (if t < 0.5 { t * 2.0 } else { (1.0 - t) * 2.0 }),
            1 => base + 7.0 * (if t < 0.5 { t * 2.0 } else { 2.0 - t * 2.0 }) + (self.pos_s * TAU * 16.0).sin() * 0.35,
            2 => base + 12.0 * (if t < 0.5 { t * 2.0 } else { 2.0 - t * 2.0 }) + (self.pos_s * TAU * 16.0).sin() * 0.35,
            3 => step_pick(&[7.0, 5.0, 4.0, 2.0, 0.0]),
            4 => step_pick(&[0.0, 4.0, 7.0, 4.0, 0.0]),
            5 => step_pick(&[0.0, 2.0, 4.0, 5.0, 7.0, 5.0, 4.0, 2.0, 0.0]),
            6 => step_pick(&[0.0, 2.0, 4.0, 5.0, 7.0, 9.0, 11.0, 12.0, 11.0, 9.0, 7.0, 5.0, 4.0, 2.0, 0.0]),
            7 => step_pick(&[0.0, 4.0, 7.0, 12.0, 7.0, 4.0, 0.0]),
            8 => step_pick(&[0.0, 2.0, 4.0, 4.0, 4.0, 2.0, 0.0]),
            9 => step_pick(&[0.0, 7.0, 5.0, 4.0, 2.0, 0.0]),
            10 => step_pick(&[0.0, 4.0, 2.0, 5.0, 4.0, 7.0, 5.0, 9.0, 7.0, 4.0, 0.0]),
            11 => step_pick(&[0.0, 4.0, 7.0, 12.0, 14.0, 12.0, 7.0, 4.0, 0.0]),
            12 => step_pick(&[0.0, 4.0, 7.0, 12.0, 11.0, 7.0, 5.0, 2.0, 0.0]),
            13 => step_pick(&[7.0, 7.0, 7.0, 4.0, 0.0]),
            14 => step_pick(&[0.0, 2.0, 4.0, 2.0, 4.0, 5.0, 4.0, 5.0, 7.0, 4.0, 0.0]),
            15 => step_pick(&[0.0, 4.0, 0.0, 3.0, 0.0]),
            16 => step_pick(&[0.0, 5.0, 5.0, 0.0]),
            17 => step_pick(&[0.0, 7.0, 12.0, 7.0, 0.0]),
            18 => step_pick(&[0.0, 9.0, 7.0, 4.0, 0.0]),
            19 => step_pick(&[0.0, 1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 6.0, 5.0, 4.0, 3.0, 2.0, 1.0, 0.0]),
            20 => base + 12.0 * (1.0 - t),
            21 => step_pick(&[12.0, 11.0, 9.0, 7.0, 5.0, 4.0, 2.0, 0.0]),
            22 => step_pick(&[7.0, 5.0, 4.0, 2.0, 0.0]),
            _ => base,
        };

        let freq = 440.0 * 2.0_f32.powf((midi - 69.0) / 12.0);
        self.current_freq_hz = freq;
        let fade = (t * 25.0).min(1.0) * ((1.0 - t) * 25.0).min(1.0);
        let stacc = if self.program == 13 && t < 0.72 {
            if (t * 5.0).fract() < 0.55 { 1.0 } else { 0.12 }
        } else {
            1.0
        };
        let s = (self.phase * TAU).sin() * 0.72 + (self.phase * 2.0 * TAU).sin() * 0.18;
        self.phase = (self.phase + freq / self.sample_rate).fract();
        self.pos_s += 1.0 / self.sample_rate;
        s * fade * stacc * 0.28
    }
}
