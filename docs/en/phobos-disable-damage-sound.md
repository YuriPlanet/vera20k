---
layout: default
title: "Silence a building's damage cue"
lang: en
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# Silence a building's damage cue

Phobos lets a `BuildingType` drop the sound it would otherwise play when it
takes a hit. The building keeps every other sound: `DieSound`, `VoiceDie`,
`CrashingSound` and weapon impact sounds are untouched.

```ini
[BuildingType]                  ; rulesmd.ini, or the map's type data
DisableDamageSound=yes          ; boolean, default false
```

| Key | Default | Effect |
| --- | --- | --- |
| `[BuildingType] DisableDamageSound` | `false` | Skip the building's own `DamageSound` and the global struck cue |

The key is read only from `[BuildingType]`. A same-named key on an Infantry,
Vehicle or Aircraft type is ignored and does not turn Phobos on. It turns
Phobos on for the scenario when it is present, like the other Phobos keys;
`[General] Phobos=no` keeps the stock cue.

## What is skipped

`BuildingClass::ReceiveDamage` reaches its global `BuildingDamageSound` request
at `0x004426DB`. Phobos' `BuildingClass_ReceiveDamage_DisableDamageSound` hook
there returns to `0x0044270B`, skipping that request. The result-1 arm of
`TechnoClass::ReceiveDamage` normally plays the type's own `DamageSound` twice,
at `0x0070272E` and `0x00702777`; the same hook returns to `0x00702765` and
`0x007027AE` respectively. All three hooks test
`specific_cast<BuildingClass*>(pThis)` and
`BuildingTypeExt::Fetch(pBuilding->Type)->DisableDamageSound`
(`Ext/BuildingType/Hooks.cpp:389-411`), so the key cannot silence a unit that
merely reuses a building's sound.

`DisableDamageSound=yes` suppresses both owners even when the type also authors
`DamageSound=`. Without the key, a building whose `DamageSound` is missing or
unresolved still falls through to the global cue, as in the original.

## Where VERA20K owns it

- `rules/object_type.rs` and `rules/object_type/reader.rs`: the
  BuildingType-only field, read with Phobos' boolean reader.
- `sim/combat/world_receiver.rs`: the result-1 type cue loop and the global
  building cue gate. Both requests are skipped before they emit a sound event.
- `rules/phobos_switch.rs`: the key turns Phobos on for the scenario.

## Residuals

- The native result table and the two request sites are otherwise unchanged;
  this feature only gates their sound requests.
- A `DamageSound` that exists but resolves to no catalog entry remains
  unresolved in VERA20K, so the stock global fallback still applies unless
  `DisableDamageSound` is set.
