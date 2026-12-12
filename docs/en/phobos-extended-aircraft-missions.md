---
layout: default
title: "Extended Aircraft Missions"
lang: en
---

# Extended Aircraft Missions

Phobos' `ExtendedAircraftMissions` family gives `AirportBound=yes` aircraft
waypoint missions, water destinations and missions that keep flying when their
target disappears. All keys are read with every build; with
`[General] ExtendedAircraftMissions=no` (the default) the stock aircraft
mission bodies run unchanged.

```ini
[General]                                      ; rulesmd.ini
ExtendedAircraftMissions=                      ; boolean, default false
ExtendedAircraftMissions.UnlandDamage=         ; integer, default -1

[AIRCRAFTTYPE]                                 ; an [AircraftTypes] entry
ExtendedAircraftMissions=                      ; boolean, inherit General
ExtendedAircraftMissions.SmoothMoving=         ; boolean, inherit the effective type value
ExtendedAircraftMissions.EarlyDescend=         ; boolean, inherit the effective type value
ExtendedAircraftMissions.RearApproach=         ; boolean, inherit the effective type value
ExtendedAircraftMissions.FastScramble=         ; boolean, inherit the effective type value
ExtendedAircraftMissions.UnlandDamage=         ; integer, inherit General
```

`ExtendedAircraftMissions.UnlandDamage` is the damage an airborne
`AirportBound=yes` aircraft takes every four frames when no docking bay is
available. `-1` crashes it at once (only meaningful with extended missions on);
`0` disables the damage while the aircraft keeps circling.

## Mission behaviour

- **Waypoints and water destinations.** With the switch on, aircraft planning
  accepts waypoints and the landing-zone check uses the aircraft's own
  `SpeedType=`/`MovementZone=` instead of the stock `Track`/`Normal` pair, so a
  Winged aircraft can keep a water destination.
- **Guard / Area Guard.** `[G]` and `[Ctrl]+[Alt]` search around the current
  position and return as soon as the target dies or ammunition runs out
  (aircraft orders are one-shot). Guard puts the guard target in
  `ArchiveTarget`; Area Guard hovers sideways around that archive, acquires a
  new target there with the Area threat mask, and drops the archive when it
  starts an attack.
- **Attack Move.** `[Ctrl]+[Shift]` moves toward the destination and searches
  for targets on the route. Running out of ammunition or reaching the
  destination returns the aircraft; destroying an auto-acquired target with
  ammunition left continues toward the destination.
- **Closed waypoint loops.** A closed loop makes the aircraft patrol the
  nodes, searching within `GuardRange` of its current position. When ammunition
  runs out it returns, rearms, and resumes the loop.
- **Fast scramble.** When a `Helipad=yes` building dies, a docked aircraft whose
  effective `FastScramble` is true receives `RUN_AWAY` instead of the stock
  `Strength*10` C4 damage.
- **No-crash idle.** With a non-negative effective `UnlandDamage`, an aircraft
  that would enter idle without a dock keeps circling a friendly airfield cell
  under Area Guard instead of crashing.
- **SmoothMoving.** Within `max(SlowdownDistance/2, turning radius)` of its
  destination the aircraft tries the next planning node; with none and no
  queued Area Guard it enters idle instead of overflying the point.
- **EarlyDescend / RearApproach.** A docking aircraft may start descending
  inside `SlowdownDistance` (EarlyDescend) and may approach from the opposite
  of `LandingDir` (RearApproach). RearApproach requires the aircraft to face
  the landing direction before the descent blends in.

## Native locations

| Behaviour | Hook |
| --- | --- |
| Waypoint admission and `NoAircraft` bypass | `AircraftClass::CanUseWaypoint`, `0x41CB50` |
| Water landing zone | `FootClass_IsLandZoneClear_ReplaceHardcode`, `0x4DDD66` |
| SmoothMoving | `0x4168C7`, `0x416A0A` |
| Guard -> Area Guard | `0x41A5C7` |
| Area Guard hover / rearm | `0x41A96C`, `0x41A982` |
| Attack target gone | `0x418CD1` |
| Special landing (EarlyDescend / RearApproach) | `0x4CF190` |
| Unlandable damage, no-crash idle | `0x414DA8`, `0x4179F7`, `0x417B82` |
| FastScramble | `0x4425B6`, resumes `0x44259D` |

## VERA20K ownership

- `rules/ruleset/general.rs` — global switch and `UnlandDamage` default.
- `rules/object_type.rs`, `rules/object_type/reader.rs`,
  `rules/object_type/queries.rs` — six nullable type fields, their readers and
  inherited accessors.
- `sim/world/planning.rs` — waypoint admission, empty-ammo loop stop and
  `Simulation::try_next_planning_node`.
- `sim/world/fly_landing.rs` — the aircraft's own speed type / movement zone.
- `sim/world/aircraft_move.rs`, `sim/aircraft/move_mission.rs` — SmoothMoving.
- `sim/aircraft/guard_mission.rs`,
  `sim/world/techno_ai/aircraft_guard.rs` — Guard / Area Guard and the sideways
  archive hover.
- `sim/aircraft/attack_mission.rs`, `sim/combat/aircraft_release.rs` — Attack
  target-gone routing.
- `sim/world/fly_process.rs` — EarlyDescend / RearApproach.
- `sim/world/techno_ai/aircraft_guard.rs`, `sim/aircraft/idle_entry.rs` —
  UnlandDamage, dock-heading exit and no-crash idle.
- `sim/world/lifecycle/detach.rs` — FastScramble on airfield death.
- `sim/docking/airfield_reload.rs` — resuming the loop after rearming.

## Residuals

- Native `TargetingTimer` and `IsLocked` are not modelled; the Area Guard
  acquisition runs every update and the hover destination is recomputed
  without the lock flag.
- `DockNowHeadingTo` is read as the first dock radio contact; the native
  building pointer is not stored separately.
- RearApproach adjusts the approach facing, not Phobos' extra
  destination-side offset that makes the final curve; the offset only affects
  the visible turn radius.
- `TryNearestDockBuilding` every-frame discovery is not run for extended
  missions; docking bay search stays on the `Enter` mission and the four-frame
  stock UnlandDamage path.
- The MouseOver guard-object override and the `GreatestThreat` allowed-threats
  replacement are not ported.
- The sideways hover uses `f64` arithmetic and the direct Fly `Move_To`, not an
  x87-exact copy; the resulting offset is within the per-frame movement
  resolution.
