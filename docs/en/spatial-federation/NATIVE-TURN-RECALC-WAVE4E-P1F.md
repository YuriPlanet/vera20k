# Native pure-turn publication and terrain Recalc — Wave4E P1-F

Status: source candidate; Rust compilation and native tests pending. This
increment retains P1-E, including the upload's three corrected runtime
type/import paths. Classic, lockstep, the global frame barrier and the
separate server/client attachment policy remain unchanged.

## Native post-turn leaves

The live combat phase's fused Page stream already plans motion, pure Unit /
Infantry turns and deferred fire. Regional storage can now publish the pure
turn leaves to the actual aligned cold/core/auxiliary buckets. Each operation
is granted against a current physical address after the preceding motion
sound calls. A stale address, missing row, column mismatch or duplicate
main turn refuses the entire stream before any wake or hand-out. Repeated
turret clocks are separate local operations. Intra-row order is retained,
including a turret clock and a main turn for the same actor.

The coordinator keeps the original Page wake, blocker/expiry notes, and
sleep-mark sequence. Workers apply turret animation, ion-lift clear,
Unit hull/barrel/arc latch, jumpjet local facing, and Infantry fear,
firing latch, facing snap, Doing and stage edits. The scalar and regional
paths share the facing/infantry field kernels. No worker runs a fire visit,
Gattling tail, team update, sound, global RNG, damage or lifecycle callback.
If preflight refuses, the existing ordered Page publisher runs. Separate
physical turn telemetry records operations, participating regions, actual
threads and overlap; these counters are transient, never eligibility gates.

## Terrain publication

A callback-free batch of Recalc receipts may project from the immutable live
terrain, overlay and structure-presence set on the existing region planner.
Admission requires at least 32 real recipients spanning at least two chunks,
matching PathGrid dimensions, and resolved non-aliased coordinates. Missing
or small worksets stay on the scalar path. Duplicate real receivers retain
their original ordinal and become no-ops on the second publication.

ResolvedPathProjection is a pure value from the same scalar PathGrid kernel,
including bridge structural/sprite admission, height, terrain-object bits and
structure blocking. After all results join, the coordinator applies zone
attribute refresh and PathGrid row stores in input order. It owns the shared
structural bitset/count, infantry planes, and COW Arc; unchanged projections
keep the old Arc. Structure presence is published before returning. Terrain
Limbo's ordered per-cell AssignOrphaned/repair, recursive bridge collapse and
repair, the shared Dummy, global connectivity and damage-trigger side effects
are deliberately not parallelized. This is parallel projection, not physical
regional terrain storage or independent zone graphs.

## Observed dependency cohorts

Snapshot the retained archive/suspended target, spawn owner and dock entity
references, and the actual active and inactive bridge endpoint records.
A repaired bridge may reactivate an inactive record, so both remain edges
while retained. Unresolvable endpoints count as unresolved; do not infer an
entire span from endpoint coordinates. Add isolated observed actor regions
and compute sorted, transitive connected components of observed edges at a
completed-frame diagnostic boundary. Removed references no longer connect
components. These are observations only, not a topology-change protocol,
hysteresis/merge-split scheduler, closed future dependency set, or an
independent frame grant. Full-frame eligibility is still explicitly false.

## Focused tests (not executed here)

- Runtime Page gate: multi-page scalar vs region-serial vs region-parallel,
  same native saved bytes, wake/stamp, hand-outs and deferred order; require
  actual multi-region turn receipts.
- Entity store gate: stale / duplicate main turn is atomic; valid turret and
  unit leaf writes equal the original scalar operations.
- Runtime navigation gate: multi-region projections, structure override,
  bridge bit planes, repeated/invalid inputs, retained COW Arc, zone history;
  also compare the actual Simulation Recalc entry in all three modes.
- Runtime observed-cohort gate: transitive connections and edge removal; live
  retained archive/suspended/spawn-owner links; active/inactive bridge endpoint records
  and removal leave full-frame eligibility false.

Use the cumulative handoff verify.py. It enables the combat test group and
the separate vera20k-sim-world test crate as well as the prior movement and
world groups. No benchmarks, retail assets, native gameplay or F2 acceptance
are claimed. Next: compile this accumulated candidate; continue closing
recursive receiver authorization and actual zone/terrain ownership before
admitting dynamic cohorts to executable region scheduling.
