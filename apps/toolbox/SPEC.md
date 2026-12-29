# SPEC — `apps/toolbox` (Lanceur de la suite)

- **Version actuelle :** `0.1.0`
- **Rôle :** Point d'entrée léger permettant de découvrir, vérifier le pré-vol système (RAM libre, périphériques audio) et lancer chaque application indépendante en processus séparé.
- **Budget RAM total multi-processus :** **`< 20 Mo`** (rendu Slint logiciel CPU pur, zéro WebView2, zéro thread audio ouvert au repos).
- **Budget disque :** `< 10 Mo` (exécutable natif seul).
- **Onboarding 1er clic :** Bandeau contextuel clair en haut de la grille expliquant comment ouvrir `Outils 0.1.0` et désactivable en 1 clic (persisté dans `%APPDATA%\Tactus\settings.json`).

## Architecture
- Ouvre directement sur la grille des 8 applications (aucun écran marketing).
- Affiche en temps réel la RAM libre mesurée (`GlobalMemoryStatusEx`) et le nombre de périphériques audio détectés (`cpal`).
- Lance les apps installées via `std::process::Command::spawn` (processus indépendants : un crash d'un module ne tue jamais les autres).

## Jalons stricts (`0.1 → 1.0`)
- **`0.1.0` (actuel)** : grille 8 apps, pré-vol RAM/audio réel, onboarding désactivable persisté, lancement direct de `Tactus-outils.exe`.
- **`0.2.0`** : détection automatique de tous les binaires frères installés + installation/vérification de packs offline (`.pack`).
- **`0.5.0`** : profils matériels génériques chargeables (`2x2`, `8x8`, `16x16`) transmis par argument CLI aux apps.
- **`1.0.0`** : installeur modulaire Windows/Linux par composant + tests d'ergonomie débutants validés.
