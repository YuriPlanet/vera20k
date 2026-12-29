# Wave4E P1-J — retained neighbor and hierarchy rows

Source candidate from exact P1-I tree `f016f96a01cfebf0ccb1b659ab782f0164bcdf8f`, reconstructed using the uploaded P1-H source and verified P1-I increment. No change to main or remote. No Rust toolchain in this environment.

## Actual native owner surfaces

- `SyncedBytePlane` keeps Classic's contiguous `Synced<Vec<u8>>` and transfers the sole live Wall/Foot counter authority to `ChunkedVec<u8>` in regional mode. Overlay mutation, Foot history, native fixed512 aliasing, byte wrap, Dummy coordinate stamping, wall epoch and synchronous order remain unchanged. Presentation mirror copies only dirty tiles after installation. The pathfinding `BlockerView` borrows the live byte owner (dense slice for Classic, regional lookup for regional mode); full copy is confined to the existing independent debug rebuild/snapshot. No new parallel receiver is claimed.
- All three represented `ZoneLevelGraph` ID planes use existing `RegionalPlane<ZoneId>` with tile-local COW. Builds, replace, restore and native load preserve selected regional layout. A* uses dense slices when available and coordinate lookup otherwise. Direct indexed local native repair avoids converting a physical plane to a temporary dense slice. Canonical history hashing uses the same byte batches. Zone record slots, directed edge order, global base connectivity, bridge callbacks and native padding remain coordinator-owned. No claim of independent topology repair.
- Dependency observations include nonzero retained Foot+55C history's possible real Cell+122 receivers and missing/Dummy probes without mutating the Dummy. This is not reconstruction of counts or a prediction of the next Foot action; zero histories and recursive wall probes are not closed. Observe both bridge runtime records and Zone's retained bridge records; duplicates only add evidence, not duplicate graph edges. Cohorts remain phase-level scheduling only.
- Installation telemetry separates neighbor tiles and hierarchy levels from physical worker-write and overlap evidence. Regional A* may lose the dense fast path; per-probe region addressing and dependency observation can cost more than before. Measure before claiming speedup.

## Focused source gates (not run here)

1. `spatial_rect_byte_plane_keeps_dense_wire_hash_and_dirty_tiles`
2. `spatial_rect_retained_neighbor_history_matches_native_and_mirror`
3. `spatial_regional_hierarchy_rows_preserve_history_and_native_aliases`
4. `spatial_regional_hierarchy_and_live_blockers_drive_astar_across_seam`
5. `spatial_scope_foot_neighbor_history_observes_receivers_without_dummy_writes`
6. Existing `spatial_regional_recalc_batch_matches_ordered_path_and_zone_history` now also requires real hierarchy row installation after rebuild.

Do not enable independent frames: `independent_frame_eligible` remains false. F1 native GUI end-to-end, F2 independent regional simulation, F3/F4 receiver/authority completeness, F5 ownership merge/split, F6 seat expansion, F7 matched performance are not passed. Before adding further architecture, compile P1-A through P1-J cumulatively and run focused native gates; prioritize one actual regional frame with bounded dependency/authority contract and deterministic ordered fallback, rather than accumulating unrelated partitioned arrays.
