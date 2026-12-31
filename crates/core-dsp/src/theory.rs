use serde::{Deserialize, Serialize};

const ROOTS_SHARP_FR: [&str; 12] = ["Do", "Do#", "Ré", "Ré#", "Mi", "Fa", "Fa#", "Sol", "Sol#", "La", "La#", "Si"];
const ROOTS_FLAT_FR: [&str; 12] = ["Do", "Réb", "Ré", "Mib", "Mi", "Fa", "Solb", "Sol", "Lab", "La", "Sib", "Si"];
const ROOTS_SHARP_INTL: [&str; 12] = ["C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B"];
const ROOTS_FLAT_INTL: [&str; 12] = ["C", "Db", "D", "Eb", "E", "F", "Gb", "G", "Ab", "A", "Bb", "B"];

pub fn key_prefers_flats(key_pc: usize) -> bool {
    matches!(key_pc % 12, 1 | 3 | 5 | 8 | 10) // Db, Eb, F, Ab, Bb
}

pub fn note_name_fr(pc: usize, prefer_flats: bool) -> &'static str {
    if prefer_flats { ROOTS_FLAT_FR[pc % 12] } else { ROOTS_SHARP_FR[pc % 12] }
}

pub fn note_name_intl(pc: usize, prefer_flats: bool) -> &'static str {
    if prefer_flats { ROOTS_FLAT_INTL[pc % 12] } else { ROOTS_SHARP_INTL[pc % 12] }
}

pub fn root_names() -> &'static [&'static str] {
    &ROOTS_SHARP_FR
}

/// 24 chord qualities: `(label, intervals_semitones, formula_string, suffix_intl)`.
pub fn chord_qualities() -> &'static [(&'static str, &'static [i32], &'static str)] {
    &[
        ("Majeur", &[0, 4, 7], "1 - 3 - 5"),
        ("Mineur", &[0, 3, 7], "1 - b3 - 5"),
        ("Maj7", &[0, 4, 7, 11], "1 - 3 - 5 - 7"),
        ("m7", &[0, 3, 7, 10], "1 - b3 - 5 - b7"),
        ("7 (Dom.)", &[0, 4, 7, 10], "1 - 3 - 5 - b7"),
        ("Sus2", &[0, 2, 7], "1 - 2 - 5"),
        ("Sus4", &[0, 5, 7], "1 - 4 - 5"),
        ("Diminué", &[0, 3, 6], "1 - b3 - b5"),
        ("dim7", &[0, 3, 6, 9], "1 - b3 - b5 - bb7"),
        ("Add9", &[0, 4, 7, 14], "1 - 3 - 5 - 9"),
        ("Augmenté", &[0, 4, 8], "1 - 3 - #5"),
        ("6 (Sixte)", &[0, 4, 7, 9], "1 - 3 - 5 - 6"),
        ("m6", &[0, 3, 7, 9], "1 - b3 - 5 - 6"),
        ("m7b5", &[0, 3, 6, 10], "1 - b3 - b5 - b7"),
        ("mMaj7", &[0, 3, 7, 11], "1 - b3 - 5 - 7"),
        ("9 (Dom.)", &[0, 4, 7, 10, 14], "1 - 3 - 5 - b7 - 9"),
        ("maj9", &[0, 4, 7, 11, 14], "1 - 3 - 5 - 7 - 9"),
        ("m9", &[0, 3, 7, 10, 14], "1 - b3 - 5 - b7 - 9"),
        ("7sus4", &[0, 5, 7, 10], "1 - 4 - 5 - b7"),
        ("7b9", &[0, 4, 7, 10, 13], "1 - 3 - 5 - b7 - b9"),
        ("7#9", &[0, 4, 7, 10, 15], "1 - 3 - 5 - b7 - #9"),
        ("7#11", &[0, 4, 7, 10, 18], "1 - 3 - 5 - b7 - #11"),
        ("13", &[0, 4, 7, 10, 14, 21], "1 - 3 - 5 - b7 - 9 - 13"),
        ("5 (Power)", &[0, 7], "1 - 5"),
    ]
}

pub fn chord_suffix_for_idx(q_idx: usize) -> &'static str {
    match q_idx % 24 {
        1 => "m",
        2 => "maj7",
        3 => "m7",
        4 => "7",
        5 => "sus2",
        6 => "sus4",
        7 => "dim",
        8 => "dim7",
        9 => "add9",
        10 => "aug",
        11 => "6",
        12 => "m6",
        13 => "m7b5",
        14 => "mMaj7",
        15 => "9",
        16 => "maj9",
        17 => "m9",
        18 => "7sus4",
        19 => "7b9",
        20 => "7#9",
        21 => "7#11",
        22 => "13",
        23 => "5",
        _ => "",
    }
}

/// 18 scales & modes with concise factual usage notes.
pub fn scale_kinds() -> &'static [(&'static str, &'static [i32])] {
    &[
        ("Majeure (Ionien)", &[0, 2, 4, 5, 7, 9, 11]),
        ("Mineure nat. (Éolien)", &[0, 2, 3, 5, 7, 8, 10]),
        ("Mineure harmonique", &[0, 2, 3, 5, 7, 8, 11]),
        ("Mineure mélodique", &[0, 2, 3, 5, 7, 9, 11]),
        ("Dorien", &[0, 2, 3, 5, 7, 9, 10]),
        ("Phrygien", &[0, 1, 3, 5, 7, 8, 10]),
        ("Lydien", &[0, 2, 4, 6, 7, 9, 11]),
        ("Mixolydien", &[0, 2, 4, 5, 7, 9, 10]),
        ("Locrien", &[0, 1, 3, 5, 6, 8, 10]),
        ("Pentatonique majeure", &[0, 2, 4, 7, 9]),
        ("Pentatonique mineure", &[0, 3, 5, 7, 10]),
        ("Blues", &[0, 3, 5, 6, 7, 10]),
        ("Phrygien dominant", &[0, 1, 4, 5, 7, 8, 10]),
        ("Lydien b7", &[0, 2, 4, 6, 7, 9, 10]),
        ("Altérée (Super-locrien)", &[0, 1, 3, 4, 6, 8, 10]),
        ("Diminuée H-W", &[0, 1, 3, 4, 6, 7, 9, 10]),
        ("Diminuée W-H", &[0, 2, 3, 5, 6, 8, 9, 11]),
        ("Par tons", &[0, 2, 4, 6, 8, 10]),
    ]
}

pub fn scale_usage_fr(idx: usize) -> &'static str {
    match idx % 18 {
        0 => "Base tonale majeure : degrés I, IV, V.",
        1 => "Base mineure relative : degrés vi, ii, iii.",
        2 => "Sensible majeure (#7) pour cadence V7 → i.",
        3 => "Mineur jazz : accords mMaj7, m6.",
        4 => "Sur accord m7 (degré ii) : sixte majeure claire.",
        5 => "Seconde b2 caractéristique : couleurs espagnoles.",
        6 => "Quarte #4 lumineuse : sur Imaj7 ou IVmaj7.",
        7 => "Septième b7 : sur accord de dominante V7.",
        8 => "Quinte b5 : sur accord demi-diminué m7b5.",
        9 => "5 notes sans triton : mélodies et pop.",
        10 => "5 notes mineures : improvisation directe.",
        11 => "Pentatonique mineure + quinte diminuée (b5).",
        12 => "Dominante vers mineur : tensions b2 et b6.",
        13 => "Dominante avec #4 : substitutions tritoniques.",
        14 => "Dominante résolvant vers i : toutes altérations.",
        15 => "Symétrique 1/2–1 : sur dominante 7b9/#9.",
        16 => "Symétrique 1–1/2 : sur accord dim7.",
        17 => "Symétrique sans quinte juste : sur aug / 7#5.",
        _ => "",
    }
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
    let flats = key_prefers_flats(r);
    let qualities = chord_qualities();
    let (name, semis, intervals) = qualities[quality_idx % qualities.len()];
    let base_midi = 60 + r as i32;
    let mut notes_fr = Vec::with_capacity(semis.len());
    let mut notes_intl = Vec::with_capacity(semis.len());
    let mut freqs_hz = Vec::with_capacity(semis.len());
    for &s in semis {
        let m = base_midi + s;
        let pc = m.rem_euclid(12) as usize;
        notes_fr.push(note_name_fr(pc, flats).to_string());
        notes_intl.push(note_name_intl(pc, flats).to_string());
        freqs_hz.push(midi_to_hz(m));
    }
    ChordResult {
        title: format!("{} {}", note_name_fr(r, flats), name),
        intervals: intervals.to_string(),
        notes_fr,
        notes_intl,
        freqs_hz,
    }
}

pub fn scale_tones(root_idx: usize, scale_idx: usize) -> ScaleResult {
    let r = root_idx % 12;
    let flats = key_prefers_flats(r);
    let scales = scale_kinds();
    let (name, semis) = scales[scale_idx % scales.len()];
    let base_midi = 60 + r as i32;
    let mut notes_fr = Vec::with_capacity(semis.len());
    let mut notes_intl = Vec::with_capacity(semis.len());
    let mut freqs_hz = Vec::with_capacity(semis.len());
    for &s in semis {
        let m = base_midi + s;
        let pc = m.rem_euclid(12) as usize;
        notes_fr.push(note_name_fr(pc, flats).to_string());
        notes_intl.push(note_name_intl(pc, flats).to_string());
        freqs_hz.push(midi_to_hz(m));
    }
    ScaleResult {
        title: format!("{} {}", note_name_fr(r, flats), name),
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

pub fn diatonic_chords_for_key(root_pc: usize) -> Vec<(String, String, Vec<f32>)> {
    diatonic_chords_for_key_ext(root_pc, false, false)
}

pub fn diatonic_chords_for_key_ext(root_pc: usize, minor_mode: bool, sevenths: bool) -> Vec<(String, String, Vec<f32>)> {
    let r = root_pc % 12;
    let flats = key_prefers_flats(r);
    let degs: [(&str, i32, &str, &[i32]); 7] = if !minor_mode {
        if !sevenths {
            [
                ("I", 0, "", &[0, 4, 7]),
                ("ii", 2, "m", &[0, 3, 7]),
                ("iii", 4, "m", &[0, 3, 7]),
                ("IV", 5, "", &[0, 4, 7]),
                ("V", 7, "", &[0, 4, 7]),
                ("vi", 9, "m", &[0, 3, 7]),
                ("vii°", 11, "dim", &[0, 3, 6]),
            ]
        } else {
            [
                ("Imaj7", 0, "maj7", &[0, 4, 7, 11]),
                ("ii7", 2, "m7", &[0, 3, 7, 10]),
                ("iii7", 4, "m7", &[0, 3, 7, 10]),
                ("IVmaj7", 5, "maj7", &[0, 4, 7, 11]),
                ("V7", 7, "7", &[0, 4, 7, 10]),
                ("vi7", 9, "m7", &[0, 3, 7, 10]),
                ("viiø7", 11, "m7b5", &[0, 3, 6, 10]),
            ]
        }
    } else if !sevenths {
        [
            ("i", 0, "m", &[0, 3, 7]),
            ("ii°", 2, "dim", &[0, 3, 6]),
            ("III", 3, "", &[0, 4, 7]),
            ("iv", 5, "m", &[0, 3, 7]),
            ("v", 7, "m", &[0, 3, 7]),
            ("VI", 8, "", &[0, 4, 7]),
            ("VII", 10, "", &[0, 4, 7]),
        ]
    } else {
        [
            ("i7", 0, "m7", &[0, 3, 7, 10]),
            ("iiø7", 2, "m7b5", &[0, 3, 6, 10]),
            ("IIImaj7", 3, "maj7", &[0, 4, 7, 11]),
            ("iv7", 5, "m7", &[0, 3, 7, 10]),
            ("V7", 7, "7", &[0, 4, 7, 10]),
            ("VImaj7", 8, "maj7", &[0, 4, 7, 11]),
            ("VII7", 10, "7", &[0, 4, 7, 10]),
        ]
    };

    degs.iter()
        .map(|&(num, semi, suffix, shape)| {
            let deg_pc = (r as i32 + semi).rem_euclid(12) as usize;
            let sym = format!("{}{}", note_name_intl(deg_pc, flats), suffix);
            let base = 48 + if deg_pc < 5 { deg_pc as i32 + 12 } else { deg_pc as i32 };
            let freqs = shape.iter().map(|&iv| midi_to_hz(base + iv)).collect();
            (num.to_string(), sym, freqs)
        })
        .collect()
}

/// 16 classic playable chord progressions in any key (major/minor).
pub fn progressions_for_key(root_pc: usize) -> Vec<DiatonicProgression> {
    let r = root_pc % 12;
    let flats = key_prefers_flats(r);
    let build = |semi: i32, suffix: &str, shape: &[i32]| -> (String, Vec<f32>) {
        let deg_pc = (r as i32 + semi).rem_euclid(12) as usize;
        let sym = format!("{}{}", note_name_intl(deg_pc, flats), suffix);
        let base = 48 + if deg_pc < 5 { deg_pc as i32 + 12 } else { deg_pc as i32 };
        let freqs = shape.iter().map(|&iv| midi_to_hz(base + iv)).collect();
        (sym, freqs)
    };
    const M: &[i32] = &[0, 4, 7];
    const MN: &[i32] = &[0, 3, 7];
    const M7: &[i32] = &[0, 4, 7, 10];
    const MJ7: &[i32] = &[0, 4, 7, 11];
    const D7: &[i32] = &[0, 4, 7, 10];
    const HD: &[i32] = &[0, 3, 6, 10];
    vec![
        DiatonicProgression { name: "Pop / Louange".into(), numerals: "I–V–vi–IV".into(), chords: vec![build(0, "", M), build(7, "", M), build(9, "m", MN), build(5, "", M)] },
        DiatonicProgression { name: "Ballade".into(), numerals: "vi–IV–I–V".into(), chords: vec![build(9, "m", MN), build(5, "", M), build(0, "", M), build(7, "", M)] },
        DiatonicProgression { name: "Cadence".into(), numerals: "I–IV–V–I".into(), chords: vec![build(0, "", M), build(5, "", M), build(7, "", M), build(0, "", M)] },
        DiatonicProgression { name: "Jazz II-V-I".into(), numerals: "ii7–V7–Imaj7".into(), chords: vec![build(2, "m7", M7), build(7, "7", D7), build(0, "maj7", MJ7)] },
        DiatonicProgression { name: "Anatole".into(), numerals: "I–vi–ii–V".into(), chords: vec![build(0, "", M), build(9, "m", MN), build(2, "m", MN), build(7, "", M)] },
        DiatonicProgression { name: "Pachelbel".into(), numerals: "I–V–vi–iii–IV".into(), chords: vec![build(0, "", M), build(7, "", M), build(9, "m", MN), build(4, "m", MN), build(5, "", M)] },
        DiatonicProgression { name: "Gospel".into(), numerals: "IV–V–vi–ii7–V7".into(), chords: vec![build(5, "", M), build(7, "", M), build(9, "m", MN), build(2, "m7", M7), build(7, "7", D7)] },
        DiatonicProgression { name: "Plagale".into(), numerals: "I–IV–I".into(), chords: vec![build(0, "", M), build(5, "", M), build(0, "", M)] },
        DiatonicProgression { name: "Blues 4 mes.".into(), numerals: "I7–IV7–I7–V7".into(), chords: vec![build(0, "7", D7), build(5, "7", D7), build(0, "7", D7), build(7, "7", D7)] },
        DiatonicProgression { name: "Andalouse".into(), numerals: "vi–V–IV–III".into(), chords: vec![build(9, "m", MN), build(7, "", M), build(5, "", M), build(4, "", M)] },
        DiatonicProgression { name: "Mineur Jazz".into(), numerals: "iiø7–V7–i7".into(), chords: vec![build(11, "m7b5", HD), build(4, "7", D7), build(9, "m7", M7)] },
        DiatonicProgression { name: "Dorien".into(), numerals: "i7–IV7".into(), chords: vec![build(9, "m7", M7), build(2, "7", D7)] },
        DiatonicProgression { name: "Mixolydien".into(), numerals: "I–bVII–IV–I".into(), chords: vec![build(0, "", M), build(10, "", M), build(5, "", M), build(0, "", M)] },
        DiatonicProgression { name: "Ascension".into(), numerals: "IV–V–iii–vi".into(), chords: vec![build(5, "", M), build(7, "", M), build(4, "m", MN), build(9, "m", MN)] },
        DiatonicProgression { name: "Rhythm Changes".into(), numerals: "Imaj7–vi7–ii7–V7".into(), chords: vec![build(0, "maj7", MJ7), build(9, "m7", M7), build(2, "m7", M7), build(7, "7", D7)] },
        DiatonicProgression { name: "Néo-Soul".into(), numerals: "IVmaj7–iii7–ii7–Imaj7".into(), chords: vec![build(5, "maj7", MJ7), build(4, "m7", M7), build(2, "m7", M7), build(0, "maj7", MJ7)] },
    ]
}

#[derive(Debug, Clone, Copy)]
pub struct InstrumentTuning {
    pub name: &'static str,
    pub strings: &'static [(&'static str, f32)],
}

/// 20 real instrument tunings (incl. Bass 4c/5c/6c, Guitar 7c/8c, Open tunings, Orchestral strings).
pub const INSTRUMENT_TUNINGS: &[InstrumentTuning] = &[
    InstrumentTuning { name: "Guitare Std", strings: &[("E2", 82.407), ("A2", 110.000), ("D3", 146.832), ("G3", 195.998), ("B3", 246.942), ("E4", 329.628)] },
    InstrumentTuning { name: "Guitare Eb", strings: &[("Eb2", 77.782), ("Ab2", 103.826), ("Db3", 138.591), ("Gb3", 184.997), ("Bb3", 233.082), ("Eb4", 311.127)] },
    InstrumentTuning { name: "Guitare D Std", strings: &[("D2", 73.416), ("G2", 97.999), ("C3", 130.813), ("F3", 174.614), ("A3", 220.000), ("D4", 293.665)] },
    InstrumentTuning { name: "Drop D", strings: &[("D2", 73.416), ("A2", 110.000), ("D3", 146.832), ("G3", 195.998), ("B3", 246.942), ("E4", 329.628)] },
    InstrumentTuning { name: "Drop C", strings: &[("C2", 65.406), ("G2", 97.999), ("C3", 130.813), ("F3", 174.614), ("A3", 220.000), ("D4", 293.665)] },
    InstrumentTuning { name: "DADGAD", strings: &[("D2", 73.416), ("A2", 110.000), ("D3", 146.832), ("G3", 195.998), ("A3", 220.000), ("D4", 293.665)] },
    InstrumentTuning { name: "Open G", strings: &[("D2", 73.416), ("G2", 97.999), ("D3", 146.832), ("G3", 195.998), ("B3", 246.942), ("D4", 293.665)] },
    InstrumentTuning { name: "Open D", strings: &[("D2", 73.416), ("A2", 110.000), ("D3", 146.832), ("F#3", 184.997), ("A3", 220.000), ("D4", 293.665)] },
    InstrumentTuning { name: "Open E", strings: &[("E2", 82.407), ("B2", 123.471), ("E3", 164.814), ("G#3", 207.652), ("B3", 246.942), ("E4", 329.628)] },
    InstrumentTuning { name: "Guitare 7c", strings: &[("B1", 61.735), ("E2", 82.407), ("A2", 110.000), ("D3", 146.832), ("G3", 195.998), ("B3", 246.942), ("E4", 329.628)] },
    InstrumentTuning { name: "Guitare 8c", strings: &[("F#1", 46.249), ("B1", 61.735), ("E2", 82.407), ("A2", 110.000), ("D3", 146.832), ("G3", 195.998), ("B3", 246.942), ("E4", 329.628)] },
    InstrumentTuning { name: "Basse 4c", strings: &[("E1", 41.203), ("A1", 55.000), ("D2", 73.416), ("G2", 97.999)] },
    InstrumentTuning { name: "Basse 5c", strings: &[("B0", 30.868), ("E1", 41.203), ("A1", 55.000), ("D2", 73.416), ("G2", 97.999)] },
    InstrumentTuning { name: "Basse 6c", strings: &[("B0", 30.868), ("E1", 41.203), ("A1", 55.000), ("D2", 73.416), ("G2", 97.999), ("C3", 130.813)] },
    InstrumentTuning { name: "Ukulélé", strings: &[("G4", 391.995), ("C4", 261.626), ("E4", 329.628), ("A4", 440.000)] },
    InstrumentTuning { name: "Uku Baryton", strings: &[("D3", 146.832), ("G3", 195.998), ("B3", 246.942), ("E4", 329.628)] },
    InstrumentTuning { name: "Violon", strings: &[("G3", 195.998), ("D4", 293.665), ("A4", 440.000), ("E5", 659.255)] },
    InstrumentTuning { name: "Alto", strings: &[("C3", 130.813), ("G3", 195.998), ("D4", 293.665), ("A4", 440.000)] },
    InstrumentTuning { name: "Violoncelle", strings: &[("C2", 65.406), ("G2", 97.999), ("D3", 146.832), ("A3", 220.000)] },
    InstrumentTuning { name: "Mandoline", strings: &[("G3", 195.998), ("D4", 293.665), ("A4", 440.000), ("E5", 659.255)] },
];

pub fn nearest_string_deviation(freq_hz: f32, tuning_idx: usize, a4_hz: f32) -> (&'static str, f32, f32) {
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
