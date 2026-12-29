use std::fs;
use std::path::Path;

use hound::{SampleFormat, WavSpec, WavWriter};

pub fn write_wav24_stereo(
    path: &Path,
    left: &[f32],
    right: &[f32],
    sample_rate: u32,
) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("Création dossier WAV : {e}"))?;
    }
    let spec = WavSpec {
        channels: 2,
        sample_rate: sample_rate.max(8_000),
        bits_per_sample: 24,
        sample_format: SampleFormat::Int,
    };
    let mut writer = WavWriter::create(path, spec).map_err(|e| format!("Création WAV24 : {e}"))?;
    let scale = 8_388_607.0_f32;
    let len = left.len().min(right.len());
    for i in 0..len {
        let l = (left[i].clamp(-1.0, 1.0) * scale).round() as i32;
        let r = (right[i].clamp(-1.0, 1.0) * scale).round() as i32;
        writer
            .write_sample(l)
            .map_err(|e| format!("Écriture sample L : {e}"))?;
        writer
            .write_sample(r)
            .map_err(|e| format!("Écriture sample R : {e}"))?;
    }
    writer.finalize().map_err(|e| format!("Finalisation WAV24 : {e}"))?;
    Ok(())
}
