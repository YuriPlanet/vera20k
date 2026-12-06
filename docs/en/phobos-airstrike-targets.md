---
layout: default
title: "Optional Phobos airstrike target eligibility"
lang: en
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# Optional Phobos airstrike target eligibility

This feature is in every build. A game plays it when its rules, mode or map
hold `AllowAirstrike=` or `AirstrikeTargets=`, or when `[General] Phobos=yes`
turns Phobos on; with Phobos off the original target rules stay. It chooses
which types an `Airstrike=` warhead may designate, independently of `CanC4=`,
and lets the aircraft follow a non-building target instead of the cell it
stood on.

```ini
[SOMETECHNO]                  ; a TechnoType
AllowAirstrike=               ; boolean, unset keeps the vanilla rule

[SOMEWARHEAD]                 ; a WarheadType
AirstrikeTargets=buildings    ; none|infantry|units|buildings|all
```

Both keys are Phobos inputs: reading either one turns Phobos on for that game.
`[General] Phobos=no` keeps this feature off and preserves the vanilla rules,
even though the parsed values remain in the rules. The launch setting is the
outer answer, and a save or replay carries the decision with the rules.

`AirstrikeTargets` is a comma list, read case-insensitively and trimmed. An
unknown token leaves the whole key at its default, `buildings`. `aircraft` is
accepted by Phobos' shared reader but selects no separate techno kind; use
`units` to include aircraft. `land` and `water` alone admit every Techno,
matching Phobos' fall-through for lists without a content bit. `empty` is
Phobos' `NoContent` bit and alone admits no Techno. A list containing a content
bit (`infantry`, `units`, `buildings`, `aircraft` or `empty`) tests only those
bits, so `land,infantry` admits infantry and nothing else.

`AllowAirstrike` unset keeps the vanilla rule at each site: a building follows
`CanC4`, every other kind is a valid target. The cursor keeps its
`InvisibleInGame` refusal for buildings. A 1x1 building with `UndeploysInto=`
is Phobos' `IsStrange` building and reads the `units` bit instead of
`buildings`.

The weapon-choice arm applies one more vanilla default: a building that is
both a resource destination and a resource gatherer is refused unless
`AllowAirstrike` says otherwise. The cursor does not apply that clause, as in
Phobos.

## Native sites

- `TechnoClass::What_Weapon_Should_I_Use` arm I at `0x006F3477` returns the
  secondary only for a C4-able building that is not both a resource
  destination and a resource gatherer. Phobos
  `TechnoClass_WhatWeaponShouldIUse_Airstrike` (`0x006F348F`) returns the
  primary unless the target kind is in `AirstrikeTargets` and the target type
  permits the strike.
- `TechnoClass::What_Action` `0x0051EAE0` tests the hovered building's
  `CanC4`. Phobos `TechnoClass_WhatAction_AllowAirstrike` reads
  `AllowAirstrike` for every kind.
- `TechnoClass::CanFire` refuses a shot at a kind the warhead excludes or a
  type that refuses the strike
  (`src/Ext/Techno/Hooks.Firing.cpp`), whatever the weapon slot.
- `AirstrikeClass::Fire @ 0x0041D97B` continues into the code that converts
  the target to its cell only for a building
  (`src/Ext/Techno/Hooks.Airstrike.cpp`). Every other target stays the object,
  so the sortie's aircraft chase a moving unit.
- `AirstrikeClass_Fire_SetAirstrike` also marks the target with
  `AirstrikeTargetingMe` and starts its `100000`-frame timer. The marker is one
  pointer per Techno: a later `Fire` overwrites it, `ResetTarget` clears the old
  target before marking the new one, `Stop_ResetForTarget` restores the last
  other manager that still targets it, and `PointerGotInvalid` clears it.
  Phobos' `TechnoClass_DrawShape_GetTintColor` gives every marked Techno its
  strike owner's `TintColorAirstrike`; only a building enters the native
  `UpdateAirstrikeTint` phase stepper.
- `TechnoClass::DrawAirstrikeFlare` draws its line only when the manager's
  target is a building. Phobos `DEFINE_JUMP(LJMP, 0x6D481D, 0x6D482D)`
  ("Allow airstrike flare draw to foot") skips that gate, so the line reaches
  a foot target as well.

## Where VERA20K owns it

- `rules/airstrike_targets.rs` — the bit set, its name list and the
  building/aircraft mappings.
- `rules/warhead_type.rs` — the `AirstrikeTargets=` read.
- `rules/object_type.rs` — the `AllowAirstrike=` read and its two resolution
  helpers (cursor and weapon choice).
- `sim/combat/combat_weapon.rs` — arm I of the weapon choice.
- `sim/combat/fire_error.rs` — the `CanFire` gate.
- `sim/world/airstrike_aircraft.rs` — the object-versus-cell target.
- `sim/airstrike.rs` — the serialized single `AirstrikeTargetingMe` owner and
  its Fire, ResetTarget, Stop and PointerGotInvalid updates, plus the
  designation line's building gate and target-expiry clearing.
- `app/presentation/frame.rs` — reads the stored marker directly for every
  target; it does not derive a marker from manager targets.
- `app/presentation/lighting.rs` — the target's airstrike colour word.
- `app/input/context_order/infantry.rs` — the cursor answer.

The strike itself already addressed a target id; only the aircraft's own
attack target had to stop being a cell, the designation line had to stop
requiring a building, and a marked non-building target had to keep receiving
the owner's colour word without entering the building-only tint stepper. The
marker is saved with the Techno, so a load keeps the same single owner,
including an owner that overwrote an earlier manager's marker.
