# VERA AI

Computer players in a skirmish or an online match play VERA AI: the original
game's AI with VERA's own values for some of the rules keys it reads. It sends
teams out more often, builds more base defenses, repairs sooner and spots
a firing Mirage Tank more often, and it builds more war factories when it has
money to spare. It gets no extra money, faster building or free units beyond
what the original's computer players get.

VERA AI is a VERA improvement and the default. The original game's AI is one
switch away.

## Who plays it

- Every computer seat of a skirmish or network match, at every difficulty.
- Not human players, campaign missions or a map's own houses: they play the
  original game's AI.
- Not the computers in a game whose mod ships its own rules (`rulesmd.ini`).
  Those rules set the mod's own AI keys, so its computers play the original
  game's AI unless they set `[General] VeraAI=yes`. A mod that ships no rules,
  such as a map pack or new art, plays the original game's rules and VERA AI.

## In RA2 Mode

The computers of a [RA2 Mode](ra2-mode.md) skirmish or network match play VERA
AI too, on Red Alert 2's own AI: where Red Alert 2's computer plays differently
from Yuri's Revenge's, both VERA AI and the original game's AI follow Red
Alert 2. VERA AI's values apply as below, with two differences that follow
what Red Alert 2 reads:

- Red Alert 2 counts base defenses for the Soviets and the Allies only, so a
  computer on any side but the Soviets' takes `AlliedBaseDefenseCounts=`,
  never `ThirdBaseDefenseCounts=`.
- Red Alert 2 reads no `AISuperDefenseProbability=`, so VERA AI keeps the
  match's.

Set `[General] VeraAI=no` in the match rules to use Red Alert 2's original AI.
For an offline match, you can also select the Original AI box.

## Turning it off

- **Options, Game Options, Original AI** (`[VERA] OriginalAI=yes` in VERA.INI):
  the computers of the next offline match, a launcher's one-human match among
  them, play the original game's AI. Online rooms and a launcher's network matches
  ignore the box, so every player there meets VERA AI and a room has nothing
  new to agree on. The launcher probe's rules digest leaves the box out, as it
  leaves out the Building Production Queue, so a one-human launch that checks
  it (`ExpectedRulesDigest`) is refused while either is on, with the reason.
- **`[General] VeraAI=no`** in a mod's `rulesmd.ini` or a map turns VERA AI off
  for every computer in that game, online too. The Original AI box writes this
  key into the rules each offline scenario starts from.

```ini
[General]
VeraAI=no   ; default yes
```

## What it changes

Each key below is a rules key the original AI already reads. A computer that
plays VERA AI reads VERA's value in its place; all else is the original
game's AI and the match's rules. The values are built into the game
(`src/rules/vera_ai.ini`); a mod or map does not change them. Lists run hardest
first, as the rules' own lists do: Brutal, Medium, Easy.

| Key | VERA AI | Retail | What it decides |
| --- | --- | --- | --- |
| `TeamDelays=` | 900,1500,3000 | 2000,2500,3500 | Frames between team-creation checks, so how often teams set out. The first check still adds the house's phase, 175 frames per house. |
| `TotalAITeamCap=` | 45,35,30 | 30,30,30 | The most teams the house runs at once. |
| `AlliedBaseDefenseCounts=` | 30,22,6 | 25,20,6 | Base defenses in an Allied base plan. |
| `SovietBaseDefenseCounts=` | 30,24,6 | 25,22,6 | The same for the Soviets. |
| `ThirdBaseDefenseCounts=` | 30,24,6 | 25,22,6 | The same for Yuri. |
| `RepairDelay=` | .01,.015,.05 | .02,.02,.05 | Minutes a damaged building waits before the house decides on its repair again. Retail has one value in each difficulty section. |
| `AISuperDefenseProbability=` | 100,80,25 | 90,50,10 | Percent chance to raise a Force Shield when a superweapon is aimed at its base. |
| `DisabledDisguiseDetectionPercent=` | 40,15,5 | 15,5,2 | Percent chance one of its units sees through a Mirage Tank that has just fired. |
| `AIAutoDeployFrameDelay=` | 5,15,60 | 15,25,100 | Frames its guarding infantry wait before they deploy. |

VERA AI also reads `MinimumAIDefensiveTeams=` and `MaximumAIDefensiveTeams=`
from its file, which leaves them at the match's values: retail's 1 and 2 did
better in head-to-head play than keeping fewer or more teams at home. The
base-defense counts take the place of a side's Ares `AI.BaseDefenseCounts=` too.
A commander personality's `TeamDelayPercent=`
([commander personalities](ini-commander-personalities.md)) scales VERA AI's
`TeamDelays=`, and `AIMassTeamPhase=` ([mass team phase](ai-mass-team-phase.md))
wraps its phase as it does the original's.

### More war factories

The original game's AI builds one war factory. A VERA AI computer builds more
when it has money it cannot spend: while it holds `ExtraFactoryCredits=` and
every war factory it has planned stands, it plans one more as its next
building, up to `WarFactoryCounts=` (the first included). Its war factories
build vehicles side by side, and each past the first makes them all come out
sooner by the match's `MultipleFactory=` (retail `.8`: with a second one a tank
takes 80% of the time, with a third 64%), so three can put out up to about 4.7
times the vehicles of one. The number follows the match: a computer on a rich
map, or with more starting money, builds more of them, and one short of money
builds none. A destroyed one is built again, as any planned building is. Only
Brutal computers build extra war factories; Medium and Easy ones keep the
original's one.

| Key | VERA AI | What it decides |
| --- | --- | --- |
| `ExtraFactoryCredits=` | 5000,5000,5000 | Credits it holds before it plans another war factory. |
| `WarFactoryCounts=` | 3,1,1 | The most war factories it plans, the first included. |

These two keys are VERA AI's own; the original game's AI reads neither. A
computer plans no war factory it may not build: none past the build limit the
game holds it to (`BuildLimit=`, or NPatch's `AIBuildLimit=`) and none without
its prerequisites, since a planned building it may not build stops its base.
One that finds no room waits at the end of its plan, so the rest of its base
still goes up, and it plans no other while that one waits. In a mod whose
computers' war factories take turns (Ares's `AllowParallelAIQueues=no`,
Phobos's `ForbidParallelAIQueues` keys or NPatch's
`DisableParallelAIQueues=yes`), extra war factories only make vehicles come
out sooner.

The values were tuned in headless VERA AI against Original AI matches (below)
at Brutal, both sides on the same country. On nine two-player maps, each played
from both seats as Soviets, Allies and Yuri, VERA AI won 16 of 54 matches and
Original AI 8 before it built extra war factories, and 22 to 4 with them. Of
the 28 that 60,000 frames then did not decide, half of them as Allies, VERA AI
was ahead in 24. On six more maps (GoldSt, Kaliforn, PowdrKeg, Transylv,
Tsunami and IsleLand) the extra war factories took it from 5 wins against 3 to
12 against 3. Three war factories at most did better than four.

## Saves, replays and online play

A save keeps the AI each computer plays. A save from before VERA AI loads its
computers as Original AI, the AI they were playing. A replay keeps the player's
rules, the Original AI box among them, so it plays back the AI it recorded. A
skirmish or online replay from before VERA AI that has computers in it is
refused when it starts, since its computers played Original AI.

VERA AI changes no message between game, lobby and relay. Every player in an
online room runs the same build (a different build is refused when it joins),
so all of them play the same computers. A mod or map's `VeraAI=` is part of its
rules, which the rules check compares.

## Head-to-head matches

`sim-bench` plays a whole skirmish headlessly and can seat one AI against the
other:

```sh
python -m tools.cargo_run -- run --profile fast -p vera20k-core --bin sim-bench -- \
  --map Death.mmx --scenario skirmish --computers 2 --watchers 1 \
  --difficulty hard --country Russia --original-ai 2 --seed 1 --ticks 60000
```

`--original-ai 2` seats `Computer2` as Original AI and the other computer as
VERA AI. `--watchers 1` makes the match end when one side is defeated, with a
`match decided` line naming the winner's AI. Each run ends with one `computer`
line per computer: what it has left, what it spent and built, and what it lost.
Run each map and seed twice with the seats swapped (`--original-ai 1`), since a
start position can decide a match on its own.

## Code

- `src/rules/vera_ai.rs`: `AiProfile`, the built-in values (`VeraAiRules`), and
  `AiRules`, which gives each AI consumer the list its house reads.
- `HouseState::play_ai_profile`: the skirmish launch (`populate_launch_houses`)
  sets each computer's AI once, after `SetDifficulty` (`0x4F6EC0`), and re-arms
  its first team check and `RepairDelay` from VERA AI's values.
- The consumers: team creation (`ai_team_creation.rs`), base plans
  (`base_plan_generation.rs`), extra war factories (`vera_extra_factory` in
  `ai_base_building.rs`), superweapon defense (`superweapon/fire.rs`),
  disguise detection (`combat/greatest_threat.rs`) and infantry auto-deploy
  (`techno_ai/mission_handlers.rs`).
- `PersonalRules::original_ai` and `vera_ai::mod_scenario_root`: the Original AI
  box and the default for a mod's own rules (`AssetManager::mod_supplies`), both
  composed into the scenario's rules root.
