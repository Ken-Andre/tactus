# SPEC — `apps/salle`

- **Version actuelle :** `0.1.0` (spécification uniquement, non implémenté)
- **Rôle :** Plan interactif animé d'acoustique de salle + calibration par **balayage logarithmique (méthode Farina)**.
- **Budget RAM total multi-processus :** **`25–50 Mo`**.
- **Budget disque :** `< 15 Mo`.
- **Onboarding 1er clic :** Assistant pas à pas de placement micro/enceintes et sécurité de volume, désactivable en 1 clic.

## Périmètre technique
- Plan 2D interactif : dimensions `L × l × H`, modes propres axiaux, fréquence de Schroeder, délais d'alignement, zones de risque larsen.
- Calibration Farina (déconvolution sinusoïdale logarithmique) :
  - **Mode micro standard (non calibré)** : affichage et recommandations honnêtement limités **sous `300 Hz`** (modes de salle, délai, polarité) pour éviter des corrections d'aigus faussées.
  - **Mode micro calibré (`.cal`)** : chargement de courbe de calibration texte standard pour mesure large bande (`20 Hz–20 kHz`).

## Jalons stricts (`0.1 → 1.0`)
- **`0.1.0`** : spécification validée.
- **`0.3.0`** : plan 2D interactif animé + calcul modes propres & délais.
- **`0.7.0`** : acquisition & déconvolution Farina (mode `< 300 Hz` + import `.cal`).
- **`1.0.0`** : vérification réelle dans une salle acoustique avec micro calibré et micro standard.
