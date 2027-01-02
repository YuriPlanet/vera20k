# Reload speed on promotion

`VeteranReload=` and `VeteranEmptyReload=` are `Nullable<double>` multipliers
that scale a promoted object's `StartReloading` duration when its rank holds
the Phobos `RELOAD` / `EMPTY_RELOAD` additional ability.

| Key | Scope | Default |
|---|---|---|
| `VeteranReload=` | `[General]`, `[TechnoType]` | `1.0` (global); type inherits global |
| `VeteranEmptyReload=` | `[General]`, `[TechnoType]` | unset, falls back to `VeteranReload` |

```ini
[General]
VeteranReload=0.8

[TankType]
VeteranAbilities=RELOAD
EliteAbilities=EMPTY_RELOAD
VeteranReload=0.5
VeteranEmptyReload=1.25
```

Phobos reads the type keys at `Ext/TechnoType/Body.cpp:1062-1063`
(`Body.h:293-294`, constructor `Body.h:725-726`) and the globals at
`Ext/Rules/Body.cpp:388-389` (`Body.h:808-809`). At the two duration hand-offs
in `StartReloading`, `0x6FB0CF` (empty clip) and `0x6FB14C` (ordinary),
`ScaleReloadDurationForVeterancy` (`Ext/Techno/Hooks.Firing.cpp:1180-1220`)
leaves non-positive durations and rookies/ranks without the matching ability
unchanged; otherwise the duration becomes
`max(1, SafeMultiply(duration, multiplier))` with the product clamped to `i32`.
The empty-clip arm resolves type `VeteranEmptyReload` → global
`VeteranEmptyReload` → `VeteranReload`; the ordinary arm resolves type
`VeteranReload` → global `VeteranReload`. With Phobos off both keys are inert.

## Where VERA20K owns it

- `rules::phobos_globals::PhobosGlobals::{veteran_reload, veteran_empty_reload}`.
- `rules::object_type::ObjectType::{phobos_veteran_reload, phobos_veteran_empty_reload}`.
- `sim::game_entity_state`: `GameEntity::start_reloading_ammo_with_rules` and
  `scale_reload_for_veterancy`; `transport_reloaders::start_reloading_ammo_with_shared`
  uses the rules-aware entry point.
- Digest part `phobos-veteran-reload-v1` covers both keys when Phobos plays and
  a value differs from its default.
