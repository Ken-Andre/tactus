use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OfflinePack {
    pub id: String,
    pub name: String,
    pub summary: String,
    pub size_label: String,
    pub status_label: String,
    pub installed: bool,
    pub requires_onnx_ram_guard: bool,
}

pub fn available_packs() -> Vec<OfflinePack> {
    vec![
        OfflinePack {
            id: "core-demo".into(),
            name: "Démos audio et DSP natif".into(),
            summary: "Morceau 8 mesures (Ré majeur), boucle guitare et séparation DSP 4 pistes".into(),
            size_label: "Intégré · 0 Mo IA".into(),
            status_label: "Installé".into(),
            installed: true,
            requires_onnx_ram_guard: false,
        },
        OfflinePack {
            id: "fonts-ofl".into(),
            name: "Polices techniques OFL 1.1".into(),
            summary: "IBM Plex Sans + IBM Plex Mono (chiffres tabulaires hors ligne)".into(),
            size_label: "0,9 Mo".into(),
            status_label: "Installé".into(),
            installed: true,
            requires_onnx_ram_guard: false,
        },
        OfflinePack {
            id: "onnx-stems-int8".into(),
            name: "Worker séparation ONNX INT8".into(),
            summary: "Séparation neuronale optionnelle (binaire isolé, ≥ 1 200 Mo RAM libre)".into(),
            size_label: "≈ 85 Mo (optionnel)".into(),
            status_label: "Bientôt".into(),
            installed: false,
            requires_onnx_ram_guard: true,
        },
        OfflinePack {
            id: "sfz-acoustic-kits".into(),
            name: "Kits acoustiques SFZ multi-vélocités".into(),
            summary: "Banques pour Tactus Rhythm (FLAC compressé hors ligne)".into(),
            size_label: "≈ 140 Mo (optionnel)".into(),
            status_label: "Bientôt".into(),
            installed: false,
            requires_onnx_ram_guard: false,
        },
    ]
}
