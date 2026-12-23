---
layout: default
title: "Optional Phobos firing animation updates"
lang: en
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# Optional Phobos firing animation updates

A weapon's `Anim=` firing animation is created at the firer's muzzle and
attached to the firing unit, but in the original game its animation type and
position never follow the unit afterwards: a turning unit keeps the first
facing's flash at the first muzzle point. Phobos can make the firing animation
follow the firer's facing and muzzle while it plays.

```ini
[AudioVisual]                       ; rulesmd.ini
FiringAnim.Update=yes               ; default for weapons that set no key

[WeaponType]                        ; rulesmd.ini, or the map's own type data
Anim.Update=no                      ; this weapon keeps the original static flash
```

| Key | Default | Effect |
| --- | --- | --- |
| `[AudioVisual] FiringAnim.Update` | `no` | default for every weapon whose own key is absent |
| `[WeaponType] Anim.Update` | the global value | `yes` updates the firing animation's type and position from the firer's facing and muzzle each frame |

A weapon's own value wins over the global; an absent key inherits the global.
`[General] Phobos=no` keeps retail behaviour even when the keys ask for `yes`.
Only a weapon that actually plays an `Anim=` firing animation is tracked.

While the animation is alive, a change of the firer's facing selects the
weapon's animation for the new facing (the same per-facing selection that
picks the muzzle flash when the shot is fired), and a change of facing or
muzzle coordinates moves the animation to the updated fire coordinate. A
building firer is attached as the animation's owner when tracking is on, so
its flashes follow it too.

This effect can conflict with `Next=`: `Next=` changes the animation's type
over time, and this feature switches the type back to the firing animation's
own facing, so the animation may not end normally. Saves written before this
feature load their anims untracked (`AnimObject::firing_anim` is absent and
reads as `None`), so those anims keep the original static flash.

The stock firing tail `TechnoClass::Fire_At @ 0x006FF394` checks `WhatAmI` at
`0x006FF42B` and calls `SetOwnerObject @ 0x00424B50` only for a non-building
firer. Phobos hooks `0x6FF42B` (`Ext/Anim/Hooks.cpp:724-744`) and returns to
`0x6FF437`, so a firing animation whose `Anim.Update` resolves on is marked
and even a building firer gets an owner. `AnimClass_AI_Early` hooks
`0x423B95` (returning `0x423BC8`) and calls `AnimExt::UpdateAsFiringAnim`
(`Ext/Anim/Body.cpp:72-105`), which re-reads the owner's facing and render
coordinates and refreshes the animation's type and position. VERA tracks this
in `sim::anim_class::firing_anim::update_as_firing_anim`, armed
from `damage_consequences::admit_muzzle_anim` through
`AnimObject::track_firing_anim` and run from `anim_class::ai::visit_anim`
before the ordinary animation gates. The animation's owner facing uses the
owner's body facing and its render position uses the shared owner centre. If
the owner's type is missing from the rules, the animation still follows
facing and swaps its type, but its position stays as it was.