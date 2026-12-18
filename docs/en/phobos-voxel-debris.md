---
layout: default
title: "Voxel debris limits and VoxelAnim water behaviour"
lang: en
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# Voxel debris limits and VoxelAnim water behaviour

This Phobos feature is in every build and switches on with the Phobos switch.
It caps how many VXL debris pieces a TechnoType throws, sets the cadence of a
VoxelAnim's trailer animation, and gives a VoxelAnim its own water landing and
expiry behaviour.

```ini
[TechnoType]                      ; a [VehicleTypes], [AircraftTypes] or
                                  ; [BuildingTypes] entry
DebrisTypes.Limit=                ; boolean, default yes when the paired lists
                                  ; hold more than one entry
DebrisMinimums=                   ; integer list, paired with DebrisMaximums

[VoxelAnimType]                   ; a [VoxelAnims] entry
Trailer.SpawnDelay=               ; game frames, default 2
ExplodeOnWater=                   ; boolean, default no
Warhead.Detonate=                 ; boolean, default no
WakeAnim=                         ; AnimationType list, default [General] Wake
SplashAnims=                      ; AnimationType list, default [CombatDamage]
                                  ; SplashList
SplashAnims.PickRandom=           ; boolean, default no
ExtraShadow=                      ; boolean, read but inert — see below
```

## Debris limits

With the Phobos switch on, the whole typed debris block is Phobos'
replacement of `0x702299`, not the stock selector, whether or not a type
authors any of these keys. The pool is drawn over `MinDebris..=MaxDebris`
(stock tops out one short, at `MaxDebris - 1`).

`DebrisMinimums` is read positionally against `DebrisTypes=`, like
`DebrisMaximums`: entry *n* is the floor for the *n*-th debris type. An index
past the end repeats the last entry, and an empty list means zero; the floor is
not clamped to the cap, so `DebrisMinimums=3` with `DebrisMaximums=1` spans
1..3. Each entry draws `RandomRanged(floor, max(1, DebrisMaximums[n]))`, so a
`0` cap still spans 0..1. An entry that would cross what is left of the budget
throws only the remainder.

`DebrisTypes.Limit` is a Phobos `Nullable<bool>`. An absent key answers
`min(DebrisTypes.Count, DebrisMaximums.Count) > 1`. `yes` ends the block after
**one** pass over the list; `no` restarts at index 0 until the budget is spent,
which is the stock cycling.

Phobos' metallic arm runs only when `[General] MetallicDebris=` holds at least
one entry: an empty list throws nothing and draws nothing, where stock still
spends one draw per surviving piece and drops the out-of-range index. A techno
that dies inside its transport skips the block whole (`pThis->Transporter`):
no pieces and no draws.

VERA20k caps Phobos debris at 4,096 pieces per death and 4,096 selection
attempts so an oversized entry or a run of empty draws cannot stall play.

## Trailer cadence

`Trailer.SpawnDelay` is the number of game frames between `TrailerAnim=`
spawns. Phobos keeps a per-piece timer that starts expired, so the first flight
tick spawns the trailer and each later one lands `Trailer.SpawnDelay` ticks
after the previous. The default 2 reproduces the stock every-other-tick
cadence; 1 spawns it every tick, and a non-positive value reads as 1. The
trailer is created as `GameCreate<AnimClass>(..., 1, 1)` — delay 1 — with the
piece's owner house.

VERA20k derives the phase from the saved lifetime countdown. A meteor
starts with a randomly shortened lifetime, so its first trailer may be offset
by part of an interval.

`TrailerAnim` itself is the stock key: no retail `[VoxelAnims]` section authors
it, so a stock game spawns nothing.

## Water landing

A piece that comes down on water below the deck plays a wake and then a splash,
both at the piece's own coordinate with no height adjustment. When both
are random, the game picks the splash first and plays the wake first.

- `WakeAnim=` lists the wake candidates. A random entry plays
  (`RandomRanged(0, len - 1)`; a single entry costs no draw), meteors included.
  A name with no `[AnimTypes]` entry is dropped at load, so the draw runs only
  over the names that resolved. An empty list keeps the stock rule:
  `[General] Wake=` for a non-meteor, nothing for a meteor.
- `SplashAnims=` replaces `[CombatDamage] SplashList=`. Use `SplashAnims=none`
  to suppress splashes. A missing or blank value keeps the global list and
  `SplashAnims=<default>` restores it. The pick is the
  first entry on water and the last for a meteor, counted over the resolved
  names. `SplashAnims.PickRandom=yes` draws over the list that applies.
- `ExplodeOnWater=yes` skips the wake and the splash. The piece runs its dry
  expiry instead: the warhead, then `ExpireAnim=`, at the same coordinate.

The wake, splash and `ExpireAnim=` inherit the piece's owner house. The
additional `CreateUnit.Owner` and `MakeInfantryOwner` choices and custom
remapping are not implemented for these effects. SHP fallback debris still
uses the stock height offset and carries no owner.

`none` and `<none>` tokens are dropped, so a list written as `WakeAnim=none`
is empty and keeps the stock fallback; an absent key leaves the list empty too.

## Expiry warhead

A dry expiry runs the warhead before `ExpireAnim=`. Plain area damage uses
the piece's owner house and respects the warhead's `Tiberium=` setting. `Warhead.Detonate=yes` releases the warhead whole —
its `AnimList=`, light and damage — instead of the plain area damage plus
flash. It does not require `Bright=yes`; `Bright` only decides whether the
detonation makes a flash. An absent or `no` value keeps the damage-and-flash
path, and the water landing never runs either.

## Ground shadow

`ExtraShadow=` on `[VoxelAnimType]` is read but has no effect, in Phobos and
here: its only consumer is `AnimTypeExt` for `AnimClass::DrawIt @ 0x423365`, so
a VoxelAnim keeps the shadow its model carries.

## Stock behaviour

With Phobos off every key above is read but not applied: the debris block runs
the stock cycling selector with its `MaxDebris - 1` pool top, the trailer keeps
the every-other-tick cadence, water landings keep `[General] Wake` and
`[CombatDamage] SplashList` with their stock first/last picks, an expiry warhead
keeps the plain area damage and flash, and the shadow always draws.

## Native sites

- Debris block: `TechnoClass::ReceiveDamage` `0x00702281`..`0x0070256C`, with the
  typed selector at `0x007022EA`..`0x007023DF` and the SHP arms after it. Phobos
  replaces it from `0x702299` to `0x702572`
  (`src/Misc/Hooks.BugFixes.cpp`).
- VoxelAnim AI: `0x00749F30`, flight `0x0074A7AB`..`0x0074A949`, trailer
  `0x0074A70E`, water landing `0x0074A7EF`..`0x0074A829`, splash
  `0x0074A035`..`0x0074A099`, dry expiry `0x0074A13E`..`0x0074A225`. Phobos'
  expiry hook is `0x74A027` (`src/Ext/VoxelAnim/Hooks.cpp`), with the landing
  shared code in `AnimExt::HandleDebrisImpact`
  (`src/Ext/Anim/Body.cpp`).
- VoxelAnim draw: `VoxelAnimClass::DrawIt @ 0x00749B70`, shadow
  `0x00749CBE`..`0x00749CE8`, body `0x00749DA8`.