---
layout: default
title: "Dauerhaft stehende Fahrzeuge (`Speed=0`)"
lang: de
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# Dauerhaft stehende Fahrzeuge (`Speed=0`)

Jeder VERA20K-Build enthält diese Phobos-Funktion. Ein `VehicleType` mit `Speed=0` steht dauerhaft still, solange der Phobos-Schalter an ist. Originaldaten enthalten keinen solchen Typ; mit ausgeschaltetem Phobos bleibt das ursprüngliche `Speed=0`-Verhalten erhalten.

```ini
[General]
Phobos=yes                 ; öffnet den Schalter; Speed 0 hat keinen eigenen Schlüssel

[VehicleTypes]
0=TEST
[TEST]
Speed=0                    ; dieser Fahrzeugtyp ist fixiert
```

- Die Regel gilt nur für einen Eintrag in `VehicleTypes`. Ein Infanterie-, Flugzeug- oder Gebäudetyp mit `Speed=0` wird nicht fixiert.
- Ein fixiertes Fahrzeug lehnt jedes neue Ziel ab. Die Anfrage wird vor dem Locomotor abgewiesen, und ein vorhandenes Ziel wird geleert. Ein Ziel, das dem bereits gehaltenen entspricht, kehrt wie im originalen `AssignDestination` vor dieser Prüfung zurück.
- Eine ausstehende `Move`- oder `Hunt`-Mission wird zu `Guard`; der vorhandene Pfad für ein eingesetztes Fahrzeug mit `Move` liefert dieselbe Antwort.
- Rumpf und Locomotor-Facing bleiben stehen. Ein Turm, sofern der Typ einen hat, zielt weiterhin unabhängig.
- Ein Ziel außerhalb der Reichweite antwortet mit `ILLEGAL`, nicht `RANGE`: Der Hook bei `0x0074132B` wandelt die Reichweitenablehnung um, sodass ein fixiertes Fahrzeug Ziele außerhalb seiner Waffenreichweite weder behält noch verfolgt.
- **Nicht für baubare Fahrzeuge verwenden.** Ein in der Fabrik gebautes Fahrzeug kann die Fabrik nicht verlassen; die Warnung entspricht der von Phobos.
- Diese Funktion hat keinen eigenen ini-Schlüssel. `[General] Phobos=yes` oder ein anderer Phobos-Schlüssel in Regeln, Modus oder Karte muss den Schalter einschalten.
- Phobos' `MovementRestrictedTo` wirkt ebenfalls auf `FootExt::CannotMove`; die `TurretResponse`-Leerlaufprüfung nutzt diesen Geländetyp-Test hier, einschließlich der Zweige für `LocomotorSource`, `Tunnel` und Brücken über Water/Beach. Die übrigen `CannotMove`-Hooks behandeln weiterhin nur `Speed=0`-Fahrzeuge als fixiert.

## Native Stellen

- `FootExt::CannotMove` (`src/Ext/Foot/Body.cpp`) antwortet für `pType->Speed == 0` mit wahr; das native Feld ist `TechnoTypeClass+0x678`.
- Ziel: `DEFINE_HOOK(0x741AA7, UnitClass_AssignDestination_DisallowMoving, 0x6)` springt nach `0x743173`. Die Prüfung auf gleiches Ziel bei `0x741A80..0x741A96` läuft vor dem Hook; VERA20K behält diesen frühen Rücksprung vor seiner Ablehnung.
- Rumpfdrehung: `DEFINE_HOOK(0x736B60, UnitClass_RotationAI_DisallowMoving, 0x6)` springt bei einem fixierten Typ nach `0x736AFB`; VERA20Ks `sim/movement/turret.rs` implementiert Phobos' `TurretResponse`-Überschreibung samt ihrer `FootExt::CannotMove`-Eingänge.
- Reichweite: `DEFINE_HOOK(0x74132B, UnitClass_GetFireError_DisallowMoving, 0x6)` antwortet mit `ILLEGAL` für `RANGE`, wenn `FootExt::CannotMove` wahr ist.
- Bewegungsmission: `DEFINE_HOOK(0x73EFC4, UnitClass_Mission_Hunt_DisallowMoving, 0x6)` ruft `HandleHunt` auf, das `Guard` einreiht; `DEFINE_HOOK(0x4D4203, FootClass_Mission_Move_DisallowMoving, 0x6)` geht in den Idle-Zustand. VERA20K beantwortet beide über die gemeinsame Missionsbehandlung mit `Guard`.
- Quellen: `src/Ext/Foot/Body.cpp`, `src/Ext/Foot/Hooks.DisallowMoving.cpp` und `src/Ext/UnitType/Body.h`.

## Zuständigkeit in VERA20K

- `rules/object_type.rs`: das vorhandene `Speed`-Feld, gelesen aus `TechnoTypeClass+0x678`.
- `rules/ruleset/country_side.rs`: `fixed_vehicle_for` verlangt den Phobos-Schalter, die Kategorie `Vehicle` und `speed == 0`.
- `sim/movement/track_path.rs`: `set_unit_destination` lehnt ein fixiertes Fahrzeug nach der Prüfung auf gleiches Ziel ab und leert sein NavCom.
- `sim/movement/parallel_pass.rs`: `compute_one_mover` antwortet `PureMove::NoOp`, sodass ein alter Pfad weder den Rumpf bewegt noch dreht.
- `sim/world/techno_ai/mission_handlers.rs`: `Unit` `Move` und `Hunt` reihen für ein fixiertes Fahrzeug `Guard` ein.
- `sim/world/unit_post.rs`, `sim/combat/parallel_fire.rs` und `sim/combat/world_fire.rs`: die Schreiber für Rumpf, Jumpjet-Locomotion und OmniFire-Drehung fragen `fixed_vehicle_for`; Turmschreiber nicht.
- `rules/ruleset/config_hash.rs`: `phobos-fixed-vehicles-v1`, nur bei eingeschaltetem Phobos und mindestens einem Fahrzeugtyp mit `Speed=0`.
- Tests: `rules/phobos_fixed_vehicle_tests.rs`, `sim/movement/track_fresh.rs`, `sim/world/techno_ai/tests.rs` und `sim/combat/fire_error_tests.rs`.
