# F2.1 initial native ownership and frame contract

Baseline 533b27e111. Implementation candidate; no dual native owner yet.

## Ownership inventory (from world/mod.rs, substrate.rs, world_map.rs)

- Global until explicitly decomposed: ScenarioSession and clocks, native/stable
  ID allocation, house alliance and economy, ProductionState (including held
  products), strategic AI/team roster, trigger runtime, superweapon authority,
  global deferred deletes, command ingress/order, RNG cursors.
- Regional candidates: EntityStore rows + their movement, health, missions,
  local occupancy and cell-list writes. A row alone is not a complete actor
  owner: miners, spawn/slave managers, transport references, animation and
  lifecycle membership must travel with their owner or stay globally ordered.
- Shared immutable: resolved rules/type handles and a truly immutable
  per-phase terrain/navigation read projection. WorldMap.resolved_terrain
  itself is NOT assumed immutable: bridges, overlays, ore, dynamic tiles,
  cell flags and zone repair are mutable native state.
- Ordered / unresolved: LogicVector/display membership, synchronous
  CallFollowUps, pointer expiry, pending deletes, lifecycle conversion,
  projectiles/waves, fog/vision, FireAnswers invalidation, RNG draw order,
  mutable cell authority. Do not duplicate these owners.

## Current executable contract

`spatial_contract::OwnerDirectory` validates unique stable identity ownership
for an immutable epoch. `propose_native_vertical_split` reads actual native
entity rows at a frame boundary; it is an audit proposal, not a transfer.
Unsupported limbo/dead/off-map rows fail closed. It does not certify building
footprints, other registries or dependency closure.

`PhaseReceipts` accepts explicit planned actor visits and declared local writes
with a frame/epoch/phase stamp. Missing, duplicate, stale and foreign writes
cannot complete the barrier; any invalid receipt poisons it. Receipt ordering
is deterministic for diagnostics only. Receipt completion is not proof that a
native worker ran, that its writes matched the declaration, or that a frame
committed. No frame is advanced by this module.

## Next integration

Use `master_frame.rs::run_logic_step`, `run_logic_suffix`, `commit_frame_tail`
and `object_turn.rs` to extract a real owned phase, not two entire independent
advance_app_frame calls. Start with one serial partition of the same native
state; preserve actual LogicVector order and synchronous receiver boundaries.
A native actor death can invalidate later FireAnswers inside the same frame:
do not turn the receipt barrier into a blind effect merge. After the serial
partition is equivalent at every committed frame, introduce actual independent
regional state owners, ordered resolution and parallel-safe work.

Three controls: single native world, serial partition, concurrent partition.
Report exact first hash divergence, nonzero cross-region ordered resolution,
actual worker execution/overlap, and failure/stale receipt injection. F2
verification remains NOT_COVERED until these execute on native state.
