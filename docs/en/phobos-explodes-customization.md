---
layout: default
title: "Custom explosion behaviour"
lang: en
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# Custom explosion behaviour

This Phobos feature is in every build and switches on with the Phobos switch.
It decides whether an exploding object kills its passengers, and whether a
building that is being built or sold still explodes when it is destroyed.

```ini
[General]
Explodes.KillPassengers=true      ; boolean, default true
Explodes.DuringBuildup=true       ; boolean, default true

[SOMETECHNO]                      ; TechnoType
Explodes.KillPassengers=          ; defaults to [General]

[SOMEBUILDING]                    ; BuildingType
Explodes.DuringBuildup=           ; defaults to [General]
```

`Explodes.KillPassengers=false` keeps the passengers alive when an
`Explodes=yes` object is destroyed: the inlined KillPassengers loop in its death
arm is skipped, and the type's death weapon still fires. A transport that can
release passengers follows the ordinary dying-unit escape path instead, so the
passengers leave the wreck subject to the usual cell and Unlimbo checks. The
key does not change `Explodes=no` types, crashes or any other caller of
KillPassengers.

`Explodes.DuringBuildup=false` applies to a building whose current mission is
`Construction` or `Selling`. The death arm treats that building as
`Explodes=no`: it skips KillPassengers and `Fire_Death_Weapon`. The test is the
building's current mission at the killing hit, not its `Buildup` animation
state. A building that has finished building and is not being sold keeps the
normal `Explodes=` behaviour.

Both keys inherit from `[General]`, whose defaults are true; a type's own value
overrides the global one. With the Phobos switch off neither getter reads the
keys and the stock death runs unchanged.

With Phobos on, a death weapon also detonates where its owner is
(`0x0070D77F`): the animation is chosen for the land there, so an aircraft that
crashes into water uses the warhead's `SplashList=`, and shrapnel starts from
that place. The original never moves the death weapon's bullet from the map's
origin and reads the land and the shrapnel's start there.

A destroyed building with a `TargetCoordOffset=` (the three Shipyards in the
retail rules) blows up at that point, where shots at it also hit, instead of at
its centre. Ships there take the damage.

## Native sites

Phobos `TechnoClass_ReceiveDamage_Explodes` at `0x702603`
(`src/Ext/Techno/Hooks.ReceiveDamage.cpp`) redirects to
`SkipKillingPassengers` `0x702669` for the passenger key and to
`SkipExploding` `0x702672` for a building being built or sold. The second jump
also skips `Fire_Death_Weapon`. Debris is emitted before `0x702603`, and
`BuildingClass::DestructionEffects` reads `Explodes=` separately, so both stay
as Phobos leaves them.

The type values are `TechnoTypeExt::Explodes_KillPassengers` and
`BuildingTypeExt::Explodes_DuringBuildup` (`Nullable<bool>`, read in
`src/Ext/TechnoType/Body.cpp` and `src/Ext/BuildingType/Body.cpp`). The globals
are `RulesExt::Explodes_KillPassengers` and
`RulesExt::Explodes_DuringBuildup`, read in `src/Ext/Rules/Body.cpp` and
initialized to true in `src/Ext/Rules/Body.h`.

With Phobos on, a unit that is already lost is not destroyed again while it
falls or sinks (`0x005F53AA`, `0x004D7431`). In the original every further hit
on a falling wreck or a sinking ship runs its death again, with the explosion,
debris, sounds and death weapon.

## Where VERA20K owns it

- `rules/ruleset/general.rs` — the two `[General]` fields, default true.
- `rules/object_type.rs`, `rules/object_type/reader.rs` — the per-type nullable
  values.
- `rules/object_type/queries.rs` — the effective value: the type's value, else
  the global, and true while Phobos is off.
- `sim/combat/death_plan.rs` — the `Construction`/`Selling` gate on the death
  arm's `Explodes` bit.
- `sim/combat/receiver_death.rs` — the KillPassengers gate, before the death
  weapon.
- `rules/ruleset/config_hash.rs` — the global and per-type values enter the
  multiplayer rules digest while Phobos plays and a value differs from the
  default.

## Compatibility notes

- `Explodes.KillPassengers` gates only the death arm's inlined passenger loop
  (`0x00702603..0x00702667`). `ObjectClass::UnInit`, a crash and a unit too high
  for its passengers keep their own KillPassengers callers.
- `Explodes.DuringBuildup` gates the same death arm; the debris above it and the
  building's own destruction anims and death fuse remain, as they do in Phobos.
- Passengers released by a non-exploding transport still obey the ordinary
  `Can_Enter_Cell` and Unlimbo checks; a refused escape kills them.
