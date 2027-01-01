---
layout: default
title: "Phobos parasite grapple and particle overrides"
lang: en
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# Phobos parasite grapple and particle overrides

Every VERA20K build contains this Phobos feature. Any of the keys below, or
`[General] Phobos=yes`, turns the game's Phobos switch on. With the switch off
(`[General] Phobos=no` included), every key is ignored: culling applies only to
infantry, bites use `[CombatDamage] DefaultSparkSystem` and never disable it,
and the squid grapple plays the stock `SQDG` animation.

```ini
[General]                              ; rulesmd.ini
Phobos=yes                             ; optional switch opener

[AudioVisual]
Parasite.GrappleAnim=SQDG             ; global animation, default SQDG

[CombatDamage]
DefaultSparkSystem=SPARKS             ; stock fallback
Parasite.DisableParticleSystem=no     ; global boolean, default no

[SOMEWARHEAD]                          ; a [Warheads] entry
Parasite.ParticleSystem=              ; nullable type; unset uses DefaultSparkSystem
Parasite.DisableParticleSystem=       ; nullable bool; unset inherits the global value
Parasite.CullingTarget=infantry       ; AffectedTarget flags, default infantry
Parasite.GrappleAnim=                 ; nullable animation; unset inherits the global value
```

## Parsing and priority

- `Parasite.ParticleSystem` resolves a registered `[ParticleSystems]` type
  (case-insensitive). `<default>`, `none` and `<none>` clear it back to
  `DefaultSparkSystem`; absent or blank keeps the previous value (unset by
  default), and an unknown name is ignored and keeps the previous value.
- `Parasite.DisableParticleSystem` is a `Nullable<bool>`: unset inherits
  `[CombatDamage] Parasite.DisableParticleSystem` (default `false`).
  `<default>`, `none` and `<none>` clear the override, while an invalid read
  retains the previous value.
- `Parasite.CullingTarget` is a Phobos `AffectedTarget` flag list:
  `land, water, empty, infantry, units, buildings, aircraft, all, none`,
  comma-separated and case-insensitive. Absent keeps `infantry` (the warhead
  default); any unknown token fails the whole read and retains the previous
  value. Admission uses `IsTechnoEligible` with the hook's default
  `considerAircraftSeparately=false`: `all` always admits; when any
  `AllContents` bit is present (`infantry`, `units`, `buildings`, `aircraft`),
  infantry checks `infantry`, units check `units`, aircraft checks the `units`
  bit, and a 1x1 `IsStrange` building checks the `units` bit instead of
  `buildings`; with none of those bits present, any non-`none` flag admits
  every techno. Thus `units` also culls aircraft, while `aircraft` alone does
  not cull aircraft unless combined with `units`; `none` disables culling.
- `Parasite.GrappleAnim` and `[AudioVisual] Parasite.GrappleAnim` resolve an
  animation by `AnimTypeClass::FindIndex` (case-insensitive). Priority is
  warhead, then `[AudioVisual]`, then stock `SQDG`. `none` / `<none>` is an
  explicit "no animation" and suppresses both the global value and the stock
  fallback. `<default>` and unknown names are ignored and keep the previous
  value (unset inherits the next level).

## Runtime effects

- Culling replaces the stock `WhatAmI() == Infantry` test in the normal
  ParasiteClass AI. An admitted victim takes its own current Health as damage
  with defenses ignored, exactly like stock infantry culling (one bite kills
  unless `ReceiveDamage` refuses). This test does not change the separate
  naval grapple stage's stock `Culling=` check.
- On a non-culled target, the bite creates `Parasite.ParticleSystem` (or
  `DefaultSparkSystem`) at the victim's position unless
  `Parasite.DisableParticleSystem` resolves to true. The bite's `Anim[dir8]`,
  rocker and normal damage continue unchanged.
- In grapple phase 0, the selected grapple animation is constructed at the
  victim's position with the stock `0x600` draw flags. When the resolved value
  is explicit `none` (or the animation is not registered), no animation is
  created, but the grapple still begins and advances normally.

## Missed jumps

A Terror Drone, dog or squid whose victim is gone or no longer valid when its
jump ends goes back to the cell it jumped from. If another unit has taken that
cell, the original deletes the jumper. With Phobos on it lands on the nearest
cell it can stand on instead, facing north, and is deleted only when there is
none (`ParasiteClass_TryInfect_MissBehaviorFix`, hook `0x62AA32`). Unlike
Phobos, VERA counts it as on a bridge only when that cell has a deck.

## Native sites

- gamemd `ParasiteClass_AI` (start `0x629FD0`; hook at `0x62A0AA`, 5 bytes):
  stock `WhatAmI() == 0xF` infantry test replaced by Phobos
  `IsTechnoEligible`; admitted path returns to `0x62A0B7`, refused path to
  `0x62A0D3`.
- gamemd `ParasiteClass_AI` (hook at `0x62A0D3`, 5 bytes): stock
  particle-system creation replaced; when disabled the hook skips creation,
  otherwise it creates the chosen system at the victim's coordinates and
  returns to `0x62A108`.
- gamemd `ParasiteClass::UpdateSquidGrapple` (start `0x6297F0`; hook at
  `0x6298CC`, 5 bytes): stock `"SQDG"` lookup (`0x83665c`,
  `AnimTypeClass::FindIndex` `0x427CB0`) replaced by the nullable index chain;
  returns to `0x6298D6` where the existing `cmp eax,-1` skips construction.
  Phobos names this hook `ParasiteClass_AI_GrippleAnim`.
- Phobos `src/Ext/Techno/Hooks.cpp` (`ParasiteClass_AI_CullingTarget`,
  `ParasiteClass_AI_ParticleSystem`, `ParasiteClass_AI_GrippleAnim`),
  `src/Ext/WarheadType/Body.h/.cpp`, `src/Ext/Rules/Body.h/.cpp`,
  `src/Utilities/TemplateDef.h`, `src/Utilities/Enum.h` and
  `src/Utilities/EnumFunctions.cpp`.

## Where VERA20K owns it

- `rules/ini_value.rs`, `rules/warhead_type.rs`,
  `rules/ruleset/general.rs`, `rules/combat_damage.rs` and
  `rules/ruleset/loading.rs`: parse the keys per ordered pass in
  `RulesPassProcessor` (retaining each earlier valid value when a later layer
  omits the key or fails the Phobos read) and project the retained values.
- `rules/ruleset/country_side.rs`: `parasite_culling_target_for`,
  `parasite_disable_particle_system_for`, `parasite_particle_system_for` and
  `parasite_grapple_anim_for` apply the Phobos switch and fallback rules.
- `rules/effect_asset_catalog.rs`: binds custom grapple animations as asset
  roots while Phobos is on.
- `rules/ruleset/config_hash.rs`: `phobos-parasite-settings-v1` covers
  non-default parasite settings; stock and Phobos-off games keep the old digest
  and pre-feature saves remain compatible.
- `sim/combat/parasite.rs`: culling and particle selection in the bite AI.
- `sim/combat/parasite_grapple.rs`: phase-0 grapple animation selection.