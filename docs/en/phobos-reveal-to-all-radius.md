---
layout: default
title: "Optional Phobos RevealToAll radius"
lang: en
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# Optional Phobos RevealToAll radius

A `RevealToAll=` building shows the current house a circle as it opens. The
original fixes that circle to the building's `Sight=`; this key sets it:

```ini
[NAIRON]                 ; rulesmd.ini, BuildingType
RevealToAll.Radius=2     ; integer, cells; defaults to [BuildingType] Sight
```

The original calls `UpdateSight(0, 0, 1, PlayerPtr, 0)` — radius 0 means
"compute it" — at `0x446816` (`BuildingClass::Place`) and `0x4ADE55`
(`sub_4ADCD0`, the house sight re-walk). Phobos replaces the radius argument
with `BuildingTypeExt::RevealToAll_Radius.Get(pType->Sight)`
(`src/Ext/BuildingType/Hooks.cpp`), so a set value replaces the computed
sight, elevation bonus included, and an absent one passes the raw `Sight=`.
`UpdateSight` keeps the computed sight when the radius is exactly 0
(`0x0070B0A6`). The circle is the game's 256-point one, not the 8-point circle
of the identically named Tiberian Sun flag.

The key is a Phobos rules read, so the key itself selects Phobos unless
`[General] Phobos=no`, the Phobos setting Off, or the master switch keeps it
off ([the switch](phobos.md#the-phobos-switch)). Like Phobos's
`BuildingTypeExt`, it is read only for a `BuildingType`; the same key under a
unit or infantry section neither applies nor selects Phobos.

## Where VERA20K owns it

- `rules/object_type` — the BuildingType read (`RevealToAll.Radius`, a
  `Nullable<int>` through `phobos_read`) and the per-type value.
- `sim/world/house_sight.rs` — the `UpdateSight` radius for the
  `RevealToAll=` reveal and its re-reveal, gated on `RuleSet::phobos()`.

## Compatibility notes

- **Phobos replaces the stock reveal even when the key is absent.** Phobos
  always passes `pType->Sight`, a non-zero radius, so while it plays a
  `RevealToAll=` building's reveal no longer gets the elevation bonus or the
  veteran sight scaling the original's radius-0 path computes. Trigger: any
  Phobos game with such a building on raised ground or owned by a veteran
  house; effect: the circle is the raw `Sight=`; frequency: every open and
  re-reveal of that building; risk: cells the original would show stay
  covered. This is Phobos's own behavior, and the flat, non-veteran test
  cannot observe it.
- The radius is the value passed to `UpdateSight`, so a negative one reveals
  no cells; its exact native map walk is not separately executed.
- A save keeps the admitted footprint (its radius included), like the native
  `+0x254`/`+0x260` cache, and releases that footprint.
