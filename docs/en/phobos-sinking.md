---
layout: default
title: "Optional Phobos sinking rules"
lang: en
---

# Optional Phobos sinking rules

These keys replace the hardcoded gate that decides whether a dying surface
vehicle sinks, and the five-lepton descent step. They are part of the Phobos
compatibility set: the code is in every build and turns on from the game's data
([the Phobos switch](phobos.md#the-phobos-switch)); any of the keys turns Phobos
on for the game. With Phobos off, a vehicle plays the original gate. With Phobos
on and no `Sinkable=` value, the hook's fallback uses the original type checks
but a strict `Weight > [General] ShipSinkingWeight` comparison.

```ini
[General]
Sinkable=                 ; boolean, unset keeps the original/Phobos type gate
SinkSpeed=5               ; integer leptons per frame
Sinkable.SquidGrab=yes    ; boolean

[SOMEVEHICLE]             ; VehicleType
Sinkable=                 ; boolean, defaults to [General] Sinkable
SinkSpeed=                ; integer, defaults to [General] SinkSpeed
Sinkable.SquidGrab=       ; boolean, defaults to [General] Sinkable.SquidGrab
```

## Sinkable

The original gate is read at `0x00737DE2`: a Unit sinks only when it is
`Naval=yes`, not `Underwater=` or `Organic=`, has
`Weight >= [General] ShipSinkingWeight`, stands on a Water cell, and is not
currently warping in. Phobos replaces the first four type checks with
`UnitTypeExt::Sinkable`; the Water-cell and warping checks remain at
`GoOtherChecks`. Phobos's built-in fallback uses a strict `Weight >`, so a hull
exactly at `ShipSinkingWeight` explodes when Phobos is on but has no sinking
key; the retail gate keeps `>=` when Phobos is off.

`Sinkable=yes` therefore lets a non-Naval or under-weight vehicle use the
sinking lifetime on Water, while `Sinkable=no` sends even a stock deep-draught
ship through `Death_Explosion`. The per-type value wins over `[General]
Sinkable=`; when both are absent, Phobos's strict `Weight >` fallback applies
while Phobos is on, and the retail `>=` gate applies while it is off. The key is
read only from `VehicleTypes`, as in Phobos's `UnitTypeExt`.

## SinkSpeed

`SinkSpeed=` is the number of leptons the hull falls per frame. Phobos's
`UnitClass_Update_SinkSpeed` hook at `0x007364DC` replaces the native five-lepton
subtraction with the type's value; the per-type key wins over `[General]
SinkSpeed=`, and the global default is 5. Aircraft keep the original five-lepton
Aircraft sink step, because the key belongs to `UnitTypeExt`. A negative or
unbounded integer is not clamped, matching Phobos's `Valueable<int>` read.

## Sinkable.SquidGrab

At the Giant Squid cull (`0x00629C67`) the stock path sets `IsSinking=1`,
calls `Destroyed(owner)` and stuns the victim. `Sinkable.SquidGrab=no` instead
deals `Strength` as `C4Warhead=` fatal damage, with the squid as attacker and
its house as the damage house. The ordinary death receiver then decides
whether the victim sinks: `Sinkable=no` explodes, while `Sinkable=yes` on Water
still enters the sinking lifetime. The per-type value defaults to `[General]
Sinkable.SquidGrab=`, whose default is `yes`. Non-Unit victims keep the stock
cull block.

## Where VERA20K owns it

- `rules/object_type.rs` — the three nullable `VehicleType` fields.
- `rules/object_type/reader.rs` — reads them only for `VehicleTypes`.
- `rules/ruleset/general.rs` — the three `[General]` values and their
  defaults.
- `rules/ruleset/config_hash.rs` — adds a non-default sinking fingerprint, so
  an online room cannot mix different values.
- `sim/combat/destruction_effects.rs` — `unit_sinks_on_death`, the per-type
  then global then Phobos/stock fallback gate, followed by the Water/warp
  checks.
- `sim/world/sinking.rs` — the per-frame `SinkSpeed` step for Units.
- `sim/combat/parasite_grapple.rs` — the SquidGrab fatal-damage branch and
  its `C4Warhead` receiver call.

Source: `src/Ext/Unit/Hooks.cpp` hooks at `0x00737DE2`,
`0x007364DC` and `0x00629C67`; `UnitTypeExt::Sinkable`, `SinkSpeed` and
`Sinkable_SquidGrab` in `src/Ext/UnitType/Body.h`; and the `[General]` fields
in `src/Ext/Rules/Body.cpp`.

## Compatibility notes

- `Sinkable=yes` does not make a unit sink on a non-Water cell or while
  warping in; those two native checks stay after the override.
- `SinkSpeed` is not clamped. A negative value raises the hull rather than
  lowering it, as Phobos's raw `Valueable<int>` does.
- The squid-cull branch uses the victim type's `Strength=` as damage and
  `C4Warhead=` exactly as Phobos does; it does not add a separate damage
  source or a second kill record.
