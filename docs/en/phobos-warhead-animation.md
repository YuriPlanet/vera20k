---
layout: default
title: "Optional Phobos warhead animation enhancements"
lang: en
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# Optional Phobos warhead animation enhancements

This Phobos feature runs in every build. It reads the warhead animation keys
when Phobos plays in the game: `[General] Phobos=yes`, or a key in the game
data. A stock game, or `[General] Phobos=no`, keeps the original one-animation
selection and placement.

In `rulesmd.ini`:

```ini
[General]
CreateAnimsOnZeroDamage=false      ; boolean, per-warhead fallback
Conventional.IgnoreUnits=false     ; boolean, per-warhead fallback

[AudioVisual]
WarheadAnimZAdjust=-15             ; integer, per-warhead AnimZAdjust fallback

[Warhead]                          ; WarheadType
AnimList.PickRandom=false          ; boolean
AnimList.CreateAll=false           ; boolean
AnimList.CreationInterval=0        ; integer, >0 enables the gate
AnimList.ScatterMin=               ; float, cells; unset keeps the -1 lepton sentinel
AnimList.ScatterMax=               ; float, cells; same
SplashList=                        ; Animation list; absent inherits [CombatDamage] SplashList
SplashList.PickRandom=false        ; boolean
SplashList.CreateAll=false         ; boolean
SplashList.CreationInterval=0      ; integer, >0 enables the gate
SplashList.ScatterMin=             ; float, cells; unset keeps the -1 lepton sentinel
SplashList.ScatterMax=             ; float, cells; same
CreateAnimsOnZeroDamage=           ; boolean; absent falls back to [General]
Conventional.IgnoreUnits=          ; boolean; absent falls back to [General]
PlayAnimAboveSurface=false         ; boolean
PlayAnimUnderground=true           ; boolean
AnimZAdjust=                       ; integer; absent falls back to [AudioVisual] WarheadAnimZAdjust
```

An omitted `ScatterMin` or `ScatterMax` keeps Phobos' `-1` lepton sentinel.
When the other bound is set, the native range includes that sentinel; it is
not replaced by `0`.

The keys are read at the end of the WarheadType body. `SplashList=` follows
Phobos' nullable vector: absent or `<default>` inherits the global
`[CombatDamage] SplashList`; a present value replaces it. When the rules are
loaded, its names are matched case-insensitively against the final layered
`[Animations]` registry, rewritten to the registry spelling and stripped of
unknown or blank names; a present value that resolves to no registered
animation stays a present, empty list instead of falling back. This also keeps
unregistered spelling out of the multiplayer rules digest. The global
`[CombatDamage] SplashList` uses the same loaded naming.

`select_with_context` owns the choice:

- `CreateAnimsOnZeroDamage` lets a zero-damage packet continue to animation
  selection; without it a zero packet returns no animation.
- A water cell, a `Conventional=yes` warhead and a non-structural bridge cell
  take the splash list. `SplashList.PickRandom` draws one entry; otherwise the
  damage band chooses the entry, as the stock global list does.
  `Conventional.IgnoreUnits` makes the first ground-layer naval unit on the
  water cell stop counting as land for this test, so a ship hit uses the splash
  list instead of the land `AnimList`.
- `AnimList.PickRandom` draws one entry instead of the damage band. Unlike
  `EMEffect=yes`, it does not stop an `Inviso=yes` projectile from locking a
  moving target.
- `CreateAll` expands the relevant list into every entry and ignores the
  selected entry; an expanded empty list creates nothing.

`bullet_effects` owns construction. It raises the animation to the cell floor
when `PlayAnimAboveSurface=yes`, drops it below the floor when
`PlayAnimUnderground=no`, applies `AnimZAdjust` (falling back to
`[AudioVisual] WarheadAnimZAdjust`; an explicit `AnimZAdjust=0` is not unset —
it overrides the global with zero and uses the animation's own art `ZAdjust`),
and then handles each list entry in
Phobos' order: scatter the coordinates by `ScatterMin..ScatterMax` cells,
construct the animation (the constructor consumes the Scenario RNG for
`RandomRate=`, bouncer and meteor draws), and only then select the owner House
(`SetAnimOwnerHouseKind`, including random owner draws). Every `CreateAll` entry
repeats this scatter → construct → owner sequence, keeping the Scenario RNG
sequence identical to Phobos. With
neither bound set, an `Inviso` bullet scatters 32 leptons (0.125 cell) and
any other animation does not scatter. `CreationInterval` gates the whole tail
before any list expansion: a positive
interval keeps one counter per firing Techno, shared by every interval-bearing
warhead that Techno fires, or one counter per warhead type when the bullet has
no live Techno owner. The counter resets to the interval and creates when it is
non-positive; otherwise it decrements and skips the detonation. A zero or
negative interval always creates. The counters — one per firing Techno,
shared by its interval-bearing warheads, and one per warhead type when no live
Techno fires — are saved with the object and world and resume after load; an
older save without them starts both at zero, so its first interval detonation
creates.

`CreateAll`, `Scatter*` and `CreationInterval` apply to the Bullet detonation
tail, including `RadSiteWarhead.Detonate.Full` (Phobos'
`WarheadTypeExt::DetonateAt` reaches `BulletExt::Detonate`). Other explosion
paths (bombs, crates, superweapons and scripted explosions) still create their
single animation.

## Compatibility notes

The switch covers these keys only; with it off the stock selection, the stock
global `[CombatDamage] SplashList` and the stock `Inviso` scatter remain. An
empty `SplashList` with `SplashList.PickRandom=yes` still consumes the native
`RandomRanged(0, -1)` draw, matching Phobos. This feature does not load Phobos
DLLs or establish complete mod compatibility.
