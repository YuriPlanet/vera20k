---
layout: default
title: "Tiled animation spacing and alignment"
lang: en
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# Tiled animation spacing and alignment

Read when Phobos plays in the game. With Phobos off, `Tiled=yes` animations keep
the stock geometry.

In `artmd.ini`:

```ini
[Animation]                       ; AnimationType
Tiled.Interval=0                  ; integer pixels; 0 or negative keeps stock height
Tiled.AlignToCenter=no            ; boolean, default no
CustomPalette=                    ; AnimType palette file name, e.g. axes~~~.pal
```

## Tiled.Interval

A stock `Tiled=yes` SHP animation repeats its frames up the screen. The vertical
spacing is the height of frame 0's non-transparent pixel rectangle
(`SHPStruct::GetFrameBounds`). Phobos `Tiled.Interval=` (`0x00423654`, following
the Tiled arm at `0x00423644`) replaces that height with the integer number of
pixels when the value is greater than 0. Zero and negative values keep the
stock frame-0 rectangle height. The custom spacing is used by the row loop and
by the alignment offset below; the horizontal draw position, per-frame SHP
offset, culling against the viewport and tile draw order are unchanged.

The branch is native's SHP `Tiled` arm. Other animation shapes (voxels and
non-tiled animations) do not read this key; the hook only runs after native has
entered the SHP tiled loop.

## Tiled.AlignToCenter

`Tiled.AlignToCenter=yes` (`0x00423660`) changes where the repeated column sits
relative to the draw point. Stock places the first tile half a spacing above
the draw point (SHP bottom-centre alignment) and falls `h/2 + h` in Z for each
next row. With `yes`, the first row starts at the draw point itself (the
canvas-centre position) and each next row falls only `h` in Z, where `h` is
the effective spacing after `Tiled.Interval=`. Per-frame offsets and horizontal
placement stay as authored; attached and free animations use the same tiled
drawing path.

The two keys are independent: `Tiled.Interval=` changes the spacing and
`Tiled.AlignToCenter=` decides whether the first tile is centred on the draw
point. Both require `Tiled=yes` and the Phobos switch.

## Tiled palette

Phobos `AnimTypeExt::LoadFromINI` reads `CustomPalette=` unconditionally
(`Ext/AnimType/Body.cpp:81`), and `AnimClass_DrawIt_Tiled_Palette`
(`0x004236F0`) replaces the palette convert used by a Tiled animation with
that animation type's custom palette. The hook checks neither the Ares switch
nor `IsVeins=`, so a `Tiled=yes` animation, including `IsVeins=yes`, uses its
loaded `CustomPalette=` with Phobos on and Ares off. When `CustomPalette=` is
unset or its file does not load, the tiled column falls back to `ANIM.PAL`.
Phobos constructs the palette in `PaletteMode::Temperate`
(`Ext/AnimType/Body.h:88`); its `CreateConvert` creates a 53-row convert
(`Utilities/Constructs.cpp:104-108`), the same row count as stock `ANIM.PAL`,
so the tiled PaletteLight stays 53 rows for both stock and custom palettes.
The choice applies only to the Tiled animation type and to the Phobos switch;
the sprite atlas registry and the tiled draw use the same `AnimPalette`
context and custom-palette file, so the draw never asks for a key the registry
did not prepare. The raw `CustomPalette=` name is kept separately from the
Ares custom-palette path: the key does not turn the Phobos switch on by
itself, non-tiled animations keep the Ares/ordinary palette path, and the
atlas entry records whether its pixels were baked through a custom palette.