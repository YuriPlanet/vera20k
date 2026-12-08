---
layout: default
title: "AI mass team phase"
lang: en
---

# Team checks are phased per house, and a hundred houses wait forever

A VERA option, off by default. With it off, computer players restart their team
check as in the original game.

```ini
[General]
AIMassTeamPhase=yes   ; default no
```

A mod's `rulesmd.ini` or a map can set it. In an online game every player needs
the same rules, which the rules compatibility check compares.

## What the original does

`HouseClass::SetDifficulty` (`0x004F6EC0`) restarts the house's team-creation
timer at the current frame plus

```text
TeamDelays[difficulty] + 175 * HouseIndex
```

frames (`0x004F7102..0x004F712D`). The phase exists so that an eight-seat game's computers
do not all restart their team check on the same frame: with the retail
`[General] TeamDelays=2000,2500,3500`, read hardest first, a Brutal house 1's
first check is at 2,175 frames, house 7's at 3,225.

That is fine for eight seats. It is not fine for a mass-skirmish map. VERA20k
counts team timers in native logic frames, 15 per second
(`RA2_LOGIC_FRAMES_PER_SECOND`), so a map with 120 computer houses (indexes
0–119) means:

| House index | First team check, Brutal |
| --- | --- |
| 1 | 2,175 frames, about 2.4 minutes |
| 40 | 9,000 frames, 10 minutes |
| 80 | 16,000 frames, about 18 minutes |
| 119 | 22,825 frames, about 25 minutes |

Nothing else about the house is delayed. Buildings keep coming because the
update's AI-activation step sets the production latch from `CurrentIQ`
(`update_ai_activation`), while combat units come from teams, which only the
team check creates. A team made of the last seats therefore builds a base and
never attacks for the first twenty minutes or more — which reads as "the other teams
are broken", not as "they are waiting their turn".

## What the option changes

- **The phase wraps.** With the option set, the phase reuses the eight retail
  seat phases:

  ```text
  TeamDelays[difficulty] + 175 * (HouseIndex % 8)
  ```

  Houses 0 to 7 keep their exact retail delays, so a normal eight-player game
  is unchanged. House 8 restarts with house 0, house 119 with house 7, and the
  eight phases still spread the checks instead of putting every house on one
  frame.

- **Nothing else moves.** `TeamDelays=` itself is untouched, the phase is a
  pure offset, and the timer's later restarts (`update_team_creation` uses
  `TeamDelays` alone) are unaffected.
- **Commanders keep it.** A commander's `TeamDelayPercent=`
  ([commander personalities](ini-commander-personalities.md)) re-paces the
  first check with the same wrapped phase.

Only the first check changes. After it, every house restarts on
`TeamDelays[difficulty]`, so the wrap removes a one-off wait, not a rate.
A computer that plays [VERA AI](vera-ai.md) restarts on VERA AI's own
`TeamDelays`, with the same phase.
