---
layout: default
title: "Phobos DestroyAnim pick"
lang: en
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# Phobos DestroyAnim pick

A destroyed Unit's `DestroyAnim=` list can be picked by facing instead of by
random draw, and the anim stores the victim owner, the dead unit as invoker and
the body/turret facings a `CreateUnit` anim inherits.

```ini
[General]
DestroyAnim.Random=        ; boolean, default yes

[SOMEVEHICLE]
DestroyAnim=               ; animation list
DestroyAnim.Random=        ; boolean, default [General] DestroyAnim.Random
```

The keys take effect only while Phobos is on; the key itself turns Phobos on for
its game, and `[General] Phobos=no` keeps the retail path.

## What each value does

`DestroyAnim.Random=yes` takes one `ScenarioClass::Random.RandomRanged(0,
count - 1)` draw for a list longer than one; a one-entry list takes none. Retail
instead always takes `Random__Next() % count`, including a one-entry list, so
this is the one place where the switch changes the RNG stream.

`DestroyAnim.Random=no` selects from the primary facing (`PrimaryFacing.Current()
.GetDir()`, the body's `DirType` byte):

- fewer than 8 entries: index 0, whatever the facing;
- 8 or more entries and an odd count: the last entry;
- 8 or more entries and an even count:
  `floor((facing / 256.0) * (count - 1))`, so the list is spread over the 256
  directions; the last entry is never selected, and facing 255 reaches at most
  index `count - 2`.

The source is `AnimTypeExt::ProcessDestroyAnims` in
`src/Ext/AnimType/Body.cpp` (Phobos develop, lines 8-73), reached from
`UnitClass_TakeDamage_Destroy` at `0x00737F6D` and
`UnitClass_Destroy_DestroyAnim` at `0x00738807`. The latter hook skips the retail
`0x0073881D` `Next() % count` pick; the hook resumes at `0x0073887E` after the
constructor's shared pointer work.

## Owner, invoker and CreateUnit facts

`SetAnimOwnerHouseKind(pAnim, killer, victimOwner, true)` gives a normal
`DestroyAnim` the victim House. An anim type with `CreateUnit=` uses its
`CreateUnit.Owner` selector instead (default `Victim`); this port also applies
`CreateUnit.RemapAnim` to the picked owner, except for a defeated House. A
`MakeInfantry=` `DestroyAnim` without `CreateUnit=` uses its
`MakeInfantryOwner` (default `Victim`) and is remappable; `CreateUnit.Owner`
wins when both are present. The
anim's invoker is the destroyed unit and its invoker House is the victim.
`FromDeathUnit` is always set. A `CreateUnit=` anim stores
`DeathUnitFacing` only with `CreateUnit.InheritFacings=yes`, and
`DeathUnitHasTurret` (plus the turret's 16-bit `DeathUnitTurretFacing`) only
with `CreateUnit.InheritTurretFacings=yes` and a unit that has a turret.

VERA20K does not yet spawn `CreateUnit=` units; the facts are stored on the
anim so the spawn chain can consume them when it lands. `CreateUnit.Owner` and
`MakeInfantryOwner` `Killer`/`Invoker` selectors currently fall back to the
victim because the shared Unit death producer does not carry the killing House.

## Where VERA20K owns it

- `rules/phobos_globals.rs` — `[General] DestroyAnim.Random`, default yes.
- `rules/object_type.rs` and `rules/native_processing/` — the per-type nullable
  read and its processed copy.
- `sim/combat/destruction_effects.rs` — the Unit `Death_Explosion` pick, owner
  and invoker writes.
- `sim/anim_class/object.rs` and `sim/anim_class/lifecycle.rs` — the stored
  death-unit facts, serialization and state hash.

## Residuals

- Only the Unit death producer uses this pick. Aircraft play no `DestroyAnim`;
  buildings keep their own `DestructionEffects` path and palette assignment.
- The per-type key is read for every TechnoType, as Phobos does, but nothing
  reads it outside the Unit death arm.
- `CreateUnit.Owner=Killer`/`Invoker` and the `CreateUnit` spawn itself remain
  separate work; the stored facing and turret facts are otherwise complete.
- The damage hook at `0x00737F6D` runs before `Destroy()`, so a type that also
  has `Explosion=` draws `DestroyAnim` before the explosion in Phobos. VERA's
  single Unit death producer draws `Explosion=` first; types with both keys and
  a multi-entry random `DestroyAnim` can therefore pick a different anim and
  consume the stream in a different order.
- The shipped `DestroyAnim` list parse and the stock random stream are unchanged
  while Phobos is off.
