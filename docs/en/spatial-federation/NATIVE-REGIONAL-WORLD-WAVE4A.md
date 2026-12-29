# Wave 4A: physical CellClass columns and native Bullet ownership

Baseline `9250bb9b6e9b5f2df436bbf00fee049154afdc37`, branch
`feature/spatial-federation`. Retain original gameplay, native identities,
global rule authority and original deterministic ordered receivers.
This is a live implementation increment, not full F4.

## Opt-in runtime

`VERA20K_SPATIAL_STORAGE=regional-world`, launcher `--storage regional-world`,
with serial/parallel compute, inherits Wave 3 actor relocation. Ordinary
dense, Wave 2 sticky regional and Wave 3 migrating modes are unchanged.
The same offline Skirmish restriction applies. No new game executable,
network protocol, AI policy or save format.

## Actual cell columns

At the native master-frame entrance, transfer the original allocated
values of four CellClass related grids into persistent regional buckets:
ground/deck object lists, raw occupation bytes (including unsaved infantry
counts), hidden occupation counters, airborne slots. Cell owner is its
absolute coordinate / tile; a building spanning tiles retains its native
membership in every actual foundation cell. Native pointers and list
ordering are unchanged. The real cells are moved, not reconstructed from
actor positions, and there is no duplicate authoritative dense array.
Global dummy CellClass remains a single fallback, outside the regional
maps. Existing native updates, dirty logs, list admission and raw
destructive writes are still used; no second occupancy rule.

Global canonical x-major iteration is retained for checksums, serde,
native sweeps and lookup fixups. Existing native dense scan accelerators
fall back to their ordinary sparse-query routes; target grid publication
is invalidated at installation. Regional presentation sync currently
copies the cell maps in full, not an incremental region protocol.
Presentation is not authority. Native save bytes are the old format;
restore returns dense and can opt in again. Existing native reset may
replace a grid; the next frame entrance installs it if needed. Do not
claim persistent ownership across all save/load or map-reset scenarios.

The `regional_cell` API lends actual immutable owned/nearby cell lists
within a declared halo, with no data duplication. A None may denote either
an absent cell or an outside-halo request. It is a bounded reader corridor,
not a universal restricted native planner. Existing collision, pathing,
targeting and receiver code retains synchronous global read access.

## Actual Bullet columns and flight

Live Bullet records occupy either their original DenseIdMap or exactly
one physical regional bucket. A stable-ID directory is the coordinator
lookup, not a second projectile. The global Logic vector, pointer expiry,
scalable membership order, type delay table, detonation stack and ID
allocator retain their original authority. Canonical iteration, reverse
iteration, pointer expiry, native save bytes and equality are preserved.

At construction the physical bucket is selected from the stored coordinate
(which may still be zero prior to Fire). At every completed frame, move
the existing live Bullet row to its current position's signed region.
Negative coordinates are retained in signed buckets rather than wrapped
into map cells. No Bullet deletion/recreation or native expiry at transfer.
Owners during the frame are the previous admitted physical placement;
no owner change inside a detonation.

Native Phase 4a plans the real existing bullet kernel by physical owner;
serial mode uses serial jobs, parallel mode uses the existing worker
pool. Repack to the original Logic order. Pure flight publication borrows
disjoint physical region maps, with the original expiry touch journal
order retained on the coordinator. Missing/duplicate IDs use original
serial semantics. All prepared and deferred terminal effects, dummy
cell stamps, module calls, collisions, pointer changes, damage and
recursive receivers retain the original ordered native path. No new
lookahead or delayed hit messages.

`spatial_owned_bullet_flight` records actual writes/threads/overlap;
`spatial_bullet_transfer` records actual row relocation. Initial
construction-to-position relocation can contribute to transfer counts:
only the live flight gate observing the same ID in two real owner buckets
certifies a geographic crossing.

## Current dependency observations

`regional_dependency_snapshot` observes actual current native cell-list
membership pointers, native attack targets and live Bullet source/target
relationships. Edges connect physical owners (cell owner for cell
references), not inferred current actor positions. Missing/non-actor
targets are counted conservatively as unresolved. The snapshot is
deliberately incomplete: its absence of an edge NEVER authorizes two
regions to advance independently. Logs explicitly say
`closure_complete=false`. No cohort scheduling is enabled.

## Gates

1. CellMap primitive: actual consumed rows, canonical order/save bytes,
   mutable insert/delete, bounded immutable halo, presentation sync,
   restore to ordinary. Run the entire sim-base regression group.
2. Native cell planes fixture: real Cell list insertion/crossing,
   destructive raw bits and single dummy, hidden building enter/exit,
   nonzero air holder, exact canonical bytes and native list order.
3. Multi-owner pure native Bullet batch fixture: four actual native
   Bullet records in two regions, the actual native planning and
   publication kernel, exact bytes versus dense. Worker count/overlap
   are measured, not asserted from the number of buckets.
4. Live native projectile gate: reuse the already verified Wave 3 Attack
   scene without modifying rules or coordinates. Compare three independent
   worlds at every committed frame, complete Bullet and four cell-grid
   bytes, same Bullet ID observed in both physical owners, bounded halo
   reads of actual target list, dependency edge, real impact and original
   owner-qualified HP receipt. Require nonzero pure writes and relocation.
5. Actual retail gameplay chain: same production/Move fixture and tile29
   that passed Wave 3 R3. Compare every committed frame, all actor bytes,
   canonical cell/raw/air/Bullet bytes, actual four-cell store installation,
   real same-ID actor relocation and stale old owner rejection.
   No claim of retail combat coverage from this chain alone.
6. Retain all previous 12 targeted gates, five previous retail gates,
   full regressions, dual builds, launcher dry-run and actual native play.

Candidate acceptance labels, only after local gates:
`LIVE_REGIONAL_CELL_COLUMNS_VERIFIED`,
`NATIVE_OWNED_BULLET_FLIGHT_VERIFIED`,
`LIVE_BULLET_PHYSICAL_TRANSFER_VERIFIED`.

## Still required before F4/F5

The complete synchronous native receiver stack, cross-owner mutation
capabilities, future path claims, terrain/bridge/overlay changes, base
reservations, cargo/transport/garrison relationships, factory/manager
registries, timers and global RNG/House/extension effects still require
a conservative dependency closure and actual owner execution.
House/economy/diplomacy/global identity and rule authority stay singular.
No independently advancing full regional frame, no safe merge/split
scheduler, no 120-seat full match or performance result is established
by this batch. Native global coordination is retained where closure
is not proven. Complete this integration before adaptive cohorts.
