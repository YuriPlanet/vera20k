# The auto play layers

The code dependency contract remains L3 → L2 → L1. For the maintained product
requirements see [spec.md](../autoplay/docs/spec.md); for the migration from
the existing AssistBrain see [architecture.md](../autoplay/docs/architecture.md).
The target architecture does not imply that every existing responsibility has
already migrated.

```text
app / player authorization ──► sim::autoplay (host facade)
                                     │
                                sim::strategy  L3: decide
                                     ▼
                                sim::control   L2: coordinate / admit
                                     ▼
                                sim::behavior  L1: execute
                                     ▼
          native mission / combat / movement / production owners
```

## Responsibilities

| Layer | Existing seam and intended responsibility | Must not |
|---|---|---|
| L3 `sim::strategy` | `AssistBrain`, strategic objectives and capability demand | Write simulation state; name L1 directly; issue bypass commands |
| L2 `sim::control` | `Brain`, `Outbox`, `ControlBoard`, observation, budget and managed-state owners; coordinate task allocation and admission | Name L3 or duplicate native mechanics; independently choose house-wide strategy |
| L1 `sim::behavior` | `Goal`, `Funnel`, views and local managed routines; execute within the task | Name L2/L3; seize a new strategic objective; write simulation state outside native owners |

`src/architecture_guards.rs::sim_ai_layers_depend_one_way` checks the original
one-way source dependency rule. Respect it while migrating; define a lower
shared read-only interface or a port on the appropriate side rather than
introducing a dependency cycle. Existing assist submodules still combine some
strategic, coordination and execution responsibilities. Move one verified
chain at a time.

## Existing ownership

- The host owns a board for a house. The app owns the player-facing session,
  switches and presentation mirror.
- `control::observation` projects native state. Static rule knowledge, cached
  derived values and instance state must stay distinguishable.
- `control::brain` declares the port and outbox; `control::board` owns the
  final frame admission and command budget. `control::micro` owns managed
  phases and scope/lifetime cleanup. Native simulation owners apply actual
  game effects.
- Direct orders and managed routines must not compete for the same object.
  Existing AssistBrain task/track/operation owners remain in effect until
  their specific chain is migrated. Never create another independently
  authoritative task ledger.
- Managed routines use the same native funnel. Waiting, rejection,
  hand-back and successful outcomes are distinct. Actual life, ownership,
  player scope, team/service state and native readiness matter.
- The old external schema in `control::external` is a reserved interface
  seam; its existence is not a running transport or a dependency on an
  external learned controller.

## Shared knowledge and host boundary

Shared capability and spatial models provide read-only decision inputs.
They are not another command owner. Optional MOD semantic knowledge cannot
override native legality, observed state or player authorization. The host
is a product boundary, not L4; the native engine is the runtime below all
three layers.

## Evidence and recorded gaps

Read [current status](../autoplay/docs/status.md) for measured behavior
and [coverage](../autoplay/docs/coverage.md) for required game capabilities.
The previous layer document described older implementation gaps (including
fog, defensive superweapons and expansion). They are retained in the
pre-cleanup archive as historical evidence, not a claim that the same gaps
still hold. Existing code and tests must be inspected to determine which
specific capability is present, native, actively used, and actually verified.

See [autoplay.md](autoplay.md) for the native actuation and host contract.
