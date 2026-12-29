# Tactus (`0.1.0`)

**Suite audio native basse RAM et 100 % hors ligne**, écrite en **Rust + Slint** (zéro WebView2, zéro Electron), conçue pour rester fluide sur des machines modestes (`3–4 Go` / `8 Go` RAM, sans GPU dédié).

> **Licence** : `MIT + No Capture License (MITNC-1.1)` — licence *Source-Available* (`SPDX-License-Identifier: LicenseRef-MITNC-1.1`). Voir [LICENSE](LICENSE).

## Architecture modulaire (`Toolbox` + 7 applications autonomes)

Chaque application est un processus natif indépendant : **0 Mo de RAM** tant qu'elle est fermée.

| Application | Dossier | État `0.1.0` | Rôle |
|---|---|---|---|
| **Tactus Toolbox** | `apps/toolbox` | **Implémenté (`0.1.0`)** | Lanceur portrait ultra-léger (sans dépendance `cpal`), thème `Clair / Auto / Sombre`, packs hors ligne |
| **Tactus Outils** | `apps/outils` | **Implémenté (`0.1.0`)** | 4 familles complètes : **Voix**, **Séparation et partitions**, **Pratique quotidienne**, **Trousse terrain** |
| **Console** | `apps/console` | Spec (`SPEC.md`) | Console numérique N×N, EQ 6 bandes, Bus/DCA/Scènes, True-Peak 4× |
| **Studio** | `apps/studio` | Spec (`SPEC.md`) | DAW production, piano-roll, multipiste RF64 streamé disque |
| **Rhythm** | `apps/rhythm` | Spec (`SPEC.md`) | Arrangeur multi-pistes et kits SFZ expressifs |
| **Academy** | `apps/academy` | Spec (`SPEC.md`) | Cursus acoustique, mixage et harmonie (0 → maîtrise, vrais termes techniques) |
| **EarLab** | `apps/earlab` | Spec (`SPEC.md`) | Entraînement auditif musical et ingénieur |
| **Salle** | `apps/salle` | Spec (`SPEC.md`) | Simulation acoustique 2D/3D et calibration Farina |

## Crates partagés

- `crates/core-dsp` : DSP pur temps réel (zéro alloc/mutex/I/O en traitement), biquads, limiteur True-Peak 4× (`≤ -1,0 dBTP`), détecteur YIN, FFT 8192 pts (Hann), sonomètre BS.1770-4 (`LUFS-M/S/I`), looper A–B time-stretch + transposition, séparation DSP 4 stems hors ligne, exporteurs **MIDI (`.mid`)** et **MusicXML (`.musicxml`)**, dictionnaire guitare/piano et Cercle des quintes.
- `crates/core-workers` : télémétrie RAM processus/système (`GlobalMemoryStatusEx` + `K32GetProcessMemoryInfo`), cache disque par empreinte FNV-1a, registre des packs hors ligne et config partagée. **Aucune dépendance audio.**
- `crates/core-audio` : moteur duplex `cpal` + `rtrb` (entrée micro/ligne + loopback interne optionnel), décodage audio multi-format via `symphonia` (`WAV`, `MP3`, `M4A/AAC`, `FLAC`, `OGG`), export `WAV24` via `hound`.
- `crates/core-ui` : design system Slint 3 couches ([DESIGN.md](DESIGN.md)) + rasterizer natif `SharedPixelBuffer<Rgb8Pixel>` pré-alloué pour tracés `60 FPS` en rendu logiciel.

## Compiler & Tester

```powershell
cargo test --workspace --release
cargo build --workspace --release
.\target\release\tactus-toolbox.exe
.\target\release\tactus-outils.exe
```

Options CLI utiles :
- `tactus-toolbox.exe --theme light|dark`
- `tactus-outils.exe --page voix|separation|pratique|trousse --theme light|dark`
- `tactus-outils.exe --self-test qa_artifacts` (génère les WAV24/MIDI/MusicXML de vérification et le benchmark `SharedPixelBuffer` en `ms/frame`).

## Transparence sur la `0.1.0`

- La séparation de pistes active dès l'installation utilise le **moteur DSP natif 4 stems hors ligne** (`Mid/Side`, filtrage de bande et séparation percussive légère), avec mise en cache disque immédiate. Les modèles neuronaux optionnels `ONNX INT8` passent par le contrat de worker isolé (`≥ 1 200 Mo` de RAM libre requis) et ne sont pas téléchargés/embarqués d'office dans cette `0.1.0`.
- Tout est strictement en **`0.1.0`** tant que 100 % du jalon n'est pas validé sur matériel audio réel.
