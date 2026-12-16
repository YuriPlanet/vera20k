---
layout: default
title: "Phobos rocker amplitude"
lang: en
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# Phobos rocker amplitude

Every VERA20K build contains this Phobos feature. A rocker-amplitude key on a
warhead, or `[General] Phobos=yes`, turns the game's Phobos switch on. With the
switch off, the area rocker uses gamemd's stock damage-derived force and the new
keys are ignored.

```ini
[General]                          ; rulesmd.ini
Phobos=yes                         ; optional switch opener

[SOMEWARHEAD]                      ; a [Warheads] entry
Rocker=yes
Rocker.AmplitudeMultiplier=1.0     ; double, default 1.0
Rocker.AmplitudeOverride=          ; nullable integer; unset uses weapon damage
```

`Rocker.AmplitudeMultiplier` is a Phobos `Valueable<double>`: absent leaves
1.0, `%` works (`50%` = 0.5), and the authored text is narrowed through
binary32 before being widened to the double used by the hook. An invalid or
blank read retains the previous value. `Rocker.AmplitudeOverride` is a
`Nullable<int>`: set, it replaces the weapon damage passed to the area rocker;
`<default>`, `none` and `<none>` clear it, while absent, blank or invalid reads
retain the previous value (unset by default). Both keys take effect together
when both are set.

With the Phobos switch on, Phobos replaces the stock `fild` + `fmul 0.01` pair
with:

```text
rocker = (Rocker.AmplitudeOverride or damage) * (0.01 * Rocker.AmplitudeMultiplier)
```

The calculation is binary64 arithmetic, loaded into x87 before the original
`fcom 4.0` comparison. The native 4.0 cap still applies after the override and
multiplier, so larger values clamp to 4.0; negative amplitudes remain negative
and are then rejected by the existing `> 0.2` gate. With Phobos off, the stock
x87 chop53 path is unchanged.

## Native sites

- gamemd `MapClass_DamageArea_Rocker` (`0x00489B49..0x00489B81`): `fild dword
  ptr [esp+0x24]` and `fmul qword ptr [0x7E3808]` (0.01) are the 10 bytes
  replaced by the hook; `0x00489B53` is `fcom qword ptr [0x7E3CC8]` (4.0),
  followed by the cap/store branch.
- Phobos `src/Ext/WarheadType/Hooks.cpp:412-424` (`DEFINE_HOOK(0x489B49,
  MapClass_DamageArea_Rocker, 0xA)`, return `0x489B53`) owns the override,
  multiplier and `_asm fld rocker`.
- Phobos `src/Ext/WarheadType/Body.cpp:210-211` reads
  `Rocker.AmplitudeMultiplier` and `Rocker.AmplitudeOverride`;
  `src/Ext/WarheadType/Body.h:59-60,346-347` defines their types and defaults.
- Phobos `src/Utilities/TemplateDef.h:1838-1841,1878-1892` and
  `src/Utilities/Parser.h` give the `Valueable<double>` and `Nullable<int>`
  parsing rules.

## Where VERA20K owns it

- `rules/warhead_type.rs`: both warhead keys, read through the Phobos switch.
- `rules/ruleset/config_hash.rs`: the Phobos-only digest block for non-default
  rocker settings; stock and Phobos-off games keep their old digest, and old
  saves remain compatible before this block.
- `sim/combat/area_rocker.rs`: `force` applies the Phobos binary64 formula and
  keeps the native cap and weak-force gate; the stock branch is unchanged.