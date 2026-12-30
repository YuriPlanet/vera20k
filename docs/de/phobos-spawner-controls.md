---
layout: default
title: "Phobos: Spawner-Stromausfall und Raketenziel"
lang: de
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# Spawner-Stromausfall und Raketenziel

Diese Schlüssel steuern, was ein Spawner bei Stromausfall seines Gebäudes tut
und worauf eine gestartete Rakete zielt:

```ini
[CombatDamage]
MissileSpawnAttackCell=yes         ; Standard ja; no stellt das Objektziel wieder her

[BuildingTypes]
0=PAD
[PAD]
Powered=yes
Powered.KillSpawns=yes             ; Standard nein
Spawns=HORNET
SpawnsNumber=4
```

`Powered.KillSpawns=yes` gilt für ein `Powered=yes`-Gebäude mit SpawnManager.
Solange das Gebäude offline ist, löscht es das aktuelle und das wartende Ziel
des Managers und setzt ihn auf Leerlauf zurück; danach tötet es jedes
Flugzeug-Kind, das noch `Attacking` oder `ComingHome` ist, mit dem
Selbstschaden des C4-Sprengkopfs (Verteidigung ignoriert, keine
Passagierflucht). Bereits fliegende Raketen werden durch dieselbe
Manager-Zurücksetzung freigegeben, wie beim ursprünglichen `ClearAllTargets`
(`0x006B7BB0`), statt diesen Selbstschaden zu erhalten. Ein Gebäude mit Strom,
ein Typ ohne den Schlüssel und ein Spiel ohne Phobos behalten das
Originalverhalten.

`MissileSpawnAttackCell=yes` lässt eine gestartete Rakete auf die Mittelzelle
des Ziels statt auf das Zielobjekt zielen, sodass der Einschlag der Zelle folgt,
auf der das Ziel steht. Ein Gebäudeziel behält das Objektziel, damit seine
Mehrzellenprüfung erhalten bleibt. `no` stellt das ursprüngliche Objektziel
wieder her; das ändert den Einschlagort und damit den tatsächlichen
Schadensbereich.

Unabhängig von diesen Schlüsseln behält ein Flugzeug bei eingeschaltetem Phobos
seine Höhe, wenn es im Reiseflug eine Zielzelle mit Brücke erreicht. Im Original
fliegt es dort eine Brückenhöhe zu hoch, sodass ein Träger auf einer Brücke seine
Flugzeuge nie zurückbekommt (Hook `0x4CF3F9`, `src/sim/world/fly_process.rs`).

Mit Phobos wartet ein Flugzeug auf den Rest seiner Staffel im Feld nördlich
seines Trägers, wohin sein Start es geschickt hat. Das Original schickt es in
das Feld südlich des Trägers (Hook `0x6B769F`).

## Quelle

Phobos `BuildingExt::ApplyPoweredKillSpawns` (Hook `0x0043FBEF`, aufgerufen aus
`BuildingClass::Update`) und
`SpawnManagerClass_AI_SetDestinationForMissiles` (Hook `0x006B75AC`, Rückkehr
nach `0x006B75BC`). Die Manager-Zurücksetzung ist das ursprüngliche
`SpawnManagerClass::ClearAllTargets` (`0x006B7BB0`).

## Zuständigkeit in VERA20K

Die Schlüssel werden in `src/rules/object_type/reader.rs` auf `ObjectType` und
in `src/rules/combat_damage.rs` auf `CombatDamageDefaults` gelesen. Die
Stromausfall-Aktion und die Raketenziel-Ersetzung liegen in
`src/sim/spawn_manager.rs`; der Aufruf im Gebäude-Update liegt in
`src/sim/world/techno_ai.rs`.
