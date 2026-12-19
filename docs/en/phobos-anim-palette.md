---
layout: default
title: "Animation palettes and lighting"
lang: en
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# Animation palettes and lighting

These keys are read when Phobos plays in the game (`[General] Phobos=yes`, the
Options setting, or a Phobos-specific key in the game data). With Phobos off,
animations keep the stock palette, lighting and draw order.

In `artmd.ini`:

```ini
[Animation]                         ; AnimationType
AltPalette.ApplyLighting=no         ; boolean, default no
AltPalette.UseInvokerFallback=      ; boolean; unset falls back to [AudioVisual]
TheaterPalette=                     ; boolean; terrain anims default yes, others no
```

In `rulesmd.ini`:

```ini
[AudioVisual]
AnimRemapDefaultColorScheme=        ; [Colors] entry name; default the first entry
AnimRemapUseInvokerFallback=no      ; boolean, default no
```

## AltPalette colour scheme

An `AltPalette=yes` animation draws with the colour scheme of the house that
owns it instead of the first colour scheme, and no longer draws over the fog
of war: Phobos raises the one-row N1 colour scheme convert to 53 rows
(`0x0068C4C4`), so the draw samples the cell's lighting and shroud like the
53-row house scheme. Stock `AltPalette=` behaviour is unchanged while Phobos
is off.

The scheme is chosen in Phobos `AnimClass_DrawIt_AltPalette` (`0x004232E2`):

1. the owning house's `[Colors]` entry, when the animation has a house owner;
2. otherwise, when invoker fallback is enabled, the cached `InvokerHouse`;
   `AltPalette.UseInvokerFallback=` overrides the global
   `[AudioVisual] AnimRemapUseInvokerFallback=no` per animation type;
3. otherwise `[AudioVisual] AnimRemapDefaultColorScheme=`, which defaults to
   the first `[Colors]` entry. Matching is case-insensitive and surrounding
   spaces are trimmed. A blank, unknown or out-of-range name falls back to the
   first entry.

An animation whose explicit `AnimRemap=` or attached building scheme exists
keeps that remap; the AltPalette choice only fills animations that otherwise
have no remap. A house owner with the real `NO_REMAP` scheme (Neutral or
Civilian, for example) keeps `NO_REMAP`; it is not treated as ownerless. Only
an animation with no house owner, after any invoker fallback, uses
`AnimRemapDefaultColorScheme=`. `AltPalette.ApplyLighting=yes` selects Phobos' lit
N53 parity (`+1` in `ColorScheme::Array`); VERA maps it to the grid
colour-scheme RGB profile while the default keeps the neutral profile. Both use
the 53-row convert and the cell's brightness.

The native cell-drawer check (`UseCellLightConvert`, `0x004231FB`) runs before
AltPalette (`0x004232E2`), and `IsVeins` (`0x423122`) runs before both. An
animation that uses the cell drawer keeps that
palette and never selects or reports an AltPalette scheme; its atlas key stays
in the `AnimCell` context with house colour 0. A building-slot animation
has no `AnimClass::Owner`: its constructor (`0x421EA0`, called from
`0x451890`) clears `+0x180`, and neither slot creation nor
`BuildingClass::ChangeOwner` (`0x448260`) calls `SetOwnerHouse`
(`0x424CA0`). It has no invoker either, so AltPalette uses
`AnimRemapDefaultColorScheme=`. Changing the building's owner through a
capture or mind control does not recolour its slot animations. Atlas
pre-registration and the slot draw share one palette-key function, so a
prepared key and a drawn key always agree.

## TheaterPalette

`TheaterPalette=` sets Phobos' `UseCellLightConvert` flag (`AnimClass+0x196`):
the animation draws its palette through the cell's climate/terrain palette
drawer instead of the global `ANIM.PAL`/scheme path. Terrain tile animations
default to `yes` (the Phobos `TileAnimDrawer` hook at `0x47DA74`); non-tile
animations default to `no` (the constructor hook at `0x4226F6`). An explicit
`TheaterPalette=yes` or `no` overrides the default for that animation type,
and the setting is refreshed while the animation runs (`0x424807`). With
Phobos off, only the stock flags apply: tile animations use the cell drawer
and other animations keep `ShouldUseCellDrawer=`.

A building-slot animation is not cell-attached, and `UseCellLightConvert` is
not its own palette choice. Stock's `BuildingClass::PlayAnim` (`0x451A76`
inside `0x451890`) stores the building palette convert in `AnimClass+0xD4`
when `ShouldUseCellDrawer=` is set (default `yes`), and `AnimClass::DrawIt`
selects `+0xD4` at `0x4232A3` whenever `UseCellLightConvert` is clear, ahead
of `AltPalette` (`0x4232E2`). Phobos' constructor hook only writes the flag;
it never clears `+0xD4`. An omitted or `no` `TheaterPalette=` therefore leaves
a stock building slot on its building scheme palette (`AnimScheme` with the
building house colour) instead of `ANIM.PAL`; an explicit `TheaterPalette=yes`
switches it to the cell's LightConvert palette (`AnimCell` with house colour
0) and cell light (`0x423201`).

`IsVeins=yes` is tested before that flag (`0x423122`, `AnimTypeClass+0x355`).
Its arm reads `HouseClass::Player` (`0xA83D4C`) and that house's
`ColorSchemeIndex` (`+0x16054`) to select `ColorScheme::Array[index]`'s
`LightConvert` (`0xB054D4`, `+0x30C`), the local player's full scheme, and
jumps past `UseCellLightConvert`, `+0xD4` and `AltPalette`. Phobos does not
change this arm, so `TheaterPalette=`, `ShouldUseCellDrawer=` and
`AltPalette=` cannot override it. Unless `UseNormalLight=yes`, the intensity
is the draw cell's common scalar (`0x423170`, `Cell+0x10C`); with
`UseNormalLight=yes` it is 1000. Both building-slot and free
(non-building-slot) `IsVeins=yes` animations therefore draw `AnimScheme`
with the local player's house colour, not the building's or animation's
owner. A building-slot animation is not a live AnimClass at atlas preparation, so its
key is registered for every house colour the map holds (and scheme 0 for a
viewer without a colour); free-animation coverage and the atlas check use
`HouseClass::Player`'s current scheme and request a new atlas if the local
player changes.

`Tiled=yes` is tested after all palette arms (`0x423636`,
`AnimTypeClass+0x35B`). Each tile's blit reloads the literal `ANIM.PAL`
Convert (`[0x87F6C0]`) at `0x4236F0` (Phobos hook swaps in `CustomPalette=`
there), so `TheaterPalette=`, `IsVeins=` and `AltPalette=` do not change a
Tiled animation's baked palette: its atlas key is `AnimPalette` with house
colour 0. The palette arm's intensity (`[esp+0x38]`) still reaches the Tiled
blit as `TintColor`, so a Tiled `TheaterPalette=yes` or `IsVeins=yes`
animation keeps that arm's brightness (common scalar unless
`UseNormalLight=yes`).

Atlas pre-registration, atlas coverage and the building-slot and free-anim
draws share the same palette-key and lighting choices for every arm,
including `IsVeins=yes` and its Tiled brightness. The ART key is only read
while Phobos is on; an ART-only `TheaterPalette` key turns the Phobos switch
on, while an explicit `[General] Phobos=no` keeps it dormant.