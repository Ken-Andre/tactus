# SPEC — `apps/outils` (Pilote `0.1.0`)

- **Version actuelle :** `0.1.0`
- **Rôle :** Trousse complète de terrain, studio de référence et d'entraînement quotidien, utilisable 100 % hors connexion.
- **Budget RAM total multi-processus :** **`20–45 Mo`** hors worker IA.
  - Worker ONNX optionnel (séparation/transcription future) : processus enfant jetable `ai-worker.exe`, pré-vol `>= 1 200 Mo` RAM libre, fenêtres glissantes `10–15 s`, cache disque et arrêt immédiat du processus après traitement.
- **Budget disque :** `< 15 Mo` (base sans modèles ONNX).
- **Onboarding 1er clic :** Bandeau guidé dès la première ouverture, désactivable en 1 clic (`settings.json`).

## Périmètre fonctionnel
1. **Générateur calibré & Export WAV24** : Sinus, Bruit rose, Bruit blanc, Balayage log, Impulsion polarité (`30–12000 Hz`, `-48 à -6 dBFS`), sortie live `cpal`/`rtrb` + export WAV 24-bit passant par `TruePeakMasterLimiter`.
2. **Métronome temps réel** : `40–220 BPM`, `2/4`, `3/4`, `4/4`, `6/8`, accent sur temps 1, Tap Tempo, indicateur visuel de temps.
3. **Accordeur & Voix (pYIN/YIN)** : détection exacte en Hz, note MIDI, écart en cents et classification tessiture vocale (`Basse` à `Soprano`).
4. **Dictionnaire d'accords et de gammes** : 12 fondamentales × 9 qualités d'accords + 7 gammes/modes, notes, intervalles, fréquences Hz et écoute polyphonique en direct.
5. **Trousse terrain & Pré-vol RAM/IA** : calculateurs agnostiques (marge ampli/enceinte `W/Ω/SPL/distance`, délai `m ↔ ms ↔ smp`, budget `ADAT/S-MUX`), lecture RAM libre réelle.

## Jalons stricts (`0.1 → 1.0`)
- **`0.1.0` (actuel)** : les 5 onglets fonctionnels + export WAV24 vérifié (`--self-test-audio`) + lecture RAM réelle.
- **`0.2.0`** : capture micro live `cpal` reliée en temps réel à l'accordeur pYIN/YIN + vocalises guidées FCPE.
- **`0.4.0`** : looper audio A-B avec time-stretch préservant la hauteur.
- **`0.7.0`** : worker ONNX INT8 quantifié à la demande (séparation stems / transcription offline) avec cache disque.
- **`1.0.0`** : validation terrain complète sur machine `4 Go RAM` sans GPU + audit écoute humaine.
