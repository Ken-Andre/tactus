# SPEC — `apps/console`

- **Version actuelle :** `0.1.0` (spécification uniquement, non implémenté)
- **Rôle :** Vrai moteur numérique de mixage N×N (`8 / 16 / 32` tranches) à logique console physique, agnostique matériel.
- **Budget RAM total multi-processus :** **`30–60 Mo`** (`renderer-software` par défaut).
- **Budget disque :** `< 15 Mo`.
- **Onboarding 1er clic :** Mode guidé désactivable en 1 clic.

## Périmètre technique
- Tranche complète : Trim, Polarité (`Ø`), HPF 24 dB/oct, **6 bandes paramétriques**, Gate, Compresseur, Sends Aux/Bus, Pan, Fader, Mute instantané 1 clic (`Unmute` protégé en mode verrouillé), Solo.
- Scènes, Undo/Redo 40 niveaux isolé du `SOS Master`, mode verrouillé avec pré-vol automatique (horloge/fréquence, plafond True-Peak, pistes armées).
- Architecture `core-audio` avec support **WASAPI Exclusive Mode** (`~5–10 ms` sans SDK propriétaire) et repli automatique WASAPI Shared.
- Ordre strict Master : `HPF subsonique → TruePeakMasterLimiter 4×`.

## Jalons stricts (`0.1 → 1.0`)
- **`0.1.0`** : spécification validée.
- **`0.2.0`** : moteur N×N 16ch live + pagination banques + WASAPI Exclusive.
- **`0.5.0`** : Gate/Comp/6 bandes EQ/Bus/Scènes + pré-vol mode verrouillé.
- **`1.0.0`** : endurance 2 h sur interface 16×16 réelle sans décrochage.
