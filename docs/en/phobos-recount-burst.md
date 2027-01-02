# Recount burst

`RecountBurst=` lets a firer that lost its target or switched weapons recount a
retained burst index and optionally re-arm the shot.

```ini
[General]
RecountBurst=no

[TankType]
RecountBurst=yes
```

| Key | Scope | Default |
|---|---|---|
| `RecountBurst=` | `[General]`, `[TechnoType]` | `no` (global); type `Nullable<bool>` inherits |

Phobos reads the global in `Ext/Rules/Body.cpp:382` (`Ext/Rules/Body.h:803`)
and the type key in `Ext/TechnoType/Body.cpp:1031`. The type key overrides the
global.

## Behavior

- `TechnoExt::UpdateRecountBurst` (`Ext/Techno/Body.Update.cpp:544-566`, called
  from `OnEarlyUpdate` at `:22`): enabled, no current target, a non-zero
  retained burst index with a recorded last weapon of `Burst != 0`, and
  `LastFireBulletFrame + max(ROF, 30)` elapsed: the index resets. The remaining
  ROF is `trunc(index / burst * ROF * ROFMultiplier) - max(ROF, 30)`; when
  positive it writes `ChargeTurretDelay = rof` and starts the rearm timer for
  it.
- `TechnoClass_FireAt_UpdateWeaponType` (`Ext/Techno/Hooks.Firing.cpp:609-633`,
  hook `0x6FDD7D`): before FireAt's InLimbo refusal, if `RecountBurst` is on
  and the fired weapon section differs from the stored last weapon while the
  retained index is non-zero, the index is recounted against the previous
  weapon. A positive remaining
  `trunc(index / burst * ROF * ROFMultiplier) - (frame - lastFireFrame)` re-arms
  the shot and returns without firing; otherwise the index resets. The current
  weapon section is stored on every call.

## Where VERA20K owns it

- `rules::object_type::ObjectType::phobos_recount_burst`,
  `rules::phobos_globals::PhobosGlobals::recount_burst`.
- `sim::combat::burst::update_phobos_recount_burst`, invoked from
  `world::techno_ai::common_body::techno_common_post`.
- `sim::combat::world_fire::emit_admitted_fire_with_launch` applies the
  weapon-change branch before `emission_stages::pre_launch_hooks`.
- `Seldom::phobos_last_weapon_type` stores the last weapon section.
- Digest part `phobos-recount-burst-v1` names `RecountBurst` and folds the
  global and per-type values.

## Compatibility notes

- A positive countdown writes `ChargeTurretDelay = rof` and starts the rearm
  timer, matching both Phobos hook sites; it leaves `ChargeTurretTimer` and the
  cloak-during-rearm latch untouched.
- The weapon-change branch stores the weapon even when `RecountBurst` is off,
  as the hook does.
