# Wave4D: native closed Track admission and publication

Baseline: `8eb5b8874a582777d1b9a52a66e7ec316d70ade1`.

This increment extends the live `MovementScratch::commit` used by the
existing regional-world mode. It neither changes the native planner nor
creates new simulation rules. Ordinary, actor-only regional and migrating
modes retain their original paths. The earlier closed Walk corridor is tried
first, unchanged in admission semantics.

## Current native workset

The new Track corridor accepts an entire phase of native Local, NotAdmitted
and ordered `PureMove::Track` actions when the actor, Cell and Raw
occupation stores are physically regional. Check unique actor/offset,
current address/slot, actual source and destination, and every start
claim, handoff, corner and release coordinate. A different actor touching
the same coordinate is conservatively rejected even if it uses another
layer. Use the original `verify_turn_complete_empty` and raw bit admission
predicate, before any authoritative write. Reject pending batched-path
installation, deferred/arrival/wait, separate UnmarkLocal, ordered walking
crossings mixed with ordered Track actions, and unsupported native work.
No claims are forecast from the dependency graph. No partial fallback
after publication begins.

The actual cold/core actor rows use Wave4C's disjoint owner batch writer.
The original slope, latch, path-replay accept, Track motion and bridge
kernels are retained. Foot suspension calls the original narrow hot-column
writer in canonical issue order; its independent wake/blocker notes do
not need to observe intermediate actor pose. Ares retained occupation
plane is replayed exactly for start marks and clears; both ground and deck
are cleared in original native order when required.

The actual RawCellOccupationGrid rows are grouped by physical owner and
cell, not copied into a shadow map. A cell's operations from the same actor
stay ordered, including intermediate native prune semantics. A mark ORs the
vehicle bit; clear ANDs it away, retaining infantry owners and other bits.
Raw write count and entry-dirty notes are emitted in original issue order.
Different actors cannot share a raw recipient. Actual cell lists use the
existing Wave4C unique-recipient publisher, preserving optional native
subcell and slot hint, cell generation and dirty journals.

Actor, Raw and Cell publication barriers occur in the SAME native phase.
No observer, global RNG, world receiver or callback can run between them.
Uncovered work goes through the existing ordered lane, with original
native claim priority and deferred callbacks. This is not independent
complete region ticks or an exhaustive future path admission closure.

## Evidence

`spatial_closed_track_publication` measures actual actor/raw/cell row
writes, raw mark/clear operations (distinct from unique raw rows), track
starts, crossings, seam crossings, actual worker counts and time overlap.
These counters are transient diagnostics, not saved or hashed state.
`spatial_closed_track_retail` reports actual coverage in the unchanged
2163-frame retail chain; zero is explicitly NOT_COVERED for that scene.

New gates:
* Two actual native-planner two-node TrackStart actions, separate regions,
  ordinary/serial/parallel bytes, raw marks/releases and dirty journals.
* Explicit native TrackStep crossing receiver fixture (not planner
  coverage), actual two owner buckets, seam crossing, Ares dual-plane
  clear and native Foot suspension.
* Post-plan raw occupancy invalidation before any mutation; native ordered
  fallback must admit first vehicle and defer second.
* Two actual competing native-planner starts from different houses, same
  claimed cell; first claimant wins, second deferred; no closed batch.
* Actual native Move commands, full committed frames in three independent
  control worlds, both vehicles cross the physical seam and actual closed
  Track publications occur. Actual owner migration and byte/hash parity
  checked each frame. Record whether the seam itself used the closed
  corridor, separately from native migration in the ordered fallback.

Still pending: separate UnmarkLocal closure; mixed ordered Walk/Track
closure; batched-path install and file ordering; AirSlot actual execution
and aviation contention; native transport and recursive effect scopes;
terrain propagation, complete independent region frames and adaptive
cohorts. This increment is not full F4, not a new WASM backend, and not
a speedup claim. All Rust gates must be run locally before commit.
