# SPEC — `apps/studio`

- **Version actuelle :** `0.1.0` (spécification uniquement, non implémenté)
- **Rôle :** DAW de production et enregistrement multipiste **RF64 streamé disque** (zéro chargement entier en RAM).
- **Budget RAM total multi-processus :** **`45–95 Mo`** hors plugins tiers.
- **Budget disque :** `< 25 Mo` hors projets audio.
- **Onboarding 1er clic :** Guide de prise et de mixage pas à pas désactivable en 1 clic.

## Périmètre technique
- Lecture/enregistrement multipiste asynchrone via ring buffers disque (`RF64` > 4 Go supporté nativement).
- Décodage universel (PCM 16/24/32, extensible `0xFFFE`, IEEE float, FLAC, MP3, AAC) sans downmix mono destructif.
- Compensation PDC mode Studio (`>= 16 384` échantillons) distincte du mode Live (`<= 128` échantillons).
- Export master offline déterministe `MIX` / `MASTERED -1,0 dBTP`.

## Jalons stricts (`0.1 → 1.0`)
- **`0.1.0`** : spécification validée.
- **`0.2.0`** : enregistrement RF64 16 pistes streamé disque + lecture synchrone.
- **`0.6.0`** : arrangement clips, automation, comping et mix bus.
- **`1.0.0`** : hébergement plugins worker isolé + test d'endurance 2 h.
