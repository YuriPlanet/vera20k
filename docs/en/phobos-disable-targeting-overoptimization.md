---
layout: default
title: "Disabling the targeting over-optimization"
lang: en
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# Disabling the targeting over-optimization

Every VERA20K build contains this Phobos feature. The game's Phobos switch
opens when the rules, mode or map hold
`DisableOveroptimizationInTargeting` in `[General]`, or `[General]
Phobos=yes`; the key's value, default no, then decides whether the
optimization is disabled. With the switch off, gamemd's optimization stays.

gamemd's ring scan returns as soon as it holds any candidate on the
`radius/4` or the `radius/2` ring of its search bound. A unit therefore
shoots the enemy at its feet instead of a worse-placed but more threatening
one a few cells further out. This key takes that return away, and the walk
visits every ring up to its bound.

```ini
[General]                              ; rulesmd.ini
DisableOveroptimizationInTargeting=no  ; boolean, default no
```

Phobos notes the optimization costs almost nothing on average — most
targeting calls find no target at all — while it does change play. Only the
native `Greatest_Threat` ring walk has a band to remove: the flat walks
(Hunt, the quarry masks, Phobos' own attack script actions) never take it.

A related fix needs only Phobos on, not this key. The original looks for
airborne objects in a 20 x 20 grid of map sectors and, at longer ranges, skips
some sectors near the corners of the search area. Phobos (hook `0x412B40`)
reads every sector the area touches, so target scans and area damage no longer
miss aircraft there.

## Native sites

- `TechnoClass::Greatest_Threat @ 0x006F8DF0`, after each ring:
  `MOV EAX,ECX` / `CDQ ; AND EDX,3 ; ADD EAX,EDX` / `SAR EAX,2`
  (`0x006F9AEE..0x006F9AFC`) makes `radius/4`, and `CMP EDI,EAX` /
  `JE 0x006F9B49` returns when the ring index is that ring. The same compare
  at `radius/2` follows (`0x006F9B01..0x006F9B0A`, `JZ 0x006F9B49`).
  `0x006F9B49` is the function's common exit (`POP EDI ; POP ESI ; MOV
  EAX,EBX`), so the walk stops with the candidate it already holds.
- Phobos `Hooks.Targeting.cpp`, hook `0x006F9AF4`, length 6, replaces that
  first divide's sign handling (`CDQ ; AND EDX,3 ; ADD EAX,EDX`) with a jump
  to `0x006F9B1B`, below both compares, so neither runs.
- Source: `src/Ext/Techno/Hooks.Targeting.cpp`, `src/Ext/Rules/Body.cpp` and
  `src/Ext/Rules/Body.h`, by TaranDahl (航味麻酱).

## Where VERA20K owns it

- `rules/ruleset/general.rs`: `[General] DisableOveroptimizationInTargeting`.
- `rules/ruleset/config_hash.rs`:
  `phobos-disable-overoptimization-in-targeting-v1`, hashed only while Phobos
  plays, so a game that reads the key without Phobos keeps the stock digest.
- `sim/combat/greatest_threat.rs`: `is_early_return_ring` names the two rings
  and `early_return` gates the return; the switch-off path is the native one.
