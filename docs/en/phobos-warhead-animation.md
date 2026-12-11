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
AnimList.ScatterMin=               ; float, cells; default 0.125 for an Inviso bullet, 0 otherwise
AnimList.ScatterMax=               ; float, cells; same default
SplashList=                        ; Animation list; absent inherits [CombatDamage] SplashList
SplashList.PickRandom=false        ; boolean
SplashList.CreateAll=false         ; boolean
SplashList.CreationInterval=0      ; integer, >0 enables the gate
SplashList.ScatterMin=             ; float, cells; default 0.125 for an Inviso bullet, 0 otherwise
SplashList.ScatterMax=             ; float, cells; same default
CreateAnimsOnZeroDamage=           ; boolean; absent falls back to [General]
Conventional.IgnoreUnits=          ; boolean; absent falls back to [General]
PlayAnimAboveSurface=false         ; boolean
PlayAnimUnderground=true           ; boolean
AnimZAdjust=                       ; integer; absent falls back to [AudioVisual] WarheadAnimZAdjust
```

The keys are read at the end of the WarheadType body. `SplashList=` follows
Phobos' nullable vector: absent or `<default>` inherits the global
`[CombatDamage] SplashList`; a present value replaces it, and a value that
resolves to no registered animation (`none` or unknown names) stays a present,
empty list instead of falling back.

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
`[AudioVisual] WarheadAnimZAdjust`), scatters each constructed animation by
`ScatterMin..ScatterMax` cells, and sets the animation's owner House.
`CreationInterval` gates the whole tail before any list expansion: a positive
interval keeps one counter per firing Techno, shared by every interval-bearing
warhead that Techno fires, or one counter per warhead type when the bullet has
no live Techno owner. The counter resets to the interval and creates when it is
non-positive; otherwise it decrements and skips the detonation. A zero or
negative interval always creates.

`CreateAll`, `Scatter*` and `CreationInterval` apply to the Bullet detonation
tail. Other explosion paths (bombs, crates, superweapons and scripted
explosions) still create their single animation.

## Residuals

The switch covers these keys only; with it off the stock selection, the stock
global `[CombatDamage] SplashList` and the stock `Inviso` scatter remain. An
empty `SplashList` with `SplashList.PickRandom=yes` still consumes the native
`RandomRanged(0, -1)` draw, matching Phobos. When only one `ScatterMin` or
`ScatterMax` bound is set, VERA clamps the absent bound to `0` instead of
passing Phobos' `-1` sentinel into `RandomRanged`. The `CreationInterval` counters are
transient across a save and load, like the per-warhead runtime counters: a load
restarts the gate. This feature does not load Phobos DLLs or establish complete
mod compatibility.
