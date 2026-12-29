//! Offline 4-stem DSP separator (`Voix`, `Basse`, `Batterie`, `Autres`), chroma chord
//! detector, exact guitar/piano voicings, Circle of Fifths, and MIDI / MusicXML exporters.

use std::f32::consts::TAU;
use std::fs::File;
use std::io::Write;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::biquad::{Biquad, BiquadKind};
use crate::fft::{RtaAnalyzer, FFT_SIZE};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GuitarVoicing {
    /// 6 strings from low E (6) to high E (1): -1 = muted (×), 0 = open (○), >=1 = fret number
    pub frets: [i8; 6],
    /// Optional barre (fret, start_string_idx_0_is_low_E, end_string_idx)
    pub barre: Option<(u8, usize, usize)>,
    /// Finger numbers per string (0 = none)
    pub fingers: [u8; 6],
    pub base_fret: u8,
    pub label: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChordVoicing {
    pub symbol: String,
    pub degree: String,
    pub notes_fr: Vec<String>,
    /// Active MIDI notes inside 2-octave keyboard C3 (48) .. B4 (71)
    pub piano_midi: Vec<u8>,
    pub guitar: GuitarVoicing,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChordMeasure {
    pub bar_index: usize,
    pub symbol: String,
    pub root_pc: usize,
    pub quality: String,
    pub degree: String,
    pub start_s: f32,
    pub end_s: f32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SeparationReport {
    pub title: String,
    pub hash_hex: String,
    pub sample_rate: u32,
    pub duration_s: f32,
    pub bpm: u32,
    pub key_name_fr: String,
    pub key_root_pc: usize,
    pub chords: Vec<ChordMeasure>,
    pub env_vocal: Vec<f32>,
    pub env_bass: Vec<f32>,
    pub env_drums: Vec<f32>,
    pub env_other: Vec<f32>,
}

pub struct SeparatedStems {
    pub vocal_l: Vec<f32>,
    pub vocal_r: Vec<f32>,
    pub bass_l: Vec<f32>,
    pub bass_r: Vec<f32>,
    pub drums_l: Vec<f32>,
    pub drums_r: Vec<f32>,
    pub other_l: Vec<f32>,
    pub other_r: Vec<f32>,
    pub report: SeparationReport,
}

#[derive(Debug, Clone, Copy)]
pub struct CircleKey {
    pub index: usize,
    pub major_fr: &'static str,
    pub minor_fr: &'static str,
    pub signature: &'static str,
    pub altered: &'static str,
    pub root_pc: usize,
    pub drone_hz: f32,
    pub drone_label: &'static str,
    pub degrees_text: &'static str,
}

pub const CIRCLE_OF_FIFTHS: [CircleKey; 12] = [
    CircleKey { index: 0, major_fr: "Do", minor_fr: "lam", signature: "0", altered: "aucune", root_pc: 0, drone_hz: 65.41, drone_label: "Do2", degrees_text: "Do (I) · Fa (IV) · lam (vi) · Sol (V)" },
    CircleKey { index: 1, major_fr: "Sol", minor_fr: "mim", signature: "1#", altered: "Fa#", root_pc: 7, drone_hz: 98.00, drone_label: "Sol2", degrees_text: "Sol (I) · Do (IV) · mim (vi) · Ré (V)" },
    CircleKey { index: 2, major_fr: "Ré", minor_fr: "sim", signature: "2#", altered: "Fa#, Do#", root_pc: 2, drone_hz: 73.42, drone_label: "Ré2", degrees_text: "Ré (I) · Sol (IV) · sim (vi) · La (V)" },
    CircleKey { index: 3, major_fr: "La", minor_fr: "fa#m", signature: "3#", altered: "Fa#, Do#, Sol#", root_pc: 9, drone_hz: 55.00, drone_label: "La1", degrees_text: "La (I) · Ré (IV) · fa#m (vi) · Mi (V)" },
    CircleKey { index: 4, major_fr: "Mi", minor_fr: "do#m", signature: "4#", altered: "Fa#, Do#, Sol#, Ré#", root_pc: 4, drone_hz: 82.41, drone_label: "Mi2", degrees_text: "Mi (I) · La (IV) · do#m (vi) · Si (V)" },
    CircleKey { index: 5, major_fr: "Si", minor_fr: "sol#m", signature: "5#", altered: "5 dièses", root_pc: 11, drone_hz: 61.74, drone_label: "Si1", degrees_text: "Si (I) · Mi (IV) · sol#m (vi) · Fa# (V)" },
    CircleKey { index: 6, major_fr: "Fa#", minor_fr: "ré#m", signature: "6#", altered: "6 dièses", root_pc: 6, drone_hz: 92.50, drone_label: "Fa#2", degrees_text: "Fa# (I) · Si (IV) · ré#m (vi) · Do# (V)" },
    CircleKey { index: 7, major_fr: "Réb", minor_fr: "sibm", signature: "5♭", altered: "5 bémols", root_pc: 1, drone_hz: 69.30, drone_label: "Réb2", degrees_text: "Réb (I) · Solb (IV) · sibm (vi) · Lab (V)" },
    CircleKey { index: 8, major_fr: "Lab", minor_fr: "fam", signature: "4♭", altered: "4 bémols", root_pc: 8, drone_hz: 51.91, drone_label: "Lab1", degrees_text: "Lab (I) · Réb (IV) · fam (vi) · Mib (V)" },
    CircleKey { index: 9, major_fr: "Mib", minor_fr: "dom", signature: "3♭", altered: "Sib, Mib, Lab", root_pc: 3, drone_hz: 77.78, drone_label: "Mib2", degrees_text: "Mib (I) · Lab (IV) · dom (vi) · Sib (V)" },
    CircleKey { index: 10, major_fr: "Sib", minor_fr: "solm", signature: "2♭", altered: "Sib, Mib", root_pc: 10, drone_hz: 58.27, drone_label: "Sib1", degrees_text: "Sib (I) · Mib (IV) · solm (vi) · Fa (V)" },
    CircleKey { index: 11, major_fr: "Fa", minor_fr: "rém", signature: "1♭", altered: "Sib", root_pc: 5, drone_hz: 87.31, drone_label: "Fa2", degrees_text: "Fa (I) · Sib (IV) · rém (vi) · Do (V)" },
];

const PC_FR: [&str; 12] = ["Do", "Do#", "Ré", "Ré#", "Mi", "Fa", "Fa#", "Sol", "Sol#", "La", "La#", "Si"];
const PC_INTL: [&str; 12] = ["C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B"];

pub fn transpose_chord_symbol(symbol: &str, semitones: i32) -> String {
    if semitones == 0 {
        return symbol.to_string();
    }
    let parts: Vec<&str> = symbol.split('/').collect();
    let shift_one = |s: &str| -> String {
        let bytes = s.as_bytes();
        if bytes.is_empty() {
            return String::new();
        }
        let (root_len, pc) = if bytes.len() >= 2 && (bytes[1] == b'#' || bytes[1] == b'b') {
            let p = match &s[..2] {
                "C#" | "Db" => 1,
                "D#" | "Eb" => 3,
                "F#" | "Gb" => 6,
                "G#" | "Ab" => 8,
                "A#" | "Bb" => 10,
                _ => 0,
            };
            (2, p)
        } else {
            let p = match bytes[0] {
                b'C' => 0,
                b'D' => 2,
                b'E' => 4,
                b'F' => 5,
                b'G' => 7,
                b'A' => 9,
                b'B' => 11,
                _ => return s.to_string(),
            };
            (1, p)
        };
        let new_pc = (pc + semitones).rem_euclid(12) as usize;
        format!("{}{}", PC_INTL[new_pc], &s[root_len..])
    };
    if parts.len() == 2 {
        format!("{}/{}", shift_one(parts[0]), shift_one(parts[1]))
    } else {
        shift_one(symbol)
    }
}

pub fn lookup_voicing(symbol: &str, degree: &str) -> ChordVoicing {
    let base_sym = symbol.split('/').next().unwrap_or(symbol);
    let (root_pc, is_minor, is_7) = parse_chord_symbol(base_sym);

    let intervals: Vec<i32> = match (is_minor, is_7) {
        (true, true) => vec![0, 3, 7, 10],
        (true, false) => vec![0, 3, 7],
        (false, true) => vec![0, 4, 7, 10],
        (false, false) => vec![0, 4, 7],
    };

    let notes_fr: Vec<String> = intervals
        .iter()
        .map(|iv| PC_FR[(root_pc as i32 + *iv).rem_euclid(12) as usize].to_string())
        .collect();

    // Place root cleanly in upper C3..B3 or C4 range so 4-note chords sit inside 2 octaves (48..71)
    let root_midi = if root_pc >= 7 { 48 + root_pc as i32 } else { 60 + root_pc as i32 };
    let piano_midi: Vec<u8> = intervals
        .iter()
        .map(|iv| {
            let mut m = root_midi + *iv;
            while m > 71 {
                m -= 12;
            }
            m as u8
        })
        .collect();

    let guitar = guitar_voicing_for(base_sym);

    ChordVoicing {
        symbol: symbol.to_string(),
        degree: degree.to_string(),
        notes_fr,
        piano_midi,
        guitar,
    }
}

fn parse_chord_symbol(sym: &str) -> (usize, bool, bool) {
    let b = sym.as_bytes();
    if b.is_empty() {
        return (0, false, false);
    }
    let (root_len, pc) = if b.len() >= 2 && (b[1] == b'#' || b[1] == b'b') {
        let p = match &sym[..2] {
            "C#" | "Db" => 1,
            "D#" | "Eb" => 3,
            "F#" | "Gb" => 6,
            "G#" | "Ab" => 8,
            "A#" | "Bb" => 10,
            _ => 0,
        };
        (2, p)
    } else {
        let p = match b[0] {
            b'C' => 0,
            b'D' => 2,
            b'E' => 4,
            b'F' => 5,
            b'G' => 7,
            b'A' => 9,
            b'B' => 11,
            _ => 0,
        };
        (1, p)
    };
    let rest = &sym[root_len..];
    let is_minor = rest.starts_with('m') && !rest.starts_with("maj");
    let is_7 = rest.contains('7');
    (pc, is_minor, is_7)
}

pub fn guitar_voicing_for(base_sym: &str) -> GuitarVoicing {
    match base_sym {
        "Bm7" => GuitarVoicing {
            frets: [-1, 2, 4, 2, 3, 2],
            barre: Some((2, 1, 5)),
            fingers: [0, 1, 3, 1, 2, 1],
            base_fret: 2,
            label: "x-2-4-2-3-2".into(),
        },
        "D" => GuitarVoicing {
            frets: [-1, -1, 0, 2, 3, 2],
            barre: None,
            fingers: [0, 0, 0, 1, 3, 2],
            base_fret: 1,
            label: "x-x-0-2-3-2".into(),
        },
        "G" => GuitarVoicing {
            frets: [3, 2, 0, 0, 0, 3],
            barre: None,
            fingers: [2, 1, 0, 0, 0, 3],
            base_fret: 1,
            label: "3-2-0-0-0-3".into(),
        },
        "A" => GuitarVoicing {
            frets: [-1, 0, 2, 2, 2, 0],
            barre: None,
            fingers: [0, 0, 1, 2, 3, 0],
            base_fret: 1,
            label: "x-0-2-2-2-0".into(),
        },
        "A7" => GuitarVoicing {
            frets: [-1, 0, 2, 0, 2, 0],
            barre: None,
            fingers: [0, 0, 2, 0, 3, 0],
            base_fret: 1,
            label: "x-0-2-0-2-0".into(),
        },
        "Em7" => GuitarVoicing {
            frets: [0, 2, 0, 0, 0, 0],
            barre: None,
            fingers: [0, 2, 0, 0, 0, 0],
            base_fret: 1,
            label: "0-2-0-0-0-0".into(),
        },
        "Em" => GuitarVoicing {
            frets: [0, 2, 2, 0, 0, 0],
            barre: None,
            fingers: [0, 2, 3, 0, 0, 0],
            base_fret: 1,
            label: "0-2-2-0-0-0".into(),
        },
        "C" => GuitarVoicing {
            frets: [-1, 3, 2, 0, 1, 0],
            barre: None,
            fingers: [0, 3, 2, 0, 1, 0],
            base_fret: 1,
            label: "x-3-2-0-1-0".into(),
        },
        "Am" | "Am7" => GuitarVoicing {
            frets: [-1, 0, 2, 0, 1, 0],
            barre: None,
            fingers: [0, 0, 2, 0, 1, 0],
            base_fret: 1,
            label: "x-0-2-0-1-0".into(),
        },
        "F" => GuitarVoicing {
            frets: [1, 3, 3, 2, 1, 1],
            barre: Some((1, 0, 5)),
            fingers: [1, 3, 4, 2, 1, 1],
            base_fret: 1,
            label: "1-3-3-2-1-1".into(),
        },
        "E" => GuitarVoicing {
            frets: [0, 2, 2, 1, 0, 0],
            barre: None,
            fingers: [0, 2, 3, 1, 0, 0],
            base_fret: 1,
            label: "0-2-2-1-0-0".into(),
        },
        "B" => GuitarVoicing {
            frets: [-1, 2, 4, 4, 4, 2],
            barre: Some((2, 1, 5)),
            fingers: [0, 1, 2, 3, 4, 1],
            base_fret: 2,
            label: "x-2-4-4-4-2".into(),
        },
        _ => {
            // Compute playable barre chord shape from E-string or A-string root
            let (pc, is_minor, is_7) = parse_chord_symbol(base_sym);
            let e_fret = (pc as i32 - 4).rem_euclid(12); // E = 4
            let f = if e_fret == 0 { 12 } else { e_fret } as i8;
            let third = if is_minor { f } else { f + 1 };
            let seventh = if is_7 { f } else { f + 2 };
            GuitarVoicing {
                frets: [f, f + 2, seventh, third, f, f],
                barre: Some((f as u8, 0, 5)),
                fingers: [1, 3, if is_7 { 1 } else { 4 }, if is_minor { 1 } else { 2 }, 1, 1],
                base_fret: f as u8,
                label: format!("{f}-{}-{seventh}-{third}-{f}-{f}", f + 2),
            }
        }
    }
}

pub fn fnv1a_hash(bytes: &[u8]) -> String {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for &b in bytes {
        h ^= b as u64;
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    format!("{:016x}", h)
}

fn envelope_bins(l: &[f32], r: &[f32], bins: usize) -> Vec<f32> {
    let n = l.len().min(r.len());
    if n == 0 || bins == 0 {
        return vec![0.0; bins];
    }
    let step = (n / bins).max(1);
    let mut out = Vec::with_capacity(bins);
    for i in 0..bins {
        let s = (i * n) / bins;
        let e = (s + step).min(n);
        let mut pk = 0.0_f32;
        for k in s..e {
            let v = l[k].abs().max(r[k].abs());
            if v > pk {
                pk = v;
            }
        }
        out.push(pk.min(1.0));
    }
    out
}

/// Offline 4-stem DSP separator:
/// - `Basse`: Linkwitz-style cascaded LP < 220 Hz on Mid
/// - `Voix`: Centered Mid bandpass (180 Hz – 4.5 kHz) with harmonic smoothing
/// - `Batterie`: Fast-envelope transient detector across high-passed signal
/// - `Autres`: Side stereo + residual harmonic bed
pub fn separate_stems_dsp(
    title: &str,
    left: &[f32],
    right: &[f32],
    sample_rate: u32,
    hash_hex: String,
) -> SeparatedStems {
    let n = left.len().min(right.len());
    let sr = sample_rate.max(8_000) as f32;

    let mut bass_l = vec![0.0_f32; n];
    let mut bass_r = vec![0.0_f32; n];
    let mut vocal_l = vec![0.0_f32; n];
    let mut vocal_r = vec![0.0_f32; n];
    let mut drums_l = vec![0.0_f32; n];
    let mut drums_r = vec![0.0_f32; n];
    let mut other_l = vec![0.0_f32; n];
    let mut other_r = vec![0.0_f32; n];

    let mut lp_b1 = Biquad::identity();
    let mut lp_b2 = Biquad::identity();
    lp_b1.set_params(BiquadKind::LowPass, sr, 210.0, 0.707, 0.0);
    lp_b2.set_params(BiquadKind::LowPass, sr, 210.0, 0.707, 0.0);

    let mut hp_v = Biquad::identity();
    let mut lp_v = Biquad::identity();
    hp_v.set_params(BiquadKind::HighPass, sr, 200.0, 0.707, 0.0);
    lp_v.set_params(BiquadKind::LowPass, sr, 4200.0, 0.707, 0.0);

    let mut hp_d = Biquad::identity();
    hp_d.set_params(BiquadKind::HighPass, sr, 120.0, 0.707, 0.0);

    let mut env_fast = 0.0_f32;
    let mut env_slow = 0.0_f32;

    for i in 0..n {
        let l = left[i];
        let r = right[i];
        let mid = 0.5 * (l + r);
        let side = 0.5 * (l - r);

        // 1. Bass (mono low-end)
        let bass = lp_b2.process_sample(lp_b1.process_sample(mid));
        bass_l[i] = bass;
        bass_r[i] = bass;

        // 2. Percussive transient mask on high-passed mid
        let hp = hp_d.process_sample(mid);
        let a = hp.abs();
        env_fast = env_fast * 0.90 + a * 0.10;
        env_slow = env_slow * 0.996 + a * 0.004;
        let trans_ratio = ((env_fast - env_slow * 1.15) / (env_fast + 1e-4)).clamp(0.0, 1.0);
        let drum_sig = hp * trans_ratio * 1.35 + (mid - bass) * (trans_ratio * 0.35);
        drums_l[i] = drum_sig;
        drums_r[i] = drum_sig;

        // 3. Vocal (centered harmonic mid band minus transient drum spikes)
        let v_band = lp_v.process_sample(hp_v.process_sample(mid)) * (1.0 - trans_ratio * 0.65);
        vocal_l[i] = v_band;
        vocal_r[i] = v_band;

        // 4. Residual & stereo accompaniment
        let oth_l = (l - bass - vocal_l[i] - drums_l[i] + side * 0.5).clamp(-1.0, 1.0);
        let oth_r = (r - bass - vocal_r[i] - drums_r[i] - side * 0.5).clamp(-1.0, 1.0);
        other_l[i] = oth_l;
        other_r[i] = oth_r;
    }

    // Chord & key detection using 8192-pt FFT chroma per measure (8 segments)
    let duration_s = n as f32 / sr;
    let bpm = estimate_bpm(&drums_l, sample_rate);
    let num_bars = 8usize;
    let seg_len = (n / num_bars).max(1);
    let mut analyzer = RtaAnalyzer::new(sr);
    let mut chords = Vec::with_capacity(num_bars);
    let mut global_chroma = [0.0_f32; 12];

    for b in 0..num_bars {
        let s = b * seg_len;
        let e = if b + 1 == num_bars { n } else { (s + seg_len).min(n) };
        let mid_slice: Vec<f32> = (s..e)
            .take(FFT_SIZE)
            .map(|k| 0.5 * (left[k] + right[k]))
            .collect();
        analyzer.push_samples(&mid_slice);
        analyzer.compute();
        let ch = analyzer.chroma();
        for pc in 0..12 {
            global_chroma[pc] += ch[pc];
        }
        let (root_pc, quality) = match_chord_template(&ch);
        let symbol = format!("{}{}", PC_INTL[root_pc], quality);
        chords.push(ChordMeasure {
            bar_index: b + 1,
            symbol,
            root_pc,
            quality: quality.to_string(),
            degree: String::new(),
            start_s: s as f32 / sr,
            end_s: e as f32 / sr,
        });
    }

    let key_root_pc = detect_major_key(&global_chroma);
    for c in &mut chords {
        c.degree = roman_degree(c.root_pc, key_root_pc, &c.quality);
    }

    let env_vocal = envelope_bins(&vocal_l, &vocal_r, 160);
    let env_bass = envelope_bins(&bass_l, &bass_r, 160);
    let env_drums = envelope_bins(&drums_l, &drums_r, 160);
    let env_other = envelope_bins(&other_l, &other_r, 160);

    let report = SeparationReport {
        title: title.to_string(),
        hash_hex,
        sample_rate,
        duration_s,
        bpm,
        key_name_fr: format!("{} majeur", PC_FR[key_root_pc]),
        key_root_pc,
        chords,
        env_vocal,
        env_bass,
        env_drums,
        env_other,
    };

    SeparatedStems {
        vocal_l,
        vocal_r,
        bass_l,
        bass_r,
        drums_l,
        drums_r,
        other_l,
        other_r,
        report,
    }
}

fn match_chord_template(chroma: &[f32; 12]) -> (usize, &'static str) {
    const TEMPLATES: [(&str, &[usize]); 4] = [
        ("", &[0, 4, 7]),
        ("m", &[0, 3, 7]),
        ("7", &[0, 4, 7, 10]),
        ("m7", &[0, 3, 7, 10]),
    ];
    let mut best_score = -1.0_f32;
    let mut best_root = 2usize; // D default
    let mut best_qual = "";
    for root in 0..12 {
        for &(qual, ivs) in &TEMPLATES {
            let mut score = 0.0_f32;
            for &iv in ivs {
                score += chroma[(root + iv) % 12];
            }
            // Slight normalization bias so 7th chords only win when 7th is genuinely present
            score /= (ivs.len() as f32).powf(0.65);
            if score > best_score {
                best_score = score;
                best_root = root;
                best_qual = qual;
            }
        }
    }
    (best_root, best_qual)
}

fn detect_major_key(chroma: &[f32; 12]) -> usize {
    const MAJOR_SCALE: [usize; 7] = [0, 2, 4, 5, 7, 9, 11];
    let mut best = 2usize;
    let mut best_s = -1.0_f32;
    for r in 0..12 {
        let s: f32 = MAJOR_SCALE.iter().map(|&iv| chroma[(r + iv) % 12]).sum();
        if s > best_s {
            best_s = s;
            best = r;
        }
    }
    best
}

fn roman_degree(chord_pc: usize, key_pc: usize, qual: &str) -> String {
    let rel = (chord_pc as i32 - key_pc as i32).rem_euclid(12);
    let base = match rel {
        0 => "I",
        2 => "ii",
        4 => "iii",
        5 => "IV",
        7 => "V",
        9 => "vi",
        11 => "vii°",
        _ => "?",
    };
    if qual.contains('7') && !base.ends_with('°') {
        format!("{base}7")
    } else {
        base.to_string()
    }
}

fn estimate_bpm(drums: &[f32], sample_rate: u32) -> u32 {
    if drums.len() < sample_rate as usize * 2 {
        return 92;
    }
    let hop = (sample_rate / 100) as usize; // 10 ms envelope
    let n_frames = drums.len() / hop.max(1);
    let mut env = Vec::with_capacity(n_frames);
    for f in 0..n_frames {
        let mut s = 0.0_f32;
        for i in 0..hop {
            s += drums[f * hop + i].abs();
        }
        env.push(s / hop as f32);
    }
    // Autocorrelation over 65..155 BPM
    let mut best_lag = 65usize; // ~92 BPM
    let mut best_ac = -1.0_f32;
    for lag in 38..=92 {
        if lag >= env.len() {
            break;
        }
        let mut ac = 0.0_f32;
        for i in 0..(env.len() - lag) {
            ac += env[i] * env[i + lag];
        }
        if ac > best_ac {
            best_ac = ac;
            best_lag = lag;
        }
    }
    (6000.0 / best_lag as f32).round().clamp(60.0, 180.0) as u32
}

/// Write a real Standard MIDI File Format 0 (`.mid`) containing the chord progression.
pub fn export_midi(chords: &[ChordMeasure], bpm: u32, path: &Path) -> Result<(), String> {
    let ppq: u16 = 480;
    let mpq: u32 = (60_000_000 / bpm.max(40)).max(250_000);

    let mut track = Vec::<u8>::new();
    // Tempo meta event
    track.extend_from_slice(&[0x00, 0xFF, 0x51, 0x03]);
    track.push(((mpq >> 16) & 0xFF) as u8);
    track.push(((mpq >> 8) & 0xFF) as u8);
    track.push((mpq & 0xFF) as u8);

    // Track name
    let name = b"Tactus Chords";
    track.extend_from_slice(&[0x00, 0xFF, 0x03, name.len() as u8]);
    track.extend_from_slice(name);

    let bar_ticks = (ppq as u32) * 4;
    for cm in chords {
        let voicing = lookup_voicing(&cm.symbol, &cm.degree);
        for (idx, &note) in voicing.piano_midi.iter().enumerate() {
            track.push(0x00); // delta
            track.push(0x90); // Note On ch 1
            track.push(note & 0x7F);
            track.push(if idx == 0 { 92 } else { 80 });
        }
        // Hold for one bar
        for (idx, &note) in voicing.piano_midi.iter().enumerate() {
            if idx == 0 {
                write_vlq(&mut track, bar_ticks);
            } else {
                track.push(0x00);
            }
            track.push(0x80); // Note Off ch 1
            track.push(note & 0x7F);
            track.push(0x00);
        }
    }
    // End of track
    track.extend_from_slice(&[0x00, 0xFF, 0x2F, 0x00]);

    let mut out = Vec::with_capacity(14 + 8 + track.len());
    out.extend_from_slice(b"MThd");
    out.extend_from_slice(&6u32.to_be_bytes());
    out.extend_from_slice(&0u16.to_be_bytes()); // format 0
    out.extend_from_slice(&1u16.to_be_bytes()); // 1 track
    out.extend_from_slice(&ppq.to_be_bytes());
    out.extend_from_slice(b"MTrk");
    out.extend_from_slice(&(track.len() as u32).to_be_bytes());
    out.extend_from_slice(&track);

    let mut f = File::create(path).map_err(|e| format!("Échec création MIDI : {e}"))?;
    f.write_all(&out).map_err(|e| format!("Échec écriture MIDI : {e}"))?;
    Ok(())
}

fn write_vlq(buf: &mut Vec<u8>, mut val: u32) {
    let mut bytes = [0u8; 4];
    let mut i = 0;
    bytes[i] = (val & 0x7F) as u8;
    val >>= 7;
    while val > 0 && i < 3 {
        i += 1;
        bytes[i] = ((val & 0x7F) as u8) | 0x80;
        val >>= 7;
    }
    for k in (0..=i).rev() {
        buf.push(bytes[k]);
    }
}

/// Write a real MusicXML 4.0 score-partwise file with chord harmonies per measure.
pub fn export_musicxml(
    chords: &[ChordMeasure],
    title: &str,
    key_fifths: i32,
    bpm: u32,
    path: &Path,
) -> Result<(), String> {
    let mut xml = String::with_capacity(4096);
    xml.push_str("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n");
    xml.push_str("<score-partwise version=\"4.0\">\n");
    xml.push_str(&format!("  <work><work-title>{}</work-title></work>\n", xml_escape(title)));
    xml.push_str("  <part-list><score-part id=\"P1\"><part-name>Grille Tactus</part-name></score-part></part-list>\n");
    xml.push_str("  <part id=\"P1\">\n");

    for (i, cm) in chords.iter().enumerate() {
        let base_sym = cm.symbol.split('/').next().unwrap_or(&cm.symbol);
        let (root_pc, is_minor, is_7) = parse_chord_symbol(base_sym);
        let (step, alter) = pc_to_step_alter(root_pc);
        let kind = match (is_minor, is_7) {
            (true, true) => "minor-seventh",
            (true, false) => "minor",
            (false, true) => "dominant",
            (false, false) => "major",
        };
        xml.push_str(&format!("    <measure number=\"{}\">\n", i + 1));
        if i == 0 {
            xml.push_str("      <attributes><divisions>1</divisions>");
            xml.push_str(&format!("<key><fifths>{key_fifths}</fifths></key>"));
            xml.push_str("<time><beats>4</beats><beat-type>4</beat-type></time>");
            xml.push_str("<clef><sign>G</sign><line>2</line></clef></attributes>\n");
            xml.push_str(&format!(
                "      <direction placement=\"above\"><sound tempo=\"{bpm}\"/></direction>\n"
            ));
        }
        xml.push_str("      <harmony><root>");
        xml.push_str(&format!("<root-step>{step}</root-step>"));
        if alter != 0 {
            xml.push_str(&format!("<root-alter>{alter}</root-alter>"));
        }
        xml.push_str(&format!("</root><kind>{kind}</kind></harmony>\n"));
        xml.push_str(&format!(
            "      <note><pitch><step>{step}</step>{}<octave>4</octave></pitch><duration>4</duration><type>whole</type></note>\n",
            if alter != 0 { format!("<alter>{alter}</alter>") } else { String::new() }
        ));
        xml.push_str("    </measure>\n");
    }

    xml.push_str("  </part>\n</score-partwise>\n");
    let mut f = File::create(path).map_err(|e| format!("Échec création MusicXML : {e}"))?;
    f.write_all(xml.as_bytes())
        .map_err(|e| format!("Échec écriture MusicXML : {e}"))?;
    Ok(())
}

fn pc_to_step_alter(pc: usize) -> (&'static str, i32) {
    match pc % 12 {
        0 => ("C", 0),
        1 => ("C", 1),
        2 => ("D", 0),
        3 => ("D", 1),
        4 => ("E", 0),
        5 => ("F", 0),
        6 => ("F", 1),
        7 => ("G", 0),
        8 => ("G", 1),
        9 => ("A", 0),
        10 => ("B", -1),
        _ => ("B", 0),
    }
}

fn xml_escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

/// Synthesize a copyright-free 8-bar D-major musical demo (`D | G/D | A7 | Bm7 | G | D/F# | Em7 | A`)
/// with real bass, kick/snare/hat transients, warm chord pads, and centered melody line.
pub fn synthesize_demo_song(sample_rate: u32, bpm: u32) -> (Vec<f32>, Vec<f32>, Vec<ChordMeasure>) {
    let sr = sample_rate.max(8_000) as f32;
    let bar_s = (60.0 / bpm.max(60) as f32) * 2.0; // 8 compact bars (~10.4 s @ 92 BPM) for low-RAM startup
    let prog = [
        ("D", 2usize, "", "I", 50.0, 62.0),
        ("G/D", 7, "", "IV", 50.0, 67.0),
        ("A7", 9, "7", "V7", 45.0, 64.0),
        ("Bm7", 11, "m7", "vi7", 47.0, 62.0),
        ("G", 7, "", "IV", 43.0, 67.0),
        ("D/F#", 2, "", "I/3", 42.0, 66.0),
        ("Em7", 4, "m7", "ii7", 40.0, 64.0),
        ("A", 9, "", "V", 45.0, 61.0),
    ];

    let total_samples = (bar_s * prog.len() as f32 * sr) as usize;
    let mut left = vec![0.0_f32; total_samples];
    let mut right = vec![0.0_f32; total_samples];
    let mut chords = Vec::with_capacity(prog.len());
    let mut rng: u32 = 0xCAFE_BABE;
    let mut noise = || {
        rng ^= rng << 13;
        rng ^= rng >> 17;
        rng ^= rng << 5;
        (rng as f32 / u32::MAX as f32) * 2.0 - 1.0
    };

    let midi_hz = |m: f32| 440.0 * 2.0_f32.powf((m - 69.0) / 12.0);
    let mut p_bass = 0.0_f32;
    let mut p_mel = 0.0_f32;
    let mut p_pad = [0.0_f32; 4];

    for (bi, &(sym, root_pc, qual, deg, bass_m, mel_m)) in prog.iter().enumerate() {
        let start = (bi as f32 * bar_s * sr) as usize;
        let end = (((bi + 1) as f32 * bar_s * sr) as usize).min(total_samples);
        let voicing = lookup_voicing(sym, deg);
        chords.push(ChordMeasure {
            bar_index: bi + 1,
            symbol: sym.to_string(),
            root_pc,
            quality: qual.to_string(),
            degree: deg.to_string(),
            start_s: start as f32 / sr,
            end_s: end as f32 / sr,
        });

        let bass_hz = midi_hz(bass_m);
        for i in start..end {
            let t_bar = (i - start) as f32 / sr;
            let beat_f = t_bar / (bar_s / 4.0);
            let beat_idx = beat_f.floor() as usize;
            let beat_pos = beat_f.fract();

            // Bass (mono low-end)
            let bass_env = (-beat_pos * 2.8).exp() * 0.8 + 0.15;
            let bass = ((p_bass * TAU).sin() * 0.85 + (p_bass * 2.0 * TAU).sin() * 0.15) * bass_env * 0.28;
            p_bass = (p_bass + bass_hz / sr).fract();

            // Kick on beats 0 & 2, snare/clap on 1 & 3, subtle hat
            let kick = if beat_idx % 2 == 0 {
                let kf = 55.0 + 110.0 * (-beat_pos * 24.0).exp();
                (beat_pos * TAU * kf * 0.25).sin() * (-beat_pos * 14.0).exp() * 0.34
            } else {
                0.0
            };
            let snare = if beat_idx % 2 == 1 {
                noise() * (-beat_pos * 19.0).exp() * 0.16
            } else {
                noise() * (-((beat_pos * 2.0).fract()) * 32.0).exp() * 0.05
            };

            // Centered melody line (vocal) with phrasing breath
            let phrase = if bi == 2 || bi == 6 {
                ((t_bar / bar_s) * std::f32::consts::PI).sin().powi(2) * 0.55
            } else {
                ((t_bar / bar_s) * std::f32::consts::PI).sin().max(0.0) * 0.9
            };
            let mel_hz = midi_hz(mel_m + if beat_idx >= 2 { 2.0 } else { 0.0 });
            let mel = ((p_mel * TAU).sin() * 0.72 + (p_mel * 2.0 * TAU).sin() * 0.22) * phrase * 0.20;
            p_mel = (p_mel + mel_hz / sr).fract();

            // Stereo wide chord pad ("Autres")
            let mut pad_l = 0.0_f32;
            let mut pad_r = 0.0_f32;
            for (k, &m) in voicing.piano_midi.iter().take(4).enumerate() {
                let f = midi_hz(m as f32);
                let s = (p_pad[k] * TAU).sin() * 0.065;
                if k % 2 == 0 {
                    pad_l += s * 1.25;
                    pad_r += s * 0.55;
                } else {
                    pad_l += s * 0.55;
                    pad_r += s * 1.25;
                }
                p_pad[k] = (p_pad[k] + f / sr).fract();
            }

            left[i] = (bass + kick + snare + mel + pad_l).clamp(-0.92, 0.92);
            right[i] = (bass + kick + snare + mel + pad_r).clamp(-0.92, 0.92);
        }
    }

    (left, right, chords)
}

/// Synthesize a copyright-free guitar bridge arpeggio demo for the A–B Looper.
pub fn synthesize_demo_guitar_loop(sample_rate: u32) -> (Vec<f32>, Vec<f32>) {
    let sr = sample_rate.max(8_000) as f32;
    let dur_s = 6.0;
    let total = (dur_s * sr) as usize;
    let mut l = vec![0.0_f32; total];
    let mut r = vec![0.0_f32; total];
    let notes = [293.66_f32, 369.99, 440.0, 587.33, 493.88, 440.0, 369.99, 329.63]; // D major arpeggio
    let note_s = 0.375;
    let mut phase = 0.0_f32;
    for i in 0..total {
        let t = i as f32 / sr;
        let idx = ((t / note_s).floor() as usize) % notes.len();
        let nt = (t / note_s).fract();
        let f = notes[idx];
        let env = (nt * 45.0).min(1.0) * (-nt * 4.2).exp();
        let sig = ((phase * TAU).sin() * 0.60
            + (phase * 2.0 * TAU).sin() * 0.25
            + (phase * 3.0 * TAU).sin() * 0.12)
            * env
            * 0.38;
        phase = (phase + f / sr).fract();
        let pan = 0.5 + 0.18 * (idx as f32 * 0.9).sin();
        l[i] = sig * (1.0 - pan * 0.4);
        r[i] = sig * (0.6 + pan * 0.4);
    }
    (l, r)
}
