//! Real-time duplex audio engine (`cpal` + `rtrb`), multi-format offline decoder (`symphonia`)
//! and 24-bit WAV exporter (`hound`). Used by `apps/outils` — NEVER by `apps/toolbox`.

pub mod decoder;
pub mod engine;
pub mod exporter;

pub use decoder::{decode_audio_file, DecodedAudio};
pub use engine::{
    list_input_devices, list_output_devices, AudioCommand, AudioDeviceInfo, AudioEngineHandle,
    AudioTelemetry, StemBuffers, ANALYSIS_BUF_LEN,
};
pub use exporter::write_wav24_stereo;
