---
layout: default
title: "Optional Phobos radar invisibility by house"
lang: en
---

# Optional Phobos radar invisibility by house

`RadarInvisible=` hides a type's live radar pixels, but stock always hides them
from every house except the owner and the owner's allies. This Phobos key names
the houses that stay blind to it: `enemies` keeps it hidden from enemies only,
`none` shows it to everybody, and so on. It runs in every build: the key in the
rules, the mode or the map turns Phobos on for the game
([the Phobos switch](phobos.md#the-phobos-switch)).

```ini
[SOMETECHNO]                    ; TechnoType
RadarInvisible=yes              ; required: without it the key has no effect
RadarInvisibleToHouse=enemies   ; none, owner/self, allies/ally, team,
                                ; enemies/enemy, others, all
```

The value is a comma-separated list of houses; each token adds one:

- `owner` / `self`: the object's own house, so the owner loses the dot too.
- `allies` / `ally`: houses allied with the object's owner.
- `team`: `owner` and `allies`.
- `enemies` / `enemy`: every house that is neither the owner nor allied.
- `neutral`: houses whose rules set `MultiplayPassive=` (the game's neutral and
  special houses); Phobos asks this before the alliance test.
- `others`: `allies` and `enemies`, every house except the owner.
- `all`: every house, including a neutral house.
- `none`: no house, so the pixels are always drawn.

`enemies` is the default when no rules pass supplies a readable value, which is
how stock `RadarInvisible` plays. `<default>` clears the value; an empty pass
keeps it and an unknown token is ignored.

The test is asked from the object's owner towards the viewing player, as
Phobos' `EnumFunctions::CanTargetHouse(flags, pTechno->Owner,
HouseClass::CurrentPlayer)` does. Stock's `PlayerPtr->Is_Ally_ByObject` asks
the other way round, so with a one-way alliance the two answers differ; with
the mutual alliances a game sets, they agree. `RadarVisible=` cannot restore
pixels this test hides; the shroud and insignificance tests are unchanged.

Source: `TechnoTypeExt::RadarInvisibleToHouse` (`src/Ext/TechnoType/Body.cpp`,
`Body.h`) reads the key, and `RadarClass_ProcessPoint_RadarInvisible`
(`src/Ext/Techno/Hooks.cpp`) is hooked at `0x655DDD` (six bytes) over
`RenderCellPixel`'s whole `RadarInvisible` test, returning to `0x655E66` for a
hidden pixel and `0x655E19` for the later checks.

## Where VERA20K owns it

- `src/rules/object_type.rs` and `src/rules/object_type/reader.rs` — the
  per-type read (`RadarInvisibleToHouse`), marked as a Phobos input.
- `src/render/radar/tracker.rs` — the live pixel gate that applies it.

## Residuals

- This page covers Phobos' `TechnoType` key. Phobos' separate `TerrainType`
  `RadarInvisible` construction/minimap fix (`TerrainTypeExt` constructor and
  the `CellClass` terrain-color hook) is a different port and is not changed
  here.
- Phobos checks a neutral viewer through `HouseClass::IsNeutral` before the
  alliance test; VERA reads the same `MultiplayPassive=` fact from the viewer's
  house, so `neutral` and `all` hide an object from neutral and special houses.
- The value is read for every `ObjectType` (buildings, infantry, vehicles and
  aircraft); only the live pixel gate consumes it, and the registration and
  discovery paths keep their retail behavior.
