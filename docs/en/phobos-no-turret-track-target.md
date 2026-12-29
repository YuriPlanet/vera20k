---
layout: default
title: "Turretless vehicles track their target while rearming"
lang: en
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# Turretless vehicles track their target while rearming

Every VERA20K build contains this Phobos feature. A turretless vehicle normally waits until its weapon's cooldown ends before turning its hull toward the target. With `NoTurret.TrackTarget` on, `GetFireError` answers `FACING` while the weapon is rearming, so `Fire_At_Target` starts the hull turn during the cooldown instead of after it.

```ini
[General]
NoTurret.TrackTarget=no    ; boolean, default no

[VehicleTypes]
0=SOMEVEHICLE
[SOMEVEHICLE]
Turret=no
NoTurret.TrackTarget=      ; nullable boolean; absent inherits [General]
```

- `[General] NoTurret.TrackTarget=` (boolean, default `no`): the game-wide switch.
- `[VehicleType] NoTurret.TrackTarget=` (nullable boolean): a type's own answer; absent inherits the global. A type's `no` overrides a global `yes`.
- Only a `Vehicle` type reads the type key; it is stored in Phobos' `UnitTypeExt`, so a key on an Infantry or Aircraft type is ignored and does not turn the Phobos switch on.
- The hook applies only to a type without a turret and to a Unit that is not warping in. A `Turret=yes` vehicle keeps its normal turret facing.
- When the hull is already aligned, the original `REARM` stays in force: the `locomotor_can_fire` answer at `0x00741300` returns the earlier error when the locomotor says it can fire, so U13 does not turn a successful answer into a shot during the remaining ROF.
- The tracking arm runs past U4's cell and `DeployToFire` query: the hook continues at `0x007410C3`, after both, while an `OK` or `FACING` base still asks the cell at `0x00741050`.
- A Jumpjet using an `OmniFire=yes` weapon with `OmniFire.TurnToTarget=yes` follows the same setting through `UnitClass_UpdateFiring_OmniFireTurnToTarget` (`0x00736E6E`). The normal Jumpjet `FACING` arm still only moves its locomotion facing outside `Cruising`.
- With `[General] Phobos=no`, or the Options switch **Off**, the key is retained but has no effect.

## Turrets without power

With the Phobos switch on, a vehicle that loses its power takes no new turret direction: a Robot Tank whose Robot Control Center is gone, or any vehicle under EMP. A turn already under way still finishes. The original keeps turning the turret back to the hull (`UnitClass_UpdateRotation_TurretFacing_EMP`, hook `0x00736990`).

## Native locations

- `NoTurret.TrackTarget` is read into `RulesExt::Global()->NoTurret_TrackTarget` and `UnitTypeExt::NoTurret_TrackTarget`; the latter is a `Nullable<bool>` that falls back to the global.
- `DEFINE_HOOK(0x7410BB, UnitClass_GetFireError_CheckFacingError, 0x8)` in `src/Ext/Techno/Hooks.Misc.cpp`: `OK` continues to `0x7410C3`; otherwise it returns `REARM` to `0x74132B` unless the type flag is set, the type has no turret and the Unit is not warping in. The `REARM` arm continues to `0x7410C3`, past the cell query.
- `UnitClass::GetFireError @ 0x00740FD0`: U11 checks `Turret=`, U12 compares the facing (skipped for `OmniFire`), and U13 at `0x00741300` tests the locomotor's `Can_Fire`; a zero answer returns the error saved at `[esp+0x28]` (the earlier `REARM`), while a nonzero answer returns that error.
- `DEFINE_HOOK(0x736E6E, UnitClass_UpdateFiring_OmniFireTurnToTarget, 0x9)` in `src/Ext/Unit/Hooks.Jumpjet.cpp`: for `OK` or `REARM` it turns `LocomotionFacing` on a Jumpjet and `PrimaryFacing` otherwise, when the selected weapon has `OmniFire` and `OmniFire.TurnToTarget`, the unit is not moving, and it is not warping in.
- Sources: `src/Ext/Rules/Body.cpp`, `src/Ext/Rules/Body.h`, `src/Ext/UnitType/Body.cpp`, `src/Ext/UnitType/Body.h`, `src/Ext/Techno/Hooks.Misc.cpp` and `src/Ext/Unit/Hooks.Jumpjet.cpp`.

## VERA20K ownership

- `rules/ruleset/general.rs`: the global key and its `false` default.
- `rules/object_type.rs` and `rules/object_type/reader.rs`: the nullable Vehicle-only key.
- `rules/ruleset/country_side.rs`: `no_turret_track_target_for` resolves the Vehicle override over the global behind the Phobos switch.
- `sim/combat/fire_error.rs`: `tracking_rearm` lets a turretless, non-warping Unit skip U4's cell query and `REARM` return; its U13 tail restores the earlier `REARM` when the locomotor answers `OK`.
- `sim/combat/fire_error_world.rs`: fills `FirerTypeFacts::no_turret_track_target` from the rules owner.
- `sim/combat/parallel_fire.rs` and `sim/combat/world_fire.rs`: the `OmniFire` turn uses the same accessor and keeps the fixed-Vehicle hull gate.
- `rules/ruleset/config_hash.rs`: `phobos-no-turret-track-target-v1`, only while Phobos is on and the global is true or a Vehicle type authored an override.
- Tests: `rules/phobos_fixed_vehicle_tests.rs` and `sim/combat/fire_error_tests.rs`.
