use std::fs;
use std::path::PathBuf;

use serde::{de::DeserializeOwned, Deserialize, Serialize};

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct CacheSummary {
    pub track_count: usize,
    pub total_bytes: u64,
    pub total_mb: f32,
}

pub fn tactus_data_dir() -> PathBuf {
    #[cfg(windows)]
    {
        if let Ok(local) = std::env::var("LOCALAPPDATA") {
            return PathBuf::from(local).join("Tactus");
        }
    }
    std::env::temp_dir().join("Tactus")
}

pub fn cache_dir() -> PathBuf {
    tactus_data_dir().join("cache")
}

pub fn write_json_cache<T: Serialize>(hash: &str, name: &str, value: &T) -> Result<PathBuf, String> {
    let dir = cache_dir().join(hash);
    fs::create_dir_all(&dir).map_err(|e| format!("Création cache : {e}"))?;
    let path = dir.join(name);
    let txt = serde_json::to_string_pretty(value).map_err(|e| format!("Sérialisation cache : {e}"))?;
    fs::write(&path, txt).map_err(|e| format!("Écriture cache : {e}"))?;
    Ok(path)
}

pub fn read_json_cache<T: DeserializeOwned>(hash: &str, name: &str) -> Option<T> {
    let path = cache_dir().join(hash).join(name);
    let txt = fs::read_to_string(path).ok()?;
    serde_json::from_str(&txt).ok()
}

pub fn cache_summary() -> CacheSummary {
    let root = cache_dir();
    let mut track_count = 0usize;
    let mut total_bytes = 0u64;
    if let Ok(entries) = fs::read_dir(&root) {
        for entry in entries.flatten() {
            let p = entry.path();
            if p.is_dir() {
                track_count += 1;
                if let Ok(files) = fs::read_dir(p) {
                    for f in files.flatten() {
                        if let Ok(meta) = f.metadata() {
                            total_bytes += meta.len();
                        }
                    }
                }
            }
        }
    }
    CacheSummary {
        track_count,
        total_bytes,
        total_mb: total_bytes as f32 / (1024.0 * 1024.0),
    }
}
