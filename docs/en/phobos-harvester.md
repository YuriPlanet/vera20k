---
layout: default
title: "Phobos harvester controls"
lang: en
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# Phobos harvester controls

These keys let a harvester keep guard duty, unload in portions, set its own
harvest and dump rates, and return to the nearest ore after unloading:

```ini
[General]
HarvesterDumpAmount=0.0        ; float; <= 0 unloads the whole slot
HarvesterScanAfterUnload=false ; boolean
Storage.TiberiumIndex=-1       ; integer; -1 keeps the harvested type, needs Ares

[VehicleTypes]
0=HARV
[HARV]
Harvester=yes
Harvester.CanGuardArea=false              ; boolean
Harvester.CanGuardArea.RequireTarget=false
HarvesterScanAfterUnload=yes             ; boolean, optional
HarvesterLoadRate=5                      ; integer, optional
HarvesterDumpRate=0.01                   ; minutes, optional
HarvesterDumpAmount=3                    ; float, optional
```

`Harvester.CanGuardArea=` lets a harvester take the Area Guard mission instead
of being switched to Harvest. Only a human-controlled harvester reads it, so
AI harvesters keep working. With `Harvester.CanGuardArea.RequireTarget=`, the
Area Guard visit needs a live target in the type's Area Guard range; without
one it queues Harvest again.

`HarvesterDumpAmount=` caps how much one unload gate drains, like the
Tiberian Sun mechanism; `0` or less drains the whole slot. It replaces the
global `[General] HarvesterDumpAmount=` when written on the type.

`HarvesterDumpRate=` is the time one portion of the unload animation takes, in
minutes, and `HarvesterLoadRate=` the stage rate the harvest tick arms at. Both
inherit `[General] HarvesterDumpRate=` / `[General] HarvesterLoadRate=` when
the type leaves them out.

`HarvesterScanAfterUnload=` makes an empty harvester rescan its long-scan
range after unloading and drive to a nearer ore cell instead of the cell it
recorded when it was full. A `Weeder=` harvester keeps the stock return path.
The key is optional and inherits the `[General]` value.

Turning the key on can make a freshly built harvester ignore its war factory
rally point, because the post-unload scan takes the mission's destination.

## Waiting cell at the refinery

A full miner too far from its refinery, or whose refinery is busy, first
drives to a cell near the refinery's `QueueingCell=`. The original looks for
one that suits a wheeled vehicle, in any part of the map, so it can pick a
cell the miner cannot reach, or pass over one the miner could crush its way
into. With Phobos on, a miner without `Teleporter=yes` looks with its own
`SpeedType=` and `MovementZone=`, within the area it can reach
(`UnitClass_Mission_Harvest_PathfindingFix`, hook `0x73ED66`).

## Stored tiberium type

`Storage.TiberiumIndex=` lets a unit's raw unload at a building whose type
sets `Refinery.UseStorage=yes` fill a chosen tiberium slot instead of the
harvested one; `-1`, the default, keeps the harvested type. The key needs
Ares and is inert while Phobos is off (`[General] Phobos=no` or the
launcher's Phobos setting), where the ordinary unload path runs (Ares's path
when Ares is on, the stock path otherwise).

Phobos converts the load by value,
`amount * harvested.Value / stored.Value`, rounds each float operation to
binary32, stores the result with `HouseClass::GiveTiberium`, and zeroes the
raw amount. A 25-value load of 10 bales therefore becomes 5 units of a
50-value type. The raw load is not paid as cash when the owner stores
resources; an AI house that Ares pays in credits still receives the
converted value. A purifier bonus still pays cash.

VERA refuses an index outside the four storage slots or the loaded tiberium
types, and a zero-value source or target, keeping the stock slot instead of
dividing by zero or dropping the load. Like the Phobos hook, the redirect
covers a unit's unload, not a slave miner's deposit into its master. A
`Weeder=` unit's unload is redirected at the same hook before its weed arm,
so it stores the configured type and adds no weed.

## Source

- `UnitTypeExt` (`src/Ext/UnitType/Body.h`, `Body.cpp`) reads the six keys.
- `FootClass_MissionAreaGuard_Miner` (`0x4D6D34`, go to `0x4D6D69`).
- `UnitClass_Harvesting` / `UnitClass_Harvest` load-rate hooks (`0x73D515`,
  `0x73D5D5`, `0x73E951`).
- `UnitClass_Mission_Unload_DumpAmount` (`0x73E411`) and the dump-rate hook
  (`0x73E361`).
- `UnitClass_MissionHarvest_HarvesterScanAfterUnload` (`0x73E730`).
- `RulesExt::Storage_TiberiumIndex` (`src/Ext/Rules/Body.cpp`),
  `UnitClass_Unload_Storage`'s hook (`0x0073E474`) and
  `BuildingExt::StoreTiberium`.

## Where VERA20K owns it

- `src/rules/object_type/reader.rs` and `src/rules/object_type.rs` read the
  six keys with the Phobos readers; `src/rules/ruleset/general.rs` reads the
  global values.
- `src/sim/world/techno_ai/mission_handlers.rs` keeps a qualifying harvester on
  the ordinary Area Guard path.
- `src/sim/miner/miner_system.rs` arms the stage at the type's load rate and
  takes the post-unload long scan.
- `src/sim/miner/refinery_dock.rs` uses the type's dump gate and drain cap and
  calls `src/sim/ares_tiberium_storage.rs::phobos_store_tiberium` for a unit's
  unload.

## Residuals

- VERA keeps whole bales where native storage amounts are floats, so a
  fractional but positive `HarvesterDumpAmount=` drains one whole bale per gate.
- `Harvester.CanGuardArea.RequireTarget=` runs the passive Greatest Threat scan
  with the Area Guard mask but without the call-local line-of-fire and fog
  inputs native `Target_And_Estimate_Damage` carries.
- `DefaultToGuardArea=` and `Anim.ShouldUseCellDrawer=` from the same Phobos
  documentation section are not ported.
- VERA refuses an out-of-range `Storage.TiberiumIndex=` or a zero-value
  source/target type and keeps the stock slot; Phobos does not guard those
  values.
