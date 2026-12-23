---
layout: default
title: "Animation weapons, damage and attachment"
lang: en
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# Animation weapons, damage and attachment

These Phobos features run in every build and read their keys when Phobos plays
in the game (`[General] Phobos=yes`, the Options setting, or a Phobos-specific
key in the game data). `Animation.Weapon=` and `Damage.Delay=` are also read
when Ares or Kratos plays; with Phobos on, Phobos semantics below take
precedence. A stock game keeps the original animation damage rules and ground
layer.

In `artmd.ini`:

```ini
[Animation]                        ; AnimationType
Weapon=                            ; WeaponType; unset or none uses Warhead=
Damage.Delay=0                     ; integer, animation frames
Damage.DealtByInvoker=             ; boolean; unset falls back to [CombatDamage]
Damage.ApplyOncePerLoop=no         ; boolean
Damage.ApplyFirepowerMult=         ; boolean; unset falls back to [CombatDamage]
AttachedAnimPosition=default       ; default | center | ground
Layer.UseObjectLayer=              ; boolean; unset uses the Ground layer
```

In `rulesmd.ini`:

```ini
[CombatDamage]
AnimDamage.DealtByInvoker=no       ; boolean
AnimDamage.ApplyFirepowerMult=no   ; boolean
```

## Animation weapon

When an animation deals damage and `Weapon=` names a weapon, the damage is
applied by detonating that weapon's projectile at the animation's position
instead of using only the animation's `Warhead=`. The animation's damage value
is used; the weapon's own `Damage=` is not. The weapon's projectile, warhead,
bright flag and splash behavior apply. An unknown weapon name deals no damage
instead of falling back to `Warhead=`; unset or `Weapon=none` uses the
animation's warhead as before.

## Animation damage

`Damage.Delay=` is counted in **animation frames**, not game ticks. An animation
with `Rate=300` reaches its next frame on the tick boundary, so the delay moves
with animation playback. The delay only takes effect when the animation's
damage is at least `1.0`; `0` disables it. With a delay of `N`, the first
damage falls on animation frame `N - 1` (at least frame 1), and later hits are
spaced by `N` animation frames. Damage below `1.0` keeps the stock fractional
accumulator behavior.

`Damage.ApplyOncePerLoop=yes` applies damage only once per animation loop,
rather than every frame or every `Damage.Delay` interval. The hit uses the
rounded damage value on that loop's first damage frame.

`Damage.DealtByInvoker=` and `Damage.ApplyFirepowerMult=` are nullable:
an explicit value overrides `[CombatDamage] AnimDamage.DealtByInvoker=` and
`AnimDamage.ApplyFirepowerMult=` for that animation; absent or `<default>`
inherits the global value. Both globals default to `no`.

When damage is credited to the invoker, an animation started by a warhead's
`AnimList`/`SplashList` uses the firing unit as invoker, `DestroyAnim` uses the
destroyed unit, and critical-hit animations (`Crit.AnimList`,
`Crit.AnimOnAffectedTargets` and `Crit.ActiveChanceAnims`) use the attacking
unit as invoker and cache its house as `InvokerHouse` (even when the source id
is null). The invoker house participates in target eligibility — for example
`AffectsAllies=no` and Ares house checks compare against it — and in damage
attribution, so an invoker whose house differs from the animation's owner can
hit a different set of targets. For `Weapon=`, the synthetic detonation follows
Phobos `BulletClass_Detonate`: while the invoker is alive its current owner
house is used even if it changed after the animation cached `InvokerHouse`;
only when the invoker is absent or dead does the detonation fall back to the
cached invoker house (Kratos keeps an explicit source house when the live owner
is gone, including an explicit null). If the invoker has died or no longer
exists (including a saved pointer to a Techno missing from the loaded entity
table), its original house still settles the damage and applies Phobos warhead
effects — including Ares EMP, AttachEffect and permanent mind-control callbacks;
the stale invoker pointer is cleared while the cached house remains. The
invoker falls back to a living
owner object and then to a building owner's building. With no invoker, damage
uses the animation owner's house; if the animation has no house, it uses the
attached object's (or its building's) house.

`ApplyFirepowerMult` multiplies the animation damage by the invoker's current
firepower multiplier. It applies only when damage is credited to an invoker and
a multiplier is available. The multiplier is cached on the first damage frame,
so later hits in the same animation keep that value.

## Attached animation position

`AttachedAnimPosition=` places an attached animation at:

- `default` — the parent object's logical position; for a building this is its
  top-left `#0` cell.
- `center` — the parent object's visual center.
- `ground` — the parent object's visual center, with the height clamped to the
  ground height of the parent's cell. The animation remains attached to the
  object and follows it horizontally.

Detaching resets the position mode to `default`. Without Phobos the mode stays
`default`.

## Attached animation layer

`Layer.UseObjectLayer=` selects the draw layer of an attached animation:

- unset — the ground layer, as stock attached animations use.
- `yes` — the attached object's layer (its type and state, for example air for a
  flying unit); an animation attached to terrain stays on the ground layer.
- `no` — the animation type's own `Layer=` value.

Unattached animations keep the animation type's `Layer=`. An unattached `Next=`
or firing-animation type switch updates the display entry only when the
resolved layer differs from the registered one; an unchanged layer keeps its
same-layer draw order and submission place. With Phobos on, an attached
animation's layer is refreshed only by the Jumpjet and Fly
`DisplayClass::Submit` wrappers, and only while the owner has `HasParachute`
(`Object+84`) set; a `Next=` or firing-animation type switch never bypasses
that gate. Ordinary display submissions — including parachute landing in
`ObjectClass::AI` — do not refresh attached animation layers, matching Phobos
`UpdateAttachedAnimLayers`.

## Saves

Phobos does not save the attachment position per animation; its hooks read the
current animation type's `AttachedAnimPosition=` and its `AnimExt` saves only
the cached firepower multiplier. On load, an attached animation rederives its
position mode from the current type while Phobos plays; unattached animations
and every animation loaded without Phobos use `default`. The saved multiplier
is kept while Phobos plays and reset to `1.0` without it. An older save whose
fields are absent loads with the defaults (`default` and `1.0`). The frozen
player save `phobos-anim-weapon-attach.sav` pins this layout for save
compatibility.

## Limitations

An unknown `Weapon=` name is a no-op rather than allocating Phobos's blank
weapon type; as with Phobos's empty allocated type, it deals no damage and
does not fall back to `Warhead=`.