#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod selftest;

use std::cell::RefCell;
use std::collections::VecDeque;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::{Duration, Instant};

use core_audio::{decode_audio_file, write_wav24_stereo, AudioCommand, AudioEngineHandle, StemBuffers};
use core_dsp::{
    acoustics::{
        adat_capacity, dbu_to_dbv, dbu_to_vrms, delay_from_distance_temp, room_axial_modes,
        speaker_current_amps, speaker_headroom,
    },
    analysis::{
        analyze_voice_history, analyze_voice_timbre, classify_tessiture_from_midi, midi_to_note_fr,
        stereo_phase_correlation, YinPitchDetector,
    },
    dynamics::{LimiterMode, TruePeakMasterLimiter},
    fft::RtaAnalyzer,
    generator::{
        tempo_marking_fr, ChannelRoute, MetronomeEngine, SignalGenerator, SignalKind, Subdivision,
        TimeSignature,
    },
    lin_to_db,
    loudness::LoudnessMeter,
    separation::{
        export_midi, export_musicxml, fnv1a_hash, lookup_voicing, separate_stems_dsp,
        synthesize_demo_guitar_loop, synthesize_demo_song, transpose_chord_symbol, ChordMeasure,
        SeparatedStems, SeparationReport, CIRCLE_OF_FIFTHS,
    },
    theory::{
        chord_qualities, chord_tones, diatonic_chords_for_key, nearest_string_deviation,
        progressions_for_key, root_names, scale_kinds, scale_tones, INSTRUMENT_TUNINGS,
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

const A4_PRESETS: [f32; 4] = [432.0, 440.0, 442.0, 444.0];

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

    // Pre-allocated pixel surfaces (0 alloc per frame)
    s_voix: Surface,
    s_voix_piano: Surface,
    s_stems: Surface,
    s_guitar: Surface,
    s_sep_piano: Surface,
    s_dict_guitar: Surface,
    s_dict_piano: Surface,
    s_looper: Surface,
    s_tuner: Surface,
    s_cof: Surface,
    s_rta: Surface,
    s_meters: Surface,
    s_phase: Surface,

    // Family 0: Voix
    tess_low_midi: u8,
    tess_high_midi: u8,
    vocalise_playing: bool,
    vocalise_tempo: f32,
    vocalise_shift: i32,
    vocalise_loop: bool,
    audition_midi: u8,
    adapt_song_key: usize,

    // Family 1: Séparation & Dictionnaire
    sep_source_path: Option<PathBuf>,
    sep_report: SeparationReport,
    sep_playing: bool,
    sep_loop: bool,
    sep_selected_bar: usize,
    sep_transpose: i32,
    lead_capo: i32,
    stem_gains: [f32; 4],
    stem_solos: [bool; 4],
    stem_mutes: [bool; 4],
    last_sep_pos: f32,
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
    tuner_tuning: i32, // -1=Chromatique, 0..5
    tuner_active_string: Option<usize>,
    metro_playing: bool,
    metro_bpm: f32,
    metro_sig: i32,
    metro_subdiv: i32,
    metro_accents: [u8; 8],
    trainer_enabled: bool,
    trainer_step: f32,
    trainer_every: u32,
    trainer_target: f32,
    gap_mode: i32,
    tap_times: VecDeque<Instant>,
    cof_idx: usize,
    drone_active: bool,

    // Family 3: Trousse
    gen_active: bool,
    gen_kind: i32,
    gen_level_db: f32,
    gen_freq_hz: f32,
    gen_route: i32,
    phase_invert_r: bool,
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
    20.0 * (800.0_f32).powf(norm.clamp(0.0, 1.0)) // 20 Hz .. 16 000 Hz
}

fn freq_to_norm_log(hz: f32) -> f32 {
    (hz.clamp(20.0, 16_000.0) / 20.0).ln() / (800.0_f32).ln()
}

fn accent_label(level: u8) -> &'static str {
    match level {
        3 => "Fort",
        2 => "Moyen",
        1 => "Normal",
        _ => "Muet",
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
    let active_cm = src.get(st.sep_selected_bar).cloned().unwrap_or(ChordMeasure {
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

fn sync_tessiture_ui(win: &OutilsWindow, st: &AppState) {
    let (fach, comf_lo, comf_hi) = classify_tessiture_from_midi(st.tess_low_midi, st.tess_high_midi);
    let span = st.tess_high_midi.saturating_sub(st.tess_low_midi) as i32;
    let oct = span / 12;
    let rem = span % 12;
    win.set_voix_range_low(midi_to_note_fr(st.tess_low_midi).into());
    win.set_voix_range_high(midi_to_note_fr(st.tess_high_midi).into());
    win.set_voix_range_name(fach.into());
    win.set_voix_range_comfort(
        format!("Confort : {} – {}", midi_to_note_fr(comf_lo), midi_to_note_fr(comf_hi)).into(),
    );
    win.set_voix_span_text(format!("{span} st ({oct} oct. {rem} st)").into());
    let start_f = ((st.tess_low_midi as f32 - 36.0) / 48.0).clamp(0.0, 0.85);
    let width_f = ((span as f32) / 48.0).clamp(0.12, 1.0 - start_f);
    win.set_voix_range_start_frac(start_f);
    win.set_voix_range_width_frac(width_f);
    sync_adapt_ui(win, st);
}

fn sync_adapt_ui(win: &OutilsWindow, st: &AppState) {
    let names = root_names();
    let mid_midi = (st.tess_low_midi as f32 + st.tess_high_midi as f32) * 0.5;
    let voice_pc = (mid_midi.round() as i32).rem_euclid(12);
    let song_pc = st.adapt_song_key as i32;
    let mut diff = voice_pc - song_pc;
    if diff > 6 {
        diff -= 12;
    } else if diff < -6 {
        diff += 12;
    }
    let target_pc = (song_pc + diff).rem_euclid(12) as usize;
    let capo = ((-diff).rem_euclid(12)).min(7);
    let sign = if diff >= 0 { "+" } else { "" };
    win.set_adapt_result_text(
        format!(
            "Transp. : {sign}{diff} st · Capo {capo} · Cible : {} majeur",
            names[target_pc]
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

    // Lead sheet rows with Capo transposition
    let lead: Vec<LeadSheetRow> = st
        .sep_report
        .chords
        .iter()
        .take(8)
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

fn sync_dictionary_ui(win: &OutilsWindow, st: &mut AppState) {
    let mode = win.get_dict_mode();
    let root = (win.get_dict_root().max(0) as usize) % 12;
    let intl_roots = ["C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B"];
    if mode == 0 {
        let q_idx = (win.get_dict_quality().max(0) as usize) % chord_qualities().len();
        let res = chord_tones(root, q_idx);
        let q_suffix = match q_idx {
            1 => "m",
            2 => "maj7",
            3 => "m7",
            4 => "7",
            5 => "sus2",
            6 => "sus4",
            7 => "dim",
            8 => "add9",
            9 => "aug",
            10 => "6",
            11 => "m7b5",
            _ => "",
        };
        let sym = format!("{}{q_suffix}", intl_roots[root]);
        let v = lookup_voicing(&sym, "");
        let freqs_str = res
            .freqs_hz
            .iter()
            .map(|f| fmt_comma(*f, 1))
            .collect::<Vec<_>>()
            .join(" · ");
        win.set_dict_title(res.title.into());
        win.set_dict_intervals(res.intervals.into());
        win.set_dict_notes_fr(res.notes_fr.join(" · ").into());
        win.set_dict_notes_intl(res.notes_intl.join(" · ").into());
        win.set_dict_freqs(format!("{freqs_str} Hz").into());
        win.set_dict_guitar_label(format!("Guitare · {}", v.guitar.label).into());
        let midi_keys: Vec<u8> = res
            .freqs_hz
            .iter()
            .map(|f| (69.0 + 12.0 * (f / 440.0).log2()).round() as u8)
            .map(|m| if m > 71 { m - 12 } else { m })
            .collect();
        render_guitar_chord(&mut st.s_dict_guitar, &v.guitar);
        win.set_dict_guitar_img(st.s_dict_guitar.to_image());
        render_piano_keyboard(&mut st.s_dict_piano, &midi_keys);
        win.set_dict_piano_img(st.s_dict_piano.to_image());
        st.dict_freqs_hz = res.freqs_hz;
    } else {
        let s_idx = (win.get_dict_scale().max(0) as usize) % scale_kinds().len();
        let res = scale_tones(root, s_idx);
        let (_, semis) = scale_kinds()[s_idx];
        let iv_str = semis
            .iter()
            .map(|s| s.to_string())
            .collect::<Vec<_>>()
            .join(" - ");
        let freqs_str = res
            .freqs_hz
            .iter()
            .map(|f| format!("{:.0}", f))
            .collect::<Vec<_>>()
            .join(" · ");
        win.set_dict_title(res.title.into());
        win.set_dict_intervals(format!("Demi-tons : {iv_str}").into());
        win.set_dict_notes_fr(res.notes_fr.join(" · ").into());
        win.set_dict_notes_intl(res.notes_intl.join(" · ").into());
        win.set_dict_freqs(format!("{freqs_str} Hz").into());
        win.set_dict_guitar_label("Accord tonique".into());
        let v = lookup_voicing(intl_roots[root], "I");
        render_guitar_chord(&mut st.s_dict_guitar, &v.guitar);
        win.set_dict_guitar_img(st.s_dict_guitar.to_image());
        let midi_keys: Vec<u8> = semis
            .iter()
            .map(|&s| {
                let mut m = 48 + root as i32 + s;
                if m > 71 {
                    m -= 12;
                }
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
        win.set_tuner_strings(ModelRc::default());
        return;
    }
    let idx = (st.tuner_tuning as usize) % INSTRUMENT_TUNINGS.len();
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
    let n = TimeSignature::from_index(st.metro_sig).beats_per_bar();
    let pads: Vec<BeatPadData> = (0..n)
        .map(|i| BeatPadData {
            label: accent_label(st.metro_accents[i]).into(),
            level: st.metro_accents[i] as i32,
        })
        .collect();
    win.set_beat_pads(ModelRc::from(Rc::new(VecModel::from(pads))));
    win.set_metro_marking(tempo_marking_fr(st.metro_bpm).into());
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

    let dc: Vec<DiatonicChordData> = diatonic_chords_for_key(ck.root_pc)
        .into_iter()
        .enumerate()
        .map(|(idx, (num, sym, _))| DiatonicChordData {
            numeral: num.into(),
            symbol: sym.into(),
            idx: idx as i32,
        })
        .collect();
    win.set_diatonic_chords(ModelRc::from(Rc::new(VecModel::from(dc))));

    let progs: Vec<ProgRowData> = progressions_for_key(ck.root_pc)
        .into_iter()
        .enumerate()
        .map(|(idx, p)| {
            let txt = p
                .chords
                .iter()
                .map(|(s, _)| s.as_str())
                .collect::<Vec<_>>()
                .join("  →  ");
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

fn hint_for_page(page: i32) -> &'static str {
    match page {
        0 => "Capture ta note grave/aiguë ou lance une des 8 vocalises guidées.",
        1 => "Sépare 4 pistes, explore les accords 12×12 ou exporte MIDI / WAV24.",
        2 => "Règle la boucle A–B, accorde par instrument ou active le coach vitesse.",
        _ => "Surveille True Peak, génère un signal ou calcule une salle.",
    }
}

fn parse_num(s: &str, default: f32) -> f32 {
    s.replace(',', ".").trim().parse::<f32>().unwrap_or(default)
}

fn update_field_calcs(win: &OutilsWindow) {
    let dist_m = parse_num(&win.get_calc_dist_m(), 12.0);
    let temp_c = parse_num(&win.get_calc_temp_c(), 20.0);
    let dr = delay_from_distance_temp(dist_m, temp_c, 48_000);
    win.set_calc_delay_out(
        format!("{} ms · {} smp", fmt_comma(dr.delay_ms, 2), dr.delay_samples).into(),
    );
    win.set_calc_comb_out(
        format!("1er creux peigne : {} Hz", fmt_comma(dr.first_comb_null_hz, 1)).into(),
    );

    let rl = parse_num(&win.get_calc_room_l(), 12.0);
    let rw = parse_num(&win.get_calc_room_w(), 8.0);
    let rh = parse_num(&win.get_calc_room_h(), 4.0);
    let rm = room_axial_modes(rl, rw, rh);
    win.set_calc_room_vol(format!("{} m³", fmt_comma(rm.volume_m3, 0)).into());
    win.set_calc_room_modes(
        format!(
            "L {} · l {} · H {} Hz",
            fmt_comma(rm.length_mode1_hz, 1),
            fmt_comma(rm.width_mode1_hz, 1),
            fmt_comma(rm.height_mode1_hz, 1)
        )
        .into(),
    );
    win.set_calc_room_rt60(
        format!(
            "RT60 estimé : {} s · Fréq. Schroeder : {} Hz",
            fmt_comma(rm.rt60_est_s, 2),
            fmt_comma(rm.schroeder_hz, 0)
        )
        .into(),
    );

    let sr = win.get_calc_adat_sr().max(48_000) as u32;
    let fibers = win.get_calc_adat_fibers().clamp(1, 4) as u32;
    let ab = adat_capacity(sr, fibers);
    win.set_calc_adat_out(
        format!(
            "{} ch ({} fibre{} · {} kHz{})",
            ab.total_channels,
            fibers,
            if fibers > 1 { "s" } else { "" },
            sr / 1000,
            if ab.smux_active { " S/MUX" } else { "" }
        )
        .into(),
    );

    let watts = parse_num(&win.get_calc_watts(), 300.0);
    let ohms = parse_num(&win.get_calc_ohms(), 8.0).max(1.0);
    let sens = parse_num(&win.get_calc_sens(), 95.0);
    let sh = speaker_headroom(watts, ohms, sens, dist_m);
    let amps = speaker_current_amps(watts, ohms);
    win.set_calc_spl_out(format!("{} dB SPL", fmt_comma(sh.spl_at_1m, 1)).into());
    win.set_calc_spl_dist_out(format!("{} dB @ {} m", fmt_comma(sh.spl_at_distance, 1), fmt_comma(dist_m, 0)).into());
    win.set_calc_elec_out(format!("{} Vrms · {} A", fmt_comma(sh.voltage_rms, 1), fmt_comma(amps, 1)).into());

    let dbu = parse_num(&win.get_calc_dbu(), 4.0);
    let vrms = dbu_to_vrms(dbu);
    let dbv = dbu_to_dbv(dbu);
    win.set_calc_dbu_out(
        format!(
            "{} Vrms · {}{} dBV",
            fmt_comma(vrms, 2),
            if dbv >= 0.0 { "+" } else { "" },
            fmt_comma(dbv, 1)
        )
        .into(),
    );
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

    let engine: Option<Rc<AudioEngineHandle>> = AudioEngineHandle::start_default().ok().map(Rc::new);
    let sr = engine.as_ref().map(|e| e.sample_rate()).unwrap_or(48_000);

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
        last_detected_midi: 57,
        s_voix: Surface::new(780, 290),
        s_voix_piano: Surface::new(380, 106),
        s_stems: Surface::new(820, 280),
        s_guitar: Surface::new(126, 120),
        s_sep_piano: Surface::new(340, 106),
        s_dict_guitar: Surface::new(148, 142),
        s_dict_piano: Surface::new(360, 126),
        s_looper: Surface::new(680, 250),
        s_tuner: Surface::new(260, 112),
        s_cof: Surface::new(180, 180),
        s_rta: Surface::new(730, 290),
        s_meters: Surface::new(108, 260),
        s_phase: Surface::new(640, 148),
        tess_low_midi: 43,  // Sol2
        tess_high_midi: 65, // Fa4
        vocalise_playing: false,
        vocalise_tempo: 96.0,
        vocalise_shift: 0,
        vocalise_loop: false,
        audition_midi: 57,
        adapt_song_key: 2,
        sep_source_path: None,
        sep_report: demo_report,
        sep_playing: false,
        sep_loop: true,
        sep_selected_bar: 3,
        sep_transpose: 0,
        lead_capo: 0,
        stem_gains: [1.0, 0.76, 0.65, 0.50],
        stem_solos: [false; 4],
        stem_mutes: [false; 4],
        last_sep_pos: 0.415,
        dict_freqs_hz: Vec::new(),
        looper_env,
        looper_dur_s,
        looper_playing: false,
        looper_speed: 0.75,
        looper_semi: 0,
        looper_a: 0.25,
        looper_b: 0.72,
        tuner_a4_hz: 440.0,
        tuner_tuning: 0, // Guitare Standard
        tuner_active_string: Some(0),
        metro_playing: false,
        metro_bpm: 96.0,
        metro_sig: 3, // 6/8
        metro_subdiv: 1,
        metro_accents: MetronomeEngine::default_accents(TimeSignature::SixEight),
        trainer_enabled: false,
        trainer_step: 2.0,
        trainer_every: 4,
        trainer_target: 132.0,
        gap_mode: 0,
        tap_times: VecDeque::with_capacity(8),
        cof_idx: 2, // Ré majeur
        drone_active: false,
        gen_active: false,
        gen_kind: 0,
        gen_level_db: -20.0,
        gen_freq_hz: 1000.0,
        gen_route: 0,
        phase_invert_r: false,
        rta_cursor_hz: 250.0,
        loopback: true,
        dark,
        tick: 0,
    };

    state.rta.push_samples(&rta_seed_l);
    state.rta.compute();
    let (dom_hz, dom_db) = state.rta.dominant_freq_hz();
    state.loudness.process_block(&rta_seed_l[..4800], &rta_seed_r[..4800]);
    let init_timbre = analyze_voice_timbre(&rta_seed_l[..1024], sr as f32);

    let win = OutilsWindow::new()?;
    win.set_dark_mode(dark);
    win.set_active_page(start_page);
    win.set_sub_tab(start_subtab);
    win.set_show_onboarding(cfg.show_onboarding);
    win.set_hint_text(hint_for_page(start_page).into());
    win.set_gen_freq_norm(freq_to_norm_log(1000.0));
    win.set_gen_freq_text(fmt_hz_spaced(1000.0).into());
    win.set_rta_dom_text(format!("Pic : {} ({} dB)", fmt_hz_spaced(dom_hz), fmt_comma(dom_db, 1)).into());
    update_field_calcs(&win);
    sync_tessiture_ui(&win, &state);

    // Initial renders
    render_voice_pianoroll(&mut state.s_voix, &state.pitch_history.iter().copied().collect::<Vec<_>>(), None);
    win.set_voix_canvas(state.s_voix.to_image());
    render_piano_keyboard(&mut state.s_voix_piano, &[state.audition_midi]);
    win.set_voix_piano(state.s_voix_piano.to_image());
    sync_separation_ui(&win, &mut state);
    sync_dictionary_ui(&win, &mut state);
    sync_tuner_strings_ui(&win, &state);
    sync_metro_pads_ui(&win, &state);
    render_ab_looper(&mut state.s_looper, &state.looper_env, state.looper_a, state.looper_b, 0.46);
    win.set_looper_canvas(state.s_looper.to_image());
    win.set_loop_range_text(
        format!(
            "Boucle : {} – {}",
            fmt_time_tenth(state.looper_a * state.looper_dur_s),
            fmt_time_tenth(state.looper_b * state.looper_dur_s)
        )
        .into(),
    );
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
    win.set_timbre_centroid_text(format!("{} Hz", fmt_comma(init_timbre.spectral_centroid_hz, 0)).into());
    win.set_timbre_hnr_text(format!("{} dB", fmt_comma(init_timbre.hnr_db, 1)).into());
    win.set_timbre_presence_text(format!("{}{} dB", if init_timbre.presence_db >= 0.0 { "+" } else { "" }, fmt_comma(init_timbre.presence_db, 1)).into());
    win.set_timbre_rms_text(format!("{} dBFS", fmt_comma(init_timbre.rms_dbfs, 1)).into());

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

    // Navigation & global toggles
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
        let eng = engine.clone();
        win.on_toggle_vocalise(move || {
            if let Some(w) = w_w.upgrade() {
                let mut s = st.borrow_mut();
                s.vocalise_playing = !s.vocalise_playing;
                w.set_vocalise_playing(s.vocalise_playing);
                if let Some(ref e) = eng {
                    if s.vocalise_playing {
                        let (_, comf_lo, comf_hi) = classify_tessiture_from_midi(s.tess_low_midi, s.tess_high_midi);
                        let lo = (comf_lo as i32 + s.vocalise_shift).clamp(36, 72) as f32;
                        let hi = (comf_hi as i32 + s.vocalise_shift).clamp(48, 84) as f32;
                        e.send(AudioCommand::StartVocalise {
                            program: w.get_vocalise_idx() as usize,
                            low_midi: lo,
                            high_midi: hi,
                            tempo_bpm: s.vocalise_tempo,
                            looping: s.vocalise_loop,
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
                w.set_vocalise_idx((w.get_vocalise_idx() + 1) % 8);
            }
        });
    }
    {
        let w_w = win.as_weak();
        let st = st_rc.clone();
        win.on_vocalise_options_changed(move || {
            if let Some(w) = w_w.upgrade() {
                let mut s = st.borrow_mut();
                s.vocalise_tempo = w.get_vocalise_tempo();
                s.vocalise_shift = w.get_vocalise_shift();
                s.vocalise_loop = w.get_vocalise_loop();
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
                s.last_detected_midi = midi;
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
                        s.sep_source_path = Some(path);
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
                let r2 = export_musicxml(&s.sep_report.chords, &s.sep_report.title, s.sep_transpose, s.sep_report.bpm, &xml);
                if let Some(w) = w_w.upgrade() {
                    w.set_status_right(if r1.is_ok() && r2.is_ok() {
                        "Exporté : tactus_grille.mid + tactus_partition.musicxml"
                    } else {
                        "Erreur d'export MIDI / MusicXML"
                    }.into());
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
                let mut out = format!(
                    "{} — {} BPM · {} (Capo {})\n\n",
                    s.sep_report.title, s.sep_report.bpm, s.sep_report.key_name_fr, s.lead_capo
                );
                for c in &s.sep_report.chords {
                    let real = transpose_chord_symbol(&c.symbol, s.sep_transpose);
                    let capo = transpose_chord_symbol(&real, -s.lead_capo);
                    let v = lookup_voicing(&capo, &c.degree);
                    out.push_str(&format!(
                        "Mes. {:<2} | {:<6} | Capo: {:<6} | {:<4} | {:<13} | {}\n",
                        c.bar_index, real, capo, c.degree, v.guitar.label, v.notes_fr.join(" ")
                    ));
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
                        let mut l = 0.0;
                        let mut r = 0.0;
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
                let (src_opt, sr_local) = {
                    let s = st.borrow();
                    (s.sep_source_path.clone(), s.sample_rate)
                };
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
                if let Some(ref e) = eng {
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
                if let Some(ref e) = eng {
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
            if let Some(ref e) = eng {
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
            if let Some(ref e) = eng {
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
            if let Some(ref e) = eng {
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
        win.on_dict_changed(move || {
            if let Some(w) = w_w.upgrade() {
                let mut s = st.borrow_mut();
                sync_dictionary_ui(&w, &mut s);
            }
        });
    }
    {
        let st = st_rc.clone();
        let eng = engine.clone();
        win.on_play_dict_chord(move || {
            let freqs_vec = st.borrow().dict_freqs_hz.clone();
            if let Some(ref e) = eng {
                let mut freqs = [0.0_f32; 6];
                let n = freqs_vec.len().min(6);
                for (i, &f) in freqs_vec.iter().take(n).enumerate() {
                    freqs[i] = f;
                }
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
                s.last_sep_pos = f;
                s.sep_selected_bar = ((f * s.sep_report.chords.len().max(1) as f32) as usize).min(7);
                if let Some(ref e) = eng {
                    e.send(AudioCommand::SetStemsPlayback { playing: s.sep_playing, looping: s.sep_loop, seek_frac: Some(f) });
                }
                sync_separation_ui(&w, &mut s);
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
                if let Some(ref e) = eng {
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
                    0 => s.looper_a = (s.looper_a + df).clamp(0.0, (s.looper_b - 0.05).max(0.0)),
                    1 => s.looper_b = (s.looper_b + df).clamp((s.looper_a + 0.05).min(1.0), 1.0),
                    _ => { s.looper_a = 0.0; s.looper_b = 1.0; }
                }
                w.set_loop_a(s.looper_a);
                w.set_loop_b(s.looper_b);
                w.set_loop_range_text(format!("Boucle : {} – {}", fmt_time_tenth(s.looper_a * s.looper_dur_s), fmt_time_tenth(s.looper_b * s.looper_dur_s)).into());
                render_ab_looper(&mut s.s_looper, &s.looper_env, s.looper_a, s.looper_b, s.looper_a);
                w.set_looper_canvas(s.s_looper.to_image());
                if let Some(ref e) = eng {
                    e.send(AudioCommand::SetLooper { playing: s.looper_playing, a_frac: s.looper_a, b_frac: s.looper_b, speed: s.looper_speed, semitones: s.looper_semi });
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
                    e.send(AudioCommand::SetLooper { playing: s.looper_playing, a_frac: s.looper_a, b_frac: s.looper_b, speed: s.looper_speed, semitones: s.looper_semi });
                }
            }
        });
    }
    {
        let w_w = win.as_weak();
        let st = st_rc.clone();
        win.on_select_tuner_a4(move |idx| {
            if let Some(w) = w_w.upgrade() {
                let mut s = st.borrow_mut();
                let ci = (idx.max(0) as usize) % A4_PRESETS.len();
                s.tuner_a4_hz = A4_PRESETS[ci];
                w.set_tuner_a4_idx(ci as i32);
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
        let eng = engine.clone();
        win.on_audition_freq(move |hz| {
            if let Some(ref e) = eng {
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
                if let Some(ref e) = eng {
                    e.send(AudioCommand::SetMetronome { active: s.metro_playing, bpm: s.metro_bpm, sig: TimeSignature::from_index(s.metro_sig), subdiv: Subdivision::from_index(s.metro_subdiv) });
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
                    if now.duration_since(*last) > Duration::from_secs(2) { s.tap_times.clear(); }
                }
                s.tap_times.push_back(now);
                while s.tap_times.len() > 6 { s.tap_times.pop_front(); }
                if s.tap_times.len() >= 2 {
                    let span = now.duration_since(*s.tap_times.front().unwrap()).as_secs_f32();
                    let bpm = (60.0 / (span / (s.tap_times.len() - 1) as f32).max(0.25)).round().clamp(40.0, 220.0);
                    s.metro_bpm = bpm;
                    w.set_metro_bpm(bpm);
                    w.set_metro_marking(tempo_marking_fr(bpm).into());
                    if let Some(ref e) = eng {
                        e.send(AudioCommand::SetMetronome { active: s.metro_playing, bpm, sig: TimeSignature::from_index(s.metro_sig), subdiv: Subdivision::from_index(s.metro_subdiv) });
                    }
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
            s.metro_bpm = bpm;
            if let Some(w) = w_w.upgrade() {
                w.set_metro_marking(tempo_marking_fr(bpm).into());
            }
            if let Some(ref e) = eng {
                e.send(AudioCommand::SetMetronome { active: s.metro_playing, bpm, sig: TimeSignature::from_index(s.metro_sig), subdiv: Subdivision::from_index(s.metro_subdiv) });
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
                let ts = TimeSignature::from_index(sig);
                s.metro_accents = MetronomeEngine::default_accents(ts);
                w.set_metro_sig(sig);
                sync_metro_pads_ui(&w, &s);
                if let Some(ref e) = eng {
                    e.send(AudioCommand::SetMetronome { active: s.metro_playing, bpm: s.metro_bpm, sig: ts, subdiv: Subdivision::from_index(s.metro_subdiv) });
                    e.send(AudioCommand::SetMetronomeAccents(s.metro_accents));
                }
            }
        });
    }
    {
        let w_w = win.as_weak();
        let st = st_rc.clone();
        let eng = engine.clone();
        win.on_cycle_beat_accent(move |idx| {
            let i = idx as usize;
            if i >= 8 { return; }
            if let Some(w) = w_w.upgrade() {
                let mut s = st.borrow_mut();
                s.metro_accents[i] = match s.metro_accents[i] {
                    3 => 0,
                    0 => 1,
                    1 => 2,
                    _ => 3,
                };
                sync_metro_pads_ui(&w, &s);
                if let Some(ref e) = eng {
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
                let (gp, gm) = match s.gap_mode {
                    1 => (3, 1),
                    2 => (2, 2),
                    _ => (4, 0),
                };
                if let Some(ref e) = eng {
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
        win.on_select_metro_subdiv(move |sub| {
            if let Some(w) = w_w.upgrade() {
                let mut s = st.borrow_mut();
                s.metro_subdiv = sub;
                w.set_metro_subdiv(sub);
                if let Some(ref e) = eng {
                    e.send(AudioCommand::SetMetronome { active: s.metro_playing, bpm: s.metro_bpm, sig: TimeSignature::from_index(s.metro_sig), subdiv: Subdivision::from_index(sub) });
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
                        e.send(AudioCommand::SetDrone { active: true, freq_hz: CIRCLE_OF_FIFTHS[s.cof_idx].drone_hz });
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
            if let Some(path) = rfd::FileDialog::new().add_filter("Audio", &["wav", "mp3", "m4a", "flac", "ogg"]).pick_file() {
                if let Ok(decoded) = decode_audio_file(&path) {
                    let mut tmp = core_dsp::looper::ABLooper::new(decoded.sample_rate as f32);
                    tmp.load_stereo(decoded.left.clone(), decoded.right.clone(), decoded.sample_rate as f32);
                    let env = tmp.sample_envelope(200);
                    let dur = tmp.duration_s();
                    if let Some(ref e) = eng {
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
                if w.get_loop_place_mode() == 0 {
                    s.looper_a = f.min((s.looper_b - 0.05).max(0.0));
                } else {
                    s.looper_b = f.max((s.looper_a + 0.05).min(1.0));
                }
                w.set_loop_a(s.looper_a);
                w.set_loop_b(s.looper_b);
                w.set_loop_range_text(format!("Boucle : {} – {}", fmt_time_tenth(s.looper_a * s.looper_dur_s), fmt_time_tenth(s.looper_b * s.looper_dur_s)).into());
                render_ab_looper(&mut s.s_looper, &s.looper_env, s.looper_a, s.looper_b, s.looper_a);
                w.set_looper_canvas(s.s_looper.to_image());
                if let Some(ref e) = eng {
                    e.send(AudioCommand::SetLooper { playing: s.looper_playing, a_frac: s.looper_a, b_frac: s.looper_b, speed: s.looper_speed, semitones: s.looper_semi });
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
                            e.send(AudioCommand::SetDrone { active: true, freq_hz: CIRCLE_OF_FIFTHS[s.cof_idx].drone_hz });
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
                    e.send(AudioCommand::SetDrone { active: s.drone_active, freq_hz: CIRCLE_OF_FIFTHS[s.cof_idx].drone_hz });
                }
            }
        });
    }
    {
        let st = st_rc.clone();
        let eng = engine.clone();
        win.on_play_diatonic_chord(move |idx| {
            let root_pc = CIRCLE_OF_FIFTHS[st.borrow().cof_idx % 12].root_pc;
            let list = diatonic_chords_for_key(root_pc);
            if let Some((_, _, fv)) = list.get(idx as usize) {
                if let Some(ref e) = eng {
                    let mut freqs = [0.0_f32; 6];
                    for (k, &f) in fv.iter().take(6).enumerate() { freqs[k] = f; }
                    e.send(AudioCommand::TriggerChord(freqs, fv.len().min(6)));
                }
            }
        });
    }
    {
        let st = st_rc.clone();
        let eng = engine.clone();
        win.on_play_progression(move |idx| {
            let root_pc = CIRCLE_OF_FIFTHS[st.borrow().cof_idx % 12].root_pc;
            let progs = progressions_for_key(root_pc);
            if let Some(p) = progs.get(idx as usize) {
                for (step, (_, fv)) in p.chords.iter().enumerate() {
                    let fv_c = fv.clone();
                    let eng_c = eng.clone();
                    Timer::single_shot(Duration::from_millis((step as u64) * 650), move || {
                        if let Some(ref e) = eng_c {
                            let mut freqs = [0.0_f32; 6];
                            for (k, &f) in fv_c.iter().take(6).enumerate() { freqs[k] = f; }
                            e.send(AudioCommand::TriggerChord(freqs, fv_c.len().min(6)));
                        }
                    });
                }
            }
        });
    }
    {
        let st = st_rc.clone();
        let eng = engine.clone();
        win.on_play_cof_scale(move || {
            let root_pc = CIRCLE_OF_FIFTHS[st.borrow().cof_idx % 12].root_pc;
            let sc = scale_tones(root_pc, 0);
            for (step, &f) in sc.freqs_hz.iter().enumerate() {
                let eng_c = eng.clone();
                Timer::single_shot(Duration::from_millis((step as u64) * 230), move || {
                    if let Some(ref e) = eng_c {
                        e.send(AudioCommand::TriggerChord([f, 0.0, 0.0, 0.0, 0.0, 0.0], 1));
                    }
                });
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
                send_gen_cmd(&eng, &s);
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
                send_gen_cmd(&eng, &s);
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
                s.gen_kind = 2;
                s.gen_freq_hz = hz.clamp(20.0, 16_000.0);
                w.set_gen_freq_norm(freq_to_norm_log(s.gen_freq_hz));
                w.set_gen_freq_text(fmt_hz_spaced(s.gen_freq_hz).into());
                send_gen_cmd(&eng, &s);
            }
        });
    }
    {
        let w_w = win.as_weak();
        let st = st_rc.clone();
        win.on_export_gen_wav24(move || {
            if let Some(path) = rfd::FileDialog::new().set_file_name("tactus_signal_5s.wav").save_file() {
                let (kind, freq_hz, level_db, route, inv_r, sr_local) = {
                    let s = st.borrow();
                    (s.gen_kind, s.gen_freq_hz, s.gen_level_db, s.gen_route, s.phase_invert_r, s.sample_rate)
                };
                let n = sr_local as usize * 5;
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
                    w.set_status_right(if ok { "Signal WAV24 (5 s) exporté." } else { "Erreur export signal." }.into());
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
                w.set_phase_polarity_text(if s.phase_invert_r { "Polarité : − Inversée (R Ø)" } else { "Polarité : + Positive" }.into());
                if let Some(ref e) = eng {
                    e.send(AudioCommand::SetPhaseInvertRight(s.phase_invert_r));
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
                s.gen_kind = 4;
                s.gen_active = true;
                s.gen_level_db = -12.0;
                w.set_gen_kind(4);
                w.set_gen_active(true);
                w.set_gen_level_db(-12.0);
                send_gen_cmd(&eng, &s);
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

    // Main UI refresh timer (~30 FPS light CPU footprint)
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

        if let Some(ref eng) = eng_tm {
            let tel = eng.telemetry();
            w.set_metro_beat(tel.current_beat as i32);
            if s.metro_playing {
                w.set_metro_bar_text(
                    if tel.metro_gap_muted {
                        format!("Mes. {} · SILENCE", tel.metro_bar)
                    } else {
                        format!("Mes. {}", tel.metro_bar)
                    }
                    .into(),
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
            eng.copy_analysis_frames(&mut lbuf, &mut rbuf, 4096);
            let has_energy = lbuf.iter().take(2048).any(|x| x.abs() > 0.005);

            if page == 0 {
                let target_midi = if tel.vocalise_active {
                    Some(69.0 + 12.0 * (tel.vocalise_freq_hz / 440.0).log2())
                } else {
                    None
                };
                if has_energy {
                    if let Some(pr) = s.yin.detect(&lbuf, 0.14) {
                        let mf = 69.0 + 12.0 * (pr.freq_hz / 440.0).log2();
                        s.last_detected_midi = pr.midi_note;
                        s.pitch_history.push_back((mf, pr.cents_off.abs()));
                        while s.pitch_history.len() > 140 {
                            s.pitch_history.pop_front();
                        }
                        w.set_voix_note(format!("{}{}", pr.note_name_fr, pr.octave).into());
                        w.set_voix_cents(format!("{} cents", fmt_comma(pr.cents_off, 0)).into());
                        w.set_voix_in_tune(pr.cents_off.abs() <= 12.0);
                        let hist_v: Vec<(f32, f32)> = s.pitch_history.iter().copied().collect();
                        render_voice_pianoroll(&mut s.s_voix, &hist_v, target_midi);
                        w.set_voix_canvas(s.s_voix.to_image());
                        let vm = analyze_voice_history(&hist_v, 30.0);
                        w.set_vibrato_rate_text(format!("{} Hz", fmt_comma(vm.vibrato_rate_hz, 1)).into());
                        w.set_vibrato_depth_text(format!("±{} cents", fmt_comma(vm.vibrato_depth_cents, 0)).into());
                        w.set_voice_stability_text(format!("{} %", fmt_comma(vm.stability_pct, 0)).into());
                        w.set_voice_key_text(vm.detected_key_fr.into());
                    }
                    if sub == 2 && s.tick % 3 == 0 {
                        let tm = analyze_voice_timbre(&lbuf[..lbuf.len().min(1024)], s.sample_rate as f32);
                        w.set_timbre_centroid_text(format!("{} Hz", fmt_comma(tm.spectral_centroid_hz, 0)).into());
                        w.set_timbre_hnr_text(format!("{} dB", fmt_comma(tm.hnr_db, 1)).into());
                        w.set_timbre_presence_text(format!("{}{} dB", if tm.presence_db >= 0.0 { "+" } else { "" }, fmt_comma(tm.presence_db, 1)).into());
                        w.set_timbre_rms_text(format!("{} dBFS", fmt_comma(tm.rms_dbfs, 1)).into());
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
                }
                if has_energy {
                    if let Some(pr) = s.yin.detect_with_ref(&lbuf, 0.10, s.tuner_a4_hz) {
                        if pr.confidence >= 0.88 {
                            w.set_tuner_note(format!("{}{}", pr.note_name_fr, pr.octave).into());
                            w.set_tuner_freq(format!("{} Hz", fmt_comma(pr.freq_hz, 1)).into());
                            w.set_tuner_cents(format!("{} cents", fmt_comma(pr.cents_off, 0)).into());
                            w.set_tuner_in_tune(pr.cents_off.abs() <= 8.0);
                            render_tuner_arc(&mut s.s_tuner, pr.cents_off, true);
                            w.set_tuner_img(s.s_tuner.to_image());

                            if s.tuner_tuning >= 0 {
                                let (lbl, thz, tc) = nearest_string_deviation(pr.freq_hz, s.tuner_tuning as usize, s.tuner_a4_hz);
                                let dir = if tc.abs() <= 6.0 {
                                    "Juste"
                                } else if tc < 0.0 {
                                    "Monter ↑"
                                } else {
                                    "Descendre ↓"
                                };
                                w.set_tuner_guide_text(format!("Cible : {lbl} ({} Hz) · {dir} ({} c)", fmt_comma(thz, 1), fmt_comma(tc, 0)).into());
                            } else {
                                w.set_tuner_guide_text(format!("Note : {}{} ({} Hz)", pr.note_name_fr, pr.octave, fmt_comma(pr.freq_hz, 1)).into());
                            }
                        }
                    }
                }
            } else if page == 3 && has_energy && sub != 3 {
                let sr_f = s.sample_rate as f32;
                s.rta.set_sample_rate(sr_f);
                s.rta.push_samples(&lbuf[..2048.min(lbuf.len())]);
                s.rta.compute();
                let (dhz, ddb) = s.rta.dominant_freq_hz();
                w.set_rta_dom_text(format!("Pic : {} ({} dB)", fmt_hz_spaced(dhz), fmt_comma(ddb, 1)).into());
                let snap = s.loudness.process_block(&lbuf[..2048.min(lbuf.len())], &rbuf[..2048.min(rbuf.len())]);
                let chz = s.rta_cursor_hz;
                render_rta(&mut s.s_rta, s.rta.live_curve(), s.rta.peak_curve(), chz);
                w.set_rta_img(s.s_rta.to_image());
                render_true_peak_meters(&mut s.s_meters, snap.peak_l_db, snap.peak_r_db, snap.true_peak_l_dbtp, snap.true_peak_r_dbtp);
                w.set_meters_img(state_meters_fix(s.s_meters.to_image()));
                w.set_tp_max_text(fmt_comma(snap.true_peak_max_dbtp, 1).into());
                w.set_lufs_m_text(fmt_comma(snap.lufs_m, 1).into());
                w.set_lufs_s_text(fmt_comma(snap.lufs_s, 1).into());
                w.set_lufs_i_text(fmt_comma(snap.lufs_i, 1).into());
                let (corr, bal) = stereo_phase_correlation(&lbuf[..2048.min(lbuf.len())], &rbuf[..2048.min(rbuf.len())]);
                render_phase_correlator(&mut s.s_phase, corr, bal);
                w.set_phase_img(s.s_phase.to_image());
                w.set_phase_corr_text(format!("{}{}", if corr >= 0.0 { "+" } else { "" }, fmt_comma(corr, 2)).into());
                w.set_phase_bal_text(if bal.abs() < 0.04 { "Centre (0,00)".into() } else { format!("{} {}", if bal > 0.0 { "R" } else { "L" }, fmt_comma(bal.abs(), 2)).into() });
                let pk_pol = rbuf.iter().take(2048).fold(0.0_f32, |acc, &x| if x.abs() > acc.abs() { x } else { acc });
                w.set_phase_polarity_text(if pk_pol < -0.005 && s.phase_invert_r { "Polarité : − Inversée (R Ø)" } else { "Polarité : + Positive" }.into());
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

#[inline]
fn state_meters_fix(img: slint::Image) -> slint::Image {
    img
}
