---
layout: default
title: "FireOnce reset, charge turret delays and aircraft passenger kick-out"
lang: en
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# FireOnce reset, charge turret delays and aircraft passenger kick-out

Three Phobos WeaponType keys, each read only while Phobos is active in the rules.

## FireOnce.ResetSequence

```ini
[SOMEWEAPON]
FireOnce.ResetSequence=true    ; boolean, default true
```

With `FireOnce=true`, a shot normally clears its target and resets the infantryman's firing sequence through `InfantryClass::Assign_Target` (`0x0051B1F0`). Setting `FireOnce.ResetSequence=no` keeps that target clear but lets the firing sequence continue playing when frames remain.

Phobos' `TechnoClass_FireAt_FireOnce` hook (`Ext/Techno/Hooks.Firing.cpp:899`, `0x006FF905`) runs in the team branch of the FireOnce tail for an infantryman (`0x006FF8F1..0x006FF923`). It sets `InfantryExt::SkipTargetChangeResetSequence` before `TeamClass::Assign_Mission_Target` (`0x006E9050`). The next null-target assignment consumes the flag in `InfantryClass_AssignTarget_FireOnce` (`Ext/Techno/Hooks.Misc.cpp:884`, hook `0x0051B20E`, resuming at `0x0051B255`): it clears `IsFiring` and the flag, skips `Do_Action`, and continues with the target-chain clear. VERA20K carries the flag on `InfantryMissionLeaf`, sets it in `fireat_tail`, and consumes it in `infantry_target_change_action`; the flag enters the world hash only when set.

## ChargeTurret.Delays

```ini
[SOMEWEAPON]
ChargeTurret.Delays=10,20,30   ; list of integers, game frames; default empty
```

For an `IsChargeTurret=true` unit, the stock charge-turret animation index counts down from the weapon's rearm timer (`ROF`, `Burst.Delays`, modifiers). `ChargeTurret.Delays=` supplies one interval per burst shot instead: the 0-based burst slot is used, or the last entry when the list is shorter. Delays are raw frame values and are not scaled by ROF modifiers.

`0` or a negative entry matches Phobos' `SetChargeTurretDelay` (`Ext/Techno/Hooks.Firing.cpp:997`, hooks `0x006FE4A4` and `0x006FF29E`): `ChargeTurretDelay` stays at the weapon's rearm duration and `ChargeTurretTimer` is not started or restarted. A positive entry stores the delay in `ChargeTurretDelay` and starts `TechnoExt::ChargeTurretTimer` with it. `TechnoClass_AI_ChargeTurret` (hook `0x006FA540`, Phobos `Ext/Techno/Hooks.cpp:225`) then reads that timer whenever `HasStarted()` is true, falling back to the rearm timer otherwise; a stopped/expired unstarted timer is cleared to its stopped state. The timer lives in `TurretSelection` and is saved; old saves load it stopped.

Both the ordinary FireAt path and the DiskLaser path pass the post-increment burst index, so `ChargeTurret.Delays` uses the same slot Phobos computes as `CurrentBurstIndex - 1` when `Burst > 1` (and slot `0` otherwise).

## KickOutPassengers

```ini
[General]
AircraftWeapon.KickOutPassengers=true   ; boolean, default true

[SOMEWEAPON]
KickOutPassengers=                     ; boolean, default inherited from [General]
```

By default an aircraft with a passenger drops it (`Drop_Payload @ 0x00415C60`) instead of firing. With `KickOutPassengers=no` (or the global key set to `no` when the weapon does not override it), `AircraftClass::Fire_At` (`0x00415EE0`) skips the `0x00415EEE` passenger branch and runs `TechnoClass::FireAt` normally.

Phobos' `AircraftClass_Fire_KickOutPassengers` (`Ext/Aircraft/Hooks.cpp:455`, hook `0x00415EEE`, resuming at `0x00415F08`) fetches the weapon at Fire_At's `SelectWeapon(Target)` index. VERA20K selects the shot's weapon once and hands that same weapon index to Fire_At's passenger check, which reads that weapon's value; a missing weapon or selection, a non-Phobos game, or an unset global/default keeps the stock drop. `<none>` clears a weapon override so it inherits `[General] AircraftWeapon.KickOutPassengers` again.

## Multiplayer

`FireOnce.ResetSequence` and `KickOutPassengers` affect a match while Phobos is on, so their effective non-default values enter the simulation configuration digest under their own tags (`phobos-weapon-fireonce-reset-sequence-v1`, `phobos-aircraft-weapon-kick-out-passengers-v1`). `ChargeTurret.Delays` only times the charge-turret animation and, like other presentation-only settings, stays out of the multiplayer rules digest. With Phobos off, or with only stock values, no tag or bytes are added.

## Where VERA20K owns it

- `rules/weapon_type.rs`: the three WeaponType fields, Phobos readers and effective accessors.
- `rules/ruleset/general.rs`: `aircraft_weapon_kick_out_passengers`.
- `rules/ruleset/config_hash.rs`: the two multiplayer digest blocks.
- `sim/combat/world_fire.rs`: `fireat_tail` sets the FireOnce flag; both rearm paths pass charge-turret delays and the burst slot.
- `sim/game_entity/gunner.rs`: `TurretSelection.charge_turret_timer`, `rearm_after_fire`, `update_charge_turret` and `charge_turret_rests`.
- `sim/mission/leaf.rs`, `sim/movement/infantry_action.rs`, `sim/mission/concrete_effects.rs`: the FireOnce flag and null-target skip.
- `sim/aircraft/fire_at.rs`, `sim/combat/aircraft_release.rs`: the passenger kick-out gate and weapon lookup.

## Compatibility notes

- The FireOnce hook runs for an infantryman in a team (the native team branch); an unteamed infantryman keeps the stock sequence reset.
- ChargeTurret.Delays is an animation/timing budget only; it does not change weapon reload, ammo or damage.
- Old saves without `charge_turret_timer` default it to the stopped state, which is also the stock behavior.