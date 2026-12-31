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
    adat_capacity, bpm_to_delay_ms, cable_loss_db, dbu_to_dbfs, dbu_to_dbv, dbu_to_vrms,
    delay_from_distance_m, delay_from_distance_temp, room_axial_modes, room_axial_modes_ext,
    speaker_current_amps, speaker_headroom, speed_of_sound_c, storage_gb_per_hour, wavelength_m,
    AdatBudget, DelayResult, RoomModes, RoomModesExt, SpeakerHeadroom,
};
pub use analysis::{
    analyze_voice_history, analyze_voice_timbre, classify_tessiture_from_midi,
    classify_voice_range, detect_impulse_polarity, freq_to_note, freq_to_note_with_ref,
    midi_to_note_fr, passaggi_for_fach, stereo_phase_correlation, PitchResult, VoiceMetrics,
    VoiceTimbreMetrics, YinPitchDetector,
};
pub use biquad::{Biquad, BiquadKind, Hpf24};
pub use dynamics::{measure_true_peak_4x_linear, LimiterMode, TruePeakMasterLimiter};
pub use fft::{RtaAnalyzer, FFT_SIZE, RTA_BINS};
pub use generator::{
    tempo_marking_fr, ChannelRoute, ChordSynth, DroneSynth, MetronomeEngine, SignalGenerator,
    SignalKind, Subdivision, TimeSignature, VocalisePlayer, VOCALISE_CATALOG,
};
pub use looper::ABLooper;
pub use loudness::{LoudnessMeter, LoudnessSnapshot};
pub use separation::{
    build_ascending_piano_midi, detect_key_ks, export_chordpro, export_midi,
    export_midi_transposed, export_musicxml, export_musicxml_transposed, fnv1a_hash,
    guitar_voicing_for, guitar_voicings_for, key_pc_to_fifths, lookup_voicing, parse_chord_full,
    separate_stems_dsp, synthesize_demo_guitar_loop, synthesize_demo_song,
    transpose_chord_symbol, ChordMeasure, ChordQuality, ChordVoicing, CircleKey, GuitarVoicing,
    SeparatedStems, SeparationReport, CIRCLE_OF_FIFTHS,
};
pub use theory::{
    chord_qualities, chord_suffix_for_idx, chord_tones, diatonic_chords_for_key,
    diatonic_chords_for_key_ext, key_prefers_flats, nearest_string_deviation, note_name_fr,
    note_name_intl, progressions_for_key, root_names, scale_kinds, scale_tones, scale_usage_fr,
    ChordResult, DiatonicProgression, InstrumentTuning, ScaleResult, INSTRUMENT_TUNINGS,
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
