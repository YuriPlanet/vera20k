# F2.2a: executable native serial-routing reference

Baseline 4d77c89ceb1ba37cf93e8e0574b700dc5f91197e.

The existing native `visit_live_object` boundary now has a test-group-only
routing seam, passing the real Full / PreMovement / PostMovement call to an
explicit per-region serial executor. Ordinary reference calls the same native
body directly. The scope never sorts or batches by region: native Logic order,
RNG entry/exit, FireAnswers offer/withdraw and global synchronous follow-ups
stay in their original positions. Missing actor ownership stops the reference
through FrameAdvanceError; no fallback route. Production builds do not compile
the harness. Native state remains one Simulation and one EntityStore.

The prior research fixture (fc0993e5db) uses shared Scenario RNG by default,
not the separated-stream ECS phase path. Compare that fixture twice with
swapped houses, expecting the original tick-12 one-death outcome. Separately
enable turn streams for BOTH controls and require actual PostMovement visits;
do not compare hashes across RNG modes. Each committed frame through first
death must match native state hash, tick, health, live order, and actual visit
sequence. Both region lanes must run real turns; observe a nonzero cross-owner
target count. That count is a target reference, NOT proof of a cross-owner
write or cross-region damage transport.

No F2.1 receipt is fabricated from the visit log. Pure parallel movement/fire
kernels, non-entity Logic turns, dynamic actor birth/migration, regional
EntityStore storage and independent authority remain outside this slice.
The two real region owners and their ordered receiver corridor are next.
F2 remains NOT_COVERED as a two-region simulation.
