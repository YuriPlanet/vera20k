---
layout: default
title: "Crush tilt and slowdown"
lang: en
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# Crush tilt and slowdown

This Phobos feature is in every build and switches on with the Phobos switch.
It controls how a Drive vehicle tilts while it crushes another vehicle or a
wall, and how far a `MovementZone=CrusherAll` vehicle slows down for that
crush. Phobos also hooks the Ship base rate; VERA's Ship arm is not connected
yet and is listed under Residuals.

```ini
[General]
CrushSlowdownMultiplier=0.2       ; double, default 0.2
SkipCrushSlowdown=false           ; boolean, default false

[VEHICLETYPE]
TiltsWhenCrushes.Vehicles=        ; boolean, defaults to TiltsWhenCrushes=
TiltsWhenCrushes.Overlays=        ; boolean, defaults to TiltsWhenCrushes=
CrushForwardTiltPerFrame=         ; float, default -0.050000001
                                  ; Ships crushing overlays default to -0.02
CrushOverlayExtraForwardTilt=0.02 ; float, default 0.02
CrushSlowdownMultiplier=          ; defaults to [General]
SkipCrushSlowdown=                ; defaults to [General]
```

`TiltsWhenCrushes.Vehicles` replaces the stock `TiltsWhenCrushes=` byte at
the `0x4B1A4B` vehicle-tilt write and gates the `0x741941` per-cell tail. A
false value skips both; a true value writes the authored rate even when the
current rate is nonzero, as the Phobos hook does. `TiltsWhenCrushes.Overlays`
does the same for the `0x4B19F7` / `0x6A108D` base write and gates the
`0x73B05B` extra. An absent type key keeps the stock answer, and with the
Phobos switch off neither key is read.

`CrushForwardTiltPerFrame` is the forward rocking rate written when the crush
tilt starts. It replaces the stock `-0.05` for Drive vehicles. Phobos gives a
Ship crushing an overlay a separate `-0.02` default, but VERA does not yet run
that Ship base arm (see Residuals). `CrushOverlayExtraForwardTilt` is added on
top of the Drive rate after an overlay crush; it defaults to the stock `0.02`.

`CrushSlowdownMultiplier` caps the track speed after a `CrusherAll` vehicle
crosses a vehicle or a wall. The type value falls back to `[General]`, then to
the stock `0.2`. `SkipCrushSlowdown` skips that cap entirely while the crush
slowdown flag is set; it is not the same as setting the multiplier to `1.0`.
The type value falls back to `[General]`, then to false.

With the Phobos switch off, the base tilt rate is still gated by the stock
`TiltsWhenCrushes=` byte, and the per-cell overlay extra is still added
unconditionally, exactly as in the original.

## Native sites

Phobos `UnitClass_PerCellProcess_TiltWhenCrushes` at `0x73B05B` (length 6,
resume `0x73B074`, `src/Ext/Unit/Hooks.Crushing.cpp`) replaces the stock
unconditional `fadd` of `0.02`. When `TiltsWhenCrushes.Overlays` is false it
skips the add; otherwise it adds `CrushOverlayExtraForwardTilt`.

`UnitClass_OverrunSquare_TiltWhenCrushes` at `0x741941` (length 6, resume
`0x74195E`) replaces the stock zero-rate test: with the key enabled it writes
`CrushForwardTiltPerFrame` unconditionally, and with it disabled it skips the
tail. `DriveLocomotionClass_WhileMoving_CrushTilt` hooks `0x4B19F7`
and `0x4B1A4B` (length `0xD`, resumes `0x4B1A04` and `0x4B1A58`), and
`ShipLocomotionClass_WhileMoving_CrushTilt` hooks `0x6A108D` (length `0xD`,
resume `0x6A109A`); both replace the stock `-0.050000001` / Ship `-0.02` write.
VERA currently connects the Drive arm only; the Ship write is a residual. The
hooks replace the stock writes but only gate the tail/extra; VERA adds the
matching `.Vehicles` / `.Overlays` gate to the Drive base write too, so a false
key means that scenario does not tilt at all (see Residuals).

`DriveLocomotionClass_WhileMoving_CrushSlowdown` at `0x4B1150` (length 9,
resume `0x4B116B`) and `ShipLocomotionClass_WhileMoving_CrushSlowdown` at
`0x6A0813` (length `0xB`, resume `0x6A082E`) replace the stock `min` against
`0.2` with `CrushSlowdownMultiplier`. `SkipCrushSlowdown` hooks `0x4B1146` and
`0x6A0809` (length 6), each returning `origin + 0x3C` (`0x4B1182` and
`0x6A0845`) so the cap store is skipped while the Foot flag stays set.

## Where VERA20K owns it

- `rules/ruleset/general.rs` — the two `[General]` values.
- `rules/object_type.rs`, `rules/object_type/reader.rs` — the per-vehicle
  nullable values.
- `rules/object_type/queries.rs` — the effective keys and stock fallbacks.
- `rules/ruleset/config_hash.rs` — the general and per-type values enter the
  multiplayer rules digest.
- `sim/rocking/rocking_state.rs`, `sim/entity_store/rocking.rs` — the stock rate
  writer and the extra add.
- `sim/movement/per_cell.rs` — the per-cell vehicle and overlay tilt writes,
  and the stock-unconditional extra.
- `sim/movement/track_host.rs` — the base tilt write and rate selection.
- `sim/movement/drive_locomotion.rs`, `sim/movement/track_speed.rs` — the
  authored slowdown cap and the skip branch.

## Residuals

- VERA20K refuses a non-finite `CrushSlowdownMultiplier`, and one outside
  `0.0..=1.0`, falling back to `0.2`. Phobos reads the raw double, so a value
  above `1.0` or below `0.0` behaves differently there; the clamp keeps bad
  map data from inverting the speed.
- The Ship base arm `0x6A108D` is not connected: `track_host`'s base tilt
  write runs only for a paid Drive placement. Ship per-cell tails and the
  overlay extra still read the keys; only the Ship base `-0.02` write is
  missing. Phobos's Ship hook has no execution oracle in the fixtures yet.
- Phobos's own hooks do not gate the base `0x4B19F7` / `0x4B1A4B` /
  `0x6A108D` writes: they only gate the `0x73B05B` extra and replace the
  `0x741941` tail. VERA applies `.Overlays` and `.Vehicles` to those base
  writes as well, so a false key means "does not tilt" as the key is
  documented. This differs from stock Phobos only when the key contradicts
  the stock `TiltsWhenCrushes=` byte.
- The keys are read on VehicleTypes only. The Mech and infantry crush paths
  keep their own stock tilt writer.
- Without Phobos, the `0x741941` per-cell tail still writes the stock `-0.05`
  from zero/NaN regardless of `TiltsWhenCrushes=`, as the original does.
- `SkipCrushSlowdown` is consulted only while Foot+6B5 is set. Other braking
  and acceleration branches still run their stock arithmetic.
