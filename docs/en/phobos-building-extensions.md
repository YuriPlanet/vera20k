---
layout: default
title: "Phobos building extensions"
lang: en
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# Phobos building extensions

Every build, including release builds, carries these Phobos building rules. Reading any of these keys enables Phobos for the match. Retail data contains none of them, so retail matches still run as stock.

```ini
[RULES]                            ; BuildingType
Adjacent.Allowed=                  ; list of provider BuildingTypes; empty allows all
Adjacent.Disallowed=               ; list of provider BuildingTypes to ignore
Adjacent.Disallowed.Prohibit=no    ; refuse placement near a Disallowed provider
Adjacent.Disallowed.ProhibitDistance=0 ; cells, > 0 overrides Adjacent= for Prohibit
NoBuildAreaOnBuildup=false         ; provider does not lend build area while building
IsDestroyableObstacle=false        ; destroyer MovementZones treat it as a wall
EngineerRepairAmount=0             ; 0 = full repair, >0 hit points, <0 percent
BuildingRepairedSound=             ; Sound entry; falls back to [AudioVisual]
PowersUp.Owner=owner               ; none|owner/self|allies/ally|team|enemies/enemy|all
PowersUp.Buildings=                ; list of BuildingTypes this upgrade may power up
SpyEffect.Custom=no                ; enables the Ares/Phobos infiltration logic
SpyEffect.VictimSuperWeapon=       ; fired at the infiltrated building by its owner
SpyEffect.InfiltratorSuperWeapon=  ; fired at the infiltrated building by the spy

[INFANTRY]                         ; InfantryType
EngineerRepairAmount=0             ; 0 = full repair, >0 hit points, <0 percent
```

`Adjacent.Allowed` filters which provider building types may lend build area to the placed type. `Adjacent.Disallowed` removes providers (only for the same owner); with `Adjacent.Disallowed.Prohibit=yes` a matching provider refuses placement entirely. When `Adjacent.Disallowed.ProhibitDistance` is positive, that distance is tested first for prohibited providers, then the ordinary `Adjacent=` ring is checked. A provider with `NoBuildAreaOnBuildup=yes` lends no area while it is under construction.

`IsDestroyableObstacle=yes` makes the building a wall-class obstacle for every unit that cannot cross walls (the reduced ZoneType becomes Wall). Movement zones that can cross walls, such as `AmphibiousDestroyer` and `InfantryDestroyer`, may path through it; if the unit has no weapon able to damage the obstacle it will get stuck instead of pathing around, as with stock wall obstacles.

Engineer repair uses the smaller result of the building and engineer `EngineerRepairAmount` values. A positive value repairs at most that many hit points, a negative value repairs at most that percentage of the building's maximum strength, and 0 restores full health. `BuildingRepairedSound` overrides the global repaired sound for that building.

`PowersUp.Buildings` accepts a list of host building types (the legacy `PowersUpBuilding` remains supported); `PowersUp.Owner` controls which owners' hosts the upgrade building may attach to. Installation converts the upgrade to the host's ownership and consumes it.

When `SpyEffect.Custom=yes`, infiltration immediately launches `SpyEffect.VictimSuperWeapon` for the building owner and `SpyEffect.InfiltratorSuperWeapon` for the spy owner at the building center, preserving both superweapons' recharge timers. Phobos reads `SpyEffect.Custom` itself, so the launch works with or without Ares active.

## VERA20K ownership

- `rules/object_type.rs`, `rules/object_type/reader.rs`, `rules/object_type/queries.rs`: per-type keys and sound binding.
- `rules/building_upgrade.rs`: `PowersUp.Owner` and `PowersUp.Buildings`.
- `sim/production/production_placement.rs`: adjacency, prohibition distance and buildup provider filtering.
- `sim/production/production_repair.rs`: capped engineer repair and per-building repair sound.
- `sim/building_upgrades.rs`: multi-host and owner-relation upgrade installation.
- `sim/world/object_entry.rs` and `sim/world/navigation.rs`: destroyable obstacle entry/path behavior.
- `sim/superweapon/fire.rs` and `sim/world/world_orders.rs`: spy infiltration superweapon launches.
- `rules/ruleset/config_hash/later_parts.rs`: `phobos-building-extensions-v1` digest part.
