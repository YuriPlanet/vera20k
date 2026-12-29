# Wave 2: persistent native regional storage and local publication

Baseline `41eda9de81ff9dee216d2328e91b89b098375947`, branch
`feature/spatial-federation`. Preserve Wave 1 desktop executable and evidence.
This batch is a live native integration, not a replacement Simulation or
a new game. No external AI framework, alternate renderer or remote attach.

## Implemented boundary

The native EntityStore facade continues to own a canonical global generational
slot ABI (stable-ID ordering, focus, logical indices, native owner/category
indexes, touch logs, sleep/pass stamps). Each cold GameEntity and every
authoritative hot SoA value (core, aux, events, mission, selection) is stored
exactly once: ordinary dense Vec or one real regional Vec. The global slot
is an indirection to a physical region and local offset, not a local offset
that another region can misinterpret. A regional layout is installed once
before a master frame, without changing the native logical slot layout.
Native occupancy/path/target/expiry readers still address the same real
actors through that global facade, so their cached logical slot domain is
not retired just because the physical layout changes.

Initial region uses the current admitted stored cell. New/replaced rows
use their insertion cell; a temporarily held/off-map actor can initially
be assigned to a non-tactical bucket. Ownership is deliberately sticky
across movement, even crossing a tile. This does NOT implement full
continuation migration; never infer owner from current position after
installation. Native insertion/replacement/removal/compaction keep all six
physical columns aligned. Removed rows remain native tombstones until
compaction. Compaction updates logical addresses while retaining remaining
rows in their own physical regions, not a reconstructed ordinary world.
Serialization still emits canonical native stable-ID ordered rows. Load
returns the existing dense store; a regional opt-in can install a fresh
layout before Logic. Persisted ownership continuity across save/reload is
not certified. Clone preserves the chosen physical layout.

The actual native movement and combat planning callbacks group by the
stored region after installation, not per-frame position. The native
ordered commits and receiver eligibility remain the original host path.
The existing GroundSteps batch can borrow disjoint mutable actor/core
regional arrays. The additional small pure-local corridor only stages
Local/NotAdmitted actions; mixed small phases preserve native inline
ordered publication. Native post-movement body-clock and sound-countdown
receivers share one implementation between dense and regional modes;
global slot resolution/wakes occur in original order before actual
independent HotAux publications. This is real physical region mutation
within two live native phase corridors, not only read-only regional
planning. Separate diagnostics report actual writes, physical region
count, worker threads and wall-clock overlap. Do not infer concurrency
or speedup from thread count or the Wave 1 planner overlap.

## Compatibility and limits

`VERA20K_SPATIAL_STORAGE=regional` is explicit opt-in with serial/parallel
compute. Dense remains default and Wave 1's ordinary path remains
available. Fresh offline native Skirmish is the product acceptance scope.
The original network/campaign/replay guard remains; save/restart and
all other modes require dedicated acceptance. No new save format or
network protocol, no local slot leaked into occupancy, no actor clone
or per-frame split/rejoin. House tracking, global session/RNG/IDs,
cell lists, raw occupation, path claims, side registries, death,
transport, effects and receiver order remain globally authoritative.

This batch does NOT establish independent complete regional simulations,
isolated region receiver capabilities, region-local Cell lists or
side registries, full migration, halo/dependency closure, adaptive
cohorts, large-match throughput or final federation. The global native
facade deliberately supports synchronous cross-region reads/writes.
Do not label global native receiver invocation as transported regional
receiver execution. W3 will move the remaining continuation and local
authority as needed while retaining exact native behavior.

## Mandatory verification

- Storage primitive and actual EntityStore lifecycle: out-of-order insert,
  replacement, removal, compaction, global slot/selection order, sticky
  ownership, canonical save bytes, actual HotAux native receivers and
  stale logical hint fallback.
- Actual native pure pose / mixed crossing: dense vs installed store
  exact row/occupancy bytes and state hash; physical pose write counts;
  crossing keeps its old physical owner until real migration.
- Full native duel: three worlds, every committed frame, exact canonical
  actor bytes and original death/order outcomes, two house assignments.
- Real retail three-way gameplay: reuse Wave 1's actual scenario,
  production, and movement driver; every committed frame equal,
  storage remains installed, at least two physical owners and nonzero
  multi-owner native writes. Serial has no overlap and one worker;
  log actual parallel thread/overlap observations without fabricating
  scheduling. Retain Wave 1 dense compute retail, real mining and
  vehicle gates. No weakening of their assertions.
- Full previous native/app regressions and both fast builds; actual
  desktop launch with `--mode parallel --storage regional --tile 64`.
  Actual install and physical write records required, plus real human
  gameplay and victory/defeat. No claim from dry-run alone.

Proposed acceptance after the above implementation tests pass:
`LIVE_PERSISTENT_REGIONAL_COLUMNS_VERIFIED`. Additional actual
parallel owned write overlap is separately reported. Wave 2 overall
persistent-owner/receiver/full-phase integration is not finished until
the remaining native authority boundaries are integrated and tested.
No `F2_VERIFIED` or final federation claim.
