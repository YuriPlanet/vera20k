---
layout: default
title: "Transport passengers, open-topped fire and shared ammo"
lang: en
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# Transport passengers, open-topped fire and shared ammo

Every VERA20K build contains this group of Phobos transport/passenger features. A game's rules, mode or map turns the Phobos switch on with any of these keys (unless `[General] Phobos=no` is written explicitly) or with `[General] Phobos=yes`; an explicit `[General] Phobos=no` keeps transports, passenger ownership and ammo in their original behaviour even when these keys exist, and with stock data the switch stays off.

These keys belong to Phobos' `TechnoTypeExt` and `RulesExt` (`Ext/TechnoType/Body.cpp`, `Ext/Rules/Body.cpp`). VERA reads the type keys for every TechnoType in `src/rules/object_type.rs` and the global keys in `src/rules/phobos_globals.rs`; the `phobos-transport-passengers-v1` block in `src/rules/ruleset/config_hash.rs` controls whether they enter the multiplayer rules digest.

## Automatic passenger deletion

`PassengerDeletion.*` is already fully implemented by the digital-display/AutoDeath chain: `Rate`, `Rate.SizeMultiply`, `UseCostAsRate`, `CostMultiplier`, `CostRateCap`, `AllowedHouses`, `DontScore`, `Soylent`, `SoylentMultiplier`, `SoylentAllowedHouses`, `DisplaySoylent`, `DisplaySoylentToHouses`, `DisplaySoylentOffset`, `ReportSound`, `Anim` and `UnderEMP`, and follows the Phobos switch. See [Digital display](phobos-digital-display.md) for the key list, timer and deletion order.

## Open-topped fire

An `OpenTopped=yes` transport lets its passengers fire outward with their own weapons. The global keys live in `[General]`; type keys live on the transport or passenger `[TechnoType]`. An unset type key falls back to the global value.

```ini
[General]
OpenTopped.IgnoreRangefinding=no
OpenTopped.AllowFiringIfDeactivated=yes
OpenTopped.AllowFiringIfAttackedByLocomotor=yes
OpenTopped.ShareTransportTarget=yes
OpenTopped.DecloakToFire=no
OpenTopped.FireWhileMoving=yes
OpenTopped.FireWhileMoving.BasedOnDestination=no
OpenTransport.FireWhileMoving=yes

[TransportType]
OpenTopped.RangeBonus=                 ; integer; unset uses [CombatDamage] OpenToppedRangeBonus
OpenTopped.DamageMultiplier=           ; float; unset uses [CombatDamage] OpenToppedDamageMultiplier
OpenTopped.WarpDistance=               ; integer; unset uses [CombatDamage] OpenToppedWarpDistance
OpenTopped.IgnoreRangefinding=         ; boolean; unset uses [General]
OpenTopped.AllowFiringIfDeactivated=   ; boolean; unset uses [General]
OpenTopped.AllowFiringIfAttackedByLocomotor= ; boolean; unset uses [General]
OpenTopped.ShareTransportTarget=       ; boolean; unset uses [General]
OpenTopped.DecloakToFire=              ; boolean; unset uses [General]
OpenTopped.FireWhileMoving=            ; boolean; unset uses [General]
OpenTopped.FireWhileMoving.BasedOnDestination= ; boolean; unset uses [General]

[PassengerType]
OpenTransport.RangeBonus=              ; integer; unset uses [CombatDamage] OpenTransport.RangeBonus
OpenTransport.DamageMultiplier=        ; float; unset uses [CombatDamage] OpenTransport.DamageMultiplier
OpenTransport.FireWhileMoving=         ; boolean; unset uses [General]

[CombatDamage]
OpenTransport.RangeBonus=0
OpenTransport.DamageMultiplier=1.0
```

- A passenger weapon's range adds the transport's `OpenTopped.RangeBonus` and the passenger's `OpenTransport.RangeBonus`. Each field first falls back to its own global value, then both bonuses are added in leptons. `GetCurrentFirepowerMultiplier` and the actual `FireAt` damage stages apply the transport and passenger damage multipliers separately with their global defaults; `GetCurrentFirepowerMultiplier` applies those two factors only while the passenger still has a live `Transporter`, while `FireAt`'s damage build checks only `InOpenToppedTransport` and multiplies their f32 product. These type overrides take effect only with Phobos on, and `[General] Phobos=no` keeps the stock global multiplier.
- `OpenTopped.IgnoreRangefinding=yes` makes the transport and AI rangefind with the transport's own weapon range instead of the passenger's; the global key supplies the default. With Phobos on, `GetWeaponRange` (`0x7012C0`, hook `0x7012C2`) selects each passenger's weapon against the transport's target (`OpenTransportWeapon` or `SelectWeapon`) and lets only `FireInTransport=yes` passenger weapons lower the transport range; with Phobos off the stock current-weapon range remains.
- The Chronosphere warp weapon's maximum reach uses the transport's `OpenTopped.WarpDistance` with Phobos on, falling back to `[CombatDamage] OpenToppedWarpDistance` when unset; with Phobos off it always uses the global value.
- While the transport is offline/deactivated (`is_offline()`, e.g. Robot Tank low-power `Deactivation`, not EMP or `Paralyzed`), passengers may still fire by default; `OpenTopped.AllowFiringIfDeactivated=no` makes those shots return `Illegal`. A transport affected by an `IsLocomotor` warhead follows `OpenTopped.AllowFiringIfAttackedByLocomotor` (see the compatibility note for VERA's approximation).
- `OpenTopped.ShareTransportTarget=no` stops the transport from passing a non-null attack target to its passengers; calls that clear the target (`NULL`) still pass.
- `OpenTopped.DecloakToFire=yes` skips the transport's cloak blocker in a passenger's fire check and, once the admission `GetFireError` returns `Ok`, immediately uncloaks the transport silently (the `Uncloak(true)` equivalent, without `CloakSound`); this happens before webbed-target dropping and module veto, so a later-cancelled shot still leaves the transport decloaked. `no` keeps the stock/Phobos cloak check. The `[General]` default is the Phobos constructor's `false` (see the compatibility note below). All new keys take effect only while the Phobos switch is on.
- `OpenTopped.FireWhileMoving`, `OpenTopped.FireWhileMoving.BasedOnDestination` and `OpenTransport.FireWhileMoving` default to `yes`, `no` and `yes`. A passenger may fire while its transport moves only when both the transport's and the passenger's `FireWhileMoving` values resolve to `yes` and the selected weapon itself has `FireWhileMoving=yes`. Otherwise `CanFire` returns `Illegal` while the transport is really moving (`BasedOnDestination=no`), while a `BalloonHover` transport is moving (`BasedOnDestination=yes`), or while the transport has a destination (`BasedOnDestination=yes`, non-`BalloonHover`). When a moving open-topped Unit gets a new destination, each passenger whose loco or temporal target cannot be fired while moving releases it; a selected `IsLocomotor` or `Temporal` warhead with weapon `FireWhileMoving=no` also releases that loco/temporal target even when the transport and passenger allow moving fire.

## Shared ammo

Only an `OpenTopped=yes` transport with `Ammo>0` and `Ammo.Shared=yes` shares ammo with passengers, and the passenger must also set `Ammo.Shared=yes`.

```ini
[TransportType]
OpenTopped=yes
Ammo=5
Ammo.Shared=yes
Ammo.Shared.Group=-1              ; integer, default -1; -1 matches every shareable passenger

[PassengerType]
Ammo=5
Ammo.Shared=yes
Ammo.Shared.Group=1
```

Every time the transport calls `TechnoClass::StartReloading` (`0x6FB080`, hook `0x6FB086`), cargo is walked in order: while the transport has ammo, the passenger has `Ammo.Shared=yes`, the groups match (transport `-1` or equal groups) and the passenger is below its own `Ammo=`, one round moves from the transport to that passenger. A malformed passenger without an ammo component is skipped without debiting the transport. Each passenger receives at most one round per call and full passengers take nothing. The transport must have ammo and trigger its own reload/refill flow for sharing to run.

## Passenger owner sync

`Passengers.SyncOwner` makes cargo passengers change owner with their transport; `Passengers.SyncOwner.RevertOnExit` decides whether a passenger restores its pre-boarding owner on exit. Both have `[General]` defaults, with the type key taking precedence.

```ini
[General]
Passengers.SyncOwner=no
Passengers.SyncOwner.RevertOnExit=yes

[TransportType]
Passengers.SyncOwner=yes
Passengers.SyncOwner.RevertOnExit=yes
```

- On boarding, when both `SyncOwner` and `RevertOnExit` are `yes`, the passenger saves its pre-boarding owner in the saved field `original_passenger_owner`; with `SyncOwner=yes` and `RevertOnExit=no` nothing is saved and the passenger keeps the synchronized owner after exit.
- Whenever the transport actually changes owner (the tail hook `0x701881` of `TechnoClass::ChangeOwner`), every living passenger follows through the same owner-change entry point; each unit follower in the same call also runs its own sync.
- In the dying-cargo section of `UnitClass::ReceiveDamage` (hook `0x737F80`), a transport whose `SyncOwner` and `RevertOnExit` both resolve to `yes` restores its passengers' original owners before clearing open-topped state and running escape/survival.
- When a passenger leaves a foot carrier (Unit/Infantry/Aircraft) through a cargo departure path, at `FootClass::LeaveTransport` (`0x4DE722`) its transport reloader registration is removed first, then its original owner is restored while `RevertOnExit=yes` and a saved owner exists. `RevertOnExitLatch` is held across that restore for `AutoDeath.OnOwnerChange` and `AttachEffect.DiscardOn.OwnerChange`. The saved original owner remains after exit, matching Phobos. Building cargo paths (Hospital, Absorber and other Building carriers) do not run that `FootClass` hook and keep the passenger's current owner and registration.

## Reloading inside a transport

`ReloadInTransport` lets an infantry or vehicle passenger with ammo and this key recover ammo inside a transport with its own `Reload`/`EmptyReload`.

```ini
[General]
ReloadInTransport=no

[PassengerType]
Ammo>0
ReloadInTransport=yes
```

- On boarding, a passenger that is not Aircraft or Building, has type `Ammo>0` and resolves `ReloadInTransport=yes` registers in the scenario's `TransportReloaders` list. When it no longer applies (leaving, type conversion or UnInit), Phobos' `std::remove` semantics erase its entries.
- Every main update after `UpdateAutoDeathObjectsInLimbo` (hook `0x55B4E1`) walks the registrations: when the passenger is alive, has Health > 0 and its transport is still in the logic vector, the passenger's `Reload()` runs: Units use `UnitClass::Reload` (`0x736CA0`, checking `ILocomotion+10` and re-anchoring a moving clock with `MobileFire=no`), other foot classes use `TechnoClass::Reload` (`0x6FB010`). The list is not pruned for dead or inactive entries, matching Phobos; it does not run while Phobos is off.
- A transported infantry's shot (hook `0x51DF82`) also takes the same reload path; reloading follows the passenger's own ammo timer and Ares' `ReloadAmount`. If Ares' infantry fire reload (`0x51DF8C`) is also enabled and both conditions hold, the native hook order runs the Phobos `0x51DF82` call first and the Ares hook second, each calling the shared-ammo `StartReloading` once.
- Shared-ammo passengers refill only when the transport itself triggers ammo recovery; use this key when only in-transport reloading is wanted.

## Saves and digest

- New saved fields: `GameEntity.seldom.original_passenger_owner` and `Simulation.transport_reloaders`; their writer layout is `0x9EB881AB` (frozen save `tools/save_compatibility/fixtures/9EB881AB.sav`), and the merged current layout is `0xB73C7FE7` (`tools/save_compatibility/fixtures/B73C7FE7.sav`).
- `phobos-original-passenger-owner-v1` enters the world hash only when an owner is stored; `phobos-transport-reloaders-v1` only when the list is non-empty.
- The new rules block `phobos-transport-passengers-v1` changes the rules digest only when one of these global or type keys is non-default and the game has Phobos on.

## Native locations

- `TechnoClass::AddPassenger` entry `0x71067B`: stores the original owner and registers `ReloadInTransport` on boarding.
- `FootClass::RemoveFirstPassenger` `0x4DE722`: removes the registration, holds the revert latch and restores the original owner on exit.
- `TechnoClass::ChangeOwner` tail `0x701881`: synchronizes cargo passenger owners.
- `UnitClass::ReceiveDamage` dying-cargo section `0x737F80`: restores original owners before death processing.
- `TechnoClass::StartReloading` entry `0x6FB086`: shared-ammo transfer.
- `ScenarioExt::UpdateTransportReloaders` (`Ext/Scenario/Body.cpp:112-121`), called by `LogicClass_Update_BeforeAll` at `0x55B4E1` after the AutoDeath sweep.
- `0x51DF82` after `InfantryClass::FireAt`: starts reloading for a transported infantry shot.
- `TechnoClass::CanFire` tail `0x6FC5C7`: deactivated, locomotor-held, transport weapons-disabled and firing checks.
- `TechnoClass::GetWeaponRange` `0x7012C0` (Phobos hook `0x7012C2`): open-topped passenger weapon range selection; `TechnoClass::IsCloseEnoughToTarget` `0x6F72D2`: open-topped/transport range bonus; `TemporalClass` `0x71A82C`: warp range; `TechnoClass::SetOpenTransportCargoTarget` `0x710552`: target sharing.
- `TechnoClass::GetWeaponState` `0x6FCA26` and fire-time `0x6FCD1D`: uncloaking an open-topped transport for fire.
- Main owners: `src/sim/transport_reloaders.rs`, `src/sim/passenger.rs`, `src/sim/passenger/departure.rs`, `src/sim/world/sim_house_ownership.rs`, `src/sim/crew_survival.rs`, `src/sim/combat/fire_error.rs`, `src/sim/combat/world_fire.rs`, `src/sim/temporal.rs`.

## Compatibility notes

- `OpenTopped.DecloakToFire` global default: Phobos documentation says the default is `yes`, but the `RulesExt` constructor (`Ext/Rules/Body.h:897`) actually initializes it to `false`; VERA follows the running constructor value `false`, so only an explicit `yes` uncloaks.
- Uncloak timing: the silent `0x6FCD1D` decloak side effect runs immediately after the admission `GetFireError` returns `Ok` (before webbed-target dropping and module veto); pure range/fireability query APIs stay read-only and do not uncloak. If a mod only queries without entering shot admission, native may uncloak on the query while VERA does not.
- `UpdateTransportReloaders` does not prune dead/inactive entries, matching Phobos' vector; only exit, type conversion and UnInit remove entries.
- The `GetWeaponRange` hook `0x7012C2` calls `SelectWeapon` for passengers through VERA's worldless selector (`NoTerrainObjects`, no terrain/alliance context, `binary_frame=0`); a mod that selects passenger weapons from target terrain, alliances or frame state may see a slightly different index. `OpenTransportWeapon`, `DrainWeapon` and `FireInTransport` are covered.
- `OpenTopped.AllowFiringIfAttackedByLocomotor`'s "attacked by Locomotor" state is approximated by the transport's `lift()` `swap_active()` latch in VERA rather than the native per-warhead flag; a difference is possible only when a mod uses Magnetron/IsLocomotor together with this option set to `no`.
- Phobos documentation says `Passengers.SyncOwner` does not apply to `Abductor=yes` vehicles, but the upstream `TechnoClass::AddPassenger` hook `0x71067B` has no Abductor branch; VERA uses the unified boarding hook, so Abductors also synchronize passenger owners. This is visible only when a mod sets both `Abductor=yes` and `Passengers.SyncOwner`.
- Passenger owner sync goes through VERA's unified `change_owner_with_rules` entry point (with its events/hooks), which can differ slightly in side-effect order from native `SetOwningHouse(..., false)`; normal owner-change and death-revert paths are covered by tests.