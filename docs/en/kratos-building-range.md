---
layout: default
title: "Building range"
lang: en
support:
  - extension: Kratos
    state: implemented
    optional: true
---

# Building range

While a building is being placed, Kratos draws a range around its foundation
according to the building type:

```ini
[AudioVisual]
BuildingRange.Mode=LINE
BuildingRange.Color=254,254,254
BuildingRange.Dashed=yes
BuildingRange.SHP=placerange.shp
BuildingRange.ZeroFrameIndex=0

[YARD]
BuildingRange.Mode=SHP
BuildingRange.ZeroFrameIndex=2
```

- `[AudioVisual] BuildingRange.*` holds the global defaults; each building type
  inherits them and then reads the same keys from its own section. Only a
  `BuildingType` reads these keys; placing them in an infantry, vehicle or
  aircraft section has no effect and does not select Kratos on its own.
- `Mode=` accepts `LINE`, `CELL` or `SHP`, parsed from its first letter
  (case-insensitive). The default is `NONE` (nothing drawn); an unrecognised value
  keeps the previous value. `NONE` is only the constructor default and the parser
  does not recognise it, so a type's `BuildingRange.Mode=NONE` cannot turn off a
  globally enabled range. The range covers `Adjacent + 1` cells around the
  foundation; corner cell coordinates wrap as native 16-bit signed `CellStruct`
  values.
- `LINE` draws four lines between the range rectangle's corners. Each corner takes
  the ground height of its cell (height 0 when the cell is absent), shifts by the
  native ±128 lepton corner offset to the grid vertex and projects into the
  tactical view.
- `CELL` draws a diamond outline for every flat cell (`SlopeIndex != 0` cells are
  skipped), taking the cell centre's bridge-deck height when present. It visits
  only valid map cells whose projected centre lies in the tactical view.
- `SHP` draws `SHP=` (default `placerange.shp`, case-insensitive; `none` draws
  nothing and an empty value is treated as absent, keeping the previous name)
  centered in `palette.pal` on every visible valid cell. The frame is
  `ZeroFrameIndex + SlopeIndex + 2`: the flat frame first, then one frame per
  slope. The anchor moves with the cell's signed ground level.
- `Color=` is the `LINE`/`CELL` stroke colour, default `252,252,252` (Kratos'
  `Colors::White` source value; the manual's `254,254,254` packs to the same
  RGB565 word). `Dashed=` defaults to `yes` and uses the native `0x84310C`
  alternating one-pixel pattern; `no` draws a one-pixel solid line.
- The range draws only while a placement preview exists inside the battlefield,
  after the stock PLACE cells and before the Phobos placement ghost. It stays off
  when `RuleSet::kratos()` is off. These keys are Kratos reads and turn Kratos on
  in Auto; customized values join the rules configuration digest while games with
  the defaults keep their previous digest.

RESIDUAL: `LINE`/`CELL` strokes and `SHP` sprites use VERA's world-coordinate paths,
so wheel zoom scales them with the battlefield whereas the original paints on a
fixed-resolution temporary surface. The original subtracts 34 from the temporary
surface rect height while VERA's tactical viewport excludes a 32px bottom strip, so
cells and line endpoints in roughly the bottom 2px band may be clipped differently.
`CELL`/`SHP` visit cells in row-major order; the original's `std::set<CellClass*>`
ordering depends on pointer allocation. `SHP` files are preloaded once per match when
Kratos is active; a missing file logs a warning and that type draws nothing.
Visual-only: no save or simulation state is involved.