# Playable native spatial federation: integration charter

Baseline: 2612019e81ed4ee0d7997f4c186c97f48ef21686.

## Product and authority

The product is the ordinary native VERA20K desktop client, using the user's
legally installed retail assets. The primary launch is the original menu
and offline Skirmish, not a frozen draw replica. The headless JSON Lines
client and the server-backed attachment remain independent validation and
deployment paths. This is not a new GUI or a replacement game.

Final federation requires long-lived physically disjoint region-owned
mutable entities and local tactical state, a single global session/house/
economy/diplomacy/strategy authority, a common continuous map, owner-qualified
cross-region references, real ordered receiver execution, and a barrier
before publishing each committed frame. No split/rejoin on every frame.
No duplicate global economy, no speculative damage, no lookahead through
the full correctness gates. Native input, presentation, audio, gameplay and
outcome remain real. Ordinary non-opt-in play stays unchanged.

## Wave 1: integrated bridge, not final federation

Opt-in VERA20K_SPATIAL_COMPUTE=serial or parallel routes the actual native
movement and fused post-movement/combat decisions by spatial tile in offline
Skirmish. VERA20K_SPATIAL_TILE is 8..512 cells (default 64). The original
native page encoders receive results in the exact original candidate order.
All ordinary commit, cell reservation, path, damage and global receiver
logic remains the existing native path. Serial/parallel share the same
regional plan format; ordinary keeps the original implementation. A tile
is a phase-local compute grouping, NOT a persistent ownership assignment.
Fresh offline Skirmish is the supported launch. Network/campaign and replay
observer/recorded-command contexts are excluded. Other replay modes and saved
match restart are not certified by Wave 1. The three headless controls
explicitly select the same separated native turn-stream mode that the
desktop fresh-match install already uses; no cross-RNG comparison.

Wave 1 also incorporates the pending native mining and vehicle retail gates
and physical owner-qualified Cell readers. The detached physical owners
can now publish an actual native pose-only plan through disjoint mutable
EntityStore borrows in parallel, with attached Cell lists. These physical
owners are NOT yet installed into the live Simulation. This is deliberately
a separate implementation/verification corridor, not a claim that the
single-world live bridge has become a distributed simulator.

The runtime logs report actual native phase work, tiles, worker thread
counts and observed wall-clock overlap, not inferred CPU concurrency.
Rust tests compare committed frames through the native cross-seam combat
fixture and through a real retail building/infantry/movement chain.
A local launcher runs the actual client without attach variables, using a
disposable copy of the existing VERA.INI and SkirmishSetups.ini in its
evidence directory. It does not edit the source profile. Stock retail
assets stay in the installed game directory; custom Maps/Mods are not
copied in Wave 1. A launch log cannot substitute for human play.

## Subsequent implementation blocks (not delivered by Wave 1)

1. Persistent ownership: make stable identity and owner-qualified slot
   resolution the storage/entry API of the actual native phase coordinator.
   Split actual local stores and side registries once at a safe boundary,
   invalidate layout/pass/expiry caches, preserve lifecycle/Logic order.
   Do not rejoin stores to execute normal world methods.
2. Native movement and combat: owner-local read views and exclusive writes,
   central ordered cell/path admission, exact halo/read dependencies;
   cross-owner receiver routing for damage, projectile lifecycle, death,
   mission/radio/transport. Reject stale epoch, duplicate and incomplete
   work; no committed frame on a failed phase. Real serial and parallel
   native regions must match the ordinary baseline every committed frame.
3. Transfer: migrate full native continuation and side records, keep stable
   IDs, reservations, references and lifecycle, no death/recreate.
   Verify crossing, in-flight effect and actual destination receiver.
4. Global rules: retain exactly one native authority for houses, production,
   AI strategy, global objects, triggers, alliances and victory; expose
   native deltas/commands to owners, verify every major rules family.
5. Cohorts: dependency-driven merge/split, closure before execution,
   unrelated regions actually concurrent, no unsafe effects deferred;
   hysteresis and complete epoch/phase ownership changes.
6. Playable scale: native 512x512 continuous map, 1 human + 119 actual AI,
   real economy, units, combat across seams and complete match outcome.
   Native GUI play is the acceptance, not a dashboard or stress fixture.
   Progressively 2/8/16/32/64/120 seats. Compare ordinary, regional serial
   and regional parallel, no hash tolerance at the correctness gate.
7. Performance and release: only after correctness, verify 20k active
   actors, 45 TPS and 1.25x speedup target on documented comparable hardware,
   with repeat runs and phase profiles. Package matched native executable,
   launch instructions and checksums; user supplies retail assets. Later
   network deployment and platform expansion are separate decisions.

A launchable ordinary client or this single-world spatial compute bridge
is not a completed federated client. Report those statuses separately.
