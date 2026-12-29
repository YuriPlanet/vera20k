# Wave4E P1-I — native regional terrain / overlay ownership

Status: source candidate, not Rust-validated. Exact input: uploaded P1-H tree
`4ef8bd398ee0ea8f1ee0d23249f1d0fe4e9c72ec` (HEAD `a23b995`), on
`feature/spatial-federation`. No edits to main or local settings. F1 evidence and
previous P1-A–H changes retained.

## Actual data and publication

- `ChunkedVec` now has an optional rectangular physical tile layout with partial
  edge tiles and one authoritative value per logical slot. Classic remains
  linear. Indexing, forward/reverse iteration, mutable iteration, hash and save
  encoding stay canonical row-major. Safe disjoint row slices preserve mutable
  iteration order without unsafe pointers. Conversion is at an ownership fence;
  a resize by push returns to linear. Presentation sync copies actual dirty tiles
  and emits logical ranges for every local row, including partial edges.
- Live `TerrainCells` (cold records), `OverlayGrid` identity rows and retained
  real-cell bridge flag authority install this layout in `regional-world`.
  Compressed picture terrain thaws only after loading finishes; its dense hot
  projection stays a derived coordinator cache. This can increase memory and
  must be measured. Bridge flag Classic retains its dense Vec/hash path; serde
  and hash ignore physical policy. Newly captured flags inherit terrain layout.
- The frame-tail overlay replay can publish >=8 distinct, allocated ordinary
  cells. Precompute the original projection through the shared local kernel.
  No worker sees the terrain world, registry, Dummy or callbacks: each receives
  only its tile's mutable rows and validated values. `RegionalCohortSchedule`
  dispatches the physical writes and joins; then coordinator updates hot values,
  summary, memo and epoch, and preserves first-seen navigation receipts.
- No mutation on duplicate or missing addresses, wrong layout, or unsupported
  overlay type. Slope-cleared ore (literal identity removal), wall/gate/rubble,
  crate, CellAnim, bridge records and other unsupported cases fall back to the
  complete native ordered replay. Inline Mark/Recalc, bridge recursion, all
  Zone connectivity changes, retained wall/Foot neighbor counters (hot slice
  ABI), presence counters and the shared Dummy remain ordered. No full-region
  Tick authority granted. The replay can be unchanged because the original
  synchronous projection ran earlier; zero physical writes do not count as
  parallel evidence.
- Launcher counts complete terrain/overlay/bridge installation separately from
  actual positive physical terrain publications and from navigation planner
  evidence. Enable debug logging to collect `spatial_regional_terrain_rows`;
  do not infer overlap from storage installation.

## Gates

The five new focused Rust tests cover canonical save/hash/iterators and exact
mirror dirty-row callbacks; invalid batches before any dirty mark; compressed
terrain thaw and hot/cold mirror consistency; overlay/bridge snapshot and hash
parity; ordinary native frame-tail receiver in serial and parallel, duplicate
and missing coordinates, no-op replay. These are written, not run here.
Run through the shared Cargo runner (see handoff verify.py), including util,
map, sim-bridge, sim-runtime and all previous gates. No Rust compiler available
in the current environment; Node 57/57, Python 15/15 and test-group checks pass.

## Next

Compile the cumulative candidate before treating the new API as stable. Profile
picture expansion and tile/dirty-sync cost separately; establish actual
positive terrain worker publications on an active native workload. Close the
retained neighbor slice ABI and remaining globally ordered graph/recursive
receivers before any independent frame grant. F2/F5 and performance remain
unaccepted. No user GUI test required at this source checkpoint.
