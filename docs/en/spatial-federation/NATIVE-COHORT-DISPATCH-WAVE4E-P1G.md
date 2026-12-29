# Wave4E P1-G — observed cohort dispatch and dedicated Anim expiry
Status: candidate source; native Rust verification pending. No F2 acceptance.

## Executable scheduling policy

The native, offline regional-world path may opt in with
`VERA20K_SPATIAL_COMPUTE=parallel`, `VERA20K_SPATIAL_STORAGE=regional-world`,
`VERA20K_SPATIAL_COHORTS=observed` (or launcher `--mode parallel --storage
regional-world --cohorts observed`). Serial mode is also supported for
comparison. Fixed per-chunk assignment remains the default.

On a quiescent frame-start boundary, sample the already-existing native
dependency observation every 8 simulation ticks. Undirected retained edges
form deterministic connected components by their lowest physical chunk key.
A disappearing edge is retained for 24 ticks after the last observation;
renewal refreshes that time, and expiry permits a split at the next sample.
Hints are transient, not serialized or hashed, and create no new ownership
epoch or stable slot. Out-of-domain/unknown jobs remain ungrouped. Sampling
is not an admission decision, even when the observed graph is empty.

For **already independently admitted phase jobs**, group linked physical
chunks into a sequential group on one bounded-pool worker. Distinct groups
can run concurrently. Restore original result indices for callers. Each
planner job retains the existing 128-candidate bound and local dummy stamp
scope; coalesced groups do not share scratch state. Grouping may reduce
parallelism in crowded scenes. No CPU-affinity guarantee, worker continuity
across phases, or improvement in elapsed time is asserted.

Actual integration:
- Native movement, fused combat and projectile flight planners.
- Ground pose/core, hot motion and post-move turn rows, closed movement
  actor writes, carrier-local and disjoint cargo rider publications.
- Closed actual CellMap crossing, shared source reorder and raw occupation
  writes; preserve crossing/reorder barriers and native dirty journal order.
- Pure projectile physical owner buckets, still after canonical touch notes.
- Dedicated Anim-holder callbacks (below).

Telemetry explicitly separates observations (topology publication, retained
and expired edges) from actual planned job group counts and actual physical
publication group counts; physical log records first grouped batch and every
120 grouped batches. Launcher evidence never treats a configured mode, graph,
or worker count as proof that group dispatch occurred.

## Dedicated Anim pointer expiry

Observation now additionally links chunks holding the same live Anim ID,
without assigning authority over the coordinator-owned Anim store.
The dedicated publication is available in fixed and observed actor storage;
only the grouping policy is opt-in.

After AlphaShape handling, take the original exact indexed ascending holder
set. This specific callback has only local writes: Object canopy, Ares EMP
sparkle, attached-effect held Anim, and Parasite grapple invalidation. Preflight
unique current regional addresses, replay both native actor hand-outs per
holder in the original order, then publish the actual disjoint cold rows.
No generic pointer expiry, health, target damage, RNG, lifecycle or recursively
dispatched world call enters the worker. Bullet listeners remain ordered after
the holder barrier. A missing/stale grant or duplicate refuses before an actor
hand-out, leaving the scalar exact receiver path available. A stale *index
holder* that is still live is visited, with exact-match clearing only; it
must not be conflated with a stale regional address.

## Gates added (Rust source only)

- `spatial_observed_cohort_physical_dispatch_and_hysteresis`: same worker
  within linked groups, result order, actual turret row grouping,
  expiry/renewal/split, unchanged save and address grants.
- `spatial_observed_cohort_real_cellmap_publication`: actual unique physical
  CellMap write/remove, refusal before work, exact map equality.
- `spatial_dedicated_anim_expiry_exact_holders_and_refusal`: multi-name
  holder, stale index pair, duplicate/stale grants, journal parity, unrelated
  reference preservation.
- `spatial_observed_cohort_native_frame_parity`: actual native duel,
  ordinary/fixed/grouped planners, committed hash/entity bytes/order,
  required grouped work and multiple observation samples.
- `spatial_anim_expiry_native_dispatch_matches_ordered_receivers`: actual
  dedicated world expiry entry, ordinary vs regional serial/parallel,
  exact holder state and physical publication evidence.
- Python launch contract: explicit opt-in and evidence parsing/refusal.

Unfinished: full independent region ticks and full address closure (including
recursive radio, team, general expiry, damage, locomotor and manager calls);
real regional terrain/zone/bridge and all global writer isolation; bounded
frame lead, networking and performance gates. Fixed mode remains available.
