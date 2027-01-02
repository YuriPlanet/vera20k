---
layout: default
title: "Automatic fire on the unit's own position and revenge weapons"
lang: en
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# Automatic fire on the unit's own position and revenge weapons

Phobos adds two TechnoType combat hooks: a unit that automatically fires at
its own position without scanning for a target, and a revenge weapon fired
back at the direct source that killed it. Both only act while Phobos plays.

## Automatic fire on the unit's own position

```ini
[TechnoType]                       ; rulesmd.ini or the map's type data
AutoTargetOwnPosition=yes          ; boolean, default no (legacy AutoFire=)
AutoTargetOwnPosition.Self=yes     ; boolean, default no (legacy AutoFire.TargetSelf=)
```

| Key | Default | Effect |
| --- | --- | --- |
| `AutoTargetOwnPosition` | `false` | `Retaliate_And_Scan` targets the unit's own cell (force-fire weapon selection) instead of scanning |
| `AutoTargetOwnPosition.Self` | `false` | With `AutoTargetOwnPosition`, passes the object itself (not its cell) to `Assign_Target`; native `Assign_Target` folds a self target to the object's cell |
| `AutoFire` | unset | Legacy alias read before `AutoTargetOwnPosition`; the new key overrides it |
| `AutoFire.TargetSelf` | unset | Legacy alias read before `AutoTargetOwnPosition.Self`; the new key overrides it |

The unit still has to be allowed to acquire targets passively:
`CanPassiveAquire=no` keeps it from reaching this scan.

The Phobos hook at `0x7098B9` sits in
`TechnoClass::Retaliate_And_Scan @ 0x709820` after the scan timer is armed.
When the type sets `AutoTargetOwnPosition`, it assigns the target and returns
`0x7099B8`, skipping the held passive-target check and `Greatest_Threat`.
`Self=no` assigns the object's own cell, which makes the ordinary
force-fire/weapon-selection path choose a weapon that can hit that cell.
`Self=yes` passes the object itself to `Assign_Target`, matching Phobos:
native `TechnoClass::Assign_Target @ 0x006FCDB0` folds a self target to the
object's cell at `0x006FCEB8`, so both keys store the own cell target on a
stock unit (the pre-fold target-setter side effects still run). VERA20K runs
the full native `Assign_Target` path rather than skipping that fold.

When the type converts away from `AutoTargetOwnPosition=yes` to a type without
it, the target is cleared, matching Phobos' `FootExt::UpdateTypeData`
(`Ext/Foot/Body.cpp:888-890`). The parallel passive-scan planner also leaves
these actors to the live scan, since their result is not a scan answer.

## Revenge weapons

```ini
[TechnoType]
RevengeWeapon=REVWEAPON            ; weapon entry, default none
RevengeWeapon.AffectsHouse=all     ; none|owner/self|allies/ally|team|enemies/enemy|all

[Warhead]
SuppressRevengeWeapons=no          ; boolean, default no
SuppressRevengeWeapons.Types=      ; list of weapon entries; default empty
```

| Key | Default | Effect |
| --- | --- | --- |
| `[TechnoType] RevengeWeapon` | null | Weapon fired at the direct killer of the dying object |
| `[TechnoType] RevengeWeapon.AffectsHouse` | `all` | House bucket between the victim and killer that permits the shot |
| `[TechnoType] RevengeWeapon.AffectsHouses` | unset | Legacy alias read before `RevengeWeapon.AffectsHouse`; the new key overrides it |
| `[Warhead] SuppressRevengeWeapons` | `false` | A killing hit with this warhead suppresses revenge weapons |
| `[Warhead] SuppressRevengeWeapons.Types` | empty | With suppression on, only these revenge weapons are suppressed; empty suppresses every revenge weapon |

The Phobos hook at `0x702672` runs in `TechnoClass::ReceiveDamage` after the
death weapon (`0x70266D`) and before the carried bomb detonates (`0x70267F`).
A victim killed by a direct, sourced hit fires its `RevengeWeapon` at that
attacker with the victim as invoker and its own house as the firing house. If
there is no attacker (for example an unattributed area or superweapon kill),
no revenge shot fires. `AffectsHouse` is checked between the victim and the
attacker, so `enemies` fires at a hostile killer while `allies` or `owner`
does not. The type's own `RevengeWeapon` fires before any AttachEffect
`RevengeWeapon` shots.

A killer warhead with `SuppressRevengeWeapons=yes` skips every revenge weapon
when `.Types` is empty, or only the named weapons (case-insensitive) when the
list is non-empty. `.Types` has no effect while `SuppressRevengeWeapons=no`.
The same suppression applies to AttachEffect revenge weapons.

## Where VERA20K owns it

- `rules/native_processing/processed_type.rs`, `rules/object_type.rs`,
  `rules/object_type/reader.rs`, `rules/object_type/queries.rs`: the TechnoType
  keys, legacy alias reads in the Phobos rules pass, and field projection.
- `rules/warhead_type.rs`: `SuppressRevengeWeapons` and its `.Types` filter.
- `sim/world/techno_ai/target_scan.rs` and `scan_batch.rs`: the auto-target
  branch in `retaliate_and_scan` (`Self` passes the object itself to the
  existing `Assign_Target`, which performs the native fold), the live-scan
  exclusion in `plan_passive_scan` and the independent scanner.
- `sim/combat/receiver_death.rs` and `sim/attach_effect/combat.rs`: the
  post-death revenge shot dispatch, warhead suppression and AttachEffect
  integration.
- `sim/game_entity/type_conversion.rs`: clearing the target when a conversion
  drops `AutoTargetOwnPosition=`.
- `rules/ruleset/config_hash/later_parts.rs` and
  `sim/snapshot/migration/history.rs`: the multiplayer rules digest part and
  save-layout migration for the new type references.