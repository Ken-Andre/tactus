# Tactus — DESIGN.md (Spécification Native `Rust + Slint`)

> **Version cible** : `0.1.0` (Toolbox + Outils pilote)  
> **Statut** : Gate Visuel (§0 de [README.md](README.md)) — **à valider avant le premier écran codé**  
> **Hygiène open-source** : zéro nom de marque propriétaire dans les tokens, icônes, textes ou code source.

---

## 1. Identité Visuelle & Règles Anti-Slop

Direction artistique : **manuel de laboratoire acoustique / précision suisse sur papier chaud**, contrasté par une **baie optique sombre (`#141312`)** strictement réservée aux instruments audio dynamiques (piano-roll vocal, pistes waveforms, boucle A–B, accordeur optique, analyseur RTA/FFT, vumètres True-Peak/LUFS).

### Synthèse opératoire issue des 7 dépôts lus à l'étape A
1. **Un seul accent d'action** : le **vermillon `#C94A1C`** porte les actions primaires, la tête de lecture, la mesure/tonalité active et la ligne de plafond `-1,0 dBTP`. Le **vert forêt `#1D7A54`** (`#4FB380` sur baie sombre) exprime exclusivement la justesse, l'état actif (`en cours`) ou la validation (`cache disque`).
2. **Séparation franche des surfaces** : pas de dégradés violet/indigo, pas de glassmorphism, pas de lueur néon (`box-shadow` diffus), pas d'ombres lourdes. Les hiérarchies reposent sur des écarts de luminance subtils et des **bordures hairline `1 px`**.
3. **Zéro ornementation IA** : aucun titre décoratif en `TOUTES MAJUSCULES`, aucun emoji dans l'UI, aucun graphique RAM décoratif dans le header, aucune grille de 7 cartes interchangeables.
4. **Clarté immédiate (10 à 60 ans)** : chaque contrôle conserve son **vrai terme technique** (`True Peak`, `dBTP`, `LUFS`, `FFT`, `Hann`, `ADAT S/MUX`, `cents`, `ONNX INT8`) sans jamais le remplacer par une analogie.
5. **Trois tests obligatoires** :
   - **Swap Test** : remplacer les libellés par un autre domaine casse la pertinence de chaque écran (les waveforms multi-pistes, le piano-roll `cents`, le cercle des quintes et l'échelle RTA logarithmique sont intrinsèquement audio).
   - **Freeze Test** : figer l'application à tout instant (`0 %`, `35 %`, `70 %`, `100 %`) garde un sujet net, sans chevauchement ni zone morte.
   - **Set Test** : les 4 familles de `Tactus Outils` et `Tactus Toolbox` possèdent chacune une **forme dominante distincte** (liste portrait / piano-roll vocal / multipiste horizontal / banc asymétrique looper+accordeur / banc de mesure RTA+vumètres).

---

## 2. Tokens 3 Couches (`Primitive → Semantic → Component`)

Trois thèmes réglables depuis le bouton paramètres de `Toolbox` (`Clair`, `Auto`, `Sombre`), **sans coût de maintenance supplémentaire**. Démarrage recommandé : **`Auto`** (suit le thème OS). La **baie optique `#141312` reste invariante** quel que soit le thème pour préserver le contraste des mesures audio.

### 2.1 Couche 1 — Primitives

| Token primitive | Valeur Hex | Rôle |
|---|---|---|
| `paper-50` | `#FFFFFF` | Surface carte claire |
| `paper-100` | `#FAF8F4` | Surface neutre secondaire claire |
| `paper-200` | `#F4F1EA` | Fond principal « Atelier clair » |
| `paper-300` | `#EFECE4` | Rail / barre d'état claire |
| `paper-400` | `#EAE5DC` | Piste d'onglets segmentés claire |
| `paper-500` | `#DFDBD2` | Bordure hairline claire |
| `paper-600` | `#C9C4BA` | Bordure forte / trait de frette clair |
| `ink-950` | `#121110` | Sous-panneau baie optique (accordeur, vumètres) |
| `ink-900` | `#141312` | Fond baie optique (invariant) |
| `ink-850` | `#1B1A18` | Texte principal clair / fond « Baie de studio » |
| `ink-800` | `#24221F` | Surface carte « Baie de studio » |
| `ink-750` | `#262421` | Bordure baie optique |
| `ink-700` | `#35322D` | Bordure contrôle sombre |
| `ink-500` | `#6B665E` | Texte secondaire clair |
| `ink-400` | `#8E887E` | Texte tertiaire / graduations sombres |
| `vermilion-600` | `#B43F15` | Bordure action primaire / hover sombre |
| `vermilion-500` | `#C94A1C` | **Unique couleur d'action globale** |
| `vermilion-100` | `#FDEBE4` | Teinte active douce sur papier clair |
| `forest-600` | `#1D7A54` | Statut juste / ouvert / cache (clair) |
| `forest-400` | `#4FB380` | Statut juste / actif (baie sombre) |
| `forest-50` | `#EDF5F1` | Badge statut clair |
| `teal-600` | `#2A7B88` | Identité app **Outils** |
| `teal-300` | `#4FB3A2` | Courbe spectre RTA / piste Basse |
| `amber-500` | `#D4882A` | Identité app **Rhythm** / piste Batterie / zone −6 à −1 dBTP |
| `slate-400` | `#949BA6` | Piste Autres |

### 2.2 Couche 2 — Sémantique (`Atelier clair` vs `Baie de studio`)

| Token sémantique | `Atelier clair` | `Baie de studio` (sombre) |
|---|---|---|
| `bg-canvas` | `#F4F1EA` | `#1B1A18` |
| `bg-rail` | `#EFECE4` | `#171614` |
| `bg-surface` | `#FFFFFF` | `#24221F` |
| `bg-surface-subtle` | `#FAF8F4` | `#1E1D1A` |
| `bg-track` | `#EAE5DC` | `#2A2825` |
| `bg-nav-active` | `#E6E1D7` | `#2E2B27` |
| `border-default` | `#DFDBD2` | `#34312C` |
| `border-strong` | `#CFCAC0` | `#45413B` |
| `text-primary` | `#1B1A18` | `#F4F1EA` |
| `text-secondary` | `#5C5750` | `#B9B2A6` |
| `text-muted` | `#7D786F` | `#8E887E` |
| `accent-action` | `#C94A1C` | `#C94A1C` |
| `accent-action-hover` | `#B43F15` | `#DA5727` |
| `status-ok` | `#1D7A54` | `#4FB380` |
| `optical-bg` | `#141312` | `#141312` |
| `optical-bg-alt` | `#121110` | `#121110` |
| `optical-grid` | `#211F1C` | `#211F1C` |
| `optical-divider` | `#262421` | `#262421` |

### 2.3 Couche 3 — Composants (mapping `crates/core-ui/ui/tokens.slint`)

```slint
export global TactusTheme {
    in-out property <bool> dark: false;

    out property <color> bg-canvas: dark ? #1b1a18 : #f4f1ea;
    out property <color> bg-rail: dark ? #171614 : #efece4;
    out property <color> bg-surface: dark ? #24221f : #ffffff;
    out property <color> bg-surface-subtle: dark ? #1e1d1a : #faf8f4;
    out property <color> bg-track: dark ? #2a2825 : #eae5dc;
    out property <color> bg-nav-active: dark ? #2e2b27 : #e6e1d7;

    out property <color> border-default: dark ? #34312c : #dfdbd2;
    out property <color> border-strong: dark ? #45413b : #cfcac0;

    out property <color> text-primary: dark ? #f4f1ea : #1b1a18;
    out property <color> text-secondary: dark ? #b9b2a6 : #5c5750;
    out property <color> text-muted: dark ? #8e887e : #7d786f;

    out property <color> accent: #c94a1c;
    out property <color> accent-hover: dark ? #da5727 : #b43f15;
    out property <color> status-ok: dark ? #4fb380 : #1d7a54;

    // Baie optique invariante
    out property <color> optical-bg: #141312;
    out property <color> optical-bg-alt: #121110;
    out property <color> optical-grid: #211f1c;
    out property <color> optical-divider: #262421;
    out property <color> optical-text: #eae6de;
    out property <color> optical-muted: #8e887e;

    // Rayons & épaisseurs
    out property <length> radius-card: 10px;
    out property <length> radius-control: 7px;
    out property <length> radius-item: 6px;
    out property <length> radius-squircle: 8px;
    out property <length> border-hairline: 1px;
}
```

---

## 3. Identité des 7 Applications & Spécification SVG

> **Correction impérative** : le compteur de l'onglet `Applications` dans `Tactus Toolbox` affiche **`7`** (et non `8`, la 8e brique étant le lanceur `Toolbox` lui-même).

| App | Dossier | Couleur squircle (`36×36`, rayon `8 px`) | Motif SVG blanc (`24×24`, trait `1.6 px`) | Résumé 1 ligne (Toolbox) |
|---|---|---|---|---|
| **Outils** | `apps/outils` | `#2A7B88` (sarcelle) | Onde acoustique / clé de précision | Voix, séparation hors ligne, pratique et mesure |
| **Console** | `apps/console` | `#C94A1C` (vermillon) | 3 faders verticaux étagés | Mixage numérique N×N, 6 bandes EQ, scènes |
| **Studio** | `apps/studio` | `#4A4945` (graphite) | Pistes multipistes + tête de lecture | DAW production, piano-roll et multipiste RF64 |
| **Rhythm** | `apps/rhythm` | `#D4882A` (ambre) | Grille de pads 4×4 | Arrangeur multi-pistes et kits SFZ expressifs |
| **Academy** | `apps/academy` | `#2E6F4E` (vert forêt) | Livre ouvert + sinusoïde | Cursus acoustique, mixage et harmonie (0→maîtrise) |
| **EarLab** | `apps/earlab` | `#8C3B5E` (prune-rose) | Oreille stylisée + crochet croche | Entraînement auditif musical et ingénieur |
| **Salle** | `apps/salle` | `#46688A` (bleu ardoise) | Plan carré + arcs de diffusion | Simulation acoustique et calibration Farina |

**Pastille d'état** (coin inférieur droit du squircle) : cercle `10 px` `#1D7A54` (avec anneau `2 px` de `bg-surface`) **uniquement** lorsqu'un processus enfant de cette app est actif.

**4 icônes du rail gauche de `Tactus Outils`** (`16×16 px`, trait `1.6 px`, `stroke-linecap: round`, `color: text-muted`, `accent` quand actif) :
1. `Voix` — microphone capsule sur pied
2. `Séparation et partitions` — 3 lignes horizontales + nœud de réglage
3. `Pratique quotidienne` — cadran/métronome circulaire
4. `Trousse terrain` — mallette technique

---

## 4. Typographie & Chiffres Tabulaires

Polices open-source (`SIL OFL 1.1`) **à embarquer dans `assets-bundled/fonts/`** (aucune dépendance système variable entre Windows/Linux/macOS) :
- **UI (sans-serif)** : **Inter** ou **IBM Plex Sans** (subset Latin + Français accentué `àâéèêëîïôùûüçÀÂÉÈÊËÎÏÔÙÛÜÇ·−×ØΩ`, poids `400`, `500`, `600` uniquement pour limiter le poids binaire/RAM).
- **Chiffres & métadonnées techniques (monospace tabulaire)** : **IBM Plex Mono** (poids `400`, `600`, SIL OFL 1.1, subset ASCII + `°µΩØ−×·#♭`).

*Note maquettes locales* : les 3 PNG vectoriels (`Séparation`, `Pratique`, `Trousse`) utilisent `Segoe UI` + `Cascadia Mono` présents localement sur Windows pour simuler fidèlement les métriques d'une paire sans + mono tabulaire.

### Échelle typographique stricte

| Niveau | Taille | Poids | Police | Usage |
|---|---|---|---|---|
| Display mesure | `44–56 px` | `600` | Mono | Note accordeur (`Mi2`, `La3`), `BPM` (`96`) |
| Valeur KPI baie | `24–26 px` | `600` | Mono | `True Peak` (`−1,2 dBTP`) |
| Titre app / accord | `16–18 px` | `600` | Sans | `Tactus Outils`, symbole d'accord grille (`Bm7`) |
| Titre de carte | `13.5–14 px` | `600` | Sans | `Grille harmonique`, `Métronome · 6/8` |
| Corps / nav | `13–13.5 px` | `450/600` | Sans | Items de rail, listes, boutons |
| Sous-onglets / pilule | `12–12.5 px` | `500/600` | Sans | Tabs segmentés, bandeau d'aide 1er clic |
| Métadonnées / unités | `10.5–11.5 px` | `400/600` | Mono | `06:14`, `−2,4 dB`, `250 Hz · −21,0 dB`, barre d'état |

---

## 5. Gabarits d'Écrans & Géométries Musicales Exactes

### 5.1 `Tactus Toolbox` (`440 × 720` px portrait, redimensionnable min `380 × 560`)
- **Structure colonne unique** : en-tête (`Tactus Toolbox` + icône engrenage `Réglages` avec point vermillon s'il y a une mise à jour), barre de 2 onglets (`Applications 7` | `Packs hors ligne`) + icône recherche, deux groupes encadrés (`Installées` avec `Tout mettre à jour`, `Disponibles`), pied de fenêtre (`1 application ouverte · XX Mo utilisés` + pilule `Passer l'aide ×`).
- **Lignes calmes** (`56–64 px` de haut) : une ligne à jour affiche uniquement son icône, nom, version/taille et bouton `⋮` discret à droite (jamais de gros bouton « Ouvrir » sur chaque ligne ; clic sur la ligne = lancer l'app).
- **Règle anti-chevauchement du menu `⋮`** : le popover (`Réglages`, `Nouveautés`, `Autres versions`, `Afficher les journaux`, séparateur, `Désinstaller…` en vermillon) s'ouvre **en overlay racine (`z-index` supérieur)** aligné à droite du kebab et se **retourne automatiquement vers le haut** s'il reste moins de `210 px` jusqu'au bas de la fenêtre.

### 5.2 `Tactus Outils` (`1280 × 760` px défaut, min `1024 × 640`)
- **Coquille fixe** : rail gauche `224 px` (`Voix`, `Séparation et partitions`, `Pratique quotidienne`, `Trousse terrain` + pied `XX Mo · hors ligne`), barre supérieure `62 px` (sous-onglets segmentés + pilule d'aide dismissible), zone contenu padding `18–28 px`, barre d'état basse `36 px` (monospace, zéro marque propriétaire).
- **Les 4 formes dominantes (Set Test validé)** :
  1. **Voix** ([tactus_outils_voix_ui_1798534719324.jpg](tactus_outils_voix_ui_1798534719324.jpg)) : barre de tessiture mesurée + grand piano-roll live (`#141312`) + readout note/cents à droite ; 2 cartes basses (`Programme de vocalises`, `Écoute guidée`).
  2. **Séparation et partitions** ([tactus_outils_separation_ui.png](tactus_outils_separation_ui.png)) : bandeau fichier + badge `En cache disque · 0 Mo IA au repos` + baie multipiste 4 stems (`Voix`, `Basse`, `Batterie`, `Autres`) sous frise d'accords synchronisée ; 2 cartes basses (`Grille harmonique 2×4`, `Position actuelle` guitare+piano).
  3. **Pratique quotidienne** ([tactus_outils_pratique_ui.png](tactus_outils_pratique_ui.png)) : baie optique scindée `68 % / 32 %` (Boucle A–B time-stretch + accordeur optique en arc `-50..+50 cents`) ; 2 cartes basses (`Métronome · 6/8`, `Cercle des quintes et bourdon`).
  4. **Trousse terrain** ([tactus_outils_trousse_ui.png](tactus_outils_trousse_ui.png)) : baie optique scindée `73 % / 27 %` (RTA/FFT logarithmique `20 Hz–20 kHz` + vumètres verticaux calibrés `True Peak dBTP` & `LUFS M/S/I`) ; 2 cartes basses (`Générateur de signal calibré`, `Calculateurs terrain` 3 lignes tabulaires).

### 5.3 Géométries musicales exactes (à coder en dur, jamais approximées)
- **Clavier piano** : pour chaque octave de 7 touches blanches (`0=Do, 1=Ré, 2=Mi, 3=Fa, 4=Sol, 5=La, 6=Si`), largeur blanche `W`, hauteur `H`, touches noires largeur `0.60 × W`, hauteur `0.60 × H`, placées **strictement après les indices `[0, 1, 3, 4, 5]`** (groupement exact `2 + 3`, jamais d'espacement uniforme).
- **Diagramme guitare 6 cordes** : cordes `6 → 1` de gauche à droite, sillet supérieur `2.4 px` (ou label de case ex. `2e` si barré), `×` corde étouffée, `○` corde à vide, barré pill arrondie + numéros de doigts centrés (`1..4`).
- **Cercle des quintes** : 12 secteurs égaux de `30°` centrés sur `Do` en haut (`-90°`), ordre horaire strict `Do, Sol, Ré, La, Mi, Si, Fa#, Réb, Lab, Mib, Sib, Fa` (anneau externe) et relatifs mineurs `lam, mim, sim, fa#m, do#m, sol#m, ré#m, sibm, fam, dom, solm, rém` (anneau interne).
- **RTA/FFT** : abscisse logarithmique `x = padL + log10(f / 20) / log10(20000 / 20) * plotW` ; ordonnée linéaire `dB` de `0` à `−90 dB`. Curseur calculé sur la valeur réelle du bin/enveloppe affichée.
- **Vumètres True Peak** : échelle non linéaire studio (`0..−12 dB` = `42 %`, `−12..−24` = `25 %`, `−24..−48` = `33 %`), ligne pointillée de plafond à **`−1,0 dBTP`**, label `−1` décalé à droite des barres pour ne jamais chevaucher `0`.

---

## 6. Stratégie de Rendu Natif `Slint` & Budgets Physiques Réels

Cible matérielle : **PC modeste `3–4 Go` / `8 Go` RAM, CPU type Intel Core i5 7e gén sans GPU dédié**.

| Composant | Renderer | Cible Working Set (total processus) | Cible Private Bytes | Contrainte clé |
|---|---|---|---|---|
| `tactus-toolbox.exe` | `renderer-software` | **`< 20 Mo`** | **`< 8 Mo`** | **Retirer `core-audio` (`cpal`)** des dépendances de `toolbox` (aucun pilote audio chargé au repos) |
| `tactus-outils.exe` | `renderer-software` + `SharedPixelBuffer` | **`< 35 Mo`** | **`< 15 Mo`** | `cpal` actif uniquement pendant écoute/micro ; polices subset OFL + SVG minimal |
| Worker IA ONNX INT8 | Processus binaire séparé à la demande | **`0 Mo` au repos**, `≤ 3–4 Go` pic | Libération OS complète à la fin | Garde-fou pré-vol RAM libre `≥ 1 200 Mo`, fenêtrage `10–15 s`, cache disque par empreinte |

### Règle de rendu `60 FPS` (anti-saccade logiciel)
- **Ne jamais tracer** le piano-roll live, les waveforms multipistes, la boucle A–B ou la courbe RTA/FFT avec des éléments `Path` Slint dynamiques recalculés à chaque frame.
- Allouer **une seule fois** un `slint::SharedPixelBuffer<slint::Rgb8Pixel>` côté Rust par canvas optique, y rasteriser grille + courbes + pics en entier (`0` allocation par frame), puis rafraîchir le `slint::Image` uniquement quand un nouveau bloc audio ou curseur change.
- **Validation obligatoire avant clôture `0.1.0`** : mesurer FPS effectif, % CPU d'un cœur et RAM totale multi-processus (`WorkingSet64` + `PrivateMemorySize64`) avec les **polices embarquées et le support SVG activés**.

---

## 7. Motion Craft & Onboarding 1er Clic

### Politique de mouvement (issue de `emilkowalski/skills` & `d3motion-updated`)
- **Actions `100+ / jour` → `0 ms` (instantané)** : changement d'onglet, bascule de rail, `S`/`M`, lecture/stop, raccourcis clavier, mise à jour des vumètres/aiguille.
- **Overlays occasionnels → `140–220 ms`, `ease-out`** (sortie `110 ms ease-in`) : ouverture/fermeture du popover `⋮`, apparition/fermeture de la pilule d'aide, panneau `Réglages`.
- Animer uniquement `opacity` / translation ; respecter `prefers-reduced-motion` (option `Réduire les animations` dans `Réglages` de `Toolbox`).

### Onboarding universel 1er clic
- Bandeau pilule **non bloquant** en haut à droite : 1 phrase claire en français (10–60 ans), vrais termes techniques préservés, bouton **`Passer l'aide ×`** toujours visible.
- Désactivable globalement en 1 clic dans `Réglages` pour les utilisateurs expérimentés.

---

## 8. Audit Honnête des 6 Maquettes & Défauts à Ne Pas Reproduire en Code

| Maquette | Origine | Défauts identifiés | Action obligatoire en code `0.1.0` |
|---|---|---|---|
| [tactus_toolbox_atelier_clair_1798534716535.jpg](tactus_toolbox_atelier_clair_1798534716535.jpg) | IA (`nano-banana-3`) | Compteur `Applications 8` faux (7 apps) ; menu `⋮` ouvert recouvre le bouton `Installer` d'Academy | Afficher `Applications 7` ; positionnement popover dynamique + retournement haut |
| [tactus_toolbox_baie_de_studio_1798534717586.jpg](tactus_toolbox_baie_de_studio_1798534717586.jpg) | IA (`nano-banana-3`) | Compteur `Applications 8` faux (7 apps) ; tailles Mo incohérentes entre clair/sombre (`28 Mo` vs `48 Mo`) | Calculer la taille réelle sur disque au lancement |
| [tactus_outils_voix_ui_1798534719324.jpg](tactus_outils_voix_ui_1798534719324.jpg) | IA (`nano-banana-3`) | Groupement des touches noires du clavier d'écoute approximatif | Coder la géométrie exacte `2 + 3` (§5.3) |
| [tactus_outils_separation_ui.png](tactus_outils_separation_ui.png) | Vectoriel local (`2880×1620`) | Polices système Windows (`Segoe UI`/`Cascadia Mono`) ; waveforms synthétiques déterministes | Embarquer polices OFL ; alimenter par vraies données PCM décodées (`symphonia`) |
| [tactus_outils_pratique_ui.png](tactus_outils_pratique_ui.png) | Vectoriel local (`2880×1620`) | Polices système ; état statique | Brancher `cpal` micro/ligne → YIN/pYIN pour l'accordeur & vrai time-stretch pour la boucle A–B |
| [tactus_outils_trousse_ui.png](tactus_outils_trousse_ui.png) | Vectoriel local (`2880×1620`) | Polices système ; courbe RTA analytique statique | Brancher FFT 8192 pts (Hann) + True-Peak 4× + LUFS (BS.1770) sur `core-dsp` |

*Note de transparence* : les 3 dernières maquettes ont été produites localement en HTML/SVG haute densité via Chrome headless (`@2x`) car le modèle `gemini-nano-banana-3` a renvoyé `HTTP 503 UNAVAILABLE` sur les 3 appels parallèles. Ce sont des maquettes de référence statiques, pas encore un rendu `Slint`.
