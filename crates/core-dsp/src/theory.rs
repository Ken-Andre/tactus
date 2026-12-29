use serde::{Deserialize, Serialize};

const ROOTS_FR: [&str; 12] = [
    "Do", "Do#", "Ré", "Ré#", "Mi", "Fa", "Fa#", "Sol", "Sol#", "La", "La#", "Si",
];
const ROOTS_INTL: [&str; 12] = [
    "C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B",
];

pub fn root_names() -> &'static [&'static str] {
    &ROOTS_FR
}

pub fn chord_qualities() -> &'static [(&'static str, &'static [i32], &'static str)] {
    &[
        ("Majeur", &[0, 4, 7], "1 - 3 - 5"),
        ("Mineur", &[0, 3, 7], "1 - b3 - 5"),
        ("Maj7", &[0, 4, 7, 11], "1 - 3 - 5 - 7"),
        ("m7", &[0, 3, 7, 10], "1 - b3 - 5 - b7"),
        ("7 (Dominante)", &[0, 4, 7, 10], "1 - 3 - 5 - b7"),
        ("Sus2", &[0, 2, 7], "1 - 2 - 5"),
        ("Sus4", &[0, 5, 7], "1 - 4 - 5"),
        ("Diminué", &[0, 3, 6], "1 - b3 - b5"),
        ("Add9", &[0, 4, 7, 14], "1 - 3 - 5 - 9"),
    ]
}

pub fn scale_kinds() -> &'static [(&'static str, &'static [i32])] {
    &[
        ("Majeure (Ionien)", &[0, 2, 4, 5, 7, 9, 11]),
        ("Mineure naturelle (Éolien)", &[0, 2, 3, 5, 7, 8, 10]),
        ("Dorien", &[0, 2, 3, 5, 7, 9, 10]),
        ("Mixolydien", &[0, 2, 4, 5, 7, 9, 10]),
        ("Lydien", &[0, 2, 4, 6, 7, 9, 11]),
        ("Pentatonique majeure", &[0, 2, 4, 7, 9]),
        ("Pentatonique mineure", &[0, 3, 5, 7, 10]),
    ]
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChordResult {
    pub title: String,
    pub intervals: String,
    pub notes_fr: Vec<String>,
    pub notes_intl: Vec<String>,
    pub freqs_hz: Vec<f32>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ScaleResult {
    pub title: String,
    pub notes_fr: Vec<String>,
    pub notes_intl: Vec<String>,
    pub freqs_hz: Vec<f32>,
}

fn midi_to_hz(midi: i32) -> f32 {
    440.0 * 2.0_f32.powf((midi - 69) as f32 / 12.0)
}

pub fn chord_tones(root_idx: usize, quality_idx: usize) -> ChordResult {
    let r = root_idx % 12;
    let qualities = chord_qualities();
    let (name, semis, intervals) = qualities[quality_idx % qualities.len()];
    let base_midi = 60 + r as i32; // Octave 4
    let mut notes_fr = Vec::with_capacity(semis.len());
    let mut notes_intl = Vec::with_capacity(semis.len());
    let mut freqs_hz = Vec::with_capacity(semis.len());
    for &s in semis {
        let m = base_midi + s;
        let pc = m.rem_euclid(12) as usize;
        notes_fr.push(ROOTS_FR[pc].to_string());
        notes_intl.push(ROOTS_INTL[pc].to_string());
        freqs_hz.push(midi_to_hz(m));
    }
    ChordResult {
        title: format!("{} {}", ROOTS_FR[r], name),
        intervals: intervals.to_string(),
        notes_fr,
        notes_intl,
        freqs_hz,
    }
}

pub fn scale_tones(root_idx: usize, scale_idx: usize) -> ScaleResult {
    let r = root_idx % 12;
    let scales = scale_kinds();
    let (name, semis) = scales[scale_idx % scales.len()];
    let base_midi = 60 + r as i32;
    let mut notes_fr = Vec::with_capacity(semis.len());
    let mut notes_intl = Vec::with_capacity(semis.len());
    let mut freqs_hz = Vec::with_capacity(semis.len());
    for &s in semis {
        let m = base_midi + s;
        let pc = m.rem_euclid(12) as usize;
        notes_fr.push(ROOTS_FR[pc].to_string());
        notes_intl.push(ROOTS_INTL[pc].to_string());
        freqs_hz.push(midi_to_hz(m));
    }
    ScaleResult {
        title: format!("{} {}", ROOTS_FR[r], name),
        notes_fr,
        notes_intl,
        freqs_hz,
    }
}
