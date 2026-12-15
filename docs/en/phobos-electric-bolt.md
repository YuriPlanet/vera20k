---
layout: default
title: "Custom electric bolts"
lang: en
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# Custom electric bolts

This Phobos feature is in every build and switches on with the Phobos switch.
It lets a weapon that fires `IsElectricBolt=` bolts choose which strands are
drawn, the subdivision depth, the lifetime, whether the start follows the
firing point, and the depth adjustment.

```ini
[AudioVisual]
EBoltZAdjust=                     ; integer, default 0
EBoltZAdjust.ClampInitialDepthForBuilding= ; boolean, default yes

[WeaponType]
Bolt.Disable1=                    ; boolean, default no (first arc strand)
Bolt.Disable2=                    ; boolean, default no (second arc strand)
Bolt.Disable3=                    ; boolean, default no (third arc strand)
Bolt.Arcs=                        ; integer, default 8 (0 draws straight lines)
Bolt.Duration=                    ; game frames 1..31, default 17
Bolt.FollowFLH=                   ; boolean, default yes for vehicles, no otherwise
EBoltZAdjust=                     ; integer, default [AudioVisual] EBoltZAdjust
EBoltZAdjust.ClampInitialDepthForBuilding= ; boolean, default the global switch
```

## Strands, arcs and duration

`Bolt.Disable1/2/3` skip one of the three stock strands when drawing the bolt.
Only the drawing is skipped: the geometry, the random draws and the bolt's
lifetime are untouched.

`Bolt.Arcs` sets the number of recursive midpoint subdivisions the stock
subdivision loop makes. `0` (and any negative value) skips subdivision entirely
and draws straight lines; `1..7` perform fewer subdivision levels than stock.
Values above Phobos' fixed 8-entry stack bound are clamped to 8 in VERA20k
instead of writing past the native array.

`Bolt.Duration` is clamped to `1..=31` and converted to the native EBolt
lifetime `1 << (duration - 1)`, so the bolt is drawn for exactly that many
frames before the manager discards it.

## Following the firing point

With `Bolt.FollowFLH=yes`, the bolt re-reads its owner's firing point (including
the stored burst index) every frame. `Bolt.FollowFLH=no` leaves the bolt at its
spawn point. When the key is absent, vehicles default to `yes` and other
technos to `no`. Under Phobos a techno may own several bolts at once; stock
keeps a single bolt slot per unit, and links only live units.

`Bolt.Disable*`, `Bolt.Arcs`, `Bolt.Duration` and `Bolt.FollowFLH` do not apply
to Ares prism-tower relay bolts. An airburst child weapon simulated as an
electric bolt does apply them (and leaves the owner unset, so `FollowFLH` has
nothing to follow).

## Depth adjustment

`EBoltZAdjust` adds to the bolt's screen depth. The weapon's value overrides
`[AudioVisual] EBoltZAdjust`. For a building-created bolt, the stock initial
depth delta is first clamped to zero when `EBoltZAdjust.ClampInitialDepthForBuilding`
is true (the default); setting it to `no` keeps the positive delta. The
adjustment is added afterwards, and a negative adjustment is never clamped.
An airburst bolt simulated from a building owner applies the same clamp to its
own positive adjustment. The weapon key overrides the `[AudioVisual]` switch.