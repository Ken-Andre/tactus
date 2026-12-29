# SPEC — `apps/earlab`

- **Version actuelle :** `0.1.0` (spécification uniquement, non implémenté)
- **Rôle :** Double laboratoire d'entraînement auditif branché en direct sur `core-dsp` (**oreille musicale** + **oreille d'ingénieur du son**).
- **Budget RAM total multi-processus :** **`20–40 Mo`**.
- **Budget disque :** `< 20 Mo`.
- **Onboarding 1er clic :** Premier exercice guidé désactivable en 1 clic.

## Périmètre technique
- **Oreille musicale** : notes absolues/relatives, intervalles, gammes & modes, qualités d'accords & renversements, progressions harmoniques, **voice leading**.
- **Oreille d'ingénieur** : chasse à la fréquence EQ, compression (seuil/ratio/attaque), détection de larsen, phase & filtrage en peigne, saturation / écrêtage / True Peak.
- Difficulté adaptative locale (SQLite ou JSON), zéro score factice.

## Jalons stricts (`0.1 → 1.0`)
- **`0.1.0`** : spécification validée.
- **`0.3.0`** : exercices oreille musicale (notes, intervalles, gammes, accords).
- **`0.6.0`** : progressions, voice leading + 5 ateliers ingénieur sur stems réels.
- **`1.0.0`** : calibration finale d'écoute humaine et accessibilité clavier intégrale.
