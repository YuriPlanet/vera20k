# SkyLyn Native AP-022 candidate
Date: 2026-12-18. Parent: AP-021, commit ecd751c50ca9c49d8a820ebd40232f5e95b2686a,
tree d9df061cb87b942860eaa5d170121ef651306dab. This is a test candidate, not a
validated release. No WASM implementation, game-rule change, bundled retail
assets, network authority change, or new execution entry point.

## Contracts and ownership

* Native dispatcher adds transient AttemptId, owner, issue tick, authority
  generation to exactly one offline semantic queue entry. Queue admission,
  native dispatch and observed effects are separate. Metadata is excluded
  from saved queue equality/serde and gameplay state; presentation gets an
  empty journal. Native command execution, capacity, RNG and serialization
  semantics remain the engine's responsibility. Lockstep, raw packet
  expansions and frame ingress deliberately do not receive semantic tags.
* Dispatcher reports Applied or Refused. A conversion witness records the
  actual native source and resulting stable ID. A competing dispatch
  withdraws its old attribution. Placement and fresh house production bind
  only the exact native holder/product. Per-factory MOD queues, delayed
  product creation, walls without stable product IDs and missing proof remain
  unconfirmed. No refund or cancellation is inferred from a lost receipt.
* ControlBoard remains the sole common authority boundary for both assistant
  and full autoplay. Receipts from older control generations cannot advance
  current native execution callbacks. Already-admitted commands are not
  retroactively cancelled; actor-scope cleanup remains the existing policy
  owner. The conversion journal is transient, not save/replay persistence.
* The read-only Query adds a budgeted, currently visible terrain corridor.
  Air is a geometry lower bound; ground/water are conservative model paths.
  Failure/unknown/budget exhaustion never certifies native unreachability.
  Stamps include source INI hash; describe() still verifies full processed
  rule identity. Other legacy route callers still read native zone grids.
* operations::Director owns strategic operation identity and observation,
  not a second wallet or native actor/production leases. RestoreConstruction,
  RestoreIncome, ProtectCore and CrossRegion reuse the existing objective,
  census, owner/visibility and shared spending gates. Each cross commitment
  requests two distinct deliveries; a single bound product can be outstanding
  at a time. Lost undelivered holders restore only their unfulfilled quantity.
  Completing a batch does not automatically trigger replacement of every
  casualty; a later live target review can create a new batch. Unknown
  receipts withdraw the claim and impose bounded rest, never mark success.
* Recovery choices: no legal yard maker / independent income recovery can
  authorize one currently visible, safe, reachable recovery capture, through
  existing engineering owner and shared wallet. A mature healthy economy can
  buy a genuinely missing MCV prerequisite with a reserve for two vehicles.
  A sole yard below 70% health after a raid can warrant one backup maker
  when a bounded visible home plot preflight and real producer support it.
  The exact bound maker goes through existing home deployment, not a new
  command owner. Core alarms, ongoing raids, mobilization, essential economy,
  low power, actor scope and real production checks have precedence.
* Confirmed cross-region idle mass may seek a bounded compatible direct
  aircraft alternative (current contact, weapon verses, native stock,
  legal producer, surplus), in addition to the existing ships and carriers.
  Existing controllers own actual sorties, unloading, targeting and combat.
  No scripted seed/map/type names drive decisions.

## Scheduling and cleanup

120-tick cross procurement and recovery quote reviews, 30-tick recovery
capture review, 600-tick continuity support review, finite pending leases
and real ownership changes. Urgent legacy passes keep their ordering;
the new reviews do not depend on elapsed wall time. The original broad
decision pass graph has not been rewritten into a single global scheduler.
DeliveryProgress moved from regional_production to operations and is shared
by the actual multi-delivery batch and the regional single-product path.
Retired uncalled single-command receipt wrapper and stale ambiguity branch.
Historical unique-new-yard test helper is test-only, and legacy non-strict
pack compatibility, AP-020 experiment tags, v2 selector and external
benchmark inputs remain intentional compatibility surfaces.

## Research events

| Event | Meaning |
|---|---|
| skylyn_revision | Explicit candidate=AP-022, parent=AP-021, contract=1; distinct from historical ap020_revision. |
| skylyn_native_receipts | Cumulative matching-generation applied/refused and stale dispatch receipts; not confirmed game outcomes. |
| skylyn_operation | Local goal ID, purpose, target, open/replan/withdraw/no-longer-required or uncertain-holder outcome. |
| skylyn_operation_delivery | Exact distinct product was observed delivered; no claim of combat success. |
| skylyn_production_receipt | Fresh regional queue request with exact or unknown product. |
| skylyn_placement | Native result and whether original product identity matched. |
| skylyn_backup_proposed / skylyn_backup_bound | Backup proposal versus native product binding (not deployment success). |
| skylyn_continuity_support | Missing prerequisite purchase proposal (not a completed building). |

The benchmark runner accepts historical logs (missing new data = null) and
can require the candidate stamp with --require-candidate AP-022. Mixed,
missing or mismatched candidate receipts in normal matches are protocol
errors; raw log and terminal text are retained. Existing manifest/input,
binary, profile, run identity and log SHA guards continue to apply.
Distinct delivery IDs are deduplicated in diagnostics.

## Acceptance boundary

Five additional focused Rust tests are registered in the AP-022 plan;
all old AP-021 requirements remain. Native compilation, native fixtures,
client/architecture guards and gameplay/performance runs must still execute
on the maintainer's machine. No new victory result is asserted.

The nine-package plan remains the scientific scope rather than a claim of
full five-layer conformance. Remaining work: general operation/actor/seat/
fund/transport lease graph, persistent save/replay provenance, native MOD
per-factory and frame-ingress attribution, whole-assist legal-route audit,
full processed-rule identity on every cheap stamp, global query scheduler
and complete per-pass latency distributions, and broader regression fixtures
for scope, transport and recovery. These require native evidence and are
not silently represented by counters or approximations. Keep all failed
run receipts, including crash, wallclock and tick timeout.
