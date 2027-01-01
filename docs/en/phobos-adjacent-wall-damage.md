---
layout: default
title: "Wall chain damage"
lang: en
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# Wall chain damage

When a wall reaches the damage stage before its last, the original game passes a
fixed 200 damage to the four walls linked to it. Phobos makes that value a rule,
so a mod can make a wall chain hit harder or softer than the wall itself.

```ini
[CombatDamage]
AdjacentWallDamage=200          ; integer, default 200
```

| Key | Default | Effect |
| --- | --- | --- |
| `[CombatDamage] AdjacentWallDamage` | `200` | Damage a wall passes to each of its four linked neighbours when it reaches its penultimate stage |

`0` stops a wall from damaging its neighbours, `200` is the original behaviour,
and a value at or below a neighbour's `Strength` still has to pass that
neighbour's own damage roll, so a small value rarely lands.

## The path it replaces

`CellClass::DestroyOverlay @ 0x00480CB0` writes the wall's next damage stage,
and at the penultimate stage (`DamageLevels - 1`, only when `DamageLevels` is
above 2) walks the four cardinal cells at `0x00480E31..0x00480EAE`. Each
neighbour that is the same overlay type at an undamaged stage receives the
constant the code pushes at `0x00480EA8` — the literal `200`. Phobos'
`CellClass_DestroyOverlay_AdjacentWallDamage` hook replaces that push, resumes
at `0x00480EB4` and passes `RulesExt::Global()->AdjacentWallDamage`
(`Ext/Cell/Hooks.cpp:5`), so the neighbour's own Strength, random roll and
destruction path stay native.

The chain is cardinal only, one overlay type only, and runs before the wall's
own destruction check, so a wall that falls on this hit still damages its
neighbours first — as in the original.

## Where VERA20K owns it

- `rules/combat_damage.rs`: the field, read from `[CombatDamage]` with the
  Phobos reader so the key turns Phobos on for the scenario.
- `rules/ruleset/lookup.rs`: `RuleSet::adjacent_wall_damage()` keeps the native
  200 whenever Phobos is off, so retail data plays as the original.
- `sim/overlay_grid.rs`: the cardinal pass in `damage_wall_recursive` takes the
  value as a parameter instead of the native constant.
- `sim/combat/combat_aoe.rs`, `sim/world/sim_combat_commit.rs` and
  `sim/world/sim_navigation_rebuild.rs`: the three production callers.

The value is part of the multiplayer rules digest while Phobos is on, so a room
whose players disagree on it is refused instead of starting.

## Behaviour notes

- The chain still uses the wall's own `DamageLevels` gate. A wall type with
  `DamageLevels` of 2 or less never reaches the penultimate stage and therefore
  never chains, whatever the value says; that is the native test.
- The neighbour's frame and connectivity are recomputed by the native cleanup
  path, not by this key.
- A unit force-firing a wall that a neighbour's destruction removes is detached
  by the same fix as in [Fix Original Gameplay Bugs](original-bug-fixes.md),
  which also plays while Phobos is on; this key only changes the damage a
  surviving neighbour takes.

## Gates

With Phobos on, a wall of any type also joins a gate listed in `[AI] EWGates=`
or `NSGates=`: a wall at the west or east end of an `EWGates=` building, or at
the north or south end of an `NSGates=` one. The original joins sandbags
(`GASAND`) and the Allied wall to the gates named by `GDIGateOne=` and
`GDIGateTwo=`, and the Soviet wall to those named by `NodGateOne=` and
`NodGateTwo=`, and no other pair. A joined wall shows the connected frame. A
damaged sandbag, Allied or Soviet wall that joins the gate also no longer falls
just because its other neighbours are gone.

Placing a listed gate refreshes the walls at its ends. Removing one refreshes
them only if one of the four `GateOne=` and `GateTwo=` keys names it too, as in
Phobos. Otherwise they keep their frame until something else refreshes them.

Both lists name a dummy building in Yuri's Revenge, so its own maps play as
before. Red Alert 2 lists its four gates, which those four keys also name. There
the new pairs are an Allied wall or sandbags at a Soviet gate, a Soviet wall at an
Allied gate, and the other wall types, such as the map fences, at any gate.

The hooks are `0x00480552` (the neighbour test), `0x00441053` and `0x004410E1`
(placement). VERA20K keeps them in `sim/cell_kernel.rs` and
`sim/world/world_spawn/wall_unlimbo.rs`.
