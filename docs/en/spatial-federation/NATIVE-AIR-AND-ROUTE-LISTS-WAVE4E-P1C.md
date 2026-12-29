# Wave4E P1-C — native AirSlot scope and ready-route source lists

Continuation of the archived P1-A and handoff P1-B from `a23b995`.
This is source implementation, not Rust-validated or full-frame federation.

## AirSlot receiver

The live ObjectSubstrate::set_cell_air_slot entry used by the real native
CruiseHost now selects an owner-qualified synchronous transaction when
actor and AirSlot columns are regional. The grant includes the actual raw
recipient, its holder, the actual Foot owner/epoch and previous cached
Cell, and any previous raw recipient. Check the entire grant again before
any mutation. Claim still performs raw set -> Foot notification (previous
matching raw clear -> cache change). Release still notifies before the raw
clear. A repeated same-owner claim, including a previously cleared slot
with a retained non-null cache, retains native self-clear behavior.
An empty release does not invent a cache notification; missing and
Structure holders retain original raw-only semantics. Destruction clears
only the matching raw slot; it does not retire the Foot cache early.

The actual foreign raw receiver and Foot cache mutation reject wrong
physical ownership or stale state before dirty writes. Foot cache writes
retain the same native get_mut touch/wake/expiry behavior. Receipt counts
distinguish raw operations (not necessarily changed rows), previous clears,
same-cell clears, cache writes and cross-owner commits. No flight step
is parallelized by this synchronous transaction.

Dependency observations now include real AirSlot entries, the independent
cached Foot slot, mismatches/foreign current holders and retained tracker
cells. A missing raw slot may be an intentional native self-clear, not
corruption. Tracker links remain observations: native AircraftTracker
order and counter are still global and full-frame eligibility remains false.

## Ready-route source list closure

The live MovementScratch closed route phase can now accept shared-source
lists when the native route installation would Mark(UP)/Mark(DOWN).
Validate exact one non-building own member, at least two members on its
selected layer, actual regional Cell owner, unique Cell/actor worksets,
and all existing actor/path/raw grants before consuming any answer. The
native list splice and prepend use the real CellOccupancy list in the
physical bucket. Preserve the two native generation/dirty/target journal
visits in canonical issue order. Multiple owners may publish disjoint
actual rows via CellMap::publish_regional_unique. Record this separately
from walking/track crossings.

If a workset also contains ANY cross-cell publication, refuse the new
shared-source corridor before consuming any answer: the combined native
cell journal and overlap order is not yet closed. Missing/duplicate own
membership, file members, waits, deferred callbacks and other existing
conflicts remain ordered. The ordinary Mark receiver is unchanged.

## Directed tests / local verification

- Actual synchronous native claim/release/destruction sequence, ordinary
  versus serial/parallel-storage worlds, compare complete canonical entity
  and raw AirSlot bytes/hash after every operation. Include cross-owner
  previous clear, native same-cell clear, empty release, unknown holder,
  native null cell, foreign claim and retained cache dependency.
- Direct stale plan: new foreign holder and retired actor epoch refuse
  before any write, with actual slot/actor bytes and receipt counts.
- Actual native recorded free-flight history via CruiseHost (requires
  legal local retail assets): original native boundaries and canonical
  bytes at every visit, actual nonzero cross-owner native slot receipts.
  This is a native leaf/Process history, not complete game ticks.
- Actual native planner ready turning routes; explicit post-plan shared
  list fixture with real actor identities in distinct physical owners.
  Compare ordinary/serial/parallel bytes, list order, dirty journals,
  exactly two native generations per reorder, no raw writes, actual
  answers consumed once. The additional list members are explicitly
  fixture-supplied, not proof of naturally occurring overlap.
- Explicit duplicate own membership refuses the full ready-route batch
  before either answer is consumed. Preserve earlier P1-A and P1-B gates.

Focused compile/tests, via shared runner:
```
python -m tools.group_tests check
python -m tools.cargo_run --trim-cache --dry-run --if-low-space
python -m tools.cargo_run -- test -p vera20k-sim-runtime --lib --features test-focus,tests-sim-movement,tests-sim-c-g,tests-sim-world-c-o spatial_ -- --nocapture
python -m tools.cargo_run -- test -p vera20k-play-cli --lib --features test-focus,tests-play-cli trace_ticket_budget_tests -- --nocapture
```
Optional native flight history: set RA2_DIR and
VERA20K_REQUIRE_RETAIL_ASSETS=1, then
```
python -m tools.cargo_run -- test -p vera20k-sim-runtime --lib --features test-focus,tests-sim-movement,tests-sim-c-g,tests-sim-world-c-o spatial_air_slot_receiver_native_flight_history -- --ignored --nocapture
```
Retain existing play-cli three-world retail chain.

No Rust toolchain in handoff environment; new tests not compiled/run.
The next implementation must keep combined crossing/list order, recursive
transport and receiver scopes and global tracker ordering unresolved
until covered by actual native execution. No independent full region
frame, speculative scheduling, dynamic merge/split or speedup claim.
