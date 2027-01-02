# No rearm and no reload holds

`NoRearm.*` and `NoReload.*` hold a running rearm or ammo-reload timer while
a techno is EMP'd, deactivated, or held by a Temporal weapon.

| Key | Scope | Default |
|---|---|---|
| `NoRearm.UnderEMP=` | `[General]`, `[TechnoType]` | `no` |
| `NoRearm.Temporal=` | `[General]`, `[TechnoType]` | `no` |
| `NoReload.UnderEMP=` | `[General]`, `[TechnoType]` | `no` |
| `NoReload.Temporal=` | `[General]`, `[TechnoType]` | `no` |

Type keys are `Nullable<bool>` and fall back to the matching `[General]`
value (`Ext/TechnoType/Body.cpp:1054-1057`, `Ext/Rules/Body.cpp:383-386`).

```ini
[General]
NoRearm.UnderEMP=yes
NoReload.UnderEMP=yes

[TankType]
NoRearm.Temporal=yes
```

## Behavior

- `TechnoExt::UpdateRearmInEMPState` (`Ext/Techno/Body.Update.cpp:866-880`,
  called from `OnEarlyUpdate` at `:23`) holds the rearm timer when
  `NoRearm.UnderEMP` resolves true and the ammo-reload timer when
  `NoReload.UnderEMP` resolves true, while the techno is under EMP or
  deactivated. Each visit that holds calls `StartTime++` on an in-progress
  timer (`InProgress`: started with time left at that frame; a ticking expired
  timer is not held).
- `TechnoExt::UpdateRearmInTemporal` (`:882-895`, through
  `TemporalClass_AI @ 0x71A88D`) does the same with the `*.Temporal` keys for a
  Temporal weapon's target while its warp still has time left.

## Where VERA20K owns it

- `rules::object_type::ObjectType::{phobos_no_rearm_under_emp, phobos_no_rearm_temporal, phobos_no_reload_under_emp, phobos_no_reload_temporal}`.
- `rules::phobos_globals::PhobosGlobals::{no_rearm_under_emp, no_rearm_temporal, no_reload_under_emp, no_reload_temporal}`.
- `sim::phobos_no_rearm` implements both `Simulation` entry points over
  `RearmTimer::delay_one_frame` and `GameEntity::delay_ammo_reload_one_frame`.
- `sim::temporal::temporal_update_head` calls the Temporal arm before its
  `remaining > 0` return; `sim::world::techno_ai::common_body::techno_common_post`
  calls the EMP arm after discovery and before the Ares EMP recovery tick.
- Digest part `phobos-no-rearm-v1` names all four keys and folds the globals
  and per-type overrides when Phobos plays.
- Tests live in `sim::combat::no_rearm_tests`.

## Compatibility notes

- Both holds match Phobos' `StartTime++` anchor bump only for in-progress
  (started and unexpired) timers. The stock timer remains a plain countdown;
  no separate pause state is introduced.
- The Temporal hold runs only on the surviving-warp path; when the warp
  finishes or releases early, the target is erased or releases its timers as
  before.
