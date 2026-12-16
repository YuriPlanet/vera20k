---
layout: default
title: "Warhead trigger conditions"
lang: en
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# Warhead trigger conditions

These five `[Warhead]` keys limit which targets a Phobos warhead detonates on,
which targets its direct damage may hurt, and whether its Phobos-introduced
effects require a non-zero armor `Verses`. They are read in every build and
switch on through the Phobos switch; with retail data the defaults leave stock
play unchanged.

```ini
[YOURWARHEAD]                  ; a [Warheads] entry
AffectsBelowPercent=1.0        ; float or percent, default 1.0
AffectsAbovePercent=0.0        ; float or percent, default 0.0
AffectsVeterancy=all           ; list of none|rookie|veteran|elite|all, default all
AffectsNeutral=yes             ; boolean, default yes
EffectsRequireVerses=yes       ; boolean, default yes
```

The real key names are `AffectsBelowPercent` and `AffectsAbovePercent` (with
the plural `Affects`). Phobos only accepts the old singular `Affect...`
spelling for `Crit.AffectBelowPercent`/`Crit.AffectAbovePercent`; the warhead
keys have no legacy alias.

## Keys and target rules

| Key | Default | Effect |
| --- | --- | --- |
| `AffectsBelowPercent` | `1.0` | Target health must be at most this fraction of its type's `Strength` (`<=`) |
| `AffectsAbovePercent` | `0.0` | Target health must be greater than this fraction (`>` for positive health; `>=` at non-positive health) |
| `AffectsVeterancy` | `all` | Comma-separated ranks (`none`, `rookie`, `veteran`, `elite`, `all`); only listed ranks match |
| `AffectsNeutral` | `yes` | `no` refuses a target whose house is neutral (`MultiplayPassive=` / `HouseClass::IsNeutral`) |
| `EffectsRequireVerses` | `yes` | `yes` requires non-zero `Verses` against the target's armor before Phobos effects apply; `no` bypasses that check |

`AffectsBelowPercent` and `AffectsAbovePercent` accept decimal fractions or
percentages (`0.5` and `50%` are equivalent), parsed with Phobos' double
reader. Both conditions must hold; a warhead whose above bound exceeds its
below bound never matches (Phobos only logs a developer warning). `HealthCheck`
is derived as `AffectsAbovePercent > 0.0 || AffectsBelowPercent < 1.0`.

The health ratio is `Health / Strength` of the target TechnoType (infantry,
vehicles, aircraft and buildings). At positive health the comparison is
`health > above && health <= below`; at zero or negative health it is
`health >= above && health <= below`, except that zero/non-positive health
with zero `Strength` passes unconditionally. A positive health over zero
`Strength` acts as the native infinity and fails the upper bound.

`AffectsVeterancy` uses Phobos' `AffectedVeterancy` bitmask. Tokens are
case-insensitive and may be combined (`veteran,elite`); spaces and tabs around
tokens are ignored. One unknown token makes the whole read fail and keeps the
value already there (the default is `all`). `all` matches every target;
otherwise elite and veteran match their bits and rookie (including buildings
and types without a separate rank) matches the `rookie` bit, so `none` matches
no target.

With `AffectsNeutral=no`, a neutral target is rejected before the ally/enemy
tests. Non-neutral houses are unaffected by this key. The neutral check is
part of both Phobos' `WarheadTypeExt::CanTargetHouse` (`src/Ext/WarheadType/Body.cpp`)
and the direct-damage gate, and it still applies to damage calls that set
`IgnoreDefenses`.

`EffectsRequireVerses` gates Phobos' per-target effects (`DetonateOnOneUnit`:
critical hits, AttachEffects, shield modifiers and other Phobos warhead
effects). With `yes`, the target must also pass `AffectsAir`/`AffectsGround`
and `GetWarheadVersusArmor(...) != 0.0`; the latter uses the active
non-penetrated shield's armor type when the target has one. With `no`, those
checks are skipped and Phobos effects still run. It does not control vanilla
damage, vanilla `AnimList`, or non-`DetonateOnOneUnit` paths such as
radiation. Verify the default against Phobos' constructor
(`WarheadTypeExt` in `src/Ext/WarheadType/Body.h`): `EffectsRequireVerses`
initializes to `true`, even though the Phobos documentation example shows
`false`.

## Phobos hooks and VERA20K ownership

- **Bullet gate:** `BulletClass_Logics_NewChecks @ 0x4690D4`
  (`src/Ext/Bullet/Hooks.DetonateLogics.cpp`), controlled by the bullet's
  `Shrapnel.ObeyWarheadTriggerConditions` (which overrides the `[CombatDamage]`
  global, default `yes`). A failing Techno target skips the shake draws and
  warhead body and goes to the impact extras at `0x469AA4`. VERA20K applies
  this in `sim::combat::world_receiver::warhead_trigger_skips`.
- **Per-target Phobos pass:** `WarheadTypeExt::Detonate` and
  `DetonateOnOneUnit` (`src/Ext/WarheadType/Detonate.cpp`) call
  `CanTargetHouse` and `CanAffectTarget` for every affected target, not only
  special impacts. VERA20K applies `shield::can_target_house`,
  `warhead_triggers_allow` and `crit::can_affect_target` in
  `crit::can_detonate_on` for ordinary `CellSpread` targets as well.
- **Direct ReceiveDamage gate:** Phobos `TechnoClass_ReceiveDamage_Shield`
  at `0x701900` (`src/Ext/Techno/Hooks.ReceiveDamage.cpp`). Before the shield
  stage, damage multipliers and Phobos effects, it checks
  `IsHealthInThreshold`, `IsVeterancyInThreshold`, `AffectsNeutral` and the
  invoker condition; on failure it sets `damage = 0` and returns from the
  hook, so the native body continues with zero. VERA20K performs the same
  gate in `world_receiver::commit_entity`; a refused call skips the Phobos
  shield and armor-multiplier stages. On the ordinary defended path native's
  low-damage floor turns the zero into one point; on an `IgnoreDefenses` call
  the floor is skipped and the refused call deals zero.

## Limitations

- `ApplyPerTargetEffectsOnDetonate=no` remains a VERA20K residual: Phobos
  would run the per-target pass from `ReceiveDamage`, while VERA20K runs it
  from detonation for the same targets with the same per-target dice.
- The Phobos `WarheadTypeExt::CanKill` path that also reads the house filters
  is not ported on this branch.
- `Shrapnel.ObeyWarheadTriggerConditions` is documented with
  [airburst, splits and shrapnel](phobos-airburst-splits.md); its trigger
  checks use health, veterancy, neutral and invoker only, not
  `EffectsRequireVerses` (which is checked by `CanAffectTarget` for
  `DetonateOnOneUnit`).

See also [Warhead animations](phobos-warhead-animation.md) and
[Shields](phobos-shields.md).