---
layout: default
title: "Phobos crate improvements"
lang: en
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# Phobos crate improvements

This feature is in every build and switches on with the Phobos switch. Five
keys change where crates appear and what the Unit crate gives: crates can be
kept off water, the vehicle ceiling becomes configurable, a buildingless house
can be denied its free MCV, and a drawn goodie can be rerolled.

```ini
[CrateRules]                     ; rulesmd.ini
CrateOnlyOnLand=no               ; boolean, default no
UnitCrateVehicleCap=50           ; integer, default 50; negative = no ceiling
FreeMCV=no                       ; stock boolean; under Phobos absent means yes
FreeMCV.CreditsThreshold=1500    ; integer, default 1500

[UNIT]                           ; a [VehicleTypes] entry
CrateGoodie.RerollChance=0.0     ; double, default 0.0
```

Reading any of `CrateOnlyOnLand`, `UnitCrateVehicleCap`,
`FreeMCV.CreditsThreshold` or `CrateGoodie.RerollChance` is a Phobos input and
turns Phobos on for that game. `FreeMCV` is the stock byte and turns nothing on
by itself. `[General] Phobos=no` keeps all five keys from playing, and the
launch setting is the outer answer. A save, a replay and every player in an
online match carry the same parsed values with the rules.

## `CrateOnlyOnLand`

The random placer draws a cell, and a drawn Water cell is skipped before any
snapping when this key is on. It applies to the scenario-start crates and to
the replacement crate placed after a pickup. `no` keeps the stock behaviour,
where a water draw places a water crate. Phobos hooks
`MapClass_PlaceRandomCrate_Sampling @ 0x56BD8B`; VERA checks the same key in
its stock map-rectangle sampler.

## `UnitCrateVehicleCap`

The Unit arm is eligible while the house's tracked vehicle count is at most
the cap (`0x00481C27`); above it the pickup pays Money instead. Stock gamemd
hardcodes 50; this key replaces that number. A negative value removes the
ceiling, so the Unit arm is always eligible. The count is the tracked vehicle
total the stock comparison uses (`HouseClass+0x2E8`), not a count per type.

## `FreeMCV` and `FreeMCV.CreditsThreshold`

With the lobby Bases option on, a house with no tracked building, no tracked
first ownable `BaseUnit=` and more than the credit floor is forced onto the
Unit slot, which then grants that base unit. The stock pickup ignores
`FreeMCV=` and uses a 1500 floor. Under Phobos the hook
`CellClass_GoodieCheck_FreeMCV @ 0x481BB8` reads the byte, and Phobos patches
the constructor default to yes (`0x6656B3`), so an absent key still forces the
MCV; `FreeMCV=no` suppresses it. `FreeMCV.CreditsThreshold` replaces 1500, and
the test is strict: exactly the threshold is not enough.

`FreeMCV` alone does not turn Phobos on: a game with no other Phobos key keeps
the stock behaviour, which ignores the byte.

## `CrateGoodie.RerollChance`

After a random vehicle type is drawn, a `CrateGoodie=yes` candidate is rejected
with this probability and the pick draws again
(`CellClass_GoodieCheck_CrateGoodie @ 0x4821BD`). The check is
`chance >= Scenario RandomDouble()`, which draws one extra random number per
drawn goodie; a zero chance never draws and a chance of 1.0 rejects every
goodie. The reroll runs before the BaseUnit gate, so it also spends the draw
for a base unit the same pickup would then refuse. The named `UnitCrateType=`,
the MCV pre-empt and the harvester shortcuts do not roll: they choose a type
without the random loop.

gamemd retries forever when every goodie keeps being rejected. VERA stops
after 1000 draws and returns no type, which leaves the Unit slot's anim and
places no vehicle; a rules file with a 1.0 chance therefore cannot hang a tick.

## Residual

Phobos also replaces the draw itself: it samples a diamond inside the client's
`VisibleRect` and snaps with `MapClass::NearByLocation`, so crates spread more
evenly across what the local player sees. VERA's simulation is headless and
has no client view, so it keeps the stock map-rectangle sampler: X then Y over
`MapRect`, then the stock nearby-passable snap. `CrateOnlyOnLand` applies to
that draw. The difference is the distribution and the RNG stream while Phobos
crate keys are on; stock play is unchanged.
