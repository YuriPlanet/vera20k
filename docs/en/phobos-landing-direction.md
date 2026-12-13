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

`LandingDir` and `AircraftDockingDirN` choose the heading an aircraft faces
when it lands. They affect the flight-update landing query; they do not change
the stock `AircraftClass::Landing_Direction` unless Phobos is on.

```ini
[AudioVisual]
PoseDir=0                          ; fallback heading, 0-255

[AircraftTypes]
0=ORCA
[ORCA]
AirportBound=yes
LandingDir=64                      ; 0-255, default PoseDir

[BuildingTypes]
0=GAAIRC
[GAAIRC]
NumberOfDocks=2
AircraftDockingDir=32              ; same as AircraftDockingDir0
AircraftDockingDir0=32             ; heading of dock slot 0
AircraftDockingDir1=96             ; heading of dock slot 1
```

## Behaviour

A building's dock heading wins over the aircraft's `LandingDir`. VERA finds
the dock slot from the aircraft's slot-0 radio contact and the building's contact
slot for that aircraft; a missing or unknown slot reads the building's slot-0
direction.

`AircraftDockingDir` is the same setting as `AircraftDockingDir0`. A later
slot without its own `AircraftDockingDirN` also falls back to slot 0. The
docking keys are read only when `NumberOfDocks > 0`, and slots at or above that
count are ignored.

`LandingDir` is a 0-255 byte. For an `AirportBound=false` aircraft a negative
value means "land on the current heading"; other values use their low byte.
A building dock direction still takes priority over a negative `LandingDir`.

With Phobos on and neither a building nor an aircraft override present, a
dock or link landing uses `PoseDir=` as a 256-way byte. A field landing
(no dock or link) uses Phobos `PoseDir.Field`, whose default is 32 ×
`[AudioVisual] PoseDir=`; that keeps the stock eight-way field heading. With
Phobos off, the stock path remains unchanged: contacts and passengers use an
eight-way heading shifted by 13, and `PoseDir` is shifted the same way.

## Native locations

- `AircraftClass::Landing_Direction @ 0x0041B760` is the stock query (radio
  contact `0x0065AE30`/`0x0065AD40`, passengers, then Rules `PoseDir +0x44`).
- Phobos `AircraftExt::GetLandingDir` feeds the flight-update hook
  `FlyLocomotionClass_FlightUpdate_LandingDir @ 0x4CF31C`. The hook stores
  `DirStruct(dir).Raw`; `DirStruct` turns a direction byte into `byte << 8`.
- The stock call shifts the eight-way value by 13; the Phobos value is already
  a 16-bit heading and must not be shifted again.

## Where VERA20K owns it

- `src/rules/object_type.rs`, `src/rules/object_type/reader.rs` — the nullable
  `LandingDir` and the per-dock direction vector, read with the global
  `phobos_read` probe so a key alone can enable Phobos.
- `src/rules/object_type/queries.rs` — `phobos_aircraft_docking_dir`, including
  the slot-0 fallback.
- `src/sim/aircraft/landing_base.rs` — the stock and Phobos branches of
  `landing_direction`, and `phobos_dock_direction`, the shared building-side
  query used by a flight update, production exit and Grand Opening.
- `src/sim/production/production_queue.rs` — factory exit uses the building
  direction for both Unlimbo and `PoseDir.Production` fallback.
- `src/sim/building_art.rs` — HoverPad Grand Opening uses the same building
  direction before `PoseDir.Production` fallback.
- `src/sim/world/fly_process.rs` — both callers use the returned 16-bit heading
  directly.
- `src/rules/ruleset/config_hash.rs` — `phobos-landing-direction-v1` covers
  the resolved `LandingDir` and per-building docking directions.

Regression tests: `phobos_reads_landing_and_docking_directions`,
`nonpositive_docks_leave_no_docking_direction`,
`aircraft_docking_dir_alone_is_slot_zero`,
`building_slot_direction_overrides_the_aircraft_landing_dir`,
`aircraft_landing_dir_is_a_256_way_heading`,
`positive_landing_dir_applies_to_non_airport_bound_aircraft`,
`negative_landing_dir_on_a_non_airport_bound_aircraft_keeps_current_heading`,
`phobos_dock_default_is_pose_dir_as_a_256_way_byte`,
`phobos_field_default_scales_pose_dir_by_32`,
`stock_landing_direction_keeps_the_eight_way_pose_shift`,
`an_airfield_puts_each_aircraft_it_builds_on_its_own_pad` and
`a_hover_pad_grand_opening_spawns_its_pad_aircraft`.

## Residuals

- `AircraftDockingDir.DefaultToPoseDir` is not read; its `true` default (fall
  through to the aircraft or PoseDir) is the implemented behavior.
- The spawner-owner branch of `AircraftExt::GetLandingDir` is not ported.
- Production exit and Grand Opening run before HELLO links the new aircraft, so
  they see the slot-0 fallback; per-slot `AircraftDockingDirN` applies once the
  aircraft has a dock slot.
- For a valid dock slot without its own `AircraftDockingDirN`, VERA follows the
  requested slot-0 fallback. Phobos `GetLandingDir` itself falls through to the
  building/aircraft defaults in that case; the requested fallback is intentional.
