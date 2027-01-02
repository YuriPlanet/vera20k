---
layout: default
title: "Optional Phobos keep-target-on-move"
lang: en
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# Optional Phobos keep-target-on-move

This Phobos feature is off unless a `[VehicleType]` asks for it. A Unit that
receives an ordinary Move order keeps the attack target it already had instead
of having it cleared, and then checks once per turn whether that target is still
within the reach of the weapon that would engage it.

```ini
[VehicleType]                          ; rulesmd.ini, or the map's own type data
KeepTargetOnMove=yes
KeepTargetOnMove.Weapon=-1             ; GetWeapon slot, -1 selects against the target
KeepTargetOnMove.NoMorePursuit=yes     ; yes drops a target that left range while stopped
KeepTargetOnMove.ExtraDistance=0.0     ; cells added to the measured range; may be negative
```

| Key | Default | Effect |
| --- | --- | --- |
| `KeepTargetOnMove` | `false` | a Move keeps the TarCom when the target is still close enough to attack |
| `.Weapon` | `-1` | the weapon slot the per-turn check measures; `-1` selects against the target |
| `.NoMorePursuit` | `true` | `false` queues Attack when a stopped Guard would otherwise drop the target |
| `.ExtraDistance` | `0` | cells added to the measured weapon range; a negative value narrows it |

The Move hook keeps the target only when the event carries no target object,
the actor is a Unit, its TarCom is non-null and `IsCloseEnoughToAttack` accepts
that TarCom with the currently selected weapon. The order still writes the
destination and still queues Move; only the target clearing and the
open-topped target copy are skipped. It never checks whether the Unit can fire
while moving.

Each `UnitClass::AI`, after FootClass::AI, the per-unit latch asks the
configured weapon's range again. A target outside that range clears the TarCom
and the latch. If the Unit has stopped on Guard and `NoMorePursuit=no`, it
queues Attack instead, so the Unit resumes pursuit. A target that expires or
a type that switches the feature off clears the latch. A mission outside Move
and Guard leaves it untouched, as Phobos does; the next Unit MegaMission
(AreaGuard excepted) clears it unless that order keeps the target again. Move
and Guard only keep it while the target remains reachable.

## Where VERA20K owns it

- `rules/object_type.rs` and `rules/object_type/reader.rs`: the four
  `TechnoTypeExt::KeepTargetOnMove` fields, read from the type's section in
  Phobos' order (`Body.cpp:1167-1170`) through `phobos_read`: `read_bool`,
  `read_int`, `read_bool`, `read_phobos_leptons`. The last one converts cells to
  leptons through the native `ftol` path.
- `rules/ruleset/config_hash.rs`: the multiplayer rules digest names the types
  that author `KeepTargetOnMove`, with the three settings that change its
  outcome. Stock worlds and types without the key do not change the digest.
- `sim/game_entity.rs` and `sim/game_entity/wire.rs`: the per-Unit latch,
  constructor false and `#[serde(default)]`. `sim/snapshot/migration.rs`
  records the new field as absent from every earlier save, where it reads as
  the constructor false.
- `sim/world/world_commands.rs`: the Move event's hook at `0x004C7462`, before
  the native target setter `0x004C7467` and the open-topped tail at
  `0x004C749D`. A hit writes the destination itself and returns, as Phobos'
  jump to `0x004C74C0` does.
- `sim/world/keep_target_on_move.rs`: `UpdateKeepTargetOnMove`
  (`src/Ext/Unit/Body.cpp:106-158`) and its `UnitClass::AI` call at
  `0x00736480`, placed after `0x0073647B call 0x004DA530` (FootClass::AI) and
  before the Unit body's second Ready/Commence.
- `sim/combat/in_range.rs`: `in_range_with_weapon` reuses the ordinary
  source/target/InRange owner with a caller-chosen weapon record, which is how
  `ExtraDistance` widens the test without forking the range rules.

## Compatibility notes

- Phobos adds `ExtraDistance` directly to the `WeaponType` record's `Range`.
  VERA clones the record for the check and uses `saturating_add`, so a mapped
  INI value large enough to overflow clamps instead of wrapping into a sentinel.
  Values a map can legitimately use are identical.
- The initial hook uses VERA's `CanFireAtTarget` owner (`0x006F7780`, selected
  weapon plus InRange, no legality). It is the same gate Phobos reaches through
  `IsCloseEnoughToAttack`, and it deliberately asks no moving-fire ability.
- `.Weapon` above the Unit's slot count finds no record and asks no range, as
  Phobos' null `GetWeapon` branch does; the latch is kept.
