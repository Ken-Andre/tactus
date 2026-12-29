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
        ("Augmenté", &[0, 4, 8], "1 - 3 - #5"),
        ("6 (Sixte)", &[0, 4, 7, 9], "1 - 3 - 5 - 6"),
        ("m7b5 (Demi-dim.)", &[0, 3, 6, 10], "1 - b3 - b5 - b7"),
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
        ("Phrygien", &[0, 1, 3, 5, 7, 8, 10]),
        ("Blues", &[0, 3, 5, 6, 7, 10]),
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

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DiatonicProgression {
    pub name: String,
    pub numerals: String,
    pub chords: Vec<(String, Vec<f32>)>,
}

/// Returns the 7 diatonic triads `(numeral, symbol, freqs_hz)` in a major key.
pub fn diatonic_chords_for_key(root_pc: usize) -> Vec<(String, String, Vec<f32>)> {
    let r = root_pc % 12;
    const DEGREES: [(&str, i32, &str, &[i32]); 7] = [
        ("I", 0, "", &[0, 4, 7]),
        ("ii", 2, "m", &[0, 3, 7]),
        ("iii", 4, "m", &[0, 3, 7]),
        ("IV", 5, "", &[0, 4, 7]),
        ("V", 7, "", &[0, 4, 7]),
        ("vi", 9, "m", &[0, 3, 7]),
        ("vii°", 11, "dim", &[0, 3, 6]),
    ];
    DEGREES
        .iter()
        .map(|&(num, semi, suffix, shape)| {
            let deg_pc = (r as i32 + semi).rem_euclid(12) as usize;
            let sym = format!("{}{}", ROOTS_INTL[deg_pc], suffix);
            let base = 48 + if deg_pc < 5 { deg_pc as i32 + 12 } else { deg_pc as i32 };
            let freqs = shape.iter().map(|&iv| midi_to_hz(base + iv)).collect();
            (num.to_string(), sym, freqs)
        })
        .collect()
}

/// Five classic playable chord progressions in any major key.
pub fn progressions_for_key(root_pc: usize) -> Vec<DiatonicProgression> {
    let r = root_pc % 12;
    let build = |semi: i32, suffix: &str, shape: &[i32]| -> (String, Vec<f32>) {
        let deg_pc = (r as i32 + semi).rem_euclid(12) as usize;
        let sym = format!("{}{}", ROOTS_INTL[deg_pc], suffix);
        let base = 48 + if deg_pc < 5 { deg_pc as i32 + 12 } else { deg_pc as i32 };
        let freqs = shape.iter().map(|&iv| midi_to_hz(base + iv)).collect();
        (sym, freqs)
    };
    vec![
        DiatonicProgression {
            name: "Pop / Louange".into(),
            numerals: "I–V–vi–IV".into(),
            chords: vec![
                build(0, "", &[0, 4, 7]),
                build(7, "", &[0, 4, 7]),
                build(9, "m", &[0, 3, 7]),
                build(5, "", &[0, 4, 7]),
            ],
        },
        DiatonicProgression {
            name: "Ballade".into(),
            numerals: "vi–IV–I–V".into(),
            chords: vec![
                build(9, "m", &[0, 3, 7]),
                build(5, "", &[0, 4, 7]),
                build(0, "", &[0, 4, 7]),
                build(7, "", &[0, 4, 7]),
            ],
        },
        DiatonicProgression {
            name: "Cadence".into(),
            numerals: "I–IV–V–I".into(),
            chords: vec![
                build(0, "", &[0, 4, 7]),
                build(5, "", &[0, 4, 7]),
                build(7, "", &[0, 4, 7]),
                build(0, "", &[0, 4, 7]),
            ],
        },
        DiatonicProgression {
            name: "Jazz".into(),
            numerals: "ii7–V7–Imaj7".into(),
            chords: vec![
                build(2, "m7", &[0, 3, 7, 10]),
                build(7, "7", &[0, 4, 7, 10]),
                build(0, "maj7", &[0, 4, 7, 11]),
            ],
        },
        DiatonicProgression {
            name: "Mineure".into(),
            numerals: "vi–V–IV–III".into(),
            chords: vec![
                build(9, "m", &[0, 3, 7]),
                build(7, "", &[0, 4, 7]),
                build(5, "", &[0, 4, 7]),
                build(4, "", &[0, 4, 7]),
            ],
        },
    ]
}

#[derive(Debug, Clone, Copy)]
pub struct InstrumentTuning {
    pub name: &'static str,
    pub strings: &'static [(&'static str, f32)],
}

pub const INSTRUMENT_TUNINGS: &[InstrumentTuning] = &[
    InstrumentTuning {
        name: "Guitare Standard",
        strings: &[
            ("E2", 82.407),
            ("A2", 110.000),
            ("D3", 146.832),
            ("G3", 195.998),
            ("B3", 246.942),
            ("E4", 329.628),
        ],
    },
    InstrumentTuning {
        name: "Guitare Drop D",
        strings: &[
            ("D2", 73.416),
            ("A2", 110.000),
            ("D3", 146.832),
            ("G3", 195.998),
            ("B3", 246.942),
            ("E4", 329.628),
        ],
    },
    InstrumentTuning {
        name: "Guitare DADGAD",
        strings: &[
            ("D2", 73.416),
            ("A2", 110.000),
            ("D3", 146.832),
            ("G3", 195.998),
            ("A3", 220.000),
            ("D4", 293.665),
        ],
    },
    InstrumentTuning {
        name: "Basse 4c (EADG)",
        strings: &[
            ("E1", 41.203),
            ("A1", 55.000),
            ("D2", 73.416),
            ("G2", 97.999),
        ],
    },
    InstrumentTuning {
        name: "Ukulélé (GCEA)",
        strings: &[
            ("G4", 391.995),
            ("C4", 261.626),
            ("E4", 329.628),
            ("A4", 440.000),
        ],
    },
    InstrumentTuning {
        name: "Violon (GDAE)",
        strings: &[
            ("G3", 195.998),
            ("D4", 293.665),
            ("A4", 440.000),
            ("E5", 659.255),
        ],
    },
];

/// Returns `(string_label, target_hz_scaled_to_a4, cents_off)` for the nearest string.
pub fn nearest_string_deviation(
    freq_hz: f32,
    tuning_idx: usize,
    a4_hz: f32,
) -> (&'static str, f32, f32) {
    let tuning = &INSTRUMENT_TUNINGS[tuning_idx % INSTRUMENT_TUNINGS.len()];
    let scale = a4_hz.clamp(415.0, 466.0) / 440.0;
    let f = freq_hz.max(20.0);
    let mut best = (tuning.strings[0].0, tuning.strings[0].1 * scale, 1000.0_f32);
    for &(label, base_hz) in tuning.strings {
        let target = base_hz * scale;
        let cents = 1200.0 * (f / target).log2();
        if cents.abs() < best.2.abs() {
            best = (label, target, cents);
        }
    }
    best
}
