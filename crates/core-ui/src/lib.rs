//! Native UI primitives & zero-allocation-per-frame `SharedPixelBuffer` rasterizer for Tactus.

pub mod canvas;

pub use canvas::{
    cof_hit_test_index, piano_hit_test_midi, render_ab_looper, render_circle_of_fifths,
    render_guitar_chord, render_phase_correlator, render_piano_keyboard, render_rta,
    render_stems_bay, render_true_peak_meters, render_tuner_arc, render_voice_pianoroll, Rgb,
    Surface,
};
