---
layout: default
title: "Turmlose Fahrzeuge zielen während der Abkühlung auf das Ziel"
lang: de
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# Turmlose Fahrzeuge zielen während der Abkühlung auf das Ziel

Jeder VERA20K-Build enthält diese Phobos-Funktion. Ein turmloses Fahrzeug dreht seinen Rumpf normalerweise erst, wenn die Waffe abgekühlt ist. Mit `NoTurret.TrackTarget` antwortet `GetFireError` während der Abkühlung mit `FACING`, sodass `Fire_At_Target` die Rumpfdrehung schon während der Abkühlung beginnt.

```ini
[General]
NoTurret.TrackTarget=no    ; Boolean, Standard no

[VehicleTypes]
0=SOMEVEHICLE
[SOMEVEHICLE]
Turret=no
NoTurret.TrackTarget=      ; nullable Boolean; nicht gesetzt erbt [General]
```

- `[General] NoTurret.TrackTarget=` (Boolean, Standard `no`): der globale Schalter.
- `[VehicleType] NoTurret.TrackTarget=` (nullable Boolean): der eigene Wert des Typs; nicht gesetzt erbt er den globalen. Ein `no` am Typ überschreibt ein globales `yes`.
- Nur ein `Vehicle`-Typ liest den Typschlüssel; Phobos speichert ihn in `UnitTypeExt`. Ein gleichnamiger Schlüssel an einem Infanterie- oder Flugzeugtyp wird ignoriert und schaltet den Phobos-Schalter nicht ein.
- Der Hook gilt nur für einen Typ ohne Turm und für eine Einheit, die nicht gerade warping in ist. Ein Fahrzeug mit `Turret=yes` behält seine normale Turmausrichtung.
- Ist der Rumpf bereits ausgerichtet, bleibt das ursprüngliche `REARM` in Kraft: Die `locomotor_can_fire`-Antwort bei `0x00741300` liefert den früher gespeicherten Fehler, wenn der Locomotor feuern kann; U13 macht aus einer erfolgreichen Antwort keinen Schuss während der restlichen ROF.
- Der Nachführzweig läuft an der Zell- und `DeployToFire`-Abfrage von U4 vorbei: Der Hook setzt bei `0x007410C3` fort, also nach beiden; ein `OK`- oder `FACING`-Basiswert fragt die Zelle weiterhin bei `0x00741050`.
- Ein Jumpjet mit einer `OmniFire=yes`-Waffe und `OmniFire.TurnToTarget=yes` folgt derselben Einstellung über `UnitClass_UpdateFiring_OmniFireTurnToTarget` (`0x00736E6E`). Der normale Jumpjet-`FACING`-Zweig bewegt sein Locomotion-Facing weiterhin nur außerhalb von `Cruising`.
- Mit `[General] Phobos=no` oder dem Optionsschalter **Off** bleibt der Schlüssel erhalten, hat aber keine Wirkung.

## Geschütztürme unter EMP

Mit eingeschaltetem Phobos nimmt ein Fahrzeug unter EMP keine neue Turmrichtung an. Eine bereits begonnene Drehung läuft zu Ende. Das Original dreht den Turm weiterhin zum Rumpf zurück, und Phobos tut das ebenso bei einem Robotpanzer, der nur sein Kontrollzentrum verloren hat (`UnitClass_UpdateRotation_TurretFacing_EMP`, Hook `0x00736990`).

## Native Stellen

- `NoTurret.TrackTarget` wird in `RulesExt::Global()->NoTurret_TrackTarget` und `UnitTypeExt::NoTurret_TrackTarget` gelesen; letzteres ist ein `Nullable<bool>` mit Rückfall auf den Globalwert.
- `DEFINE_HOOK(0x7410BB, UnitClass_GetFireError_CheckFacingError, 0x8)` in `src/Ext/Techno/Hooks.Misc.cpp`: `OK` läuft nach `0x7410C3` weiter; sonst kehrt `REARM` nach `0x74132B` zurück, außer der Typwert ist gesetzt, der Typ hat keinen Turm und die Einheit ist nicht warping in. Der `REARM`-Zweig läuft nach `0x7410C3` weiter, an der Zellabfrage vorbei.
- `UnitClass::GetFireError @ 0x00740FD0`: U11 prüft `Turret=`, U12 vergleicht das Facing (bei `OmniFire` übersprungen), und U13 prüft bei `0x00741300` das `Can_Fire` des Locomotors; eine Null-Antwort liefert den bei `[esp+0x28]` gespeicherten Fehler (das frühere `REARM`), eine Nicht-Null-Antwort diesen Fehler.
- `DEFINE_HOOK(0x736E6E, UnitClass_UpdateFiring_OmniFireTurnToTarget, 0x9)` in `src/Ext/Unit/Hooks.Jumpjet.cpp`: Bei `OK` oder `REARM` dreht es bei einem Jumpjet `LocomotionFacing`, sonst `PrimaryFacing`, wenn die gewählte Waffe `OmniFire` und `OmniFire.TurnToTarget` hat, die Einheit nicht fährt und nicht warping in ist.
- Quellen: `src/Ext/Rules/Body.cpp`, `src/Ext/Rules/Body.h`, `src/Ext/UnitType/Body.cpp`, `src/Ext/UnitType/Body.h`, `src/Ext/Techno/Hooks.Misc.cpp` und `src/Ext/Unit/Hooks.Jumpjet.cpp`.

## Zuständigkeit in VERA20K

- `rules/ruleset/general.rs`: der globale Schlüssel und sein `false`-Standardwert.
- `rules/object_type.rs` und `rules/object_type/reader.rs`: der nullable Schlüssel nur für `Vehicle`.
- `rules/ruleset/country_side.rs`: `no_turret_track_target_for` löst den Typwert gegen den Globalwert hinter dem Phobos-Schalter auf.
- `sim/combat/fire_error.rs`: `tracking_rearm` lässt eine turmlose, nicht warping Einheit die Zellabfrage und den U4-`REARM`-Rücksprung überspringen; der U13-Zweig stellt das frühere `REARM` wieder her, wenn der Locomotor `OK` antwortet.
- `sim/combat/fire_error_world.rs`: füllt `FirerTypeFacts::no_turret_track_target` aus dem Regelbesitzer.
- `sim/combat/parallel_fire.rs` und `sim/combat/world_fire.rs`: die `OmniFire`-Drehung nutzt denselben Accessor und behält die Rumpfsperre für fixierte Fahrzeuge.
- `rules/ruleset/config_hash.rs`: `phobos-no-turret-track-target-v1`, nur bei eingeschaltetem Phobos und wahrem Globalwert oder einer Überschreibung an einem Fahrzeugtyp.
- Tests: `rules/phobos_fixed_vehicle_tests.rs` und `sim/combat/fire_error_tests.rs`.
