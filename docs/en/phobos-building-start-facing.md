---
layout: default
title: "Building start facing"
lang: en
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# Building start facing

This Phobos feature is in every build and switches on with the Phobos switch.
A building can appear facing any direction instead of north, and a type can pick
its own direction or a random one.

```ini
[General]                         ; rulesmd.ini
BuildingStartFacing=0             ; integer, 256ths of a circle, default 0 (north)
BuildingStartFacing.Random=false  ; boolean, default no

[GAPOWR]                          ; a [BuildingTypes] entry
StartFacing=                      ; integer, defaults to [General]
StartFacing.Random=               ; boolean, defaults to [General]
```

The direction is a 256-point circle (`0..255`), unlike Tiberian Sun's 8-point
`StartFacing`, and is truncated to a byte as Phobos' `static_cast<BYTE>` does.
The type keys are Phobos `Nullable` values: `StartFacing=32` overrides the
global while an empty, `none` or invalid value inherits it, and
`StartFacing.Random=no` turns a global random start off for that type.

All four keys are read in every build. A key turns Phobos on for that game
(`rules::phobos_switch`); `[General] Phobos=no` keeps the feature off even when
the sections carry the keys, and stock rules keep every building facing north.

A random start facing draws `RandomRanged(0, 255)` from the scenario random
series once per building; the constructor keeps the drawn value, so a refused
placement's retry draws no second time.

## Native sites

- `BuildingClass::Mission_Construction` writes the body facing from the dormant
  `BuildingType+0xED8` byte at `0x00449AFE` (`mov ch,[eax+0xED8]`), which retail
  data leaves at 0. Phobos `BuildingClass_Mission_Construction_StartFacing`
  replaces that byte with the ruled direction and resumes at `0x00449B04`.
- `Mission_Selling` loads the same byte for comparison at `0x00449DAA`
  (`mov ebx,[eax+0xED8]`) and writes it at `0x00449DE9` (`mov ch,[eax+0xED8]`).
  Phobos `BuildingClass_Mission_Selling_StartFacing_Compare` and
  `..._Set` replace both, resuming at `0x00449DB0` and `0x00449DEF`.
- `TechnoClass::Unlimbo` takes the caller's `DirType` (`0x006F6D9A
  mov ah,[esp+0x30]`, stored at `0x006F6DA5`) and snaps the body to it at
  `0x006F6DAA` (`FacingClass::Snap`, `0x004C9300`). Phobos
  `TechnoClass_Unlimbo_BuildingStartFacing` (`0x006F6D9E`, replacing `push
  ecx` and `lea ecx,[esi+0x388]`) replaces AH with the ruled direction, skipping
  `AbstractFlags::Foot`, a `LaserFence` type and a building the scenario created
  from a map file.

Source: `src/Ext/Building/Hooks.cpp`, `src/Ext/Building/Body.h`,
`src/Ext/BuildingType/Body.cpp` and `src/Ext/Rules/Body.cpp` (by Noble Fish).

## Where VERA20K owns it

- `rules/ruleset/general.rs`: `[General] BuildingStartFacing` and
  `BuildingStartFacing.Random`, read through `phobos_switch::phobos_read`.
- `rules/object_type.rs` and `rules/object_type/reader.rs`: a BuildingType's
  `StartFacing` and `StartFacing.Random` as nullable overrides; a non-building
  type never reads them.
- `sim/world/world_spawn/construction.rs`: `structure_start_facing` decides the
  direction once, when the entity is constructed, and keeps it in the body
  facing, as Phobos keeps it in `ConstructionStartFacing`.
- `sim/world/world_spawn/constructed_reveal.rs`: `ruled_structure_facing` keeps that direction
  through Unlimbo instead of the placement caller's; a map-authored building
  keeps its authored direction and a laser fence is excluded.
- `sim/world/techno_ai/building_missions.rs`: the construction mission's ready
  step writes the same direction back at the port of `0x00449AFE` instead of
  the type's dormant north.
- `rules/ruleset/config_hash.rs`: the global and per-type values enter the
  multiplayer rules digest while Phobos plays.

VERA20K settles the direction at construction instead of at the first Unlimbo
attempt, so a factory product cancelled before placement consumes one scenario
draw that Phobos would not. The construction mission's ready step repeats the
value the constructor kept, so a building holds the ruled direction after its
build-up; VERA20K's sale writes no body facing, so Phobos' two selling hooks
have nothing to replace.
