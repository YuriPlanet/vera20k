# R1-B / R1-C — Core extraction and initial upstream adapter

Status: implementation candidate; Rust compile/runtime acceptance pending. R1-B
neutral core and real native delegation implemented. R1-C first native adapter,
engine-side seams and patch-debt ledger implemented; complete minimal upstream
patch set and remaining execution interfaces are not yet established. ADR-001
remains binding. P1-J is the last native-accepted reference.

## Baseline

- R1-A exact source tree `8c45dd938acc9d1430cf233a9d7fe69404d8903c` reconstructed
  from the user P1-H archive, P1-J cumulative patch and R1-A increment, excluding
  the machine-local SkirmishSetups.ini. No new remote fetch or main changes.
- P1-J user acceptance (89 passed / 0 failed / 1 ignored) is historical reference
  evidence, not a fresh run of this candidate.

## R1-B: independently buildable core source

`spatial/crates/core` is its own locked Cargo workspace. It depends only on std.
The actual existing `RegionalCohortSchedule` implementation, ownership directory
and phase receipt state machine, and real dense/regional entity column storage
have been moved (not forked). They are still used in the production native paths:

| Engine-side adapter | Native functionality retained | Independent functionality |
|---|---|---|
| `src/sim/regional_cohorts.rs` | `sim::parallel::map_mut` (existing desktop/wasm backend), original evidence log | transitive component construction, 8/24 tick hysteresis, grouped dispatch, ordinal result restoration |
| `src/sim/world/spatial_contract.rs` | read-only `Simulation` frame-boundary scan and native entity eligibility | owner directory, epoch/stamp/workset, fail-closed receipt collection |
| `src/sim/entity_store/regional_column.rs` | `Slots::Placement` operation on dense row, slot/reuse metadata, native storage config | physical buckets, global-slot address mapping, insert/replace, relocation, swap-remove, canonical compaction and iteration |

The same original test modules remain in the engine. The read-only owner scan
is now a free function instead of an inherent method on the extracted external
type. Existing call sites/tests updated. No gameplay rule code was duplicated,
no new production worker pool, no different RNG or frame authority. Spatial
core tests have a scoped executor solely to exercise the injected contract.
The extracted column's dense callback must match the caller's slot/reuse metadata;
the native adapter passes the original `Placement::write` rather than rewriting
native dense placement semantics. No claim that the arbitrary public primitive
itself is an actor authorization or that cohorts grant complete frames.

Remaining map/navigation storage (`RegionalPlane`, Terrain, ChunkedVec, Zone),
manager-specific publication and native transaction closure remain in the engine;
extract progressively after native regression validation. The three native
manifests currently have a path dependency on the neutral core. This is a
transitional seam, not the final zero-intrusion upstream model.

## R1-C: initial server-facing adapter and patch inventory

`vera20k-spatial-upstream-adapter` wraps the native `Session::start` and
`protocol::run`. Server callers use independent launch option types; translation
of country and difficulty uses native registry API. Session and Ready observation
are private and coupled; `run` consumes them, delegates native parsing/limits,
command admission, event formatting and terminal outcome. It does not expose
native mutable simulation or make a second rules implementation. Bots directory
setup is a wrapper of the native **process-wide** setting, startup only. Multi-
session global configuration and a production network protocol are not delivered.

The external adapter is still built in the root engine workspace for this stage;
its static non-dev closure has no client, UI, renderer or audio crates. The
adapter is not a dependency of the native engine. Actual feature-resolved
Cargo metadata/tree and standalone server build remain R1-D gates.

`tools.spatial_federation.patchset` exports disjoint owned, engine-integration
and build/tooling patch layers with an immutable base/target, SHA-256 and
path-level rationale/removal conditions/related test gates. This is an honest
inventory of existing integration debt, not proof that each native change is
necessary. See `spatial/patches/upstream/README.md`. This round can reduce the
code resident in the original implementation modules while adding a few Cargo
and guard touchpoints; modified upstream file count does not yet decrease.

## Validation gates

- Standalone core: four new Rust tests (group/ordinal dispatch, hysteresis/rewind,
  ownership receipt failure, real physical column migration/compaction).
- Adapter: three new Rust tests (launch mapping, native stream byte-equivalence
  using actual native empty fixture, invalid spectator and fatal stream behavior).
- Full previous focused P1-J gates retained and explicit names added for existing
  ownership, pose and storage tests. The runner uses `--locked` for the main
  compile/adapter check and requires each new test by name. The core test uses
  its standalone lock and an isolated temporary Cargo target; native compilation
  remains on the shared runner. `cargo` and `rustc` are unavailable in this
  environment. Lockfile additions are local path packages, manually recorded;
  actual Cargo resolution/compilation is still required.
- Python tools and launcher regressions, Node suite, test-group guard and Git
  tree/patch checks run at handoff. No retail assets, no full regional Tick,
  no performance, no independent server build and no upstream upgrade claims.

Next: local focused verification, resolve any compile/parity regressions; then
complete remaining R1-C seam reduction and R1-D independent headless server
workspace/binary. Do not remove any native fallback or extend region frame
eligibility merely because the core lives in another crate.
