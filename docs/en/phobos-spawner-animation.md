---
layout: default
title: "Spawners, aircraft damage images and animation extensions"
lang: en
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# Spawners, aircraft damage images and animation extensions

This batch covers Phobos spawner controls, custom-missile cruise/trail timing,
aircraft damaged images, animation-created units, attached particle systems and
animation visibility.

## Spawner

| Key | Default | Effect |
| --- | --- | --- |
| `Spawner.LimitRange` | `false` | Stop chasing a target once it leaves weapon range |
| `Spawner.ExtraLimitRange` | `0` | Extra chase distance in cells/leptons |
| `Spawner.DelayFrames` | `9` missiles, `20` others | Minimum frames between spawn launches |
| `Spawner.AttackImmediately` | `false` | Launched child attacks at once instead of waiting for the pool |
| `Spawner.UseTurretFacing` | `false` | Child spawns with the parent turret's facing |
| `Spawner.RecycleRange` | `-1` | Recycle distance from the recycle point; negative keeps the stock rule |
| `Spawner.RecycleAnim` | none | Animation list; one random entry plays at the recycle point (register the names in ART) |
| `Spawner.RecycleCoord` | `0,0,0` | FLH offset of the recycle point, read as raw leptons (256 = one cell) |
| `Spawner.RecycleOnTurret` | `false` | Recycle point follows the turret |
| `Spawns.Queue` | `Spawns` | Ordered child types for initial fill and refill |
| `InitialSpawnsNumber` | `SpawnsNumber` | Number of children present at construction |
| `Promote.IncludeSpawns` | `false` | Raise children to the owner's veterancy |

When setting `Spawner.RecycleCoord`, also set `Spawner.RecycleRange` to at least 0.5 cells so the carrier can recycle its children. `Spawner.RecycleRange` is a float in cells; `Spawner.RecycleCoord` is read in raw leptons.

`Spawner.AttackImmediately` clears the launched child's `IsReturningFromAttackRun` state before ordering the attack. `Spawner.RecycleCoord` also applies to an Ares high-flying carrier recall: the child keeps the carrier object as its destination so the recycle FLH offset is added.

## Aircraft

| Key | Default | Effect |
| --- | --- | --- |
| `Image.ConditionYellow` | none | Model shown below the yellow health threshold |
| `Image.ConditionRed` | none | Model shown below the red health threshold (wins) |
| `Missile.Cruise` | `false` | With `Missile.Custom=yes`, the custom missile behaves as a cruise missile |
| `Missile.TakeOffSeparation` | `24` | Frame interval of the takeoff trail puff |
| `Missile.TakeOffAnim` | `V3TAKOFF` | Takeoff animation created while raising; `none`/blank clears it, an unknown name keeps the default |

## Animations

| Key | Default | Effect |
| --- | --- | --- |
| `DestroyAnim` / `DestroyAnim.Random` | none / yes | Unit death animation list and pick mode |
| `CreateUnit` | none | Unit type spawned when the animation finishes |
| `CreateUnit.Owner` | `victim` | Owner source (`invoker`, `killer`, `victim`, `civilian`, `special`, `neutral`, `random`) |
| `CreateUnit.RequireOwner` | `false` | Do not spawn when no valid owner exists |
| `CreateUnit.RemapAnim` | `false` | Use the owner's remap colour |
| `CreateUnit.Mission` / `.AIMission` | `Guard` | Mission for player / AI owned spawns |
| `CreateUnit.Facing` | `0` | Facing (0-255) |
| `CreateUnit.RandomFacing` | `true` | Pick a random facing |
| `CreateUnit.InheritFacings` | `false` | Inherit the victim's body facing |
| `CreateUnit.InheritTurretFacings` | `false` | Inherit the victim's turret facing |
| `CreateUnit.AlwaysSpawnOnGround` | `false` | Spawn on the ground even for an air animation |
| `CreateUnit.SpawnParachutedInAir` | `false` | Paradrop an air-spawned unit |
| `CreateUnit.ConsiderPathfinding` | `false` | Move to a nearby passable cell when the current cell is blocked |
| `CreateUnit.SpawnAnim` | none | Animation list played at the spawn point (random entry) |
| `CreateUnit.SpawnHeight` | `-1` | Override spawn height |
| `AttachedSystem` | none | Particle system owned by the animation; `Next=` replaces it when the name changes |
| `VisibleTo` | `all` | Houses that can see the animation |
| `VisibleTo.ConsiderInvokerAsOwner` | `false` | Check visibility against the invoker house instead of the owner |
| `RestrictVisibilityIfCloaked` | `false` | Hide attached animations/trailers while their object is cloaked |
| `DetachOnCloak` | `true` | Remove attached animations when the object cloaks |

While Phobos plays, `AttachedSystem` follows its owning animation for every particle-system `BehavesLike` behavior (the stock Smoke path shares the same coordinate follow); the `CreateUnit=` Jumpjet branch records the spawn cell in the unit's `LastMapCoords`.

All keys act only while Phobos plays; with Phobos off the original game's
behaviour is unchanged.
