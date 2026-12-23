---
layout: default
title: "Reines Luftabwehrprojektil"
lang: de
support:
  - extension: Kratos
    state: implemented
    optional: true
---

# Reines Luftabwehrprojektil

*Maschinelle Erstübersetzung; Termini, Code und Pfade bleiben unverändert, im Zweifel gilt das englische Original.*

`AAOnly=yes` auf einem `[ProjectileType]` Abschnitt (das Geschoss) verweigert jeden Schuss auf ein Ziel, das sich nicht in der Luft befindet:

```ini
[MissileAA]
AA=yes
AAOnly=yes
```

Kratos führt die Prüfung an seinem `TechnoClass_CanFire` Haken durch (`0x6FC339`, dessen Ablehnung `0x6FCB7E` = ILLEGAL ergibt): Der Schuss stoppt, wenn das Ziel nicht in der Luft ist, das `LandTargeting` des Schützen nicht `1` ist (`Land_Not_OK`, das das Original an Land ablehnt) und das Projektil `AA=yes` hat. Ohne `AA=yes` macht der Schlüssel nichts, wie bei Kratos ([source](https://github.com/ra2diy/KratosPP/blob/v0.2.4/src/Ext/TechnoType/Status/CanFireCheck.cpp)).

VERA liest den Schlüssel in `ProjectileType::aa_only` ein und antwortet ihm in `sim::combat::fire_error`, neben den Phobos- und Ares-Zweigen desselben Hakens. Es handelt sich um ein Flag für einen Typ, den das Original bereits hat, sodass es sich im Reader dieses Typs und nicht in einem eigenen Modul befindet.
