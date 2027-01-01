---
layout: default
title: "Phobos spawner blackout and missile destination"
lang: en
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# Phobos spawner blackout and missile destination

These keys control what a spawner does when its building loses power and where
a launched missile aims:

```ini
[CombatDamage]
MissileSpawnAttackCell=yes         ; default yes; no restores the object aim

[BuildingTypes]
0=PAD
[PAD]
Powered=yes
Powered.KillSpawns=yes             ; default no
Spawns=HORNET
SpawnsNumber=4
```

`Powered.KillSpawns=yes` applies to a `Powered=yes` building with a spawn
manager. While the building is offline it clears the manager's current and
queued target and puts the manager back to idle, then kills every aircraft
child still in `Attacking` or `ComingHome` with the C4 warhead's self-damage
(ignored defenses, no passenger escape). Missiles already in flight are
released by the same manager reset, as the original `ClearAllTargets`
(`0x006B7BB0`) does, rather than receiving that self-damage. A building with
power, a type without the key, and a game without Phobos keep the original
behaviour.

`MissileSpawnAttackCell=yes` makes a launched missile aim at the target's
centre cell instead of the target object, so the impact follows the cell the
target stands on. A Building target keeps the object aim, because its
footprint must stay intact for damage. `no` restores the original object aim;
that changes where the missile lands and so what its warhead damages.

Independently of these keys, an aircraft with Phobos on keeps its height when
it cruises into a destination cell with a bridge. The original leaves it one
bridge height too high there, so a carrier standing on a bridge never gets its
aircraft back (hook `0x4CF3F9`, `src/sim/world/fly_process.rs`).

With Phobos on, an aircraft that waits for the rest of its wing holds at the
cell north of its carrier, where its launch sent it. The original moves it to
the cell south of the carrier (hook `0x6B769F`).

## Source

Phobos `BuildingExt::ApplyPoweredKillSpawns` (hook `0x0043FBEF`, called from
`BuildingClass::Update`) and `SpawnManagerClass_AI_SetDestinationForMissiles`
(hook `0x006B75AC`, returns to `0x006B75BC`). The manager reset is the original
`SpawnManagerClass::ClearAllTargets` (`0x006B7BB0`).

## Where VERA20K owns it

The keys are read onto `ObjectType` in `src/rules/object_type/reader.rs` and
onto `CombatDamageDefaults` in `src/rules/combat_damage.rs`. The blackout
action and the missile destination rewrite live in
`src/sim/spawn_manager.rs`; the building update call is in
`src/sim/world/techno_ai.rs`.
