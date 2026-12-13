---
layout: default
title: "Building radio-link owner sync"
lang: en
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# Building radio-link owner sync

In vanilla, `BuildingClass::ChangeOwner`'s radio-contact block
(`0x00448559..0x004486C8`) sends `NEED_TO_MOVE` (`0x13`) to each linked unit.
A contact that answers `ROGER` (`1`) is taken along when the building has
`WeaponsFactory=yes` or the contact is at its dock coordinate; the other
contacts get `RUN_AWAY` (`0x17`) and `OVER_OUT` (`3`). This covers aircraft
parked at an airbase, a product still inside a war factory, a vehicle on a
repair depot, a ship in a shipyard, and a unit inside an `Armory=yes` building.

Phobos adds a global switch and a per-building override:

```ini
[General]
BuildingRadioLink.SyncOwner=true  ; boolean, default true

[BuildingType]
BuildingRadioLink.SyncOwner=      ; boolean, default to [General]
```

| Key | Default | Effect |
| --- | --- | --- |
| `[General] BuildingRadioLink.SyncOwner` | `true` | Whether a building changing owner takes its radio-linked units along |
| `[BuildingType] BuildingRadioLink.SyncOwner` | inherits `[General]` | Per-type override |

`true` keeps the vanilla take-along. With `false`, the hook at `0x4485DB`
returns to `0x4486C8` when a linked unit answers `ROGER`: that contact is
neither taken along nor sent away, and the loop continues with the next
contact. Contacts that did not answer `ROGER`, or that are not `Foot` objects,
are sent away through the native null-target path (`0x4485AA` → `0x65A970`),
which resolves to the first contact slot; with several contacts this can
include an earlier skipped contact. The building then changes owner alone.

Known side effects with `false`, matching Phobos: changing a shipyard's owner
while it repairs a ship can leave the repair animation playing; the repaired
ship can enter the `enter` state, while a vehicle on a repair depot stays in
`sleep`. These are the native code paths that the skipped block normally
clears.

The BuildingType key is read only from a building section; a same-named key on
another type is ignored and does not enable Phobos. `<default>` and `none`
clear the type override. `[General] Phobos=no` and the player's Phobos setting
keep the vanilla behavior.

Native hook: `BuildingClass_SetOwiningHouse_SyncLinkedOwner` `0x4485DB`
(`SkipGameCode 0x4486C8`).
