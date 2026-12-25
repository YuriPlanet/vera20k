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

Cell palettes take priority over `AltPalette`. When the building's scheme
and the cell palette are both off, a building slot with `AltPalette=yes`
uses `AnimRemapDefaultColorScheme`. The slot has no separate owner or
invoker, so capture and mind control leave that fallback colour unchanged.

## TheaterPalette

With Phobos enabled, `TheaterPalette=yes` selects the terrain palette and
lighting at the tile where the animation appears. Terrain tile animations
default to `yes`. Other animations default to `no`. An explicit setting in
ART overrides that default. This key can activate Phobos in automatic mode.
Set `Phobos=no` in `[General]` to ignore it.

Building slots normally inherit their building's colour scheme because
`ShouldUseCellDrawer` defaults to `yes`. Leaving out `TheaterPalette` or
setting it to `no` preserves that scheme. For example, a power plant can
keep its owner's colours on every frame of `ActiveAnim` with Phobos enabled.
An animation reached through `Next` uses its own palette settings.

### IsVeins and Tiled

`IsVeins=yes` gives both building and free animations the local player's
colour scheme. It takes priority over `TheaterPalette`, explicit colour
remaps, the building's scheme and `AltPalette`. The animation uses the
common brightness of its own tile unless `UseNormalLight=yes` sets the
intensity to 1000.

`Tiled=yes` draws each tile with `ANIM.PAL`, or with `CustomPalette` if
Phobos loaded one. Tiling preserves the brightness selected above.
