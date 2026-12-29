use std::fs::File;
use std::path::Path;

use symphonia::core::audio::SampleBuffer;
use symphonia::core::codecs::{DecoderOptions, CODEC_TYPE_NULL};
use symphonia::core::errors::Error;
use symphonia::core::formats::FormatOptions;
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::MetadataOptions;
use symphonia::core::probe::Hint;

pub struct DecodedAudio {
    pub sample_rate: u32,
    pub left: Vec<f32>,
    pub right: Vec<f32>,
    pub title: String,
    pub file_bytes: u64,
}

/// Decode WAV, MP3, M4A/AAC, FLAC, or OGG completely offline into stereo f32 buffers.
pub fn decode_audio_file(path: &Path) -> Result<DecodedAudio, String> {
    let file = File::open(path).map_err(|e| format!("Ouverture fichier : {e}"))?;
    let file_bytes = file.metadata().map(|m| m.len()).unwrap_or(0);
    let title = path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("Audio")
        .to_string();

    let mss = MediaSourceStream::new(Box::new(file), Default::default());
    let mut hint = Hint::new();
    if let Some(ext) = path.extension().and_then(|s| s.to_str()) {
        hint.with_extension(ext);
    }

    let probed = symphonia::default::get_probe()
        .format(&hint, mss, &FormatOptions::default(), &MetadataOptions::default())
        .map_err(|e| format!("Format audio non reconnu : {e}"))?;

    let mut format = probed.format;
    let track = format
        .tracks()
        .iter()
        .find(|t| t.codec_params.codec != CODEC_TYPE_NULL)
        .ok_or_else(|| "Aucune piste audio trouvée".to_string())?;

    let track_id = track.id;
    let sr = track.codec_params.sample_rate.unwrap_or(48_000);
    let mut decoder = symphonia::default::get_codecs()
        .make(&track.codec_params, &DecoderOptions::default())
        .map_err(|e| format!("Décodeur introuvable : {e}"))?;

    // Cap decoded length to 12 minutes at 48 kHz (~34M frames ~270 MB max guard for low-RAM PCs)
    let max_frames = (sr as usize) * 60 * 12;
    let mut left = Vec::<f32>::new();
    let mut right = Vec::<f32>::new();
    let mut sample_buf: Option<SampleBuffer<f32>> = None;

    loop {
        let packet = match format.next_packet() {
            Ok(p) => p,
            Err(Error::IoError(e)) if e.kind() == std::io::ErrorKind::UnexpectedEof => break,
            Err(Error::ResetRequired) => break,
            Err(_) => break,
        };
        if packet.track_id() != track_id {
            continue;
        }
        let decoded = match decoder.decode(&packet) {
            Ok(d) => d,
            Err(Error::DecodeError(_)) => continue,
            Err(_) => break,
        };
        let spec = *decoded.spec();
        let ch = spec.channels.count().max(1);
        if sample_buf.is_none() || sample_buf.as_ref().unwrap().capacity() < decoded.capacity() * ch {
            sample_buf = Some(SampleBuffer::<f32>::new(decoded.capacity() as u64, spec));
        }
        let sbuf = sample_buf.as_mut().unwrap();
        sbuf.copy_interleaved_ref(decoded);
        let data = sbuf.samples();
        for frame in data.chunks(ch) {
            let l = frame[0];
            let r = if ch >= 2 { frame[1] } else { l };
            left.push(if l.is_finite() { l } else { 0.0 });
            right.push(if r.is_finite() { r } else { 0.0 });
            if left.len() >= max_frames {
                return Ok(DecodedAudio {
                    sample_rate: sr,
                    left,
                    right,
                    title,
                    file_bytes,
                });
            }
        }
    }

    if left.is_empty() {
        return Err("Le fichier ne contient aucun échantillon audio".into());
    }
    Ok(DecodedAudio {
        sample_rate: sr,
        left,
        right,
        title,
        file_bytes,
    })
}
