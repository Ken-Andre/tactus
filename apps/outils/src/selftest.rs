use std::path::Path;
use std::time::Instant;

use core_audio::write_wav24_stereo;
use core_dsp::{
    dynamics::{LimiterMode, TruePeakMasterLimiter},
    fft::{RtaAnalyzer, RTA_BINS},
    generator::{DroneSynth, MetronomeEngine, SignalGenerator, SignalKind, Subdivision, TimeSignature, VocalisePlayer},
    looper::ABLooper,
    separation::{
        export_chordpro, export_midi, export_musicxml, guitar_voicing_for, separate_stems_dsp,
        synthesize_demo_guitar_loop, synthesize_demo_song,
    },
};
use core_ui::{
    render_ab_looper, render_circle_of_fifths, render_guitar_chord, render_piano_keyboard,
    render_rta, render_stems_bay, render_true_peak_meters, render_tuner_arc,
    render_voice_pianoroll, Surface,
};

pub fn run_self_test(out_dir: &Path) -> Result<(), String> {
    std::fs::create_dir_all(out_dir).map_err(|e| format!("Création dossier QA : {e}"))?;
    let sr = 48_000u32;
    let srf = sr as f32;
    let mut lim = TruePeakMasterLimiter::new(srf, LimiterMode::Live, -1.0, 30.0, true);

    // 1. Calibrated 1000 Hz sine (-6 dBFS)
    let mut gen = SignalGenerator::new(srf);
    gen.configure(SignalKind::Sine, 1000.0, -6.0);
    let sine_l: Vec<f32> = (0..sr).map(|_| { let s = gen.next_sample(); lim.process_stereo(s, s).0 }).collect();
    write_wav24_stereo(&out_dir.join("sine_1000.wav"), &sine_l, &sine_l, sr)?;

    // 2. Pink noise (-18 dBFS)
    lim.reset();
    gen.configure(SignalKind::PinkNoise, 1000.0, -18.0);
    let pink_l: Vec<f32> = (0..sr * 2).map(|_| { let s = gen.next_sample(); lim.process_stereo(s, s).0 }).collect();
    write_wav24_stereo(&out_dir.join("pink_noise.wav"), &pink_l, &pink_l, sr)?;

    // 3. Metronome 6/8 at 96 BPM (4 seconds)
    lim.reset();
    let mut met = MetronomeEngine::new(srf);
    met.configure_full(true, 96.0, TimeSignature::SixEight, Subdivision::Quarter);
    let met_l: Vec<f32> = (0..sr * 4).map(|_| { let s = met.next_sample(); lim.process_stereo(s, s).0 }).collect();
    write_wav24_stereo(&out_dir.join("metronome_6_8_96bpm.wav"), &met_l, &met_l, sr)?;

    // 4. Drone Ré2 (73.42 Hz)
    lim.reset();
    let mut drone = DroneSynth::new(srf);
    drone.configure(true, 73.42);
    let dr_l: Vec<f32> = (0..sr * 2).map(|_| { let s = drone.next_sample(); lim.process_stereo(s, s).0 }).collect();
    write_wav24_stereo(&out_dir.join("drone_re2.wav"), &dr_l, &dr_l, sr)?;

    // 5. Vocalise Arpège majeur (Do3..Do4)
    lim.reset();
    let mut voc = VocalisePlayer::new(srf);
    voc.start(2, 48.0, 60.0);
    let voc_l: Vec<f32> = (0..(srf * 6.5) as usize).map(|_| { let s = voc.next_sample(); lim.process_stereo(s, s).0 }).collect();
    write_wav24_stereo(&out_dir.join("vocalise_arpege.wav"), &voc_l, &voc_l, sr)?;

    // 6. Demo guitar A-B looper at 75% speed
    let (gl, gr) = synthesize_demo_guitar_loop(sr);
    let mut looper = ABLooper::new(srf);
    looper.load_stereo(gl, gr, srf);
    looper.set_loop_frac(0.25, 0.72);
    looper.set_speed(0.75);
    let (ll, lr) = looper.render_offline(sr as usize * 3);
    write_wav24_stereo(&out_dir.join("looper_75pct.wav"), &ll, &lr, sr)?;

    // 7. Offline 4-stem DSP separation + MIDI + MusicXML export
    let (dl, dr, demo_chords) = synthesize_demo_song(sr, 92);
    let stems = separate_stems_dsp("Cantique_Demo_48kHz.wav", &dl, &dr, sr, "demo0001".into());
    write_wav24_stereo(&out_dir.join("stem_voix.wav"), &stems.vocal_l, &stems.vocal_r, sr)?;
    write_wav24_stereo(&out_dir.join("stem_basse.wav"), &stems.bass_l, &stems.bass_r, sr)?;
    write_wav24_stereo(&out_dir.join("stem_batterie.wav"), &stems.drums_l, &stems.drums_r, sr)?;
    export_midi(&demo_chords, 92, &out_dir.join("export.mid"))?;
    export_musicxml(&demo_chords, "Cantique Demo", 2, 92, &out_dir.join("export.musicxml"))?;
    export_chordpro(&demo_chords, "Cantique Demo", "Ré majeur", 92, 0, 0, &out_dir.join("export.cho"))?;

    // 8. SharedPixelBuffer rendering benchmark (50 iterations per canvas, realistic pixel dimensions)
    let mut s_voix = Surface::new(760, 290);
    let hist: Vec<(f32, f32)> = (0..120).map(|i| (57.0 + (i as f32 * 0.1).sin() * 3.0, (i % 15) as f32)).collect();
    let t0 = Instant::now();
    for _ in 0..50 {
        render_voice_pianoroll(&mut s_voix, &hist, Some(60.0));
    }
    let ms_voix = t0.elapsed().as_secs_f64() * 1000.0 / 50.0;

    let mut s_stems = Surface::new(780, 290);
    let envs = [
        stems.report.env_vocal.as_slice(),
        stems.report.env_bass.as_slice(),
        stems.report.env_drums.as_slice(),
        stems.report.env_other.as_slice(),
    ];
    let t1 = Instant::now();
    for _ in 0..50 {
        render_stems_bay(&mut s_stems, envs, &demo_chords, 0.42);
    }
    let ms_stems = t1.elapsed().as_secs_f64() * 1000.0 / 50.0;

    let mut s_loop = Surface::new(660, 250);
    let env_g = looper.sample_envelope(180);
    let t2 = Instant::now();
    for _ in 0..50 {
        render_ab_looper(&mut s_loop, &env_g, 0.25, 0.72, 0.48);
    }
    let ms_loop = t2.elapsed().as_secs_f64() * 1000.0 / 50.0;

    let mut s_rta = Surface::new(740, 290);
    let mut rta = RtaAnalyzer::new(srf);
    rta.push_samples(&pink_l[..8192]);
    rta.compute();
    let live: &[f32; RTA_BINS] = rta.live_curve();
    let peak: &[f32; RTA_BINS] = rta.peak_curve();
    let t3 = Instant::now();
    for _ in 0..50 {
        render_rta(&mut s_rta, live, peak, 250.0);
    }
    let ms_rta = t3.elapsed().as_secs_f64() * 1000.0 / 50.0;

    let mut s_tp = Surface::new(112, 260);
    let mut s_tu = Surface::new(260, 128);
    let mut s_gu = Surface::new(132, 126);
    let mut s_pk = Surface::new(350, 108);
    let mut s_cf = Surface::new(204, 204);
    let g_bm7 = guitar_voicing_for("Bm7");
    let t4 = Instant::now();
    for _ in 0..50 {
        render_true_peak_meters(&mut s_tp, -1.4, -2.1, -1.2, -1.5);
        render_tuner_arc(&mut s_tu, -1.0, true);
        render_guitar_chord(&mut s_gu, &g_bm7);
        render_piano_keyboard(&mut s_pk, &[59, 62, 66, 69]);
        render_circle_of_fifths(&mut s_cf, 2, false);
    }
    let ms_widgets = t4.elapsed().as_secs_f64() * 1000.0 / 50.0;

    println!("=== TACTUS OUTILS 0.1.0 SELF-TEST ===");
    println!("WAV24 + MIDI + MusicXML écrits dans : {}", out_dir.display());
    println!("Benchmark SharedPixelBuffer (moyenne sur 50 frames CPU logiciel) :");
    println!("  Voix Piano-roll   (760x290) : {ms_voix:.2} ms/frame ({:.0} FPS max)", 1000.0 / ms_voix.max(0.01));
    println!("  Stems 4 pistes    (780x290) : {ms_stems:.2} ms/frame ({:.0} FPS max)", 1000.0 / ms_stems.max(0.01));
    println!("  Boucle A-B        (660x250) : {ms_loop:.2} ms/frame ({:.0} FPS max)", 1000.0 / ms_loop.max(0.01));
    println!("  RTA/FFT log       (740x290) : {ms_rta:.2} ms/frame ({:.0} FPS max)", 1000.0 / ms_rta.max(0.01));
    println!("  5 mini-instruments          : {ms_widgets:.2} ms/frame");
    Ok(())
}
