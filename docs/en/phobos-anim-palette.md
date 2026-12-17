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
have no remap. `AltPalette.ApplyLighting=yes` selects Phobos' lit N53 parity
(`+1` in `ColorScheme::Array`); VERA maps it to the grid colour-scheme RGB
profile while the default keeps the neutral profile. Both use the 53-row
convert and the cell's brightness.

## TheaterPalette

`TheaterPalette=` sets Phobos' `UseCellLightConvert` flag: the animation draws
its palette through the cell's climate/terrain palette drawer instead of the
global `ANIM.PAL`/scheme path. Terrain tile animations default to `yes` (the
Phobos `TileAnimDrawer` hook at `0x47DA74`); other animations default to `no`
(the constructor hook at `0x4226F6`). An explicit `TheaterPalette=yes` or `no`
overrides the default for that animation type, and the setting is refreshed
while the animation runs (`0x424807`).

The flag takes precedence over `AltPalette`, explicit remaps and
`ShouldUseCellDrawer`, except that the native `IsVeins=yes` arm keeps its own
higher priority. VERA's existing `IsVeins` palette arm remains a documented
dormant residual; `TheaterPalette` never overrides it.