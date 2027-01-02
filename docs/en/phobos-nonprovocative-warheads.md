---
layout: default
title: "Nonprovocative warheads"
lang: en
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# Nonprovocative warheads

This Phobos feature runs in every build. It reads the key when Phobos plays in
the game (`[General] Phobos=yes`, the Options setting, or a Phobos key in the
game data). A stock game keeps its alerts and responses.

In `rulesmd.ini`:

```ini
[Warhead]                          ; WarheadType
Nonprovocative=false               ; boolean
```

With `Nonprovocative=yes`, hits from this warhead no longer provoke responses:

- Base-building damage does not trigger `RespondToBaseAttack`, so AI players
  do not send a defense response to attacks on base buildings or
  `ToProtect=true` TechnoTypes.
- A struck building sends no under-attack ping/EVA announcement and attaches
  no attacker marker; its ordinary hit reactions still run.
- A protected TechnoType hit sends no EVA warning, a miner under attack raises
  no warning sound/EVA event, and no TeamType report or `Whiner=true` team
  report is made.
- The native retaliation decision returns false, so a TechnoType hit by the
  warhead does not automatically retaliate.
- A surviving object raises no `attacked` trigger events (6/44, and Ares'
  84/83 attacked-trigger events when Ares plays); Kill, Destroy and
  actual-damage triggers still run.

Damage itself is unchanged: strength loss, death and triggers that test actual
damage still behave normally. The warhead only suppresses alerts, AI defensive
responses, reports, attacked trigger events and automatic retaliation. Manual
orders and scripted attacks still work.

## Notes

Ares EMP warnings are intentionally not suppressed (Phobos does not suppress
them either). VERA20K has no CombatAlert path to suppress. The
`ShieldClass::ResponseAttack` path is also suppressed: a shield-absorbed packet
from a `Nonprovocative=yes` warhead emits no building-under-attack or
harvester-attacked response.