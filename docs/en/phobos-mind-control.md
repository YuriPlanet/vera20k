---
layout: default
title: "Mind control enhancements, custom overload and conversion reset"
lang: en
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# Mind control enhancements, custom overload and conversion reset

This feature runs in every build. It reads the keys when Phobos plays in the game
(`[General] Phobos=yes`, the Options setting, or a Phobos key in the game data).
A stock game keeps its original control capacity, overload tables and post-conversion
mind-control state.

## Range, control size and control links

In `rulesmd.ini`:

```ini
[General]
MindControl.IgnoreSize=yes         ; boolean, default yes
MindControlLink.VisibleToHouse=all ; none|owner|allies|team|enemies|all, default all
MultiMindControl.ReleaseVictim=no  ; boolean, default no
Convert.ResetMindControl=no        ; boolean, default no

[TechnoType]
MindControlRangeLimit=1.5          ; float cells, default 0; enabled when > 0
MindControl.IgnoreSize=             ; nullable boolean; unset inherits [General]
MindControlSize=1                  ; integer, default 1
MindControlLink.VisibleToHouse=     ; nullable enum; unset inherits [General]
MultiMindControl.ReleaseVictim=     ; nullable boolean; unset inherits [General]
Convert.ResetMindControl=           ; nullable boolean; unset inherits [General]

[Warhead]                           ; WarheadType
MindControl.Anim=                   ; nullable animation; unset falls back to [CombatDamage] ControlledAnimationType
```

- With `MindControlRangeLimit > 0`, every controlled unit checks its distance to the
  controller during early update (`ObjectClass::Distance_To`, no altitude term) and is
  released when the distance exceeds the limit. Non-positive values disable the check.
- With `MindControl.IgnoreSize=no`, capacity sums the victims' `MindControlSize=` instead
  of counting nodes. When the controller is full but release is allowed, a new capture
  frees the oldest victims in node order until the new target fits.
- `MultiMindControl.ReleaseVictim=yes` lets a finite controller release its oldest
  victim before overloading; `no` refuses a capture that does not fit.
- Releasing a victim while Phobos plays returns it to its original house; if that
  house is already defeated, it goes to the `Neutral` house instead.
- `MindControlLink.VisibleToHouse=` selects which houses see the control link:
  `none`, `owner`/`self`, `allies`/`ally`, `team`, `enemies`/`enemy` or `all`.
- A warhead's `MindControl.Anim=` overrides the animation attached to the victim on a
  successful capture. Unset or `<default>` uses `[CombatDamage] ControlledAnimationType`.

## Custom mind-control overload

```ini
[CombatDamage]
Overload.ParticleSysCount=5        ; integer, global default 5

[TechnoType]
Overload.Count=3,6,10,50           ; nullable int list; <default> clears to the global list
Overload.Damage=0,50,100,500       ; nullable int list; unset inherits [CombatDamage] OverloadDamage
Overload.Frames=30,60,60,60        ; nullable int list; unset inherits [CombatDamage] OverloadFrames
Overload.DeathSound=               ; nullable sound; none/<none> silences, unset inherits [AudioVisual] MasterMindOverloadDeathSound
Overload.ParticleSys=              ; nullable particle system; unset inherits [CombatDamage] DefaultSparkSystem
Overload.ParticleSysCount=         ; nullable integer; unset inherits [CombatDamage] Overload.ParticleSysCount
```

- `Overload.Count`, `Overload.Damage` and `Overload.Frames` are index-aligned lists for
  each overload tier: controlled count, damage per tick and tick interval in frames.
  `<default>` as the full value clears the type's override so the global tables apply;
  invalid tokens are skipped.
- `Overload.DeathSound=` plays the first time a due overload tick has positive damage; a
  tick whose resolved damage is non-positive resets the latch so a later positive tick
  plays it again. An explicit `none` or `<none>` silences it instead of inheriting the
  global sound.
- `Overload.ParticleSys=` picks the particle system spawned on overload and
  `Overload.ParticleSysCount=` sets how many. Each particle system consumes the native
  spark's two direction draws. An unknown particle system name falls back to the default
  spark system.
- The overload countdown, damage delay and "death sound played" flag remain in the
  capture manager save state.

## Reset mind control on conversion

`Convert.ResetMindControl=` (`[General]` default `false`, overridable per type) is read
from the **pre-conversion** type after a unit finishes converting:

- After conversion, the destination type's weapons are scanned (using the unit's current
  veterancy) for the largest `Damage=` of a `MindControl=yes` warhead and for
  `InfiniteMindControl=yes`. This scan and the new-manager check below do not depend on
  the key.
- A destination with positive mind-control capacity (`MindControl=yes` weapon with
  `Damage > 0`) but no manager installs a new capture manager.
- With an existing manager, the pre-conversion type's `Convert.ResetMindControl=` decides
  whether it is reset: when off, the manager is unchanged. When on, a destination without
  positive capacity releases every victim and removes the manager; otherwise a finite
  manager frees nodes at indexes at or above the new limit newest-first when the
  destination's effective controlled count (the sum of victim sizes with `IgnoreSize=no`)
  exceeds that limit, then updates its limit and infinite flag, while an infinite manager
  keeps its victims and only updates those values.

## Compatibility notes

- `MindControl.Anim=` and `Overload.ParticleSys=` resolve names against the loaded
  animation and particle-system types; unknown names fall back to the global control
  animation and default spark system respectively, and an unknown name in a later layer
  replaces an earlier valid name instead of keeping it.
- `MindControlRangeLimit=` uses the original two-dimensional ground distance, matching
  Phobos, with no altitude term.