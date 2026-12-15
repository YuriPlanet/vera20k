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
DebrisTypes.Limit=                ; boolean, default yes when DebrisMaximums
                                  ; carries more than one entry
DebrisMinimums=                   ; integer list, paired with DebrisMaximums

[VoxelAnimType]                   ; a [VoxelAnims] entry
Trailer.SpawnDelay=               ; game frames, default 2
ExplodeOnWater=                   ; boolean, default no
Warhead.Detonate=                 ; boolean, default no
WakeAnim=                         ; AnimationType list, default [General] Wake
SplashAnims=                      ; AnimationType list, default [CombatDamage]
                                  ; SplashList
SplashAnims.PickRandom=           ; boolean, default no
ExtraShadow=                      ; boolean, default yes
```

## Debris limits

`DebrisMinimums` is read positionally against `DebrisTypes=`, exactly like
`DebrisMaximums`: entry *n* is the floor for the *n*-th debris type, and an
entry the list does not carry reads as zero. With `DebrisTypes.Limit=yes` the
block makes **one** pass over the list. Each entry draws a count in
`[DebrisMinimums[n], DebrisMaximums[n]]`, an entry that would cross what is left
of the budget throws only the remainder, and the pass then ends — the stock
restart never runs, so a type cannot throw more of one entry than its pair
allows.

`DebrisTypes.Limit` is a Phobos `Nullable<bool>`: an absent key answers
`DebrisMaximums` having more than one entry, which keeps a stock one-entry type
on the stock cycling selector. A type that authors the key turns the behaviour
on or off regardless of the list length.

With the limit off, the stock selector runs unchanged: one `Random__Next()` per
visit, `|next| % (DebrisMaximums[index] + 1)` pieces, and a restart at the end
of the list until the budget is spent. `DebrisMinimums` is not read on that
path.

## Trailer cadence

`Trailer.SpawnDelay` is the number of game frames between `TrailerAnim=`
spawns while the piece is in flight. The default 2 is the stock every-other-tick
cadence; a larger value spaces the trail out and 1 spawns it every tick. A
non-positive value is read as 1.

`TrailerAnim` itself is the stock key: no retail `[VoxelAnims]` section authors
it, so a stock game spawns nothing.

## Water landing

A non-meteor piece that lands on water below the deck plays its wake and then a
splash; a `IsMeteor=yes` piece plays the splash alone. Three keys change that:

- `WakeAnim=` replaces `[General] Wake=` for this type. A multi-entry list
  picks one entry at random; a single entry needs no draw and an unauthored
  list keeps the general wake.
- `SplashAnims=` replaces `[CombatDamage] SplashList=` for this type. With
  `SplashAnims.PickRandom=no` the last entry plays; `yes` picks one entry at
  random. An unauthored list keeps the stock pick: `SplashList[0]` for water and
  the last entry for a meteor.
- `ExplodeOnWater=yes` skips the wake and the splash entirely. The piece runs
  its dry expiry instead: `ExpireAnim=`, its area damage and its light.

`none` and `<none>` tokens are dropped, so a list written as `WakeAnim=none`
is empty and keeps the stock fallback; an absent key leaves the list empty too.

## Expiry warhead

`Warhead.Detonate=yes` changes only a `Bright=yes` expiry warhead. Instead of
the plain area damage plus flash the dry expiry normally produces, the warhead
is detonated in full at the expiry coordinate: its `AnimList=`, its light and
its damage all run once. A warhead without `Bright=yes` keeps the stock
damage-and-flash path, and an absent or `no` value keeps it for every warhead.

## Ground shadow

`ExtraShadow=no` stops the piece drawing its ground shadow (`0x00749CBE`
through `0x00749CE8`). The default `yes` keeps the stock shadow, so only an
authored `no` changes what is drawn. The body, its palette and its blend are
untouched.

## Stock behaviour

With Phobos off every key above is read but not applied: the debris block runs
the stock cycling selector, the trailer keeps the every-other-tick cadence,
water landings keep `[General] Wake` and `[CombatDamage] SplashList`, an expiry
warhead keeps the plain area damage and flash, and the shadow always draws.

## Native sites

- Debris block: `TechnoClass::ReceiveDamage` `0x00702281`..`0x0070256C`, with the
  typed selector at `0x007022EA`..`0x007023DF` and the SHP arms after it.
- VoxelAnim AI: `0x00749F30`, flight `0x0074A7AB`..`0x0074A949`, trailer
  `0x0074A70E`, water landing `0x0074A7EF`..`0x0074A829`, splash
  `0x0074A035`..`0x0074A099`, dry expiry `0x0074A13E`..`0x0074A225`.
- VoxelAnim draw: `VoxelAnimClass::DrawIt @ 0x00749B70`, shadow
  `0x00749CBE`..`0x00749CE8`, body `0x00749DA8`.