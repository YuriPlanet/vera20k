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

Phobos also gets vehicles out of a War Factory (`WeaponsFactory=yes`). These
rules have no key: they play whenever Phobos is on. They follow Phobos
`develop`. Release 0.4.0.2 looked for a stuck vehicle every 15 frames instead.

- A War Factory that is still going up lets no vehicle out (`0x004444A0`). A
  finished vehicle leaves through another idle War Factory, or waits. That one
  must be of the same type. With Ares, any type with the same `Factory=` and
  `Naval=` will do if the vehicle `CanBeBuiltAt` it. The original puts the vehicle
  into the unfinished building, where it sticks.
- When a War Factory has closed its door after an unload, it looks for an own
  vehicle at rest between the door and the exit cell (`0x0044E260`). It opens the
  door again for the one nearest the door, which drives to the front of the bay,
  and then looks again. In the original, a tank ordered away before the door has
  opened stays inside and obeys no later order. With Phobos it comes out, but
  that first order is lost. If the player gives it an order in the very frame the
  factory looks, it waits for the next unload. A Chrono Miner still stays inside:
  its locomotor always reports a destination, so the factory does not count it as
  stuck.
- If the vehicle on its way out stops while it is still tethered to the factory,
  the factory clears the cell in front of the door again and sends it on
  (`0x0044E202`). The original waits for it with the door open.
- The factory moves units away from the cell in front of its door only for a
  vehicle about to drive over it (`0x0044955D`): not once that vehicle has been
  ordered away, and not for a type with `JumpJet=yes` and `BalloonHover=yes`.

A stuck vehicle sent to a repair depot or a refinery links to that building and
refuses the factory's link. As in Phobos, the factory then opens and closes its
door over and over and delivers nothing until the vehicle is ordered to move.

In [RA2 Mode](ra2-mode.md) the rule at `0x0044E202` does not get the vehicle
moving: a factory there lets its vehicle go only to the cell one further out.

A vehicle left inside by a factory captured while its door opens belongs to the
previous owner, and Phobos leaves it there.

VERA20K keeps the first in `sim/production/production_queue.rs` and the others in
`sim/world/techno_ai/building_missions.rs`.
[Fix Original Gameplay Bugs](original-bug-fixes.md) has its own fixes for an
unfinished and a captured War Factory. With both on, an unfinished factory keeps
its vehicle until it is finished and does not hand it to another one.
