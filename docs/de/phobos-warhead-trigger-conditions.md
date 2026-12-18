---
layout: default
title: "Sprengkopf-Auslösebedingungen"
lang: de
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# Sprengkopf-Auslösebedingungen

*Maschinelle Erstübersetzung; Termini, Code und Pfade bleiben unverändert, im Zweifel gilt das englische Original.*

Diese fünf `[Warhead]`-Schlüssel begrenzen, auf welchen Zielen ein Phobos-Sprengkopf detoniert, welche Ziele sein direkter Schaden treffen darf und ob seine Phobos-Effekte eine von Null verschiedene `Verses` gegen die Zielpanzerung verlangen. Sie werden in jedem Build gelesen und über den Phobos-Schalter aktiviert; mit Originaldaten ändern die Standardwerte das normale Spiel nicht.

```ini
[YOURWARHEAD]                  ; ein Eintrag in [Warheads]
AffectsBelowPercent=1.0        ; Gleitkommazahl oder Prozent, Standard 1.0
AffectsAbovePercent=0.0        ; Gleitkommazahl oder Prozent, Standard 0.0
AffectsVeterancy=all           ; Liste aus none|rookie|veteran|elite|all, Standard all
AffectsNeutral=yes             ; boolesch, Standard yes
EffectsRequireVerses=yes       ; boolesch, Standard yes
```

Die tatsächlichen Schlüsselnamen lauten `AffectsBelowPercent` und `AffectsAbovePercent` (mit dem Plural `Affects`). Phobos akzeptiert die alte Schreibweise `Affect...` nur für `Crit.AffectBelowPercent`/`Crit.AffectAbovePercent`; die Warhead-Schlüssel haben keinen Alias.

## Schlüssel und Zielregeln

| Schlüssel | Standard | Wirkung |
| --- | --- | --- |
| `AffectsBelowPercent` | `1.0` | Zielgesundheit muss höchstens diesem Anteil der `Strength` des Typs entsprechen (`<=`) |
| `AffectsAbovePercent` | `0.0` | Zielgesundheit muss über diesem Anteil liegen (`>` bei positiver Gesundheit; `>=` bei nicht positiver Gesundheit) |
| `AffectsVeterancy` | `all` | Kommagetrennte Ränge (`none`, `rookie`, `veteran`, `elite`, `all`); nur genannte Ränge passen |
| `AffectsNeutral` | `yes` | `no` lehnt ein Ziel ab, dessen Haus neutral ist (`MultiplayPassive=` / `HouseClass::IsNeutral`) |
| `EffectsRequireVerses` | `yes` | `yes` verlangt nicht null `Verses` gegen die Zielpanzerung vor Phobos-Effekten; `no` umgeht diese Prüfung |

`AffectsBelowPercent` und `AffectsAbovePercent` akzeptieren Dezimalbrüche oder Prozentangaben (`0.5` und `50%` sind gleichwertig), gelesen mit Phobos' Double-Parser. Beide Bedingungen müssen erfüllt sein; ist die obere Grenze größer als die untere, passt nie ein Ziel (Phobos protokolliert nur eine Entwicklerwarnung). `HealthCheck` wird aus `AffectsAbovePercent > 0.0 || AffectsBelowPercent < 1.0` abgeleitet.

Das Gesundheitsverhältnis ist `Health / Strength` des Ziel-TechnoTyps (Infanterie, Fahrzeuge, Flugzeuge und Gebäude). Bei positiver Gesundheit gilt `health > above && health <= below`; bei null oder negativer Gesundheit gilt `health >= above && health <= below`, außer dass nicht positive Gesundheit mit `Strength = 0` immer passt. Positive Gesundheit bei `Strength = 0` verhält sich wie das native Unendlich und verfehlt die obere Grenze.

`AffectsVeterancy` nutzt die Bitmaske `AffectedVeterancy`. Tokens sind nicht groß-/kleinschreibungsabhängig und können kombiniert werden (`veteran,elite`); Leerzeichen und Tabulatoren werden um Tokens ignoriert. Ein unbekanntes Token lässt den ganzen Lesevorgang scheitern und behält den vorhandenen Wert (Standard `all`). `all` passt auf jedes Ziel; sonst passen `elite` und `veteran` auf ihre Bits, und `rookie` (einschließlich Gebäuden und Typen ohne eigenen Rang) passt auf das `rookie`-Bit, sodass `none` auf kein Ziel passt.

`AffectsNeutral=no` lehnt ein neutrales Ziel vor den Verbündeten-/Feindprüfungen ab. Nicht neutrale Häuser sind von diesem Schlüssel nicht betroffen. Die Neutralprüfung steckt sowohl in Phobos' `WarheadTypeExt::CanTargetHouse` (`src/Ext/WarheadType/Body.cpp`) als auch im Direktschaden-Gate und gilt auch für Aufrufe mit `IgnoreDefenses`.

`EffectsRequireVerses` steuert die Phobos-Zieleffekte (`DetonateOnOneUnit`: kritische Treffer, AttachEffects, Schildmodifikatoren und weitere Phobos-Sprengkopfeffekte). Bei `yes` muss das Ziel zusätzlich `AffectsAir`/`AffectsGround` und `GetWarheadVersusArmor(...) != 0.0` bestehen; bei einem aktiven, nicht durchschlagenen Schild wird dessen Panzerungstyp verwendet. Bei `no` entfallen diese Prüfungen und die Phobos-Effekte laufen trotzdem. Vanilleschaden, die Vanilla-`AnimList` und Wege außerhalb von `DetonateOnOneUnit` (etwa Strahlung) werden davon nicht gesteuert. Der Standardwert folgt Phobos' Konstruktor (`WarheadTypeExt` in `src/Ext/WarheadType/Body.h`): `EffectsRequireVerses` wird mit `true` initialisiert, obwohl das Phobos-Dokumentationsbeispiel `false` zeigt.

## Phobos-Hooks und VERA20K-Zuständigkeit

- **Geschoss-Gate:** `BulletClass_Logics_NewChecks @ 0x4690D4` (`src/Ext/Bullet/Hooks.DetonateLogics.cpp`), gesteuert durch `Shrapnel.ObeyWarheadTriggerConditions` der Geschossart (überschreibt den `[CombatDamage]`-Globalwert, Standard `yes`). Ein scheiterndes Techno-Ziel überspringt die Shake-Züge und den Sprengkopfkörper und geht zu den Impact-Extras bei `0x469AA4`. VERA20K setzt dies in `sim::combat::world_receiver::warhead_trigger_skips` um.
- **Phobos-Zieldurchlauf:** `WarheadTypeExt::Detonate` und `DetonateOnOneUnit` (`src/Ext/WarheadType/Detonate.cpp`) rufen `CanTargetHouse` und `CanAffectTarget` für jedes betroffene Ziel auf, nicht nur bei Spezialeinschlägen. VERA20K wendet in `crit::can_detonate_on` auch für gewöhnliche `CellSpread`-Ziele `shield::can_target_house`, `warhead_triggers_allow` und `crit::can_affect_target` an.
- **Direktes ReceiveDamage-Gate:** Phobos `TechnoClass_ReceiveDamage_Shield` bei `0x701900` (`src/Ext/Techno/Hooks.ReceiveDamage.cpp`). Vor Schildphase, Schadensmultiplikatoren und Phobos-Effekten prüft es `IsHealthInThreshold`, `IsVeterancyInThreshold`, `AffectsNeutral` und die Invoker-Bedingung; bei Fehlschlag setzt es `damage = 0` und kehrt aus dem Hook zurück, sodass der native Körper mit Null weiterläuft. VERA20K führt dasselbe Gate in `world_receiver::commit_entity` aus; ein abgelehnter Aufruf überspringt Schild- und Rüstungsmultiplikatorphasen. Auf dem normalen Verteidigungspfad hebt die native Mindestschadensgrenze die Null auf einen Punkt; bei einem `IgnoreDefenses`-Aufruf entfällt diese Grenze und der abgelehnte Aufruf verursacht null Schaden.

## Einschränkungen

- `ApplyPerTargetEffectsOnDetonate=no` bleibt eine VERA20K-Abweichung: Phobos würde den Zieldurchlauf aus `ReceiveDamage` starten, während VERA20K ihn bei der Detonation für dieselben Ziele mit denselben zielbezogenen Zufallszügen ausführt.
- Der Phobos-Pfad `WarheadTypeExt::CanKill`, der ebenfalls Hausfilter liest, ist in diesem Zweig nicht portiert.
- `Shrapnel.ObeyWarheadTriggerConditions` ist in [Luftburst, Splits und Schrapnell](phobos-airburst-splits.md) beschrieben; seine Auslöseprüfungen nutzen nur Health, Veterancy, Neutral und Invoker, nicht `EffectsRequireVerses` (das wird von `CanAffectTarget` für `DetonateOnOneUnit` geprüft).

Siehe auch [Sprengkopfanimationen](phobos-warhead-animation.md) und [Schilde](phobos-shields.md).