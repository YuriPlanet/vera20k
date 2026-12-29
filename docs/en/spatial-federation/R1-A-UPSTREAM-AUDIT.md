# R1-A — Upstream audit and acceptance-tool repair

Status: tooling/documentation checkpoint; no Rust changes. ADR-001 is the accepted architecture. P1-J remains the validated native reference, not an accepted F2 or performance result. No upstream fetch, PR, main modification or live revision upgrade.

## Reproducible reference

- Upstream commit: `f6e98531778c01784956454277a903eb20a7a837`.
- Archived feature HEAD: `a23b9951ee61173c526a651a7705e9141c5c7889`.
- Reconstructed P1-J tree: `0887426b818898c48576b3031b9849cbaf707c38`.
- Reconstructed by applying the cumulative tracked P1-J patch to a separate checkout; `git write-tree` matches the local acceptance report. Personal `SkirmishSetups.ini`, logs and local scripts were excluded.
- The supplied acceptance report records Cargo check and 89 passed, 0 failed, 1 ignored native tests. This is evidence for the pinned P1-J tree, not a fresh Rust run of R1-A.

`R1-A-P1J-inventory.json` inventories every changed path, status, additions/deletions, path-based triage category, workspace manifest and local path-dependency edge. The original upstream-to-P1-J difference is 194 paths (77 new, 117 modified), 22,920 insertions and 866 deletions. Among the 117 modified paths: 50 native-execution, 24 storage/navigation, 21 client-adapter, 12 native-tests, 6 server-adapter, 3 build, 1 tooling. Categories are initial triage, not a proof that an individual hunk is necessary or can be deleted. No measured conflict rate or count of duplicated game rules is claimed.

From a checkout whose Git object database contains the P1-J tree (or a committed snapshot of it), run:

```sh
python -m tools.spatial_federation.upstream_audit --out /tmp/p1j-audit.json
```

The audit requires Python 3.11+ and Git, does not access the network or modify the worktree/index/refs, and compares immutable trees rather than local edits. `--base` and `--target` allow later revision comparisons. If a tree object is missing, reconstruct it using the validated patch in a **separate checkout**, not by staging personal files. The JSON is a historical baseline; future changes generate separate reports. Its classifications use file paths, and its graph is a static local path graph (all target conditions and optional dependencies included; dev dependencies separately marked). It is not Cargo metadata or a resolved external dependency graph.

## What to extract first

| Current source | Observed dependency | Next action / guard |
|---|---|---|
| `src/sim/regional_cohorts.rs` | std collections; `crate::sim::parallel::map_mut`; `log`; exposed by `src/sim/base/lib.rs` | Extract dependency-light cohort data and grouping into a leaf crate; keep the original ordered execution/worker backend through a thin seam. Preserve 8/24 tick policy, ordinal order and evidence. Do not substitute an independent Rayon pool. |
| `src/sim/world/spatial_contract.rs` | directory and receipts mostly std; `OwnerDirectory::propose_native_vertical_split` depends on `Simulation` | Move neutral ownership/stamp/workset/receipt contracts to a leaf crate; native scan remains an Adapter function or compatibility wrapper, not a duplicated `Simulation`. Preserve invalid epoch/actor/region, stale/duplicate/foreign-write rejection. |
| `src/sim/entity_store/regional_column.rs` | native `vera20k-sim-storage::sim::slots::Placement` | Separate generic indexing/placement from native row binding; retain placement contract and saved ordering; no raw layout copy. |
| `src/sim/pathfinding/regional_plane.rs` | serde + `vera20k_sim_base::sim::regional_cohorts::RegionalCohortSchedule` | Separate generic physical plane and serialization tests from native scheduling injection; avoid storage→base→storage cycles. |
| `src/util/synced.rs`, `src/map/resolved_terrain*`, `src/sim/cell_map.rs` | generic sync marks / native terrain / native occupancy | Prefer reusable upstream extension points for write tracking and storage; keep serialization/mirror behavior; do not copy game-specific data semantics. |
| `src/play_cli/*` + `tools/spatial_federation/*` | native GPU-free session and gateway | Reuse native session/command admission/runtime; convert host and protocol orchestration outside the native engine. Do not equate diagnostic JSON-lines host with complete native multiplayer protocol. |
| `src/app/match_runtime/spatial_*` + existing client hooks | rendering/input/projection and freeze contract | Keep a narrow optional client adapter; audit separately for upstream contribution. No local authoritative fallback. |
| `src/sim/world/*`, combat/movement/lifecycle receivers | direct mutable native world and ordered side effects | Highest semantic risk. Keep native gameplay implementation and current safety fallbacks until a verified seam replaces them. Do not extract whole native systems as copies. |

The existing `vera20k-play-cli` static non-dev local closure contains 30 packages including itself. No `vera20k` graphical root, `vera20k-ui`, `vera20k-render` or `vera20k-audio` package is in that closure. This is a promising reuse seam, not proof of headless independent build or external dependency exclusion. Full pinned workspace: 56 packages, 669 local dependency edges including target/optional/dev/build edges; no unresolved local path edges for these manifests. R1-D must confirm with actual Cargo metadata/tree and clean build. The archive remote is a local filesystem origin, not a live upstream main; R1-E still needs a second actual upstream revision.

## Acceptance-tool correction

The prior verifier used `--nocapture` and accepted a name substring on lines starting with `test`, which missed interleaved successful output and could accept a different test with a similar name. The repository-local verifier now selects captured libtest pretty output, clears inherited `RUST_TEST_NOCAPTURE`, requires exact terminal test records with `ok`, reconciles passed/ignored counts against summaries, rejects missing/zero/failed results, and requires named retail/trace gates. It does not trust an isolated diagnostic line or infer success from the running count. Existing runtime groups remain intact. Parallel test execution is retained by default (user may still set `RUST_TEST_THREADS`). Successful native test stdout is now captured rather than streamed; targeted diagnostic replays can be separate from the acceptance gate. This does not introduce stable JSON libtest output; it deliberately uses the existing stable pretty format.

The historical interleaved shape is covered by Python regression tests and is rejected rather than guessed. New synthetic complete parallel captured records, zero-pass/ignored/name-collision/failure cases, and immutable graph tests pass. No actual libtest run of the modified verifier here (no Rust toolchain). R1-A tool integration remains to be confirmed on the next Rust-enabled run; the old native P1-J evidence remains valid.

## Next stage and gates

Start R1-B with the neutral cohort scheduler and ownership contract, maintaining existing reexports and behavior; leave generic physical storage extraction for a separately validated increment. Compare the native Classic/serial/parallel paths and run the existing P1-J gate set after changes to Rust. Do not count file moves as reduced maintenance cost until upstream changes can be removed and the compatibility seam is validated. The R1-A code does not implement an independent server or grant a complete regional Tick.
