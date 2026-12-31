---
layout: default
title: "Phobos warhead Jumpjet overrides"
lang: en
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# Phobos warhead Jumpjet overrides

Every VERA20K build contains this Phobos feature. Any of the keys below, or
`[General] Phobos=yes`, turns the game's Phobos switch on. With the switch off
(`[General] Phobos=no` included), the keys are ignored and a lifted target
keeps its own Jumpjet block.

An `IsLocomotor=yes` warhead whose `Locomotor=` is `Jumpjet` (or its GUID
`{92612C46-F71F-11D1-AC9F-006008055BB5}`) can override the Jumpjet parameters
given to the target it lifts. This is the Magnetron-style lift path.

```ini
[SOMEWARHEAD]                       ; a [Warheads] entry
IsLocomotor=yes
Locomotor=Jumpjet
JumpjetTurnRate=                    ; integer, inherits the target type
JumpjetSpeed=                       ; integer, inherits the target type
JumpjetClimb=                       ; float, inherits the target type
JumpjetCrash=                       ; float, inherits the target type
JumpjetHeight=                      ; integer leptons, inherits the target type
JumpjetAccel=                       ; float, inherits the target type
JumpjetWobbles=                     ; float, inherits the target type
JumpjetNoWobbles=                   ; boolean, inherits the target type
JumpjetDeviation=                   ; integer leptons, inherits the target type
```

## Parsing and priority

- Each value is a Phobos `Nullable`: an absent key or a value the reader
  rejects keeps the previous value, while `<default>`, `none` or `<none>`
  clears the override so the target type's `[TechnoType]` Jumpjet block is
  inherited.
- The keys are read per ordered Rules pass and retained, matching
  `WarheadTypeExt::LoadFromINIFile` (`src/Ext/WarheadType/Body.cpp`). A later
  layer that omits a key or writes an invalid token does not erase an earlier
  valid layer.
- `JumpjetTurnRate`, `JumpjetSpeed`, `JumpjetHeight` and `JumpjetDeviation` use
  the integer reader; `JumpjetClimb`, `JumpjetCrash`, `JumpjetAccel` and
  `JumpjetWobbles` parse a double and store the nearest `f32`;
  `JumpjetNoWobbles` uses the boolean reader.
- Any key opens the Phobos switch on its own.

## Runtime effects

- When an `IsLocomotor` warhead installs a Jumpjet locomotor on a unit or
  aircraft, the resolved overrides replace the corresponding fields of the
  target's Jumpjet block; fields that are unset keep the target type's values.
  The hook covers all nine fields, including `NoWobbles` and `Deviation`
  (`src/Ext/Unit/Hooks.Jumpjet.cpp`).
- A Magnetron drops its victim as soon as its target changes: a new target,
  Stop or a lost target.
- `JumpjetHeight` is in leptons. A value below the cell height (208 leptons)
  is clamped to 208 by Jumpjet flight linking, including this override.
- A `Crashable=yes` vehicle, such as a landed Night Hawk or Siege Chopper,
  that is destroyed while a Magnetron holds it crashes and is removed. Without
  Phobos its hull lands with no health and stays on the map.
- The override applies only when the installed locomotor is actually Jumpjet;
  other locomotor kinds ignore the Jumpjet keys.
- A hover vehicle that a Magnetron sets down hovers if it is active at that
  moment. A Robot Tank whose Robot Control Center was lost or restored during
  the lift no longer keeps the state it had before.
- While Phobos is off, the override is cleared and the target type's ordinary
  Jumpjet values apply.
- With Phobos on, a vehicle that is lifted while it turns finishes the turn at
  `JumpjetTurnRate` (hook `0x0054AE44`). Once it is down, its own `ROT` applies
  again (`0x0054DAC4`). Without Phobos it turns at `ROT` throughout.

## Where VERA20K owns it

- `src/rules/jumpjet_params.rs`: `JumpjetOverride` reads the nine keys and
  applies present values over a `JumpjetParams` block.
- `src/rules/native_processing/`: `ProcessedType::warhead_jumpjet` retains the
  reads across ordered Rules passes.
- `src/rules/warhead_type.rs` and `src/rules/ruleset/loading.rs`: project the
  retained override and clear it when the Phobos switch is off.
- `src/sim/locomotor_lift.rs` and `src/sim/combat/world_receiver.rs`: apply
  the override while installing a Jumpjet locomotor, before the flight block
  clamps the height.
- `src/rules/ruleset/config_hash.rs`: `phobos-warhead-jumpjet-override-v1`
  covers non-default overrides while Phobos is on.
- Save migration: `ProcessedType::warhead_jumpjet` defaults to nine unset
  overrides, so older saves inherit every target type's Jumpjet block.