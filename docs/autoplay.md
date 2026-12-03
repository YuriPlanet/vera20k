# Auto play: native actuation and host

This is the engine-facing contract. The maintained AutoPlay product specification,
current status, strategy roadmap and player instructions live in
[autoplay/docs/README.md](../autoplay/docs/README.md). The earlier long scripted
injection roadmap and historical measurements are preserved in the pre-cleanup
archive, not treated as current policy.

## Native boundary

AutoPlay drives a house through the existing native command path. It is a
command producer, not a second simulation. `Observation` is the read-only
decision projection; `Brain::think` writes goals, orders and intents into an
`Outbox`. `ControlBoard` applies scope, ownership, budgets and native admission;
`behavior::order::Funnel` performs native readiness and command preparation.
The native mission, movement, combat and production owners remain authoritative.

Do not write gameplay state directly, bypass the gate, expose hidden enemy
state, or use trainer actions to implement policy. Do not reimplement native
weapon/production rules in a policy. The bot can use its own deterministic
decision state; that state is not a second authoritative simulation.

## Host and player controls

- `src/sim/autoplay/host.rs` is the facade for a `ControlBoard` and a selected
  `Brain`. `src/app/input/dispatch.rs::install_auto_play` selects the default
  `AssistBrain`; the `VERA20K_BRAIN=v2` override selects the older separate
  policy crate. `ScriptedPolicy` is a test/utility policy.
- `src/app/match_runtime/autoplay_session.rs` steps the host, supplies player
  group membership, and mirrors admitted commands into the sidebar projection.
- There are three independent work domains (`production`, `forces`, `abilities`)
  and a separate `grouped_only` scope. The master switch toggles the three work
  domains, preserving scope and the installed session. Group scope selects the
  grouped or ungrouped actors; house-wide actions still depend on work domains.
- The gate must use current scope and ownership. Disabling a domain prevents
  new orders of that domain; already queued or active native actions may
  continue. Do not claim arbitrary player clicks already implement persistent
  takeover. See the [current operating guide](../autoplay/docs/handover.md).

The desired player-authorization and takeover semantics are in the
[functional specification](../autoplay/docs/spec.md), not inferred solely
from the existence of switches.

## The three layers

See [ai-layers.md](ai-layers.md) for existing source dependencies and
[architecture.md](../autoplay/docs/architecture.md) for the target migration.
The host is outside the three decision layers. The engine is their runtime,
not a new AI layer.

## Results and determinism

Distinguish command proposals, queue admission, native waiting/refusal,
already-standing orders, actual execution and observed task outcomes. Use
the existing typed receipts and task lifecycles; do not count a submitted
command as a successful capture, production or attack.

Decision work uses stable ordering, deterministic budgets and explicit seeded
randomness where needed. Do not branch on measured wall time. Load static
knowledge before the decision loop; do not depend on network or cloud
inference. Replays record native commands and state hashes; a command-only
stream is not a complete record of policy ownership or game-world state.
Save/load continuity of policy memory is a separate requirement.

## Validation and residuals

[Current acceptance](../autoplay/docs/acceptance.md) and
[fixed-seed benchmark](../autoplay/docs/benchmark-v42.1.md) own the test
protocol. [Current status](../autoplay/docs/status.md) owns the verified
implementation and remaining problems.

The older v2 strategy crate still contains legacy choices and historical
residual comments; do not apply them to the default AssistBrain by inference.
The archived roadmap documents the original experiments and unconnected
rules. An existing native rule, test name or command path does not by itself
establish autonomous use or real success.
