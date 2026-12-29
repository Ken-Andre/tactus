//! Lightweight worker governance, memory telemetry, disk cache & shared config.
//! Intentionally zero audio-driver (`cpal`) dependencies so `tactus-toolbox` stays tiny.

pub mod cache;
pub mod config;
pub mod memory;
pub mod packs;

pub use cache::{
    cache_dir, cache_summary, clear_all_cache, delete_cache_entry, list_cache_entries,
    read_json_cache, write_json_cache, CacheEntryInfo, CacheSummary,
};
pub use config::{config_path, load_config, save_config, TactusConfig, ThemeMode};
pub use memory::{
    current_process_memory_mb, find_process_pids, focus_process_window, is_process_running,
    primary_work_area, process_memory_mb, query_system_memory, suite_memory_summary,
    ProcessMemoryInfo, SystemMemoryInfo, ONNX_MIN_FREE_MB,
};
pub use packs::{available_packs, OfflinePack};
