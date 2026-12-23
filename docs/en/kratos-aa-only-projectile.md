---
layout: default
title: "Anti-air-only projectile"
lang: en
support:
  - extension: Kratos
    state: implemented
    optional: true
---

# Anti-air-only projectile

`AAOnly=yes` on a `[ProjectileType]` section (the bullet) refuses every shot at a target that
is not in the air:

```ini
[MissileAA]
AA=yes
AAOnly=yes
```

Kratos runs the check at its `TechnoClass_CanFire` hook (`0x6FC339`, whose refusal returns
`0x6FCB7E` = ILLEGAL): the shot stops when the target is not in the air, the firer's
`LandTargeting` is not `1` (`Land_Not_OK`, which the original refuses on land) and the
projectile has `AA=yes`. Without `AA=yes` the key does nothing, as in Kratos
([source](https://github.com/ra2diy/KratosPP/blob/v0.2.4/src/Ext/TechnoType/Status/CanFireCheck.cpp)).

VERA reads the key into `ProjectileType::aa_only` and answers it in `sim::combat::fire_error`,
beside the Phobos and Ares arms of the same hook. It is one flag on a type the original already
has, so it lives in that type's reader instead of a module of its own.
