---
layout: default
title: "Optionales Phobos-Screen-Shake nur im lokalen Sichtfeld"
lang: de
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# Optionales Phobos-Screen-Shake nur im lokalen Sichtfeld

Jeder VERA20K-Build enthält diese Phobos-Funktion. Der Phobos-Schalter des
Spiels aktiviert sie, wenn Regeln, Modus oder Karte `ShakeIsLocal` in
`[General]` oder an einem in `[Warheads]` gelisteten Sprengkopf gesetzt haben
oder `[General] Phobos=yes` gilt. Bei ausgeschaltetem Schalter laufen die
Shake-Schreibvorgänge eines Sprengkopfs wie in gamemd bei jeder Detonation.

```ini
[General]                  ; rulesmd.ini
ShakeIsLocal=false         ; boolean, default no

[SOMEWARHEAD]              ; a [Warheads] entry
ShakeIsLocal=              ; boolean, defaults to [General]
```

Der Sprengkopfschlüssel ist ein Phobos-`Nullable<bool>`: `yes` und `no`
überschreiben den globalen Wert, während ein leerer, `none`- oder ungültiger
Wert auf `[General]` zurückfällt. Ist der effektive Wert yes, überspringt eine
Detonation außerhalb des lokalen taktischen Sichtfelds den Screen-Shake-Block
vollständig einschließlich beider Main-RNG-Züge; Schaden, Animationen und
andere Detonationseffekte laufen weiter. Die Sichtbarkeit entspricht dem
nativen `TacticalClass::CoordsToClient`: das Schlachtfeld-Rechteck ist um
jeweils 360 Pixel nach links und rechts sowie 180 Pixel nach oben und unten
erweitert, mit inklusiven Kanten. Liegt der Punkt in diesem erweiterten Feld,
spielt der Shake normal. Die Headless-Simulation besitzt keine lokale Kamera
und behandelt jeden Punkt als sichtbar.

## Native Stellen

- `BulletClass_DetonateAtCoord` (`0x004690B0`) liest normalerweise die Paare
  `ShakeXlo`/`ShakeXhi` und `ShakeYlo`/`ShakeYhi` des Sprengkopfs
  (`0x004690CE..0x0046912B`) und zieht jede nichtnull-Achse über `RandomRanged`
  (`0x0065C7E0`) aus `g_MainRng` (`0x00886B88`), X vor Y.
- Phobos' `BulletClass_Logics_NewChecks` (`0x4690D4`, Hook `0x6`) prüft zuerst die
  Auslösebedingungen des Sprengkopfs (Fehler -> `GoToExtras=0x469AA4`) und fragt
  dann `TacticalClass::CoordsToClient`, ob die Einschlagkoordinate sichtbar ist.
  Ist das effektive `ShakeIsLocal` wahr und der Punkt verdeckt, kehrt der Hook mit
  `SkipShaking=0x469130` zurück: Der Shake-Block und beide Main-RNG-Züge werden
  übersprungen, der normale Detonationskörper läuft weiter.
- `RulesExt::ShakeIsLocal` (`[General]`, Standard false) und
  `WarheadTypeExt::ShakeIsLocal` (`[Warhead]`, nullable) lesen
  `src/Ext/Rules/Body.cpp` und `src/Ext/WarheadType/Body.cpp`; der Hook liegt in
  `src/Ext/Bullet/Hooks.DetonateLogics.cpp`.

## Zuständigkeit in VERA20K

- `rules/warhead_type.rs`: das nullbare `ShakeIsLocal` pro Sprengkopf.
- `rules/ruleset/general.rs`: `[General] ShakeIsLocal`.
- `rules/ruleset/country_side.rs`: `RuleSet::shake_is_local_for` mit Rückfall
  vom Sprengkopf auf die globale Einstellung und Phobos-Schalter.
- `app/input/camera.rs`: `local_tactical_view` bildet das aktuelle
  Schlachtfeld-Rechteck in Weltpixeln bei aktuellem Zoom; `TacticalAdmission::of_state`
  und der Tick-Treiber teilen es sich, und letzterer kopiert es vor jedem Tick
  über `Simulation::publish_local_tactical_view` in die Simulation.
- `sim/combat/state.rs`: `LocalTacticalView::contains_world_point` ist die
  einzige Umsetzung der nativen erweiterten, inklusiven Sichtbarkeitsprüfung;
  `projection_admitted` delegiert daran.
- `sim/combat/world_receiver.rs`: Der Shake-Block der Detonation prüft
  `local_view_shows_coord`, bevor er eine Achse zieht.