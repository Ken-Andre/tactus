#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod selftest;

use std::cell::RefCell;
use std::collections::VecDeque;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::{Duration, Instant};

use core_audio::{decode_audio_file, AudioCommand, AudioEngineHandle, StemBuffers};
use core_dsp::{
    acoustics::{adat_capacity, delay_from_distance_m, speaker_headroom},
    analysis::{analyze_voice_history, stereo_phase_correlation, YinPitchDetector},
    fft::RtaAnalyzer,
    generator::{SignalKind, Subdivision, TimeSignature},
    lin_to_db,
    loudness::LoudnessMeter,
    separation::{
        export_midi, export_musicxml, fnv1a_hash, lookup_voicing, separate_stems_dsp,
        synthesize_demo_guitar_loop, synthesize_demo_song, transpose_chord_symbol, ChordMeasure,
        SeparationReport, CIRCLE_OF_FIFTHS,
    },
};
use core_ui::{
    cof_hit_test_index, piano_hit_test_midi, render_ab_looper, render_circle_of_fifths,
    render_guitar_chord, render_phase_correlator, render_piano_keyboard, render_rta,
    render_stems_bay, render_true_peak_meters, render_tuner_arc, render_voice_pianoroll, Surface,
};
use core_workers::{
    cache_summary, clear_all_cache, current_process_memory_mb, delete_cache_entry,
    list_cache_entries, load_config, save_config, write_json_cache, ThemeMode,
};
use slint::{Color, ModelRc, Timer, TimerMode, VecModel};

slint::include_modules!();

struct AppState {
    // Live analysis DSP
    rta: RtaAnalyzer,
    loudness: LoudnessMeter,
    yin: YinPitchDetector,
    analysis_l: Vec<f32>,
    analysis_r: Vec<f32>,
    pitch_history: VecDeque<(f32, f32)>,
    sample_rate: u32,

    // Pre-allocated pixel surfaces (0 alloc per frame)
    s_voix: Surface,
    s_voix_piano: Surface,
    s_stems: Surface,
    s_guitar: Surface,
    s_sep_piano: Surface,
    s_looper: Surface,
    s_tuner: Surface,
    s_cof: Surface,
    s_rta: Surface,
    s_meters: Surface,
    s_phase: Surface,

    // Family 0: Voix
    vocalise_playing: bool,
    audition_midi: u8,

    // Family 1: Séparation
    sep_report: SeparationReport,
    sep_playing: bool,
    sep_loop: bool,
    sep_selected_bar: usize,
    sep_transpose: i32,
    stem_gains: [f32; 4],
    stem_solos: [bool; 4],
    stem_mutes: [bool; 4],
    last_sep_pos: f32,

    // Family 2: Pratique
    looper_env: Vec<f32>,
    looper_dur_s: f32,
    looper_playing: bool,
    looper_speed: f32,
    looper_semi: i32,
    looper_a: f32,
    looper_b: f32,
    metro_playing: bool,
    metro_bpm: f32,
    metro_sig: i32,
    metro_subdiv: i32,
    tap_times: VecDeque<Instant>,
    cof_idx: usize,
    drone_active: bool,

    // Family 3: Trousse
    gen_active: bool,
    gen_kind: i32,
    gen_level_db: f32,
    rta_cursor_hz: f32,
    loopback: bool,
    dark: bool,
    tick: u64,
}

fn fmt_time(sec: f32) -> String {
    let s = sec.max(0.0).round() as u32;
    format!("{:02}:{:02}", s / 60, s % 60)
}

fn fmt_time_tenth(sec: f32) -> String {
    let s = sec.max(0.0);
    let m = (s / 60.0).floor() as u32;
    let rem = s - (m * 60) as f32;
    format!("{m:02}:{rem:04.1}")
}

fn fmt_comma(v: f32, dec: usize) -> String {
    format!("{v:.dec$}").replace('.', ",").replace('-', "−")
}

fn build_stem_rows(st: &AppState) -> ModelRc<StemRow> {
    let names = ["Voix", "Basse", "Batterie", "Autres"];
    let swatches = [
        Color::from_rgb_u8(0xEA, 0xE6, 0xDE),
        Color::from_rgb_u8(0x4F, 0xB3, 0xA2),
        Color::from_rgb_u8(0xD4, 0x88, 0x2A),
        Color::from_rgb_u8(0x94, 0x9B, 0xA6),
    ];
    let rows: Vec<StemRow> = (0..4)
        .map(|i| {
            let db = lin_to_db(st.stem_gains[i]).max(-60.0);
            let db_text = if st.stem_gains[i] < 0.002 {
                "−∞ dB".into()
            } else {
                format!("{} dB", fmt_comma(db, 1))
            };
            StemRow {
                name: names[i].into(),
                db_text: db_text.into(),
                level: st.stem_gains[i],
                solo: st.stem_solos[i],
                mute: st.stem_mutes[i],
                swatch: swatches[i],
            }
        })
        .collect();
    ModelRc::from(Rc::new(VecModel::from(rows)))
}

fn build_chord_cells(st: &AppState) -> (ModelRc<ChordCell>, ChordMeasure) {
    let mut cells = Vec::with_capacity(8);
    let src = &st.sep_report.chords;
    for i in 0..8 {
        if let Some(c) = src.get(i) {
            let sym = transpose_chord_symbol(&c.symbol, st.sep_transpose);
            let active = i == st.sep_selected_bar;
            let bar = if active {
                format!("Mes. {} · actif", c.bar_index)
            } else {
                format!("Mes. {}", c.bar_index)
            };
            cells.push(ChordCell {
                bar: bar.into(),
                symbol: sym.into(),
                degree: c.degree.clone().into(),
                active,
            });
        } else {
            cells.push(ChordCell {
                bar: format!("Mes. {}", i + 1).into(),
                symbol: "—".into(),
                degree: "".into(),
                active: false,
            });
        }
    }
    let active_cm = src
        .get(st.sep_selected_bar)
        .cloned()
        .unwrap_or_else(|| ChordMeasure {
            bar_index: 1,
            symbol: "D".into(),
            root_pc: 2,
            quality: "".into(),
            degree: "I".into(),
            start_s: 0.0,
            end_s: 2.0,
        });
    (ModelRc::from(Rc::new(VecModel::from(cells))), active_cm)
}

fn sync_separation_ui(win: &OutilsWindow, st: &mut AppState) {
    win.set_sep_file_title(st.sep_report.title.clone().into());
    win.set_sep_file_meta(
        format!(
            "{} · {} BPM · {}",
            fmt_time(st.sep_report.duration_s),
            st.sep_report.bpm,
            st.sep_report.key_name_fr
        )
        .into(),
    );
    win.set_stems_rows(build_stem_rows(st));
    let (cells, cm) = build_chord_cells(st);
    win.set_chord_cells(cells);

    let sym = transpose_chord_symbol(&cm.symbol, st.sep_transpose);
    let voicing = lookup_voicing(&sym, &cm.degree);
    win.set_sep_active_chord(voicing.symbol.clone().into());
    win.set_sep_active_notes(voicing.notes_fr.join(" · ").into());
    win.set_sep_guitar_label(format!("Guitare · {}", voicing.guitar.label).into());
    win.set_sep_transpose(st.sep_transpose);

    render_guitar_chord(&mut st.s_guitar, &voicing.guitar);
    win.set_guitar_img(st.s_guitar.to_image());
    render_piano_keyboard(&mut st.s_sep_piano, &voicing.piano_midi);
    win.set_sep_piano_img(st.s_sep_piano.to_image());

    let envs = [
        st.sep_report.env_vocal.as_slice(),
        st.sep_report.env_bass.as_slice(),
        st.sep_report.env_drums.as_slice(),
        st.sep_report.env_other.as_slice(),
    ];
    render_stems_bay(&mut st.s_stems, envs, &st.sep_report.chords, st.last_sep_pos);
    win.set_stems_canvas(st.s_stems.to_image());

    let cs = cache_summary();
    let size_str = if cs.total_bytes < 1024 * 1024 {
        format!("{} Ko", (cs.total_bytes + 1023) / 1024)
    } else {
        format!("{:.1} Mo", cs.total_mb).replace('.', ",")
    };
    win.set_sep_cache_info(
        format!("Cache : {} morceau(x) ({size_str})", cs.track_count).into(),
    );
    win.set_sep_time(
        format!(
            "{} / {}",
            fmt_time(st.last_sep_pos * st.sep_report.duration_s),
            fmt_time(st.sep_report.duration_s)
        )
        .into(),
    );
    let rows: Vec<CacheRow> = list_cache_entries()
        .into_iter()
        .map(|e| CacheRow {
            hash: e.hash.into(),
            title: e.title.into(),
            meta: e.meta.into(),
            size_text: format!("{} Ko", e.size_kb).into(),
        })
        .collect();
    win.set_cache_entries(ModelRc::from(Rc::new(VecModel::from(rows))));
}

fn sync_cof_ui(win: &OutilsWindow, st: &mut AppState) {
    let ck = &CIRCLE_OF_FIFTHS[st.cof_idx % 12];
    win.set_cof_selected(ck.index as i32);
    win.set_cof_major_label(ck.major_fr.into());
    win.set_cof_rel_label(
        format!("Relatif : {} · Armure : {} ({})", ck.minor_fr, ck.signature, ck.altered).into(),
    );
    win.set_cof_degrees(ck.degrees_text.into());
    win.set_drone_label(format!("Bourdon : {}", ck.drone_label).into());
    win.set_drone_freq_text(format!("{} Hz", fmt_comma(ck.drone_hz, 1)).into());
    render_circle_of_fifths(&mut st.s_cof, ck.index, st.dark);
    win.set_cof_img(st.s_cof.to_image());
}

fn hint_for_page(page: i32) -> &'static str {
    match page {
        0 => "Premier réglage : chante une note tenue ou lance une vocalise.",
        1 => "Dépose un fichier audio : les 4 pistes sont mises en cache disque.",
        2 => "Place A et B pour ralentir un passage sans changer la hauteur.",
        _ => "Surveille le True Peak (dBTP) : reste sous −1,0 dBTP avant le DAC.",
    }
}

fn update_field_calcs(win: &OutilsWindow) {
    let dist_m = win
        .get_calc_dist_m()
        .replace(',', ".")
        .parse::<f32>()
        .unwrap_or(12.0);
    let dr = delay_from_distance_m(dist_m, 48_000);
    win.set_calc_delay_out(
        format!("{} ms · {} smp", fmt_comma(dr.delay_ms, 2), dr.delay_samples).into(),
    );
    let sr = win.get_calc_adat_sr() as u32;
    let ab = adat_capacity(sr, 1);
    win.set_calc_adat_out(
        format!(
            "{} ch / fibre ({})",
            ab.channels_per_fiber,
            if ab.smux_active { "S/MUX" } else { "96 kHz : 4 ch" }
        )
        .into(),
    );
    let watts = win
        .get_calc_watts()
        .replace(',', ".")
        .parse::<f32>()
        .unwrap_or(300.0);
    let sh = speaker_headroom(watts, 8.0, 95.0, 1.0);
    win.set_calc_spl_out(format!("{} dB SPL @ 1 m", fmt_comma(sh.spl_at_1m, 1)).into());
}

fn main() -> Result<(), slint::PlatformError> {
    let args: Vec<String> = std::env::args().collect();
    if let Some(pos) = args.iter().position(|a| a == "--self-test") {
        let dir = args
            .get(pos + 1)
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("qa_artifacts"));
        if let Err(e) = selftest::run_self_test(&dir) {
            eprintln!("SELF-TEST ERREUR : {e}");
            std::process::exit(1);
        }
        return Ok(());
    }

    let mut cfg = load_config();
    if let Some(pos) = args.iter().position(|a| a == "--theme") {
        if let Some(val) = args.get(pos + 1) {
            cfg.theme = match val.as_str() {
                "dark" => ThemeMode::Dark,
                "light" => ThemeMode::Light,
                _ => ThemeMode::Auto,
            };
        }
    }
    let start_page = args
        .iter()
        .position(|a| a == "--page")
        .and_then(|p| args.get(p + 1))
        .map(|s| match s.as_str() {
            "separation" => 1,
            "pratique" => 2,
            "trousse" => 3,
            _ => 0,
        })
        .unwrap_or(0);
    let start_subtab = args
        .iter()
        .position(|a| a == "--subtab")
        .and_then(|p| args.get(p + 1))
        .and_then(|s| s.parse::<i32>().ok())
        .unwrap_or(0)
        .clamp(0, 3);

    // Try starting real duplex cpal audio engine (graceful None if headless / no driver)
    let engine: Option<Rc<AudioEngineHandle>> = AudioEngineHandle::start_default().ok().map(Rc::new);
    let sr = engine.as_ref().map(|e| e.sample_rate()).unwrap_or(48_000);

    // Prepare built-in copyright-free demo song & guitar loop immediately offline
    let (demo_l, demo_r, demo_chords) = synthesize_demo_song(sr, 92);
    let demo_hash = "demo_cantique_92bpm".to_string();
    let separated = separate_stems_dsp(
        "Cantique_Demo_48kHz.wav",
        &demo_l,
        &demo_r,
        sr,
        demo_hash.clone(),
    );
    let mut demo_report: SeparationReport = separated.report.clone();
    // Use the exact known progression & BPM on the built-in demo song so bar 4 is Bm7 @ 92 BPM
    demo_report.bpm = 92;
    demo_report.chords = demo_chords;
    let _ = write_json_cache(&demo_hash, "report.json", &demo_report);

    // Seed initial RTA buffer (pink noise + demo harmonic energy) before freeing demo buffers
    let mut rta_seed_l = vec![0.0_f32; 8192];
    let mut rta_seed_r = vec![0.0_f32; 8192];
    let mut pink_gen = core_dsp::generator::SignalGenerator::new(sr as f32);
    pink_gen.configure(SignalKind::PinkNoise, 1000.0, -14.0);
    for i in 0..8192 {
        let p = pink_gen.next_sample();
        let d = demo_l.get(i).copied().unwrap_or(0.0) * 0.45;
        rta_seed_l[i] = p + d;
        rta_seed_r[i] = p + demo_r.get(i).copied().unwrap_or(0.0) * 0.45;
    }
    drop(demo_l);
    drop(demo_r);

    let (guitar_l, guitar_r) = synthesize_demo_guitar_loop(sr);
    let mut looper_tmp = core_dsp::looper::ABLooper::new(sr as f32);
    looper_tmp.load_stereo(guitar_l.clone(), guitar_r.clone(), sr as f32);
    let looper_env = looper_tmp.sample_envelope(200);
    let looper_dur_s = looper_tmp.duration_s();
    drop(looper_tmp);

    if let Some(ref eng) = engine {
        eng.send(AudioCommand::LoadStems(Box::new(StemBuffers::from_f32_stems(
            sr,
            &separated.vocal_l,
            &separated.bass_l,
            &separated.drums_l,
            &separated.other_l,
            &separated.other_r,
        ))));
        eng.send(AudioCommand::LoadLooper {
            left: guitar_l,
            right: guitar_r,
            sample_rate: sr,
        });
        eng.send(AudioCommand::SetMonitorLoopback(true));
    }
    drop(separated);

    // Seed pleasant realistic initial history curve so Voix screen looks alive immediately
    let mut pitch_history = VecDeque::with_capacity(140);
    for i in 0..90 {
        let t = i as f32 / 90.0;
        let m = 57.0 + (t * 6.5).sin() * 2.2 - (t * 2.2).cos() * 0.8;
        let c = if i > 65 { 3.5 } else if (30..38).contains(&i) { 26.0 } else { 14.0 };
        pitch_history.push_back((m, c));
    }

    let dark = matches!(cfg.theme, ThemeMode::Dark);
    let mut state = AppState {
        rta: RtaAnalyzer::new(sr as f32),
        loudness: LoudnessMeter::new(sr as f32),
        yin: YinPitchDetector::new(sr as f32),
        analysis_l: Vec::with_capacity(8192),
        analysis_r: Vec::with_capacity(8192),
        pitch_history,
        sample_rate: sr,
        s_voix: Surface::new(780, 290),
        s_voix_piano: Surface::new(380, 108),
        s_stems: Surface::new(820, 280),
        s_guitar: Surface::new(126, 120),
        s_sep_piano: Surface::new(340, 106),
        s_looper: Surface::new(680, 250),
        s_tuner: Surface::new(260, 124),
        s_cof: Surface::new(180, 180),
        s_rta: Surface::new(730, 290),
        s_meters: Surface::new(112, 260),
        s_phase: Surface::new(640, 148),
        vocalise_playing: false,
        audition_midi: 57,
        sep_report: demo_report,
        sep_playing: false,
        sep_loop: true,
        sep_selected_bar: 3, // Bar 4: Bm7
        sep_transpose: 0,
        stem_gains: [1.0, 0.76, 0.65, 0.50],
        stem_solos: [false; 4],
        stem_mutes: [false; 4],
        last_sep_pos: 0.415,
        looper_env,
        looper_dur_s,
        looper_playing: false,
        looper_speed: 0.75,
        looper_semi: 0,
        looper_a: 0.25,
        looper_b: 0.72,
        metro_playing: false,
        metro_bpm: 96.0,
        metro_sig: 3,
        metro_subdiv: 1,
        tap_times: VecDeque::with_capacity(8),
        cof_idx: 2, // Ré majeur
        drone_active: false,
        gen_active: false,
        gen_kind: 0,
        gen_level_db: -20.0,
        rta_cursor_hz: 250.0,
        loopback: true,
        dark,
        tick: 0,
    };

    // Prime RTA with a realistic wideband pink + harmonic frame so Trousse screen reads 20 Hz..20 kHz immediately
    state.rta.push_samples(&rta_seed_l);
    state.rta.compute();
    state.loudness.process_block(&rta_seed_l[..4800], &rta_seed_r[..4800]);

    let win = OutilsWindow::new()?;
    win.set_dark_mode(dark);
    win.set_active_page(start_page);
    win.set_sub_tab(start_subtab);
    win.set_show_onboarding(cfg.show_onboarding);
    win.set_hint_text(hint_for_page(start_page).into());
    update_field_calcs(&win);

    // Initial renders for all optical instruments
    render_voice_pianoroll(&mut state.s_voix, &state.pitch_history.iter().copied().collect::<Vec<_>>(), None);
    win.set_voix_canvas(state.s_voix.to_image());
    render_piano_keyboard(&mut state.s_voix_piano, &[state.audition_midi]);
    win.set_voix_piano(state.s_voix_piano.to_image());
    sync_separation_ui(&win, &mut state);
    render_ab_looper(&mut state.s_looper, &state.looper_env, state.looper_a, state.looper_b, 0.46);
    win.set_looper_canvas(state.s_looper.to_image());
    render_tuner_arc(&mut state.s_tuner, -1.0, true);
    win.set_tuner_img(state.s_tuner.to_image());
    sync_cof_ui(&win, &mut state);
    render_rta(&mut state.s_rta, state.rta.live_curve(), state.rta.peak_curve(), state.rta_cursor_hz);
    win.set_rta_img(state.s_rta.to_image());
    let snap = state.loudness.snapshot();
    render_true_peak_meters(&mut state.s_meters, snap.peak_l_db, snap.peak_r_db, snap.true_peak_l_dbtp, snap.true_peak_r_dbtp);
    win.set_meters_img(state.s_meters.to_image());
    win.set_tp_max_text(fmt_comma(snap.true_peak_max_dbtp, 1).into());
    win.set_lufs_m_text(fmt_comma(snap.lufs_m, 1).into());
    win.set_lufs_s_text(fmt_comma(snap.lufs_s, 1).into());
    win.set_lufs_i_text(fmt_comma(snap.lufs_i, 1).into());

    let (init_corr, init_bal) = stereo_phase_correlation(&rta_seed_l, &rta_seed_r);
    render_phase_correlator(&mut state.s_phase, init_corr, init_bal);
    win.set_phase_img(state.s_phase.to_image());
    win.set_phase_corr_text(format!("{}{}", if init_corr >= 0.0 { "+" } else { "" }, fmt_comma(init_corr, 2)).into());
    win.set_phase_bal_text(if init_bal.abs() < 0.04 { "Centre (0,00)".into() } else { format!("{} {}", if init_bal > 0.0 { "R" } else { "L" }, fmt_comma(init_bal.abs(), 2)).into() });

    let vm0 = analyze_voice_history(&state.pitch_history.iter().copied().collect::<Vec<_>>(), 30.0);
    win.set_vibrato_rate_text(format!("{} Hz", fmt_comma(vm0.vibrato_rate_hz, 1)).into());
    win.set_vibrato_depth_text(format!("±{} cents", fmt_comma(vm0.vibrato_depth_cents, 0)).into());
    win.set_voice_stability_text(format!("{} %", fmt_comma(vm0.stability_pct, 0)).into());
    win.set_voice_key_text(vm0.detected_key_fr.into());

    let mem = current_process_memory_mb();
    win.set_ram_footer(format!("{:.0} Mo · hors ligne", mem.working_set_mb).into());
    win.set_status_left(
        if let Some(ref e) = engine {
            format!("{} · {} kHz · 24 bit", e.output_device_name, sr / 1000)
        } else {
            "Mode silencieux (aucune sortie audio) · 48 kHz".into()
        }
        .into(),
    );

    let st_rc = Rc::new(RefCell::new(state));

    // Page navigation
    {
        let w_w = win.as_weak();
        win.on_select_page(move |p| {
            if let Some(w) = w_w.upgrade() {
                w.set_active_page(p);
                w.set_sub_tab(0);
                w.set_hint_text(hint_for_page(p).into());
            }
        });
    }

    // Dismiss onboarding
    {
        let w_w = win.as_weak();
        win.on_dismiss_onboarding(move || {
            if let Some(w) = w_w.upgrade() {
                w.set_show_onboarding(false);
                let mut c = load_config();
                c.show_onboarding = false;
                let _ = save_config(&c);
            }
        });
    }

    // Theme toggle
    {
        let w_w = win.as_weak();
        let st = st_rc.clone();
        win.on_toggle_theme(move || {
            if let Some(w) = w_w.upgrade() {
                let mut s = st.borrow_mut();
                s.dark = !s.dark;
                w.set_dark_mode(s.dark);
                sync_cof_ui(&w, &mut s);
                let mut c = load_config();
                c.theme = if s.dark { ThemeMode::Dark } else { ThemeMode::Light };
                let _ = save_config(&c);
            }
        });
    }

    // === VOIX callbacks ===
    {
        let w_w = win.as_weak();
        let st = st_rc.clone();
        let eng = engine.clone();
        win.on_toggle_vocalise(move || {
            if let Some(w) = w_w.upgrade() {
                let mut s = st.borrow_mut();
                s.vocalise_playing = !s.vocalise_playing;
                w.set_vocalise_playing(s.vocalise_playing);
                if let Some(ref e) = eng {
                    if s.vocalise_playing {
                        e.send(AudioCommand::StartVocalise {
                            program: w.get_vocalise_idx() as usize,
                            low_midi: 48.0,
                            high_midi: 60.0,
                        });
                    } else {
                        e.send(AudioCommand::StopVocalise);
                    }
                }
            }
        });
    }
    {
        let w_w = win.as_weak();
        win.on_next_vocalise(move || {
            if let Some(w) = w_w.upgrade() {
                w.set_vocalise_idx((w.get_vocalise_idx() + 1) % 4);
            }
        });
    }
    {
        let w_w = win.as_weak();
        let st = st_rc.clone();
        let eng = engine.clone();
        win.on_audition_note(move |midi| {
            if let Some(w) = w_w.upgrade() {
                let mut sg = st.borrow_mut();
                let s = &mut *sg;
                s.audition_midi = midi as u8;
                let note = s.audition_midi;
                render_piano_keyboard(&mut s.s_voix_piano, &[note]);
                w.set_voix_piano(s.s_voix_piano.to_image());
                if let Some(ref e) = eng {
                    let hz = 440.0 * 2.0_f32.powf((midi as f32 - 69.0) / 12.0);
                    e.send(AudioCommand::TriggerChord([hz, 0.0, 0.0, 0.0, 0.0, 0.0], 1));
                }
            }
        });
    }

    {
        let w_w = win.as_weak();
        let st = st_rc.clone();
        let eng = engine.clone();
        win.on_piano_clicked(move |nx, ny| {
            let midi = piano_hit_test_midi(nx, ny);
            if let Some(w) = w_w.upgrade() {
                let mut sg = st.borrow_mut();
                let s = &mut *sg;
                s.audition_midi = midi;
                render_piano_keyboard(&mut s.s_voix_piano, &[midi]);
                w.set_voix_piano(s.s_voix_piano.to_image());
                if let Some(ref e) = eng {
                    let hz = 440.0 * 2.0_f32.powf((midi as f32 - 69.0) / 12.0);
                    e.send(AudioCommand::TriggerChord([hz, 0.0, 0.0, 0.0, 0.0, 0.0], 1));
                }
            }
        });
    }
    {
        let w_w = win.as_weak();
        win.on_analyze_key_file(move || {
            if let Some(path) = rfd::FileDialog::new()
                .add_filter("Audio", &["wav", "mp3", "m4a", "flac", "ogg"])
                .pick_file()
            {
                if let Ok(decoded) = decode_audio_file(&path) {
                    let rep = separate_stems_dsp(
                        &decoded.title,
                        &decoded.left,
                        &decoded.right,
                        decoded.sample_rate,
                        fnv1a_hash(decoded.title.as_bytes()),
                    );
                    if let Some(w) = w_w.upgrade() {
                        w.set_analyzed_file_key(
                            format!("{} · {} BPM", rep.report.key_name_fr, rep.report.bpm).into(),
                        );
                    }
                }
            }
        });
    }

    // === SÉPARATION callbacks ===
    {
        let w_w = win.as_weak();
        let st = st_rc.clone();
        let eng = engine.clone();
        win.on_import_audio(move || {
            if let Some(path) = rfd::FileDialog::new()
                .add_filter("Audio", &["wav", "mp3", "m4a", "flac", "ogg"])
                .pick_file()
            {
                if let Ok(decoded) = decode_audio_file(&path) {
                    let raw_bytes = decoded.file_bytes.to_le_bytes();
                    let mut sig = Vec::with_capacity(64);
                    sig.extend_from_slice(&raw_bytes);
                    sig.extend_from_slice(decoded.title.as_bytes());
                    let hash = fnv1a_hash(&sig);
                    let stems = separate_stems_dsp(
                        &decoded.title,
                        &decoded.left,
                        &decoded.right,
                        decoded.sample_rate,
                        hash.clone(),
                    );
                    let _ = write_json_cache(&hash, "report.json", &stems.report);
                    if let Some(ref e) = eng {
                        e.send(AudioCommand::LoadStems(Box::new(StemBuffers::from_f32_stems(
                            decoded.sample_rate,
                            &stems.vocal_l,
                            &stems.bass_l,
                            &stems.drums_l,
                            &stems.other_l,
                            &stems.other_r,
                        ))));
                    }
                    if let Some(w) = w_w.upgrade() {
                        let mut s = st.borrow_mut();
                        s.sep_report = stems.report;
                        s.sep_selected_bar = 0;
                        s.last_sep_pos = 0.0;
                        sync_separation_ui(&w, &mut s);
                    }
                }
            }
        });
    }
    {
        let w_w = win.as_weak();
        let st = st_rc.clone();
        win.on_export_midi_xml(move || {
            if let Some(dir) = rfd::FileDialog::new().pick_folder() {
                let s = st.borrow();
                let mid = dir.join("tactus_grille.mid");
                let xml = dir.join("tactus_partition.musicxml");
                let r1 = export_midi(&s.sep_report.chords, s.sep_report.bpm, &mid);
                let r2 = export_musicxml(&s.sep_report.chords, &s.sep_report.title, 2, s.sep_report.bpm, &xml);
                if let Some(w) = w_w.upgrade() {
                    if r1.is_ok() && r2.is_ok() {
                        w.set_status_right("Exporté : tactus_grille.mid + tactus_partition.musicxml".into());
                    } else {
                        w.set_status_right("Erreur d'export MIDI / MusicXML".into());
                    }
                }
            }
        });
    }
    {
        let w_w = win.as_weak();
        let st = st_rc.clone();
        let eng = engine.clone();
        win.on_toggle_stems_play(move || {
            if let Some(w) = w_w.upgrade() {
                let mut s = st.borrow_mut();
                s.sep_playing = !s.sep_playing;
                w.set_sep_playing(s.sep_playing);
                if let Some(ref e) = eng {
                    e.send(AudioCommand::SetStemsPlayback {
                        playing: s.sep_playing,
                        looping: s.sep_loop,
                        seek_frac: None,
                    });
                }
            }
        });
    }
    {
        let w_w = win.as_weak();
        let st = st_rc.clone();
        let eng = engine.clone();
        win.on_toggle_stems_loop(move || {
            if let Some(w) = w_w.upgrade() {
                let mut s = st.borrow_mut();
                s.sep_loop = !s.sep_loop;
                w.set_sep_loop(s.sep_loop);
                if let Some(ref e) = eng {
                    e.send(AudioCommand::SetStemsPlayback {
                        playing: s.sep_playing,
                        looping: s.sep_loop,
                        seek_frac: None,
                    });
                }
            }
        });
    }
    {
        let w_w = win.as_weak();
        let st = st_rc.clone();
        let eng = engine.clone();
        win.on_stem_solo(move |idx| {
            let i = idx as usize;
            if i >= 4 { return; }
            let mut s = st.borrow_mut();
            s.stem_solos[i] = !s.stem_solos[i];
            if let Some(ref e) = eng {
                e.send(AudioCommand::SetStemMix {
                    idx: i, gain: s.stem_gains[i], solo: s.stem_solos[i], mute: s.stem_mutes[i],
                });
            }
            if let Some(w) = w_w.upgrade() {
                w.set_stems_rows(build_stem_rows(&s));
            }
        });
    }
    {
        let w_w = win.as_weak();
        let st = st_rc.clone();
        let eng = engine.clone();
        win.on_stem_mute(move |idx| {
            let i = idx as usize;
            if i >= 4 { return; }
            let mut s = st.borrow_mut();
            s.stem_mutes[i] = !s.stem_mutes[i];
            if let Some(ref e) = eng {
                e.send(AudioCommand::SetStemMix {
                    idx: i, gain: s.stem_gains[i], solo: s.stem_solos[i], mute: s.stem_mutes[i],
                });
            }
            if let Some(w) = w_w.upgrade() {
                w.set_stems_rows(build_stem_rows(&s));
            }
        });
    }
    {
        let w_w = win.as_weak();
        let st = st_rc.clone();
        let eng = engine.clone();
        win.on_stem_level(move |idx, val| {
            let i = idx as usize;
            if i >= 4 { return; }
            let mut s = st.borrow_mut();
            s.stem_gains[i] = val;
            if let Some(ref e) = eng {
                e.send(AudioCommand::SetStemMix {
                    idx: i, gain: val, solo: s.stem_solos[i], mute: s.stem_mutes[i],
                });
            }
            if let Some(w) = w_w.upgrade() {
                w.set_stems_rows(build_stem_rows(&s));
            }
        });
    }
    {
        let w_w = win.as_weak();
        let st = st_rc.clone();
        let eng = engine.clone();
        win.on_select_chord_bar(move |idx| {
            if let Some(w) = w_w.upgrade() {
                let mut s = st.borrow_mut();
                s.sep_selected_bar = (idx as usize).min(7);
                s.last_sep_pos = (s.sep_selected_bar as f32 + 0.25) / 8.0;
                sync_separation_ui(&w, &mut s);
                if let Some(ref e) = eng {
                    if let Some(cm) = s.sep_report.chords.get(s.sep_selected_bar) {
                        let sym = transpose_chord_symbol(&cm.symbol, s.sep_transpose);
                        let v = lookup_voicing(&sym, &cm.degree);
                        let mut freqs = [0.0_f32; 6];
                        for (k, &m) in v.piano_midi.iter().take(6).enumerate() {
                            freqs[k] = 440.0 * 2.0_f32.powf((m as f32 - 69.0) / 12.0);
                        }
                        e.send(AudioCommand::TriggerChord(freqs, v.piano_midi.len().min(6)));
                    }
                }
            }
        });
    }
    {
        let w_w = win.as_weak();
        let st = st_rc.clone();
        win.on_change_sep_transpose(move |delta| {
            if let Some(w) = w_w.upgrade() {
                let mut s = st.borrow_mut();
                s.sep_transpose = (s.sep_transpose + delta).clamp(-12, 12);
                sync_separation_ui(&w, &mut s);
            }
        });
    }

    {
        let w_w = win.as_weak();
        let st = st_rc.clone();
        let eng = engine.clone();
        win.on_seek_stems(move |frac| {
            let f = frac.clamp(0.0, 0.999);
            if let Some(w) = w_w.upgrade() {
                let mut sg = st.borrow_mut();
                let s = &mut *sg;
                s.last_sep_pos = f;
                s.sep_selected_bar = ((f * s.sep_report.chords.len().max(1) as f32) as usize).min(7);
                if let Some(ref e) = eng {
                    e.send(AudioCommand::SetStemsPlayback {
                        playing: s.sep_playing,
                        looping: s.sep_loop,
                        seek_frac: Some(f),
                    });
                }
                sync_separation_ui(&w, s);
                w.set_sep_time(
                    format!(
                        "{} / {}",
                        fmt_time(f * s.sep_report.duration_s),
                        fmt_time(s.sep_report.duration_s)
                    )
                    .into(),
                );
            }
        });
    }
    {
        let w_w = win.as_weak();
        let st = st_rc.clone();
        win.on_delete_cache_item(move |hash| {
            let _ = delete_cache_entry(hash.as_str());
            if let Some(w) = w_w.upgrade() {
                let mut sg = st.borrow_mut();
                sync_separation_ui(&w, &mut sg);
            }
        });
    }
    {
        let w_w = win.as_weak();
        let st = st_rc.clone();
        win.on_clear_cache(move || {
            let _ = clear_all_cache();
            if let Some(w) = w_w.upgrade() {
                let mut sg = st.borrow_mut();
                sync_separation_ui(&w, &mut sg);
            }
        });
    }

    // === PRATIQUE callbacks ===
    {
        let w_w = win.as_weak();
        let st = st_rc.clone();
        let eng = engine.clone();
        win.on_toggle_looper_play(move || {
            if let Some(w) = w_w.upgrade() {
                let mut s = st.borrow_mut();
                s.looper_playing = !s.looper_playing;
                w.set_loop_playing(s.looper_playing);
                if let Some(ref e) = eng {
                    e.send(AudioCommand::SetLooper {
                        playing: s.looper_playing,
                        a_frac: s.looper_a,
                        b_frac: s.looper_b,
                        speed: s.looper_speed,
                        semitones: s.looper_semi,
                    });
                }
            }
        });
    }
    {
        let w_w = win.as_weak();
        let st = st_rc.clone();
        let eng = engine.clone();
        win.on_looper_params_changed(move || {
            if let Some(w) = w_w.upgrade() {
                let mut s = st.borrow_mut();
                s.looper_speed = w.get_loop_speed();
                s.looper_semi = w.get_loop_semi();
                if let Some(ref e) = eng {
                    e.send(AudioCommand::SetLooper {
                        playing: s.looper_playing,
                        a_frac: s.looper_a,
                        b_frac: s.looper_b,
                        speed: s.looper_speed,
                        semitones: s.looper_semi,
                    });
                }
            }
        });
    }
    {
        let w_w = win.as_weak();
        let st = st_rc.clone();
        let eng = engine.clone();
        win.on_toggle_metro(move || {
            if let Some(w) = w_w.upgrade() {
                let mut s = st.borrow_mut();
                s.metro_playing = !s.metro_playing;
                w.set_metro_playing(s.metro_playing);
                if let Some(ref e) = eng {
                    e.send(AudioCommand::SetMetronome {
                        active: s.metro_playing,
                        bpm: s.metro_bpm,
                        sig: TimeSignature::from_index(s.metro_sig),
                        subdiv: Subdivision::from_index(s.metro_subdiv),
                    });
                }
            }
        });
    }
    {
        let w_w = win.as_weak();
        let st = st_rc.clone();
        let eng = engine.clone();
        win.on_tap_tempo(move || {
            if let Some(w) = w_w.upgrade() {
                let mut s = st.borrow_mut();
                let now = Instant::now();
                if let Some(last) = s.tap_times.back() {
                    if now.duration_since(*last) > Duration::from_secs(2) {
                        s.tap_times.clear();
                    }
                }
                s.tap_times.push_back(now);
                while s.tap_times.len() > 6 {
                    s.tap_times.pop_front();
                }
                if s.tap_times.len() >= 2 {
                    let span = now.duration_since(*s.tap_times.front().unwrap()).as_secs_f32();
                    let avg = span / (s.tap_times.len() - 1) as f32;
                    let bpm = (60.0 / avg.max(0.25)).round().clamp(40.0, 220.0);
                    s.metro_bpm = bpm;
                    w.set_metro_bpm(bpm);
                    if let Some(ref e) = eng {
                        e.send(AudioCommand::SetMetronome {
                            active: s.metro_playing,
                            bpm,
                            sig: TimeSignature::from_index(s.metro_sig),
                            subdiv: Subdivision::from_index(s.metro_subdiv),
                        });
                    }
                }
            }
        });
    }
    {
        let st = st_rc.clone();
        let eng = engine.clone();
        win.on_change_metro_bpm(move |bpm| {
            let mut s = st.borrow_mut();
            s.metro_bpm = bpm;
            if let Some(ref e) = eng {
                e.send(AudioCommand::SetMetronome {
                    active: s.metro_playing,
                    bpm,
                    sig: TimeSignature::from_index(s.metro_sig),
                    subdiv: Subdivision::from_index(s.metro_subdiv),
                });
            }
        });
    }
    {
        let w_w = win.as_weak();
        let st = st_rc.clone();
        let eng = engine.clone();
        win.on_select_metro_sig(move |sig| {
            if let Some(w) = w_w.upgrade() {
                let mut s = st.borrow_mut();
                s.metro_sig = sig;
                w.set_metro_sig(sig);
                if let Some(ref e) = eng {
                    e.send(AudioCommand::SetMetronome {
                        active: s.metro_playing,
                        bpm: s.metro_bpm,
                        sig: TimeSignature::from_index(sig),
                        subdiv: Subdivision::from_index(s.metro_subdiv),
                    });
                }
            }
        });
    }
    {
        let w_w = win.as_weak();
        let st = st_rc.clone();
        let eng = engine.clone();
        win.on_select_metro_subdiv(move |sub| {
            if let Some(w) = w_w.upgrade() {
                let mut s = st.borrow_mut();
                s.metro_subdiv = sub;
                w.set_metro_subdiv(sub);
                if let Some(ref e) = eng {
                    e.send(AudioCommand::SetMetronome {
                        active: s.metro_playing,
                        bpm: s.metro_bpm,
                        sig: TimeSignature::from_index(s.metro_sig),
                        subdiv: Subdivision::from_index(sub),
                    });
                }
            }
        });
    }
    {
        let w_w = win.as_weak();
        let st = st_rc.clone();
        let eng = engine.clone();
        win.on_select_cof_key(move |idx| {
            if let Some(w) = w_w.upgrade() {
                let mut s = st.borrow_mut();
                s.cof_idx = (idx as usize) % 12;
                sync_cof_ui(&w, &mut s);
                if s.drone_active {
                    if let Some(ref e) = eng {
                        e.send(AudioCommand::SetDrone {
                            active: true,
                            freq_hz: CIRCLE_OF_FIFTHS[s.cof_idx].drone_hz,
                        });
                    }
                }
            }
        });
    }
    {
        let w_w = win.as_weak();
        let st = st_rc.clone();
        let eng = engine.clone();
        win.on_import_looper_audio(move || {
            if let Some(path) = rfd::FileDialog::new()
                .add_filter("Audio", &["wav", "mp3", "m4a", "flac", "ogg"])
                .pick_file()
            {
                if let Ok(decoded) = decode_audio_file(&path) {
                    let mut tmp = core_dsp::looper::ABLooper::new(decoded.sample_rate as f32);
                    tmp.load_stereo(decoded.left.clone(), decoded.right.clone(), decoded.sample_rate as f32);
                    let env = tmp.sample_envelope(200);
                    let dur = tmp.duration_s();
                    if let Some(ref e) = eng {
                        e.send(AudioCommand::LoadLooper {
                            left: decoded.left,
                            right: decoded.right,
                            sample_rate: decoded.sample_rate,
                        });
                    }
                    if let Some(w) = w_w.upgrade() {
                        let mut sg = st.borrow_mut();
                        let s = &mut *sg;
                        s.looper_env = env;
                        s.looper_dur_s = dur;
                        s.looper_a = 0.15;
                        s.looper_b = 0.85;
                        render_ab_looper(&mut s.s_looper, &s.looper_env, s.looper_a, s.looper_b, s.looper_a);
                        w.set_looper_canvas(s.s_looper.to_image());
                        w.set_loop_file(decoded.title.into());
                        w.set_loop_range_text(
                            format!("Boucle : {} – {}", fmt_time_tenth(s.looper_a * dur), fmt_time_tenth(s.looper_b * dur)).into(),
                        );
                    }
                }
            }
        });
    }
    {
        let w_w = win.as_weak();
        let st = st_rc.clone();
        let eng = engine.clone();
        win.on_looper_waveform_clicked(move |frac| {
            let f = frac.clamp(0.0, 1.0);
            if let Some(w) = w_w.upgrade() {
                let mut sg = st.borrow_mut();
                let s = &mut *sg;
                if w.get_loop_place_mode() == 0 {
                    s.looper_a = f.min((s.looper_b - 0.05).max(0.0));
                } else {
                    s.looper_b = f.max((s.looper_a + 0.05).min(1.0));
                }
                w.set_loop_a(s.looper_a);
                w.set_loop_b(s.looper_b);
                w.set_loop_range_text(
                    format!(
                        "Boucle : {} – {}",
                        fmt_time_tenth(s.looper_a * s.looper_dur_s),
                        fmt_time_tenth(s.looper_b * s.looper_dur_s)
                    )
                    .into(),
                );
                render_ab_looper(&mut s.s_looper, &s.looper_env, s.looper_a, s.looper_b, s.looper_a);
                w.set_looper_canvas(s.s_looper.to_image());
                if let Some(ref e) = eng {
                    e.send(AudioCommand::SetLooper {
                        playing: s.looper_playing,
                        a_frac: s.looper_a,
                        b_frac: s.looper_b,
                        speed: s.looper_speed,
                        semitones: s.looper_semi,
                    });
                }
            }
        });
    }
    {
        let w_w = win.as_weak();
        let st = st_rc.clone();
        let eng = engine.clone();
        win.on_cof_clicked(move |nx, ny| {
            if let Some(idx) = cof_hit_test_index(nx, ny) {
                if let Some(w) = w_w.upgrade() {
                    let mut s = st.borrow_mut();
                    s.cof_idx = idx;
                    sync_cof_ui(&w, &mut s);
                    if s.drone_active {
                        if let Some(ref e) = eng {
                            e.send(AudioCommand::SetDrone {
                                active: true,
                                freq_hz: CIRCLE_OF_FIFTHS[s.cof_idx].drone_hz,
                            });
                        }
                    }
                }
            }
        });
    }
    {
        let w_w = win.as_weak();
        let st = st_rc.clone();
        let eng = engine.clone();
        win.on_toggle_drone(move || {
            if let Some(w) = w_w.upgrade() {
                let mut s = st.borrow_mut();
                s.drone_active = !s.drone_active;
                w.set_drone_active(s.drone_active);
                if let Some(ref e) = eng {
                    e.send(AudioCommand::SetDrone {
                        active: s.drone_active,
                        freq_hz: CIRCLE_OF_FIFTHS[s.cof_idx].drone_hz,
                    });
                }
            }
        });
    }

    // === TROUSSE callbacks ===
    {
        let w_w = win.as_weak();
        let st = st_rc.clone();
        let eng = engine.clone();
        win.on_toggle_gen(move || {
            if let Some(w) = w_w.upgrade() {
                let mut s = st.borrow_mut();
                s.gen_active = !s.gen_active;
                w.set_gen_active(s.gen_active);
                if let Some(ref e) = eng {
                    e.send(AudioCommand::SetGenerator {
                        active: s.gen_active,
                        kind: SignalKind::from_index(s.gen_kind),
                        freq_hz: 1000.0,
                        level_dbfs: s.gen_level_db,
                    });
                }
            }
        });
    }
    {
        let w_w = win.as_weak();
        let st = st_rc.clone();
        let eng = engine.clone();
        win.on_gen_params_changed(move || {
            if let Some(w) = w_w.upgrade() {
                let mut s = st.borrow_mut();
                s.gen_kind = w.get_gen_kind();
                s.gen_level_db = w.get_gen_level_db();
                if let Some(ref e) = eng {
                    e.send(AudioCommand::SetGenerator {
                        active: s.gen_active,
                        kind: SignalKind::from_index(s.gen_kind),
                        freq_hz: 1000.0,
                        level_dbfs: s.gen_level_db,
                    });
                }
            }
        });
    }
    {
        let st = st_rc.clone();
        win.on_reset_peak_hold(move || {
            let mut s = st.borrow_mut();
            s.rta.reset_peak_hold();
            s.loudness.reset();
        });
    }
    {
        let w_w = win.as_weak();
        let st = st_rc.clone();
        let eng = engine.clone();
        win.on_toggle_loopback(move || {
            if let Some(w) = w_w.upgrade() {
                let mut s = st.borrow_mut();
                s.loopback = !s.loopback;
                w.set_loopback_mode(s.loopback);
                if let Some(ref e) = eng {
                    e.send(AudioCommand::SetMonitorLoopback(s.loopback));
                }
            }
        });
    }
    {
        let st = st_rc.clone();
        let w_w = win.as_weak();
        win.on_rta_cursor_changed(move |hz| {
            if let Some(w) = w_w.upgrade() {
                let mut sg = st.borrow_mut();
                let s = &mut *sg;
                s.rta_cursor_hz = hz;
                render_rta(&mut s.s_rta, s.rta.live_curve(), s.rta.peak_curve(), hz);
                w.set_rta_img(s.s_rta.to_image());
            }
        });
    }
    {
        let st = st_rc.clone();
        let w_w = win.as_weak();
        win.on_rta_clicked(move |norm_x| {
            // Map normalized click across plot area [42/730 .. (730-16)/730] logarithmically 20 Hz..20 kHz
            let left_f = 42.0 / 730.0;
            let right_f = (730.0 - 16.0) / 730.0;
            let t = ((norm_x - left_f) / (right_f - left_f)).clamp(0.0, 1.0);
            let hz = 20.0 * 1000.0_f32.powf(t);
            if let Some(w) = w_w.upgrade() {
                w.set_rta_cursor_hz(hz.min(16_000.0));
                let mut sg = st.borrow_mut();
                let s = &mut *sg;
                s.rta_cursor_hz = hz;
                render_rta(&mut s.s_rta, s.rta.live_curve(), s.rta.peak_curve(), hz);
                w.set_rta_img(s.s_rta.to_image());
            }
        });
    }
    {
        let w_w = win.as_weak();
        let st = st_rc.clone();
        let eng = engine.clone();
        win.on_send_polarity_pulse(move || {
            if let Some(w) = w_w.upgrade() {
                let mut s = st.borrow_mut();
                s.gen_kind = 4; // Impulsion Ø
                s.gen_active = true;
                w.set_gen_kind(4);
                w.set_gen_active(true);
                if let Some(ref e) = eng {
                    e.send(AudioCommand::SetGenerator {
                        active: true,
                        kind: SignalKind::PolarityPulse,
                        freq_hz: 1000.0,
                        level_dbfs: -12.0,
                    });
                }
            }
        });
    }
    {
        let w_w = win.as_weak();
        win.on_recalc_field(move || {
            if let Some(w) = w_w.upgrade() {
                update_field_calcs(&w);
            }
        });
    }

    // Main UI refresh timer (~30 FPS light CPU footprint for live audio meters/piano-roll/RTA)
    let timer = Timer::default();
    let w_tm = win.as_weak();
    let st_tm = st_rc.clone();
    let eng_tm = engine.clone();
    timer.start(TimerMode::Repeated, Duration::from_millis(33), move || {
        let Some(w) = w_tm.upgrade() else { return };
        let mut sg = st_tm.borrow_mut();
        let s = &mut *sg;
        s.tick = s.tick.wrapping_add(1);
        let page = w.get_active_page();

        if let Some(ref eng) = eng_tm {
            let tel = eng.telemetry();
            w.set_metro_beat(tel.current_beat as i32);
            if s.vocalise_playing && !tel.vocalise_active {
                s.vocalise_playing = false;
                w.set_vocalise_playing(false);
            }

            // Pull recent PCM frames for active analyzer
            let mut lbuf = std::mem::take(&mut s.analysis_l);
            let mut rbuf = std::mem::take(&mut s.analysis_r);
            eng.copy_analysis_frames(&mut lbuf, &mut rbuf, 4096);

            let has_energy = lbuf.iter().take(2048).any(|x| x.abs() > 0.005);

            if page == 0 {
                let mut target_midi = None;
                if tel.vocalise_active {
                    let f = tel.vocalise_freq_hz;
                    target_midi = Some(69.0 + 12.0 * (f / 440.0).log2());
                }
                if has_energy {
                    if let Some(pr) = s.yin.detect(&lbuf, 0.16) {
                        let mf = 69.0 + 12.0 * (pr.freq_hz / 440.0).log2();
                        s.pitch_history.push_back((mf, pr.cents_off.abs()));
                        while s.pitch_history.len() > 140 {
                            s.pitch_history.pop_front();
                        }
                        w.set_voix_note(format!("{}{}", pr.note_name_fr, pr.octave).into());
                        w.set_voix_cents(format!("{} cents", fmt_comma(pr.cents_off, 0)).into());
                        w.set_voix_in_tune(pr.cents_off.abs() <= 12.0);
                        w.set_voix_range_name(pr.voice_range.split(' ').next().unwrap_or("Baryton").into());
                        let hist_v: Vec<(f32, f32)> = s.pitch_history.iter().copied().collect();
                        render_voice_pianoroll(&mut s.s_voix, &hist_v, target_midi);
                        w.set_voix_canvas(s.s_voix.to_image());
                        let vm = analyze_voice_history(&hist_v, 30.0);
                        w.set_vibrato_rate_text(format!("{} Hz", fmt_comma(vm.vibrato_rate_hz, 1)).into());
                        w.set_vibrato_depth_text(format!("±{} cents", fmt_comma(vm.vibrato_depth_cents, 0)).into());
                        w.set_voice_stability_text(format!("{} %", fmt_comma(vm.stability_pct, 0)).into());
                        w.set_voice_key_text(vm.detected_key_fr.into());
                    }
                }
            } else if page == 1 && tel.stems_playing {
                s.last_sep_pos = tel.stems_pos_frac;
                let n_chords = s.sep_report.chords.len().max(1);
                let cur_bar = ((s.last_sep_pos * n_chords as f32) as usize)
                    .min(n_chords.saturating_sub(1).min(7));
                if cur_bar != s.sep_selected_bar {
                    s.sep_selected_bar = cur_bar;
                    sync_separation_ui(&w, s);
                } else {
                    let envs = [
                        s.sep_report.env_vocal.as_slice(),
                        s.sep_report.env_bass.as_slice(),
                        s.sep_report.env_drums.as_slice(),
                        s.sep_report.env_other.as_slice(),
                    ];
                    render_stems_bay(&mut s.s_stems, envs, &s.sep_report.chords, s.last_sep_pos);
                    w.set_stems_canvas(s.s_stems.to_image());
                    w.set_sep_time(
                        format!(
                            "{} / {}",
                            fmt_time(s.last_sep_pos * s.sep_report.duration_s),
                            fmt_time(s.sep_report.duration_s)
                        )
                        .into(),
                    );
                }
            } else if page == 2 {
                if tel.looper_playing {
                    render_ab_looper(&mut s.s_looper, &s.looper_env, s.looper_a, s.looper_b, tel.looper_pos_frac);
                    w.set_looper_canvas(s.s_looper.to_image());
                    w.set_loop_range_text(
                        format!(
                            "Boucle : {} – {}",
                            fmt_time_tenth(s.looper_a * s.looper_dur_s),
                            fmt_time_tenth(s.looper_b * s.looper_dur_s)
                        )
                        .into(),
                    );
                }
                if has_energy {
                    if let Some(pr) = s.yin.detect(&lbuf, 0.10) {
                        if pr.confidence >= 0.88 {
                            w.set_tuner_note(format!("{}{}", pr.note_name_fr, pr.octave).into());
                            w.set_tuner_freq(format!("{} Hz", fmt_comma(pr.freq_hz, 1)).into());
                            w.set_tuner_cents(format!("{} cents", fmt_comma(pr.cents_off, 0)).into());
                            w.set_tuner_in_tune(pr.cents_off.abs() <= 8.0);
                            render_tuner_arc(&mut s.s_tuner, pr.cents_off, true);
                            w.set_tuner_img(s.s_tuner.to_image());
                        }
                    }
                }
            } else if page == 3 && has_energy {
                let sr_f = s.sample_rate as f32;
                s.rta.set_sample_rate(sr_f);
                s.rta.push_samples(&lbuf[..2048.min(lbuf.len())]);
                s.rta.compute();
                let snap = s.loudness.process_block(&lbuf[..2048.min(lbuf.len())], &rbuf[..2048.min(rbuf.len())]);
                let chz = s.rta_cursor_hz;
                render_rta(&mut s.s_rta, s.rta.live_curve(), s.rta.peak_curve(), chz);
                w.set_rta_img(s.s_rta.to_image());
                render_true_peak_meters(&mut s.s_meters, snap.peak_l_db, snap.peak_r_db, snap.true_peak_l_dbtp, snap.true_peak_r_dbtp);
                w.set_meters_img(s.s_meters.to_image());
                w.set_tp_max_text(fmt_comma(snap.true_peak_max_dbtp, 1).into());
                w.set_lufs_m_text(fmt_comma(snap.lufs_m, 1).into());
                w.set_lufs_s_text(fmt_comma(snap.lufs_s, 1).into());
                w.set_lufs_i_text(fmt_comma(snap.lufs_i, 1).into());
                let (corr, bal) = stereo_phase_correlation(&lbuf[..2048.min(lbuf.len())], &rbuf[..2048.min(rbuf.len())]);
                render_phase_correlator(&mut s.s_phase, corr, bal);
                w.set_phase_img(s.s_phase.to_image());
                w.set_phase_corr_text(format!("{}{}", if corr >= 0.0 { "+" } else { "" }, fmt_comma(corr, 2)).into());
                w.set_phase_bal_text(if bal.abs() < 0.04 { "Centre (0,00)".into() } else { format!("{} {}", if bal > 0.0 { "R" } else { "L" }, fmt_comma(bal.abs(), 2)).into() });
            }

            s.analysis_l = lbuf;
            s.analysis_r = rbuf;
        }

        // Refresh process RAM every ~2 seconds
        if s.tick % 60 == 0 {
            let m = current_process_memory_mb();
            w.set_ram_footer(format!("{:.0} Mo · hors ligne", m.working_set_mb).into());
        }
    });

    win.run()
}
