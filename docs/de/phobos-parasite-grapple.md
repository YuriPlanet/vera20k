---
layout: default
title: "Phobos-Parasiten-Grapple und Partikel-Overrides"
lang: de
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# Phobos-Parasiten-Grapple und Partikel-Overrides

Jeder VERA20K-Build enthält diese Phobos-Funktion. Jeder der folgenden
Schlüssel oder `[General] Phobos=yes` schaltet den Phobos-Schalter des Spiels
ein. Bei ausgeschaltetem Schalter (auch bei `[General] Phobos=no`) werden alle
neuen Schlüssel ignoriert: Culling trifft nur Infanterie, Bisse nutzen immer
`[CombatDamage] DefaultSparkSystem` ohne Abschaltmöglichkeit, und der
Tintenfisch-Grapple spielt die originale `SQDG`-Animation.

```ini
[General]                              ; rulesmd.ini
Phobos=yes                             ; optionaler Schalter

[AudioVisual]
Parasite.GrappleAnim=SQDG             ; globale Animation, Standard SQDG

[CombatDamage]
DefaultSparkSystem=SPARKS             ; Original-Fallback
Parasite.DisableParticleSystem=no     ; globaler boolescher Wert, Standard no

[SOMEWARHEAD]                          ; a [Warheads] entry
Parasite.ParticleSystem=              ; nullbarer Typ; unset nutzt DefaultSparkSystem
Parasite.DisableParticleSystem=       ; nullbare boolesche Angabe; unset erbt global
Parasite.CullingTarget=infantry       ; AffectedTarget-Flags, Standard infantry
Parasite.GrappleAnim=                 ; nullbare Animation; unset erbt global
```

## Parsing und Priorität

- `Parasite.ParticleSystem` löst einen registrierten `[ParticleSystems]`-Typ
  ohne Beachtung der Groß-/Kleinschreibung auf. `<default>`, `none` und `<none>`
  löschen ihn zurück auf `DefaultSparkSystem`; fehlend oder leer behält den
  vorherigen Wert (standardmäßig unset), und ein unbekannter Name wird
  ignoriert und behält den vorherigen Wert.
- `Parasite.DisableParticleSystem` ist ein `Nullable<bool>`: unset erbt
  `[CombatDamage] Parasite.DisableParticleSystem` (Standard `false`).
  `<default>`, `none` und `<none>` löschen den Override; ein ungültiger Wert
  behält den vorherigen Wert.
- `Parasite.CullingTarget` ist eine Phobos-`AffectedTarget`-Flagliste:
  `land, water, empty, infantry, units, buildings, aircraft, all, none`,
  kommagetrennt und ohne Groß-/Kleinschreibung. Fehlend bleibt `infantry`
  (Sprengkopf-Standard); ein unbekanntes Token lässt den ganzen Lesevorgang
  scheitern und behält den vorherigen Wert. Die Zulassung nutzt
  `IsTechnoEligible` mit dem Hook-Standard `considerAircraftSeparately=false`:
  `all` erlaubt immer; enthält sie ein `AllContents`-Bit (`infantry`, `units`,
  `buildings`, `aircraft`), prüft Infanterie `infantry`, Einheiten `units`,
  Flugzeuge das `units`-Bit und ein 1x1-`IsStrange`-Gebäude ebenfalls das
  `units`-Bit statt `buildings`; fehlen diese Inhaltsbits, erlaubt jedes
  Nicht-`none`-Flag jeden Techno. `units` tötet daher auch Flugzeuge, während
  `aircraft` allein Flugzeuge nicht tötet und mit `units` kombiniert werden
  muss; `none` schaltet Culling aus.
- `Parasite.GrappleAnim` und `[AudioVisual] Parasite.GrappleAnim` lösen eine
  Animation per `AnimTypeClass::FindIndex` ohne Groß-/Kleinschreibung auf.
  Priorität: Sprengkopf, dann `[AudioVisual]`, dann Original `SQDG`. `none` /
  `<none>` ist ein ausdrückliches „keine Animation“ und unterdrückt sowohl den
  globalen Wert als auch den Original-Fallback. `<default>` und unbekannte
  Namen werden ignoriert und behalten den vorherigen Wert (unset erbt die
  nächste Stufe).

## Laufzeitwirkung

- Culling ersetzt den Originaltest `WhatAmI() == Infantry` in der normalen
  ParasiteClass-AI. Ein zugelassenes Ziel erhält seine eigene aktuelle
  Gesundheit als Schaden mit ignorierten Verteidigungen, genau wie beim
  originalen Infanterie-Culling (ein Biss tötet, sofern `ReceiveDamage` nicht
  ablehnt). Die Prüfung ändert die getrennte Original-`Culling=`-Prüfung der
  naval-Grapple-Phase nicht.
- Bei einem nicht gecullten Ziel erzeugt der Biss am Opferort
  `Parasite.ParticleSystem` (oder `DefaultSparkSystem`), sofern
  `Parasite.DisableParticleSystem` nicht true ergibt. `Anim[dir8]` des Bisses,
  Kippung und normaler Schaden laufen unverändert weiter.
- In Grapple-Phase 0 wird die gewählte Animation mit den originalen
  `0x600`-Draw-Flags am Opferort konstruiert. Bei ausdrücklichem `none` (oder
  nicht registrierter Animation) wird keine Animation erzeugt; der Grapple
  beginnt und läuft trotzdem normal weiter.

## Verfehlte Sprünge

Eine Terrordrohne, ein Hund oder ein Riesenkalmar, dessen Opfer am Ende des
Sprungs weg oder nicht mehr gültig ist, kehrt in die Zelle des Absprungs
zurück. Steht dort inzwischen eine andere Einheit, löscht das Original den
Springer. Mit Phobos landet er stattdessen, nach Norden gerichtet, auf der
nächsten Zelle, auf der er stehen kann, und wird nur gelöscht, wenn es keine
gibt (`ParasiteClass_TryInfect_MissBehaviorFix`, Hook `0x62AA32`). Anders als
bei Phobos gilt er in VERA nur dann als auf einer Brücke stehend, wenn diese
Zelle eine Fahrbahn hat.

## Native Stellen

- gamemd `ParasiteClass_AI` (Start `0x629FD0`; Hook bei `0x62A0AA`, 5 Bytes):
  Originaltest `WhatAmI() == 0xF` durch Phobos `IsTechnoEligible` ersetzt;
  erlaubter Pfad zurück zu `0x62A0B7`, abgelehnter Pfad zu `0x62A0D3`.
- gamemd `ParasiteClass_AI` (Hook bei `0x62A0D3`, 5 Bytes): ersetzt die
  Original-Partikelerzeugung; bei Deaktivierung überspringt der Hook sie,
  sonst erzeugt er das gewählte System an den Opferkoordinaten und kehrt zu
  `0x62A108` zurück.
- gamemd `ParasiteClass::UpdateSquidGrapple` (Start `0x6297F0`; Hook bei
  `0x6298CC`, 5 Bytes): ersetzt die Original-`"SQDG"`-Suche (`0x83665c`,
  `AnimTypeClass::FindIndex` `0x427CB0`) durch die nullbare Indexkette;
  Rückkehr zu `0x6298D6`, wo das vorhandene `cmp eax,-1` die Konstruktion
  überspringt. Phobos nennt diesen Hook `ParasiteClass_AI_GrippleAnim`.
- Phobos `src/Ext/Techno/Hooks.cpp` (`ParasiteClass_AI_CullingTarget`,
  `ParasiteClass_AI_ParticleSystem`, `ParasiteClass_AI_GrippleAnim`),
  `src/Ext/WarheadType/Body.h/.cpp`, `src/Ext/Rules/Body.h/.cpp`,
  `src/Utilities/TemplateDef.h`, `src/Utilities/Enum.h` und
  `src/Utilities/EnumFunctions.cpp`.

## Zuständigkeit in VERA20K

- `rules/ini_value.rs`, `rules/warhead_type.rs`,
  `rules/ruleset/general.rs`, `rules/combat_damage.rs` und
  `rules/ruleset/loading.rs`: parsen die Schlüssel pro geordnetem Durchlauf in
  `RulesPassProcessor` (ein früher gültiger Wert bleibt erhalten, wenn eine
  spätere Ebene den Schlüssel weglässt oder Phobos die Eingabe ablehnt) und
  projizieren die erhaltenen Werte.
- `rules/ruleset/country_side.rs`: `parasite_culling_target_for`,
  `parasite_disable_particle_system_for`, `parasite_particle_system_for` und
  `parasite_grapple_anim_for` wenden Schalter und Fallbacks an.
- `rules/effect_asset_catalog.rs`: bindet eigene Grapple-Animationen als
  Asset-Wurzeln, solange Phobos aktiv ist.
- `rules/ruleset/config_hash.rs`: `phobos-parasite-settings-v1` umfasst
  nicht-standardmäßige Parasiteneinstellungen; Original- und Phobos-aus-Spiele
  behalten den alten Digest, Spielstände von vor der Funktion bleiben
  kompatibel.
- `sim/combat/parasite.rs`: Culling und Partikelauswahl in der Biss-AI.
- `sim/combat/parasite_grapple.rs`: Animationsauswahl in Grapple-Phase 0.