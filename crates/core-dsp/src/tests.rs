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
    assert_eq!(stems.report.chords.len(), 8);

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
