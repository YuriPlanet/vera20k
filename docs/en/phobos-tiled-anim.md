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