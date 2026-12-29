# Wave4E P1-D — canonical mixed movement cell publication

Continuation of P1-A/B/C at a23b995. This is a source candidate: native
Rust compiler and runtime validation are still outstanding.

## Closed list workset

P1-C admitted shared ready-route source list reorders only if no
crossing existed in the phase. This blanket exclusion is replaced by a
single canonical list-operation stream in the live MovementScratch
closed route phase. WalkCrossCell/Track crossings and route installation
Mark(UP)/Mark(DOWN) list reorders are appended at their native issue
position. Before taking any ready route or writing any actor, validate
the union of all physical Cell recipients and actor identities, selected
ground/deck plane, source membership and empty destination. Existing
actor, raw-plane and path checks still apply.

Each coordinate and actor may occur in at most one logical list edit.
A reorder's own native pair of visits is part of that one edit; a route
install that reorders and then crosses in the same action is refused.
Different layers do not grant two concurrent writers to a shared list
record. Existing raw/actor conflicts and ordered callbacks also refuse
the entire closed publication. A rejection consumes no path answers and
publishes no prefix. The old ordered lane remains the fallback.

After preflight, publish existing actor and raw kernels. Emit the native
Cell generation/entry-dirty/target visits in canonical stream order:
crossing old then new, reorder same coordinate twice. Two physical
disjoint worker batches use the original list kernels; the single
logical journal preserves order even when physical crossing rows are
published before reorder rows. No observer/callback runs between the
barriers. No per-kind overlap is inferred from the combined workset:
crossing and reorder reports still measure their own actual physical
publications. Count completed mixed cell batches separately. This
counter is transient, not saved or hashed, and not a full-frame grant.

## Directed native gates (not run here)

- Real path-batch answers: two fresh turning TrackTail actions and one
  native WalkCrossCell crossing a physical region seam. Shared list
  membership is an explicit post-plan receiver fixture, as in P1-C;
  this is not evidence of naturally occurring congestion. Compare
  ordinary, regional serial, regional parallel, with crossing before
  and between reorder actions. Check complete entity/list/raw save
  bytes, state hash, native generation and dirty journal, actor/cell
  receipts, path batch bytes and exactly-once answer consumption.
- Cross-kind coordinate conflict injected after real planning refuses
  the complete lane before any answer is consumed, preserving state,
  raw writes, generation and dirty journal.
- Deliberately duplicated actor membership: two individually valid
  disjoint Cell edits must not authorize the same actor in the combined
  workset, regardless of edit order. Verify no dirty writes.

Use the P1-C focused Cargo commands (same test grouping and spatial_
filter). See cumulative handoff verify.py for one local run/log;
native flight and three-world retail are still optional local gates.

## Remaining restrictions

No parallel ordering of same-cell dependent edits, deferred callbacks,
waiting path requests, native global tracker and recursive transport/
terrain/building receivers, or independently ticking regions. Do not
infer F2, dynamic split/merge correctness, or performance from these
changes or non-Rust regression tests.
