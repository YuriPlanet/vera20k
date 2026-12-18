# AutoPlay functional design specification V2.1

## Autonomous bot + player-delegation system

**Status:** Current development baseline. V2.0's product direction was confirmed;
V2.1 adds authorization, general capability coverage and behavior constraints.
This document does not claim that the source already implements everything.
**Scope:** RA2/YR and engine-supported mods on VERA20K, skirmish, and campaigns
with publicly understandable objectives.
**Supersedes:** the previous three-layer design specification. The player-first,
rules-driven, native-execution and verifiability principles are retained. Valid
features from the older spec were migrated to [coverage](coverage.md).

## 1. Product definition

AutoPlay is a **player-side delegation system for game accessibility that runs,
internally, a bot capable of playing the game on its own.**

The bot should have autonomy comparable to a conventional game AI in
development, combat and objective completion. AutoPlay's value is offering that
capability to the player: the player chooses which operations to keep and
delegates the inconvenient or unwanted ones to the bot.

The goal is not to force the player to leave the game, but to let the player
participate in a way that suits them.

**Priority:** native legality and explicit player authorization are hard
constraints; only within them do strategic value, scheduling priority and local
combat gain compete. Player-first must not be read as a way to bypass rules, nor
may an AI safety or efficiency goal be read as license to seize control the
player reserved. When information is not legitimately available, scout or
degrade gracefully rather than pretending to know everything.

- **Manual:** the player operates; the bot performs no unauthorized action.
- **Partial delegation:** the player authorizes economy, production, forces,
  abilities or specific unit groups, and the bot shares the workload.
- **Full delegation:** the bot handles all authorized game functions; the player
  may still intervene at any time.

Hidden automation in competitive online play is not a goal. The default is
local or licensed single-player use; multiplayer requires the game environment's
explicit authorization and fairness guarantees.

## 2. Core architecture: one outer layer, three inner layers

```text
Human player
       |  authorization, objectives, takeover
       v
AutoPlay Host (delegation system)
       |  authorized scope and objectives
       v
+------------------------------+
| Autonomous bot               |
| L3 Strategy       what to do  |
| L2 Coordination   who does it |
| L1 Execution      how to do it|
+------------------------------+
       |  native commands
       v
Native runtime (game engine)
       |  native observations and actual outcomes
       +-------------------------> host and bot

Shared game knowledge
  actual rules + capability model + mod knowledge + spatial world model
  queried by all three layers; never issues commands itself.
```

The delegation host is not a fourth strategic brain. The native engine is not
part of the bot's three layers. Current code dependencies and migration
boundaries are in [architecture](architecture.md).

| Component | Owns | Must not |
|---|---|---|
| AutoPlay Host | authorization, start/stop, control authority, status, player objectives and takeover | command every tactic on the bot's behalf; silently retake control the player kept |
| L3 Strategy | global picture, objective selection, approach, force demand, trade-offs | directly control individual unit actions |
| L2 Coordination | assign executors by capability, organize teams, resources and task lifecycle | own every individual shot as an independent strategy |
| L1 Execution | autonomous engagement, movement, risk avoidance, special operations and real progress | pursue local optima outside the task scope |
| Shared knowledge | provide real rule capabilities, terrain, intelligence and risk data | own command authority or change actual rules |
| Native engine | game mechanics, command admission, outcomes and authoritative state | alter retail gameplay or bypass limits to strengthen the AI |

The existing `AutoPlayHost`, `Brain`, `Observation`, `ControlBoard`, `Funnel`,
`TaskLedger` and native receipts are reusable. Keep migrations revertable and
avoid leaving two implementations that can command the same unit at once.

## 3. Design principles: code-driven, weak technical dependencies

This is a rules-driven, code-implemented game AI. "Weak dependencies" means
these technologies are not required for core function; it does not deny their
research value.

| Dependency to weaken | Design choice |
|---|---|
| Neural networks, deep and reinforcement learning | auditable rule inference, utility scoring, state machines and task scheduling are core; learned models may be optional additions |
| Large training sets and repeated training | supported mechanisms come from actual rules and observation; gameplay data is mainly for validation and calibration |
| Runtime LLMs, remote APIs, online inference | the core bot runs locally in native code; an optional language interface only submits structured player intent |
| Large GPUs or dedicated hardware | shared caches, spatial indexes and deterministic budgets; performance is measured, not assumed |
| Fixed nations, units, maps and campaign scripts | use legal production conditions, real weapons, map relations and public objectives; special knowledge is managed explicitly |
| High-frequency full-map heatmaps and unbounded search | prefer regional evaluation and coarse grids; precise native queries for dangerous contact |
| Changing native rules to "enhance" the AI | always use actual rules and player-available mechanisms, respecting legal observation, command entry and game constraints |

Generative AI may assist in understanding code, writing tests and organizing
reports during development, but runtime core capability must not depend on it.

## 4. Game knowledge: helping the bot understand the game

### 4.1 Automatic knowledge (default)

Each match initializes a shared capability model from the effective `RuleSet`
and scenario. Do not invent weapon formulas or production rules that contradict
native behavior.

| Knowledge | Typical content |
|---|---|
| Combat | weapon modes, valid targets, armor matching, damage, range, control, immunity and special effects |
| Mobility | speed, land/sea/air, passability, real pathfinding, transport and deployment |
| Production and tech | producers, prerequisites, legality, cost, build limits and power |
| Economy | collection, unloading, transport efficiency, income bonuses and base investment |
| Special | capture, infiltration, garrison, repair, superweapons and combined abilities |

Static profiles may share caches; live attributes (current weapon, deployment,
crew, ammo, health, allegiance) must come from actual native observation.

### 4.2 Optional mod knowledge (explicit additions)

Complex mods may encode special abilities whose tactical meaning rules alone
cannot express. A local, versioned, reviewable knowledge base is allowed for
this purpose: it helps the bot understand complex units, not change the game or
pre-write cheat scripts per mission.

| Entry field (design target, not an existing file format) | Purpose |
|---|---|
| schema_version / knowledge_id | format and identity of the entry |
| mod_id / rule_identity / type_key | applicable mod, actual rule identity and object type; avoid same-name ambiguity |
| capability_tags | composite roles, special effects and required supporting abilities |
| conditions / constraints | when the ability applies and when it cannot be used |
| evidence / author / confidence | traceable basis: rules, native docs, measurement or maintainer explanation |
| validation_cases | natively verifiable prerequisites, effects and limits |

For example, if a mod vehicle has long-range attack only when carrying a
specific crew and deployed, an entry can describe that composite ability's task
eligibility and constraints, but the final attack permission still depends on
the actual crew, deployment and native weapon.

Knowledge requirements:

- Core defaults work on retail rules with no extra configuration; special
  mechanics may be added explicitly, without requiring every mod to be
  zero-config.
- Native legality, actual state and game mechanics have final authority. An
  entry cannot bypass `CanBuild`, native weapon selection, vision, player
  authorization or any admission gate.
- Human knowledge adds missing semantics rather than silently overriding
  reliable native facts; conflicts, rejected entries and degradation are
  inspectable. Revalidate when rule identity changes.
- The first version allows only structured, verifiable data: no untrusted
  scripts, no automatic online download of unknown strategies, no exposure of
  unscouted live enemy information.
- Report clearly when behavior comes from inference, knowledge additions,
  unknowns or unsupported mechanics. Without knowledge the bot still runs with
  available capabilities. Prefer native capability expressions; type-key
  additions must be scoped and must not cover every same-named mod.

## 5. Spatial world model: understand the board, not high-frequency global diffusion

Board-level strategic evaluation serves all three layers; it is not an
independent command system. It combines:

1. **Region graph:** bases, ore fields, land connections, islands, bridges,
   sea/land routes and usable combat lanes.
2. **Coarse influence field:** ground, air and naval threats, control threats,
   friendly support, resource value and intelligence freshness.
3. **Precise local queries:** real weapons, target attributes, native
   reachability and the paths actually in progress.

Start with low-frequency coarse grids, shared spatial indexes and bounded
candidate queries, experimenting at 4x4 or 8x8 native-cell scale. Add incremental
refresh or local refinement only if measurement justifies it. The coarse grid
only screens candidates and scores regions; it cannot prove a specific unit is
safe. High-risk mechanics such as mind control must keep precise matching and
path checks.

Use one region policy vocabulary: HOLD, TAKE, CONTEST, CONTAIN, BYPASS, RAID,
SCOUT. Adjust dynamically by value, feasibility, expected cost and real
progress; never hard-code strategies to map names. Keep necessary faction
identity and local relations for multiple enemies, without copying a full
high-precision field for every unit or every enemy unconditionally.

## 6. Functional requirements and observable behavior

### 6.1 Strategy: what to do

| ID | Function | Required in-game behavior |
|---|---|---|
| S01 | Global strategy | choose protection, contest and attack directions from real objectives, economy, army, tech, known terrain and intelligence |
| S02 | Economy and tech | build a legal income and production system; critical buildings are not neglected because of meaningless repeated expansion |
| S03 | Protect production core | detect crisis before the last critical production capability is lost; defend, restore or relocate when possible |
| S04 | Mass advantage | identify strong main-line capabilities with supporting AA and screens; concentrate them under legal economy |
| S05 | General solution and finish | when an approach is blocked for a long time, check real alternatives, adjust objectives or add capabilities instead of idling a large army forever |
| S06 | Scenario adaptation | fight normally under limited tech, force and funds; adapt to 1v1, playable larger skirmishes and real campaign objectives |

### 6.2 Coordination: who does it

| ID | Function | Required in-game behavior |
|---|---|---|
| C01 | Unified tasks | every controllable object has one primary task owner with clear failure, completion and release rules |
| C02 | Army organization | assign common main objectives, screens, AA, long-range fire and follow-up replacements; local actions do not break overall mass |
| C03 | Joint special ops | engineer capture, IFV/boat/air transport, spy, garrison, repair, superweapon and combat fire can cooperate |
| C04 | Resource coordination | allocate by real production lines, funds, power, units and other commitments; do not lock the whole budget to a future illegal goal |
| C05 | Blocked feedback | organize alternatives or escalate when a task lacks routes, fire or support; no endless no-change retries |

### 6.3 Execution: how to do it

| ID | Function | Required in-game behavior |
|---|---|---|
| E01 | Autonomous engagement | distinguish natively attackable from worth attacking; exploit real weapon and target matchups; inefficient sniping is not the norm |
| E02 | Continuous execution | keep pressure and effective fire while the target is valid; do not switch tasks on tiny score differences |
| E03 | Continuous risk avoidance | keep checking real routes and new threats while marching or engaging; avoid repeatedly feeding units into the same known mind-control danger |
| E04 | Cooperation | support, screen and maintain AA within the task scope; do not leave the army to chase |
| E05 | Special operation completion | keep capturing after engineer unload; judge spy, repair, garrison and superweapon completion by real effect |
| E06 | Autonomous recovery | retreat, resupply, repair and re-engage reasonably; record causes and release invalid tasks after failure |

Full game capability coverage is in [coverage](coverage.md). These are desired
behaviors, not claims that the AI never loses units or that every task must
succeed. Reasonable risk and tactical sacrifice are allowed; what is forbidden
is repeatedly committing force that creates no real gain under the same known
conditions.

## 7. Delegation and accessibility requirements

| ID | Function | Observable behavior |
|---|---|---|
| H01 | Easy start/stop | a clear, configurable, low-effort input or menu toggles assistance without complex key sequences |
| H02 | Scoped authorization | the player can independently authorize economy/production, forces, abilities and object scope, and knows the current scope |
| H03 | Player takeover | from the next native admission boundary no conflicting AI commands are submitted for that scope; already queued native actions are cancelled or replaced as far as legally possible, with any non-cancellable parts stated |
| H04 | Resume delegation | delegation resumes only after explicit authorization or a previously understandable recovery rule; no silent retaking |
| H05 | Status | the player can read current objectives, important actions, failure causes, pause and takeover state; key information is not color-only |
| H06 | Safety and fairness | no native state modification, no illegal live enemy reads, no use of the assist interface in unauthorized online play |
| H07 | Experience | reduce the player's operation load while letting them keep the activities they want to play themselves |

Group-scope switches, hotkeys and the host are only the current foundation;
all takeover, authorization and receipt behaviors still need verification.

**Takeover scope and timing:** the current build has global/three-domain and
player-group-scope switches; it does not yet justify claiming full permanent
takeover semantics for any single click. The target design must distinguish
continuous authorization, short manual action, explicit takeover and
re-authorization, and check the latest authorization before final admission.
Pausing forbids new unauthorized AI commands but does not guarantee already
effective native tasks stop immediately; cancel, stop and resume must also
respect native limits and player intent. Group scope must not change silently.
H07 needs real user research; bot win rate cannot substitute for it.

## 8. General solutions: target the game, not a single unit type

A general solution is reusable across maps, factions and supported rule
variations, not a formula that wins every match.

The common process: observe current conditions -> keep survival and economy ->
unlock genuinely valuable capabilities -> concentrate local advantage ->
complete a verifiable objective -> adapt strategy to the result.

| Situation | Reasonable general response |
|---|---|
| Funds and tech available | pick a strong main-line capability suited to the enemy and objective, build mass, add AA and screens |
| Tech or build capability missing | do not wait for tech that never comes; use existing forces, public objectives and legal special abilities |
| Mind control or strong defense blocks the way | evaluate safe long-range fire, power denial, air, naval or alternate lanes; if none works, stop feeding units and report |
| Engineer needed for capture | choose safe, effective walking or transport, not always IFV; judge success by actual ownership |
| Base raided | protect critical production and counter by real threat; do not lose the base to keep a fixed formation |
| Enemy remains but the army stalls | check vision, reachability, effective weapons and approach, then change the blocked plan |

Prism/Tesla/carrier combinations are examples of general solutions, not
hard-coded requirements; new rules may implement equivalent capabilities with
other types. 10-20 main-line units is a testable mass-purchase target, not a
hard prerequisite for a campaign attack.

## 9. Task contract and result feedback

Every long-lived task records at least: task ID, objective, region or object,
priority, executor and role, authorization and constraints, actual completion
condition, deadline, blocked reason and observed progress.

Task lifecycle is finite: pending -> executing -> done, or blocked/withdrawn ->
rescheduled -> released. Execution may fire, avoid and request support
autonomously within a legal task, but must not hold an invalid task indefinitely.

Every important action should be traceable: proposal -> native admission ->
actual execution -> actual result. Distinguish `Queued`, native waiting,
rejection, player takeover, death/loss of control and completion. A receipt
proves only its own stage: capture requires actual ownership, attack requires
real progress, production requires real delivery.

## 10. Performance, reliability and explainability

- Use native Rust, local execution, per-match independent state; share rule
  profiles and spatial data instead of scanning the whole map per unit.
- Evaluate global strategy and coarse spatial data at low frequency; prioritize
  local danger and permission changes. Set initial periods and budgets by
  measurement, not by wall-clock interruption of simulation decisions.
- Batch and rotate fairly across large armies; make newly observed danger and
  player takeover never wait behind ordinary backlog for long.
- Provide per-stage timing, task/command origin, blocked reasons and version
  identity. Explain in game terms ("no fire that can reach that tower"), not
  only internal IDs.
- The same inputs, rules and authorization sequence should yield a reproducible
  native command stream, unless a non-deterministic experiment is explicitly on.
- Shadow evaluation must not change actual commands; switchovers must be
  independently revertable. Diagnose real computation for regressions rather
  than masking them by global throttling.

## 11. Scope, change and release

**Principles that must hold:** final player control, native legality, the
three-layer split, shared knowledge without command authority, rules-driven
operation with optional knowledge additions, and reviewable evidence.

**Adjustable through review:** grid size, scoring weights, update periods,
force targets, task deadlines, caches and concrete data structures. This
specification freezes behavior and boundaries, not unverified algorithm
constants.

Any new design first states its requirement ID, known problem, observable
success condition, performance budget and rollback plan. Features without
evidence stay marked as candidates; stacked special-purpose patches do not
replace systemic improvement.

This project does not promise world-first results, zero-config support for
every mod, completion of every campaign or benefit for every player. Releases
keep an independent brand, open-source license and corresponding source, and
state the supported mechanics and known limits. User research and publications
follow their own privacy, ethics and submission rules.

**Final definition:** AutoPlay uses native rules and a code-driven bot to
provide game capability, and an independent delegation layer to give the player
authorizable, understandable, take-overable assistance. The computer performs
the operations the player wants to delegate; the player keeps the game they
want to play.

## SkyLyn Native migration boundaries

Native player assistance and fully delegated play share one intelligence
implementation, with authority supplied by the host. Migration is progressive:
existing AutoPlay abilities and player control are retained until their
replacement has passed the relevant behavior and architecture checks. Knowledge
and recommendations do not confer control permission. Player takeover and
legal observation remain mandatory in every mode. A proposal, queue acceptance,
observed effect and verified task completion are distinct facts.

This development phase does not introduce WASM, network control, LLM decisions
or replacement of the native computer opponent. See the
[development plan](skylyn-development.md) for sequencing.
