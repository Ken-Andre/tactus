# SPEC — `apps/rhythm`

- **Version actuelle :** `0.1.0` (spécification uniquement, non implémenté)
- **Rôle :** Arrangeur multi-pistes complet compatible **formats binaires de styles arrangeur SFF1/SFF2** + batteries acoustiques multi-vélocités SFZ naturelles incluses dès l'installation.
- **Budget RAM total multi-processus :** **`35–80 Mo`** (streaming SFZ léger / kit de base compressé en FLAC 16-bit).
- **Budget disque :** `~40–65 Mo` (kit acoustique compact 4–6 couches de vélocité FLAC + styles originaux inclus) ; packs HD additionnels optionnels `.pack`.
- **Onboarding 1er clic :** Démo guidée Intro → Main → Fill → Ending désactivable en 1 clic.

## Périmètre technique
- Sections musicales complètes : `Intro A–C`, `Main A–D`, `Fill`, `Break`, `Ending A–C`, transitions quantifiées à la mesure.
- Parseur propre des fichiers binaires `.STY` (`SFF1`/`SFF2`) avec respect des règles de transposition d'accords (NTR/NTT) et pistes batterie/basse/accords/phrases.
- Moteur de lecture `.sfz` multi-vélocités (round-robin, mute groups charleston) alimenté dès l'installation par des kits acoustiques compressés FLAC.

## Jalons stricts (`0.1 → 1.0`)
- **`0.1.0`** : spécification validée.
- **`0.2.0`** : moteur `.sfz` FLAC + kit de base + sections `Main A–D / Fill / Break`.
- **`0.6.0`** : parseur `.STY` `SFF1/SFF2` complet + banque de styles originaux variés.
- **`1.0.0`** : écoute humaine réelle sur grilles complexes + test CPU `4 Go RAM`.
