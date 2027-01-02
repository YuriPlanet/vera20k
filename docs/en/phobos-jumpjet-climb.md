---
layout: default
title: "Optional Phobos Jumpjet climb and OmniFire turning"
lang: en
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# Optional Phobos Jumpjet climb and OmniFire turning

This Phobos feature is in every build, the release build too, and plays in a
game whose rules hold one of its keys; such a key turns Phobos on for that game
([the switch](phobos.md#the-phobos-switch)). Retail data holds none, so a retail
game plays as the original. It lets a Jumpjet look several cells ahead before
climbing, keep moving while it climbs, ignore buildings as obstacles, stop
spinning (or use its own crash ROT) when it crashes, take its defaults from
`[JumpjetControls]` again, stay in the Air layer, and turn toward a target when
an `OmniFire=yes` weapon fires.

```ini
[General]                          ; rulesmd.ini
JumpjetClimbPredictHeight=false    ; look up to five cells ahead
JumpjetClimbWithoutCutOut=false    ; keep horizontal speed while climbing
JumpjetClimbIgnoreBuilding=false   ; measure the terrain floor, not building tops
OmniFire.TurnToTarget=false        ; OmniFire units turn their hull when firing
NoTurret.TrackTarget=false         ; let REARM turn a turretless/OmniFire hull too

[SOMETECHNO]                       ; TechnoType
JumpjetClimbIgnoreBuilding=        ; boolean, defaults to [General]
JumpjetRotateOnCrash=true          ; spin during the crash fall
JumpjetAllowLayerDeviation=        ; boolean, defaults to [JumpjetControls]
CrashROT=-1                        ; crash turn rate, -1 keeps stock 0x2D00
NoTurret.TrackTarget=              ; boolean, a VehicleType defaults to [General]

[JumpjetControls]                  ; rulesmd.ini, Phobos only
TurnRate=4                         ; JumpjetTurnRate default
Speed=14                           ; JumpjetSpeed default
Climb=5.0                          ; JumpjetClimb default
CruiseHeight=500                   ; JumpjetHeight default
Acceleration=2.0                   ; JumpjetAccel default
WobblesPerSecond=0.15              ; JumpjetWobbles default
WobbleDeviation=40                 ; JumpjetDeviation default
Crash=5.0                          ; Phobos addition, JumpjetCrash default
NoWobbles=false                    ; Phobos addition, JumpjetNoWobbles default
RotateOnCrash=true                 ; Phobos addition, per-type default
AllowLayerDeviation=true           ; Phobos addition, per-type default

[SOMEWEAPON]                       ; WeaponType
OmniFire.TurnToTarget=             ; boolean, defaults to [General]
```

## Climb prediction

`JumpjetClimbPredictHeight=yes` replaces the stock one-cell reference height
with the maximum over the next five cells (1280 leptons) along the locomotor
facing. Each sample is `GetFloorHeight` at that exact point plus the cell's
occupy height: a building's `Dimension2.Z`, otherwise 85 leptons for any
techno plus `CellClass::BridgeHeight` when the cell carries a bridge. A small
first step also measures the cell beside a diagonal step, using Phobos's
`getSideHeight` (cell level plus the same occupy height, bridge included).
`getSideHeight` reads only the type/[General] `ignoreOccupy` flag and not the
`LocomotorSource` reset inside `GetFloorZ`, so a held jumpjet keeps ignoring
side occupancy while its forward samples stop ignoring it.

The predictor sets a `Skip` byte when the current height is already
`JumpjetHeight=` above that maximum. `Skip` suppresses the stock
`0x0054D4FD..D52D` horizontal-speed cutout for that frame. A path that is still
too tall therefore stops horizontal movement unless
`JumpjetClimbWithoutCutOut=yes` is also set; that key skips the cutout directly,
so the unit keeps advancing while it climbs.

`JumpjetClimbIgnoreBuilding=yes` measures both the predicted and the stock
reference height from `CellClass::GetGroundHeight` rather than the building
top. The unit then flies through the building's upper floors instead of over
it, which can look like clipping.

## First take-off

With Phobos on, a Jumpjet that enters the map gives its flight heading the
direction its body already faces (`0x007ECDB8`), so it takes off that way. The
original starts every flight heading at east and turns the body there on the
first take-off. It shows on flying infantry from a Barracks and on Jumpjets that
a map places facing another way; a War Factory always sends its units out facing
east.

## Crash rotation and layer

`JumpjetRotateOnCrash=yes` is the stock behaviour: State 5 adds `0x2D00` to the
animated facing every frame. With Phobos on and the key `no`, the crash falls
straight down without the uncontrolled spin. The key is also readable from
`[JumpjetControls]` as the per-type default.

`CrashROT=` overrides the facing controller's turn rate for a type. `-1`, the
constructor default, keeps the stock rate and target `0x2D00`; a non-negative
value is passed to `LocomotionFacing.SetROT` (which clamps values at 127 and
shifts the low byte), while the stock `0x2D00` target offset remains. The
`JumpjetRotateOnCrash=no` gate still wins and suppresses all rotation.

With Phobos on, a wreck measures its height from the ground, so it falls
through a building as fast as it does in the open (`0x0054D326`). The
original wreck climbs against the building's top while it falls and sinks
through it slowly. A crashing Jumpjet also stops firing (`0x007ECDF4`). Both
also apply to a live vehicle that a Magnetron drops.

`JumpjetAllowLayerDeviation=no` locks an airborne Jumpjet to the Air display
layer. Stock switches between Air and Top by comparing the current height with
`JumpjetHeight=`; Phobos passes `INT32_MAX` as the cruise height to
`In_Which_Layer` instead. A grounded Jumpjet still draws on the ground.

## `[JumpjetControls]`

Phobos re-enables the obsolete section and reads its values as the starting
`TechnoTypeClass` Jumpjet block. Every per-type key above then inherits what
that section leaves unset; the constructor's own values apply only when the
section is absent. `Crash` and `NoWobbles` are new labels the original never
read there, and `RotateOnCrash` and `AllowLayerDeviation` feed the two type
flags.

With Phobos on, a Jumpjet under EMP or offline for want of its powering
building stops bobbing, as with `JumpjetNoWobbles=yes` (`0x0054D208`).

The section seeds type defaults only when the game's Phobos switch is on. With
the switch off, gamemd's constructor seeds stay in force and an edited
`[JumpjetControls]` changes only the separate stock `CruiseHeight` display
threshold, as the original does.

With Phobos on, `Speed=` in the section and `JumpjetSpeed=` on a type are
multiplied by the unit's speed bonuses (`0x0054D138`): crates, the house's type
multiplier, AttachEffect speed and `VeteranSpeed=` for a promoted type with
`FASTER`. In the original a Jumpjet ignores all of them. A vehicle that a
Magnetron lifts flies on a Jumpjet locomotor and gets its own bonuses too.

## OmniFire

`OmniFire.TurnToTarget=yes` lets a stationary **turretless** unit whose
selected weapon has `OmniFire=yes` turn its hull toward the target when
`GetFireError` answers `OK`, or `REARM` when `NoTurret.TrackTarget=yes`.
The weapon key wins over `[General]`; both default to `no`. The type key
`NoTurret.TrackTarget=` wins over `[General]`; its default `no` keeps a
reloading OmniFire unit's hull still, while an `OK` answer always turns.
A Jumpjet turn is written to the locomotor facing, so the normal facing update
carries the body with it; a non-Jumpjet body is written directly, and an
already matching `GetRealFacing` is left alone. A `Turret=yes` unit is outside
this hook entirely.

When `GetFireError` answers `Facing`, B36's first arm handles a `Turret=yes`
unit by writing only `SecondaryFacing`, even while it is `Cruising`. The
turretless Jumpjet arm turns its locomotor only while it is not `Cruising`;
when it is `Ground` it also turns `PrimaryFacing`. The turretless ordinary arm
writes `PrimaryFacing` and `SecondaryFacing` only while stationary with no
destination. A `Cruising` turretless Jumpjet is left alone.

With Phobos on, the turret of a Jumpjet without a target rests on the hull, in
flight as well as while hovering (`0x00736BA3`). The original aims it at the
unit's destination, which stays set while it hovers; from the destination cell
itself that aim is east.

## Where VERA20K owns it

- `src/rules/jumpjet_params.rs`: `JumpjetDefaults` and the per-type reader with
  inherited defaults.
- `src/rules/ruleset/general.rs`: the `[General]` switches and the
  `[JumpjetControls]` block.
- `src/rules/object_type.rs` and `src/rules/object_type/reader.rs`: the
  `TechnoType` flags (`CrashROT=`, `NoTurret.TrackTarget=`) and their fallback
  to the globals, plus the stock/Phobos jumpjet blocks.
- `src/rules/weapon_type.rs`: `OmniFire.TurnToTarget=`.
- `src/sim/movement/jumpjet_flight.rs`: the five-cell predictor (point floor
  plus building/techno/bridge occupy height), `Skip`, cutout gate, crash spin
  and `CrashROT=`, and the stock reference with building ignore.
- `src/sim/movement/jumpjet_movement.rs` and `src/sim/movement/locomotor.rs`:
  the type flags copied at link and the target-facing writer.
- `src/sim/world/jumpjet_cruise.rs`: the world's cell heights and the two
  global switches.
- `src/sim/world/display_registry.rs`: the Air-layer lock.
- `src/sim/combat/parallel_fire.rs` and `src/sim/combat/world_fire.rs`: the
  `OmniFire` aim carried from the Phase 3 decision to the fire visit.
- `tools/spatial_oracle/jumpjet_climb.py`: native floor samples for the
  selected diagonal side cells.

## Compatibility notes

- The predictor samples integer cell steps with Phobos's truncating
  trigonometry; the corner side-cell rule is reproduced, and
  `tools/spatial_oracle/jumpjet_climb.json` executes the original floor lookup
  for the selected corner cells, including level and bridge cases. The full
  predictor remains a Phobos extension body, not a replayed gamemd routine.
- `JumpjetClimbIgnoreBuilding=` is a height rule, not collision: a low-flying
  Jumpjet can visibly pass through a building, as Phobos documents.
- `JumpjetRotateOnCrash=` is marked for later adjustment in Phobos; VERA
  follows the current `develop` behaviour.
- `JumpjetAllowLayerDeviation=` changes only the display layer; the object's
  sorting and targeting rules still use the stock height comparisons.
