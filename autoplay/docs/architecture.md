# AutoPlay architecture and responsibility contract

This file implements the [functional specification V2.1](spec.md). The logical
architecture is fixed; the current code has not fully migrated. The engine's
existing one-way L3 -> L2 -> L1 dependency is preserved; no extra commander is
added to route around it.

## 1. System boundary

```text
Human player
    | Intent / Authorization / Takeover
AutoPlay Host -- status and presentation --> Player
    | authorized objective and scope
    v
L3 Strategy        objectives + capability demand + priorities
    v
L2 Coordination    task contracts + assignments + resource reservations
    v
L1 Execution       local decisions + native action proposals
    v
Command gateway    scope / legality / budget / receipt
    v
Native runtime
    ^
Observed state and actual outcomes (read-only feedback)
```

Shared knowledge (capability profiles, optional mod knowledge, spatial and
intelligence data) serves all three layers. It does not decide final objectives
and owns no units or commands. The command gateway is the runtime boundary;
the existing `ControlBoard` sits at L2 and `Funnel` at L1. Do not create a second
admission entry for diagram cleanliness.

The outer delegation layer only manages human-machine authorization, lifecycle
and feedback; it is not an L4. The inner bot can drive one faction autonomously
in headless tests through the same `Brain` interface, but player-side use stays
authorization-bound.

### Client integration after the app/engine split

The Entry layer owns the local `AutoplaySession`. `sim_tick_driver` steps it
exactly once before command draining or lending a new ordinary offline frame.
It does not step resumed frames, network modal pumps or recorded playback.
The existing `ControlBoard` still decides what can enter the native local
command stage. A paused host retains its tasks and delegation scope. A new
scenario or successful save restore drops the old host; tasks and reservations
are not saved. The user can explicitly enable AutoPlay again in the new world.

If AutoPlay can issue before a threaded tick, the driver uses the invalidating
`SimHost::tick_parts` path before the worker receives the world, rather than
reusing a presentation copy from before the local command writes. The worker
still owns native frame execution. The presentation crate consumes deferred
Factory links and mirrored production presses after cameo retention, using the
same strip owner as player input. Neither the session nor the strip writes
native production state directly.

## 2. Migration from current code

| Current source | Actual state / target responsibility |
|---|---|
| `src/app/in_game_dispatch/autoplay_controls.rs::install_auto_play` | installs a local-faction session, default AssistBrain; `VERA20K_BRAIN=v2` selects the early external strategy crate. Keep the host boundary. |
| `src/app/match_runtime/autoplay_session.rs`, `src/sim/autoplay/host.rs` | actual session, group scope, per-frame stepping, sidebar mirror. Add explicit authorization and takeover feedback; do not write another economy/combat strategy. |
| `src/sim/strategy/assist/` | current default strategy, still mixing economy, army, target selection, special ops and safety review. Migrate chain by chain; do not claim layering from directory names. |
| `src/sim/control/{brain,board,budget,observation,intent,micro}.rs` | existing Brain port, admission, budget, observation and delegation table. The coordination layer reuses these ports; define contracts and owners before moving state. |
| `src/sim/behavior/` | existing Goal, Funnel, local view and managed routine. Absorb general execution capability gradually, respecting the ban on reverse dependency to L2/L3. |
| `src/rules/unit_role.rs`, `assist/composition.rs`, etc. | existing rule capability inference and composition. Find duplicate computation and owners first, then extract shared capability; do not re-parse INI. |
| `assist/{tasks,tracked,joint_ops,asset_ops}.rs` | existing tasks, primary commands, joint ops and progress foundation. Migrate to one contract rather than coexisting long-term with these owners. |
| `assist/{terrain,threats,recon,navigation,safety,site_risk}.rs` | existing spatial, threat, memory and route review capability. The shared world model must reuse native observation and precise queries. |
| `autoplay/src/` | v2 standalone strategy crate and tooling; not the default AssistBrain directory. Do not move the crate wholesale yet. |
| `src/architecture_guards.rs` | existing code-dependency checks. New interfaces must satisfy them; to change one, provide the new dependency graph and tests first, never delete a guard outright. |

The [code-layer contract](../../docs/ai-layers.md) and
[native command notes](../../docs/autoplay.md) keep the low-level background.
They contain older stage descriptions; the current source and architecture
guards are authoritative.

## 3. Data contracts (target design, not existing Rust types)

| Data | Producer -> consumer | Minimum semantics |
|---|---|---|
| CapabilityProfile | compiled native rules/knowledge -> all layers | rule identity, type and base ability from real weapon modes, knowledge source, unknowns; live state queried separately |
| WorldView | Observation / spatial owner -> all layers | observed frame, vision/memory identity, region connectivity, classified threats, confidence; no hidden live enemy data |
| StrategicObjective | L3 -> L2 | objective ID, rationale, region/object, success condition, priority, resource and risk constraints, alternatives |
| TaskContract | L2 -> L1 | task ID, owner/role, authorized scope, cooperation dependencies, target, success condition, deadline |
| ActionProposal | L1 or migration adapter -> native gateway | executor, task/authorization identity, native Goal/Intent, expected effect, correlatable receipt |
| TaskFeedback | native observation and L1 -> L2 -> L3 | actual admission, waiting, progress, blocked type, result and release; distinguish suggestions from what happened |

Structure names and fields may change during review; semantics and a single
owner must be preserved. The existing `Brain::think`, `Outbox`, native orders
and receipts are the migration base; this document does not claim new APIs.

## 4. Task execution loop

1. Strategy picks a global objective with a feasible path and states its
   capability demand.
2. Coordination assigns a single primary task; it does not pretend readiness
   when the actual executor, resources or support are insufficient.
3. Execution picks targets, routes and weapons within the task, keeps effective
   fire, and continuously handles nearby and path dangers.
4. The native gateway admits by latest player authorization, ownership,
   legality and command budget. Do not report combined force when a required
   member is missing.
5. Observe real progress. Long periods without change produce a cause
   (unreachable, weapon mismatch, mind-controlled, budget wait, permission
   change, etc.), not just a different objective ID.
6. Coordination may re-pair; strategy may change approach. On completion or
   cancellation release every reservation. An old task cannot reclaim a new
   owner.

Danger and player takeover may interrupt a plan immediately, but may not skip
the native gateway. Already-effective native actions, task reservations,
admitted commands and actual success are distinct states.

## 5. Computation strategy

- Static rules and supported capabilities are shared by real rule identity;
  a unit's crew, deployment, weapon choice, health, ammo and control state are
  never cached as static facts.
- Spatial: region graph + coarse classified influence + precise local queries.
  Start with read-only, low-frequency full coarse-field rebuilds; decide after
  measurement whether to maintain incremental dirty regions.
- The coarse field screens, ranks and prices regions and support needs; **it
  must not override real mind-control or lethal-risk judgments with averages.**
- Deterministic work budgets, stable traversal order, fair rotation. Important
  danger and permission changes take priority; ordinary unfinished work may
  continue across frames.
- Do not copy a whole map per unit, nor copy all high-precision lanes for every
  enemy unconditionally; keep local faction identity, alliances and
  intelligence age.
- Timing data is for measurement only; do not truncate game commands by
  wall-clock by default. Record per-stage CPU time, candidate counts, path
  queries and backlog.

## 6. Migration discipline

Replace one responsibility chain at a time. Shadow mode must not change the
Outbox, command budget, RNG state or native state; it compares only decision
data and cost. Before enabling real new behavior, name the old owner, switch
point, rollback switch and the corresponding functional check. After a chain
migrates, remove the superseded control path; never leave two long-lived
competing commanders.

Do not move large file batches, force crate splits, change game rules or touch
the network/replay protocol in the early stage. A standalone bot crate is a
later engineering option, not a prerequisite for new functionality.

## SkyLyn Native migration: responsibility and host boundary

The existing engine dependency guard remains in force. L1 (strategic intent),
L2 (coordination), L3 (actor autonomy) and L4 (admission and native execution)
are SkyLyn logical responsibilities, not replacements for the old engine
directory numbering. L0 is shared read-only knowledge. These responsibilities
may coexist inside a component until a tested slice allows extraction.

* Observe using the delegated viewer's legal facts and effective RuleSet.
* Keep strategic decisions, persistent task/operation state, and actual
  execution evidence separate. Only L2 owns resource commitments.
* Reuse AutoPlayHost, AutoplaySession, ControlBoard, Outbox, Funnel and the
  native command queue. Native state remains authoritative.
* Assisted and fully delegated play use the same intelligence. Domain switches,
  group scope and manual reservation remain the current host authorization
  contract. Neither a mode name nor a prediction grants new authority.
* Keep logic independent of a specific guest SDK. Native is the only target
  in this migration; no WASM work or new native-to-guest ABI is required.

### House-intent admission

`sim::control::intent::IntentReceipt` reports the board tick, the actual
intent entry and its `AdmissionStatus`. It is not a native attempt ID or
an effect receipt. An intent may be queued, deferred (manual priority,
board budget, native capacity or cooldown), refused (control gate or native
queue), or suppressed by group scope. A gate refusal does not assert its
precise rule/authority cause. Cooldown only refers to recent admission; it
does not prove that a previously submitted action still stands.

`Brain::intent_receipts` is the typed consumer port for house intents.
The legacy callback adapter deliberately retains historical rollback ordering
and scope/cooldown silence for unmigrated policy consumers. Do not interpret
legacy refusals as actual execution failure.

For a ready building, the placement job records a proposal (type by job key,
cell, tick), then moves to awaiting placement only on matching queue
admission. Deferred/refused/suppressed proposals preserve the paid product
and candidate progression. The observation of actual placement, not admission,
is required before claiming delivery. The existing timeout and native
placement checks remain in force.

### Object orders, persistent tasks and L0

`Brain::order_receipts` is the corresponding typed port for actor orders.
Queued, standing, deferred, manual priority, refusal and scope suppression
are distinct admission facts. A standing order is not a fresh queue event;
neither is execution or effect evidence. Legacy callbacks remain compatible
while consumers migrate. Explicit group changes notify the Brain even when
paused; revoked actor tasks are released, but native in-flight actions are
not retroactively cancelled. Passenger release also checks the authority
and manual priority of actors affected by the release.

`control::knowledge_query` exposes read-only stamped, seat-bound answers with
evidence, completeness and caller-supplied deterministic work budgets. It
reuses native processed rules and observation instead of granting authority.
Missing, partial or budget-exhausted results are not negative rule decisions.
The current port covers type description, contact/memory, basic economy
and production quotes, resolved weapon records, direct fire, bounded regional
fire, candidate-site checks and a partial spy-entry quote. These are not
complete models of native special effects, navigation or destruction.

Task identities survive a refresh or proposal rollback, not reacquisition.
MCV conversion witnesses require matching queue admission and observation;
they do not yet supply native object-lineage proof. Regional production
admission is correlated with the proposed type and tick; its delivery ledger
distinguishes holders from distinct delivered actors. The current regional
routing producer requests single units, not a global batch operation.

See [the native work plan](skylyn-development.md) for migration and cleanup
gates.
