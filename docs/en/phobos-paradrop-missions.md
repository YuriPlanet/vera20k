---
layout: default
title: "Optional Phobos custom paradrop missions"
lang: en
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# Optional Phobos custom paradrop missions

This Phobos feature runs in every build. It selects the mission a paradropped
infantryman or vehicle enters after `SpawnParachuted` places it: Guard for a
house controlled by a human and Hunt for an AI house unless the rules say
otherwise. A stock game, or `[General] Phobos=no`, keeps the original split:
`InfantryClass::SpawnParachuted` queues Guard/Hunt itself, while a Unit's
`ObjectClass::Paradrop` only places it and leaves its current mission (normally
Guard) alone.

In `rulesmd.ini`:

```ini
[General]
ParadropMission=Guard             ; Mission, human houses
AIParadropMission=Hunt            ; Mission, AI houses

[MTNK]                            ; any TechnoType
ParadropMission=                  ; Mission or none; absent inherits [General]
AIParadropMission=               ; Mission or none; absent inherits [General]
```

Both global keys are Phobos inputs: either one turns Phobos on for that game,
like a `[General] Phobos=yes`; the type keys do too. A name is resolved through
the same 32-entry mission table as map mission names, so `Area Guard`, `Wait`,
`Paradrop Approach` and the other spaced spellings are accepted
case-insensitively. The globals are `Valueable<Mission>`: an absent, empty or
unknown value keeps Guard/Hunt. The type fields are `Nullable<Mission>`:
`<default>`, `none` or `<none>` clear the override and inherit the global, while
an unknown name leaves the previous value.

The Phobos hook `FootClass_Paradrop` replaces the Infantry and Unit
`SpawnParachuted` slots (`0x7EB140`, `0x7F5D58`). After the base
`ObjectClass::SpawnParachuted` succeeds, it reads
`Owner->IsControlledByHuman()` and queues the type's mission, falling back to
the global, for an Infantry or Unit. Only Infantry then plays its Paradrop
sequence. VERA runs the same branch from `spawn_parachuted` only while
`RuleSet::phobos()` is on; with Phobos off the stock Infantry and Unit paths
above are unchanged. The Ares non-infantry drop path reaches the same function,
so a Unit dropped by `AircraftClass_Paradrop_Units` takes its configured
mission too.

A queued mission changes a match's decisions, so the globals and every authored
type override enter `RuleSet::simulation_config_hash` under
`phobos-paradrop-mission-v1`. Default values add no tag.

## Residuals

The hook also raises `TechnoExt::OnParachuted`; that transient belongs to the
separate falling-damage feature and is not changed here. Because this port does
not set it, a paradropped Infantry or Unit will lack that feature's
falling-damage exemption once Phobos's falling damage is ported; until then the
flag has no consumer here. A mission name outside the table is ignored by the
globals and retains the type's previous override; only custom data reaches this
case.

VERA starts the Infantry sequence through the existing
`infantry_do_action(DO_PARADROP, force)` owner instead of a literal
`PlayAnim(Sequence::Paradrop)` call. That reproduces the action through VERA's
action model, but it is not a per-instruction port of Phobos's call.

This feature does not load Phobos DLLs or establish complete mod compatibility.
