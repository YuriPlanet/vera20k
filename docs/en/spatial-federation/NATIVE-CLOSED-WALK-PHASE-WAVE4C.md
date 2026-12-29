# Wave 4C: first executable native movement-phase closure

Baseline `569807a4759b222bf0e1f7ac0fdb9686fd5ebc21`.

This is an actual execution increment in the existing opt-in `regional-world`
mode. It does not certify the entire Wave 4C/F4 scope or full regional ticks.

## Admission and publication

The existing `MovementScratch::commit` tries the new corridor only when the
live actor and occupancy stores are both physically regional and the actual
native planner produced at least one `WalkCrossCell`. The native planner and
cell entry predicates are not replaced. The scope is the complete current
movement publication workset, not a prediction of future path claims.

Allow native `Local`, `NotAdmitted`, and the original pure `WalkCrossCell`
ordered action only. No deferred/arrival/wait, raw occupation unmark,
vehicle-track crossing or unknown receiver can enter this corridor. Local
edits retain their original native `GroundUpdate` kernel. Refuse duplicate
actor/action IDs, stale source slots, missing physical owner addresses,
inconsistent source/destination coordinates, any repeated crossing cell,
nonempty destination, shared or building source, and a local actor whose
current cell overlaps a crossing cell. No write occurs on ordinary refusal.
The native ordered path remains the fallback, without changing its rules.

The entity-store batch writer checks every short-lived current address and
the alignment of actual cold/hot rows before the original non-expiry dirty
notifications and wake policy in issue order. Workers borrow disjoint
physical cold/core buckets and call the original actor movement kernel.
No global cell, House, RNG or receiver state is handed to a worker.
`WalkCrossCell`'s actor mutation is shared with the ordinary receiver.

After the actor write barrier, the cell publication uses the exact current
source/destination list workset. The native cell generation, entry-dirty
and target dirty journals are advanced in original remove/add issue order.
A sole nonbuilding source member is removed; the destination uses the
existing native list insertion kernel and original stable slot hint.
Actual cell values are taken from their physical owner maps and put back
or removed in bounded per-cell worker jobs, with no duplicate authority.
Empty bucket accounting is reconciled. No worker receives a foreign map.

The corridor changes the internal interleaving of actor vs cell mutations:
all actor writes precede the cell barrier. There is no native observer or
recursive receiver between the barriers. The preflight excludes actions
that would read such intermediate state or publish external side effects.
Both barriers finish in the same native phase; no lookahead, new tick,
delayed effect or speculative rollback is used. A consistency assertion
after writes is fail-stop; never try the fallback after partial publication.

## Evidence and scope limits

`spatial_closed_walk_publication` reports actual actor/cell writes, physical
region counts, worker threads and measured time overlaps separately. The
ordinary and older actor-only regional modes continue their existing paths.
No new storage switch, save encoding, ID scheme, AI rules or launcher
requirement. Runtime logs and counters are diagnostics, not saved state.

Positive gates use the original native planner on a two-actor fixture,
compare ordinary/serial/parallel actual state, list membership, generation,
entry-dirty and blocker dirty observations; require two native crossings,
one crossing of a physical cell seam, two actual actor buckets and two
actual cell buckets. Thread overlaps are measured, not asserted from region
counts. A mixed Local/WalkCrossCell gate uses the previously verified native
fixture. Negative gates explicitly present a conflicting duplicate-cell
workset, a destination changed after planning, and duplicate/foreign actor
addresses; require refusal before mutations. These negative inputs are
fixtures, not evidence that gameplay produced conflicting paths.
Retail uses the existing Wave4B chain and reports actual closed-phase
counts, including zero if the complete workset is not covered. No fabricated
coverage is permitted.

This corridor proves one bounded native publication phase, not independent
full region frames, full future path admission, adaptive cohorts or all
synchronous receiver effects. It does not yet cover vehicle/air path
competition, full transport travel/unload/death, nonempty spawn-manager
lifecycle, factory/team/extension callbacks, or actual cross-region terrain
mutation. Those require subsequent actual implementation and gates in
Wave4C before claiming F4. `full_frame_eligibility` remains false.
