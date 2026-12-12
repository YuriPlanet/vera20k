---
layout: default
title: "Projectile gravity"
lang: en
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# Optional Phobos projectile gravity

Every VERA20K build carries this extension. It plays when the game is a Phobos
game (`RuleSet::phobos()`): `[General] Phobos=yes` turns it on, and so does any
Phobos key — including `Gravity=` itself.

```ini
[SOMEPROJECTILE]              ; a [Projectiles] entry
Gravity=12                    ; double; unset uses [AudioVisual] Gravity= (retail 6)
```

`Gravity=` is a Phobos `Nullable<double>`. A decimal value is read through
Phobos' binary32 cast and kept as its exact binary64; `<default>`, `none` and
`<none>` clear it; an absent, empty or invalid key leaves it unset. An unset
value keeps the stock integer `[AudioVisual] Gravity=` (retail 6; the
`RulesClass` constructor's default is 3). For a `Floater=yes` projectile,
`GetAdjustedGravity` halves whichever value applies; the flight step then
discards that result and halves the Rules value instead (below).

## Native sites

Retail loads the integer `[AudioVisual] Gravity=` (`Rules+0x16B8`) wherever a
ballistic projectile needs it, and `0x0048ACF0` returns half of it for a
Floater. Phobos' `ApplyGravity` hooks load the adjusted value instead:

| Hook | Site | VERA20K |
| --- | --- | --- |
| `BulletClass_AI_ApplyGravity` | `0x004671B9`, the flight step | `sim/projectile.rs` |
| `TechnoClass_Targeting_ApplyGravity` | `0x006F7481`, InRange's arcing reach | `sim/combat/in_range.rs` |
| `TechnoClass_FireAt_ApplyGravity` | `0x006FECB2`, the launch | `sim/combat/world_fire.rs`, `sim/projectile/launch.rs` |
| `WeaponTypeClass_SetSpeed_ApplyGravity` | `0x00772A0A`, the rules-time `Speed` | `rules/native_processing/pass_families.rs` |
| `WeaponTypeClass_GetSpeed_ApplyGravity` | `0x00773087`, the fire-time speed | `sim/projectile/launch.rs` |
| `BuildingClass_Mission_Missile_ApplyGravity` | `0x0044D074`, `0x0044D264`, `0x0044D2AE`, the EMP cannon's speed and pitch | `sim/world/techno_ai/building_missile.rs` |

The flight-step hook replaces only the load at `0x004671B9`: a Floater shell
still discards that value at `0x004671C3` and calls `0x0048ACF0`, so in flight a
Floater falls at half the Rules gravity whatever its `Gravity=` says. The other
hooks replace the whole Floater selection and use half the type value.

Shrapnel children carry their own projectile's value, and the airburst/splits
paths pass it through their spawned projectiles. An EMP cannon (`EMPulseCannon=yes`)
uses weapon 0's projectile value for both its launch speed and its arc pitch; a
building without weapon 0 or a projectile keeps the Rules value.

Source: `src/Ext/BulletType/Body.cpp` and `src/Ext/Bullet/Hooks.cpp` (by
secsome), with the WeaponType hooks in `src/Ext/WeaponType/Hooks.cpp` and the
Mission_Missile hook also in `src/Ext/Bullet/Hooks.cpp`.

## Configuration identity

`Gravity=` is part of the multiplayer rules identity even while Phobos is off:
the authored binary64 bits are hashed, so two peers with different values are
refused with the rules part that differs.

## Residuals

- `TechnoClass_FireAngle_6FDA00_ApplyGravity` (`0x006FDAA6`): the base virtual
  `TechnoClass` `+0x2C8` (`0x006FDA00`) computes a barrel-elevation angle for a
  building's `FireAngle`; VERA20K does not run that presentation path, so the
  ordinary building barrel elevation is not modeled. The EMP cannon's own
  barrel pitch is handled separately. It does not feed the projectile: the
  shot's own pitch and speed come from `FireAt` (`0x006FECB2`) and already use the
  type gravity. Units' barrels are likewise presentation-only and out of this
  feature's simulation chain.
- A `Gravity=` that the binary32 cast makes infinite (such as `1e39`) stays in
  the configuration hash. VERA20K clamps it to `i32::MAX` (`2147483647`,
  binary64 `0x41df_ffff_ffc0_0000`, halved for a Floater) in every simulation
  path, rather than treating it as unset. Phobos would carry the infinity
  through its x87 arithmetic; the finite x87 subset cannot store it, so the
  clamp keeps the authored extreme finite and deterministic instead of
  producing a non-finite projectile state. This is a deliberate numeric policy,
  not a missing reader.
