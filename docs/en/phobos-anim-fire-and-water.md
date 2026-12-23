---
layout: default
title: "Phobos fire child animations and debris water impact"
lang: en
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# Phobos fire child animations and debris water impact

Every VERA20K build contains these Phobos features. Any of the keys below or
`[General] Phobos=yes` turns the game's Phobos switch on. With the switch off,
`Scorch=`/`Flamer=` anims spawn no fire children, the stock bouncer landing
block runs unchanged, and `ExtraShadow=`/`Warhead.Detonate=`/`ExplodeOnWater=`
are ignored.

```ini
[Animation]                                  ; artmd.ini, any AnimType
ConstrainFireAnimsToCellSpots=true           ; boolean
FireAnimDisallowedLandTypes=                 ; nullable LandTypeFlags; default for Scorch: Water,Rock,Beach,Ice; otherwise none
AttachFireAnimsToParent=                     ; nullable boolean; default Scorch=
SmallFireCount=                              ; nullable int; default 1 + Flamer
SmallFireAnims=                              ; AnimType list; default [AudioVisual] SmallFire
SmallFireChances=                            ; float list; default for Flamer: 0.5,1.0; for Scorch: 1.0,1.0
SmallFireDistances=                          ; cell float list; default for Flamer: 0.25,0.625; for Scorch: 0
LargeFireCount=1                             ; integer; default 1
LargeFireAnims=                              ; AnimType list; default [AudioVisual] LargeFire
LargeFireChances=0.5                         ; float list; default 0.5
LargeFireDistances=0.4375                    ; cell float list; default 0.4375
ExplodeOnWater=false                         ; boolean; default no
Warhead.Detonate=false                       ; boolean; default no
WakeAnim=                                    ; AnimType list; default [General] Wake
SplashAnims=                                 ; nullable AnimType list; default [CombatDamage] SplashList
SplashAnims.PickRandom=false                 ; boolean; default no
ExtraShadow=true                             ; boolean; default yes
```

The fire keys replace Phobos `AnimClass::Middle`'s `SpawnFireAnims`
(`src/Ext/Anim/Body.cpp`, hook at `0x00425060`). `FireAnimDisallowedLandTypes`
takes `none` or a comma list of `clear`, `road`, `water`, `rock`, `wall`,
`tiberium`, `beach`, `rough`, `ice`, `railroad`, `tunnel`, `weeds`; an unknown
token keeps the previous value. A `Scorch=yes` anim defaults to disallowing
water, rock, beach and ice; a `Flamer=yes` anim disallows none.

`SpawnFireAnims` copies the Scenario RNG by value at entry: each group's chance roll, animation-list pick and child loop count draw from that local copy, and a flamer's SmallFire and LargeFire groups share it. `GetRandomCoordsNear`, child construction and the random house draw in `SetAnimOwnerHouseKind` keep using the global Scenario RNG.

When a Phobos-enabled anim reaches `AnimClass::Middle` below 30 leptons above
the ground, and the land type of the cell at its absolute coordinate is not
disallowed:

- `Flamer=yes` runs the SmallFire group first and the LargeFire group second.
  A `Scorch=yes` anim without `Flamer=yes` runs only the SmallFire group.
- The group count is `SmallFireCount` (or `1 + Flamer`, i.e. 2 for a flamer
  that leaves it unset) and `LargeFireCount` (default 1). VERA clamps each
  count to 0..64 so malformed values cannot freeze a match.
- Each iteration draws `RandomDouble()` whether the chance comes from the
  authored list or the defaults; a child spawns when `chance >= draw`. Entries
  past the end of `Chances`/`Distances` repeat the list's last entry. A
  distance is in cells (multiplied by 256 leptons) and zero skips both the
  scatter draw and `ConstrainFireAnimsToCellSpots=`; a positive distance calls
  `MapClass::GetRandomCoordsNear` and, when constrained, picks the cell's
  infantry sublocation (`PickInfantrySublocation(..., true)`).
- `SmallFireAnims`/`LargeFireAnims` names that are not declared `[Animations]`
  entries are dropped; no resolved name falls back to `[AudioVisual]
  SmallFire=`/`LargeFire=` (a single animation). An empty resolved list and no
  global fallback spawns nothing.
- Every child is created with draw flags `0x600`, loop count
  `RandomRanged(1, 2)`, the parent's owner house through
  `SetAnimOwnerHouseKind`, and copies of the parent's Phobos invoker and
  invoker house. `AttachFireAnimsToParent` (default `Scorch=`) attaches the
  child to the parent's owner object, if any. `SetAnimOwnerHouseKind` resolves
  the house using the animation's `MakeInfantry`/`MakeInfantryOwner` or
  `CreateUnit`/`CreateUnit.Owner` rules and applies the remap unless
  `CreateUnit.RemapAnim=no`.

The water and debris keys are used by Phobos `AnimExt::HandleDebrisImpact`
(hook at `0x00423CC7`) and the extra shadow hook (`0x00423365`) when a bouncer
or meteor animation lands:

- A landing on dry ground or above the deck, or a water-surface landing with
  `ExplodeOnWater=yes`, applies the animation's `Warhead=` at the stored
  `Location` with `Damage=` as its area damage. With `Warhead.Detonate=no`
  this is plain area damage plus flashbang (`MapClass::DamageArea` and
  `MapClass::FlashbangWarheadAt`) using the landing house as its source; with
  `Warhead.Detonate=yes` it is released whole through
  `WarheadTypeExt::DetonateAt`, independent of `Bright=`. `DetonateAt` receives
  no source house (`nullptr`), so Ares `AffectsOwner`/`AffectsAllies` checks
  cannot spare the landing house's own or allied units; the voxel-debris
  `Warhead.Detonate=yes` path does the same. `ExpireAnim=` is spawned
  afterwards with draw flags `0x2600`, z-adjust 0 and its owner resolved from
  the landing house through `SetAnimOwnerHouseKind` if set.
- A water landing without `ExplodeOnWater=` applies no warhead and no
  `ExpireAnim`. `SplashAnims` absent or `<default>` takes
  `[CombatDamage] SplashList=`; any other value — including `<none>` or a list
  whose names do not resolve — replaces it with the resolved authored list.
  `SplashAnims.PickRandom=yes` draws a random index over that list, otherwise
  a meteor takes its last entry and anything else its first. The splash index
  is drawn before the wake selection.
- `WakeAnim` is a resolved AnimType list; a non-empty resolved list picks one
  entry at random, otherwise a non-meteor plays `[General] Wake=` and a meteor
  plays no wake. Wake and splash spawn at the stored `Location` with draw flags
  `0x600`, first the wake and then the splash, both owned by the landing
  anim's house (`AnimExt::GetOwnerHouse`, falling back to the owner object's
  house when `AnimClass::Owner` is unset) and resolved through
  `SetAnimOwnerHouseKind`.
- `ExtraShadow=no` suppresses the `HasBounce`/`HasExtras` ground shadow drawn
  before the ordinary body. The animation's ordinary `Shadow=` pass is
  unaffected. With Phobos off the shadow is always drawn.