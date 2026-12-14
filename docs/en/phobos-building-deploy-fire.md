---
layout: default
title: "Optional Phobos building DeployFire"
lang: en
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# Optional Phobos building DeployFire

The stock `DeployFire=` and `DeployFireWeapon=` keys live on the Techno type, but
only a unit's `Mission_Unload` deploy arm reads them; a building's `Unload` never
did. Phobos lets a non-Factory building enter `Unload` by a self click or the
Deploy command and fire its weapon at its own cell. The retry interval is set by
`DeployFireDelay=`:

```ini
[GAPOWR]                      ; rulesmd.ini, BuildingType
DeployFire=yes                ; boolean, stock key; Phobos reads it on buildings
DeployFireWeapon=0            ; weapon slot; stock default 1, -1 means SelectWeapon
DeployFireDelay=14            ; integer frames; unset draws RandomRanged(0, 2)+14
```

On a self click (`BuildingClass_ObjectClickedAction_DeployFire`, hook
`0x443459`) Phobos keeps the Factory arm first: a non-primary factory sends the
`Primary` event; only an empty `Factory` with `DeployFire=` calls
`ClickedMission(Unload)`. Inside `Mission_Unload`, hook `0x44E371`
(`BuildingClass_Mission_Unload_DeployFire`) runs after the stock Factory,
passenger and GapGenerator arms:

1. With `!GapGenerator && DeployFire`, the target becomes the building's own
   `GetCell()`;
2. `DeployFireWeapon >= 0` selects that slot, otherwise `SelectWeapon(own cell)`;
3. A `GetFireError(cell, weapon, true)` answer of `ILLEGAL` runs
   `ForceMission(Guard)`, so the building cannot remain in Unload forever;
4. `OK` plus a successful `Fire` with a `FireOnce=` weapon also runs
   `ForceMission(Guard)` (a Turret building's Unload cannot be cancelled
   reliably);
5. Every other answer returns `DeployFireDelay` (unset:
   `ScenarioClass::Random.RandomRanged(0, 2) + 14`) to the dispatch epilogue as
   the next-frame interval; the hook's `SkipGameCode` (`0x44E37F`) is the
   function epilogue, so stock's `Queue_Mission(Guard)` is skipped and the
   mission stays `Unload`.

The `DeployCommandClass_Execute` hook `0x730B09` also lets the Deploy key send
the selected building to `Unload`; it requires the current player's building to
be online and excludes Factory and GapGenerator. Self clicks and the Deploy key
end in the same `Unload` mission.

`DeployFireDelay` is a Phobos `BuildingTypeExt` key, so writing it alone selects
Phobos for that game; the stock `DeployFire=yes` alone does not open Phobos.
Set `DeployFireDelay` or `[General] Phobos=yes` as well. `[General] Phobos=no`
turns the feature off.

## Where VERA20K keeps it

- `rules/object_type` — the building-only `DeployFireDelay`
  (`Nullable<int>` through `phobos_read`) and
  `building_deploy_fire_admitted()`, which excludes Factory and GapGenerator.
- `app/input/context_order/self_click.rs` — the self click returns the Deploy
  command; the hover cursor reuses the same self-click answer.
- `sim/world/world_commands.rs` — `DeployMcv` sends a Structure to `Unload`.
- `sim/world/techno_ai/building_missions.rs` — the `Mission_Unload` DeployFire
  arm, `GetFireError`/`Fire`/`FireOnce` handling and the `ForceMission(Guard)`
  exits.
- `sim/scenario_tests/world/techno_ai/building_missions_tests.rs` — the firing,
  `DeployFireDelay` retry, `ILLEGAL`/`FireOnce` Guard and `Phobos=no`
  stock-behavior scenario tests.

## Residual differences

- A building carrying actual passengers still takes the stock unload arm first;
  an empty `Passengers=` capacity does not block DeployFire. The existing
  `UnitAbsorb=` gap remains: only `InfantryAbsorb=` runs its absorber scan.
- The building's own cell is converted from its `Location` directly
  (`packed_map_cell`), unlike the unit arm's `own_map_cell`, which requires a
  locomotor; a building has no Foot locomotor.
- `DeployFireWeapon=-1` reaches the full `SelectWeapon` choice only with real
  weapon/target combinations; rules tests cover the read and the scenario test
  uses explicit slot 0.
