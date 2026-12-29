use std::fs;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::cache::tactus_data_dir;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ThemeMode {
    Light,
    Auto,
    Dark,
}

impl Default for ThemeMode {
    fn default() -> Self {
        Self::Auto
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TactusConfig {
    pub theme: ThemeMode,
    pub reduced_motion: bool,
    pub show_onboarding: bool,
}

impl Default for TactusConfig {
    fn default() -> Self {
        Self {
            theme: ThemeMode::Light,
            reduced_motion: false,
            show_onboarding: true,
        }
    }
}

pub fn config_path() -> PathBuf {
    tactus_data_dir().join("config.json")
}

pub fn load_config() -> TactusConfig {
    let path = config_path();
    if let Ok(txt) = fs::read_to_string(path) {
        if let Ok(cfg) = serde_json::from_str::<TactusConfig>(&txt) {
            return cfg;
        }
    }
    TactusConfig::default()
}

pub fn save_config(cfg: &TactusConfig) -> Result<(), String> {
    let path = config_path();
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("Création dossier config : {e}"))?;
    }
    let txt = serde_json::to_string_pretty(cfg).map_err(|e| format!("Sérialisation config : {e}"))?;
    fs::write(&path, txt).map_err(|e| format!("Écriture config : {e}"))?;
    Ok(())
}
