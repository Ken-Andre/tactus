use std::fs;
use std::path::PathBuf;

use serde::{de::DeserializeOwned, Deserialize, Serialize};

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct CacheSummary {
    pub track_count: usize,
    pub total_bytes: u64,
    pub total_mb: f32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CacheEntryInfo {
    pub hash: String,
    pub title: String,
    pub meta: String,
    pub size_kb: u64,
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

pub fn list_cache_entries() -> Vec<CacheEntryInfo> {
    let root = cache_dir();
    let mut out = Vec::new();
    if let Ok(entries) = fs::read_dir(&root) {
        for entry in entries.flatten() {
            let p = entry.path();
            if !p.is_dir() {
                continue;
            }
            let hash = p
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or_default()
                .to_string();
            let mut size_bytes = 0u64;
            if let Ok(files) = fs::read_dir(&p) {
                for f in files.flatten() {
                    if let Ok(m) = f.metadata() {
                        size_bytes += m.len();
                    }
                }
            }
            let mut title = hash.clone();
            let mut meta = "Données cachées".to_string();
            if let Ok(txt) = fs::read_to_string(p.join("report.json")) {
                if let Ok(val) = serde_json::from_str::<serde_json::Value>(&txt) {
                    if let Some(t) = val.get("title").and_then(|v| v.as_str()) {
                        title = t.to_string();
                    }
                    let bpm = val.get("bpm").and_then(|v| v.as_u64()).unwrap_or(0);
                    let key = val.get("key_name_fr").and_then(|v| v.as_str()).unwrap_or("");
                    let dur = val.get("duration_s").and_then(|v| v.as_f64()).unwrap_or(0.0);
                    meta = format!("{:.0} s · {} BPM · {}", dur, bpm, key);
                }
            }
            out.push(CacheEntryInfo {
                hash,
                title,
                meta,
                size_kb: (size_bytes + 1023) / 1024,
            });
        }
    }
    out.sort_by(|a, b| a.title.cmp(&b.title));
    out
}

pub fn delete_cache_entry(hash: &str) -> Result<(), String> {
    if hash.is_empty() || hash.contains('/') || hash.contains('\\') || hash.contains("..") {
        return Err("Empreinte cache invalide".into());
    }
    let dir = cache_dir().join(hash);
    if dir.exists() {
        fs::remove_dir_all(&dir).map_err(|e| format!("Suppression cache : {e}"))?;
    }
    Ok(())
}

pub fn clear_all_cache() -> Result<(), String> {
    let root = cache_dir();
    if root.exists() {
        fs::remove_dir_all(&root).map_err(|e| format!("Vidage cache : {e}"))?;
    }
    fs::create_dir_all(&root).map_err(|e| format!("Recréation cache : {e}"))?;
    Ok(())
}
