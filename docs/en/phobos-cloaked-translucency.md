---
layout: default
title: "Cloaked attachment translucency and keyframes"
lang: en
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# Cloaked attachment translucency and keyframes

Read when Phobos plays in the game. Existing `Translucency=` and `Translucent=`
behaviour is unchanged while Phobos is off.

In `artmd.ini`:

```ini
[Animation]                         ; AnimationType
Translucency=                       ; stock integer; Phobos evaluates it as an animated level
Translucency.Cloaked=               ; 0, 25, 50 or 75; used only for cloaked attached objects
Translucency.Interpolation=         ; none | linear (default none)
Translucency.Keyframe0.Percentage=  ; 0..1 of the animation's End
Translucency.Keyframe0.Absolute=    ; frame number; takes precedence when End > 0
Translucency.Keyframe0.Value=       ; 0, 25, 50 or 75
Translucency.Cloaked.Interpolation=
Translucency.Cloaked.Keyframe0.Percentage=
Translucency.Cloaked.Keyframe0.Absolute=
Translucency.Cloaked.Keyframe0.Value=
```

## Translucency.Cloaked

Phobos' `AnimClass_DrawIt_Translucency` hook (`0x00423183`, after the stock
`Translucent=yes` branch and before the stock `Translucency=` branch) replaces
the explicit translucency arm while Phobos is on. It first checks whether
`Translucency.Cloaked` has a value and the animation's owner object is a Techno
in cloak state 1 (cloaking) or 2 (cloaked). Only then does the cloaked value or
its keyframe curve replace the ordinary `Translucency` evaluation. State 3
(uncloaking), non-Techno owners and animations without an owner do not use
`Translucency.Cloaked`. Attached building, unit and terrain animations follow
this owner check; a building-slot animation reads its owning building's live
cloak state, while a terrain-attached or non-Techno animation has no Techno
owner object and keeps the ordinary curve. The owner's live cloak state is
simulation state, so saving and loading keeps the behaviour without a new saved
field.

Only the exact integers `0`, `25`, `50` and `75` map to those levels; any other
integer maps to the `None` level (0), matching Phobos `TranslucencyLevel`.
Non-integer text is treated as absent.

The engine's fade ramp (`TranslucencyLevel` on the animation instance) still
applies after the level is chosen. A level of 0 (or no usable value) maps the
instance ramp to 25% for 1..5, 50% for 6..15, and skips the draw above 15. A
level of 25/50/75 sets that translucency flag, and also skips the draw when the
instance ramp is 15 or more.

## Keyframes

Both `Translucency` and `Translucency.Cloaked` are Phobos
`Animatable<TranslucencyLevel>` values. Each keyframe's `Percentage=` is a
fraction of the animation's `End`; `Absolute=` is in animation frames and is
used instead of `Percentage=` when `End > 0`. Keyframe sources are read before
the image binds, then `Absolute=` keyframes are resolved again against the
final bound `End`, including when `End=` was omitted and comes from the SHP
frame count. A missing or negative percentage stops the keyframe list.
`Translucency.Keyframe.ResetValues=` is accepted for compatibility; a fresh
ART read already starts with no keyframes. VERA caps the list at 256 keyframes
and skips malformed percentages instead of stopping the game; Phobos stops
reading the list on invalid keyframe data.

The curve is evaluated at the animation's own `Animation.Value` frame, both
for free animations and for building slots. It does not use a turret's separate
draw frame when a building slot 9 turret animation draws another frame.
`Translucency.Interpolation=linear` enables linear interpolation between
neighbouring keyframes; any other or missing value draws each keyframe value
without interpolation. The current frame divided by `End` selects the segment.
Phobos searches with `lower_bound` and steps one keyframe back, so a percentage
at or before the first keyframe uses the default level 0, except for the
single `0.0` keyframe fallback shortcut which returns that keyframe's value.
Linear interpolation works on the numeric 0/25/50/75 levels, truncates the
result to an integer, then clamps it to 0/25/50/75 by thresholds
(`>=75 -> 75`, `>=50 -> 50`, `>=25 -> 25`, else `0`); for example `1.5 -> 0`
and `56.525 -> 50`. The base scalar is used only when no keyframes are
defined.

Key values are stored with the ART type and re-read from the game data, so
keyframe curves need no save fields. These keys select the Phobos switch when
present in ART; the stock `Translucency=` key alone does not.