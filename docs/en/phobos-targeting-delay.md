---
layout: default
title: "Targeting delays and first-scan distribution"
lang: en
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# Targeting delays and first-scan distribution

The original game re-arms every techno's passive scan with one of two global
delays, chosen by mission. Phobos lets a mod set the delay per side — player or
AI — and per TechnoType, and can spread a mass spawn's first scans over 15
frames so they do not all run on the same tick.

```ini
[General]
NormalTargetingDelay=27              ; stock key, the fallback
GuardAreaTargetingDelay=36           ; stock key, the fallback in Area Guard
AINormalTargetingDelay=              ; nullable int, inherits NormalTargetingDelay
PlayerNormalTargetingDelay=          ; nullable int, inherits NormalTargetingDelay
AIGuardAreaTargetingDelay=           ; nullable int, inherits GuardAreaTargetingDelay
PlayerGuardAreaTargetingDelay=       ; nullable int, inherits GuardAreaTargetingDelay
AIAttackMoveTargetingDelay=          ; nullable int, inherits NormalTargetingDelay
PlayerAttackMoveTargetingDelay=      ; nullable int, inherits NormalTargetingDelay
DistributeTargetingFrame=no          ; boolean, default no
DistributeTargetingFrame.AIOnly=yes  ; boolean, default yes

[TechnoType]
AINormalTargetingDelay=              ; nullable int, overrides [General]
PlayerNormalTargetingDelay=          ; nullable int, overrides [General]
AIGuardAreaTargetingDelay=           ; nullable int, overrides [General]
PlayerGuardAreaTargetingDelay=       ; nullable int, overrides [General]
AIAttackMoveTargetingDelay=          ; nullable int, overrides [General]
PlayerAttackMoveTargetingDelay=      ; nullable int, overrides [General]
DistributeTargetingFrame=            ; nullable boolean, overrides [General]
```

| Key | Default | Effect |
| --- | --- | --- |
| `[General] AINormalTargetingDelay` | `NormalTargetingDelay` | Delay a computer-owned techno re-arms with in any other mission |
| `[General] PlayerNormalTargetingDelay` | `NormalTargetingDelay` | The same for a human-controlled owner |
| `[General] AIGuardAreaTargetingDelay` | `GuardAreaTargetingDelay` | The same in Area Guard |
| `[General] PlayerGuardAreaTargetingDelay` | `GuardAreaTargetingDelay` | The same in Area Guard for a human owner |
| `[General] AIAttackMoveTargetingDelay` | `NormalTargetingDelay` | The same for a computer-owned attack-mover |
| `[General] PlayerAttackMoveTargetingDelay` | `NormalTargetingDelay` | The same for a human-owned attack-mover |
| `[General] DistributeTargetingFrame` | `no` | Spreads a new techno's first scan over `45 + 0..=15` frames |
| `[General] DistributeTargetingFrame.AIOnly` | `yes` | Spreads only for computer-owned technos |
| `[TechnoType] ...TargetingDelay` | unset | The type's own value for that key, else `[General]` |
| `[TechnoType] DistributeTargetingFrame` | unset | The type's own switch, else `[General]` |

An unset key is not `0`: the `RandomRanged(0, 2)` draw the original adds is
still added on top, so `0` makes a scan due at the jitter only. The order is
attack-move first, then Area Guard, then everything else; the side is the
owner's `HouseClass::IsControlledByHuman @ 0x0050B730`.

## The path it replaces

`TechnoClass::Retaliate_And_Scan @ 0x00709820` draws `RandomRanged(0, 2)` and
adds `Rules+0xE08` (`NormalTargetingDelay`) or `Rules+0xE04`
(`GuardAreaTargetingDelay`) at `0x0070982E..0x007098B6`, then arms the targeting
timer. Phobos' `TechnoClass_TargetAndEstimateDamage_TargetingDelay` hook at
`0x70982C` resumes at `0x70989C` and replaces the added value with the first set
of: the type's key, the `[General]` key, the stock delay
(`src/Ext/Techno/Hooks.Targeting.cpp:12`). The jitter draw and the stamp of
`+0x4FC` stay native.

The Techno constructor arms a new techno's timer for 45 frames
(`0x006F2C33`/`0x006F2C39`); Phobos' `TechnoClass_Init` hook (`0x006F42F7`)
restarts it. `TechnoExt::InitializeState` draws `RandomRanged(0, 15)` and, when
the global or type switch applies and the owner is not human under `.AIOnly`,
restarts the timer at `45 + RandomFactor` (`src/Ext/Techno/Hooks.cpp:261`,
`282-328`). The draw happens for every techno it initializes, whether or not it
is used.

## Where VERA20K owns it

- `rules/targeting_delay.rs`: the six-key `TargetingDelays`, the `[General]`
  block with its two switches, and the per-type overrides, all read as Phobos
  nullable values.
- `rules/ruleset/general.rs`: the parsed block and the selection
  (`GeneralRules::targeting_delay`), whose fallback is the stock value.
- `rules/object_type/reader.rs`: the TechnoType keys and override.
- `sim/world/techno_ai/target_scan.rs`: `resolved_targeting_delay` is the one
  resolver for both the live scan (`WorldScan::targeting_delay`) and the
  planning commit (`commit_empty_passive_scan`).
- `sim/world/world_spawn/construction.rs`: `install_techno_components` arms the
  first timer through `distribute_targeting_frame_extra`, the path both the
  runtime spawn and the map-authored spawn take.
- `rules/ruleset/config_hash.rs`: the `phobos-targeting-delay-v1` digest part,
  added only when a key is authored, so a Phobos game that sets none keeps its
  earlier digest.

## Residuals

- Phobos draws the `RandomRanged(0, 15)` factor for every techno it initializes,
  whether or not `DistributeTargetingFrame` is on or covers that techno; VERA
  draws it only for a techno it actually spreads — with
  `DistributeTargetingFrame.AIOnly` on, that is AI units only. In any game with
  Phobos on, later unrelated draws can therefore land on a different sequence
  than in Phobos; with Phobos off both sides keep the stock stream.
- The distribution is applied to every techno category the construction path
  installs, including buildings, as `TechnoClass_Init` does.
- `DistributeTargetingFrame` decides from the owner's human flag at spawn time;
  a captured techno keeps the timer it was created with, as native does.
