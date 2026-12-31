#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod selftest;

use std::cell::RefCell;
use std::collections::VecDeque;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::{Duration, Instant};

use core_audio::{
    decode_audio_file, list_input_devices, list_output_devices, write_wav24_stereo,
    AudioCommand, AudioDeviceInfo, AudioEngineHandle, StemBuffers,
};
use core_dsp::{
    acoustics::{
        adat_capacity, bpm_to_delay_ms, cable_loss_db, dbu_to_dbfs, dbu_to_dbv, dbu_to_vrms,
        delay_from_distance_temp, room_axial_modes_ext, speaker_current_amps, speaker_headroom,
        storage_gb_per_hour, wavelength_m,
    },
    analysis::{
        analyze_voice_history, analyze_voice_timbre, classify_tessiture_from_midi,
        detect_impulse_polarity, midi_to_note_fr, passaggi_for_fach, stereo_phase_correlation,
        YinPitchDetector,
    },
    dynamics::{LimiterMode, TruePeakMasterLimiter},
    fft::RtaAnalyzer,
    generator::{
        tempo_marking_fr, ChannelRoute, MetronomeEngine, SignalGenerator, SignalKind, Subdivision,
        VOCALISE_CATALOG,
    },
    lin_to_db,
    loudness::LoudnessMeter,
    separation::{
        export_chordpro, export_midi_transposed, export_musicxml_transposed, fnv1a_hash,
        guitar_voicings_for, key_pc_to_fifths, lookup_voicing, separate_stems_dsp,
        synthesize_demo_guitar_loop, synthesize_demo_song, transpose_chord_symbol, ChordMeasure,
        SeparatedStems, SeparationReport, CIRCLE_OF_FIFTHS,
    },
    theory::{
        chord_qualities, chord_tones, diatonic_chords_for_key_ext,
        key_prefers_flats, nearest_string_deviation, note_name_fr, progressions_for_key,
        scale_kinds, scale_tones, scale_usage_fr, INSTRUMENT_TUNINGS,
    },
};
use core_ui::{
    cof_hit_test_index, piano_hit_test_midi, render_ab_looper, render_circle_of_fifths,
    render_goniometer, render_guitar_chord, render_guitar_fretboard_scale,
    render_phase_correlator, render_piano_keyboard, render_rta_with_snaps, render_stems_bay,
    render_true_peak_meters, render_tuner_arc, render_vocal_spectrum, render_voice_pianoroll,
    Surface,
};
use core_workers::{
    cache_dir, cache_summary, clear_all_cache, current_process_memory_mb, delete_cache_entry,
    list_cache_entries, load_config, load_voice_profiles, save_config, save_voice_profile,
    windows_prefers_dark_mode, write_json_cache, ThemeMode, VoiceProfile,
};
use slint::{Color, ModelRc, Timer, TimerMode, VecModel};

slint::include_modules!();

const TRANSP_SEMITONES: [i32; 4] = [0, -2, -9, -7]; // Ut, Sib, Mib, Fa
const VOCALISE_CAT_RANGES: [(usize, usize); 5] = [(0, 5), (5, 10), (10, 15), (15, 20), (20, 24)];

struct AppState {
    // Live analysis DSP
    rta: RtaAnalyzer,
    loudness: LoudnessMeter,
    yin: YinPitchDetector,
    analysis_l: Vec<f32>,
    analysis_r: Vec<f32>,
    pitch_history: VecDeque<(f32, f32)>,
    sample_rate: u32,
    last_detected_midi: u8,
    last_detected_hz: Option<f32>,

    // Audio devices (hardware-agnostic cycling + hot-plug tracking)
    out_devices: Vec<AudioDeviceInfo>,
    in_devices: Vec<AudioDeviceInfo>,
    out_dev_idx: usize,
    in_dev_idx: usize,
    last_hotplug_gen: u64,
    timbre_silent_ticks: u32,

    // Pre-allocated pixel surfaces (0 alloc per frame)
    s_voix: Surface,
    s_voix_piano: Surface,
    s_voix_spec: Surface,
    s_stems: Surface,
    s_guitar: Surface,
    s_sep_piano: Surface,
    s_dict_guitar: Surface,
    s_dict_piano: Surface,
    s_dict_fretboard: Surface,
    s_looper: Surface,
    s_tuner: Surface,
    s_cof: Surface,
    s_rta: Surface,
    s_meters: Surface,
    s_phase: Surface,
    s_gonio: Surface,

    // Family 0: Voix + Guided Tessiture Test + Profiles
    tess_low_midi: u8,
    tess_high_midi: u8,
    tess_step: i32, // 0=idle, 1=hold low, 2=hold high, 3=done
    tess_hold_frames: u32,
    tess_candidate_midi: u8,
    tess_cand_low: u8,
    tess_cand_high: u8,
    vocalise_cat: usize,
    vocalise_playing: bool,
    vocalise_tempo: f32,
    vocalise_shift: i32,
    vocalise_loop: bool,
    vocalise_modulate: bool,
    audition_midi: u8,
    adapt_song_key: usize,
    adapt_song_minor: bool,

    // Family 1: Séparation & Dictionnaire
    sep_source_path: Option<PathBuf>,
    sep_report: SeparationReport,
    sep_playing: bool,
    sep_loop: bool,
    sep_selected_bar: usize,
    sep_bar_page: usize,
    sep_transpose: i32,
    lead_capo: i32,
    stem_gains: [f32; 4],
    stem_solos: [bool; 4],
    stem_mutes: [bool; 4],
    last_sep_pos: f32,
    dict_pos_idx: usize,
    dict_freqs_hz: Vec<f32>,

    // Family 2: Pratique
    looper_env: Vec<f32>,
    looper_dur_s: f32,
    looper_playing: bool,
    looper_speed: f32,
    looper_semi: i32,
    looper_a: f32,
    looper_b: f32,
    tuner_a4_hz: f32,
    tuner_tuning: i32, // -1=Chromatique, 0..19
    tuner_transp_idx: usize,
    tuner_active_string: Option<usize>,
    metro_playing: bool,
    metro_bpm: f32,
    metro_num: u8,
    metro_denom: u8,
    metro_timbre: u8,
    metro_swing: f32,
    metro_subdiv: i32,
    metro_accents: [u8; 16],
    trainer_enabled: bool,
    trainer_step: f32,
    trainer_every: u32,
    trainer_target: f32,
    gap_mode: i32,
    tap_times: VecDeque<Instant>,
    cof_idx: usize,
    cof_minor_mode: bool,
    cof_sevenths: bool,
    prog_page: usize,
    drone_active: bool,

    // Family 3: Trousse
    gen_active: bool,
    gen_kind: i32,
    gen_level_db: f32,
    gen_freq_hz: f32,
    gen_route: i32,
    phase_invert_r: bool,
    phase_mono_sum: bool,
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

fn fmt_hz_spaced(hz: f32) -> String {
    let r = hz.round() as u32;
    if r >= 1000 {
        format!("{} {:03} Hz", r / 1000, r % 1000)
    } else {
        format!("{r} Hz")
    }
}

fn norm_to_freq_log(norm: f32) -> f32 {
    20.0 * (800.0_f32).powf(norm.clamp(0.0, 1.0)) // 20..16 000 Hz
}

fn freq_to_norm_log(hz: f32) -> f32 {
    (hz.clamp(20.0, 16_000.0) / 20.0).ln() / (800.0_f32).ln()
}

fn norm_to_rta_hz(norm: f32) -> f32 {
    20.0 * (1000.0_f32).powf(norm.clamp(0.0, 1.0)) // 20..20 000 Hz
}

fn rta_hz_to_norm(hz: f32) -> f32 {
    (hz.clamp(20.0, 20_000.0) / 20.0).log10() / 3.0
}

fn cursor_label_for_hz(hz: f32) -> String {
    let midi = (69.0 + 12.0 * (hz.max(20.0) / 440.0).log2()).round().clamp(12.0, 127.0) as u8;
    format!("{} · {}", fmt_hz_spaced(hz), midi_to_note_fr(midi))
}

fn accent_label(level: u8) -> &'static str {
    match level {
        3 => "Fort",
        2 => "Moyen",
        1 => "Norm.",
        _ => "Muet",
    }
}

fn short_device_name(name: &str) -> String {
    if name.chars().count() <= 26 {
        name.to_string()
    } else {
        let s: String = name.chars().take(25).collect();
        format!("{s}…")
    }
}

fn hint_and_crumb(page: i32, sub: i32) -> (&'static str, &'static str) {
    match (page, sub) {
        (0, 0) => ("Voix · Tessiture", "Lance le test guidé : tiens grave puis aigu 0,6 s, puis sauvegarde."),
        (0, 1) => ("Voix · Vocalises", "Choisis une catégorie parmi les 24 exercices et ajuste tempo / modulation."),
        (0, 2) => ("Voix · Timbre", "Chante ou active la boucle interne pour voir le spectre et le formant."),
        (0, 3) => ("Voix · Tonalité", "Analyse un fichier audio (24 tonalités) et adapte le morceau à ta voix."),
        (1, 0) => ("Séparation · Pistes", "Ajuste les 4 pistes S/M, clique une mesure pour écouter et voir les doigtés."),
        (1, 1) => ("Séparation · Accords", "Explore 24 qualités d'accords (3 positions) ou 18 gammes sur 12 cases."),
        (1, 2) => ("Séparation · Partitions", "Choisis un capo puis exporte ChordPro (.cho), MIDI, MusicXML ou 4 stems."),
        (1, 3) => ("Séparation · Cache", "Gère les analyses mises en cache disque local (0 Mo IA au repos)."),
        (2, 0) => ("Pratique · Boucle A–B", "Place A et B sur l'onde, ralentis de 25 à 150 % sans changer la hauteur."),
        (2, 1) => ("Pratique · Accordeur", "20 accordages (dont basse 4/5/6c dès 27,5 Hz), La4 continu 415–466 Hz."),
        (2, 2) => ("Pratique · Métronome", "Configure librement Num/Dénom, timbre, swing et accents par temps."),
        (2, 3) => ("Pratique · Quintes", "Bascule Maj/Min ou 7èmes, clique un accord ou lance une progression."),
        (3, 0) => ("Trousse · RTA et LUFS", "Curseur log, lissage 1/12–1/3, mém. A/B, détection larsen et BS.1770-4."),
        (3, 1) => ("Trousse · Générateur", "10 signaux calibrés, routage L/R/Ø et export WAV24 (5, 15 ou 30 s)."),
        (3, 2) => ("Trousse · Phase", "Goniomètre M/S, corrélation L/R, Mono L+R et vraie détection d'impulsion."),
        _ => ("Trousse · Calculateurs", "10 outils acoustiques/audio hors ligne : modes n=1..3, ADAT S/MUX4, câbles."),
    }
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

fn build_chord_cells(st: &AppState) -> (ModelRc<ChordCell>, ChordMeasure, usize) {
    let src = &st.sep_report.chords;
    let total_pages = (src.len().max(1) + 7) / 8;
    let page = st.sep_bar_page.min(total_pages.saturating_sub(1));
    let offset = page * 8;
    let mut cells = Vec::with_capacity(8);
    for i in 0..8 {
        let abs_i = offset + i;
        if let Some(c) = src.get(abs_i) {
            let sym = transpose_chord_symbol(&c.symbol, st.sep_transpose);
            let active = abs_i == st.sep_selected_bar;
            cells.push(ChordCell {
                bar: if active {
                    format!("Mes. {} · actif", c.bar_index)
                } else {
                    format!("Mes. {}", c.bar_index)
                }
                .into(),
                symbol: sym.into(),
                degree: c.degree.clone().into(),
                active,
            });
        } else {
            cells.push(ChordCell {
                bar: format!("Mes. {}", abs_i + 1).into(),
                symbol: "—".into(),
                degree: "".into(),
                active: false,
            });
        }
    }
    let active_cm = src.get(st.sep_selected_bar).cloned().unwrap_or(ChordMeasure {
        bar_index: 1,
        symbol: "D".into(),
        root_pc: 2,
        quality: "".into(),
        degree: "I".into(),
        start_s: 0.0,
        end_s: 2.0,
    });
    (ModelRc::from(Rc::new(VecModel::from(cells))), active_cm, total_pages)
}

fn sync_profiles_ui(win: &OutilsWindow) {
    let rows: Vec<ProfileRowData> = load_voice_profiles()
        .into_iter()
        .take(3)
        .map(|p| ProfileRowData {
            name: p.name.into(),
            meta: format!("{}–{} ({})", midi_to_note_fr(p.low_midi), midi_to_note_fr(p.high_midi), p.fach).into(),
        })
        .collect();
    win.set_saved_profiles(ModelRc::from(Rc::new(VecModel::from(rows))));
}

fn sync_vocalise_cards(win: &OutilsWindow, cat: usize) {
    let (a, b) = VOCALISE_CAT_RANGES[cat.min(4)];
    let cards: Vec<VocaliseCardData> = (a..b)
        .map(|i| {
            let (_, title, desc) = VOCALISE_CATALOG[i];
            VocaliseCardData {
                idx: i as i32,
                title: title.into(),
                desc: desc.into(),
            }
        })
        .collect();
    win.set_vocalise_cards(ModelRc::from(Rc::new(VecModel::from(cards))));
}

fn sync_tessiture_ui(win: &OutilsWindow, st: &AppState) {
    let (fach, comf_lo, comf_hi) = classify_tessiture_from_midi(st.tess_low_midi, st.tess_high_midi);
    let passaggi = passaggi_for_fach(fach);
    let span = st.tess_high_midi.saturating_sub(st.tess_low_midi) as i32;
    let oct = span / 12;
    let rem = span % 12;
    win.set_voix_low_midi(st.tess_low_midi as i32);
    win.set_voix_high_midi(st.tess_high_midi as i32);
    win.set_voix_range_low(midi_to_note_fr(st.tess_low_midi).into());
    win.set_voix_range_high(midi_to_note_fr(st.tess_high_midi).into());
    win.set_voix_range_name(fach.into());
    win.set_voix_range_comfort(
        format!("Confort : {} – {}", midi_to_note_fr(comf_lo), midi_to_note_fr(comf_hi)).into(),
    );
    win.set_voix_passaggi_text(passaggi.into());
    win.set_voix_span_text(format!("{span} st ({oct} oct. {rem} st)").into());
    let start_f = ((st.tess_low_midi as f32 - 36.0) / 48.0).clamp(0.0, 0.85);
    let width_f = ((span as f32) / 48.0).clamp(0.14, 1.0 - start_f);
    win.set_voix_range_start_frac(start_f);
    win.set_voix_range_width_frac(width_f);
    sync_adapt_ui(win, st);
}

fn sync_adapt_ui(win: &OutilsWindow, st: &AppState) {
    let mid_midi = (st.tess_low_midi as f32 + st.tess_high_midi as f32) * 0.5;
    let voice_pc = (mid_midi.round() as i32).rem_euclid(12);
    let song_pc = st.adapt_song_key as i32;
    let mut diff = voice_pc - song_pc;
    if diff > 6 { diff -= 12; } else if diff < -6 { diff += 12; }
    let target_pc = (song_pc + diff).rem_euclid(12) as usize;
    let capo = ((-diff).rem_euclid(12)).min(7);
    let flats = key_prefers_flats(target_pc);
    let sign = if diff >= 0 { "+" } else { "" };
    let mode_lbl = if st.adapt_song_minor { "mineur" } else { "majeur" };
    win.set_adapt_capo(capo);
    win.set_adapt_result_text(
        format!(
            "{sign}{diff} st · Capo {capo} · Cible : {} {mode_lbl}",
            note_name_fr(target_pc, flats)
        )
        .into(),
    );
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
    win.set_sep_badge("En cache disque · 0 Mo IA au repos".into());
    win.set_stems_rows(build_stem_rows(st));
    let (cells, cm, total_pages) = build_chord_cells(st);
    win.set_chord_cells(cells);
    let start_b = st.sep_bar_page.min(total_pages.saturating_sub(1)) * 8 + 1;
    let end_b = (start_b + 7).min(st.sep_report.chords.len().max(1));
    win.set_sep_bar_page_text(format!("{start_b}–{end_b} / {}", st.sep_report.chords.len().max(1)).into());

    let sym = transpose_chord_symbol(&cm.symbol, st.sep_transpose);
    let voicing = lookup_voicing(&sym, &cm.degree);
    win.set_sep_active_chord(voicing.symbol.clone().into());
    win.set_sep_active_notes(voicing.notes_fr.join(" · ").into());
    win.set_sep_guitar_label(format!("Guitare · {}", voicing.guitar.label).into());
    win.set_sep_transpose(st.sep_transpose);
    let orig_pc = st.sep_report.chords.first().map(|c| c.root_pc).unwrap_or(2);
    win.set_sep_key_orig(note_name_fr(orig_pc, key_prefers_flats(orig_pc)).into());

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

    let lead: Vec<LeadSheetRow> = st
        .sep_report
        .chords
        .iter()
        .take(12)
        .map(|c| {
            let real_sym = transpose_chord_symbol(&c.symbol, st.sep_transpose);
            let capo_sym = transpose_chord_symbol(&real_sym, -st.lead_capo);
            let v = lookup_voicing(&capo_sym, &c.degree);
            LeadSheetRow {
                bar: format!("Mes. {}", c.bar_index).into(),
                symbol: real_sym.into(),
                capo_symbol: capo_sym.into(),
                degree: c.degree.clone().into(),
                guitar: v.guitar.label.into(),
                notes: v.notes_fr.join(" · ").into(),
            }
        })
        .collect();
    win.set_lead_rows(ModelRc::from(Rc::new(VecModel::from(lead))));

    let cs = cache_summary();
    let size_str = if cs.total_bytes < 1024 * 1024 {
        format!("{} Ko", (cs.total_bytes + 1023) / 1024)
    } else {
        format!("{:.1} Mo", cs.total_mb).replace('.', ",")
    };
    win.set_sep_cache_info(format!("Cache : {} morceau(x) ({size_str})", cs.track_count).into());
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

fn sync_dictionary_ui(win: &OutilsWindow, st: &mut AppState) {
    let mode = win.get_dict_mode();
    let root = (win.get_dict_root().max(0) as usize) % 12;
    if mode == 0 {
        let q_idx = (win.get_dict_quality().max(0) as usize) % chord_qualities().len();
        let res = chord_tones(root, q_idx);
        let voicings = guitar_voicings_for(root, q_idx);
        let pcount = voicings.len().max(1);
        let pidx = st.dict_pos_idx % pcount;
        let gv = &voicings[pidx];
        let freqs_str = res.freqs_hz.iter().map(|f| fmt_comma(*f, 1)).collect::<Vec<_>>().join(" · ");
        win.set_dict_title(res.title.into());
        win.set_dict_intervals(res.intervals.into());
        win.set_dict_usage("".into());
        win.set_dict_notes_fr(res.notes_fr.join(" · ").into());
        win.set_dict_notes_intl(res.notes_intl.join(" · ").into());
        win.set_dict_freqs(format!("{freqs_str} Hz").into());
        win.set_dict_pos_idx(pidx as i32);
        win.set_dict_pos_count(pcount as i32);
        win.set_dict_guitar_label(format!("Pos. {} · {}", pidx + 1, gv.label).into());
        let midi_keys: Vec<u8> = res
            .freqs_hz
            .iter()
            .map(|f| {
                let mut m = (69.0 + 12.0 * (f / 440.0).log2()).round() as i32;
                while m > 71 { m -= 12; }
                while m < 48 { m += 12; }
                m as u8
            })
            .collect();
        render_guitar_chord(&mut st.s_dict_guitar, gv);
        win.set_dict_guitar_img(st.s_dict_guitar.to_image());
        render_piano_keyboard(&mut st.s_dict_piano, &midi_keys);
        win.set_dict_piano_img(st.s_dict_piano.to_image());
        st.dict_freqs_hz = res.freqs_hz;
    } else {
        let s_idx = (win.get_dict_scale().max(0) as usize) % scale_kinds().len();
        let res = scale_tones(root, s_idx);
        let (_, semis) = scale_kinds()[s_idx];
        let iv_str = semis.iter().map(|s| s.to_string()).collect::<Vec<_>>().join(" - ");
        let freqs_str = res.freqs_hz.iter().map(|f| format!("{:.0}", f)).collect::<Vec<_>>().join(" · ");
        win.set_dict_title(res.title.into());
        win.set_dict_intervals(format!("Demi-tons : {iv_str}").into());
        win.set_dict_usage(scale_usage_fr(s_idx).into());
        win.set_dict_notes_fr(res.notes_fr.join(" · ").into());
        win.set_dict_notes_intl(res.notes_intl.join(" · ").into());
        win.set_dict_freqs(format!("{freqs_str} Hz").into());
        render_guitar_fretboard_scale(&mut st.s_dict_fretboard, root, semis);
        win.set_dict_fretboard_img(st.s_dict_fretboard.to_image());
        let midi_keys: Vec<u8> = semis
            .iter()
            .map(|&s| {
                let mut m = 48 + root as i32 + s;
                while m > 71 { m -= 12; }
                m as u8
            })
            .collect();
        render_piano_keyboard(&mut st.s_dict_piano, &midi_keys);
        win.set_dict_piano_img(st.s_dict_piano.to_image());
        st.dict_freqs_hz = res.freqs_hz;
    }
}

fn sync_tuner_strings_ui(win: &OutilsWindow, st: &AppState) {
    if st.tuner_tuning < 0 {
        win.set_tuner_tuning_name("Chromatique".into());
        win.set_tuner_strings(ModelRc::default());
        return;
    }
    let idx = (st.tuner_tuning as usize) % INSTRUMENT_TUNINGS.len();
    win.set_tuner_tuning_name(INSTRUMENT_TUNINGS[idx].name.into());
    let scale = st.tuner_a4_hz / 440.0;
    let rows: Vec<StringBtnData> = INSTRUMENT_TUNINGS[idx]
        .strings
        .iter()
        .enumerate()
        .map(|(i, &(label, base_hz))| {
            let f = base_hz * scale;
            StringBtnData {
                label: label.into(),
                hz_text: format!("{} Hz", fmt_comma(f, 1)).into(),
                freq: f,
                active: st.tuner_active_string == Some(i),
            }
        })
        .collect();
    win.set_tuner_strings(ModelRc::from(Rc::new(VecModel::from(rows))));
}

fn sync_metro_pads_ui(win: &OutilsWindow, st: &AppState) {
    let n = (st.metro_num as usize).clamp(1, 16);
    let pads: Vec<BeatPadData> = (0..n)
        .map(|i| BeatPadData {
            label: accent_label(st.metro_accents[i]).into(),
            level: st.metro_accents[i] as i32,
        })
        .collect();
    win.set_beat_pads(ModelRc::from(Rc::new(VecModel::from(pads))));
    win.set_metro_marking(tempo_marking_fr(st.metro_bpm).into());
    win.set_metro_num(st.metro_num as i32);
    win.set_metro_denom(st.metro_denom as i32);
}

fn sync_cof_ui(win: &OutilsWindow, st: &mut AppState) {
    let ck = &CIRCLE_OF_FIFTHS[st.cof_idx % 12];
    win.set_cof_selected(ck.index as i32);
    let active_pc = if st.cof_minor_mode { (ck.root_pc + 9) % 12 } else { ck.root_pc };
    win.set_cof_major_label(note_name_fr(active_pc, key_prefers_flats(ck.root_pc)).into());
    win.set_cof_rel_label(
        format!("Relatif : {} · Armure : {} ({})", ck.minor_fr, ck.signature, ck.altered).into(),
    );
    win.set_cof_degrees(ck.degrees_text.into());
    win.set_drone_label(format!("Bourdon : {}", ck.drone_label).into());
    win.set_drone_freq_text(format!("{} Hz", fmt_comma(ck.drone_hz, 1)).into());
    render_circle_of_fifths(&mut st.s_cof, ck.index, st.dark);
    win.set_cof_img(st.s_cof.to_image());

    let dc: Vec<DiatonicChordData> = diatonic_chords_for_key_ext(active_pc, st.cof_minor_mode, st.cof_sevenths)
        .into_iter()
        .enumerate()
        .map(|(idx, (num, sym, _))| DiatonicChordData {
            numeral: num.into(),
            symbol: sym.into(),
            idx: idx as i32,
        })
        .collect();
    win.set_diatonic_chords(ModelRc::from(Rc::new(VecModel::from(dc))));

    let all_progs = progressions_for_key(ck.root_pc);
    let page = st.prog_page % 2;
    let start = page * 8;
    let progs: Vec<ProgRowData> = all_progs
        .into_iter()
        .enumerate()
        .skip(start)
        .take(8)
        .map(|(idx, p)| {
            let txt = p.chords.iter().map(|(s, _)| s.as_str()).collect::<Vec<_>>().join(" → ");
            ProgRowData {
                name: p.name.into(),
                numerals: p.numerals.into(),
                chords_text: txt.into(),
                idx: idx as i32,
            }
        })
        .collect();
    win.set_progressions(ModelRc::from(Rc::new(VecModel::from(progs))));
}

fn parse_num(s: &str, default: f32) -> f32 {
    s.replace(',', ".").trim().parse::<f32>().unwrap_or(default)
}

fn update_field_calcs(win: &OutilsWindow) {
    let dist_m = parse_num(&win.get_calc_dist_m(), 12.0);
    let temp_c = parse_num(&win.get_calc_temp_c(), 20.0);
    let dr = delay_from_distance_temp(dist_m, temp_c, 48_000);
    win.set_calc_delay_out(format!("{} ms · {} smp", fmt_comma(dr.delay_ms, 2), dr.delay_samples).into());
    win.set_calc_comb_out(format!("1er creux peigne : {} Hz", fmt_comma(dr.first_comb_null_hz, 1)).into());

    let rl = parse_num(&win.get_calc_room_l(), 12.0);
    let rw = parse_num(&win.get_calc_room_w(), 8.0);
    let rh = parse_num(&win.get_calc_room_h(), 4.0);
    let alpha = parse_num(&win.get_calc_room_alpha(), 0.24);
    let rm = room_axial_modes_ext(rl, rw, rh, temp_c, alpha);
    win.set_calc_room_vol(format!("{} m³", fmt_comma(rm.volume_m3, 0)).into());
    win.set_calc_room_modes(
        format!(
            "L {} / {} / {} Hz",
            fmt_comma(rm.length_modes[0], 1),
            fmt_comma(rm.length_modes[1], 1),
            fmt_comma(rm.length_modes[2], 1)
        )
        .into(),
    );
    win.set_calc_room_modes_wh(
        format!(
            "l {} / {} · H {} / {} Hz",
            fmt_comma(rm.width_modes[0], 1),
            fmt_comma(rm.width_modes[1], 1),
            fmt_comma(rm.height_modes[0], 1),
            fmt_comma(rm.height_modes[1], 1)
        )
        .into(),
    );
    win.set_calc_room_rt60(
        format!(
            "RT60 Eyring : {} s · Schroeder : {} Hz",
            fmt_comma(rm.rt60_eyring_s, 2),
            fmt_comma(rm.schroeder_hz, 0)
        )
        .into(),
    );

    let sr = win.get_calc_adat_sr().max(48_000) as u32;
    let fibers = win.get_calc_adat_fibers().clamp(1, 4) as u32;
    let ab = adat_capacity(sr, fibers);
    win.set_calc_adat_out(format!("{} ch ({})", ab.total_channels, ab.mode_label).into());
    let gb_h = storage_gb_per_hour(16, sr, 24);
    win.set_calc_storage_out(format!("Stockage 16 ch 24-bit @ {} kHz : {} Go/h", sr / 1000, fmt_comma(gb_h, 1)).into());

    let watts = parse_num(&win.get_calc_watts(), 300.0);
    let ohms = parse_num(&win.get_calc_ohms(), 8.0).max(1.0);
    let sens = parse_num(&win.get_calc_sens(), 95.0);
    let sh = speaker_headroom(watts, ohms, sens, dist_m);
    let amps = speaker_current_amps(watts, ohms);
    let cable_m = parse_num(&win.get_calc_cable_m(), 25.0);
    let cable_mm2 = parse_num(&win.get_calc_cable_mm2(), 2.5);
    let loss_db = cable_loss_db(cable_m, cable_mm2, ohms);
    win.set_calc_spl_out(format!("{} dB SPL", fmt_comma(sh.spl_at_1m, 1)).into());
    win.set_calc_spl_dist_out(format!("{} dB @ {} m", fmt_comma(sh.spl_at_distance, 1), fmt_comma(dist_m, 0)).into());
    win.set_calc_elec_out(format!("{} Vrms · {} A", fmt_comma(sh.voltage_rms, 1), fmt_comma(amps, 1)).into());
    win.set_calc_cable_out(format!("Perte cuivre : {} dB", fmt_comma(loss_db, 2)).into());

    let dbu = parse_num(&win.get_calc_dbu(), 4.0);
    let vrms = dbu_to_vrms(dbu);
    let dbv = dbu_to_dbv(dbu);
    let dbfs = dbu_to_dbfs(dbu, 22.0);
    win.set_calc_dbu_out(
        format!(
            "{} Vrms · {}{} dBV · {} dBFS",
            fmt_comma(vrms, 2),
            if dbv >= 0.0 { "+" } else { "" },
            fmt_comma(dbv, 1),
            fmt_comma(dbfs, 1)
        )
        .into(),
    );

    let bpm = parse_num(&win.get_calc_bpm(), 120.0);
    let (q, e, de, tr) = bpm_to_delay_ms(bpm);
    win.set_calc_bpm_out(format!("1/4 {:.0} · 1/8 {:.0} · Pt {:.0} · Tri {:.0} ms", q, e, de, tr).into());

    let hz = parse_num(&win.get_calc_hz(), 100.0);
    let lam = wavelength_m(hz, temp_c);
    win.set_calc_hz_out(format!("λ = {} m · 1/4 λ = {} m", fmt_comma(lam, 2), fmt_comma(lam * 0.25, 2)).into());
}

fn load_or_reseparate_current_stems(path: Option<&PathBuf>, sr: u32) -> Result<SeparatedStems, String> {
    if let Some(p) = path {
        let decoded = decode_audio_file(p)?;
        let hash = fnv1a_hash(decoded.title.as_bytes());
        Ok(separate_stems_dsp(&decoded.title, &decoded.left, &decoded.right, decoded.sample_rate, hash))
    } else {
        let (dl, dr, _) = synthesize_demo_song(sr, 92);
        Ok(separate_stems_dsp("Cantique_Demo_48kHz.wav", &dl, &dr, sr, "demo_cantique_92bpm".into()))
    }
}

fn send_gen_cmd(eng: &Option<Rc<AudioEngineHandle>>, s: &AppState) {
    if let Some(ref e) = eng {
        e.send(AudioCommand::SetGenerator {
            active: s.gen_active,
            kind: SignalKind::from_index(s.gen_kind),
            freq_hz: s.gen_freq_hz,
            level_dbfs: s.gen_level_db,
            route: ChannelRoute::from_index(s.gen_route),
        });
    }
}

fn send_metro_cmd(eng: &Option<Rc<AudioEngineHandle>>, s: &AppState) {
    if let Some(ref e) = eng {
        e.send(AudioCommand::SetMetronomeMeter {
            active: s.metro_playing,
            bpm: s.metro_bpm,
            numerator: s.metro_num,
            denominator: s.metro_denom,
            subdiv: Subdivision::from_index(s.metro_subdiv),
            swing_pct: s.metro_swing,
            timbre: s.metro_timbre,
        });
        e.send(AudioCommand::SetMetronomeAccents(s.metro_accents));
    }
}

fn send_voc_update(eng: &Option<Rc<AudioEngineHandle>>, w: &OutilsWindow, s: &AppState, start: bool) {
    if let Some(ref e) = eng {
        let (_, comf_lo, comf_hi) = classify_tessiture_from_midi(s.tess_low_midi, s.tess_high_midi);
        let lo = (comf_lo as i32 + s.vocalise_shift).clamp(36, 72) as f32;
        let hi = (comf_hi as i32 + s.vocalise_shift).clamp(48, 84) as f32;
        let program = w.get_vocalise_idx().max(0) as usize;
        if start {
            e.send(AudioCommand::StartVocalise {
                program,
                low_midi: lo,
                high_midi: hi,
                tempo_bpm: s.vocalise_tempo,
                looping: s.vocalise_loop,
                modulate: s.vocalise_modulate,
            });
        } else {
            e.send(AudioCommand::UpdateVocalise {
                program,
                low_midi: lo,
                high_midi: hi,
                tempo_bpm: s.vocalise_tempo,
                looping: s.vocalise_loop,
                modulate: s.vocalise_modulate,
            });
        }
    }
}

fn sync_devices_ui(win: &OutilsWindow, st: &AppState, eng: &Option<Rc<AudioEngineHandle>>) {
    let out_lbl = st.out_devices.get(st.out_dev_idx).map(|d| short_device_name(&d.name)).unwrap_or_else(|| "Sortie par défaut".into());
    let in_lbl = st.in_devices.get(st.in_dev_idx).map(|d| short_device_name(&d.name)).unwrap_or_else(|| "Aucune entrée".into());
    win.set_dev_out_name(out_lbl.into());
    win.set_dev_in_name(in_lbl.into());
    if let Some(ref e) = eng {
        let t = e.telemetry();
        win.set_dev_in_ok(t.input_running);
        win.set_dev_sr_text(format!("{} / {} kHz", t.input_sample_rate / 1000, t.sample_rate / 1000).into());
    }
}

fn main() -> Result<(), slint::PlatformError> {
    let args: Vec<String> = std::env::args().collect();
    if let Some(pos) = args.iter().position(|a| a == "--self-test") {
        let dir = args.get(pos + 1).map(PathBuf::from).unwrap_or_else(|| PathBuf::from("qa_artifacts"));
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
    let start_page = args.iter().position(|a| a == "--page").and_then(|p| args.get(p + 1)).map(|s| match s.as_str() {
        "separation" => 1,
        "pratique" => 2,
        "trousse" => 3,
        _ => 0,
    }).unwrap_or(0);
    let start_subtab = args.iter().position(|a| a == "--subtab").and_then(|p| args.get(p + 1)).and_then(|s| s.parse::<i32>().ok()).unwrap_or(0).clamp(0, 3);

    let out_devices = list_output_devices();
    let in_devices = list_input_devices();
    let out_dev_idx = out_devices.iter().position(|d| d.is_default).unwrap_or(0);
    let in_dev_idx = in_devices.iter().position(|d| d.is_default).unwrap_or(0);

    let engine: Rc<RefCell<Option<Rc<AudioEngineHandle>>>> = Rc::new(RefCell::new(
        AudioEngineHandle::start_default().ok().map(Rc::new),
    ));
    let sr = engine.borrow().as_ref().map(|e| e.sample_rate()).unwrap_or(48_000);

    let (demo_l, demo_r, demo_chords) = synthesize_demo_song(sr, 92);
    let demo_hash = "demo_cantique_92bpm".to_string();
    let separated = separate_stems_dsp("Cantique_Demo_48kHz.wav", &demo_l, &demo_r, sr, demo_hash.clone());
    let mut demo_report: SeparationReport = separated.report.clone();
    demo_report.bpm = 92;
    demo_report.chords = demo_chords;
    let _ = write_json_cache(&demo_hash, "report.json", &demo_report);

    let mut rta_seed_l = vec![0.0_f32; 8192];
    let mut rta_seed_r = vec![0.0_f32; 8192];
    let mut pink_gen = SignalGenerator::new(sr as f32);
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

    if let Some(ref eng) = *engine.borrow() {
        eng.send(AudioCommand::LoadStems(Box::new(StemBuffers::from_f32_stems(
            sr, &separated.vocal_l, &separated.bass_l, &separated.drums_l, &separated.other_l, &separated.other_r,
        ))));
        eng.send(AudioCommand::LoadLooper { left: guitar_l, right: guitar_r, sample_rate: sr });
        eng.send(AudioCommand::SetMonitorLoopback(true));
    }
    drop(separated);

    let mut pitch_history = VecDeque::with_capacity(140);
    for i in 0..90 {
        let t = i as f32 / 90.0;
        let m = 57.0 + (t * 6.5).sin() * 2.2 - (t * 2.2).cos() * 0.8;
        let c = if i > 65 { 3.5 } else if (30..38).contains(&i) { 26.0 } else { 14.0 };
        pitch_history.push_back((m, c));
    }

    let dark = match cfg.theme {
        ThemeMode::Dark => true,
        ThemeMode::Light => false,
        ThemeMode::Auto => windows_prefers_dark_mode(),
    };
    let mut state = AppState {
        rta: RtaAnalyzer::new(sr as f32),
        loudness: LoudnessMeter::new(sr as f32),
        yin: YinPitchDetector::new(sr as f32),
        analysis_l: Vec::with_capacity(8192),
        analysis_r: Vec::with_capacity(8192),
        pitch_history,
        sample_rate: sr,
        last_detected_midi: 57,
        last_detected_hz: Some(220.0),
        out_devices,
        in_devices,
        out_dev_idx,
        in_dev_idx,
        last_hotplug_gen: 0,
        timbre_silent_ticks: 0,
        s_voix: Surface::new(780, 290),
        s_voix_piano: Surface::new(380, 118),
        s_voix_spec: Surface::new(920, 290),
        s_stems: Surface::new(820, 280),
        s_guitar: Surface::new(132, 124),
        s_sep_piano: Surface::new(340, 106),
        s_dict_guitar: Surface::new(152, 146),
        s_dict_piano: Surface::new(360, 118),
        s_dict_fretboard: Surface::new(500, 120),
        s_looper: Surface::new(680, 250),
        s_tuner: Surface::new(340, 180),
        s_cof: Surface::new(320, 320),
        s_rta: Surface::new(730, 290),
        s_meters: Surface::new(106, 260),
        s_phase: Surface::new(580, 220),
        s_gonio: Surface::new(260, 260),
        tess_low_midi: 43,
        tess_high_midi: 65,
        tess_step: 0,
        tess_hold_frames: 0,
        tess_candidate_midi: 0,
        tess_cand_low: 43,
        tess_cand_high: 65,
        vocalise_cat: 0,
        vocalise_playing: false,
        vocalise_tempo: 96.0,
        vocalise_shift: 0,
        vocalise_loop: false,
        vocalise_modulate: false,
        audition_midi: 57,
        adapt_song_key: 2,
        adapt_song_minor: false,
        sep_source_path: None,
        sep_report: demo_report,
        sep_playing: false,
        sep_loop: true,
        sep_selected_bar: 3,
        sep_bar_page: 0,
        sep_transpose: 0,
        lead_capo: 0,
        stem_gains: [1.0, 0.76, 0.65, 0.50],
        stem_solos: [false; 4],
        stem_mutes: [false; 4],
        last_sep_pos: 0.415,
        dict_pos_idx: 0,
        dict_freqs_hz: Vec::new(),
        looper_env,
        looper_dur_s,
        looper_playing: false,
        looper_speed: 0.75,
        looper_semi: 0,
        looper_a: 0.25,
        looper_b: 0.72,
        tuner_a4_hz: 440.0,
        tuner_tuning: 0,
        tuner_transp_idx: 0,
        tuner_active_string: Some(0),
        metro_playing: false,
        metro_bpm: 96.0,
        metro_num: 6,
        metro_denom: 8,
        metro_timbre: 0,
        metro_swing: 50.0,
        metro_subdiv: 0,
        metro_accents: MetronomeEngine::default_accents_meter(6, 8),
        trainer_enabled: false,
        trainer_step: 2.0,
        trainer_every: 4,
        trainer_target: 132.0,
        gap_mode: 0,
        tap_times: VecDeque::with_capacity(8),
        cof_idx: 2,
        cof_minor_mode: false,
        cof_sevenths: false,
        prog_page: 0,
        drone_active: false,
        gen_active: false,
        gen_kind: 0,
        gen_level_db: -20.0,
        gen_freq_hz: 1000.0,
        gen_route: 0,
        phase_invert_r: false,
        phase_mono_sum: false,
        rta_cursor_hz: 250.0,
        loopback: true,
        dark,
        tick: 0,
    };

    state.rta.push_samples(&rta_seed_l);
    state.rta.compute();
    let (dom_hz, dom_db) = state.rta.dominant_freq_hz();
    state.loudness.process_block(&rta_seed_l[..4800], &rta_seed_r[..4800]);
    let init_timbre = analyze_voice_timbre(&rta_seed_l[..2048], sr as f32);

    let win = OutilsWindow::new()?;
    win.set_dark_mode(dark);
    win.set_active_page(start_page);
    win.set_sub_tab(start_subtab);
    let (crumb, hint) = hint_and_crumb(start_page, start_subtab);
    win.set_module_crumb(crumb.into());
    win.set_hint_text(hint.into());
    win.set_show_onboarding(cfg.show_onboarding);
    win.set_gen_freq_norm(freq_to_norm_log(1000.0));
    win.set_gen_freq_text(fmt_hz_spaced(1000.0).into());
    win.set_gen_freq_tonal(SignalKind::from_index(0).is_tonal());
    win.set_rta_cursor_norm(rta_hz_to_norm(250.0));
    win.set_rta_cursor_label(cursor_label_for_hz(250.0).into());
    win.set_rta_dom_text(format!("Pic : {} ({} dB)", fmt_hz_spaced(dom_hz), fmt_comma(dom_db, 1)).into());
    update_field_calcs(&win);
    sync_tessiture_ui(&win, &state);
    sync_profiles_ui(&win);
    sync_vocalise_cards(&win, 0);
    sync_devices_ui(&win, &state, &engine.borrow());

    // Initial canvas renders
    render_voice_pianoroll(&mut state.s_voix, &state.pitch_history.iter().copied().collect::<Vec<_>>(), None);
    win.set_voix_canvas(state.s_voix.to_image());
    render_piano_keyboard(&mut state.s_voix_piano, &[state.audition_midi]);
    win.set_voix_piano(state.s_voix_piano.to_image());
    render_vocal_spectrum(&mut state.s_voix_spec, &init_timbre.vocal_bins, state.last_detected_hz);
    win.set_voix_spec_img(state.s_voix_spec.to_image());
    sync_separation_ui(&win, &mut state);
    sync_dictionary_ui(&win, &mut state);
    sync_tuner_strings_ui(&win, &state);
    sync_metro_pads_ui(&win, &state);
    render_ab_looper(&mut state.s_looper, &state.looper_env, state.looper_a, state.looper_b, 0.46);
    win.set_looper_canvas(state.s_looper.to_image());
    win.set_loop_range_text(format!("Boucle : {} – {}", fmt_time_tenth(state.looper_a * state.looper_dur_s), fmt_time_tenth(state.looper_b * state.looper_dur_s)).into());
    render_tuner_arc(&mut state.s_tuner, -1.0, true);
    win.set_tuner_img(state.s_tuner.to_image());
    sync_cof_ui(&win, &mut state);
    render_rta_with_snaps(
        &mut state.s_rta,
        state.rta.live_curve(),
        state.rta.peak_curve(),
        state.rta.snapshot(0),
        state.rta.snapshot(1),
        state.rta_cursor_hz,
    );
    win.set_rta_img(state.s_rta.to_image());
    let snap = state.loudness.snapshot();
    render_true_peak_meters(&mut state.s_meters, snap.peak_l_db, snap.peak_r_db, snap.true_peak_l_dbtp, snap.true_peak_r_dbtp);
    win.set_meters_img(state.s_meters.to_image());
    win.set_tp_max_text(fmt_comma(snap.true_peak_max_dbtp, 1).into());
    win.set_lufs_m_text(fmt_comma(snap.lufs_m, 1).into());
    win.set_lufs_s_text(fmt_comma(snap.lufs_s, 1).into());
    win.set_lufs_i_text(fmt_comma(snap.lufs_i, 1).into());
    win.set_lra_text(format!("{} LU", fmt_comma(snap.lra_lu, 1)).into());

    let (init_corr, init_bal) = stereo_phase_correlation(&rta_seed_l, &rta_seed_r);
    render_phase_correlator(&mut state.s_phase, init_corr, init_bal);
    win.set_phase_img(state.s_phase.to_image());
    render_goniometer(&mut state.s_gonio, &rta_seed_l[..1024], &rta_seed_r[..1024]);
    win.set_gonio_img(state.s_gonio.to_image());
    win.set_phase_corr_text(format!("{}{}", if init_corr >= 0.0 { "+" } else { "" }, fmt_comma(init_corr, 2)).into());
    win.set_phase_bal_text(if init_bal.abs() < 0.04 { "Centre (0,00)".into() } else { format!("{} {}", if init_bal > 0.0 { "R" } else { "L" }, fmt_comma(init_bal.abs(), 2)).into() });

    let vm0 = analyze_voice_history(&state.pitch_history.iter().copied().collect::<Vec<_>>(), 30.0);
    win.set_vibrato_rate_text(format!("{} Hz", fmt_comma(vm0.vibrato_rate_hz, 1)).into());
    win.set_vibrato_depth_text(format!("±{} cents", fmt_comma(vm0.vibrato_depth_cents, 0)).into());
    win.set_voice_stability_text(format!("{} %", fmt_comma(vm0.stability_pct, 0)).into());
    win.set_voice_key_text(vm0.detected_key_fr.into());
    win.set_timbre_centroid_text(format!("{} Hz", fmt_comma(init_timbre.spectral_centroid_hz, 0)).into());
    win.set_timbre_hnr_text(format!("{} dB", fmt_comma(init_timbre.hnr_db, 1)).into());
    win.set_timbre_presence_text(format!("{}{} dB", if init_timbre.presence_db >= 0.0 { "+" } else { "" }, fmt_comma(init_timbre.presence_db, 1)).into());
    win.set_timbre_rms_text(format!("{} dBFS", fmt_comma(init_timbre.rms_dbfs, 1)).into());

    let mem = current_process_memory_mb();
    win.set_ram_footer(format!("{:.0} Mo · hors ligne", mem.working_set_mb).into());
    win.set_status_left(
        if let Some(ref e) = *engine.borrow() {
            format!("{} · {} kHz · 24 bit", e.output_device_name(), sr / 1000)
        } else {
            "Mode silencieux (aucune sortie audio) · 48 kHz".into()
        }
        .into(),
    );

    let st_rc = Rc::new(RefCell::new(state));

    // === Navigation & global ===
    {
        let w_w = win.as_weak();
        win.on_select_page(move |p| {
            if let Some(w) = w_w.upgrade() {
                w.set_active_page(p);
                w.set_sub_tab(0);
                let (c, h) = hint_and_crumb(p, 0);
                w.set_module_crumb(c.into());
                w.set_hint_text(h.into());
            }
        });
    }
    {
        let w_w = win.as_weak();
        win.on_select_subtab(move |sub| {
            if let Some(w) = w_w.upgrade() {
                w.set_sub_tab(sub);
                let (c, h) = hint_and_crumb(w.get_active_page(), sub);
                w.set_module_crumb(c.into());
                w.set_hint_text(h.into());
            }
        });
    }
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
        win.on_start_tess_guide(move || {
            if let Some(w) = w_w.upgrade() {
                let mut s = st.borrow_mut();
                s.tess_step = 1;
                s.tess_hold_frames = 0;
                s.tess_candidate_midi = 0;
                w.set_tess_step(1);
                w.set_tess_hold_frac(0.0);
                w.set_tess_step_msg("Étape 1/2 : tiens ta note la plus GRAVE confortable (≥ 0,6 s)…".into());
            }
        });
    }
    {
        let w_w = win.as_weak();
        let st = st_rc.clone();
        win.on_cancel_tess_guide(move || {
            if let Some(w) = w_w.upgrade() {
                let mut s = st.borrow_mut();
                s.tess_step = 0;
                s.tess_hold_frames = 0;
                w.set_tess_step(0);
                w.set_tess_hold_frac(0.0);
                w.set_tess_step_msg("Test annulé. Clique « Lancer le test guidé » pour recommencer.".into());
            }
        });
    }
    {
        let w_w = win.as_weak();
        let st = st_rc.clone();
        win.on_capture_tessiture(move |mode| {
            if let Some(w) = w_w.upgrade() {
                let mut s = st.borrow_mut();
                match mode {
                    0 => {
                        s.tess_low_midi = s.last_detected_midi.clamp(36, 72);
                        if s.tess_high_midi <= s.tess_low_midi + 4 {
                            s.tess_high_midi = (s.tess_low_midi + 12).min(84);
                        }
                    }
                    1 => {
                        s.tess_high_midi = s.last_detected_midi.clamp(48, 84);
                        if s.tess_low_midi >= s.tess_high_midi - 4 {
                            s.tess_low_midi = s.tess_high_midi.saturating_sub(12).max(36);
                        }
                    }
                    _ => {
                        s.tess_low_midi = 43;
                        s.tess_high_midi = 65;
                    }
                }
                sync_tessiture_ui(&w, &s);
            }
        });
    }
    {
        let w_w = win.as_weak();
        let st = st_rc.clone();
        win.on_save_voice_profile(move || {
            if let Some(w) = w_w.upgrade() {
                let s = st.borrow();
                let (fach, comf_lo, comf_hi) = classify_tessiture_from_midi(s.tess_low_midi, s.tess_high_midi);
                let name = w.get_profile_name_input().trim().to_string();
                let disp_name = if name.is_empty() { "Ma voix".to_string() } else { name };
                let prof = VoiceProfile {
                    name: disp_name.clone(),
                    low_midi: s.tess_low_midi,
                    high_midi: s.tess_high_midi,
                    comfort_low: comf_lo,
                    comfort_high: comf_hi,
                    fach: fach.into(),
                };
                if save_voice_profile(prof).is_ok() {
                    sync_profiles_ui(&w);
                    w.set_status_right(format!("Profil sauvegardé : {disp_name}").into());
                }
            }
        });
    }
    {
        let w_w = win.as_weak();
        let st = st_rc.clone();
        win.on_select_vocalise_cat(move |cat| {
            if let Some(w) = w_w.upgrade() {
                let c = (cat.max(0) as usize).min(4);
                st.borrow_mut().vocalise_cat = c;
                w.set_vocalise_cat(c as i32);
                sync_vocalise_cards(&w, c);
                let (a, _) = VOCALISE_CAT_RANGES[c];
                w.set_vocalise_idx(a as i32);
            }
        });
    }
    {
        let w_w = win.as_weak();
        let st = st_rc.clone();
        let eng = engine.clone();
        win.on_toggle_vocalise(move || {
            if let Some(w) = w_w.upgrade() {
                let mut s = st.borrow_mut();
                s.vocalise_playing = !s.vocalise_playing;
                w.set_vocalise_playing(s.vocalise_playing);
                if s.vocalise_playing {
                    send_voc_update(&eng.borrow(), &w, &s, true);
                } else if let Some(ref e) = *eng.borrow() {
                    e.send(AudioCommand::StopVocalise);
                }
            }
        });
    }
    {
        let w_w = win.as_weak();
        let st = st_rc.clone();
        let eng = engine.clone();
        win.on_next_vocalise(move || {
            if let Some(w) = w_w.upgrade() {
                let next = (w.get_vocalise_idx() + 1) % VOCALISE_CATALOG.len() as i32;
                w.set_vocalise_idx(next);
                let cat = VOCALISE_CAT_RANGES.iter().position(|&(a, b)| (next as usize) >= a && (next as usize) < b).unwrap_or(0);
                st.borrow_mut().vocalise_cat = cat;
                w.set_vocalise_cat(cat as i32);
                sync_vocalise_cards(&w, cat);
                let s = st.borrow();
                if s.vocalise_playing {
                    send_voc_update(&eng.borrow(), &w, &s, true);
                }
            }
        });
    }
    {
        let w_w = win.as_weak();
        let st = st_rc.clone();
        let eng = engine.clone();
        win.on_vocalise_options_changed(move || {
            if let Some(w) = w_w.upgrade() {
                let mut s = st.borrow_mut();
                s.vocalise_tempo = w.get_vocalise_tempo();
                s.vocalise_shift = w.get_vocalise_shift();
                s.vocalise_loop = w.get_vocalise_loop();
                s.vocalise_modulate = w.get_vocalise_modulate();
                if s.vocalise_playing {
                    send_voc_update(&eng.borrow(), &w, &s, false);
                }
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
                s.audition_midi = midi.clamp(36, 84) as u8;
                s.last_detected_midi = s.audition_midi;
                render_piano_keyboard(&mut s.s_voix_piano, &[s.audition_midi]);
                w.set_voix_piano(s.s_voix_piano.to_image());
                if let Some(ref e) = *eng.borrow() {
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
                s.last_detected_midi = midi;
                render_piano_keyboard(&mut s.s_voix_piano, &[midi]);
                w.set_voix_piano(s.s_voix_piano.to_image());
                if let Some(ref e) = *eng.borrow() {
                    let hz = 440.0 * 2.0_f32.powf((midi as f32 - 69.0) / 12.0);
                    e.send(AudioCommand::TriggerChord([hz, 0.0, 0.0, 0.0, 0.0, 0.0], 1));
                }
            }
        });
    }
    {
        let w_w = win.as_weak();
        win.on_analyze_key_file(move || {
            if let Some(path) = rfd::FileDialog::new().add_filter("Audio", &["wav", "mp3", "m4a", "flac", "ogg"]).pick_file() {
                if let Ok(decoded) = decode_audio_file(&path) {
                    let rep = separate_stems_dsp(&decoded.title, &decoded.left, &decoded.right, decoded.sample_rate, fnv1a_hash(decoded.title.as_bytes()));
                    if let Some(w) = w_w.upgrade() {
                        w.set_analyzed_file_key(format!("{} · {} BPM", rep.report.key_name_fr, rep.report.bpm).into());
                    }
                }
            }
        });
    }
    {
        let w_w = win.as_weak();
        let st = st_rc.clone();
        win.on_select_adapt_key(move |k| {
            if let Some(w) = w_w.upgrade() {
                let mut s = st.borrow_mut();
                s.adapt_song_key = (k.max(0) as usize) % 12;
                w.set_adapt_song_key(s.adapt_song_key as i32);
                sync_adapt_ui(&w, &s);
            }
        });
    }
    {
        let w_w = win.as_weak();
        let st = st_rc.clone();
        win.on_toggle_adapt_minor(move || {
            if let Some(w) = w_w.upgrade() {
                let mut s = st.borrow_mut();
                s.adapt_song_minor = !s.adapt_song_minor;
                w.set_adapt_song_minor(s.adapt_song_minor);
                sync_adapt_ui(&w, &s);
            }
        });
    }

    // === SÉPARATION callbacks ===
    {
        let w_w = win.as_weak();
        let st = st_rc.clone();
        let eng = engine.clone();
        win.on_import_audio(move || {
            if let Some(path) = rfd::FileDialog::new().add_filter("Audio", &["wav", "mp3", "m4a", "flac", "ogg"]).pick_file() {
                if let Ok(decoded) = decode_audio_file(&path) {
                    let mut sig = Vec::with_capacity(64);
                    sig.extend_from_slice(&decoded.file_bytes.to_le_bytes());
                    sig.extend_from_slice(decoded.title.as_bytes());
                    let hash = fnv1a_hash(&sig);
                    let stems = separate_stems_dsp(&decoded.title, &decoded.left, &decoded.right, decoded.sample_rate, hash.clone());
                    let _ = write_json_cache(&hash, "report.json", &stems.report);
                    if let Some(ref e) = *eng.borrow() {
                        e.send(AudioCommand::LoadStems(Box::new(StemBuffers::from_f32_stems(
                            decoded.sample_rate, &stems.vocal_l, &stems.bass_l, &stems.drums_l, &stems.other_l, &stems.other_r,
                        ))));
                    }
                    if let Some(w) = w_w.upgrade() {
                        let mut s = st.borrow_mut();
                        s.sep_source_path = Some(path);
                        s.sep_report = stems.report;
                        s.sep_selected_bar = 0;
                        s.sep_bar_page = 0;
                        s.last_sep_pos = 0.0;
                        s.sep_loop = false;
                        w.set_sep_loop(false);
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
                let orig_pc = s.sep_report.chords.first().map(|c| c.root_pc).unwrap_or(2);
                let fifths = key_pc_to_fifths((orig_pc as i32 + s.sep_transpose).rem_euclid(12) as usize);
                let r1 = export_midi_transposed(&s.sep_report.chords, s.sep_report.bpm, s.sep_transpose, &dir.join("tactus_grille.mid"));
                let r2 = export_musicxml_transposed(&s.sep_report.chords, &s.sep_report.title, fifths, s.sep_transpose, s.sep_report.bpm, &dir.join("tactus_partition.musicxml"));
                if let Some(w) = w_w.upgrade() {
                    w.set_status_right(if r1.is_ok() && r2.is_ok() { "Exporté : MIDI + MusicXML 4.0." } else { "Erreur d'export MIDI / MusicXML." }.into());
                }
            }
        });
    }
    {
        let w_w = win.as_weak();
        let st = st_rc.clone();
        win.on_export_chordpro(move || {
            if let Some(path) = rfd::FileDialog::new().set_file_name("tactus_grille.cho").save_file() {
                let s = st.borrow();
                let ok = export_chordpro(&s.sep_report.chords, &s.sep_report.title, &s.sep_report.key_name_fr, s.sep_report.bpm, s.lead_capo, s.sep_transpose, &path).is_ok();
                if let Some(w) = w_w.upgrade() {
                    w.set_status_right(if ok { "Grille ChordPro (.cho) exportée." } else { "Erreur export ChordPro." }.into());
                }
            }
        });
    }
    {
        let w_w = win.as_weak();
        let st = st_rc.clone();
        win.on_export_lead_txt(move || {
            if let Some(path) = rfd::FileDialog::new().set_file_name("tactus_grille.txt").save_file() {
                let s = st.borrow();
                let mut out = format!("{} — {} BPM · {} (Capo {})\n\n", s.sep_report.title, s.sep_report.bpm, s.sep_report.key_name_fr, s.lead_capo);
                for c in &s.sep_report.chords {
                    let real = transpose_chord_symbol(&c.symbol, s.sep_transpose);
                    let capo = transpose_chord_symbol(&real, -s.lead_capo);
                    let v = lookup_voicing(&capo, &c.degree);
                    out.push_str(&format!("Mes. {:<2} | {:<6} | Capo: {:<6} | {:<4} | {:<13} | {}\n", c.bar_index, real, capo, c.degree, v.guitar.label, v.notes_fr.join(" ")));
                }
                let ok = std::fs::write(&path, out).is_ok();
                if let Some(w) = w_w.upgrade() {
                    w.set_status_right(if ok { "Grille texte exportée." } else { "Erreur export texte." }.into());
                }
            }
        });
    }
    {
        let w_w = win.as_weak();
        let st = st_rc.clone();
        win.on_export_mix_wav24(move || {
            if let Some(path) = rfd::FileDialog::new().set_file_name("tactus_mix.wav").save_file() {
                let (src_opt, sr_local, gains, solos, mutes) = {
                    let s = st.borrow();
                    (s.sep_source_path.clone(), s.sample_rate, s.stem_gains, s.stem_solos, s.stem_mutes)
                };
                if let Ok(stems) = load_or_reseparate_current_stems(src_opt.as_ref(), sr_local) {
                    let any_solo = solos.iter().any(|&v| v);
                    let active = |i: usize| !mutes[i] && (!any_solo || solos[i]);
                    let len = stems.vocal_l.len();
                    let mut out_l = Vec::with_capacity(len);
                    let mut out_r = Vec::with_capacity(len);
                    let mut lim = TruePeakMasterLimiter::new(stems.report.sample_rate as f32, LimiterMode::StudioExport, -1.0, 30.0, true);
                    for i in 0..len {
                        let (mut l, mut r) = (0.0, 0.0);
                        if active(0) { l += stems.vocal_l[i] * gains[0]; r += stems.vocal_r[i] * gains[0]; }
                        if active(1) { l += stems.bass_l[i] * gains[1]; r += stems.bass_r[i] * gains[1]; }
                        if active(2) { l += stems.drums_l[i] * gains[2]; r += stems.drums_r[i] * gains[2]; }
                        if active(3) { l += stems.other_l[i] * gains[3]; r += stems.other_r[i] * gains[3]; }
                        let (ol, or) = lim.process_stereo(l, r);
                        out_l.push(ol);
                        out_r.push(or);
                    }
                    let ok = write_wav24_stereo(&path, &out_l, &out_r, stems.report.sample_rate).is_ok();
                    if let Some(w) = w_w.upgrade() {
                        w.set_status_right(if ok { "Mix WAV24 exporté (−1 dBTP)." } else { "Erreur export Mix WAV24." }.into());
                    }
                }
            }
        });
    }
    {
        let w_w = win.as_weak();
        let st = st_rc.clone();
        win.on_export_stems_wav24(move || {
            if let Some(dir) = rfd::FileDialog::new().pick_folder() {
                let (src_opt, sr_local) = { let s = st.borrow(); (s.sep_source_path.clone(), s.sample_rate) };
                if let Ok(stems) = load_or_reseparate_current_stems(src_opt.as_ref(), sr_local) {
                    let r_sr = stems.report.sample_rate;
                    let ok = write_wav24_stereo(&dir.join("stem_voix.wav"), &stems.vocal_l, &stems.vocal_r, r_sr).is_ok()
                        && write_wav24_stereo(&dir.join("stem_basse.wav"), &stems.bass_l, &stems.bass_r, r_sr).is_ok()
                        && write_wav24_stereo(&dir.join("stem_batterie.wav"), &stems.drums_l, &stems.drums_r, r_sr).is_ok()
                        && write_wav24_stereo(&dir.join("stem_autres.wav"), &stems.other_l, &stems.other_r, r_sr).is_ok();
                    if let Some(w) = w_w.upgrade() {
                        w.set_status_right(if ok { "4 stems WAV24 exportés." } else { "Erreur export stems." }.into());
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
                if let Some(ref e) = *eng.borrow() {
                    e.send(AudioCommand::SetStemsPlayback { playing: s.sep_playing, looping: s.sep_loop, seek_frac: None });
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
                if let Some(ref e) = *eng.borrow() {
                    e.send(AudioCommand::SetStemsPlayback { playing: s.sep_playing, looping: s.sep_loop, seek_frac: None });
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
            if let Some(ref e) = *eng.borrow() {
                e.send(AudioCommand::SetStemMix { idx: i, gain: s.stem_gains[i], solo: s.stem_solos[i], mute: s.stem_mutes[i] });
            }
            if let Some(w) = w_w.upgrade() { w.set_stems_rows(build_stem_rows(&s)); }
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
            if let Some(ref e) = *eng.borrow() {
                e.send(AudioCommand::SetStemMix { idx: i, gain: s.stem_gains[i], solo: s.stem_solos[i], mute: s.stem_mutes[i] });
            }
            if let Some(w) = w_w.upgrade() { w.set_stems_rows(build_stem_rows(&s)); }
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
            if let Some(ref e) = *eng.borrow() {
                e.send(AudioCommand::SetStemMix { idx: i, gain: val, solo: s.stem_solos[i], mute: s.stem_mutes[i] });
            }
            if let Some(w) = w_w.upgrade() { w.set_stems_rows(build_stem_rows(&s)); }
        });
    }
    {
        let w_w = win.as_weak();
        let st = st_rc.clone();
        let eng = engine.clone();
        win.on_select_chord_bar(move |idx| {
            if let Some(w) = w_w.upgrade() {
                let mut s = st.borrow_mut();
                let abs_i = s.sep_bar_page * 8 + idx.max(0) as usize;
                let n = s.sep_report.chords.len().max(1);
                s.sep_selected_bar = abs_i.min(n - 1);
                s.last_sep_pos = (s.sep_selected_bar as f32 + 0.25) / n as f32;
                sync_separation_ui(&w, &mut s);
                if let Some(ref e) = *eng.borrow() {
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
        win.on_change_sep_bar_page(move |delta| {
            if let Some(w) = w_w.upgrade() {
                let mut s = st.borrow_mut();
                let total_pages = (s.sep_report.chords.len().max(1) + 7) / 8;
                s.sep_bar_page = (s.sep_bar_page as i32 + delta).rem_euclid(total_pages.max(1) as i32) as usize;
                sync_separation_ui(&w, &mut s);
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
        win.on_dict_changed(move || {
            if let Some(w) = w_w.upgrade() {
                let mut s = st.borrow_mut();
                sync_dictionary_ui(&w, &mut s);
            }
        });
    }
    {
        let w_w = win.as_weak();
        let st = st_rc.clone();
        win.on_cycle_dict_pos(move |delta| {
            if let Some(w) = w_w.upgrade() {
                let mut s = st.borrow_mut();
                let cnt = w.get_dict_pos_count().max(1);
                s.dict_pos_idx = (s.dict_pos_idx as i32 + delta).rem_euclid(cnt) as usize;
                sync_dictionary_ui(&w, &mut s);
            }
        });
    }
    {
        let st = st_rc.clone();
        let eng = engine.clone();
        win.on_play_dict_chord(move || {
            let freqs_vec = st.borrow().dict_freqs_hz.clone();
            if let Some(ref e) = *eng.borrow() {
                let mut freqs = [0.0_f32; 6];
                let n = freqs_vec.len().min(6);
                for (i, &f) in freqs_vec.iter().take(n).enumerate() { freqs[i] = f; }
                e.send(AudioCommand::TriggerChord(freqs, n));
            }
        });
    }
    {
        let w_w = win.as_weak();
        let st = st_rc.clone();
        win.on_change_lead_capo(move |capo| {
            if let Some(w) = w_w.upgrade() {
                let mut s = st.borrow_mut();
                s.lead_capo = capo.clamp(0, 7);
                w.set_lead_capo(s.lead_capo);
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
                let mut s = st.borrow_mut();
                let n = s.sep_report.chords.len().max(1);
                s.last_sep_pos = f;
                s.sep_selected_bar = ((f * n as f32) as usize).min(n - 1);
                s.sep_bar_page = s.sep_selected_bar / 8;
                if let Some(ref e) = *eng.borrow() {
                    e.send(AudioCommand::SetStemsPlayback { playing: s.sep_playing, looping: s.sep_loop, seek_frac: Some(f) });
                }
                sync_separation_ui(&w, &mut s);
            }
        });
    }
    {
        let w_w = win.as_weak();
        win.on_open_cache_folder(move || {
            let dir = cache_dir();
            let _ = std::fs::create_dir_all(&dir);
            #[cfg(target_os = "windows")]
            { let _ = std::process::Command::new("explorer.exe").arg(&dir).spawn(); }
            if let Some(w) = w_w.upgrade() {
                w.set_status_right(format!("Dossier cache ouvert : {}", dir.display()).into());
            }
        });
    }
    {
        let w_w = win.as_weak();
        let st = st_rc.clone();
        win.on_delete_cache_item(move |hash| {
            let _ = delete_cache_entry(hash.as_str());
            if let Some(w) = w_w.upgrade() {
                let mut s = st.borrow_mut();
                sync_separation_ui(&w, &mut s);
            }
        });
    }
    {
        let w_w = win.as_weak();
        let st = st_rc.clone();
        win.on_clear_cache(move || {
            let _ = clear_all_cache();
            if let Some(w) = w_w.upgrade() {
                let mut s = st.borrow_mut();
                sync_separation_ui(&w, &mut s);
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
                if let Some(ref e) = *eng.borrow() {
                    e.send(AudioCommand::SetLooper { playing: s.looper_playing, a_frac: s.looper_a, b_frac: s.looper_b, speed: s.looper_speed, semitones: s.looper_semi });
                }
            }
        });
    }
    {
        let w_w = win.as_weak();
        let st = st_rc.clone();
        let eng = engine.clone();
        win.on_looper_nudge(move |which, sec| {
            if let Some(w) = w_w.upgrade() {
                let mut sg = st.borrow_mut();
                let s = &mut *sg;
                let df = sec / s.looper_dur_s.max(0.5);
                match which {
                    0 => s.looper_a = (s.looper_a + df).clamp(0.0, (s.looper_b - 0.04).max(0.0)),
                    1 => s.looper_b = (s.looper_b + df).clamp((s.looper_a + 0.04).min(1.0), 1.0),
                    _ => { s.looper_a = 0.0; s.looper_b = 1.0; }
                }
                w.set_loop_a(s.looper_a);
                w.set_loop_b(s.looper_b);
                w.set_loop_range_text(format!("Boucle : {} – {}", fmt_time_tenth(s.looper_a * s.looper_dur_s), fmt_time_tenth(s.looper_b * s.looper_dur_s)).into());
                render_ab_looper(&mut s.s_looper, &s.looper_env, s.looper_a, s.looper_b, s.looper_a);
                w.set_looper_canvas(s.s_looper.to_image());
                if let Some(ref e) = *eng.borrow() {
                    e.send(AudioCommand::SetLooper { playing: s.looper_playing, a_frac: s.looper_a, b_frac: s.looper_b, speed: s.looper_speed, semitones: s.looper_semi });
                }
            }
        });
    }
    {
        let w_w = win.as_weak();
        let st = st_rc.clone();
        let eng = engine.clone();
        win.on_looper_bookmark(move |idx| {
            let (a, b) = match idx {
                0 => (0.0, 0.25),
                1 => (0.25, 0.52),
                2 => (0.50, 0.78),
                _ => (0.72, 1.0),
            };
            if let Some(w) = w_w.upgrade() {
                let mut sg = st.borrow_mut();
                let s = &mut *sg;
                s.looper_a = a;
                s.looper_b = b;
                w.set_loop_a(a);
                w.set_loop_b(b);
                w.set_loop_range_text(format!("Boucle : {} – {}", fmt_time_tenth(a * s.looper_dur_s), fmt_time_tenth(b * s.looper_dur_s)).into());
                render_ab_looper(&mut s.s_looper, &s.looper_env, a, b, a);
                w.set_looper_canvas(s.s_looper.to_image());
                if let Some(ref e) = *eng.borrow() {
                    e.send(AudioCommand::SetLooper { playing: s.looper_playing, a_frac: a, b_frac: b, speed: s.looper_speed, semitones: s.looper_semi });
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
                if let Some(ref e) = *eng.borrow() {
                    e.send(AudioCommand::SetLooper { playing: s.looper_playing, a_frac: s.looper_a, b_frac: s.looper_b, speed: s.looper_speed, semitones: s.looper_semi });
                }
            }
        });
    }
    {
        let w_w = win.as_weak();
        let st = st_rc.clone();
        win.on_set_tuner_a4(move |hz| {
            if let Some(w) = w_w.upgrade() {
                let mut s = st.borrow_mut();
                s.tuner_a4_hz = hz.clamp(415.0, 466.0);
                w.set_tuner_a4_hz(s.tuner_a4_hz);
                sync_tuner_strings_ui(&w, &s);
            }
        });
    }
    {
        let w_w = win.as_weak();
        let st = st_rc.clone();
        win.on_select_tuner_tuning(move |idx| {
            if let Some(w) = w_w.upgrade() {
                let mut s = st.borrow_mut();
                s.tuner_tuning = idx;
                s.tuner_active_string = if idx >= 0 { Some(0) } else { None };
                w.set_tuner_tuning(idx);
                sync_tuner_strings_ui(&w, &s);
            }
        });
    }
    {
        let w_w = win.as_weak();
        let st = st_rc.clone();
        win.on_cycle_tuner_tuning(move |delta| {
            if let Some(w) = w_w.upgrade() {
                let mut s = st.borrow_mut();
                let n = INSTRUMENT_TUNINGS.len() as i32;
                let cur = if s.tuner_tuning < 0 { 0 } else { s.tuner_tuning };
                s.tuner_tuning = (cur + delta).rem_euclid(n);
                s.tuner_active_string = Some(0);
                w.set_tuner_tuning(s.tuner_tuning);
                sync_tuner_strings_ui(&w, &s);
            }
        });
    }
    {
        let w_w = win.as_weak();
        let st = st_rc.clone();
        win.on_select_tuner_transp(move |idx| {
            if let Some(w) = w_w.upgrade() {
                let ti = (idx.max(0) as usize) % TRANSP_SEMITONES.len();
                st.borrow_mut().tuner_transp_idx = ti;
                w.set_tuner_transp_idx(ti as i32);
            }
        });
    }
    {
        let w_w = win.as_weak();
        let st = st_rc.clone();
        let eng = engine.clone();
        win.on_audition_string(move |idx, hz| {
            if let Some(w) = w_w.upgrade() {
                let mut s = st.borrow_mut();
                s.tuner_active_string = Some(idx.max(0) as usize);
                sync_tuner_strings_ui(&w, &s);
            }
            if let Some(ref e) = *eng.borrow() {
                e.send(AudioCommand::TriggerChord([hz, 0.0, 0.0, 0.0, 0.0, 0.0], 1));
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
                send_metro_cmd(&eng.borrow(), &s);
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
                    if now.duration_since(*last) > Duration::from_secs(2) { s.tap_times.clear(); }
                }
                s.tap_times.push_back(now);
                while s.tap_times.len() > 6 { s.tap_times.pop_front(); }
                if s.tap_times.len() >= 2 {
                    let span = now.duration_since(*s.tap_times.front().unwrap()).as_secs_f32();
                    let bpm = (60.0 / (span / (s.tap_times.len() - 1) as f32).max(0.20)).round().clamp(20.0, 300.0);
                    s.metro_bpm = bpm;
                    w.set_metro_bpm(bpm);
                    w.set_metro_marking(tempo_marking_fr(bpm).into());
                    send_metro_cmd(&eng.borrow(), &s);
                }
            }
        });
    }
    {
        let w_w = win.as_weak();
        let st = st_rc.clone();
        let eng = engine.clone();
        win.on_change_metro_bpm(move |bpm| {
            let mut s = st.borrow_mut();
            s.metro_bpm = bpm.clamp(20.0, 300.0);
            if let Some(w) = w_w.upgrade() { w.set_metro_marking(tempo_marking_fr(s.metro_bpm).into()); }
            send_metro_cmd(&eng.borrow(), &s);
        });
    }
    {
        let w_w = win.as_weak();
        let st = st_rc.clone();
        let eng = engine.clone();
        win.on_set_metro_meter(move |num, denom| {
            if let Some(w) = w_w.upgrade() {
                let mut s = st.borrow_mut();
                s.metro_num = num.clamp(1, 16) as u8;
                s.metro_denom = match denom { 2 | 4 | 8 | 16 => denom as u8, _ => 4 };
                s.metro_accents = MetronomeEngine::default_accents_meter(s.metro_num, s.metro_denom);
                sync_metro_pads_ui(&w, &s);
                send_metro_cmd(&eng.borrow(), &s);
            }
        });
    }
    {
        let w_w = win.as_weak();
        let st = st_rc.clone();
        let eng = engine.clone();
        win.on_select_metro_timbre(move |t| {
            if let Some(w) = w_w.upgrade() {
                let mut s = st.borrow_mut();
                s.metro_timbre = t.clamp(0, 4) as u8;
                w.set_metro_timbre(s.metro_timbre as i32);
                send_metro_cmd(&eng.borrow(), &s);
            }
        });
    }
    {
        let w_w = win.as_weak();
        let st = st_rc.clone();
        let eng = engine.clone();
        win.on_change_metro_swing(move |sw| {
            if let Some(w) = w_w.upgrade() {
                let mut s = st.borrow_mut();
                s.metro_swing = sw.clamp(50.0, 75.0);
                w.set_metro_swing(s.metro_swing);
                send_metro_cmd(&eng.borrow(), &s);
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
                send_metro_cmd(&eng.borrow(), &s);
            }
        });
    }
    {
        let w_w = win.as_weak();
        let st = st_rc.clone();
        let eng = engine.clone();
        win.on_cycle_beat_accent(move |idx| {
            let i = idx as usize;
            if i >= 16 { return; }
            if let Some(w) = w_w.upgrade() {
                let mut s = st.borrow_mut();
                s.metro_accents[i] = match s.metro_accents[i] { 3 => 0, 0 => 1, 1 => 2, _ => 3 };
                sync_metro_pads_ui(&w, &s);
                if let Some(ref e) = *eng.borrow() {
                    e.send(AudioCommand::SetMetronomeAccents(s.metro_accents));
                }
            }
        });
    }
    {
        let w_w = win.as_weak();
        let st = st_rc.clone();
        let eng = engine.clone();
        win.on_trainer_changed(move || {
            if let Some(w) = w_w.upgrade() {
                let mut s = st.borrow_mut();
                s.trainer_enabled = w.get_trainer_enabled();
                s.trainer_step = w.get_trainer_step() as f32;
                s.trainer_every = w.get_trainer_every().max(1) as u32;
                s.trainer_target = w.get_trainer_target() as f32;
                s.gap_mode = w.get_gap_mode();
                let (gp, gm) = match s.gap_mode { 1 => (3, 1), 2 => (2, 2), _ => (4, 0) };
                if let Some(ref e) = *eng.borrow() {
                    e.send(AudioCommand::SetMetronomeTrainer {
                        enabled: s.trainer_enabled,
                        step_bpm: s.trainer_step,
                        every_bars: s.trainer_every,
                        target_bpm: s.trainer_target,
                        gap_play_bars: gp,
                        gap_mute_bars: gm,
                    });
                }
            }
        });
    }
    {
        let w_w = win.as_weak();
        let st = st_rc.clone();
        let eng = engine.clone();
        win.on_import_looper_audio(move || {
            if let Some(path) = rfd::FileDialog::new().add_filter("Audio", &["wav", "mp3", "m4a", "flac", "ogg"]).pick_file() {
                if let Ok(decoded) = decode_audio_file(&path) {
                    let mut tmp = core_dsp::looper::ABLooper::new(decoded.sample_rate as f32);
                    tmp.load_stereo(decoded.left.clone(), decoded.right.clone(), decoded.sample_rate as f32);
                    let env = tmp.sample_envelope(200);
                    let dur = tmp.duration_s();
                    if let Some(ref e) = *eng.borrow() {
                        e.send(AudioCommand::LoadLooper { left: decoded.left, right: decoded.right, sample_rate: decoded.sample_rate });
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
                        w.set_loop_range_text(format!("Boucle : {} – {}", fmt_time_tenth(s.looper_a * dur), fmt_time_tenth(s.looper_b * dur)).into());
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
                if w.get_loop_place_mode() == 0 { s.looper_a = f.min((s.looper_b - 0.04).max(0.0)); } else { s.looper_b = f.max((s.looper_a + 0.04).min(1.0)); }
                w.set_loop_a(s.looper_a);
                w.set_loop_b(s.looper_b);
                w.set_loop_range_text(format!("Boucle : {} – {}", fmt_time_tenth(s.looper_a * s.looper_dur_s), fmt_time_tenth(s.looper_b * s.looper_dur_s)).into());
                render_ab_looper(&mut s.s_looper, &s.looper_env, s.looper_a, s.looper_b, s.looper_a);
                w.set_looper_canvas(s.s_looper.to_image());
                if let Some(ref e) = *eng.borrow() {
                    e.send(AudioCommand::SetLooper { playing: s.looper_playing, a_frac: s.looper_a, b_frac: s.looper_b, speed: s.looper_speed, semitones: s.looper_semi });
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
                    if let Some(ref e) = *eng.borrow() { e.send(AudioCommand::SetDrone { active: true, freq_hz: CIRCLE_OF_FIFTHS[s.cof_idx].drone_hz }); }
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
                        if let Some(ref e) = *eng.borrow() { e.send(AudioCommand::SetDrone { active: true, freq_hz: CIRCLE_OF_FIFTHS[s.cof_idx].drone_hz }); }
                    }
                }
            }
        });
    }
    {
        let w_w = win.as_weak();
        let st = st_rc.clone();
        win.on_toggle_cof_minor(move || {
            if let Some(w) = w_w.upgrade() {
                let mut s = st.borrow_mut();
                s.cof_minor_mode = !s.cof_minor_mode;
                w.set_cof_minor_mode(s.cof_minor_mode);
                sync_cof_ui(&w, &mut s);
            }
        });
    }
    {
        let w_w = win.as_weak();
        let st = st_rc.clone();
        win.on_toggle_cof_sevenths(move || {
            if let Some(w) = w_w.upgrade() {
                let mut s = st.borrow_mut();
                s.cof_sevenths = !s.cof_sevenths;
                w.set_cof_sevenths(s.cof_sevenths);
                sync_cof_ui(&w, &mut s);
            }
        });
    }
    {
        let w_w = win.as_weak();
        let st = st_rc.clone();
        win.on_change_prog_page(move |delta| {
            if let Some(w) = w_w.upgrade() {
                let mut s = st.borrow_mut();
                s.prog_page = (s.prog_page as i32 + delta).rem_euclid(2) as usize;
                w.set_prog_page(s.prog_page as i32);
                sync_cof_ui(&w, &mut s);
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
                if let Some(ref e) = *eng.borrow() {
                    e.send(AudioCommand::SetDrone { active: s.drone_active, freq_hz: CIRCLE_OF_FIFTHS[s.cof_idx].drone_hz });
                }
            }
        });
    }
    {
        let st = st_rc.clone();
        let eng = engine.clone();
        win.on_play_diatonic_chord(move |idx| {
            let (cof_idx, minor, sev) = { let s = st.borrow(); (s.cof_idx, s.cof_minor_mode, s.cof_sevenths) };
            let root_pc = if minor { (CIRCLE_OF_FIFTHS[cof_idx % 12].root_pc + 9) % 12 } else { CIRCLE_OF_FIFTHS[cof_idx % 12].root_pc };
            if let Some((_, _, fv)) = diatonic_chords_for_key_ext(root_pc, minor, sev).get(idx as usize) {
                if let Some(ref e) = *eng.borrow() {
                    let mut freqs = [0.0_f32; 6];
                    for (k, &f) in fv.iter().take(6).enumerate() { freqs[k] = f; }
                    e.send(AudioCommand::TriggerChord(freqs, fv.len().min(6)));
                }
            }
        });
    }
    {
        let w_w = win.as_weak();
        let st = st_rc.clone();
        let eng = engine.clone();
        win.on_play_progression(move |idx| {
            let root_pc = CIRCLE_OF_FIFTHS[st.borrow().cof_idx % 12].root_pc;
            let looping = w_w.upgrade().map(|w| w.get_seq_loop()).unwrap_or(false);
            if let Some(p) = progressions_for_key(root_pc).get(idx as usize) {
                let steps: Vec<([f32; 6], usize)> = p.chords.iter().map(|(_, fv)| {
                    let mut arr = [0.0_f32; 6];
                    for (k, &f) in fv.iter().take(6).enumerate() { arr[k] = f; }
                    (arr, fv.len().min(6))
                }).collect();
                if let Some(ref e) = *eng.borrow() {
                    e.send(AudioCommand::PlaySequence { steps, step_ms: 680, looping });
                }
            }
        });
    }
    {
        let eng = engine.clone();
        win.on_stop_sequence(move || {
            if let Some(ref e) = *eng.borrow() { e.send(AudioCommand::StopSequence); }
        });
    }
    {
        let st = st_rc.clone();
        let eng = engine.clone();
        win.on_play_cof_scale(move || {
            let (cof_idx, minor) = { let s = st.borrow(); (s.cof_idx, s.cof_minor_mode) };
            let root_pc = if minor { (CIRCLE_OF_FIFTHS[cof_idx % 12].root_pc + 9) % 12 } else { CIRCLE_OF_FIFTHS[cof_idx % 12].root_pc };
            let sc = scale_tones(root_pc, if minor { 1 } else { 0 });
            let steps: Vec<([f32; 6], usize)> = sc.freqs_hz.into_iter().map(|f| ([f, 0.0, 0.0, 0.0, 0.0, 0.0], 1)).collect();
            if let Some(ref e) = *eng.borrow() {
                e.send(AudioCommand::PlaySequence { steps, step_ms: 230, looping: false });
            }
        });
    }

    // === TROUSSE callbacks ===
    {
        let w_w = win.as_weak();
        let st = st_rc.clone();
        let eng = engine.clone();
        win.on_cycle_output_device(move || {
            if let Some(w) = w_w.upgrade() {
                let (out_name, in_name) = {
                    let mut s = st.borrow_mut();
                    if s.out_devices.is_empty() { return; }
                    s.out_dev_idx = (s.out_dev_idx + 1) % s.out_devices.len();
                    (Some(s.out_devices[s.out_dev_idx].name.clone()), s.in_devices.get(s.in_dev_idx).map(|d| d.name.clone()))
                };
                if let Ok(new_eng) = AudioEngineHandle::start_with_devices(out_name.as_deref(), in_name.as_deref()) {
                    let new_sr = new_eng.sample_rate();
                    new_eng.send(AudioCommand::SetMonitorLoopback(st.borrow().loopback));
                    let new_rc = Rc::new(new_eng);
                    *eng.borrow_mut() = Some(new_rc);
                    st.borrow_mut().sample_rate = new_sr;
                }
                sync_devices_ui(&w, &st.borrow(), &eng.borrow());
            }
        });
    }
    {
        let w_w = win.as_weak();
        let st = st_rc.clone();
        let eng = engine.clone();
        win.on_cycle_input_device(move || {
            if let Some(w) = w_w.upgrade() {
                let (out_name, in_name) = {
                    let mut s = st.borrow_mut();
                    if s.in_devices.is_empty() { return; }
                    s.in_dev_idx = (s.in_dev_idx + 1) % s.in_devices.len();
                    (s.out_devices.get(s.out_dev_idx).map(|d| d.name.clone()), Some(s.in_devices[s.in_dev_idx].name.clone()))
                };
                if let Ok(new_eng) = AudioEngineHandle::start_with_devices(out_name.as_deref(), in_name.as_deref()) {
                    new_eng.send(AudioCommand::SetMonitorLoopback(st.borrow().loopback));
                    let new_rc = Rc::new(new_eng);
                    *eng.borrow_mut() = Some(new_rc);
                }
                sync_devices_ui(&w, &st.borrow(), &eng.borrow());
            }
        });
    }
    {
        let w_w = win.as_weak();
        let st = st_rc.clone();
        win.on_set_rta_smooth(move |m| {
            if let Some(w) = w_w.upgrade() {
                let mut sg = st.borrow_mut();
                let s = &mut *sg;
                s.rta.set_smoothing(m.clamp(0, 2) as u8);
                s.rta.compute();
                w.set_rta_smooth(m);
                render_rta_with_snaps(&mut s.s_rta, s.rta.live_curve(), s.rta.peak_curve(), s.rta.snapshot(0), s.rta.snapshot(1), s.rta_cursor_hz);
                w.set_rta_img(s.s_rta.to_image());
            }
        });
    }
    {
        let w_w = win.as_weak();
        let st = st_rc.clone();
        win.on_save_rta_snapshot(move |slot| {
            if let Some(w) = w_w.upgrade() {
                let mut sg = st.borrow_mut();
                let s = &mut *sg;
                s.rta.save_snapshot(slot.max(0) as usize);
                w.set_rta_has_snap_a(s.rta.snapshot(0).is_some());
                w.set_rta_has_snap_b(s.rta.snapshot(1).is_some());
                render_rta_with_snaps(&mut s.s_rta, s.rta.live_curve(), s.rta.peak_curve(), s.rta.snapshot(0), s.rta.snapshot(1), s.rta_cursor_hz);
                w.set_rta_img(s.s_rta.to_image());
            }
        });
    }
    {
        let w_w = win.as_weak();
        let st = st_rc.clone();
        let eng = engine.clone();
        win.on_toggle_gen(move || {
            if let Some(w) = w_w.upgrade() {
                let mut s = st.borrow_mut();
                s.gen_active = !s.gen_active;
                w.set_gen_active(s.gen_active);
                send_gen_cmd(&eng.borrow(), &s);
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
                s.gen_route = w.get_gen_route();
                s.gen_freq_hz = norm_to_freq_log(w.get_gen_freq_norm());
                w.set_gen_freq_text(fmt_hz_spaced(s.gen_freq_hz).into());
                w.set_gen_freq_tonal(SignalKind::from_index(s.gen_kind).is_tonal());
                send_gen_cmd(&eng.borrow(), &s);
            }
        });
    }
    {
        let w_w = win.as_weak();
        let st = st_rc.clone();
        let eng = engine.clone();
        win.on_set_gen_freq_hz(move |hz| {
            if let Some(w) = w_w.upgrade() {
                let mut s = st.borrow_mut();
                if !SignalKind::from_index(s.gen_kind).is_tonal() { s.gen_kind = 5; w.set_gen_kind(5); }
                s.gen_freq_hz = hz.clamp(20.0, 16_000.0);
                w.set_gen_freq_norm(freq_to_norm_log(s.gen_freq_hz));
                w.set_gen_freq_text(fmt_hz_spaced(s.gen_freq_hz).into());
                w.set_gen_freq_tonal(true);
                send_gen_cmd(&eng.borrow(), &s);
            }
        });
    }
    {
        let w_w = win.as_weak();
        let st = st_rc.clone();
        win.on_export_gen_wav24(move || {
            let secs = w_w.upgrade().map(|w| w.get_gen_export_sec().clamp(1, 60) as usize).unwrap_or(5);
            if let Some(path) = rfd::FileDialog::new().set_file_name(&format!("tactus_signal_{secs}s.wav")).save_file() {
                let (kind, freq_hz, level_db, route, inv_r, sr_local) = {
                    let s = st.borrow();
                    (s.gen_kind, s.gen_freq_hz, s.gen_level_db, s.gen_route, s.phase_invert_r, s.sample_rate)
                };
                let n = sr_local as usize * secs;
                let mut gen = SignalGenerator::new(sr_local as f32);
                gen.configure(SignalKind::from_index(kind), freq_hz, level_db);
                gen.set_route(ChannelRoute::from_index(route));
                let mut lim = TruePeakMasterLimiter::new(sr_local as f32, LimiterMode::StudioExport, -1.0, 20.0, false);
                let mut out_l = Vec::with_capacity(n);
                let mut out_r = Vec::with_capacity(n);
                for _ in 0..n {
                    let (l, r0) = gen.next_stereo();
                    let r = if inv_r { -r0 } else { r0 };
                    let (ol, or) = lim.process_stereo(l, r);
                    out_l.push(ol);
                    out_r.push(or);
                }
                let ok = write_wav24_stereo(&path, &out_l, &out_r, sr_local).is_ok();
                if let Some(w) = w_w.upgrade() {
                    w.set_status_right(if ok { format!("Signal WAV24 ({secs} s) exporté.") } else { "Erreur export signal.".into() }.into());
                }
            }
        });
    }
    {
        let w_w = win.as_weak();
        let st = st_rc.clone();
        let eng = engine.clone();
        win.on_toggle_phase_invert(move || {
            if let Some(w) = w_w.upgrade() {
                let mut s = st.borrow_mut();
                s.phase_invert_r = !s.phase_invert_r;
                w.set_phase_invert_r(s.phase_invert_r);
                if let Some(ref e) = *eng.borrow() { e.send(AudioCommand::SetPhaseInvertRight(s.phase_invert_r)); }
            }
        });
    }
    {
        let w_w = win.as_weak();
        let st = st_rc.clone();
        let eng = engine.clone();
        win.on_toggle_mono_sum(move || {
            if let Some(w) = w_w.upgrade() {
                let mut s = st.borrow_mut();
                s.phase_mono_sum = !s.phase_mono_sum;
                w.set_phase_mono_sum(s.phase_mono_sum);
                if let Some(ref e) = *eng.borrow() { e.send(AudioCommand::SetMonoSum(s.phase_mono_sum)); }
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
                if let Some(ref e) = *eng.borrow() { e.send(AudioCommand::SetMonitorLoopback(s.loopback)); }
            }
        });
    }
    {
        let st = st_rc.clone();
        let w_w = win.as_weak();
        win.on_rta_cursor_norm_changed(move |norm| {
            if let Some(w) = w_w.upgrade() {
                let hz = norm_to_rta_hz(norm);
                let mut sg = st.borrow_mut();
                let s = &mut *sg;
                s.rta_cursor_hz = hz;
                w.set_rta_cursor_label(cursor_label_for_hz(hz).into());
                render_rta_with_snaps(&mut s.s_rta, s.rta.live_curve(), s.rta.peak_curve(), s.rta.snapshot(0), s.rta.snapshot(1), hz);
                w.set_rta_img(s.s_rta.to_image());
            }
        });
    }
    {
        let st = st_rc.clone();
        let w_w = win.as_weak();
        win.on_rta_clicked(move |norm_x| {
            let left_f = 42.0 / 730.0;
            let right_f = (730.0 - 16.0) / 730.0;
            let t = ((norm_x - left_f) / (right_f - left_f)).clamp(0.0, 1.0);
            let hz = norm_to_rta_hz(t);
            if let Some(w) = w_w.upgrade() {
                w.set_rta_cursor_norm(t);
                w.set_rta_cursor_label(cursor_label_for_hz(hz).into());
                let mut sg = st.borrow_mut();
                let s = &mut *sg;
                s.rta_cursor_hz = hz;
                render_rta_with_snaps(&mut s.s_rta, s.rta.live_curve(), s.rta.peak_curve(), s.rta.snapshot(0), s.rta.snapshot(1), hz);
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
                s.gen_kind = 7; // SignalKind::PolarityPulse
                s.gen_route = 0; // Force stereo L+R so phase inversion check is unambiguous
                s.gen_active = true;
                s.gen_level_db = -12.0;
                w.set_gen_kind(7);
                w.set_gen_route(0);
                w.set_gen_active(true);
                w.set_gen_level_db(-12.0);
                w.set_gen_freq_tonal(false);
                send_gen_cmd(&eng.borrow(), &s);
            }
        });
    }
    {
        let w_w = win.as_weak();
        win.on_recalc_field(move || {
            if let Some(w) = w_w.upgrade() { update_field_calcs(&w); }
        });
    }

    // === Main 30 FPS UI refresh timer (zero duplicate FFT frames via drain_analysis_frames) ===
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
        let sub = w.get_sub_tab();

        if let Some(ref eng) = *eng_tm.borrow() {
            // Detect automatic WASAPI hot-plug reconnect (headphone plug/unplug, BT switch)
            let hp_gen = eng.hotplug_generation();
            if hp_gen != s.last_hotplug_gen {
                s.last_hotplug_gen = hp_gen;
                let new_sr = eng.sample_rate();
                s.sample_rate = new_sr;
                s.out_devices = list_output_devices();
                s.in_devices = list_input_devices();
                s.out_dev_idx = s.out_devices.iter().position(|d| d.is_default).unwrap_or(0);
                s.in_dev_idx = s.in_devices.iter().position(|d| d.is_default).unwrap_or(0);
                let out_name = eng.output_device_name();
                w.set_status_left(format!("{out_name} · {} kHz · 24 bit", new_sr / 1000).into());
                w.set_status_right(format!("Audio basculé : {out_name}").into());
                sync_devices_ui(&w, s, &Some(eng.clone()));
            }
            let tel = eng.telemetry();
            let active_sr = eng.active_analysis_sample_rate().max(8_000) as f32;
            w.set_metro_beat(tel.current_beat as i32);
            w.set_seq_playing(tel.seq_playing);
            if s.metro_playing {
                w.set_metro_bar_text(
                    if tel.metro_gap_muted { format!("Mes. {} · SILENCE", tel.metro_bar) } else { format!("Mes. {}", tel.metro_bar) }.into(),
                );
                if (tel.metro_bpm_live - s.metro_bpm).abs() >= 0.5 && s.trainer_enabled {
                    s.metro_bpm = tel.metro_bpm_live;
                    w.set_metro_bpm(tel.metro_bpm_live);
                    w.set_metro_marking(tempo_marking_fr(tel.metro_bpm_live).into());
                }
            }
            if s.vocalise_playing && !tel.vocalise_active {
                s.vocalise_playing = false;
                w.set_vocalise_playing(false);
                w.set_vocalise_progress(0.0);
            } else if tel.vocalise_active {
                w.set_vocalise_progress(tel.vocalise_progress);
                let tm = (69.0 + 12.0 * (tel.vocalise_freq_hz / 440.0).log2()).round().clamp(24.0, 96.0) as u8;
                w.set_vocalise_target_note(midi_to_note_fr(tm).into());
            }

            let mut lbuf = std::mem::take(&mut s.analysis_l);
            let mut rbuf = std::mem::take(&mut s.analysis_r);
            let new_frames = eng.drain_analysis_frames(&mut lbuf, &mut rbuf, 4096);
            let recent_start = lbuf.len().saturating_sub(2048);
            let recent_l = &lbuf[recent_start..];
            let has_energy = recent_l.iter().any(|x| x.abs() > 0.005);
            let has_fresh_energy = new_frames > 0 && has_energy;

            if page == 0 {
                let target_midi = if tel.vocalise_active {
                    Some(69.0 + 12.0 * (tel.vocalise_freq_hz / 440.0).log2())
                } else {
                    None
                };
                if has_energy {
                    s.timbre_silent_ticks = 0;
                    s.yin.set_sample_rate(active_sr);
                    if let Some(pr) = s.yin.detect(&lbuf, 0.14) {
                        let mf = 69.0 + 12.0 * (pr.freq_hz / 440.0).log2();
                        s.last_detected_midi = pr.midi_note;
                        s.last_detected_hz = Some(pr.freq_hz);
                        s.pitch_history.push_back((mf, pr.cents_off.abs()));
                        while s.pitch_history.len() > 140 { s.pitch_history.pop_front(); }
                        w.set_voix_note(format!("{}{}", pr.note_name_fr, pr.octave).into());
                        w.set_voix_cents(format!("{} cents", fmt_comma(pr.cents_off, 0)).into());
                        w.set_voix_in_tune(pr.cents_off.abs() <= 12.0);
                        if sub != 2 {
                            let hist_v: Vec<(f32, f32)> = s.pitch_history.iter().copied().collect();
                            render_voice_pianoroll(&mut s.s_voix, &hist_v, target_midi);
                            w.set_voix_canvas(s.s_voix.to_image());
                            let vm = analyze_voice_history(&hist_v, 30.0);
                            w.set_vibrato_rate_text(format!("{} Hz", fmt_comma(vm.vibrato_rate_hz, 1)).into());
                            w.set_vibrato_depth_text(format!("±{} cents", fmt_comma(vm.vibrato_depth_cents, 0)).into());
                            w.set_voice_stability_text(format!("{} %", fmt_comma(vm.stability_pct, 0)).into());
                            w.set_voice_key_text(vm.detected_key_fr.into());
                        }
                        // Guided 3-step Tessiture Test hold accumulator (>= 18 frames ~ 0.6 s stable)
                        if s.tess_step == 1 || s.tess_step == 2 {
                            if (pr.midi_note as i32 - s.tess_candidate_midi as i32).abs() <= 1 {
                                s.tess_hold_frames = s.tess_hold_frames.saturating_add(1);
                            } else {
                                s.tess_candidate_midi = pr.midi_note;
                                s.tess_hold_frames = 1;
                            }
                            let frac = (s.tess_hold_frames as f32 / 18.0).min(1.0);
                            w.set_tess_hold_frac(frac);
                            if s.tess_hold_frames >= 18 {
                                if s.tess_step == 1 {
                                    s.tess_cand_low = s.tess_candidate_midi.clamp(36, 72);
                                    s.tess_step = 2;
                                    s.tess_hold_frames = 0;
                                    w.set_tess_step(2);
                                    w.set_tess_hold_frac(0.0);
                                    w.set_tess_step_msg(format!("Grave validé ({}) ! Étape 2/2 : tiens ta note la plus AIGUË…", midi_to_note_fr(s.tess_cand_low)).into());
                                } else {
                                    s.tess_cand_high = s.tess_candidate_midi.clamp(48, 84);
                                    s.tess_low_midi = s.tess_cand_low.min(s.tess_cand_high.saturating_sub(4));
                                    s.tess_high_midi = s.tess_cand_high.max(s.tess_low_midi + 4);
                                    s.tess_step = 3;
                                    s.tess_hold_frames = 0;
                                    w.set_tess_step(3);
                                    w.set_tess_hold_frac(1.0);
                                    sync_tessiture_ui(&w, s);
                                    w.set_tess_step_msg(format!("Test terminé : {} – {}. Sauvegarde ton profil ci-dessous.", midi_to_note_fr(s.tess_low_midi), midi_to_note_fr(s.tess_high_midi)).into());
                                }
                            }
                        }
                    }
                    if sub == 2 {
                        let tm = analyze_voice_timbre(recent_l, active_sr);
                        w.set_timbre_centroid_text(format!("{} Hz", fmt_comma(tm.spectral_centroid_hz, 0)).into());
                        w.set_timbre_hnr_text(format!("{} dB", fmt_comma(tm.hnr_db, 1)).into());
                        w.set_timbre_presence_text(format!("{}{} dB", if tm.presence_db >= 0.0 { "+" } else { "" }, fmt_comma(tm.presence_db, 1)).into());
                        w.set_timbre_rms_text(format!("{} dBFS", fmt_comma(tm.rms_dbfs, 1)).into());
                        render_vocal_spectrum(&mut s.s_voix_spec, &tm.vocal_bins, s.last_detected_hz);
                        w.set_voix_spec_img(s.s_voix_spec.to_image());
                    }
                } else if sub == 2 {
                    s.timbre_silent_ticks = s.timbre_silent_ticks.saturating_add(1);
                    if s.timbre_silent_ticks >= 12 {
                        w.set_timbre_rms_text("−∞ dBFS".into());
                    }
                }
            } else if page == 1 && tel.stems_playing {
                s.last_sep_pos = tel.stems_pos_frac;
                let n_chords = s.sep_report.chords.len().max(1);
                let cur_bar = ((s.last_sep_pos * n_chords as f32) as usize).min(n_chords - 1);
                if cur_bar != s.sep_selected_bar {
                    s.sep_selected_bar = cur_bar;
                    s.sep_bar_page = cur_bar / 8;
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
                    w.set_sep_time(format!("{} / {}", fmt_time(s.last_sep_pos * s.sep_report.duration_s), fmt_time(s.sep_report.duration_s)).into());
                }
            } else if page == 2 {
                if tel.looper_playing && sub == 0 {
                    render_ab_looper(&mut s.s_looper, &s.looper_env, s.looper_a, s.looper_b, tel.looper_pos_frac);
                    w.set_looper_canvas(s.s_looper.to_image());
                }
                if has_energy && (sub == 0 || sub == 1) {
                    s.yin.set_sample_rate(active_sr);
                    if let Some(pr) = s.yin.detect_with_ref(&lbuf, 0.10, s.tuner_a4_hz) {
                        if pr.confidence >= 0.85 {
                            let disp_midi = (pr.midi_note as i32 - TRANSP_SEMITONES[s.tuner_transp_idx]).clamp(12, 108) as u8;
                            w.set_tuner_note(midi_to_note_fr(disp_midi).into());
                            w.set_tuner_freq(format!("{} Hz", fmt_comma(pr.freq_hz, 1)).into());
                            w.set_tuner_cents(format!("{} cents", fmt_comma(pr.cents_off, 0)).into());
                            if s.tuner_tuning >= 0 {
                                let (lbl, thz, tc) = nearest_string_deviation(pr.freq_hz, s.tuner_tuning as usize, s.tuner_a4_hz);
                                let in_tune = tc.abs() <= 6.0;
                                w.set_tuner_in_tune(in_tune);
                                render_tuner_arc(&mut s.s_tuner, tc, true);
                                let dir = if in_tune { "Juste" } else if tc < 0.0 { "Monter ↑" } else { "Descendre ↓" };
                                w.set_tuner_guide_text(format!("Cible : {lbl} ({} Hz) · {dir} ({} c)", fmt_comma(thz, 1), fmt_comma(tc, 0)).into());
                                if let Some(sidx) = INSTRUMENT_TUNINGS[s.tuner_tuning as usize % INSTRUMENT_TUNINGS.len()].strings.iter().position(|&(sl, _)| sl == lbl) {
                                    if s.tuner_active_string != Some(sidx) {
                                        s.tuner_active_string = Some(sidx);
                                        sync_tuner_strings_ui(&w, s);
                                    }
                                }
                            } else {
                                w.set_tuner_in_tune(pr.cents_off.abs() <= 8.0);
                                render_tuner_arc(&mut s.s_tuner, pr.cents_off, true);
                                w.set_tuner_guide_text(format!("Note : {} ({} Hz)", midi_to_note_fr(disp_midi), fmt_comma(pr.freq_hz, 1)).into());
                            }
                            w.set_tuner_img(s.s_tuner.to_image());
                        }
                    }
                }
            } else if page == 3 && sub != 3 {
                if has_fresh_energy {
                    let take_n = new_frames.min(2048).min(lbuf.len());
                    let l_slice = &lbuf[lbuf.len() - take_n..];
                    let r_slice = &rbuf[rbuf.len() - take_n..];
                    s.rta.set_sample_rate(active_sr);
                    s.rta.push_samples(l_slice);
                    s.rta.compute();
                    let (dhz, ddb) = s.rta.dominant_freq_hz();
                    w.set_rta_dom_text(format!("Pic : {} ({} dB)", fmt_hz_spaced(dhz), fmt_comma(ddb, 1)).into());
                    let fb = s.rta.detect_feedback_peaks();
                    w.set_rta_feedback_text(if fb.is_empty() {
                        "Larsen : aucun pic critique".into()
                    } else {
                        let list = fb.iter().map(|(f, _)| fmt_hz_spaced(*f)).collect::<Vec<_>>().join(" · ");
                        format!("Larsen détecté : {list}")
                    }.into());
                    s.loudness.set_sample_rate(active_sr);
                    let snap = s.loudness.process_block(l_slice, r_slice);
                    let chz = s.rta_cursor_hz;
                    render_rta_with_snaps(&mut s.s_rta, s.rta.live_curve(), s.rta.peak_curve(), s.rta.snapshot(0), s.rta.snapshot(1), chz);
                    w.set_rta_img(s.s_rta.to_image());
                    render_true_peak_meters(&mut s.s_meters, snap.peak_l_db, snap.peak_r_db, snap.true_peak_l_dbtp, snap.true_peak_r_dbtp);
                    w.set_meters_img(s.s_meters.to_image());
                    w.set_tp_max_text(fmt_comma(snap.true_peak_max_dbtp, 1).into());
                    w.set_lufs_m_text(fmt_comma(snap.lufs_m, 1).into());
                    w.set_lufs_s_text(fmt_comma(snap.lufs_s, 1).into());
                    w.set_lufs_i_text(fmt_comma(snap.lufs_i, 1).into());
                    w.set_lra_text(format!("{} LU", fmt_comma(snap.lra_lu, 1)).into());
                    if sub == 2 {
                        let (corr, bal) = stereo_phase_correlation(l_slice, r_slice);
                        render_phase_correlator(&mut s.s_phase, corr, bal);
                        w.set_phase_img(s.s_phase.to_image());
                        render_goniometer(&mut s.s_gonio, l_slice, r_slice);
                        w.set_gonio_img(s.s_gonio.to_image());
                        w.set_phase_corr_text(format!("{}{}", if corr >= 0.0 { "+" } else { "" }, fmt_comma(corr, 2)).into());
                        w.set_phase_bal_text(if bal.abs() < 0.04 { "Centre (0,00)".into() } else { format!("{} {}", if bal > 0.0 { "R" } else { "L" }, fmt_comma(bal.abs(), 2)).into() });
                        let pol_lbl = match detect_impulse_polarity(r_slice) {
                            1 => "Polarité : + Positive",
                            -1 => "Polarité : − Inversée (Ø)",
                            _ => "Polarité : aucune impulsion",
                        };
                        w.set_phase_polarity_text(pol_lbl.into());
                    }
                } else {
                    s.rta.decay_live(1.4);
                    let snap = s.loudness.decay_bars(1.4);
                    render_rta_with_snaps(&mut s.s_rta, s.rta.live_curve(), s.rta.peak_curve(), s.rta.snapshot(0), s.rta.snapshot(1), s.rta_cursor_hz);
                    w.set_rta_img(s.s_rta.to_image());
                    render_true_peak_meters(&mut s.s_meters, snap.peak_l_db, snap.peak_r_db, snap.true_peak_l_dbtp, snap.true_peak_r_dbtp);
                    w.set_meters_img(s.s_meters.to_image());
                }
            }

            s.analysis_l = lbuf;
            s.analysis_r = rbuf;
        }

        if s.tick % 60 == 0 {
            let m = current_process_memory_mb();
            w.set_ram_footer(format!("{:.0} Mo · hors ligne", m.working_set_mb).into());
        }
    });

    win.run()
}
