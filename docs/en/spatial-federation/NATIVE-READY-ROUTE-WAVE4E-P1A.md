# Wave4E P1-A: closed native ready routes

Baseline a23b9951ee61173c526a651a7705e9141c5c7889.

Extend the actual MovementScratch commit corridor for native TrackStart
with install_batched_path. The native planner has already verified the
answer key. Validate actor, raw and occupancy grants and every answer's
availability before consuming any answer. Consume actual ready answers
once in canonical issue order through claim_and_take_ready_batched_route.
The shared native actor kernel installs directions, rebases at the
current cell and initializes retry/runtime before TrackStart accepts the
native head. No additional path search or future-frame lease.

Multi-occupant source cells, where the native Mark UP/DOWN changes list
order, remain in the ordered receiver. This preserves order rather than
claiming that the reorder is parallelized. File members and arbitrary
callbacks remain ordered. AirSlot publication is not changed.

Tests use actual registered and answered native requests, two independent
regions, ordinary and regional commit, path continuation and all actor,
Cell, Raw, AirSlot and serialized PathBatch bytes. Explicit stale answer
test verifies duplicate/claimed refusal with no prefix consumption or
partial row writes. Retail counters distinguish actual route coverage
from a zero-coverage run. No independent full region frames or speedup
claim. P1-B and P1-C remain to implement.
