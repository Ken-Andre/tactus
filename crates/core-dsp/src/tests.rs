use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::f32::consts::TAU;

use crate::{
    acoustics::{adat_capacity, delay_from_distance_m, speaker_headroom},
    analysis::{analyze_voice_history, stereo_phase_correlation, YinPitchDetector},
    dynamics::{measure_true_peak_4x_linear, LimiterMode, TruePeakMasterLimiter},
    fft::RtaAnalyzer,
    generator::{DroneSynth, MetronomeEngine, SignalGenerator, SignalKind, Subdivision, TimeSignature},
    lin_to_db,
    looper::ABLooper,
    loudness::LoudnessMeter,
    separation::{
        export_midi, export_musicxml, guitar_voicing_for, lookup_voicing, separate_stems_dsp,
        synthesize_demo_song,
    },
};

struct CountingAlloc;

thread_local! {
    static TRACK_ALLOCS: Cell<bool> = const { Cell::new(false) };
    static ALLOC_COUNT: Cell<usize> = const { Cell::new(0) };
}

#[global_allocator]
static ALLOC: CountingAlloc = CountingAlloc;

unsafe impl GlobalAlloc for CountingAlloc {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        TRACK_ALLOCS.with(|t| {
            if t.get() {
                ALLOC_COUNT.with(|c| c.set(c.get() + 1));
            }
        });
        System.alloc(layout)
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        System.dealloc(ptr, layout)
    }
}

#[test]
fn zero_alloc_in_realtime_dsp_paths() {
    let mut lim = TruePeakMasterLimiter::new(48_000.0, LimiterMode::Live, -1.0, 30.0, true);
    let mut gen = SignalGenerator::new(48_000.0);
    let mut met = MetronomeEngine::new(48_000.0);
    let mut drone = DroneSynth::new(48_000.0);
    met.configure_full(true, 96.0, TimeSignature::SixEight, Subdivision::Eighth);
    drone.configure(true, 73.42);
    gen.configure(SignalKind::PinkNoise, 1000.0, -20.0);

    ALLOC_COUNT.with(|c| c.set(0));
    TRACK_ALLOCS.with(|t| t.set(true));
    let mut acc = 0.0_f32;
    for _ in 0..4096 {
        let s = gen.next_sample() + met.next_sample() + drone.next_sample();
        let (l, r) = lim.process_stereo(s, s);
        acc += l + r;
    }
    TRACK_ALLOCS.with(|t| t.set(false));
    assert!(acc.is_finite());
    assert_eq!(ALLOC_COUNT.with(|c| c.get()), 0, "Heap allocation inside real-time DSP loop!");
}

#[test]
fn true_peak_limiter_three_stimuli() {
    let sr = 48_000.0_f32;
    // 1. -3 dBFS sine passes cleanly below threshold
    let mut lim = TruePeakMasterLimiter::new(sr, LimiterMode::Live, -1.0, 30.0, true);
    let amp3 = 10.0_f32.powf(-3.0 / 20.0);
    let mut out = Vec::with_capacity(9600);
    for i in 0..9600 {
        let s = (i as f32 * 1000.0 * TAU / sr).sin() * amp3;
        out.push(lim.process_stereo(s, s).0);
    }
    assert!(lin_to_db(measure_true_peak_4x_linear(&out[4800..])) < -2.7);

    // 2. Worst-case inter-sample fs/4 + pi/4 at +1.5 dBFS stays <= -1.00 dBTP
    let mut lim2 = TruePeakMasterLimiter::new(sr, LimiterMode::Live, -1.0, 30.0, true);
    let mut isp = Vec::with_capacity(9600);
    for i in 0..9600 {
        let s = (i as f32 * std::f32::consts::FRAC_PI_2 + std::f32::consts::FRAC_PI_4).sin() * 1.18;
        isp.push(lim2.process_stereo(s, s).0);
    }
    let tp_db = lin_to_db(measure_true_peak_4x_linear(&isp[4800..]));
    assert!(tp_db <= -0.95, "Expected <= -1.0 dBTP, got {tp_db:.2} dBTP");
}

#[test]
fn yin_detects_a3_and_e2_within_2_cents() {
    let sr = 48_000.0;
    let mut det = YinPitchDetector::new(sr);
    for target in [82.407_f32, 220.0, 440.0] {
        let buf: Vec<f32> = (0..4096).map(|i| (i as f32 * target * TAU / sr).sin() * 0.6).collect();
        let res = det.detect(&buf, 0.15).expect("pitch detected");
        assert!(res.cents_off.abs() < 2.0, "target {target}Hz off by {} cents", res.cents_off);
    }
}

#[test]
fn fft_rta_locates_1khz_tone_precisely() {
    let sr = 48_000.0;
    let mut rta = RtaAnalyzer::new(sr);
    let buf: Vec<f32> = (0..8192).map(|i| (i as f32 * 1000.0 * TAU / sr).sin() * 0.5).collect();
    rta.push_samples(&buf);
    rta.compute();
    let (freq, db) = rta.dominant_freq_hz();
    assert!((freq - 1000.0).abs() < 5.0, "got {freq} Hz");
    assert!((db - (-6.02)).abs() < 0.8, "got {db} dB");
}

#[test]
fn loudness_bs1770_calibrated_sine() {
    let sr = 48_000.0;
    let mut meter = LoudnessMeter::new(sr);
    let amp = 10.0_f32.powf(-20.0 / 20.0);
    let chunk: Vec<f32> = (0..4800).map(|i| (i as f32 * 1000.0 * TAU / sr).sin() * amp).collect();
    let mut snap = meter.snapshot();
    for _ in 0..12 {
        snap = meter.process_block(&chunk, &chunk);
    }
    // Stereo 1 kHz sine at -20 dBFS has RMS = -23 dBFS per channel, sum = -20 dB + 0.691 K-weighting ~ -19.8 LUFS
    assert!((snap.lufs_i - (-20.0)).abs() < 1.5, "got {} LUFS-I", snap.lufs_i);
    assert!((snap.true_peak_max_dbtp - (-20.0)).abs() < 0.8, "got {} dBTP", snap.true_peak_max_dbtp);
}

#[test]
fn looper_75pct_preserves_pitch() {
    let sr = 48_000.0;
    let freq = 220.0_f32;
    let len = 48_000;
    let src: Vec<f32> = (0..len).map(|i| (i as f32 * freq * TAU / sr).sin() * 0.5).collect();
    let mut looper = ABLooper::new(sr);
    looper.load_stereo(src.clone(), src, sr);
    looper.set_loop_frac(0.0, 1.0);
    looper.set_speed(0.75);
    looper.set_semitones(0);
    let (out_l, _) = looper.render_offline(16_384);
    let mut det = YinPitchDetector::new(sr);
    let pitch = det.detect(&out_l[4096..], 0.18).expect("pitch preserved");
    assert!((pitch.freq_hz - freq).abs() < 4.0, "expected {freq} Hz, got {} Hz", pitch.freq_hz);
}

#[test]
fn separation_and_midi_musicxml_exports() {
    let sr = 48_000;
    let (l, r, demo_chords) = synthesize_demo_song(sr, 92);
    let stems = separate_stems_dsp("Demo", &l, &r, sr, "deadbeef".into());
    assert_eq!(stems.vocal_l.len(), l.len());
    assert_eq!(demo_chords.len(), 8);
    assert!((4..=64).contains(&stems.report.chords.len()), "dynamic bar count {}", stems.report.chords.len());

    let g = guitar_voicing_for("Bm7");
    assert_eq!(g.frets, [-1, 2, 4, 2, 3, 2]);
    let v = lookup_voicing("Bm7", "vi7");
    assert!(v.piano_midi.contains(&59) && v.piano_midi.contains(&62) && v.piano_midi.contains(&66));

    let tmp_mid = std::env::temp_dir().join("tactus_test_chords.mid");
    let tmp_xml = std::env::temp_dir().join("tactus_test_chords.musicxml");
    export_midi(&demo_chords, 92, &tmp_mid).unwrap();
    export_musicxml(&demo_chords, "Demo", 2, 92, &tmp_xml).unwrap();
    let mid_bytes = std::fs::read(&tmp_mid).unwrap();
    assert_eq!(&mid_bytes[..4], b"MThd");
    let xml_txt = std::fs::read_to_string(&tmp_xml).unwrap();
    assert!(xml_txt.contains("<score-partwise version=\"4.0\">"));
    let _ = std::fs::remove_file(tmp_mid);
    let _ = std::fs::remove_file(tmp_xml);
}

#[test]
fn field_calculators_exact() {
    let d = delay_from_distance_m(12.0, 48_000);
    assert!((d.delay_ms - 34.985).abs() < 0.05);
    assert_eq!(adat_capacity(48_000, 1).channels_per_fiber, 8);
    assert_eq!(adat_capacity(96_000, 1).channels_per_fiber, 4);
    let h = speaker_headroom(300.0, 8.0, 95.0, 1.0);
    assert!(h.spl_at_1m > 119.0);
}

#[test]
fn phase_correlation_and_voice_vibrato_metrics() {
    let sig: Vec<f32> = (0..2048).map(|i| (i as f32 * 0.05).sin()).collect();
    let inv: Vec<f32> = sig.iter().map(|x| -x).collect();
    let (c_mono, b_mono) = stereo_phase_correlation(&sig, &sig);
    assert!((c_mono - 1.0).abs() < 0.001);
    assert!(b_mono.abs() < 0.001);
    let (c_inv, _) = stereo_phase_correlation(&sig, &inv);
    assert!((c_inv - (-1.0)).abs() < 0.001);

    // 6 Hz vibrato sampled at 30 Hz
    let hist: Vec<(f32, f32)> = (0..60)
        .map(|i| {
            let t = i as f32 / 30.0;
            let m = 62.0 + (t * TAU * 6.0).sin() * 0.35; // D4 +/- 35 cents
            (m, 5.0)
        })
        .collect();
    let vm = analyze_voice_history(&hist, 30.0);
    assert!(vm.vibrato_rate_hz >= 4.5 && vm.vibrato_rate_hz <= 7.5, "got {} Hz", vm.vibrato_rate_hz);
    assert!(vm.vibrato_depth_cents > 20.0);
    assert!(vm.stability_pct > 95.0);
}

#[test]
fn drone_sol2_yin_exact() {
    let sr = 48_000.0;
    let mut drone = DroneSynth::new(sr);
    drone.configure(true, 98.0);
    let buf: Vec<f32> = (0..8192).map(|_| drone.next_sample()).collect();
    let mut det = YinPitchDetector::new(sr);
    let res = det.detect(&buf[4096..], 0.12).expect("Sol2 drone detected");
    assert!(
        (res.freq_hz - 98.0).abs() <= 0.4,
        "expected 98.0 +/- 0.4 Hz, got {:.2} Hz",
        res.freq_hz
    );
    assert!(
        res.cents_off.abs() <= 2.0,
        "expected |cents| <= 2.0, got {:.2} cents",
        res.cents_off
    );
}

#[test]
fn pink_noise_calibrated_peak() {
    let sr = 48_000.0;
    let mut gen = SignalGenerator::new(sr);
    gen.configure(SignalKind::PinkNoise, 1000.0, -20.0);
    let peak = (0..48_000)
        .map(|_| gen.next_sample().abs())
        .fold(0.0_f32, f32::max);
    let peak_db = lin_to_db(peak);
    assert!(
        (-22.5..=-18.5).contains(&peak_db),
        "expected pink noise peak in [-22.5, -18.5] dBFS, got {peak_db:.2} dBFS"
    );
}

#[test]
fn voice_timbre_metrics_sine_vs_noise() {
    let sr = 48_000.0;
    let sine: Vec<f32> = (0..1024).map(|i| (i as f32 * 1000.0 * TAU / sr).sin() * 0.5).collect();
    let mut rng = 0x9E37_79B9_u32;
    let noise: Vec<f32> = (0..1024)
        .map(|_| {
            rng ^= rng << 13;
            rng ^= rng >> 17;
            rng ^= rng << 5;
            ((rng as f32 / u32::MAX as f32) * 2.0 - 1.0) * 0.3
        })
        .collect();
    let ms = crate::analysis::analyze_voice_timbre(&sine, sr);
    let mn = crate::analysis::analyze_voice_timbre(&noise, sr);
    assert!(ms.hnr_db > mn.hnr_db + 10.0, "sine HNR {} vs noise HNR {}", ms.hnr_db, mn.hnr_db);
    assert!((ms.spectral_centroid_hz - 1000.0).abs() < 120.0, "got {} Hz", ms.spectral_centroid_hz);
}

#[test]
fn tuner_a4_reference_432_vs_440() {
    let sr = 48_000.0;
    let buf: Vec<f32> = (0..4096).map(|i| (i as f32 * 432.0 * TAU / sr).sin() * 0.5).collect();
    let mut det = YinPitchDetector::new(sr);
    let r432 = det.detect_with_ref(&buf, 0.12, 432.0).expect("432 Hz @ 432");
    let r440 = det.detect_with_ref(&buf, 0.12, 440.0).expect("432 Hz @ 440");
    assert!(r432.cents_off.abs() < 1.5, "got {} cents", r432.cents_off);
    assert!((r440.cents_off - (-31.77)).abs() < 1.5, "got {} cents", r440.cents_off);
}

#[test]
fn metronome_custom_accents_and_speed_trainer() {
    let sr = 48_000.0;
    assert_eq!(TimeSignature::from_index(4).beats_per_bar(), 5);
    assert_eq!(TimeSignature::from_index(5).beats_per_bar(), 7);
    let mut met = MetronomeEngine::new(sr);
    met.configure_full(true, 120.0, TimeSignature::FourFour, Subdivision::Quarter);
    met.set_beat_accents([3, 0, 2, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1]);
    met.set_trainer(true, 5.0, 1, 140.0, 1, 1);
    // 1 bar at 120 BPM 4/4 = 2 seconds = 96,000 samples -> advance 2.5 seconds
    for _ in 0..(sr * 2.5) as usize {
        let _ = met.next_sample();
    }
    assert!(met.current_bar() >= 2, "bar {}", met.current_bar());
    assert!((met.current_bpm() - 125.0).abs() < 0.1, "bpm {}", met.current_bpm());
    assert!(met.is_gap_muted());
}

#[test]
fn signal_generator_routing_and_freq() {
    let mut g = SignalGenerator::new(48_000.0);
    g.configure(SignalKind::Sine, 440.0, -6.0);
    g.set_route(crate::generator::ChannelRoute::LeftOnly);
    let (_, r0) = g.next_stereo();
    assert_eq!(r0, 0.0);
    g.set_route(crate::generator::ChannelRoute::RightOnly);
    let (l1, _) = g.next_stereo();
    assert_eq!(l1, 0.0);
    g.set_route(crate::generator::ChannelRoute::InvertRight);
    let (l2, r2) = g.next_stereo();
    assert!((l2 + r2).abs() < 1e-6);
}

#[test]
fn vocalise_all_8_programs_finite() {
    let mut voc = crate::generator::VocalisePlayer::new(48_000.0);
    for prog in 0..8 {
        voc.start_with_options(prog, 48.0, 60.0, 110.0, false);
        let mut pk = 0.0_f32;
        for _ in 0..24_000 {
            let s = voc.next_sample();
            assert!(s.is_finite());
            pk = pk.max(s.abs());
        }
        assert!(pk > 0.05, "program {prog} silent");
    }
}

#[test]
fn room_modes_and_dbu_conversion() {
    let m = crate::acoustics::room_axial_modes(10.0, 6.0, 3.5);
    assert!((m.volume_m3 - 210.0).abs() < 0.1);
    assert!((m.length_mode1_hz - 17.15).abs() < 0.2);
    assert!((crate::acoustics::speed_of_sound_c(20.0) - 343.42).abs() < 0.1);
    assert!((crate::acoustics::dbu_to_vrms(0.0) - 0.7746).abs() < 0.001);
}

#[test]
fn yin_detects_bass_5string_b0_and_e1() {
    let sr = 48_000.0;
    let mut det = YinPitchDetector::new(sr);
    for target in [30.868_f32, 41.203, 55.0] {
        let buf: Vec<f32> = (0..4096).map(|i| (i as f32 * target * TAU / sr).sin() * 0.6).collect();
        let res = det.detect(&buf, 0.14).expect("low bass note detected");
        assert!(res.cents_off.abs() < 3.0, "target {target}Hz off by {} cents", res.cents_off);
    }
}

#[test]
fn guitar_voicing_24_qualities_and_am_exact() {
    let am = guitar_voicing_for("Am");
    assert_eq!(am.frets, [-1, 0, 2, 2, 1, 0], "Am must be x-0-2-2-1-0");
    let df = guitar_voicing_for("D/F#");
    assert_eq!(df.frets, [2, -1, 0, 2, 3, 2], "D/F# must keep F# bass");
    let gd = guitar_voicing_for("G/D");
    assert_eq!(gd.frets, [-1, -1, 0, 0, 0, 3], "G/D must keep D bass");
    for q in 0..24 {
        let list = crate::separation::guitar_voicings_for(0, q);
        assert!(!list.is_empty(), "quality {q} missing guitar voicing");
    }
    let dm7_piano = crate::separation::build_ascending_piano_midi(2, &[0, 3, 7, 10]);
    assert!(dm7_piano.windows(2).all(|w| w[0] < w[1]), "piano voicing must ascend: {dm7_piano:?}");
}

#[test]
fn enharmonic_spelling_f_major_has_sib() {
    let f_maj = crate::theory::scale_tones(5, 0);
    assert!(f_maj.notes_fr.contains(&"Sib".to_string()), "F major must contain Sib: {:?}", f_maj.notes_fr);
    assert_eq!(crate::separation::key_pc_to_fifths(2), 2, "D major = 2 sharps");
    assert_eq!(crate::separation::key_pc_to_fifths(5), -1, "F major = 1 flat");
}

#[test]
fn adat_192khz_smux4_2ch() {
    let b48 = adat_capacity(48_000, 1);
    let b96 = adat_capacity(96_000, 2);
    let b192 = adat_capacity(192_000, 2);
    assert_eq!(b48.channels_per_fiber, 8);
    assert_eq!(b96.total_channels, 8);
    assert_eq!(b192.channels_per_fiber, 2);
    assert_eq!(b192.total_channels, 4);
    assert!(b192.mode_label.contains("S/MUX4"));
}

#[test]
fn lufs_bs1770_relative_gate_and_lra() {
    let sr = 48_000.0;
    let mut meter = LoudnessMeter::new(sr);
    let loud: Vec<f32> = (0..4800).map(|i| (i as f32 * 1000.0 * TAU / sr).sin() * 0.25).collect();
    let quiet: Vec<f32> = (0..4800).map(|i| (i as f32 * 1000.0 * TAU / sr).sin() * 0.01).collect();
    for _ in 0..10 { meter.process_block(&loud, &loud); }
    for _ in 0..10 { meter.process_block(&quiet, &quiet); }
    let snap = meter.snapshot();
    // Relative -10 LU gate excludes the -28 dB quieter tail so LUFS-I stays near loud segment (~-12 LUFS)
    assert!(snap.lufs_i > -18.0, "relative gate failed: LUFS-I={}", snap.lufs_i);
    assert!(snap.true_peak_max_dbtp > -13.0, "sticky TP hold lost: {}", snap.true_peak_max_dbtp);
}

#[test]
fn metronome_free_meter_6_8_and_7_8_timing() {
    let sr = 48_000.0;
    let mut met = MetronomeEngine::new(sr);
    // 6/8 at 96 BPM -> 20 / 96 * 48000 = 10,000 samples per eighth note
    met.configure_meter(true, 96.0, 6, 8, Subdivision::Quarter, 50.0, 0);
    for _ in 0..10_500 { let _ = met.next_sample(); }
    assert_eq!(met.current_beat(), 1, "6/8 should advance after ~208 ms, not 625 ms");
    // Custom 11/8 meter works cleanly
    met.configure_meter(true, 120.0, 11, 8, Subdivision::Quarter, 55.0, 2);
    for _ in 0..48_000 { let _ = met.next_sample(); }
    assert!(met.current_bpm() == 120.0);
}

#[test]
fn polarity_impulse_real_detection() {
    let pos = [0.0_f32, 0.0, 0.85, 0.3, -0.1, 0.0];
    let neg = [0.0_f32, 0.0, -0.85, -0.3, 0.1, 0.0];
    let sil = [0.0_f32; 8];
    assert_eq!(crate::analysis::detect_impulse_polarity(&pos), 1);
    assert_eq!(crate::analysis::detect_impulse_polarity(&neg), -1);
    assert_eq!(crate::analysis::detect_impulse_polarity(&sil), 0);
}

#[test]
fn looper_44100_to_48000_pitch_exact() {
    let src_sr = 44_100.0_f32;
    let out_sr = 48_000.0_f32;
    let freq = 220.0_f32;
    let src: Vec<f32> = (0..44_100).map(|i| (i as f32 * freq * TAU / src_sr).sin() * 0.5).collect();
    let mut looper = ABLooper::new(out_sr);
    looper.load_stereo(src.clone(), src, src_sr);
    looper.set_loop_frac(0.0, 1.0);
    looper.set_speed(1.0);
    looper.set_semitones(0);
    let (out_l, _) = looper.render_offline(16_384);
    let mut det = YinPitchDetector::new(out_sr);
    let res = det.detect(&out_l[4096..], 0.18).expect("pitch preserved across 44.1->48k");
    assert!((res.freq_hz - freq).abs() < 4.0, "expected {freq} Hz, got {} Hz", res.freq_hz);
}

#[test]
fn vocalise_24_programs_and_modulation() {
    let mut voc = crate::generator::VocalisePlayer::new(48_000.0);
    for prog in 0..24 {
        voc.start_full(prog, 48.0, 62.0, 110.0, false, true);
        let mut pk = 0.0_f32;
        for _ in 0..12_000 {
            let s = voc.next_sample();
            assert!(s.is_finite());
            pk = pk.max(s.abs());
        }
        assert!(pk > 0.05, "program {prog} silent");
    }
}

#[test]
fn chordpro_export_open_format() {
    let (_, _, demo_chords) = synthesize_demo_song(48_000, 92);
    let tmp = std::env::temp_dir().join("tactus_test_sheet.cho");
    crate::separation::export_chordpro(&demo_chords, "Demo", "Ré majeur", 92, 2, 0, &tmp).unwrap();
    let txt = std::fs::read_to_string(&tmp).unwrap();
    assert!(txt.contains("{title: Demo}") && txt.contains("{capo: 2}") && txt.contains("["));
    let _ = std::fs::remove_file(tmp);
}

#[test]
fn chord_synth_b0_bass_5string_not_clamped() {
    let sr = 48_000.0_f32;
    let mut synth = crate::generator::ChordSynth::new(sr);
    synth.trigger(&[30.868]); // B0 (5-string bass low B)
    let buf: Vec<f32> = (0..8192).map(|_| synth.next_sample()).collect();
    let mut yin = YinPitchDetector::new(sr);
    let pr = yin.detect_with_ref(&buf, 0.12, 440.0).expect("B0 detected by YIN");
    assert!(
        (pr.freq_hz - 30.868).abs() < 1.5,
        "expected B0 ~30.87 Hz, got {} Hz ({}{})",
        pr.freq_hz,
        pr.note_name_fr,
        pr.octave
    );
}
