---
layout: default
title: "Optional Phobos carryall pickup voice"
lang: en
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# Optional Phobos carryall pickup voice

A `Carryall=yes` aircraft answers a pick-up order with its `VoiceMove=` line.
This key gives that order its own cue:

```ini
[SOMEAIRCRAFT]           ; rulesmd.ini, AircraftType
VoicePickup=             ; Sound entry; defaults to VoiceMove
```

`TechnoClass::ResponseMove @ 0x708FC0` reads the `VoiceMove=` list
(`TechnoType+0x468`, count `+0x478`), draws Main and queues one entry. Phobos
hooks the same address (`src/Ext/Techno/Hooks.cpp`, skip `0x709015`) and, for
an aircraft whose `Type->Carryall` is set, `HasAnyLink()` holds and
`Destination` is a `FootClass`, queues
`AircraftTypeExt::VoicePickup` instead and returns, so no VoiceMove list draw
happens. An absent or unresolved cue keeps the original response.
QueueVoice's enable and human-owner gates still apply; the single cue spends
no Main draw.

The key is a Phobos rules read on an `AircraftType`; the key itself selects
Phobos unless `[General] Phobos=no`, the Phobos setting Off, or the master
switch keeps it off ([the switch](phobos.md#the-phobos-switch)).

## Where VERA20K owns it

- `rules/object_type` — the AircraftType key probe and the resolved cue
  (`bind_order_voice_references`); the cue also joins the set's sound-name
  table.
- `sim/world/selection_voice.rs` — the `VoiceMove` response arm, through the
  accepted `carryall_tote_action`.
- `sim/aircraft/carryall.rs` — the accepted Tote command: a `Carryall=` whose
  hold is empty, ordered onto an allied Unit; `What_Action` and the voice share
  these base conditions.

## Residuals

- The native hook tests `HasAnyLink()` and a Foot `Destination`. VERA has no
  equivalent link test at the input-voice point; the accepted Tote action
  stands in for it.
- The voice arm reuses the accepted Tote action, including its human-owner,
  factory-cell and Ares `CarryallCanLift` gates. `MoveToObject` does not retain
  whether the click chose Tote or a force move, so a forced move onto an
  allied Unit that also satisfies the Tote conditions can still speak the
  pickup cue.
