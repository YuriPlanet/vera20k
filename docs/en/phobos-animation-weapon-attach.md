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
destroyed unit, and critical-hit animations keep their attacking unit. Damage
is still applied to the same targets and houses as before; the invoker mainly
selects the damage's source side, effects and firepower multiplier. If the
invoker has died or no longer exists, its original house still settles the
damage and applies Phobos warhead effects. The invoker falls back to a living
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

Unattached animations keep the animation type's `Layer=`. The layer is
refreshed when the owner's display is submitted again, so an attached animation
follows the owner's layer changes.

## Saves

Attached animations save their position mode and cached firepower multiplier.
Saves from earlier writers load with the default position mode and a
multiplier of `1.0`; the frozen player save
`phobos-anim-weapon-attach.sav` pins this layout for save compatibility.

## Limitations

An unknown `Weapon=` name is a no-op rather than creating a default Phobos
weapon. Attached-animation layer refresh covers the ordinary and jumpjet/fly
owner display paths; the parachute landing path keeps its existing submission.