---
layout: default
title: "Optional Phobos custom pip sizes and frames"
lang: en
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# Optional Phobos custom pip sizes and frames

This Phobos feature is in every build. Any key below is a Phobos read and opens
that game's Phobos switch. With the switch off, every row keeps gamemd's stock
`pips.shp`/`pips2.shp` frames and its `(4,0)` unit or `(4,2)` building step. With
the switch on, the keys below replace the size, offset and frame of the generic,
ammo, spawn and tiberium rows.

```ini
[AudioVisual]                              ; rulesmd.ini
Pips.Generic.Size=4,0                      ; unit generic step, default 4,0
Pips.Generic.Buildings.Size=4,2            ; building generic step, default 4,2
Pips.Ammo.Size=4,0                         ; unit ammo step, default 4,0
Pips.Ammo.Buildings.Size=4,2               ; building ammo step, default 4,2
Pips.Tiberiums.EmptyFrame=0                ; PIPS frame, default 0
Pips.Tiberiums.Frames=                     ; per-tiberium frames; empty list
Pips.Tiberiums.DisplayOrder=               ; type order; empty list -> 0,2,3,1
Pips.Tiberiums.WeedEmptyFrame=0            ; PIPS frame, default 0
Pips.Tiberiums.WeedFrame=1                 ; PIPS frame, default 1

[SOMETECHNO]                               ; TechnoType
AmmoPipFrame=13                            ; PIPS2 frame, default 13
EmptyAmmoPipFrame=-1                       ; PIPS2 frame, -1 draws no empty slot
AmmoPipWrapStartFrame=14                   ; PIPS2 frame, default 14
AmmoPipSize=                               ; optional X,Y; global ammo step
AmmoPipOffset=0,0                          ; pixels, default 0,0
ShowSpawnsPips=yes                         ; boolean, default yes
SpawnsPipFrame=1                           ; PIPS frame, default 1
EmptySpawnsPipFrame=0                      ; PIPS frame, default 0
SpawnsPipSize=                             ; optional X,Y; global generic step
SpawnsPipOffset=0,0                        ; pixels, default 0,0
```

## Sizes and offsets

`Pips.Generic.Size` replaces the step between consecutive generic pips, and
`Pips.Generic.Buildings.Size` does the same for buildings. The generic step is
shared by the occupant, passenger, passenger-absorber, mind-control, tiberium
and spawn rows; a spawn row uses its own `SpawnsPipSize` first and falls back to
the matching generic size. `Pips.Ammo.Size` and `Pips.Ammo.Buildings.Size` apply
only to a `PipScale=Ammo` row; a TechnoType's `AmmoPipSize` overrides them, using
the building or unit global as its fallback. `SpawnsPipSize` overrides only the
spawn row and inherits the generic size.

The X and Y components are the horizontal and vertical advance after each pip.
`AmmoPipOffset` and `SpawnsPipOffset` move only their own row's first pip, in
pixels. The building/unit choice comes from the object's class, not from its
foundation dimensions. The class anchor and row lift remain the stock ones:
Vehicle `(-15,10)`, Infantry `(-4,10)`, Building `(6,-1)`, with the ammo row
three pixels above its ordinary anchor.

The stock `PipScale=Ammo` row uses PIPS2 frame 13, or frame 12 in a RA2
installation whose `pips2.shp` lacks YR's inserted frame. A custom
`AmmoPipFrame` is used exactly as written in either installation.

## Ammo frames and `PipWrap`

With `PipWrap=0` (or negative), the row draws up to `GetPipMax` slots. Filled
slots use
`AmmoPipFrame`; from the first empty slot on, a non-negative
`EmptyAmmoPipFrame` paints the rest and the stock sentinel `-1` stops the row.
A custom empty frame is therefore the way to draw an outline for an empty
magazine.

With `PipWrap>0`, the row draws exactly `PipWrap` slots instead of `GetPipMax`.
The number of levels is `GetPipMax / PipWrap - 1`; each slot starts at
`AmmoPipWrapStartFrame` and walks back one frame per empty level. A full
magazine takes the top level (`start + levels + 1`); an empty magazine, or one
below the first level, keeps the start frame. A `PipWrap` larger than
`GetPipMax` has no levels and draws the start frame in every slot.

## Tiberium and weed frames

A non-weeder `PipScale=Tiberium` object counts each tiberium type separately:
`amount / Storage * GetPipMax`, rounded half-up, exactly the stock per-type
quantity. Slots are then filled in `Pips.Tiberiums.DisplayOrder` order: every
slot takes one remaining pip of the first type in the order that still has one,
otherwise it takes `Pips.Tiberiums.EmptyFrame`. The order drops duplicate and
out-of-range indices, then appends every missing type in registry order. An
empty order means `0,2,3,1`.

`Pips.Tiberiums.Frames` is indexed by tiberium type. A type beyond the end of
the list, or one whose entry is negative, falls back to frame 5 for type 1 and
frame 2 for every other type; an empty list therefore draws the stock
`2,5,2,2` set for the four retail types. A mod with more types gets frame 2 for
each added type. Phobos itself indexes the SHP even for an out-of-range value
and crashes; VERA treats it as the fallback instead, because external data must
not stop the game.

A `Weeder=yes` unit alternates `Pips.Tiberiums.WeedFrame` for the filled
slots and `Pips.Tiberiums.WeedEmptyFrame` for the rest, using its own tiberium
storage. A `Weeder=yes` building reads the House's `+0x314` weed store instead:
`GetWeedStoragePercentage` divides the store's total by `[General]
WeedCapacity=`, Phobos multiplies by `GetPipMax` and adds 0.5, and the row
uses that count. The building row rides Ares' `0x00709B4E` re-admission of the
Building Tiberium tail; a Refinery/ResourceDestination with `Storage=` also
needs `Refinery.UseStorage=`. Without Ares, stock `0x00709B61` keeps every
Building Tiberium row hidden. VERA models the store in `sim/economy.rs`; the
`Weeder=` unload arm fills it through `GiveWeed` and pays no cash. Retail defines
no `Weeder=yes` building, so only custom data reaches the building row.

## Compatibility notes

- A negative or out-of-range frame is skipped or replaced by the documented
  fallback instead of reproducing Phobos's out-of-bounds SHP index and IE.
- The row length still comes from the stock `GetPipMax` and the display's
  `PIP_ROW_LIMIT`; custom data cannot make the HUD draw an unbounded row.

The keys are retained with the rest of the rules and travel across saves. The
switch is part of that retained state, so a save made with Phobos off keeps the
stock frames and a save made with it on keeps the custom ones.
