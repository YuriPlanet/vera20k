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
AltPalette (`0x004232E2`). An animation that uses the cell drawer keeps that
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

`TheaterPalette=` sets Phobos' `UseCellLightConvert` flag: the animation draws
its palette through the cell's climate/terrain palette drawer instead of the
global `ANIM.PAL`/scheme path. Terrain tile animations default to `yes` (the
Phobos `TileAnimDrawer` hook at `0x47DA74`); non-tile animations default to
`no` (the constructor hook at `0x4226F6`), including building-slot animations
whose `ShouldUseCellDrawer=` is `yes`. An explicit `TheaterPalette=yes` or `no`
overrides the default for that animation type, and the setting is refreshed
while the animation runs (`0x424807`). With Phobos off, the stock
`ShouldUseCellDrawer=` choice (default `yes`) still applies. The constructor
hook runs when `0x421EA0` creates the slot animation; nothing later rewrites
it when the building changes owner.

The flag takes precedence over `AltPalette`, explicit remaps and
`ShouldUseCellDrawer`, except that the native `IsVeins=yes` arm keeps its own
higher priority (under Phobos it keeps `ShouldUseCellDrawer=`). VERA's existing
`IsVeins` palette arm remains a documented dormant residual;
`TheaterPalette` never overrides it. The same effective drawer choice is used
when the sprite atlas pre-registers keys and when free animations and
building-slot animations draw, including the combinations
`ShouldUseCellDrawer=no` with `TheaterPalette=yes` and the reverse. The ART key
is only read while Phobos is on; an ART-only `TheaterPalette` key turns the
Phobos switch on, while an explicit `[General] Phobos=no` keeps it dormant.