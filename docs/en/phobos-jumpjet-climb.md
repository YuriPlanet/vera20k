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
spinning when it crashes, take its defaults from `[JumpjetControls]` again,
stay in the Air layer, and turn toward a target when an `OmniFire=yes` weapon
fires.

```ini
[General]                          ; rulesmd.ini
JumpjetClimbPredictHeight=false    ; look up to five cells ahead
JumpjetClimbWithoutCutOut=false    ; keep horizontal speed while climbing
JumpjetClimbIgnoreBuilding=false   ; measure the terrain floor, not building tops
OmniFire.TurnToTarget=false        ; OmniFire units turn their hull when firing

[SOMETECHNO]                       ; TechnoType
JumpjetClimbIgnoreBuilding=        ; boolean, defaults to [General]
JumpjetRotateOnCrash=true          ; spin during the crash fall
JumpjetAllowLayerDeviation=        ; boolean, defaults to [JumpjetControls]

[JumpjetControls]                  ; rulesmd.ini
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
facing. A small first step also measures the cell beside a diagonal step,
using Phobos's `getSideHeight` (cell level plus a building or techno height).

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

## Crash rotation and layer

`JumpjetRotateOnCrash=yes` is the stock behaviour: State 5 adds `0x2D00` to the
animated facing every frame. With Phobos on and the key `no`, the crash falls
straight down without the uncontrolled spin. The key is also readable from
`[JumpjetControls]` as the per-type default.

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

## OmniFire

`OmniFire.TurnToTarget=yes` lets a stationary unit whose selected weapon has
`OmniFire=yes` turn its hull toward the target when `GetFireError` answers
`OK` or `REARM`. The weapon key wins over `[General]`; both default to `no`.
The turn is written to the Jumpjet locomotor facing, so the normal facing
update carries the body with it.

A non-`OmniFire` Jumpjet is separate: when `GetFireError` answers
`Facing`, it now always turns its locomotor toward the target, as Phobos's
removed B36 fix did, without any key.

## Where VERA20K owns it

- `src/rules/jumpjet_params.rs`: `JumpjetDefaults` and the per-type reader with
  inherited defaults.
- `src/rules/ruleset/general.rs`: the `[General]` switches and the
  `[JumpjetControls]` block.
- `src/rules/object_type.rs` and `src/rules/object_type/reader.rs`: the
  `TechnoType` flags and their fallback to the globals.
- `src/rules/weapon_type.rs`: `OmniFire.TurnToTarget=`.
- `src/sim/movement/jumpjet_flight.rs`: the five-cell predictor, `Skip`,
  cutout gate, crash spin gate and the stock reference with building ignore.
- `src/sim/movement/jumpjet_movement.rs` and `src/sim/movement/locomotor.rs`:
  the type flags copied at link and the target-facing writer.
- `src/sim/world/jumpjet_cruise.rs`: the world's cell heights and the two
  global switches.
- `src/sim/world/display_registry.rs`: the Air-layer lock.
- `src/sim/combat/parallel_fire.rs` and `src/sim/combat/world_fire.rs`: the
  `OmniFire` aim carried from the Phase 3 decision to the fire visit.

## Residuals

- The predictor samples integer cell steps with Phobos's truncating
  trigonometry; the corner side-cell rule is reproduced but not exercised
  against a native capture beyond the flat and diagonal fixtures.
- `JumpjetClimbIgnoreBuilding=` is a height rule, not collision: a low-flying
  Jumpjet can visibly pass through a building, as Phobos documents.
- `JumpjetRotateOnCrash=` is marked for later adjustment in Phobos; VERA
  follows the current `develop` behaviour.
- `[JumpjetControls]` is read from every scenario's rules, so an edited stock
  section seeds type defaults even where no other Phobos key appears. Retail
  values equal the constructor seeds, so a retail game is unchanged.
- `JumpjetAllowLayerDeviation=` changes only the display layer; the object's
  sorting and targeting rules still use the stock height comparisons.
