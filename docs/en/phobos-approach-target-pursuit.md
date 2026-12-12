---
layout: default
title: "Pursuing the target during ApproachTarget"
lang: en
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# Pursuing the target during ApproachTarget

Every VERA20K build contains this Phobos feature. A game's rules, mode or map turns the Phobos switch on with either key below or with `[General] Phobos=yes`; with stock data the switch stays off and Approach keeps its ring destination.

Stock Approach sends a mover toward a ring of cells around its Target, at the radius of its own weapon range. Two optional keys let a TechnoType go straight for the Target itself instead, and end the approach as soon as the Target is in range.

```ini
[General]                                  ; rulesmd.ini
ApproachTarget.StopWhenInRange=no         ; boolean, default no
[VehicleTypes]
0=TANK
[TANK]
ApproachTarget.PursuitTarget=no           ; boolean, default no
ApproachTarget.StopWhenInRange=no         ; nullable boolean, default unset
```

- `[TechnoType] ApproachTarget.PursuitTarget=` (boolean, default no): the Target object itself becomes the Approach destination, in the manner of a Kirov chasing its target, instead of a ring cell. The legacy spelling `AttackMove.PursuitTarget=` is read first as its alias; the canonical key wins when both appear.
- `[TechnoType] ApproachTarget.StopWhenInRange=` (nullable boolean, default unset): true stops the mover as soon as the Target is in range and lets it keep the Target. Unset inherits `[General] ApproachTarget.StopWhenInRange=`.
- `[General] ApproachTarget.StopWhenInRange=` (boolean, default no): the global fallback. Its legacy spelling `AttackMove.StopWhenTargetAcquired=` is read first as an alias.
- A per-type `no` overrides a global `yes`, so an inherited setting can be switched off for one type.
- `PursuitTarget=` and `StopWhenInRange=` both apply to infantry and vehicles, as to every Foot-class mover.
- Both keys are Phobos inputs: with `[General] Phobos=no` they are ignored and do not open the switch.

When `PursuitTarget=` is on and the stop key does not end the call, Approach sets the object itself as the destination and returns. When `StopWhenInRange=` is on and the Target is already in range, Approach ends the approach instead of searching for another ring cell. A mover that is not really moving keeps its pending destination. Native `StopMoving` clears the locomotor destination but not a head it has already committed; `AbortMotion` only clears NavCom, so the mover can still finish that head. An open-topped transport carrying passengers skips the stop unless `OpenTopped.IgnoreRangefinding=yes`, which VERA20K does not port yet: it behaves as the default `no` and skips the stop.

## Native locations

- Pursuit: Phobos `Hooks.Firing.cpp`, `DEFINE_HOOK(0x4D57EA, FootClass_ApproachTarget_PursuitTarget, 0x9)`, on the arm after the drop/allow decision (`0x4D57E4`). The hook calls `FootClass::SetDestination(Target, 1)`, clears `EDI` and the stack destination at `0x10`, and jumps to the common return at `0x4D5A34`. The original instructions at `0x4D57EA` continue when the key is off.
- Stop: Phobos `DEFINE_HOOK(0x4D5A34, FootClass_ApproachTarget_StopWhenInRange, 0x6)`, on the in-range return reached from `0x4D5A2C`. When `closeEnough` holds the hook returns first for `InLimbo`, for a locomotor that is not really moving, and for an open-topped transport with passengers unless `OpenTopped.IgnoreRangefinding=yes`; otherwise a true type-or-global value calls `StopMoving()` and `AbortMotion()`. The native return at `0x4D5A34` follows either way.
- `FootClass::StopMoving` (Unit vtable `+0x500`, `0x004D55C0`) calls the active locomotor's `+0x48` `Stop_Moving`; Drive `0x004AFE00` clears its destination but keeps a committed head. `FootClass::AbortMotion @ 0x004DF0D0` clears NavComAux and NavCom only. VERA20K applies them in that order, with the locomotor's own follow-ups before the NavCom clear.
- Sources: `src/Ext/Techno/Hooks.Firing.cpp`, `src/Ext/Rules/Body.cpp`, `src/Ext/Rules/Body.h` and `src/Ext/TechnoType/Body.cpp`.

## VERA20K ownership

- `rules/ruleset/general.rs`: `[General] ApproachTarget.StopWhenInRange`, its alias and the false constructor.
- `rules/object_type.rs` and `rules/object_type/reader.rs`: both TechnoType keys, their aliases, and the nullable per-type stop value.
- `sim/movement/foot_approach.rs`: `approach_stop_when_in_range` resolves the type then the global; `stop_approach_motion` stops the active locomotor and then clears NavCom, only while `Is_Really_Moving_Now` holds; the Approach body sets the object destination before its NavCom recalc. Actors with either key take the serial Approach so the parallel destination planner cannot replace their destination with a ring cell.
- `rules/ruleset/config_hash.rs`: `phobos-approach-target-v1`, only for authored values while Phobos is on.
