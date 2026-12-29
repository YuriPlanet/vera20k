---
layout: default
title: "Custom barracks exit cell"
lang: en
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# Custom barracks exit cell

In vanilla, `BuildingClass::GetDockCellForObject` calls
`BuildingClass::FindExitCell` (`0x0044EFB0` / `0x0044EFD8..0x0044F13B`). If the
producer has `GDIBarracks=yes`, `NODBarracks=yes` or `YuriBarracks=yes`, it
tries that flag's fixed cell before the naval, offered and foundation scans:

| Flag | Cell offset from the building's map coordinate |
| --- | --- |
| `GDIBarracks=yes` | `(1, 2)` |
| `NODBarracks=yes` | `(2, 2)` |
| `YuriBarracks=yes` | `(2, 1)` |

Phobos adds a per-building offset. Leaving the key unset keeps every vanilla
branch.

```ini
[BuildingType]                 ; rulesmd.ini, or the map's type data
BarracksExitCell=1,0           ; X,Y offset, omit for vanilla
```

| Key | Default | Effect |
| --- | --- | --- |
| `[BuildingType] BarracksExitCell` | unset (vanilla) | Preferred dock-cell offset from the building's map coordinate |

When the key is set:

- `FindExitCell` tries only `(map_x + X, map_y + Y)`. If the cell is legal
  and the moving object's `IsCellOccupied(..., true)` answers `Move::OK`, the
  search returns it.
- If the cell is illegal or occupied, the search resumes after all three
  stock flag cells (`0x44F13B`) and continues with the naval, offered and
  foundation scans. It does **not** fall back to `GDIBarracks`,
  `NODBarracks` or `YuriBarracks`.
- `BuildingClass::ExitObject`'s Infantry arm adds the type's `ExitCoord` to
  whatever dock the search selected (`0x444B83`), not only to a stock preferred
  cell. The generic and land arms keep their stock `ExitCoord` tests.
- Jumpjet State 1's factory-contact test (`0x54BC99`) sends
  `INotifyProc::Notify(0x117B, 0)` when the contact type has
  `BarracksExitCell=` set, even if it has none of `WeaponsFactory=`,
  `GDIBarracks=`, `NODBarracks=` or `YuriBarracks=`.

The value is a `Point2D`: both integer tokens must parse for the key to take
effect. `<default>` and `none` clear it. The key is read only from a
`[BuildingType]` section; a same-named key on another type is ignored and does
not enable Phobos. `[General] Phobos=no` and the player's Phobos setting keep
the vanilla behavior.

Native hooks: `BuildingClass_FindExitCell_BarracksExitCell` `0x44EFD8`
(`SkipGameCode 0x44F13B`, `ReturnFromFunction 0x44F037`);
`BuildingClass_ExitObject_BarracksExitCell` `0x444B83`
(`SkipGameCode 0x444C7C`);
`JumpjetLocomotionClass_Ascending_BarracksExitCell` `0x54BC99`
(`Continue 0x54BCA3`).

## Vehicles stuck in a War Factory

Phobos also gets vehicles out of a land War Factory (`WeaponsFactory=yes`,
`Factory=UnitType`). Neither rule has a key: they play whenever Phobos is on.

- A War Factory that is still going up lets no vehicle out (`0x004444A0`). A
  finished vehicle leaves through an idle War Factory of the same type, or waits.
  The original puts it into the unfinished building, where it sticks.
- Every 15 frames a War Factory in Guard, or one waiting to clear its exit,
  looks for a vehicle that never left (`0x00450248`). Its radio contact, if it
  stands still, is let go. Otherwise the factory opens its door again for an own
  vehicle on its exit cell or the cell east of it, and the vehicle drives to the
  front of the bay. In the original, a tank ordered away before the door has
  opened stays inside and obeys no later order. A vehicle still tethered to the
  factory is left alone, as in one captured while its door opens.

VERA20K keeps the first in `sim/production/production_queue.rs` and the second in
`sim/production/factory_ai.rs`.
[Fix Original Gameplay Bugs](original-bug-fixes.md) has its own fixes for an
unfinished and a captured War Factory. With both on, an unfinished factory keeps
its vehicle until it is finished and does not hand it to another one.
