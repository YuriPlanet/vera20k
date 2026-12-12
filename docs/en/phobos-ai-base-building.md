---
layout: default
title: "Optional Phobos AI base building keys"
lang: en
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# AI base building keys

Phobos `[AI]` switches that change how a computer house deploys its MCV,
re-centres its base, places a Construction Yard and connects walls
(`Ext/Rules/Body.cpp`, `Ext/BuildingType/Hooks.Placing.cpp`). With retail data
none is present, so a retail game plays as the original.

| Key | Default | Effect |
| --- | --- | --- |
| `AIAutoDeployMCV=` | yes | With `no`, a house that already owns a Construction Yard keeps its MCV in Guard instead of deploying it (`UnitClass_Mission_Guard_AIAutoDeployMCV @ 0x740A11`, skip `0x740A50` while `NumConYards > 0`); `yes` deploys as stock. |
| `AISetBaseCenter=` | yes | With `no`, a house with more than one Construction Yard deploys another without writing its base centre, re-running `RefreshBuildOptionsAfterDeploy` or regrouping (`UnitClass_TryToDeploy_AISetBaseCenter @ 0x739889`, skip `0x73992B` while `NumConYards > 1`). |
| `AIBiasSpawnCell=` | no | With `yes`, a house with more than one Construction Yard re-centres on the living yard nearest its spawn waypoint (`HouseClass_AIHouseUpdate_CheckAIBaseCenter @ 0x4FD538`). Single-player campaigns ignore it; a yard farther than 131072 squared leaves the centre alone. |
| `AIForbidConYard=` | no | With `yes`, the house does not place a `ConstructionYard=yes` building. A placed yard node is rejected while finding an open node (`0x42EB8E`), and the build fails with the node marked placed and no attempts (`0x4451F8`), so the plan moves on. |
| `AINodeWallsOnly=` | no | With `yes`, a computer house connects a wall into a direction only when the cell it extends into (`origin + direction`) is one of its base nodes of the same wall type (`0x5885D1`, `0x5887C1`). |
| `AICleanWallNode=` | no | With `yes`, a wall with no `ProtectWithWall=yes` building among its eight neighbours is refused, and its wall node is removed (`0x4451F8`, failure path `0x4454E6`). |

Every key is a Phobos input: a document that carries one turns `[General]
Phobos=` on (see [the Phobos switch](phobos.md)), so the keys need no launch
argument and no build feature. All six act only while that switch is on; with
it off they are read but do nothing.

## Notes

- `AISetBaseCenter=no` skips the whole `0x7398D9..0x73992B` block, including
  the `GatherWhenMCVDeploy=` regroup hook at `0x739920`.
- `AIForbidConYard=yes` is a building behaviour, not a production stop: the
  build still takes its time, and the following plan steps keep running. A
  placed yard node is rejected only while looking up an open node, not when a
  specific building type is searched. In a campaign the lookup returns the
  node before Phobos' test is reached (`0x42EB76`), so there the key changes
  only the build itself.
- `AINodeWallsOnly=` gates each direction separately: the adjacent cell must be
  a wall node, and a direction that fails is skipped whole.
- `AICleanWallNode=` looks at the eight neighbouring cells for any building
  whose type sets `ProtectWithWall=`; owner does not matter.
- `AIBiasSpawnCell=` runs after the enemy-search timer expires. It reads the
  start-slot table the launch recorded, which is saved and hashed, so a loaded
  game keeps biasing from the same start.

## Online play

The keys live in the rules INI, so the multiplayer rules digest and its `rules`
file part already name the file and its changed `[AI]` section when two games
disagree; there is no separate setting for them. A mod that adds one plays
only with games that read it.
