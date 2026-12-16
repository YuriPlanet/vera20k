---
layout: default
title: "Debris water behavior, animation damage and VXL debris"
lang: en
support:
  - extension: Kratos
    state: implemented
    optional: true
---

# Debris water behavior, animation damage and VXL debris

Kratos changes how bouncing animations landing on water behave, takes over landing-animation damage
through `Explosion_Damage`, and changes how VXL debris is produced. `[CombatDamage]`
`AllowDamageIfDebrisHitWater=` and `AllowAnimDamageTakeOverByKratos=`, `[AudioVisual]`
`AllowMakeVoxelDebrisByKratos=`, and the ART keys `WakeAnimOnWater=`,
`ExpireAnimOnWater=`, `Weapon.AllowDamage=` and `Warhead.PlayAnim=` can turn Kratos on in Auto;
`Weapon=` and `Damage.Delay=` are shared with Ares and do not select Kratos on their own.

```ini
[CombatDamage]
AllowDamageIfDebrisHitWater=yes
AllowAnimDamageTakeOverByKratos=yes

[AudioVisual]
AllowMakeVoxelDebrisByKratos=yes

[MET]
WakeAnimOnWater=WAKE
ExpireAnimOnWater=SPLASH
Weapon=MYWEAPON
Weapon.AllowDamage=no
Warhead.PlayAnim=no
```

`AllowDamageIfDebrisHitWater=` (default yes) lets an animation landing on water deal damage through
`Explosion_Damage` (by default its own `Damage=` and `Warhead=`, or the `Weapon=` path below), with
the landing animation's house as the source and without the warhead flash. With `no` the Kratos
water branch still picks the wake and splash animations below, but skips the damage takeover.
`AllowAnimDamageTakeOverByKratos=` (default yes) controls the `Explosion_Damage` takeover: the
water hook (`0x423CD5`) only calls it when both this switch and `AllowDamageIfDebrisHitWater=` are
on; the dry-landing hook (`0x423E7B`) checks this switch alone and otherwise keeps the stock
landing damage path. Turning either switch off still spawns the water wake and splash. When Phobos
is enabled, the Phobos water hook runs first (`0x423CC7` skips Kratos' `0x423CD5`), so these Kratos
water settings are inactive. Upstream, Phobos' `AnimType` water keys (`ExplodeOnWater=`,
`WakeAnim=`, `SplashAnims=`, `SplashAnims.PickRandom=`) take over there, but VERA currently ports
only the same-named `VoxelAnimType` keys and not the Phobos `AnimType`/`AnimClass` water path, so
enabling Phobos in VERA falls back to stock water behavior; this is a known residual.

`WakeAnimOnWater=` and `ExpireAnimOnWater=` are read in an `[AnimType]` ART section.
`none` or an empty value restores the stock fallback (`[General] Wake=` and the
`[CombatDamage] SplashList=` entry), and an unknown animation name plays nothing rather
than falling back. Kratos always plays the wake, including for `IsMeteor=yes`, and both
spawned animations inherit the landing animation's owner house; the splash is lifted by
3 leptons. The keys also turn Kratos on in Auto from ART alone.

Kratos' `0x469C46` hook (when Phobos is off) gives the animation selected by a warhead's
`AnimList=`/`SplashList=` its ownership: `Owner=` comes from the bullet's retained firing house,
and when the firing unit is still alive at detonation it is also stored as the animation's
`pCreater`. A landing `Explosion_Damage` passes that still-live `pCreater` as the attacker object
to the area damage or the `Weapon=` bullet (a dead `pCreater` is dropped as Kratos' `IsDead` rule
does); if the firer died but the bullet retained its firing house, the animation still keeps its
owner house.

`Explosion_Damage` reads the ART `Damage=` and `Warhead=` keys and supports Kratos'
`Weapon=`, `Weapon.AllowDamage=` and `Warhead.PlayAnim=`:

- `Weapon=` looks up an **already registered** weapon by name through `WeaponTypeClass::Find`; it
  does not allocate a weapon type. A missing weapon, `Warhead=` or `Projectile=` logs a warning
  and returns without falling back to the animation's `Warhead=` branch.
- Damage defaults to the animation's `Damage=`; `Weapon.AllowDamage=yes` uses the weapon's
  `Damage=` instead. A zero initial damage returns immediately unless `Weapon.AllowDamage=` is on.
  The weapon path detonates once with the landing animation's house as source and the still-live
  `pCreater` as the attacker object (`Bright` is the landing flash or the weapon's `Bright`) and
  does not run the animation's area-damage branch.
- Without `Weapon=`, the animation's `Warhead=` and damage run as area damage with the landing
  animation's house as source and the still-live `pCreater` as the attacker object; the warhead
  flash is off for water landings and on for dry landings.
  `Warhead.PlayAnim=yes` then selects and constructs the warhead animation through
  `SelectDamageAnimation`; that animation has no owner house.

`AllowMakeVoxelDebrisByKratos=` (default yes) makes Kratos' `PlayExpandDebirs` own VXL
debris for both dying technos (`0x702299` hook) and warhead detonations (`0x469D5C`
hook, only when the warhead has `DebrisTypes=`). The piece budget is
`RandomRanged(MinDebris, MaxDebris)` inclusive, with a negative minimum clamped to 0
and a maximum below the minimum raised to it. Entries pair `DebrisTypes[i]` with
`DebrisMaximums[i]` up to the shorter list:

- when the raw maximums sum to at most the budget, every typed piece is created first
  (a negative cap creates zero) and the remainder is `budget - raw maximum sum`, which draws
  uniformly from `[General] MetallicDebris=`, each metallic animation owned by the dying or firing
  house; a negative cap therefore increases the metallic remainder;
- when the raw maximums sum above the budget, each piece picks a type weighted by its
  `DebrisMaximums[i]` value (a nonpositive value has weight one); the first hit on an entry always
  creates one piece even when its cap is zero or negative, later hits create until the raw cap is
  reached, and an exhausted pick retries the same slot.

The techno hook resumes the game's SHP debris arm with the same budget, so a type with
`DebrisAnims=` still plays those animations. The warhead path owns the bullet debris only
when Phobos is off and `DebrisTypes=` is non-empty; otherwise the Phobos or stock arm runs.
While Phobos is on, its `0x469D1A` warhead hook skips the stock block containing Kratos'
`0x469D5C` hook, while dying technos still enter Kratos at the shared `0x702299` hook
(after Phobos' transported gate). Source:
[AnimExtHook.cpp](https://github.com/ra2diy/KratosPP/blob/v0.2.4/src/Hooks/AnimExtHook.cpp),
[AnimStatus.cpp](https://github.com/ra2diy/KratosPP/blob/v0.2.4/src/Ext/AnimType/AnimStatus.cpp),
[AnimDamageData.h](https://github.com/ra2diy/KratosPP/blob/v0.2.4/src/Ext/AnimType/AnimDamageData.h),
[ExpandAnimsManager.cpp](https://github.com/ra2diy/KratosPP/blob/v0.2.4/src/Ext/Common/ExpandAnimsManager.cpp),
[TechnoExtHook.cpp](https://github.com/ra2diy/KratosPP/blob/v0.2.4/src/Hooks/TechnoExtHook.cpp) and
[BulletExtHook.cpp](https://github.com/ra2diy/KratosPP/blob/v0.2.4/src/Hooks/BulletExtHook.cpp).

RESIDUAL: Kratos' SHP-debris owner hooks (`0x7024B0`, `0x70256C`, `0x469EB4`) are
not ported, so stock SHP debris keeps no owner house; the ported animation owner
hooks are `0x423991` (BounceAnim), `0x423E75` (ExpireAnim), `0x423F8C` (Spawns),
`0x4242E1` (TrailerAnim) and `0x469C46` (warhead-anim Owner and `pCreater`).
A malformed list whose sum of positive maximums cannot cover the budget stops
after a bounded number of retries instead of looping forever, and the metallic
spillover caused by negative caps also has a bounded limit.
