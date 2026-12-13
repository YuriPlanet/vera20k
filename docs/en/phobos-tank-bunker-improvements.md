---
layout: default
title: "Tank bunker improvements"
lang: en
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# Tank bunker improvements

Stock gamemd assumes an even-width tank bunker: the unit turns toward the
building, is force-tracked onto a sub-cell point near the building centre, and
leaves through `EmptyBunker`'s nearby-cell search. Phobos lets odd-width
foundations use the foundation centre directly, exposes the update cadence of
the install machine, and can waive the hard-coded turret, weapon and `Hover`
`SpeedType` admission checks.

```ini
[General]
BunkerStateUpdateDelay=15          ; game frames, default 15

[BuildingType]                     ; rulesmd.ini, or the map's type data
BunkerStateUpdateDelay=            ; optional; defaults to the global value

[VehicleType]
BunkerableAnyway=false             ; skip the static admission checks
```

| Key | Default | Effect |
| --- | --- | --- |
| `[General] BunkerStateUpdateDelay` | 15 | `Mission_Repair` interval while an install state is past Idle and before Bunkered |
| `[BuildingType] BunkerStateUpdateDelay` | global | Per-bunker override |
| `[VehicleType] BunkerableAnyway` | false | With `Bunkerable=yes`, skip the turret, weapon and non-`Hover` `SpeedType` checks |

The odd-foundation path requires the foundation's X and Y sizes to be equal,
such as `2x2` or `3x3`; other shapes are not supported. With an odd width,
`BuildingClass::GetDockCoord` returns the building centre (`0x447BE3`), state 1
does not turn the approaching unit (`0x459069`), and state 2 faces the unit
South and enters `RotateInBunker` once it stops instead of force-tracking it
(`0x459101`). Selling, destroying or unloading such a bunker ejects the occupant
with `GetMapCoords() + (-1, +1)` and `NearByLocation`, then queues Move, without
powering the locomotor or forcing a drive track (`0x4593C7`, `0x4596EC`). The
same unit and building links and the BREAK still follow.

`BunkerableAnyway=yes` only bypasses the static checks. The unit still needs
`Bunkerable=yes`; a parasitized unit and a `Hover` primary Locomotor are still
refused, and the primary Locomotor must be Drive, Walk, Tunnel, Teleport or
Jumpjet. The turretless or `OmniFire=no` vehicle that does enter still turns
inside the bunker. This is Phobos' `0x70FB73` hook, not a general bypass of the
bunker link.

The install machine's state owner is `BunkerRuntime`; `has_odd_foundation`
gates every odd-centre branch on `rules.phobos()`, so unmodified retail data
still plays the stock even-foundation behaviour. The rules digest includes an
effective global delay (when it differs from 15 and a bunker type exists),
per-type delays on bunker types that differ from that global value, and
`BunkerableAnyway` types while a bunker type exists.

`[General] Phobos=no` keeps stock even-foundation docking, stock 15-frame
repair cadence and the stock admission checks. The keys themselves turn the
Phobos switch on when no `Phobos=` key answers.
