---
layout: default
title: "Aircraft production and field-landing facing"
lang: en
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# Aircraft production and field-landing facing

This Phobos feature is in every build and switches on with the Phobos switch.
It separates the default direction a produced aircraft takes from the default
direction an aircraft takes when it lands in the field. Stock reads one
`[AudioVisual] PoseDir` for both, and treats it as 256ths of a circle for
production but as eight ways for a field landing.

```ini
[AudioVisual]                         ; rulesmd.ini
PoseDir.Production=                   ; integer, 256ths of a circle, defaults to PoseDir
PoseDir.Field=                        ; integer, 256ths of a circle, defaults to 32 * PoseDir
```

Both are Phobos `Nullable` integers read after stock `PoseDir`: an absent, empty,
`none` or invalid value inherits the default above, and a set value is truncated
to a byte as Phobos' `static_cast<DirType>` does. Either key turns Phobos on for
that game (`rules::phobos_switch`); `[General] Phobos=no` keeps both stock
directions, even when the section carries the keys.

`PoseDir.Production` is the direction written to an aircraft's
`SecondaryFacing`, the facing a Fly locomotor draws and turns with. The body's
`PrimaryFacing` keeps the Unlimbo direction unless the aircraft's effective
`ExtendedAircraftMissions` is on, in which case Phobos writes
`PoseDir.Production` there as well. The production exit asks `GetLandingDir`
twice: the first call (`0x443FC7`, `isProduction=false`) supplies Unlimbo, so
an explicit `AircraftDockingDir*` wins, otherwise an effective
`AircraftDockingDir.DefaultToPoseDir=false` uses the building's current
`PrimaryFacing`, and otherwise it reaches stock `PoseDir`. The second call
(`0x44402E`, `isProduction=true`) supplies the production facing: an explicit
docking direction, otherwise `PoseDir.Production`. A stock game writes stock
`PoseDir` to both facings.

A `HoverPad=true` building with `[General] SeparateAircraft=false` also
spawns its first `[General] PadAircraft` at the dock on Grand Opening, faces
it with an explicit `AircraftDockingDir*` or `PoseDir.Production`, queues
Guard, and answers HELLO and TETHER. The
native block checks the capture argument rather than ScenarioInit, so a
HoverPad placed on the map opens with one too.

`PoseDir.Field` supplies the field-landing fallback when no contact or landing
override applies. Its default, `32 * PoseDir`, is exactly stock's eight-way
reading: the low byte of `PoseDir * 32`, shifted left by 8, is the same 16-bit
facing as stock's `Landing_Direction() << 13` for every `PoseDir`. Retail's
`PoseDir=2` therefore still points due east (`0x4000`).

## Native sites

- `RulesExt` holds `PoseDir_Production` and `PoseDir_Field` as
  `Nullable<int>` (`src/Ext/Rules/Body.h:545-546`), reads both from
  `[AudioVisual]` after stock `PoseDir` (`src/Ext/Rules/Body.cpp:646-647`)
  and processes them with the other global rules (`1176-1177`).
- `AircraftExt::GetLandingDir` (`src/Ext/Aircraft/Body.cpp:128-193`) returns a
  `DirType`: stock `PoseDir` when no aircraft is given; the spawn owner's
  `GetDir()` for a spawnee; a dock's `AircraftDockingDirs` entry or the
  building's `GetDir()` where `AircraftDockingDir.DefaultToPoseDir` is off; a
  type's `LandingDir`; `PoseDir_Production.Get(poseDir)` when `isProduction`;
  stock `PoseDir` while a dock or link exists; otherwise
  `PoseDir_Field.Get(poseDir * 32)`, each masked with `& 0xFF`.
- `BuildingClass::ExitObject` asks `AircraftClass::PoseDir`
  (`0x00417FD0`, stock `PoseDir`) for the Unlimbo direction. Phobos'
  `BuildingClass_ExitObject_PoseDir1` (`0x443FC7`) replaces that call with
  `GetLandingDir(pAircraft, pThis)`; its second hook
  `BuildingClass_ExitObject_PoseDir2` (`0x44402E`) calls it with
  `isProduction=true` and writes the result to `PrimaryFacing` only for
  `ExtendedAircraftMissions`, and always to `SecondaryFacing`.
- `FlyLocomotionClass::FlightUpdate` computes the landing direction at
  `0x4CF31C` as `Landing_Direction() << 13`; Phobos'
  `FlyLocomotionClass_FlightUpdate_LandingDir` replaces it with
  `DirStruct(GetLandingDir(pAircraft)).Raw` and resumes at `0x4CF351`.
  `DirStruct` of a `DirType` is that byte shifted left by 8.
- `FlyLocomotionClass_FlightUpdate_SetPrimaryFacing` (`0x4CF190`, rear
  approach) and `FlyLocomotionClass_FlightUpdate_SetFlightLevel`
  (`0x4CF3D0`, early descent) also ask `GetLandingDir` for the same direction.
- `BuildingClass_GrandOpening` asks it at `0x446F67`, with the building set as
  context at `0x446F57`, for the aircraft a `HoverPad=true` building spawns
  while `[General] SeparateAircraft=false`.

Source: `src/Ext/Rules/Body.h`, `src/Ext/Rules/Body.cpp`,
`src/Ext/Aircraft/Body.cpp` and `src/Ext/Aircraft/Hooks.cpp`.

## Where VERA20K owns it

- `rules/ruleset/general.rs`: the two nullable overrides, read through
  `phobos_switch::phobos_read`.
- `rules/ruleset/lookup.rs`: `pose_dir_production` and `pose_dir_field` apply
  the fallbacks and truncate to a byte; `[General] Phobos=no` returns the
  stock bytes.
- `sim/production/production_queue.rs`: `exit_aircraft` chooses the Unlimbo
  direction from an explicit docking override, the building's current facing
  when the effective `AircraftDockingDir.DefaultToPoseDir` is false, or stock
  `PoseDir`; the production direction from an explicit override or
  `pose_dir_production`. It then snaps `barrel_facing` (SecondaryFacing, which
  Fly draws) to that production direction, and `body_facing` too when
  `ExtendedAircraftMissions` is on.
- `sim/building_art.rs`: `grand_opening`'s HoverPad block constructs the
  first `[General] PadAircraft` at the dock, faces it with an explicit
  `AircraftDockingDir*` or `pose_dir_production`, queues Guard, and sends
  HELLO/TETHER. The effective `DefaultToPoseDir=false` is not consulted for
  this production query.
- `sim/aircraft/landing_base.rs`: `landing_direction`'s field fallback returns
  `rules.pose_dir_field() << 8`; the stock path keeps its contact/passenger
  eight-way rounding, and the custom landing-direction branches own their
  dock/link/`LandingDir` overrides.
- `sim/world/fly_process.rs`: the Secondary landing direction and the landing
  alignment pass stock `PoseDir` with the rules and interner; the field fallback
  itself reads `pose_dir_field` inside `landing_direction`.
- `rules/ruleset/config_hash.rs`: either override enters the multiplayer
  rules digest while Phobos plays.

## Residuals

VERA20K still does not cover a spawnee's `SpawnOwner` facing. `LandingDir`,
`AircraftDockingDir*` and the contact/dock branches are owned by the custom
landing-directions feature in the flight update; this feature feeds their
`PoseDir.Field` fallback.

Factory exits and GrandOpening do not consult the aircraft's `LandingDir`: an
explicit docking direction and `PoseDir.Production` are covered, but a type
whose `LandingDir` should precede production still uses the pose default.
`AircraftDockingDir.DefaultToPoseDir=false` is covered for the first factory
query (`0x443FC7`, non-production), which supplies Unlimbo. GrandOpening is a
production query, so that false default does not change it.
