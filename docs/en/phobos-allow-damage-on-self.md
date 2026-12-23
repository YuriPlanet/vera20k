---
layout: default
title: "Optional Phobos warhead self-damage"
lang: en
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# Optional Phobos warhead self-damage

This Phobos feature is in every build and switches on with the Phobos switch.
A warhead can damage the object that fired it even when that object's type keeps
`DamageSelf=no`.

```ini
[General]                     ; rulesmd.ini
AllowDamageOnSelf=false       ; boolean, default no

[SOMEWARHEAD]                 ; a [Warheads] entry
AllowDamageOnSelf=            ; boolean, defaults to [General]
```

The warhead key is a Phobos `Nullable<bool>`: `yes` and `no` override the
global, while an empty, `none` or invalid value leaves it to `[General]`.

Both keys are read in every build. A key turns Phobos on for that game
(`rules::phobos_switch`); `[General] Phobos=no` keeps the whole feature off even
when the sections carry the keys, and stock rules keep the native
`DamageSelf=no` gate. The switch can also come from another Phobos key or the
launch setting.

## Native sites

- `MapClass::DamageArea @ 0x00489280` leaves the firer out of its ground and
  bridge-deck list unless the firer's type has `DamageSelf=yes` or the warhead
  is `[CombatDamage] CrushWarhead=` (`0x004896DD..0x004896FC`). Phobos
  `Explosion_Damage_DamageSelf` (`0x004896EC`) jumps past that test to
  `0x00489702` when the warhead allows self-damage.
- `BuildingClass::ReceiveDamage` returns zero for a building's own shot at
  `0x00442262`. Phobos `BuildingClass_ReceiveDamage_DamageSelf` (`0x0044224F`)
  skips that return to `0x00442268` for an allowing warhead.
- Retail's airborne phase of `DamageArea` takes the firer unconditionally.
  Phobos `MapClass_DamageArea_AirDamageSelfFix` (`0x00489416`) is a bug fix:
  while Phobos plays, an aircraft is hit by its own blast only when its type
  has `DamageSelf=yes` or the warhead allows self-damage. `CrushWarhead=` plays
  no part there. The fix is part of Phobos, so a retail game or one with
  `[General] Phobos=no` keeps the native airborne admission.

Source: `src/Ext/WarheadType/Hooks.cpp`, `src/Ext/WarheadType/Body.cpp`,
`src/Ext/Rules/Body.cpp` (the toggle, by Starkku) and
`src/Misc/Hooks.BugFixes.cpp` (the airborne fix, by NetsuNegi).

## Where VERA20K owns it

- `rules/warhead_type.rs`: the per-warhead `AllowDamageOnSelf`, read through
  `phobos_switch::phobos_read`.
- `rules/ruleset/general.rs`: the `[General] AllowDamageOnSelf` fallback, read
  through the same switch.
- `rules/ruleset/country_side.rs`: `RuleSet::allow_damage_on_self_for`, which
  falls back from the warhead to the global and returns false while the Phobos
  switch is off.
- `sim/combat/combat_aoe.rs`: the ground/deck and airborne source admissions;
  the airborne fix runs only while Phobos plays.
- `sim/combat/receiver_call.rs`: the building receive prelude's self return.
- `rules/ruleset/config_hash.rs`: the global and per-warhead values enter the
  multiplayer rules digest.

## Known limitation

`Psychedelic=yes` still does not affect the firer (or any unit on the firer's side), even when `AllowDamageOnSelf=yes` lets the blast damage it: the psychedelic stage excludes targets allied to the source house, which includes the firer itself.
