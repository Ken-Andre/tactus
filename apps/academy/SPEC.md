# SPEC — `apps/academy`

- **Version actuelle :** `0.1.0` (spécification uniquement, non implémenté)
- **Rôle :** Cursus complet de **0 absolu jusqu'à la maîtrise ingénieur du son et théorie musicale**, 100 % interactif et hors connexion.
- **Budget RAM total multi-processus :** **`25–50 Mo`**.
- **Budget disque :** `~35–60 Mo` (courtes boucles audio pédagogiques compressées incluses).
- **Onboarding 1er clic :** Démarrage guidé dès la première leçon, désactivable en 1 clic.

## Règles pédagogiques strictes
- **Zéro analogie de remplacement** : tous les vrais termes techniques (`microphone`, `préamplificateur`, `ADC`, `DAC`, `ADAT`, `S/MUX`, `gain staging`, `dBFS`, `True Peak`, `dBTP`, `PDC`, `HPF`, `impédance Ω`, `phase`, `intervalle`, `renversement`, `voice leading`) sont expliqués simplement mais jamais remplacés.
- Chaque notion associe : démonstration **Sans vs. Avec** audible sur `core-dsp`, visuel temps réel, plage de départ concrète et encart **`Take care`**.
- Bac à sable jouable **Brut vs. Calibré** avec bandeau d'état d'une ligne.

## Jalons stricts (`0.1 → 1.0`)
- **`0.1.0`** : spécification validée.
- **`0.3.0`** : bloc 1 complet (acoustique physique, trajet du son, `dBFS`/`dBTP`, `HPF`).
- **`0.7.0`** : bloc 2 complet (EQ, dynamique, phase, live, théorie musicale & harmonie).
- **`1.0.0`** : validation par de vrais débutants sans contexte préalable.
