---
layout: default
title: "Custom landing direction"
lang: en
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# Custom landing direction

`LandingDir`, a building's `AircraftDockingDir*`, and
`AircraftDockingDir.DefaultToPoseDir` choose the heading an aircraft faces when
it lands. They affect the flight-update landing query; they do not change the
stock `AircraftClass::Landing_Direction` unless Phobos is on.

```ini
[AudioVisual]                         ; rulesmd.ini
PoseDir=0                             ; fallback heading, 0-255
AircraftDockingDir.DefaultToPoseDir=yes ; true by default

[AircraftTypes]
0=ORCA
[ORCA]
AirportBound=yes
LandingDir=64                         ; 0-255, default PoseDir

[BuildingTypes]                       ; rulesmd.ini
0=GAAIRC
[GAAIRC]
NumberOfDocks=2
AircraftDockingDir=32                 ; same as AircraftDockingDir0
AircraftDockingDir0=32                ; heading of dock slot 0
AircraftDockingDir1=96                ; heading of dock slot 1

[GAAIRC]                              ; artmd.ini, optional building override
AircraftDockingDir.DefaultToPoseDir=no
```

## Behaviour

An aircraft that belongs to a spawner, such as a Carrier's Hornet or a
Destroyer's Osprey, lands facing the way the spawner faces at that moment. This
comes before every key on this page.

A building's dock heading wins over the aircraft's `LandingDir`. VERA finds
the dock slot from the aircraft's slot-0 radio contact and the building's contact
slot for that aircraft; a missing or unknown slot reads the building's slot-0
direction.

`AircraftDockingDir` is the same setting as `AircraftDockingDir0`. A later
slot without its own `AircraftDockingDirN` also falls back to slot 0. The
docking keys are read only when `NumberOfDocks > 0`, and slots at or above that
count are ignored.

When no explicit `AircraftDockingDir*` applies,
`AircraftDockingDir.DefaultToPoseDir` decides the fallback. The global key is
in rulesmd.ini `[AudioVisual]`, defaults to `true`, and a BuildingType's ART key
overrides it. With the effective value `false` and a non-production docking
query, the aircraft uses the building's current `PrimaryFacing` instead of a
pose default. That heading follows the building's authored or dynamic facing,
such as a map-authored direction, `StartFacing`, or a building that turns in
play.

With the effective value `true`, the docking query falls through to the
aircraft's `LandingDir` and then the stock pose defaults: a dock or link landing
uses `PoseDir=` as a 256-way byte, while a field landing (no dock or link) uses
Phobos `PoseDir.Field`, whose default is 32 × `[AudioVisual] PoseDir=`; that
keeps the stock eight-way field heading. The false branch is skipped for
production queries, but factory exits and Grand Opening still consult the
aircraft's `LandingDir` after an explicit docking direction and before
`PoseDir.Production`.

A stock game (Phobos off) keeps the stock path: contacts and passengers use an
eight-way heading shifted by 13, and `PoseDir` is shifted the same way. With
Phobos on but no explicit docking or landing direction, the defaults above
apply.

## Native locations

- `AircraftClass::Landing_Direction @ 0x0041B760` is the stock query (radio
  contact `0x0065AE30`/`0x0065AD40`, passengers, then Rules `PoseDir +0x44`).
- Phobos `AircraftExt::GetLandingDir` (`src/Ext/Aircraft/Body.cpp:128-193`) feeds
  the flight-update hook `FlyLocomotionClass_FlightUpdate_LandingDir @ 0x4CF31C`.
  The hook stores `DirStruct(dir).Raw`; `DirStruct` turns a direction byte into
  `byte << 8`. `AircraftDockingDir.DefaultToPoseDir` returns the building's
  `PrimaryFacing.Current().GetDir()` when it is off and the query is not a
  production query.
- The global key is read from `[AudioVisual]` in `src/Ext/Rules/Body.cpp:645`
  (`AircraftDockingDir_DefaultToPoseDir`, default `true`); the BuildingType ART
  key is read in `src/Ext/BuildingType/Body.cpp:759-779`.
- `BuildingClass::ExitObject` asks the same query twice: the Unlimbo call at
  `0x443FC7` passes `isProduction=false`, so the false branch can supply the
  building facing, while `0x44402E` passes `isProduction=true` and writes
  `PoseDir.Production` to `SecondaryFacing` (and to `PrimaryFacing` when
  `ExtendedAircraftMissions` is on).
- `BuildingClass_GrandOpening` asks it at `0x446F67`, with the building as
  context at `0x446F57`, for a `HoverPad=true` building's first `PadAircraft`;
  that call is also a production query.
- The stock call shifts the eight-way value by 13; the Phobos value is already
  a 16-bit heading and must not be shifted again.

## Where VERA20K owns it

- `src/rules/ruleset/general.rs` — the global
  `aircraft_docking_dir_default_to_pose_dir`, read through `phobos_read`.
- `src/rules/art_data.rs` and `src/rules/object_type.rs`,
  `src/rules/object_type/reader.rs` — the nullable BuildingType ART override.
- `src/rules/object_type/queries.rs` — `phobos_aircraft_docking_dir` (including
  the slot-0 fallback) and the effective default query.
- `src/rules/ruleset/assets.rs` — projects the ART override onto the
  BuildingType.
- `src/sim/aircraft/landing_base.rs` — the stock and Phobos branches of
  `landing_direction`, `phobos_dock_direction`, the shared building-side
  query used by a flight update, production exit and Grand Opening, and
  `phobos_type_landing_dir` for the aircraft-type step.
- `src/sim/production/production_queue.rs` — the `0x443FC7` Unlimbo direction
  uses the building facing when the effective default is false, then the
  aircraft's `LandingDir`, then stock `PoseDir`; the `0x44402E` production
  direction uses the explicit override, `LandingDir` or `PoseDir.Production`.
- `src/sim/building_art.rs` — HoverPad Grand Opening uses an explicit building
  direction, the `PadAircraft` type's `LandingDir`, then
  `PoseDir.Production`; the false default is production-insensitive and does
  not change it.
- `src/sim/world/fly_process.rs` — both callers use the returned 16-bit heading
  directly.
- `src/rules/ruleset/config_hash.rs` — `phobos-landing-direction-v1` covers the
  resolved `LandingDir` and per-building docking directions;
  `phobos-aircraft-docking-default-v1` covers a false global default and a
  BuildingType ART override that differs from the global value.
- `src/rules/phobos_switch.rs` — lists both the global key and the ART override
  among the Phobos inputs.

Regression tests: `phobos_reads_landing_and_docking_directions`,
`nonpositive_docks_leave_no_docking_direction`,
`aircraft_docking_dir_alone_is_slot_zero`,
`building_slot_direction_overrides_the_aircraft_landing_dir`,
`a_spawned_aircraft_lands_facing_as_its_spawner_does`,
`a_returning_hornet_lands_facing_as_its_carrier_does_with_phobos`,
`aircraft_landing_dir_is_a_256_way_heading`,
`positive_landing_dir_applies_to_non_airport_bound_aircraft`,
`negative_landing_dir_on_a_non_airport_bound_aircraft_keeps_current_heading`,
`phobos_dock_default_is_pose_dir_as_a_256_way_byte`,
`phobos_field_default_scales_pose_dir_by_32`,
`stock_landing_direction_keeps_the_eight_way_pose_shift`,
`phobos_reads_docking_default_to_pose_dir`,
`docking_default_false_uses_the_building_facing_before_landing_dir`,
`building_art_docking_default_can_override_the_global_value`,
`explicit_docking_dir_wins_over_default_false`,
`a_false_docking_default_uses_the_factory_facing_on_unlimbo_only`,
`simulation_config_hash_covers_phobos_landing_and_docking_directions`,
`an_airfield_puts_each_aircraft_it_builds_on_its_own_pad` and
`a_hover_pad_grand_opening_spawns_its_pad_aircraft`.

## Compatibility notes

- `AircraftDockingDir.DefaultToPoseDir` is read only while Phobos is on. An
  ART-only override does not enable Phobos by itself; the mod needs the global
  key or `[General] Phobos=yes`, as with other ART-only Phobos keys.
- Production exit and Grand Opening run before HELLO links the new aircraft, so
  they see the slot-0 fallback; per-slot `AircraftDockingDirN` applies once the
  aircraft has a dock slot.
- For a valid dock slot without its own `AircraftDockingDirN`, VERA follows the
  requested slot-0 fallback. Phobos `GetLandingDir` itself falls through to the
  building/aircraft defaults in that case; the requested fallback is intentional.
