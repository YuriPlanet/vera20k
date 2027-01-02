# Driver-killed passenger handling (`DriverKilled.*`)

Phobos lets a vehicle choose whether its remaining passengers stay aboard
when the driver is killed by a passive owner change, and whether departing
passengers are destroyed instead of ejected.

```ini
[CombatDamage]
DriverKilled.KeptPassengers=false      ; Valueable<bool>
DriverKilled.KillPassengers=false      ; Valueable<bool>

[SOMETECHNO]
DriverKilled.KeptPassengers=           ; Nullable<bool>, falls back to [CombatDamage]
DriverKilled.KillPassengers=           ; Nullable<bool>, falls back to [CombatDamage]
```

## Behavior

- `TechnoExt::ApplyKillDriver` (`Ext/Techno/Body.cpp:930-1017`, the
  `100458F3..10045953` driver-change body) reads both keys after the operator
  removal (`_ANY_` removes the head; `Operator.Types=` removes the first match).
- If the new owner is a passive house (`MultiplayPassive=yes`) and
  `KeptPassengers.Get(global)` is true, the passenger pass is skipped and every
  remaining passenger stays aboard.
- Otherwise every remaining passenger departs through `depart_cargo_head`.
  With `KillPassengers.Get(global)` true, each departure is a registered
  destruction (`record_kill_and_uninit`) with no `EjectRandomly` placement
  attempt or draw; otherwise the stock ejection attempt runs.
- Type keys are `Nullable<bool>` and fall back to the matching `[CombatDamage]`
  global, both default `no`.

## Where VERA20K owns it

- `rules::phobos_driver_killed::PhobosDriverKilled` and
  `ObjectType::phobos_driver_killed` hold the per-type keys;
  `rules::phobos_globals::PhobosGlobals::{driver_killed_kept_passengers,
  driver_killed_kill_passengers}` hold the globals.
- `sim::vehicle_theft::driver_kill::Simulation::ares_replace_driver` applies
  both effective values after operator removal, gated on `rules.phobos()`.
- Digest part `phobos-driver-killed-v1` names both keys and folds the global
  and per-type values when Phobos plays and a value differs from its default.
- Regression tests live in `sim::vehicle_theft::driver_kill::tests`.

## Ares driver-change path

- **Ares driver-change chain.** Phobos installs `ApplyKillDriver` only while it
  replaces the Ares 3.0/3.0p1 `KillDriver` address
  (`Misc/Hooks.Ares.cpp:486-487,622-623`); native Phobos without that Ares
  chain does not reach the passenger pass either. VERA20K mirrors this by
  applying the keys inside `ares_replace_driver`, the Ares driver-change path.
  A driver change with `[Phobos] Phobos=no` ignores the keys; with Phobos on
  and no driver change they stay dormant.
