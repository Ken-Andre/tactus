//! Lightweight worker governance, memory telemetry, disk cache & shared config.
//! Intentionally zero audio-driver (`cpal`) dependencies so `tactus-toolbox` stays tiny.

pub mod cache;
pub mod config;
pub mod memory;
pub mod packs;

pub use cache::{cache_dir, cache_summary, read_json_cache, write_json_cache, CacheSummary};
pub use config::{config_path, load_config, save_config, TactusConfig, ThemeMode};
pub use memory::{
    current_process_memory_mb, is_process_running, process_memory_mb, query_system_memory,
    ProcessMemoryInfo, SystemMemoryInfo, ONNX_MIN_FREE_MB,
};
pub use packs::{available_packs, OfflinePack};
