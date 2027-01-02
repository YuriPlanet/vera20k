---
layout: default
title: "Chronosphere teleport and movement"
lang: en
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# Chronosphere teleport and movement

Phobos splits the Chronosphere's presentation and movement delays from
`[General]` into per-type settings, lets a building choose which sparkle
positions it draws, and reads animation lists instead of a single name.

```ini
[General]
ChronoSparkleDisplayDelay=24          ; frames between sparkles
ChronoSparkleBuildingDisplayPositions=occupantslots
ChronoSpherePreDelay=60               ; frames before the warp
ChronoSphereDelay=0                   ; extra frames after it

[VehicleTypes]
0=HTNK
[HTNK]
ChronoSpherePreDelay=12
ChronoSphereDelay=3
WarpOut=WOUT1,WOUT2                   ; one is chosen at random
WarpIn=WIN1
Chronoshift.WarpOut=COUT
Chronoshift.WarpIn=CIN
WarpAway=AWAY
ChronoTrigger=no
ChronoDistanceFactor=10
ChronoMinimumDelay=4
ChronoRangeMinimum=2
```

## Behaviour

`ChronoSparkleDisplayDelay` replaces the stock 24-frame cadence for the
warp-out and warp-in sparkles of units, infantry, aircraft and buildings. VERA
clamps a non-positive authored value to one frame, so it draws every frame
instead of dividing by zero.

`ChronoSparkleBuildingDisplayPositions` is a comma list of `building`,
`occupants`, `occupantslots` and `all`. `occupantslots` (the default) draws one
sparkle per `MaxNumberOccupants` slot; `occupants` uses the current garrison
count; `building` adds the building's own centre sparkle; `all` is every
position. An unknown token refuses the whole value and keeps the previous one.
A building with no occupied slots still draws at its centre. With Phobos off
the stock rule stays: every slot when the type has occupants, the building
otherwise.

`MuzzleFlashX` positions are read through 64 indices so an occupied building
can use slots above the stock ten. A `MaxNumberOccupants` above 64 keeps the
first 64 slots.

`ChronoSpherePreDelay` replaces the stock 60-frame state-0 timer
(`0x7197E4`). `ChronoSphereDelay` is an additional freeze after the state
machine's final state (`0x719BD9`), counted down once per frame before the
object's AI. A type key overrides the global one; with Phobos off the stock
values (60 and 0) apply. Only a Chronosphere superweapon warp takes this
freeze; a reinforcement does not, and the new value is
`max(remaining, configured)` so a pending delay is never shortened.

The warp animation keys are lists. `WarpOut` covers an ordinary Teleport
departure, `WarpIn` an ordinary arrival, `Chronoshift.WarpOut`/`.WarpIn`
override them for a Chronosphere superweapon warp, and `WarpAway` overrides
Ares' warhead animation for a Temporal erasure. A non-empty list contributes
one entry; a one-entry list has equal bounds and consumes no random draw. An
empty list falls back to the global
animation without a draw; a token that names no `[Animations]` entry is
dropped from the list before the random pick, matching Phobos
`AnimTypeClass::Find`. With Phobos on, an arrival without a type list
uses `[General] WarpIn=`, while stock keeps using `WarpOut=`.

`ChronoTrigger`, `ChronoDistanceFactor`, `ChronoMinimumDelay`,
`ChronoRangeMinimum` and `ChronoDelay` are per-type overrides of the same
`[General]` keys for Teleport movement. They are read only with Phobos on.

## Native locations

- `TeleportLocomotionClass::Process @ 0x007192F0`: state 0 timer
  (`0x7197E4`, ECX `0x3C`), state 3's `ChronoDelay` write (`0x719973`), state
  5's arrival animation (`0x719B1E`) and state 7's warp latch (`0x719BD9`).
- `0x7193F6`/`0x719742` are the ordinary `WarpOut`/`WarpIn` animation sites;
  `0x719827`/`0x719B1E` are the Chronoshift variants; `0x71A8BD` is WarpAway.
- Building sparkles: `0x4403D4..0x44055D` (slot loop, `MuzzleFlash` lookup and
  center Coordinates). Foot and aircraft sparkle delays: `0x736234`,
  `0x51BAFB`, `0x414C0B`.
- Phobos `src/Ext/Building/Hooks.cpp` implements the position flags;
  `src/Ext/TechnoType/Hooks.Teleport.cpp` implements the delay hooks.

## Where VERA20K owns it

- `src/rules/ruleset/general.rs` — the four `[General]` keys and the enum
  parser.
- `src/rules/object_type.rs`, `src/rules/object_type/reader.rs` — the type
  overrides and animation lists.
- `src/rules/object_type/queries.rs` — `chrono_*` and `warp_*_anims` queries,
  each gated on `rules.phobos()`.
- `src/rules/art_data.rs` — `MuzzleFlash0..63`.
- `src/sim/temporal.rs` — `sparkle_period`, foot/building sparkles, WarpAway.
- `src/sim/movement/teleport_movement.rs` — `ChronoDelay`,
  `teleport_warp_anim`.
- `src/sim/movement/teleport_chrono.rs` — pre/post delays and type
  `ChronoDelay`.
- `src/sim/game_entity.rs` — the `seldom.warp_in_extra_delay` slot, a
  `WarpInExtraDelay` owned by `src/sim/movement/teleport_state.rs`.
- `src/rules/ruleset/config_hash.rs` — `phobos-chrono-teleport-v1` covers all
  of the above.
- `src/sim/snapshot/migration.rs`, `src/sim/snapshot/early_columns.rs` — the
  `PHOBOS_CHRONO_TELEPORT` (`0xCC1705D7`) migration fills the freeze countdown
  with zero for every earlier writer, which is how those matches resumed.

Regression tests: `phobos_type_chrono_keys_override_general`,
`phobos_warp_animation_lists_and_chrono_sparkle_positions`,
`phobos_type_warp_anim_lists_drive_both_ends_of_a_relocation`,
`phobos_extra_warp_in_delay_freezes_then_releases`,
`nonpositive_chrono_sparkle_delay_is_one_frame`,
`muzzle_flash_positions_read_past_the_stock_ten_slots`, and the frozen player
save `phobos-chrono-teleport.sav`.

## Compatibility notes

- State 5's separate `WarpOut` construction after the arrival animation
  (`0x719B7C`) is not emitted; VERA still draws one warp animation per
  departure or arrival.
- `MuzzleFlashX` indices above 63 are ignored. No retail or Phobos-documented
  type sets `MaxNumberOccupants` that high.
- The building-centre sparkle uses the foundation centre for every structure;
  Phobos' `GetCenterCoords` virtual is not otherwise ported.
- `ChronoSphereDelay` freezes the AI through `ai_frozen`, blocks incoming
  damage absorption/immunity through `is_warping_out`, and makes the object
  untargetable/unfireable in the shared fire-error world gate; readers outside
  those paths still see only the stock `is_warped_out` status.
