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

This feature is in every build and switches on with the Phobos switch. Six
keys change where crates appear and what the Unit crate gives: crates can be
kept off water, the vehicle ceiling becomes configurable, a buildingless house
can be denied its free MCV, a full-health HealBase receiver stops scattering,
and a drawn goodie can be rerolled. While Phobos plays, the random placer also
samples the scenario's playfield cells uniformly instead of the stock `MapRect`
square.

```ini
[CrateRules]                     ; rulesmd.ini
CrateOnlyOnLand=no               ; boolean, default no
UnitCrateVehicleCap=50           ; integer, default 50; negative = no ceiling
FreeMCV=no                       ; stock boolean; under Phobos absent means yes
FreeMCV.CreditsThreshold=1500    ; integer, default 1500
HealBaseNoScatter=yes            ; boolean, default yes

[UNIT]                           ; a [VehicleTypes] entry
CrateGoodie.RerollChance=0.0     ; double, default 0.0
```

Reading any of `CrateOnlyOnLand`, `UnitCrateVehicleCap`,
`FreeMCV.CreditsThreshold`, `HealBaseNoScatter` or `CrateGoodie.RerollChance`
is a Phobos input and turns Phobos on for that game. `FreeMCV` is the stock
byte and turns nothing on by itself. `[General] Phobos=no` keeps all six keys
from playing, and the launch setting is the outer answer. A save, a replay and
every player in an online match carry the same parsed values with the rules.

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

## `HealBaseNoScatter`

The HealBase arm sends every same-house receiver `Health - Type.Strength`
through `ReceiveDamage(.., C4Warhead=, ..)` (`0x00482C61`). Stock sends zero to
a receiver already at full health, and the damage tail's scatter check then
runs. With this key on, Phobos sends `-1` instead, so a full or overhealed
receiver commits as hit and keeps its position. The default is yes; `no`
restores the stock zero-damage packet. The scatter itself is stock: a Unit at
zero damage runs `TechnoClass::ReceiveDamage`'s SCATTER tail
(`0x00702B47..0x00702D0B`); when the tail's gates admit it (a computer
owner, `[CombatDamage] PlayerScatter=yes`, or the rank's Scatter ability),
it moves to a nearby passable cell. Buildings have no locomotor, so they never
scatter either way.

VERA's stock packet returned `Unaffected` for zero damage and never reached the
scatter tail. The HealBase pickup now runs that tail explicitly when the packet
is zero (the key off, or Phobos off); with the key on the negative packet goes
through the ordinary damage path.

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
after 100,000 draws and returns no type, which leaves the Unit slot's anim and
places no vehicle; a rules file with a 1.0 chance therefore cannot hang a tick.
A valid chance just below 1.0 still succeeds: 0.9999 needs about 10,000 draws
on average.

## Distribution

Phobos replaces the draw itself: it samples a diamond over `MapClass::VisibleRect`
(`MapClass+0xFC`, the map's `[Map] LocalSize=` playfield rectangle) and snaps
with `MapClass::NearByLocation`, so crates spread evenly across the playfield
instead of bunching along the border. VERA samples that same playfield uniformly
while Phobos plays: it draws over the stock `MapRect` square on the Scenario RNG
and rejects any draw outside `IsCellInPlayfield` or without a `CellClass`, which
makes every playfield cell equally likely. The stock sampler instead keeps those
draws and lets the nearby-passable snap pull them back inward, which overweights
the map edge. Stock play keeps the stock draw and RNG stream; a Phobos game's
stream differs from stock and from Phobos' own.

## Residual

VERA achieves uniform playfield placement by rejection sampling over `MapRect`
rather than Phobos' direct `VisibleRect` diamond formula (`(XP + YP) / 2`,
`(YP - XP) / 2`) and `MapClass::NearByLocation` snap. The distribution over
playfield cells is uniform, while the exact RNG stream and snap differ from
Phobos' hook.
