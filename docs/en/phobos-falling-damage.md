---
layout: default
title: "Optional Phobos falling damage"
lang: en
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# Optional Phobos falling damage

This Phobos feature is in every build and switches on with the Phobos switch.
It replaces the fixed "current Health" C4 hit a bomb receives when its bridge
fall ends, so a unit can survive the landing, take a strength-scaled hit or
sink with a different water value.

```ini
[CombatDamage]
FallingDownDamage=1.0             ; integer or percentage, default 1.0
FallingDownDamage.Water=           ; integer or percentage, unset by default
FallingDownDamage.AllowEMP=true    ; boolean, default true

[SOMETECHNO]                       ; TechnoType
FallingDownDamage=                 ; defaults to [CombatDamage]
FallingDownDamage.Water=           ; defaults to [CombatDamage], then its own FallingDownDamage
FallingDownDamage.AllowEMP=        ; defaults to [CombatDamage]
```

`FallingDownDamage` is a ratio of the type's `Strength=` when it is between
0 and 1 inclusive. A negative value is a ratio of the unit's current Health;
a value above 1 is already an absolute damage amount. The landing uses the C4
hit with `ignore_defenses=true`; a custom landing also passes the sixth
receiver argument as `false`, matching Phobos, so vehicle crew without
passenger capacity may escape a lethal landing.

The water value is used only when the landing cell is not a bridge deck and
its `LandType` is `Water` or `Beach`. Its fallback is the type's
`FallingDownDamage.Water`, then `[CombatDamage] FallingDownDamage.Water`, then
the type's land value, then the global land value. `FallingDownDamage.AllowEMP=no`
makes an EMP-locked falling unit take its current Health instead, which is the
stock death; the type's value overrides the global one.

A landing cell the unit cannot enter (`IsClearToMove` with infantry and
vehicles ignored, the type's `SpeedType` and `MovementZone`, and the cell's
bridge deck) always takes the current Health, before the EMP test. A computed
damage of zero skips `ReceiveDamage`; a landing that leaves the unit alive
clears `IsABomb`, so it no longer counts as a dropped bomb.

With the Phobos switch off, the stock landing hit is unchanged: current Health
through the C4 warhead.

## Native sites

Phobos `ObjectClass_Update_FallingDown_ToDead` at `0x5F4021`
(`src/Ext/Techno/Hooks.cpp`) replaces the landing section of
`ObjectClass::AI`'s falling-down update. The type values are read in
`src/Ext/TechnoType/Body.cpp` and the `[CombatDamage]` values in
`src/Ext/Rules/Body.cpp`; `Rules/Body.h` initializes the globals to 1.0,
`Nullable<double>{}` and true, and the TechnoType values to null.

## Where VERA20K owns it

- `rules/combat_damage.rs` — the three `[CombatDamage]` fields and defaults.
- `rules/object_type.rs`, `rules/object_type/reader.rs` — the per-TechnoType
  `Nullable` values.
- `sim/movement/parachute_descent.rs` — the landing branch in `object_ai_fall`:
  bridge/water classification, blocked-cell test, EMP gate, ratio resolution
  and the custom damage amount.
- `rules/ruleset/config_hash.rs` — the global and per-type values enter the
  multiplayer rules digest while Phobos plays.

## Residuals

- Phobos' `onParachuted` temporary flag is not modelled. VERA applies the
  landing branch to its retained `was_dropped_as_bomb` objects only; an
  ordinary parachute descent does not take the stock landing C4 either.
- Phobos' surviving-landing presentation is not ported: an Infantry survivor
  keeps its current sequence and deployment state instead of playing
  `Swim`/`Ready`, clearing `ShouldDeploy` and scattering its landing cell; a
  Unit survivor does not run `UpdatePosition(PCPType::During)`. The landing
  state itself (health, water/EMP choice and `IsABomb` clearing) is
  implemented.
- The custom ratio is computed in binary64 and truncated toward zero with Rust's
  saturating float-to-integer conversion. Phobos uses a binary32 read and a
  native `static_cast<int>`; ordinary retail-shaped values agree, while values
  outside the integer range saturate instead of invoking undefined native
  conversion.
