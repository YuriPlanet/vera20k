---
layout: default
title: "Optional Phobos target-conditioned ForceWeapon"
lang: en
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# Optional Phobos target-conditioned ForceWeapon

This Phobos feature overrides ordinary weapon selection when the target meets a
state, class or range condition. All keys are optional. A type with no
`ForceWeapon.*` or `ForceAAWeapon.*` key keeps normal selection, and the whole
feature is inactive unless Phobos is on.

```ini
[TechnoType]
ForceWeapon.Naval.Decloaked=1        ; uncloaked Cloakable+Naval target
ForceWeapon.Cloaked=2                ; cloaked target
ForceWeapon.Disguised=3              ; disguised target
ForceWeapon.UnderEMP=0               ; EMP'd target
ForceWeapon.InRange=3,2,-1           ; ground list, first matching entry wins
ForceWeapon.InRange.Overrides=0,0,2  ; per-entry range in cells; <=0 uses weapon Range
ForceWeapon.InRange.ApplyRangeModifiers=yes ; nullable bool, falls back to [General]
ForceWeapon.InRange.TechnoOnly=no    ; nullable bool, default true (techno targets only)
ForceAAWeapon.InRange=1              ; air list when the target is high-flying
ForceAAWeapon.InRange.Overrides=0
ForceAAWeapon.InRange.ApplyRangeModifiers=yes
ForceWeapon.Buildings=1              ; building target; Defenses overrides Combat when set
ForceWeapon.Defenses=2               ; BuildCat=Combat building when >=0
ForceWeapon.Infantry=3
ForceWeapon.Naval.Units=1            ; Naval=yes Unit, before Units
ForceWeapon.Units=2
ForceWeapon.Aircraft=3
ForceAAWeapon.Infantry=0             ; high-flying Infantry, before Infantry
ForceAAWeapon.Units=1                ; high-flying Unit, before Units
ForceAAWeapon.Aircraft=2             ; high-flying Aircraft, before Aircraft
```

| Keys | Default | Effect |
| --- | --- | --- |
| `ForceWeapon.Naval.Decloaked` | `-1` | weapon slot for a `Cloakable=yes Naval=yes` target in cloak state 0 |
| `ForceWeapon.Cloaked` | `-1` | weapon slot for a target in cloak state 2 (Cloaked) |
| `ForceWeapon.Disguised` | `-1` | weapon slot for a disguised target |
| `ForceWeapon.UnderEMP` | `-1` | weapon slot for a target under EMP |
| `ForceWeapon.InRange` | empty | ground list of weapon slots; `-1` is a gate entry |
| `ForceWeapon.InRange.Overrides` | empty | per-entry range in cells; only values `>0` override |
| `ForceWeapon.InRange.ApplyRangeModifiers` | null | nullable bool; falls back to the global default `false` |
| `ForceWeapon.InRange.TechnoOnly` | null (true) | gate non-techno targets out of the range lists; falls back to `[General]`, default `true` |
| `ForceAAWeapon.InRange` | empty | air list used when non-empty and the target is high-flying |
| `ForceAAWeapon.InRange.Overrides` | empty | per-entry range in cells for the air list |
| `ForceAAWeapon.InRange.ApplyRangeModifiers` | null | nullable bool; falls back to the global default `false` |
| `ForceWeapon.Buildings` | `-1` | building target; also applies to `BuildCat=Combat` when `Defenses` is unset (`-1`) |
| `ForceWeapon.Defenses` | `-1` | `BuildCat=Combat` building target when `>=0`, before Buildings |
| `ForceWeapon.Infantry` | `-1` | Infantry target |
| `ForceWeapon.Naval.Units` | `-1` | `Naval=yes` Unit target, before Units |
| `ForceWeapon.Units` | `-1` | Unit target |
| `ForceWeapon.Aircraft` | `-1` | Aircraft target |
| `ForceAAWeapon.Infantry` | `-1` | high-flying Infantry target, before Infantry |
| `ForceAAWeapon.Units` | `-1` | high-flying Unit target, before Units |
| `ForceAAWeapon.Aircraft` | `-1` | high-flying Aircraft target, before Aircraft |

The `[General]` fallbacks are `ForceWeapon.InRange.TechnoOnly=true`,
`ForceWeapon.InRange.ApplyRangeModifiers=false` and
`ForceAAWeapon.InRange.ApplyRangeModifiers=false`.

Selection checks target state first, in this order: uncloaked `Cloakable` naval
target, Cloaked target, Disguised target, UnderEMP target. A matching state key
wins immediately. Otherwise, when at least one range list is non-empty and the
target is a techno (or `TechnoOnly=no`), the range lists run: the air list is
chosen when `ForceAAWeapon.InRange` is non-empty and the target is high-flying;
otherwise the ground list is used, including for air targets when the air list
is empty. Entries are tested from top to bottom. `Overrides` replaces the
weapon's own `Range` only for a positive value; otherwise the weapon's range is
used, optionally multiplied or extended by `ApplyRangeModifiers` through the
ordinary AE/transport range owner. A positive slot in range is returned. A
negative slot in range stops the scan and returns to normal selection, so a
negative entry can serve as “already in default range, do not force” gate.
Finally, if no state or range key matched, the target category key is applied:
Defenses only when configured (`>=0`) and before Buildings (a Combat building
falls back to Buildings when Defenses is `-1`), AA.Infantry before Infantry,
AA.Units before Naval.Units before Units, and AA.Aircraft before Aircraft. A
result of `-1` leaves ordinary selection (MultiWeapon, gattling or the
primary/secondary ladder) in charge.

## Where VERA20K owns it

- `rules/phobos_force_weapon.rs`: `ForceWeaponSettings`, its Phobos read order
  (`Body.cpp:921-958`) and `hash_rules`.
- `rules/object_type.rs` and `rules/object_type/reader.rs`: the per-type
  `force_weapon` field, read under `phobos_read`.
- `rules/phobos_globals.rs`: the three `[General]` nullable defaults, read in
  `RulesExt::LoadFromINIFile` (`Body.cpp:233-235`).
- `rules/ruleset/config_hash.rs`: `phobos-force-weapon-v1` records authoring
  types and the three global settings only when a type enables the feature or a
  global differs from its default.
- `sim/combat/combat_weapon.rs`: `ForceWeaponQuery`, `force_weapon_query` and
  `select_force_weapon`, which mirror `SelectForceWeapon`
  (`Body.cpp:66-156`) and `ApplyForceWeaponInRange`
  (`WeaponHelpers.cpp:302-360`). In-range distance uses
  `ObjectClass::Distance_To @ 0x005F6440` planar coordinates and a building
  target's foundation discount through `planar_target_coords` /
  `distance_foundation`, shared with `sim/combat/attack_target.rs`. Hook
  `0x6F3428` is placed after the native C..G / Ares NoAmmo arms and before
  MultiWeapon / gattling selection.
- `sim/combat/combat_targeting.rs`, `greatest_threat.rs` and the other
  target-aware callers pass the attacker/target distance query; callers with no
  target pass `None`.
- `sim/terrain_object.rs`: `TerrainObjectIds::terrain_object_world_coord`
  supplies terrain-object coordinates for range checks against them.

## Residuals

- Phobos develop's current `ApplyForceWeaponInRange` only reads the weapon's
  own `Range` inside `if (range > 0 || applyRangeModifiers)`, which makes an
  entry without an override inert when `ApplyRangeModifiers=false`. VERA
  follows the documented key semantics (and this feature's contract): override
  `>0` wins, otherwise the weapon's own range is used, and range modifiers are
  applied only when `ApplyRangeModifiers` is enabled.
- `UnderEMP` is evaluated with VERA's default `UnitDeathCounter`, so a Unit in
  a death countdown without positive EMP remaining is not treated as UnderEMP by
  this key.
- Synthetic `TargetFacts::Terrain` callers (`movement/path_batch.rs` and
  `world/object_entry.rs`) have no target entity id or distance and pass
  `None`; state, category and range forcing are therefore inactive on those
  synthetic terrain checks, including `TechnoOnly=no` range checks.
- A weapon slot that does not exist is skipped instead of dereferencing the
  missing `WeaponType` as Phobos does; malformed mod data does not crash, and
  selection continues (falling back to normal selection when no other override
  matches).