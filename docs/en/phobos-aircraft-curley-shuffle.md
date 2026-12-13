---
layout: default
title: "Per-aircraft CurleyShuffle"
lang: en
support:
  - extension: Phobos
    state: implemented
    optional: true
---
# Per-aircraft CurleyShuffle

Retail controls whether an aircraft changes position between attack passes with
the global `[General] CurleyShuffle`. Phobos lets each `[AircraftTypes]` entry
override that answer while every aircraft without the key keeps the global
value.

```ini
[General]
CurleyShuffle=yes          ; rulesmd.ini, the global fallback for every type

[AircraftType]
CurleyShuffle=no           ; this type does not shuffle
```

| Key | Default | Effect |
| --- | --- | --- |
| `[General] CurleyShuffle` | `false` | the retail answer and the fallback for every AircraftType |
| `[AircraftType] CurleyShuffle` | the `[General]` value | `yes`/`no` overrides the global for this aircraft |

The type key is read only from `[AircraftTypes]`; a VehicleType or InfantryType
section with the same spelling is ignored and does not turn Phobos on. An
absent key, or a nullable clearing token (`<default>`, `none`, `<none>`), inherits
the global. `[General] Phobos=no` keeps the global answer even when a type
carries the key.

Phobos patches the four global reads in `AircraftClass::Mission_Attack @
0x00417FE0` at `0x4183C3`, `0x418671`, `0x418733` and `0x418782`; each reads
`AircraftTypeExt::CurleyShuffle.Get(RulesClass::Instance->CurleyShuffle)`. VERA
resolves the same type-then-global chain in
`rules::phobos_aircraft_curley_shuffle` and passes the one answer into every
state branch through `StrikeFacts::curley_shuffle`.
