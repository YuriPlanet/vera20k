---
layout: default
title: "Optional Phobos ready-to-next-mission moving check"
lang: en
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# Optional Phobos ready-to-next-mission moving check

Vanilla refuses to end the current mission while the locomotor reports moving,
so a unit — including a jumpjet or hover unit that does not travel by cell —
must stop before it takes its next order. Phobos makes that read configurable.

```ini
[General]
ReadyToNextMission.MovingCheck=   ; boolean, default false (the moving read is skipped)
```

`UnitClass::Is_Ready_To_Commence @ 0x00744270` reads `Is_Moving_Now` at
`0x007442D6`; `InfantryClass::Is_Ready_To_Commence @ 0x00521B60` reads it at
`0x00521BA7`. Phobos's hooks at those addresses answer `false` without asking
the locomotor unless the key keeps the retail read, the object's queued
mission is `Unload`, or its current mission is `Enter`, `Capture`, `Eaten` or
`Sabotage`. `[General] ReadyToNextMission.MovingCheck=yes` restores the retail
defer; with Phobos off the key is not read.

Source: `FootClass_ReadyToNextMission_MovingCheck` at `0x007442D6` and
`0x00521BA7` (`src/Misc/Hooks.BugFixes.cpp`, hook length 6) and the
`RulesExt` read `[General] ReadyToNextMission.MovingCheck` in
`src/Ext/Rules/Body.cpp`. The key alone turns Phobos on for its game.

## Where VERA20K owns it

- `rules/ruleset/general.rs` — the key, default false.
- `rules/ruleset/country_side.rs` — `ready_to_next_mission_moving_check`,
  which answers the retail defer while Phobos is off.
- `sim/mission/readiness.rs` — `unit_ready_to_commence` and
  `infantry_ready_to_commence`, with `moving_check_applies` carrying the
  hook's exceptions; a skipped read needs no locomotor answer.
- `sim/mission/authority.rs` — `evaluate_ready` resolves the value once per
  readiness query.

## Residuals

- Only the moving read is configurable. The rest of each readiness predicate
  (deploy latches, firing and falling state, factory contacts and infantry
  Doing) stays retail.
- With Phobos playing, the default drops the defer for every Unit and Infantry,
  not only jumpjets: that is the hook's behaviour. The value enters the config
  digest while Phobos plays, so a peer that keeps the retail check is refused.
