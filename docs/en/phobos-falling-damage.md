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
bridge deck) always takes the current Health, before the EMP test. That crash
and the EMP death return before the landing cleanup, leaving `IsABomb` set,
as Phobos does. A computed damage of zero skips `ReceiveDamage`; a landing
that leaves the unit alive clears `IsABomb`, so it no longer counts as a
dropped bomb.

An Infantry survivor also clears `ShouldDeploy`, plays `Swim` in water or
`Ready` on land unless its current sequence is already the one Phobos tests,
and scatters from the landing cell unless it is the cell content's tail. A
Unit survivor runs `UnitClass::UpdatePosition(PCPType::During)`, reason 1,
which skips the MCV deploy retry that reasons 0 and 2 make
(`UnitClass::Per_Cell_Process @ 0x00739EC0`).

Phobos also sets `OnParachuted` when a type conversion leaves an object in
the air with a locomotor that is not Fly, Hover or Jumpjet. It tests the new
type's locomotor, so a jumpjet turned into a ground type falls and a ground
type turned into a jumpjet keeps flying. For an object
that is still `IsABomb`, the next clear landing consumes that flag and skips
the custom ratio hit, so the converted object lands without falling damage;
an impassable landing cell still takes the crash death.

With the Phobos switch off, none of the keys is played and the stock landing
hit is unchanged: current Health through the C4 warhead.

## The outer lane of a high bridge

One side lane of every high bridge belongs to the structure only: nothing can
drive onto it. With Phobos on, the passability check refuses its deck
(`CellClass_IsClearToMove_BridgeEdges`, hook `0x4834E5`). Units on the bridge
no longer pick it when they scatter, and an object that falls onto it crashes,
as on any other landing cell it cannot enter. That includes a flying unit
converted to a ground type above it.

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
  bridge/water classification, blocked-cell test, EMP gate, ratio resolution,
  the custom damage amount and the surviving Infantry/Unit tail.
- `sim/object_fall.rs`, `sim/game_entity.rs` — the transient `OnParachuted`
  flag and the free-fall start.
- `sim/game_entity/type_conversion.rs` — the in-air conversion branch that
  starts a free fall and sets `OnParachuted`.
- `sim/movement/per_cell.rs` — reason 1 (`During`) for the Unit survivor's
  `UpdatePosition`.
- `rules/ruleset/config_hash.rs` — the global and per-type values enter the
  multiplayer rules digest while Phobos plays.

## Compatibility notes

- The custom ratio is computed in binary64 and truncated toward zero with Rust's
  saturating float-to-integer conversion. Phobos uses a binary32 read and a
  native `static_cast<int>`; ordinary retail-shaped values agree, while values
  outside the integer range saturate instead of invoking undefined native
  conversion.
