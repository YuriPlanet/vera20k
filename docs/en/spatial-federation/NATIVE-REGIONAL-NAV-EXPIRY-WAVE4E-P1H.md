# Wave4E P1-H — physical navigation rows and closed reference-expiry runs

Candidate source increment after P1-G. No full independent frame grant, no server
attachment change, no new wire protocol. Ordinary storage remains the default.

## Physical navigation storage

- `RegionalPlane<T>` owns a dense row vector or actual rectangular 2D tiles,
  storing each cell once. Partial edge tiles contain no padding. Canonical
  row-major indices, equality, iteration, and retained Zone save representation
  are independent of storage policy. Clones share immutable tile vectors and
  copy only modified tiles; dense mode retains ordinary vector storage.
- Three PathGrid planes (PathCell, partial terrain-object bits, infantry
  walkability excluding terrain objects) and the two retained Zone planes
  (movement class and height) install on regional-world preparation. Optional
  empty path planes remain empty. Whole-grid replacement, native load completion,
  connectivity rebuild, and path fallback preserve installed policy.
- In an existing callback-free multicell Recalc window, immutable projections
  run in observed/fixed cohort jobs. All real coordinates and both physical
  recipients are preflighted; exact repeated projections collapse to their
  first write, conflicting repetitions refuse at the physical recipient.
  Changed retained attributes advance Zone history once per distinct changed
  cell. Derived contiguous sight heights and structural-bridge bitmap/count
  remain ordered. Each of the five row planes publishes to distinct actual
  tile borrows; each plane has its own completion barrier. Do not add thread
  counts across planes or claim inter-plane overlap.
- Zone IDs, hierarchy, bridge connectivity, terrain/overlay source authority,
  per-cell repair and recursive bridge/wall/terrain callbacks remain ordered.
  Dense/mixed recipients take the original scalar publication path. Physical
  coordinate preflight does not authorize independent region frames.

## Closed local reference-expiry receiver

- Shared head/tail kernels preserve radio/cargo/SpawnOwner, archive, particle,
  navigation, pending entry, passenger relation, mega-target, building links
  and other local clear conditions used by the ordered native callback.
- The ordinary general expiry broadcaster may gather consecutive distinct
  already-admitted entity callbacks. Only a receiver with actual writes and
  no current-target match, spawn manager, Temporal/airstrike/parasite forward,
  matching locomotor link, self expiry or pending follow-up enters this run.
  Capture expiry, drop credit, distributed fire and follower clearing are
  included only when applicable. The original control and sensor guards apply.
- Before each other callback/ordered visit and at tail, flush the run.
  `EntityStore` verifies every live address, owner, epoch and uniqueness before
  any mutation. Exact native per-receiver handouts replay in original order,
  including wake/blocker/expiry journals, then actual cold rows publish by
  physical owner/cohort. No worker receives mutable world state or RNG.
  Current targeting/restoration, cross-object effects, recursion and nonentity
  listeners continue through the scalar native path; no speculative replay
  after a partial publication. Test-only full-roster visits remain barriers.
- P1-G's dedicated Anim holder receiver is independent and remains unchanged.

## Evidence and gates

- `spatial_regional_navigation_installed` and
  `spatial_regional_navigation_rows` report actual tile storage/publication;
  `spatial_regional_recalc` remains detached computation evidence.
  `spatial_regional_reference_expiry` reports actual holder writes. Logs are
  sampled (first successful phase, subsequent debug/counter sampling);
  absence of a sample is not proof no work happened.
- `spatial_regional_plane_partial_tiles_save_cow_and_refusal`: edge geometry,
  exact canonical save bytes, roundtrip, untouched Arc identity, stale or
  conflicting work refusal, grouped tile jobs.
- Extended `spatial_regional_recalc_batch_matches_ordered_path_and_zone_history`:
  actual multi-tile writes + coalesced jobs in serial/parallel, path/retained
  Zone save/hash/revision, old snapshots, invalid and conflicting receipts,
  world Recalc and rebuild layout retention.
- `spatial_regional_reference_expiry_exact_handouts_and_refusal`: physical
  row grants, stale/duplicate/zero-count refusal, per-receiver journal counts,
  exact actor serialization and grouped physical publication.
- `spatial_reference_expiry_native_runs_match_ordered_barriers`: both controls,
  actual native general callback, ordered current-target barrier, ordinary vs
  regional serial/parallel hash, actor bytes and handouts, cross-owner evidence.
- Python launcher parses actual physical evidence separately from planner logs.
  P1-G's cumulative gates remain required, and focused pathfinding crate is now
  included in the handoff verifier.
- Native Rust toolchain unavailable here: new/modified Rust gates are NOT run.
  No performance claim, no retail test, no F2 acceptance.

## Remaining

Actual terrain/overlay source and mutable global connectivity/bridge topology
ownership, cross-region recursive manager/target/parasite callbacks, hot
frame scheduling and ordered global authority closure remain open. The next
large candidate should target those connected receiver domains rather than
claiming independent full frames on the basis of local writes.
