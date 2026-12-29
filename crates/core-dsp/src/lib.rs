//! Pure real-time DSP core for Tactus (`0.1.0`).
//! Zero heap allocations, zero mutex locks, and zero I/O inside every `process*` / `next_sample`.

pub mod acoustics;
pub mod analysis;
pub mod biquad;
pub mod dynamics;
pub mod fft;
pub mod generator;
pub mod looper;
pub mod loudness;
pub mod separation;
pub mod theory;

pub use acoustics::{
    adat_capacity, delay_from_distance_m, room_axial_modes, speaker_headroom, AdatBudget,
    DelayResult, RoomModes, SpeakerHeadroom,
};
pub use analysis::{
    analyze_voice_history, classify_voice_range, freq_to_note, stereo_phase_correlation,
    PitchResult, VoiceMetrics, YinPitchDetector,
};
pub use biquad::{Biquad, BiquadKind, Hpf24};
pub use dynamics::{measure_true_peak_4x_linear, LimiterMode, TruePeakMasterLimiter};
pub use fft::{RtaAnalyzer, FFT_SIZE, RTA_BINS};
pub use generator::{
    ChordSynth, DroneSynth, MetronomeEngine, SignalGenerator, SignalKind, Subdivision,
    TimeSignature, VocalisePlayer,
};
pub use looper::ABLooper;
pub use loudness::{LoudnessMeter, LoudnessSnapshot};
pub use separation::{
    export_midi, export_musicxml, fnv1a_hash, guitar_voicing_for, lookup_voicing,
    separate_stems_dsp, synthesize_demo_guitar_loop, synthesize_demo_song,
    transpose_chord_symbol, ChordMeasure, ChordVoicing, CircleKey, GuitarVoicing,
    SeparatedStems, SeparationReport, CIRCLE_OF_FIFTHS,
};
pub use theory::{
    chord_qualities, chord_tones, root_names, scale_kinds, scale_tones, ChordResult, ScaleResult,
};

#[inline]
pub fn lin_to_db(lin: f32) -> f32 {
    if !lin.is_finite() || lin <= 1e-6 {
        -120.0
    } else {
        20.0 * lin.abs().log10()
    }
}

#[inline]
pub fn db_to_lin(db: f32) -> f32 {
    if !db.is_finite() || db <= -120.0 {
        0.0
    } else {
        10.0_f32.powf(db * 0.05)
    }
}

#[inline]
pub fn sanitize(x: f32) -> f32 {
    if !x.is_finite() || x.abs() < 1e-30 {
        0.0
    } else {
        x
    }
}

#[cfg(test)]
mod tests;
