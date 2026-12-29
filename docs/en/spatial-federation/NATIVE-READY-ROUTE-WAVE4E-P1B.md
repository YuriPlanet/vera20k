# Wave4E — ready-route tails and fail-closed fallback

Base commit `a23b9951ee61173c526a651a7705e9141c5c7889`, with the
archived, uncommitted P1-A source and its directed tests incorporated.
This is an implementation candidate, not a validated Rust increment.

## Scope

* The live regional-world MovementScratch corridor now also accepts
  native planner TrackTail/Fresh with a ready route, including a turn
  before any movement-head reservation. It can accept a tail-only
  workset or a mixed native TrackStart/tail/walk/unmark workset.
  All actor/recipient checks precede ready-answer consumption. Only
  the current phase is closed, never a future route or frame lease.
* Source list reordering and native vehicle-file membership refuse
  the closed lane. Other unsupported actions, waits, callbacks, raw
  conflicts and overlapping recipient coordinates still take the
  original ordered path.
* The ordered and closed tail use the same slope -> install route ->
  bridge latch -> original pose kernel. Actual ready answers are
  consumed once, in the coordinator's issue order. The owner-local
  actors execute on the existing physical regional publisher.
* The read-only regional movement grant and actual writer use one
  admission implementation. The closed-ready-route diagnostic is
  recorded only after all publication barriers. Tail-only work is
  counted separately and is not counted as a track reservation batch.
* Every ordered variant requiring a ready route now checks availability
  before any dirty write or cell reservation. If the answer vanished or
  was already claimed after planning, the original deferred actor visit
  handles it; the stale plan is not committed, even after closed-lane
  refusal. Ordinary valid-plan ordering is unchanged.

No AirSlot mutation closure, shared-source reordering parallelization,
lookahead, new game rule, new storage schema, or independent regional
frame scheduling is included.

## Validation gates

Run the shared Cargo runner on a toolchain-enabled checkout:
```
python -m tools.group_tests check
python -m tools.cargo_run --trim-cache --dry-run --if-low-space
python -m tools.cargo_run -- test -p vera20k-sim-runtime --lib --features test-focus,tests-sim-movement spatial_ -- --nocapture
python -m tools.cargo_run -- test -p vera20k-play-cli --lib --features test-focus,tests-play-cli trace_ticket_budget_tests -- --nocapture
```

The new tests use registered and answered native searches, not fabricated
route answers. Require actual planner-produced TrackStart and fresh
turning TrackTail actions. Tail-only and mixed two-owner cases compare
ordinary with regional serial and parallel canonical state, actor, cell,
raw, AirSlot and serialized PathBatch bytes, journals, and route claims.
Tail-only must produce no cell/raw writes or track reservation receipt.
Post-plan stale-route tests require actual ordered fallback to defer with
no authoritative writes, and the unrelated answer remains available.
The earlier P1-A atomic refusal and all prior spatial movement tests
remain. An assertion tagged NOT_COVERED is a failed gate, not success.

Optional separate retail gate (requires a legal local installation):
set RA2_DIR and VERA20K_REQUIRE_RETAIL_ASSETS=1, then run
```
python -m tools.cargo_run -- test -p vera20k-play-cli --lib --features test-focus,tests-play-cli spatial_world_retail_three_way_gameplay_chain -- --ignored --nocapture
```
The retail log adds ready-tail counts; zero is not live coverage.

Current handoff validation: Node gateway/dedicated regression 57 passed;
Python launcher regression 11 passed; test group checker and Git diff
whitespace checks passed. The Rust runner reports cargo missing in the
handoff environment. No Rust compile/test, actual desktop match, or
performance result is certified. The next increment must act on the
local build/test log before broadening the workset. Do not claim F2 or
full-frame eligibility.
