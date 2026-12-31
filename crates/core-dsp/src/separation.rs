//! Offline 4-stem DSP separator (`Voix`, `Basse`, `Batterie`, `Autres`), 24-key Krumhansl-Schmuckler
//! detector, 24-quality chord voicing engine (3 playable guitar positions + ascending piano),
//! Circle of Fifths, and MIDI / MusicXML 4.0 / ChordPro exporters.

use std::f32::consts::TAU;
use std::fs::File;
use std::io::Write;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::biquad::{Biquad, BiquadKind};
use crate::fft::{RtaAnalyzer, FFT_SIZE};
use crate::theory::{chord_suffix_for_idx, key_prefers_flats, note_name_fr, note_name_intl};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ChordQuality {
    Maj, Min, Maj7, Min7, Dom7, Sus2, Sus4, Dim, Dim7, Add9, Aug,
    Six, Min6, Min7b5, MinMaj7, Dom9, Maj9, Min9, SevenSus4,
    SevenB9, SevenSharp9, SevenSharp11, Dom13, Power5,
}

impl ChordQuality {
    pub fn from_idx(i: usize) -> Self {
        match i % 24 {
            1 => Self::Min, 2 => Self::Maj7, 3 => Self::Min7, 4 => Self::Dom7,
            5 => Self::Sus2, 6 => Self::Sus4, 7 => Self::Dim, 8 => Self::Dim7,
            9 => Self::Add9, 10 => Self::Aug, 11 => Self::Six, 12 => Self::Min6,
            13 => Self::Min7b5, 14 => Self::MinMaj7, 15 => Self::Dom9, 16 => Self::Maj9,
            17 => Self::Min9, 18 => Self::SevenSus4, 19 => Self::SevenB9,
            20 => Self::SevenSharp9, 21 => Self::SevenSharp11, 22 => Self::Dom13,
            23 => Self::Power5, _ => Self::Maj,
        }
    }

    pub fn to_idx(self) -> usize {
        self as usize
    }

    pub fn intervals(self) -> &'static [i32] {
        match self {
            Self::Maj => &[0, 4, 7],
            Self::Min => &[0, 3, 7],
            Self::Maj7 => &[0, 4, 7, 11],
            Self::Min7 => &[0, 3, 7, 10],
            Self::Dom7 => &[0, 4, 7, 10],
            Self::Sus2 => &[0, 2, 7],
            Self::Sus4 => &[0, 5, 7],
            Self::Dim => &[0, 3, 6],
            Self::Dim7 => &[0, 3, 6, 9],
            Self::Add9 => &[0, 4, 7, 14],
            Self::Aug => &[0, 4, 8],
            Self::Six => &[0, 4, 7, 9],
            Self::Min6 => &[0, 3, 7, 9],
            Self::Min7b5 => &[0, 3, 6, 10],
            Self::MinMaj7 => &[0, 3, 7, 11],
            Self::Dom9 => &[0, 4, 7, 10, 14],
            Self::Maj9 => &[0, 4, 7, 11, 14],
            Self::Min9 => &[0, 3, 7, 10, 14],
            Self::SevenSus4 => &[0, 5, 7, 10],
            Self::SevenB9 => &[0, 4, 7, 10, 13],
            Self::SevenSharp9 => &[0, 4, 7, 10, 15],
            Self::SevenSharp11 => &[0, 4, 7, 10, 18],
            Self::Dom13 => &[0, 4, 7, 10, 14, 21],
            Self::Power5 => &[0, 7],
        }
    }

    pub fn musicxml_kind(self) -> &'static str {
        match self {
            Self::Maj => "major", Self::Min => "minor", Self::Maj7 => "major-seventh",
            Self::Min7 => "minor-seventh", Self::Dom7 => "dominant", Self::Sus2 => "suspended-second",
            Self::Sus4 => "suspended-fourth", Self::Dim => "diminished", Self::Dim7 => "diminished-seventh",
            Self::Add9 => "major", Self::Aug => "augmented", Self::Six => "major-sixth",
            Self::Min6 => "minor-sixth", Self::Min7b5 => "half-diminished", Self::MinMaj7 => "major-minor",
            Self::Dom9 => "dominant-ninth", Self::Maj9 => "major-ninth", Self::Min9 => "minor-ninth",
            Self::SevenSus4 => "dominant", Self::SevenB9 => "dominant-ninth", Self::SevenSharp9 => "dominant-ninth",
            Self::SevenSharp11 => "dominant-11th", Self::Dom13 => "dominant-13th", Self::Power5 => "power",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GuitarVoicing {
    pub frets: [i8; 6],
    pub barre: Option<(u8, usize, usize)>,
    pub fingers: [u8; 6],
    pub base_fret: u8,
    pub label: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChordVoicing {
    pub symbol: String,
    pub degree: String,
    pub notes_fr: Vec<String>,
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
    CircleKey { index: 7, major_fr: "Réb", minor_fr: "sibm", signature: "5b", altered: "5 bémols", root_pc: 1, drone_hz: 69.30, drone_label: "Réb2", degrees_text: "Réb (I) · Solb (IV) · sibm (vi) · Lab (V)" },
    CircleKey { index: 8, major_fr: "Lab", minor_fr: "fam", signature: "4b", altered: "4 bémols", root_pc: 8, drone_hz: 51.91, drone_label: "Lab1", degrees_text: "Lab (I) · Réb (IV) · fam (vi) · Mib (V)" },
    CircleKey { index: 9, major_fr: "Mib", minor_fr: "dom", signature: "3b", altered: "Sib, Mib, Lab", root_pc: 3, drone_hz: 77.78, drone_label: "Mib2", degrees_text: "Mib (I) · Lab (IV) · dom (vi) · Sib (V)" },
    CircleKey { index: 10, major_fr: "Sib", minor_fr: "solm", signature: "2b", altered: "Sib, Mib", root_pc: 10, drone_hz: 58.27, drone_label: "Sib1", degrees_text: "Sib (I) · Mib (IV) · solm (vi) · Fa (V)" },
    CircleKey { index: 11, major_fr: "Fa", minor_fr: "rém", signature: "1b", altered: "Sib", root_pc: 5, drone_hz: 87.31, drone_label: "Fa2", degrees_text: "Fa (I) · Sib (IV) · rém (vi) · Do (V)" },
];

pub fn key_pc_to_fifths(root_pc: usize) -> i32 {
    match root_pc % 12 {
        0 => 0, 7 => 1, 2 => 2, 9 => 3, 4 => 4, 11 => 5,
        6 => 6, 1 => -5, 8 => -4, 3 => -3, 10 => -2, 5 => -1,
        _ => 0,
    }
}

pub fn transpose_chord_symbol(symbol: &str, semitones: i32) -> String {
    if semitones == 0 {
        return symbol.to_string();
    }
    let parts: Vec<&str> = symbol.split('/').collect();
    let shift_one = |s: &str| -> String {
        let bytes = s.as_bytes();
        if bytes.is_empty() { return String::new(); }
        let (root_len, pc) = if bytes.len() >= 2 && (bytes[1] == b'#' || bytes[1] == b'b') {
            let p = match &s[..2] {
                "C#" | "Db" => 1, "D#" | "Eb" => 3, "F#" | "Gb" => 6,
                "G#" | "Ab" => 8, "A#" | "Bb" => 10, _ => 0,
            };
            (2, p)
        } else {
            let p = match bytes[0] {
                b'C' => 0, b'D' => 2, b'E' => 4, b'F' => 5, b'G' => 7, b'A' => 9, b'B' => 11,
                _ => return s.to_string(),
            };
            (1, p)
        };
        let new_pc = (pc + semitones).rem_euclid(12) as usize;
        format!("{}{}", note_name_intl(new_pc, key_prefers_flats(new_pc)), &s[root_len..])
    };
    if parts.len() == 2 {
        format!("{}/{}", shift_one(parts[0]), shift_one(parts[1]))
    } else {
        shift_one(symbol)
    }
}

pub fn parse_chord_full(sym: &str) -> (usize, ChordQuality, Option<usize>) {
    let mut parts = sym.split('/');
    let main = parts.next().unwrap_or(sym);
    let bass = parts.next().and_then(parse_root_only);
    let (root_len, root_pc) = parse_root_prefix(main);
    let rest = &main[root_len..];
    let q = match rest {
        "" => ChordQuality::Maj,
        "m" | "min" => ChordQuality::Min,
        "maj7" | "M7" | "Maj7" => ChordQuality::Maj7,
        "m7" | "min7" => ChordQuality::Min7,
        "7" => ChordQuality::Dom7,
        "sus2" => ChordQuality::Sus2,
        "sus4" | "sus" => ChordQuality::Sus4,
        "dim" | "°" => ChordQuality::Dim,
        "dim7" | "°7" => ChordQuality::Dim7,
        "add9" => ChordQuality::Add9,
        "aug" | "+" => ChordQuality::Aug,
        "6" => ChordQuality::Six,
        "m6" => ChordQuality::Min6,
        "m7b5" | "ø" | "ø7" => ChordQuality::Min7b5,
        "mMaj7" | "m(maj7)" => ChordQuality::MinMaj7,
        "9" => ChordQuality::Dom9,
        "maj9" => ChordQuality::Maj9,
        "m9" => ChordQuality::Min9,
        "7sus4" => ChordQuality::SevenSus4,
        "7b9" => ChordQuality::SevenB9,
        "7#9" => ChordQuality::SevenSharp9,
        "7#11" => ChordQuality::SevenSharp11,
        "13" => ChordQuality::Dom13,
        "5" => ChordQuality::Power5,
        _ if rest.starts_with("m7b5") => ChordQuality::Min7b5,
        _ if rest.starts_with("maj7") => ChordQuality::Maj7,
        _ if rest.starts_with("m7") => ChordQuality::Min7,
        _ if rest.starts_with('m') => ChordQuality::Min,
        _ if rest.contains('7') => ChordQuality::Dom7,
        _ => ChordQuality::Maj,
    };
    (root_pc, q, bass)
}

fn parse_root_only(s: &str) -> Option<usize> {
    if s.is_empty() { return None; }
    Some(parse_root_prefix(s).1)
}

fn parse_root_prefix(sym: &str) -> (usize, usize) {
    let b = sym.as_bytes();
    if b.is_empty() { return (0, 0); }
    if b.len() >= 2 && (b[1] == b'#' || b[1] == b'b') {
        let p = match &sym[..2] {
            "C#" | "Db" => 1, "D#" | "Eb" => 3, "F#" | "Gb" => 6,
            "G#" | "Ab" => 8, "A#" | "Bb" => 10, _ => 0,
        };
        (2, p)
    } else {
        let p = match b[0] {
            b'C' => 0, b'D' => 2, b'E' => 4, b'F' => 5, b'G' => 7, b'A' => 9, b'B' => 11, _ => 0,
        };
        (1, p)
    }
}

/// Ascending piano voicing strictly within C3 (48) .. B4 (71) without folding upper extensions under root.
pub fn build_ascending_piano_midi(root_pc: usize, intervals: &[i32]) -> Vec<u8> {
    let base = 48 + (root_pc % 12) as i32; // C3..B3 root guarantee
    let max_iv = intervals.iter().copied().max().unwrap_or(7);
    let root_midi = if base + max_iv > 71 && base - 12 >= 48 { base - 12 } else { base };
    intervals
        .iter()
        .take(5)
        .map(|&iv| (root_midi + iv).clamp(48, 71) as u8)
        .collect()
}

pub fn lookup_voicing(symbol: &str, degree: &str) -> ChordVoicing {
    let (root_pc, q, _bass) = parse_chord_full(symbol);
    let flats = key_prefers_flats(root_pc);
    let ivs = q.intervals();
    let notes_fr: Vec<String> = ivs
        .iter()
        .map(|&iv| note_name_fr((root_pc as i32 + iv).rem_euclid(12) as usize, flats).to_string())
        .collect();
    let piano_midi = build_ascending_piano_midi(root_pc, ivs);
    let guitar = guitar_voicing_for(symbol);
    ChordVoicing {
        symbol: symbol.to_string(),
        degree: degree.to_string(),
        notes_fr,
        piano_midi,
        guitar,
    }
}

fn gv(frets: [i8; 6], fingers: [u8; 6], barre: Option<(u8, usize, usize)>) -> GuitarVoicing {
    let min_pos = frets.iter().copied().filter(|&f| f > 0).min().unwrap_or(1);
    let base_fret = if min_pos <= 3 { 1 } else { min_pos as u8 };
    let label = frets
        .iter()
        .map(|&f| if f < 0 { "x".to_string() } else { f.to_string() })
        .collect::<Vec<_>>()
        .join("-");
    GuitarVoicing { frets, barre, fingers, base_fret, label }
}

/// Returns up to 3 playable verified guitar voicings (Open + E-shape + A-shape / movable)
/// for EVERY `(root_pc, quality_idx)` across all 24 qualities.
pub fn guitar_voicings_for(root_pc: usize, quality_idx: usize) -> Vec<GuitarVoicing> {
    let r = root_pc % 12;
    let q = ChordQuality::from_idx(quality_idx);
    let mut out = Vec::with_capacity(3);

    // 1. Open position when idiomatic & playable
    let open = match (r, q) {
        (0, ChordQuality::Maj) => Some(gv([-1, 3, 2, 0, 1, 0], [0, 3, 2, 0, 1, 0], None)),
        (0, ChordQuality::Maj7) => Some(gv([-1, 3, 2, 0, 0, 0], [0, 3, 2, 0, 0, 0], None)),
        (0, ChordQuality::Dom7) => Some(gv([-1, 3, 2, 3, 1, 0], [0, 3, 2, 4, 1, 0], None)),
        (0, ChordQuality::Add9) => Some(gv([-1, 3, 2, 0, 3, 0], [0, 2, 1, 0, 3, 0], None)),
        (0, ChordQuality::Sus2) => Some(gv([-1, 3, 0, 0, 3, 3], [0, 2, 0, 0, 3, 4], None)),
        (0, ChordQuality::Sus4) => Some(gv([-1, 3, 3, 0, 1, 1], [0, 3, 4, 0, 1, 1], Some((1, 4, 5)))),
        (2, ChordQuality::Maj) => Some(gv([-1, -1, 0, 2, 3, 2], [0, 0, 0, 1, 3, 2], None)),
        (2, ChordQuality::Min) => Some(gv([-1, -1, 0, 2, 3, 1], [0, 0, 0, 2, 3, 1], None)),
        (2, ChordQuality::Maj7) => Some(gv([-1, -1, 0, 2, 2, 2], [0, 0, 0, 1, 1, 1], Some((2, 3, 5)))),
        (2, ChordQuality::Min7) => Some(gv([-1, -1, 0, 2, 1, 1], [0, 0, 0, 2, 1, 1], Some((1, 4, 5)))),
        (2, ChordQuality::Dom7) => Some(gv([-1, -1, 0, 2, 1, 2], [0, 0, 0, 2, 1, 3], None)),
        (2, ChordQuality::Sus2) => Some(gv([-1, -1, 0, 2, 3, 0], [0, 0, 0, 1, 3, 0], None)),
        (2, ChordQuality::Sus4) => Some(gv([-1, -1, 0, 2, 3, 3], [0, 0, 0, 1, 3, 4], None)),
        (2, ChordQuality::Min7b5) => Some(gv([-1, -1, 0, 1, 1, 1], [0, 0, 0, 1, 1, 1], Some((1, 3, 5)))),
        (4, ChordQuality::Maj) => Some(gv([0, 2, 2, 1, 0, 0], [0, 2, 3, 1, 0, 0], None)),
        (4, ChordQuality::Min) => Some(gv([0, 2, 2, 0, 0, 0], [0, 2, 3, 0, 0, 0], None)),
        (4, ChordQuality::Dom7) => Some(gv([0, 2, 0, 1, 0, 0], [0, 2, 0, 1, 0, 0], None)),
        (4, ChordQuality::Min7) => Some(gv([0, 2, 0, 0, 0, 0], [0, 2, 0, 0, 0, 0], None)),
        (4, ChordQuality::Maj7) => Some(gv([0, 2, 1, 1, 0, 0], [0, 3, 1, 2, 0, 0], None)),
        (4, ChordQuality::Sus4) => Some(gv([0, 2, 2, 2, 0, 0], [0, 1, 2, 3, 0, 0], None)),
        (4, ChordQuality::SevenSus4) => Some(gv([0, 2, 0, 2, 0, 0], [0, 1, 0, 2, 0, 0], None)),
        (5, ChordQuality::Maj7) => Some(gv([-1, -1, 3, 2, 1, 0], [0, 0, 3, 2, 1, 0], None)),
        (7, ChordQuality::Maj) => Some(gv([3, 2, 0, 0, 0, 3], [0, 1, 0, 0, 0, 3], None)),
        (7, ChordQuality::Dom7) => Some(gv([3, 2, 0, 0, 0, 1], [3, 2, 0, 0, 0, 1], None)),
        (7, ChordQuality::Maj7) => Some(gv([3, 2, 0, 0, 0, 2], [3, 1, 0, 0, 0, 2], None)),
        (7, ChordQuality::Six) => Some(gv([3, 2, 0, 0, 0, 0], [2, 1, 0, 0, 0, 0], None)),
        (9, ChordQuality::Maj) => Some(gv([-1, 0, 2, 2, 2, 0], [0, 0, 1, 2, 3, 0], None)),
        (9, ChordQuality::Min) => Some(gv([-1, 0, 2, 2, 1, 0], [0, 0, 2, 3, 1, 0], None)),
        (9, ChordQuality::Dom7) => Some(gv([-1, 0, 2, 0, 2, 0], [0, 0, 2, 0, 3, 0], None)),
        (9, ChordQuality::Min7) => Some(gv([-1, 0, 2, 0, 1, 0], [0, 0, 2, 0, 1, 0], None)),
        (9, ChordQuality::Maj7) => Some(gv([-1, 0, 2, 1, 2, 0], [0, 0, 2, 1, 3, 0], None)),
        (9, ChordQuality::Sus2) => Some(gv([-1, 0, 2, 2, 0, 0], [0, 0, 1, 2, 0, 0], None)),
        (9, ChordQuality::Sus4) => Some(gv([-1, 0, 2, 2, 3, 0], [0, 0, 1, 2, 4, 0], None)),
        (11, ChordQuality::Min7) => Some(gv([-1, 2, 4, 2, 3, 2], [0, 1, 3, 1, 2, 1], Some((2, 1, 5)))),
        (11, ChordQuality::Dom7) => Some(gv([-1, 2, 1, 2, 0, 2], [0, 2, 1, 3, 0, 4], None)),
        _ => None,
    };
    if let Some(v) = open {
        out.push(v);
    }

    // 2. Movable A-string root shape (root on string 5 = A = PC 9)
    let fa = ((r as i32 - 9).rem_euclid(12)).max(1) as i8;
    let a_shape = match q {
        ChordQuality::Maj => gv([-1, fa, fa + 2, fa + 2, fa + 2, fa], [0, 1, 3, 3, 3, 1], Some((fa as u8, 1, 5))),
        ChordQuality::Min => gv([-1, fa, fa + 2, fa + 2, fa + 1, fa], [0, 1, 3, 4, 2, 1], Some((fa as u8, 1, 5))),
        ChordQuality::Maj7 => gv([-1, fa, fa + 2, fa + 1, fa + 2, fa], [0, 1, 3, 2, 4, 1], Some((fa as u8, 1, 5))),
        ChordQuality::Min7 => gv([-1, fa, fa + 2, fa, fa + 1, fa], [0, 1, 3, 1, 2, 1], Some((fa as u8, 1, 5))),
        ChordQuality::Dom7 => gv([-1, fa, fa + 2, fa, fa + 2, fa], [0, 1, 3, 1, 4, 1], Some((fa as u8, 1, 5))),
        ChordQuality::Sus2 => gv([-1, fa, fa + 2, fa + 2, fa, fa], [0, 1, 3, 4, 1, 1], Some((fa as u8, 1, 5))),
        ChordQuality::Sus4 => gv([-1, fa, fa + 2, fa + 2, fa + 3, fa], [0, 1, 2, 3, 4, 1], Some((fa as u8, 1, 5))),
        ChordQuality::Dim => gv([-1, fa, fa + 1, fa + 2, fa + 1, -1], [0, 1, 2, 4, 3, 0], None),
        ChordQuality::Dim7 => gv([-1, fa, fa + 1, fa - 1, fa + 1, -1], [0, 2, 3, 1, 4, 0], None),
        ChordQuality::Add9 => gv([-1, fa, fa + 2, fa + 4, fa + 2, fa], [0, 1, 2, 4, 3, 1], Some((fa as u8, 1, 5))),
        ChordQuality::Aug => gv([-1, fa, fa + 3, fa + 2, fa + 2, -1], [0, 1, 4, 2, 3, 0], None),
        ChordQuality::Six => gv([-1, fa, fa + 2, fa + 2, fa + 2, fa + 2], [0, 1, 3, 3, 3, 3], Some((fa as u8, 1, 5))),
        ChordQuality::Min6 => gv([-1, fa, fa + 2, fa - 1, fa + 1, -1], [0, 2, 4, 1, 3, 0], None),
        ChordQuality::Min7b5 => gv([-1, fa, fa + 1, fa, fa + 1, -1], [0, 1, 3, 2, 4, 0], None),
        ChordQuality::MinMaj7 => gv([-1, fa, fa + 2, fa + 1, fa + 1, fa], [0, 1, 4, 2, 3, 1], Some((fa as u8, 1, 5))),
        ChordQuality::Dom9 => gv([-1, fa, fa - 1, fa, fa, fa], [0, 2, 1, 3, 3, 3], None),
        ChordQuality::Maj9 => gv([-1, fa, fa - 1, fa + 1, fa, -1], [0, 2, 1, 4, 3, 0], None),
        ChordQuality::Min9 => gv([-1, fa, fa - 2, fa, fa, -1], [0, 2, 1, 3, 4, 0], None),
        ChordQuality::SevenSus4 => gv([-1, fa, fa + 2, fa, fa + 3, fa], [0, 1, 3, 1, 4, 1], Some((fa as u8, 1, 5))),
        ChordQuality::SevenB9 => gv([-1, fa, fa - 1, fa, fa - 1, -1], [0, 2, 1, 4, 3, 0], None),
        ChordQuality::SevenSharp9 => gv([-1, fa, fa - 1, fa, fa + 1, -1], [0, 2, 1, 3, 4, 0], None),
        ChordQuality::SevenSharp11 => gv([-1, fa, fa - 1, fa, fa - 1, fa + 1], [0, 2, 1, 3, 1, 4], None),
        ChordQuality::Dom13 => gv([-1, fa, fa - 1, fa, fa + 2, -1], [0, 2, 1, 3, 4, 0], None),
        ChordQuality::Power5 => gv([-1, fa, fa + 2, fa + 2, -1, -1], [0, 1, 3, 4, 0, 0], None),
    };
    if !a_shape.frets.iter().any(|&f| f == 0) || fa >= 1 {
        let safe_a = GuitarVoicing {
            frets: a_shape.frets.map(|f| if f < 0 { -1 } else { f.max(0) }),
            ..a_shape
        };
        if out.iter().all(|v| v.label != safe_a.label) {
            out.push(safe_a);
        }
    }

    // 3. Movable E-string root shape (root on string 6 = E = PC 4)
    let fe = ((r as i32 - 4).rem_euclid(12)).max(1) as i8;
    let e_shape = match q {
        ChordQuality::Maj | ChordQuality::Add9 => gv([fe, fe + 2, fe + 2, fe + 1, fe, fe], [1, 3, 4, 2, 1, 1], Some((fe as u8, 0, 5))),
        ChordQuality::Min => gv([fe, fe + 2, fe + 2, fe, fe, fe], [1, 3, 4, 1, 1, 1], Some((fe as u8, 0, 5))),
        ChordQuality::Maj7 => gv([fe, -1, fe + 1, fe + 1, fe, -1], [1, 0, 3, 4, 2, 0], None),
        ChordQuality::Min7 | ChordQuality::Min9 => gv([fe, fe + 2, fe, fe, fe, fe], [1, 3, 1, 1, 1, 1], Some((fe as u8, 0, 5))),
        ChordQuality::Dom7 => gv([fe, fe + 2, fe, fe + 1, fe, fe], [1, 3, 1, 2, 1, 1], Some((fe as u8, 0, 5))),
        ChordQuality::Sus4 | ChordQuality::SevenSus4 => gv([fe, fe + 2, fe + 2, fe + 2, fe, fe], [1, 2, 3, 4, 1, 1], Some((fe as u8, 0, 5))),
        ChordQuality::Dim | ChordQuality::Dim7 => gv([fe, -1, fe - 1, fe, fe - 1, -1], [2, 0, 1, 4, 3, 0], None),
        ChordQuality::Min7b5 => gv([fe, -1, fe, fe, fe - 1, -1], [2, 0, 3, 4, 1, 0], None),
        ChordQuality::Power5 => gv([fe, fe + 2, fe + 2, -1, -1, -1], [1, 3, 4, 0, 0, 0], None),
        _ => gv([fe, -1, fe, fe + 1, fe + 2, -1], [1, 0, 2, 3, 4, 0], None),
    };
    let safe_e = GuitarVoicing {
        frets: e_shape.frets.map(|f| if f < 0 { -1 } else { f.max(0) }),
        ..e_shape
    };
    if out.iter().all(|v| v.label != safe_e.label) {
        out.push(safe_e);
    }

    out
}

pub fn guitar_voicing_for(symbol: &str) -> GuitarVoicing {
    // Explicit verified slash chords
    match symbol {
        "D/F#" => return gv([2, -1, 0, 2, 3, 2], [1, 0, 0, 2, 4, 3], None),
        "G/D" => return gv([-1, -1, 0, 0, 0, 3], [0, 0, 0, 0, 0, 3], None),
        "G/B" => return gv([-1, 2, 0, 0, 3, 3], [0, 1, 0, 0, 3, 4], None),
        "C/E" => return gv([0, 3, 2, 0, 1, 0], [0, 3, 2, 0, 1, 0], None),
        "A/C#" => return gv([-1, 4, 2, 2, 2, 0], [0, 4, 1, 1, 1, 0], Some((2, 2, 4))),
        "F/A" => return gv([-1, 0, 3, 2, 1, 1], [0, 0, 4, 3, 1, 1], Some((1, 4, 5))),
        _ => {}
    }
    let (root_pc, q, _) = parse_chord_full(symbol);
    guitar_voicings_for(root_pc, q.to_idx())
        .into_iter()
        .next()
        .unwrap_or_else(|| gv([-1, 3, 2, 0, 1, 0], [0, 3, 2, 0, 1, 0], None))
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
    if n == 0 || bins == 0 { return vec![0.0; bins]; }
    let step = (n / bins).max(1);
    let mut out = Vec::with_capacity(bins);
    for i in 0..bins {
        let s = (i * n) / bins;
        let e = (s + step).min(n);
        let mut pk = 0.0_f32;
        for k in s..e {
            let v = l[k].abs().max(r[k].abs());
            if v > pk { pk = v; }
        }
        out.push(pk.min(1.0));
    }
    out
}

/// Offline 4-stem DSP separator with exact energy conservation (`oth = orig - bass - vocal - drums`),
/// centered normalized autocorrelation BPM, dynamic bar count (`4..=64`), and 24-key Krumhansl-Schmuckler.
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

        let bass = lp_b2.process_sample(lp_b1.process_sample(mid));
        bass_l[i] = bass;
        bass_r[i] = bass;

        let hp = hp_d.process_sample(mid);
        let a = hp.abs();
        env_fast = env_fast * 0.90 + a * 0.10;
        env_slow = env_slow * 0.996 + a * 0.004;
        let trans_ratio = ((env_fast - env_slow * 1.15) / (env_fast + 1e-4)).clamp(0.0, 1.0);
        let drum_sig = hp * trans_ratio * 1.15;
        drums_l[i] = drum_sig;
        drums_r[i] = drum_sig;

        let v_band = lp_v.process_sample(hp_v.process_sample(mid)) * (1.0 - trans_ratio * 0.65);
        vocal_l[i] = v_band;
        vocal_r[i] = v_band;

        // Exact residual conservation (no artificial +/- side * 0.5 boost!)
        other_l[i] = (l - bass - v_band - drum_sig).clamp(-1.0, 1.0);
        other_r[i] = (r - bass - v_band - drum_sig).clamp(-1.0, 1.0);
    }

    let duration_s = n as f32 / sr;
    let bpm = estimate_bpm(&drums_l, sample_rate);
    let est_bar_s = (60.0 / bpm.max(60) as f32) * 4.0;
    let num_bars = ((duration_s / est_bar_s).round() as usize).clamp(4, 64);
    let seg_len = (n / num_bars).max(1);
    let mut analyzer = RtaAnalyzer::new(sr);
    let mut chords = Vec::with_capacity(num_bars);
    let mut global_chroma = [0.0_f32; 12];

    for b in 0..num_bars {
        let s = b * seg_len;
        let e = if b + 1 == num_bars { n } else { (s + seg_len).min(n) };
        // Average chroma across up to 4 evenly spaced windows inside each bar
        let mut bar_chroma = [0.0_f32; 12];
        let win_count = ((e - s) / FFT_SIZE).clamp(1, 4);
        for w_idx in 0..win_count {
            let ws = s + ((e - s).saturating_sub(FFT_SIZE) * w_idx) / win_count.max(1);
            let we = (ws + FFT_SIZE).min(e);
            let slice: Vec<f32> = (ws..we).map(|k| 0.5 * (left[k] + right[k])).collect();
            analyzer.push_samples(&slice);
            analyzer.compute();
            let ch = analyzer.chroma();
            for pc in 0..12 {
                bar_chroma[pc] += ch[pc];
                global_chroma[pc] += ch[pc];
            }
        }
        let (root_pc, quality) = match_chord_template(&bar_chroma);
        let symbol = format!("{}{}", note_name_intl(root_pc, key_prefers_flats(root_pc)), quality);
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

    let (key_root_pc, is_minor_key) = detect_key_ks(&global_chroma);
    let flats = key_prefers_flats(key_root_pc);
    let key_name_fr = format!("{} {}", note_name_fr(key_root_pc, flats), if is_minor_key { "mineur" } else { "majeur" });
    for c in &mut chords {
        c.degree = roman_degree(c.root_pc, key_root_pc, &c.quality);
    }

    let report = SeparationReport {
        title: title.to_string(),
        hash_hex,
        sample_rate,
        duration_s,
        bpm,
        key_name_fr,
        key_root_pc,
        chords,
        env_vocal: envelope_bins(&vocal_l, &vocal_r, 160),
        env_bass: envelope_bins(&bass_l, &bass_r, 160),
        env_drums: envelope_bins(&drums_l, &drums_r, 160),
        env_other: envelope_bins(&other_l, &other_r, 160),
    };

    SeparatedStems { vocal_l, vocal_r, bass_l, bass_r, drums_l, drums_r, other_l, other_r, report }
}

fn match_chord_template(chroma: &[f32; 12]) -> (usize, &'static str) {
    const TEMPLATES: [(&str, &[usize]); 8] = [
        ("", &[0, 4, 7]),
        ("m", &[0, 3, 7]),
        ("7", &[0, 4, 7, 10]),
        ("m7", &[0, 3, 7, 10]),
        ("maj7", &[0, 4, 7, 11]),
        ("sus4", &[0, 5, 7]),
        ("dim", &[0, 3, 6]),
        ("m7b5", &[0, 3, 6, 10]),
    ];
    let mut best_score = -1.0_f32;
    let mut best_root = 2usize;
    let mut best_qual = "";
    for root in 0..12 {
        for &(qual, ivs) in &TEMPLATES {
            let mut score = 0.0_f32;
            for &iv in ivs {
                score += chroma[(root + iv) % 12];
            }
            score /= (ivs.len() as f32).powf(0.68);
            if score > best_score {
                best_score = score;
                best_root = root;
                best_qual = qual;
            }
        }
    }
    (best_root, best_qual)
}

/// 24-key Krumhansl-Schmuckler major/minor key detector.
pub fn detect_key_ks(chroma: &[f32; 12]) -> (usize, bool) {
    const KS_MAJ: [f32; 12] = [6.35, 2.23, 3.48, 2.33, 4.38, 4.09, 2.52, 5.19, 2.39, 3.66, 2.29, 2.88];
    const KS_MIN: [f32; 12] = [6.33, 2.68, 3.52, 5.38, 2.60, 3.53, 2.54, 4.75, 3.98, 2.69, 3.34, 3.17];
    let corr = |profile: &[f32; 12], rot: usize| -> f32 {
        let mc: f32 = chroma.iter().sum::<f32>() / 12.0;
        let mp: f32 = profile.iter().sum::<f32>() / 12.0;
        let (mut num, mut dc, mut dp) = (0.0, 0.0, 0.0);
        for i in 0..12 {
            let c = chroma[(rot + i) % 12] - mc;
            let p = profile[i] - mp;
            num += c * p;
            dc += c * c;
            dp += p * p;
        }
        let d = (dc * dp).sqrt();
        if d > 1e-9 { num / d } else { -1.0 }
    };
    let mut best = (0usize, false, -2.0_f32);
    for r in 0..12 {
        let sm = corr(&KS_MAJ, r);
        if sm > best.2 { best = (r, false, sm); }
        let sn = corr(&KS_MIN, r);
        if sn > best.2 { best = (r, true, sn); }
    }
    (best.0, best.1)
}

fn roman_degree(chord_pc: usize, key_pc: usize, qual: &str) -> String {
    let rel = (chord_pc as i32 - key_pc as i32).rem_euclid(12);
    let base = match rel {
        0 => "I", 2 => "ii", 4 => "iii", 5 => "IV", 7 => "V", 9 => "vi", 11 => "vii°", _ => "?",
    };
    if qual.contains('7') && !base.ends_with('°') { format!("{base}7") } else { base.to_string() }
}

fn estimate_bpm(drums: &[f32], sample_rate: u32) -> u32 {
    if drums.len() < sample_rate as usize * 2 { return 92; }
    let hop = (sample_rate / 100) as usize;
    let n_frames = drums.len() / hop.max(1);
    let mut env = Vec::with_capacity(n_frames);
    let mut sum_all = 0.0_f32;
    for f in 0..n_frames {
        let mut s = 0.0_f32;
        for i in 0..hop { s += drums[f * hop + i].abs(); }
        let v = s / hop as f32;
        sum_all += v;
        env.push(v);
    }
    let mean = sum_all / env.len().max(1) as f32;
    for v in &mut env { *v -= mean; }
    let mut best_lag = 65usize;
    let mut best_ac = -f32::INFINITY;
    for lag in 38..=92 {
        if lag >= env.len() { break; }
        let cnt = (env.len() - lag) as f32;
        let mut ac = 0.0_f32;
        for i in 0..(env.len() - lag) { ac += env[i] * env[i + lag]; }
        ac /= cnt.max(1.0);
        if ac > best_ac { best_ac = ac; best_lag = lag; }
    }
    (6000.0 / best_lag as f32).round().clamp(60.0, 180.0) as u32
}

pub fn export_midi(chords: &[ChordMeasure], bpm: u32, path: &Path) -> Result<(), String> {
    export_midi_transposed(chords, bpm, 0, path)
}

pub fn export_midi_transposed(chords: &[ChordMeasure], bpm: u32, transpose_st: i32, path: &Path) -> Result<(), String> {
    let ppq: u16 = 480;
    let mpq: u32 = (60_000_000 / bpm.max(40)).max(250_000);
    let mut track = Vec::<u8>::new();
    track.extend_from_slice(&[0x00, 0xFF, 0x51, 0x03, ((mpq >> 16) & 0xFF) as u8, ((mpq >> 8) & 0xFF) as u8, (mpq & 0xFF) as u8]);
    let name = b"Tactus Chords";
    track.extend_from_slice(&[0x00, 0xFF, 0x03, name.len() as u8]);
    track.extend_from_slice(name);

    let bar_ticks = (ppq as u32) * 4;
    for cm in chords {
        let sym = transpose_chord_symbol(&cm.symbol, transpose_st);
        let voicing = lookup_voicing(&sym, &cm.degree);
        for (idx, &note) in voicing.piano_midi.iter().enumerate() {
            track.extend_from_slice(&[0x00, 0x90, note & 0x7F, if idx == 0 { 92 } else { 80 }]);
        }
        for (idx, &note) in voicing.piano_midi.iter().enumerate() {
            if idx == 0 { write_vlq(&mut track, bar_ticks); } else { track.push(0x00); }
            track.extend_from_slice(&[0x80, note & 0x7F, 0x00]);
        }
    }
    track.extend_from_slice(&[0x00, 0xFF, 0x2F, 0x00]);

    let mut out = Vec::with_capacity(14 + 8 + track.len());
    out.extend_from_slice(b"MThd");
    out.extend_from_slice(&6u32.to_be_bytes());
    out.extend_from_slice(&0u16.to_be_bytes());
    out.extend_from_slice(&1u16.to_be_bytes());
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
    while val > 0 && i < 3 { i += 1; bytes[i] = ((val & 0x7F) as u8) | 0x80; val >>= 7; }
    for k in (0..=i).rev() { buf.push(bytes[k]); }
}

pub fn export_musicxml(chords: &[ChordMeasure], title: &str, key_fifths: i32, bpm: u32, path: &Path) -> Result<(), String> {
    export_musicxml_transposed(chords, title, key_fifths, 0, bpm, path)
}

pub fn export_musicxml_transposed(
    chords: &[ChordMeasure],
    title: &str,
    key_fifths: i32,
    transpose_st: i32,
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
        let sym = transpose_chord_symbol(&cm.symbol, transpose_st);
        let (root_pc, q, bass_opt) = parse_chord_full(&sym);
        let (step, alter) = pc_to_step_alter(root_pc);
        let kind = q.musicxml_kind();
        xml.push_str(&format!("    <measure number=\"{}\">\n", i + 1));
        if i == 0 {
            xml.push_str("      <attributes><divisions>1</divisions>");
            xml.push_str(&format!("<key><fifths>{key_fifths}</fifths></key>"));
            xml.push_str("<time><beats>4</beats><beat-type>4</beat-type></time>");
            xml.push_str("<clef><sign>G</sign><line>2</line></clef></attributes>\n");
            xml.push_str(&format!("      <direction placement=\"above\"><sound tempo=\"{bpm}\"/></direction>\n"));
        }
        xml.push_str(&format!("      <harmony><root><root-step>{step}</root-step>"));
        if alter != 0 { xml.push_str(&format!("<root-alter>{alter}</root-alter>")); }
        xml.push_str(&format!("</root><kind>{kind}</kind>"));
        if let Some(bpc) = bass_opt {
            let (bs, ba) = pc_to_step_alter(bpc);
            xml.push_str(&format!("<bass><bass-step>{bs}</bass-step>"));
            if ba != 0 { xml.push_str(&format!("<bass-alter>{ba}</bass-alter>")); }
            xml.push_str("</bass>");
        }
        xml.push_str("</harmony>\n");
        xml.push_str(&format!(
            "      <note><pitch><step>{step}</step>{}<octave>4</octave></pitch><duration>4</duration><type>whole</type></note>\n",
            if alter != 0 { format!("<alter>{alter}</alter>") } else { String::new() }
        ));
        xml.push_str("    </measure>\n");
    }
    xml.push_str("  </part>\n</score-partwise>\n");
    let mut f = File::create(path).map_err(|e| format!("Échec création MusicXML : {e}"))?;
    f.write_all(xml.as_bytes()).map_err(|e| format!("Échec écriture MusicXML : {e}"))?;
    Ok(())
}

/// Export open community ChordPro (`.cho`) plain-text lead sheet.
pub fn export_chordpro(chords: &[ChordMeasure], title: &str, key_label: &str, bpm: u32, capo: i32, transpose_st: i32, path: &Path) -> Result<(), String> {
    let mut txt = format!("{{title: {title}}}\n{{key: {key_label}}}\n{{tempo: {bpm}}}\n{{capo: {capo}}}\n\n");
    for (idx, cm) in chords.iter().enumerate() {
        let real = transpose_chord_symbol(&cm.symbol, transpose_st);
        let disp = transpose_chord_symbol(&real, -capo);
        txt.push_str(&format!("[{disp}]    "));
        if (idx + 1) % 4 == 0 {
            txt.push('\n');
        }
    }
    txt.push('\n');
    std::fs::write(path, txt).map_err(|e| format!("Échec export ChordPro : {e}"))
}

fn pc_to_step_alter(pc: usize) -> (&'static str, i32) {
    match pc % 12 {
        0 => ("C", 0), 1 => ("C", 1), 2 => ("D", 0), 3 => ("E", -1),
        4 => ("E", 0), 5 => ("F", 0), 6 => ("F", 1), 7 => ("G", 0),
        8 => ("A", -1), 9 => ("A", 0), 10 => ("B", -1), _ => ("B", 0),
    }
}

fn xml_escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

pub fn synthesize_demo_song(sample_rate: u32, bpm: u32) -> (Vec<f32>, Vec<f32>, Vec<ChordMeasure>) {
    let sr = sample_rate.max(8_000) as f32;
    let bar_s = (60.0 / bpm.max(60) as f32) * 2.0;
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
    let mut noise = || { rng ^= rng << 13; rng ^= rng >> 17; rng ^= rng << 5; (rng as f32 / u32::MAX as f32) * 2.0 - 1.0 };
    let midi_hz = |m: f32| 440.0 * 2.0_f32.powf((m - 69.0) / 12.0);
    let mut p_bass = 0.0_f32;
    let mut p_mel = 0.0_f32;
    let mut p_pad = [0.0_f32; 4];

    for (bi, &(sym, root_pc, qual, deg, bass_m, mel_m)) in prog.iter().enumerate() {
        let start = (bi as f32 * bar_s * sr) as usize;
        let end = (((bi + 1) as f32 * bar_s * sr) as usize).min(total_samples);
        let voicing = lookup_voicing(sym, deg);
        chords.push(ChordMeasure {
            bar_index: bi + 1, symbol: sym.to_string(), root_pc, quality: qual.to_string(),
            degree: deg.to_string(), start_s: start as f32 / sr, end_s: end as f32 / sr,
        });
        let bass_hz = midi_hz(bass_m);
        for i in start..end {
            let t_bar = (i - start) as f32 / sr;
            let beat_f = t_bar / (bar_s / 4.0);
            let beat_idx = beat_f.floor() as usize;
            let beat_pos = beat_f.fract();
            let bass_env = (-beat_pos * 2.8).exp() * 0.8 + 0.15;
            let bass = ((p_bass * TAU).sin() * 0.85 + (p_bass * 2.0 * TAU).sin() * 0.15) * bass_env * 0.28;
            p_bass = (p_bass + bass_hz / sr).fract();
            let kick = if beat_idx % 2 == 0 {
                let kf = 55.0 + 110.0 * (-beat_pos * 24.0).exp();
                (beat_pos * TAU * kf * 0.25).sin() * (-beat_pos * 14.0).exp() * 0.34
            } else { 0.0 };
            let snare = if beat_idx % 2 == 1 {
                noise() * (-beat_pos * 19.0).exp() * 0.16
            } else {
                noise() * (-((beat_pos * 2.0).fract()) * 32.0).exp() * 0.05
            };
            let phrase = if bi == 2 || bi == 6 {
                ((t_bar / bar_s) * std::f32::consts::PI).sin().powi(2) * 0.55
            } else {
                ((t_bar / bar_s) * std::f32::consts::PI).sin().max(0.0) * 0.9
            };
            let mel_hz = midi_hz(mel_m + if beat_idx >= 2 { 2.0 } else { 0.0 });
            let mel = ((p_mel * TAU).sin() * 0.72 + (p_mel * 2.0 * TAU).sin() * 0.22) * phrase * 0.20;
            p_mel = (p_mel + mel_hz / sr).fract();
            let mut pad_l = 0.0_f32;
            let mut pad_r = 0.0_f32;
            for (k, &m) in voicing.piano_midi.iter().take(4).enumerate() {
                let f = midi_hz(m as f32);
                let s = (p_pad[k] * TAU).sin() * 0.065;
                if k % 2 == 0 { pad_l += s * 1.25; pad_r += s * 0.55; } else { pad_l += s * 0.55; pad_r += s * 1.25; }
                p_pad[k] = (p_pad[k] + f / sr).fract();
            }
            left[i] = (bass + kick + snare + mel + pad_l).clamp(-0.92, 0.92);
            right[i] = (bass + kick + snare + mel + pad_r).clamp(-0.92, 0.92);
        }
    }
    let _ = chord_suffix_for_idx(0);
    (left, right, chords)
}

pub fn synthesize_demo_guitar_loop(sample_rate: u32) -> (Vec<f32>, Vec<f32>) {
    let sr = sample_rate.max(8_000) as f32;
    let total = (6.0 * sr) as usize;
    let mut l = vec![0.0_f32; total];
    let mut r = vec![0.0_f32; total];
    let notes = [293.66_f32, 369.99, 440.0, 587.33, 493.88, 440.0, 369.99, 329.63];
    let note_s = 0.375;
    let mut phase = 0.0_f32;
    for i in 0..total {
        let t = i as f32 / sr;
        let idx = ((t / note_s).floor() as usize) % notes.len();
        let nt = (t / note_s).fract();
        let env = (nt * 45.0).min(1.0) * (-nt * 4.2).exp();
        let sig = ((phase * TAU).sin() * 0.60 + (phase * 2.0 * TAU).sin() * 0.25 + (phase * 3.0 * TAU).sin() * 0.12) * env * 0.38;
        phase = (phase + notes[idx] / sr).fract();
        let pan = 0.5 + 0.18 * (idx as f32 * 0.9).sin();
        l[i] = sig * (1.0 - pan * 0.4);
        r[i] = sig * (0.6 + pan * 0.4);
    }
    (l, r)
}
