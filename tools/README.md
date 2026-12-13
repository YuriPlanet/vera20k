# Repository tools

Start here before writing a session-local helper. Run commands from the checkout
root with Python 3.12 or newer (the build runner alone supports 3.11). Individual native tools also require Unicorn;
see [native setup](native_oracle.md). This index covers the shared entry points;
oracle families index their own fixtures and producers.

| Job | Owner / entry point |
| --- | --- |
| Build the optional browser client and minimal preview page | [Wasm guide](../docs/en/wasm.md), `python3 tools/wasm/build.py` |
| Observe match data or explicitly enable offline trainer/event tools | [Telemetry dashboard and debug build](telemetry-dashboard/README.md) |
| Give a new worktree its ignored `ini/` and `VERA.INI`, or a clone its `VERA.INI`; report what the game, retail tests and oracles still need | `python -m tools.prepare_checkout` |
| Run all Python tool and source-skill tests | `python -m tools.run_tests` (below) |
| Plan the fast PR CI gate's Rust, Python and diff-scoped test groups | `.github/workflows/pr-fast.yml`, `python -m tools.pr_fast_plan` |
| Play a client built on the relay protocol crate of every build the lobby admits against a relay change (CI only) | `.github/workflows/relay-compat.yml`, `tools/relay_compat.py` |
| Play a launcher's (`-SPAWN`) match on loopback: direct, through a local relay with a stand-in lobby, or with browser players | [spawn runs](spawn/README.md), `tools/spawn/run.sh` |
| Inspect process audio definitions, sample sources and retention evidence | [Process audio catalog owner](audio_catalog_owner.md), `asset sound` |
| Wait for builds; test, check, lint or build the current checkout; preserve A/B binaries | `python -m tools.cargo_run` (below) |
| Measure an autoplay change: build, run the retail tests, and play the pinned matches side by side | `python -m tools.autoplay_check` (below) |
| Avoid shell traps that make a failed run look clean | [shell pitfalls](#shell-pitfalls) |
| Compile and test one optional capability (`phobos`, diagnostic builds), or all of them | [capabilities](../docs/en/capabilities.md), `python -m tools.capability_tests` |
| Run a committed test map headless or interactive, by scenario name | [capabilities](../docs/en/capabilities.md#test-maps), `python -m tools.run_test_map` |
| Generate a large map, such as 500×500 with 30 starts | `python -m tools.scale_map large500.map --size 500 --starts 30` |
| Time the 20,000-unit, 30-house battle: the simulation tick and the client frame, on the shipping profile | [the scale benchmark](../docs/en/scale-benchmark.md), `python -m tools.scale_bench` |
| Rebuild the docs Atlas index, search index and per-document content packs to preview them locally; the [docs site workflow](../.github/workflows/docs-pages.yml) builds and publishes them, and they are not committed | `python -m tools.build_docs_atlas` |
| Find a built or preserved host executable for shell use | `python -m tools.cargo_run --resolve asset --profile release` (below) |
| Run retail corpus checks or export a decoder-baseline candidate | [retail corpus](retail_corpus.md) |
| Check hermetic gameplay fixtures against production-selected retail sources | [retail fixture contracts](retail_fixture_contracts.md), ordinary library tests with `RA2_DIR` |
| Run the ignored library tests the retail install alone satisfies; a missing input fails | [retail-backed ignored tests](#retail-backed-ignored-tests), `python -m tools.retail_tests run` |
| Inspect exact retail INI values through production sources and readers | [INI lookup](ini_lookup.md), `asset ini-get` |
| Select media archives without ambient argument parsing | [media policy](media_policy.md) |
| Inspect/extract/render assets | [asset browser](asset_browser/README.md), `asset` binary |
| Convert a game folder's Bink movies to AV1 WebM replacements in rebuilt movie archives | [WebM movies](../docs/en/webm-movies.md), `python3 -m tools.movies_webm --game-dir <game> --out <dir>` |
| Convert an HD art pack's PNG pictures to WebP twins a viewer cannot tell apart at 1:1 | [HD art](../docs/en/hd-art.md#install-an-hd-art-pack), `python3 -m tools.webp_twins <pack> <out>` |
| Make a smaller copy of a game folder whose sounds, music and taunts are Opus (docs/en/opus-audio.md) | `python3 -m tools.opus_pack --asset <asset> --src <game> --out <new>`; `asset mix-rebuild`, `asset audio-export` |
| Convert RA3's end-game art into `[EndGameScreens]` pictures: banners unclipped, score pages filled | `python -m tools.end_game_cards --sources <dir> --out <dir>` |
| Reproduce FireAt-tail launch goldens | [projectile fixture family](projectile_oracle/README.md) |
| Reproduce native projectile launch, timer, collision and arc-domain goldens | [projectile comparisons](projectile_oracle/README.md); shared [slope initializer](native_slope.py) |
| Reproduce palette, scanline, brightness and Ground/Level goldens | [checked palette oracle](palette_oracle/README.md) |
| Reproduce Unit Foot Z selectors/composition and prepare a cliff comparison map | [checked Foot Z oracle](render_depth_oracle.md) |
| Reproduce ground-height setters and Unit/Infantry placement leaves | [checked ramp-height oracle](ramp_height_oracle.md) |
| Reproduce native animation boundary decisions and stores | [checked Anim boundary oracle](anim_oracle/README.md) |
| Replay the Anytown packet's native witnesses and check its receipt | [checked native replay and receipt](spatial_oracle/anytown_damage/README.md) |
| Compare empty-IFV bridge pursuit, missiles, collapse, Stop and restoration | [conditional native continuation and input provenance](spatial_oracle/fv_cell_attack/README.md) |
| Read/disassemble native VAs; scan callers, fields and bytes | [native inspection](native_inspect.md), `python -m tools.native_inspect` |
| Refresh the compiled mouse-cursor descriptor and action-to-row tables | [mouse cursor tables](mouse_oracle/cursor_table.md), `python -m tools.mouse_oracle.cursor_table` |
| Compare Ghidra decompiles, callers and native stack frames | [Ghidra comparisons](ghidra_compare.md), `python -m tools.ghidra_compare` |
| Replay a recorded annotation pass onto another copy of the Ghidra database | [Ghidra annotation passes](ghidra_pass.md), `ApplyGhidraPass.java` |
| Reproduce Foot coordinates and bridge source-layer / reachability queries | [checked Foot bridge-layer oracle](spatial_oracle/foot_bridge_layer.md) |
| Run native executable comparisons | [native oracle runner](native_oracle.md) |
| Find a spatial, rules or shell/storage oracle's shared fixtures, producers and Rust consumers | [spatial](spatial_oracle/README.md), [rules](rules_oracle/README.md), [storage](storage_oracle/README.md) |
| Reproduce occupied-Building weapon/foundation queries and the scan-bound slice | [garrison queries](garrison_oracle/weapon_range.py), with JSON goldens and coverage sidecar |
| Preserve failed native execution context and diagnose timeouts | [native failure reports](native_oracle.md#investigating-a-failed-native-run) |
| Compare shell captures | `python -m tools.shell_capture_diff --help` |
| Capture and certify shell routes | [shell certification](shell_certification/README.md) |
| Capture and certify tactical routes | [tactical certification](tactical_certification/README.md) |
| Measure resident unit-atlas texture pages and sprite counts | [production map observation](map_observation.md#resident-unit-atlas-measurement) |
| Validate retained map captures or compare exact production observations | [map observation](map_observation.md), `python -m tools.map_observation compare` |
| Name scenario command targets, inspect timelines and assert observed effects | [named commands and inspection](map_observation.md#named-commands-and-outcome-inspection), `python -m tools.map_observation inspect` |
| Load a chosen retail map, step, capture and exit | [map observation](map_observation.md), `python -m tools.map_observation` |
| Render a whole map as one picture, such as its preview on vera20k.org | `python3 -m tools.map_render --help` |
| Run one bounded child with retained diagnostics | `tools.child_process.run_child` (shared by capture wrappers) |
| Check shell UI matrices | [exact shell matrix](exact_shell_ui_matrix/README.md) |
| Run stock-YR end-to-end checks and available native comparisons | [end-to-end checks](e2e_parity/README.md), `python -m tools.e2e_parity run` |
| Synchronize authoritative skill sources | `python tools/skill_sync.py --write`, then `--check` |

## Capture files

The JSON a Rust test reads is the golden. Raw capture archives, receipts and
validation records are not committed, and the committed JSON holds only fields
some Rust source names, written compact (no indentation).

On 2026-11-14 the raw archives that no Rust test read were removed and the
test-read JSON under the `*_oracle` folders was trimmed this way. A harness
whose archive is gone can no longer rebuild its JSON from the repository: a
rebuild needs a new capture, and Git history holds the old archives and the
untrimmed files. A harness that still runs writes more than is committed; trim
its output the same way before committing it. Hand-written profiles and the
palette fixtures, which a tool checks by hash, keep their formatting.

A corpus that records the RNG streams before and after every row can store
each distinct state once: `python -m tools.share_rng_states FILE` moves them
into a top-level `shared_rng_states` table and leaves `{"rng_state": n}` in their
place. A corpus that is a bare list becomes `{"rows": list}`, so its tests
read `["rows"]`. Tests that load it through `test_fixture::json` see the
states where they were, so read such a corpus only that way. This took nine
corpora, `anytown_damage/foot_missions.json` among them, from 55.5 MB to
24.2 MB.

## Retail-backed ignored tests

```sh
export RA2_DIR="/path/to/Yuri's Revenge"
python -m tools.retail_tests list
python -m tools.retail_tests run
python -m tools.retail_tests run --filter sim::world:: --filter headless_scenario:: -- --test-threads=4
```

Library tests that need the retail install, take minutes or need a device are
`#[ignore]`d, so ordinary `--lib` runs and the platform workflows skip them.
`run` is their routine run. Before any build it requires `RA2_DIR` to be the game
folder (with `ra2md.mix` and `gamemd.exe`) and `ini/rulesmd.ini` to exist, the
checks `prepare_checkout` reports; a missing one exits 2. It then lists the
ignored tests of every crate with test groups through `cargo_run` (`--lib`), keeps the selected
ones and runs them with `--ignored --exact`, `VERA20K_REQUIRE_RETAIL_INI=1` and
`VERA20K_REQUIRE_RETAIL_ASSETS=1`, so a fixture without its input fails instead
of printing `SKIPPED` and passing. The closing summary names each selected test
that failed or printed no result (a crashed test binary, a batch that did not
build); either exits nonzero. `--filter` keeps the selected tests whose path
contains any of its texts, which is how to run a modest batch; arguments after
`--` go to the test binaries.

Each test's `#[ignore = "..."]` reason selects it; the first class that matches
wins, and `list --all` shows where every test landed:

| Class | Its reason mentions | Run |
| --- | --- | --- |
| `gpu` | GPU, wgpu, adapter, offscreen or readback | no |
| `device` | X11 or an audio output device | no |
| `input` | a `VERA20K_*` variable or the recorded retail corpus ([its own profile](retail_corpus.md)) | no |
| `manual` | manual timing, a census, a benchmark or a local export | no |
| `run` | starts with `slow;` or `physical`, or with `requires`/`needs` and names the retail install, archives or stock data | yes |
| `other` | anything else, such as a recorded failure | no |

A slow test that passes without the retail data, by checking only what needs none
or by printing `SKIPPED`, is ignored as `slow; CI runs it`: CI ran it before it
left ordinary runs and still does. The library test job (`.github/workflows/test.yml`)
runs `python -m tools.retail_tests ci` after `cargo test --workspace --lib`; it
runs that build's two library test executables with `--ignored --exact` on those
tests alone, without the retail-requirement variables, and reports like `run`.
It refuses to start outside GitHub Actions, since it runs Cargo directly; `run`
takes these tests locally with the rest of the `run` class.

An ignore reason must therefore name every input beyond `RA2_DIR` and `ini/`.
Coverage stops there: the excluded classes stay manual, tests this platform
compiles out are not listed, and a test that returns early on some condition other
than a missing retail input still passes without checking anything. The tests run
in the unoptimized test profile, so the debug cross-checks run with them. There
are no integration test targets; `tests/` holds fixture data only.

## Dev chord builds

For the optional browser dashboard and separately gated trainer/event hooks,
see the [offline debug build](telemetry-dashboard/README.md#offline-trainer-and-event-hooks).

The default `dev-overlays` feature carries the Ctrl+Shift dev chord, including
the renderer-native diagnostic overlays (cell grid, heightmap, pathgrid, foot
path, fog), the debug pause and quicksave/quickload. Development builds,
captures and tests keep it; captures send literal Ctrl+Shift+M/N for
quicksave/quickload. The release workflow builds `vera20k` with
`--no-default-features`, so shipped binaries carry no dev chord; build that
configuration locally with:

```sh
python -m tools.cargo_run -- build --locked --release --no-default-features --bin vera20k
```

## Autoplay measurement loop

For current AutoPlay fixed-seed regression use `python -m tools.autoplay_benchmark`.
It saves each result immediately, guards resume identity and supports exact paired
comparisons. The legacy runner below is retained for ad hoc checks.

```sh
python -m tools.autoplay_check                                   # the pinned seed
python -m tools.autoplay_check --report target/autoplay-results/matrix.csv  # re-read a matrix
python -m tools.autoplay_check --seeds 0x5EED,19,10              # three seeds at once
python -m tools.autoplay_check --skip-tests --ticks 12000       # a shorter look
python -m unittest tools.tests.test_autoplay_check -v

A whole matrix -- every faction against every opponent on every map -- is the
same script: `--local`, `--opponent-countries`, `--credits`, `--units`,
`--wall-seconds`, `--csv` with `--resume`, and `--report` for the pivots.
```

One command for the loop an autoplay change needs: build the fast-profile
match binary, run the retail strategy tests, and play the pinned matches,
side by side, printing what each run said (the result tick, the yards the
house ended with, the walls on the ring, the superweapon plot the build list
chose, and the crates that were collected).

The profile matters more than anything else here. The dev profile is
`opt-level = 1`, and a 36 000-frame match on it takes about three minutes;
the fast profile is release optimization with an incremental build, and the
same match takes about one. The matches are single-threaded, so several seeds
run at once cost about as much wall clock as one.

The retail install is read from `RA2_DIR`; without it the build and the tests
still run and the matches are reported as skipped.
## Test groups

A test run that names one part of one crate compiles only that part's tests:

```sh
python -m tools.cargo_run -- test -p vera20k-sim-runtime --lib sim::combat::gattling
python -m tools.cargo_run -- test -p vera20k-sim-runtime --lib air_motion_matches_original_queries_independently_of_orders_and_restore
python -m tools.cargo_run -- test -p vera20k --lib app::input::camera::
python -m tools.cargo_run --all-tests -- test -p vera20k-sim-runtime --lib sim::combat::gattling
python -m tools.group_tests list
python -m tools.group_tests check
python -m tools.group_tests tag
python -m tools.group_tests lend sim::deploy_tests sim-movement
```

Each crate's test modules belong to groups. A group is a `tests-<group>` feature
and, under `[package.metadata.test-groups]` in the crate's Cargo.toml
(`src/Cargo.toml` for the engine), the module path prefixes it owns; the longest
prefix that starts a module's path owns it. The tools find the crates from the
workspace: every member whose manifest has that table, the client last. A group
listed under `[package.metadata.test-groups-follow]` holds tests of another crate's
code (core's `rules-in-core` and `map-in-core`, the rules' and maps' tests that need
the engine), and the fast PR gate runs it whenever a listed leader matches (a crate
name matches any group of that crate, or `package:group` matches that specific group). A
test module is declared
`#[cfg(all(test, tests_<group>))]`. The crate's build script
(`src/test_group_cfgs.rs`) switches every group on, so `cargo test`, a
`--workspace` run, the Test workflow and the Release test job compile and run
every test as before. Only the `test-focus` feature narrows a build, to the groups
whose features are on.

For one package selected with `-p`, use filters starting with the complete
module root, such as `sim::movement::`. The runner reads the manifest and
selects at most two independent groups. A parent Cargo feature can include
a smaller group. For example, movement includes the motion queries, driving,
jumpjet and locomotor tests. Editing one of these modules still runs the
broader movement checks in the fast PR plan. A whole-crate selection reuses
the ordinary test executable and incremental cache.

A single short name on a default-feature `--lib` run can also select a group.
The runner checks for a unique literal occurrence in Rust source, including
untracked files, and requires a direct test declaration. It checks again
after waiting for a compile slot. A module named via `#[path]` can carry
its own group declaration. An unresolved path alias, explicit output format
or target runner in the environment disables short-name inference. If a
custom runner bypasses the recorder and the result of an inferred run is
unknown, the command fails with a diagnostic instead of repeating a test
that may have run. Libtest gets the original filter. If the inferred
group has no match, the runner retries with the full crate compiled. For
`--exact`, use the complete test path.

Ambiguous names, partial short names, mixed short and qualified filters,
more than two independent groups, `--workspace` and `--all-tests` before
`--` keep full compilation. In particular, a name beginning with
`simulation_` cannot select a group just because it starts with `sim`.
A run with no matching tests exits 101. The module ownership audit still
runs alongside Cargo.

Measured on the same one-value edit with the same command, with every test
compiled and with one group (November 2026, Cargo time):

| Crate and filter | Every test | One group | First build of a group |
| --- | --- | --- | --- |
| `vera20k-core`, `sim::combat::gattling` | 26.5 to 27.6 s | 10.0 to 12.0 s | 51 s |
| `vera20k`, `app::input::camera::` | 18.0 to 20.9 s | about 12 s | 63 s |

With no test at all the engine crate rebuilds in about 8 s and the client crate in
about 10 s, and a group adds roughly 0.05 s per 1,000 test lines it compiles: the
client crate cannot go far below half, and an engine group should stay under about
65,000 compiled lines. Each distinct selection that narrows the
crate's tests has its own build. Its first build compiles them from nothing, and it
keeps its own incremental cache (0.5 to 1.3 GiB) and test executable (0.13 to
0.18 GiB); the build of every test keeps 2.6 GiB and 0.3 GiB for the engine. The
cache retention below protects the latest incremental state of recently
used profiles. An older test executable can still be superseded by a
newer one for the same crate.

Test code that more than one group uses:

- A test module that code outside the groups uses (a `#[cfg(test)]` function or
  impl in production files) is marked `#[cfg(test)] // shared by test groups` and
  compiles in every test build. Keep shared helpers available and put the
  owning cfg (for example `#[cfg(tests_sim_world_c_o)]`) on the test
  functions or private test submodules in that file.
- A test module another group's tests use lists that group after its own:
  `#[cfg(all(test, any(tests_sim_h_o, tests_sim_movement)))]`.
  `python -m tools.group_tests lend <test module path> <group>` writes it, and
  `lend <test module path> all` marks the module shared. Lend the smallest module
  that holds the helper: every lent line compiles in the borrower's builds.

When a focused build fails on an item rustc reports as "configured out", a test of
the group has started using another group's test code. The runner then compiles
every test instead, in the same run, and says so; `lend` the module the error
names to repair the group.

A new `#[cfg(test)] mod tests` works without a group: it compiles in every test
build. `python -m tools.group_tests tag` writes each test module's group, `check`
lists the modules that are out of step, and a focused run prints the first of
them once Cargo finishes (it checks while Cargo builds; the check only advises).
To add or split a group, edit the table and the features in the crate's
Cargo.toml, then run `tag` and build the new groups once.

## Cargo ownership and labeled builds

```sh
python -m tools.cargo_run -- test --workspace --lib
python -m tools.cargo_run -- clippy --workspace --lib
python -m tools.cargo_run --label release-before -- build --locked --release -p vera20k --bin vera20k
python -m tools.cargo_run --label tests-before -- test --workspace --lib --no-run
python -m tools.cargo_run --resolve asset --profile release
python -m tools.cargo_run --resolve vera20k --profile release --from-label release-before
python -m unittest tools.tests.test_cargo_run -v
```

`--profile fast` (Cargo.toml) optimizes like `--release` but compiles the workspace crates
incrementally, so a play-test, capture or other run after an edit rebuilds in a fraction of the
time. Keep timing and performance numbers on `--release`. The runner records, labels and
resolves `fast` host executables as it does `release` and `debug` ones.

`tools.scale_bench` takes the repository lock exclusively for every timed
run. If a recorded test is still running when the benchmark gets its turn,
the benchmark goes to the back of the queue once, keeping the original
deadline. This lets pending builds run during the test. On its next turn
it waits for all compilers and recorded tests before timing. The timed
sample itself stays exclusive.

`--wait-seconds 60` bounds the wait (default one hour). Ctrl-C interrupts the
runner. It does not kill other owners. Failed commands retain their exit code,
produce no label and leave compiler diagnostics visible. Source edits during a
run fail validation even if Cargo succeeds: labelled builds compare file
contents, other runs compare sizes and timestamps.

The repository lock covers all worktrees sharing a Git directory. On POSIX
hosts two unlabelled native builds can overlap in different worktrees.

- Requests from updated runners register in arrival order, including each
  benchmark sample. If the first waiting build cannot use a spare slot,
  one compatible build may join the running compiler ahead of it. The
  waiting build keeps its place for the next free primary slot. A queued
  exclusive job at the front never offers a slot.
- Tickets in `owned-builds/cargo.waiters` are temporary. A process lock
  identifies a live ticket. Crashed processes are skipped, and runners
  remove their tickets on cancellation or timeout. Older runners still
  respect the shared locks but do not participate in ticket ordering.
- The first build keeps its usual worker count. A focused library test or a
  single-package `check --lib` can join a debug build, check, Clippy run,
  test or a `build --profile fast --bin vera20k`. The joining job uses at
  most two Cargo workers.
- The fast game can also join a focused test or single-package library
  check if it has already been built in that checkout. It uses at most
  four workers. Two fast builds cannot overlap.
- The joining profile must already have Cargo fingerprints. Both jobs must
  use the same cache root and policy. Admission requires free space above
  the reserve equal to the retention headroom, capped at 2 GiB when both
  profiles are warm. The architecture tests below have a narrow exception
  for cache roots and fingerprints. The runner reports the worker limit
  when it shares.
- When either job finishes, a waiting warm job can take the open slot
  under the same checks and worker limits. A surviving second job must
  hold a live ownership lock for this handoff. Older runners without it
  finish before another pair can start.
- Set `VERA20K_SERIAL_CARGO=1` for exclusive compilation. Explicit Cargo job
  counts, target overrides, other profiles, labels, maintenance, Windows
  and older runners retain exclusive compilation.

The runner waits for any other observed Cargo or rustc process on the host.
Only descendants of a live peer holding a compile slot may overlap. Use the
runner in every worktree. Independent clones have separate locks and an
unwrapped process can still start after inspection.

Registry updates and dependency seeding stay serialized. The last compiler
out checks retention, including on failure. Each checkout holds its own lock
through testing to prevent relinking a running executable. Cargo hands the
test recorder each executable's arguments, environment and working directory.
The runner releases the compile lock before launching the tests in parallel.
The first streams its output and the others print in order. Every executable
runs to completion and any failure exits 101. A configured host target runner
takes precedence and executes tests under the compile lock.

Every run ends with one stderr line saying where its time went, including after a
failure, for example
`cargo_run: 94.2 s in all: 31.0 s waiting for the build lock, 12.1 s cache retention, 48.3 s Cargo, 2.6 s tests`.
It stays visible when callers keep only the tail of the output.

Each worktree has a separate cache under
`<cache root>/owned-worktrees/<checkout-path-hash>`, where the cache root is
`CARGO_TARGET_DIR` when set and otherwise the `target/` of the repository's primary
checkout (the parent of the common Git directory), never the worktree's own `target/`.
A checkout therefore has one cache whichever session builds it, as long as every
session either leaves the variable unset or points it at that same directory; the
runner notes on stderr when the registry holds another cache for the checkout.
The first build of a profile (`debug`, `fast` or `release`) in a checkout's cache,
also the first after retention cleared that profile (below), starts from the registry and git dependency units of another live checkout's cache,
preferring one built from the same `Cargo.lock`, then the most recently used
profile (falling back to checkout recency for old records). The
runner copies them under both locks, as copy-on-write clones where the filesystem
supports them (APFS, Btrfs, XFS) and plain copies elsewhere, keeping timestamps, and
prints one `Seeded ...` line. Cargo then reuses every unit whose name and fingerprint
match and builds the rest. Workspace crates and incremental sessions are never
copied: Cargo judges them by this checkout's source timestamps, so a copy could pass
for a build of different source. Cross-target builds are not seeded, and a failed seed
leaves Cargo to build what it lacks ([_cargo_seed.py](_cargo_seed.py)). Retention
counts a clone's blocks in full; free space, which the reserve measures, shows the
real cost. Existing shared caches are neither deleted nor trusted.
`--target-dir`, `--manifest-path`, `--config` and `--message-format` are reserved
by the runner. Other Cargo/test arguments and the caller's environment pass through.
Tests must select `--lib`. The runner does not give a new worktree the ignored `ini/`
and `VERA.INI`; `python -m tools.prepare_checkout` does.

To extract retail INIs into a fresh clone's `ini/`, build the extractor through
the shared owner, then resolve its recorded executable:

```sh
python -m tools.cargo_run -- build --bin extract-ini
python -m tools.cargo_run --resolve extract-ini --profile debug
```

Run the returned absolute path with your Yuri's Revenge game folder as its
argument. Quote both paths; in PowerShell, prefix the executable path with `&`.
If the argument is omitted, the extractor reads `RA2_DIR`, then `VERA.INI`.

A label preserves every executable reported by **that Cargo invocation**, including
fresh cache hits, under `<git-common-dir>/owned-builds/artifacts/<label>`.
Executables retain their original basename inside numbered subdirectories. Each has
a copy of the build’s two loose `Terrain` files beside it, so map loads still work
after the checkout changes.
The printed directory's `manifest.json` gives the executable filenames, SHA-256s,
checkout, commit, dirty status, combined tracked/nonignored source hash, command,
Cargo/Rust versions and common build environment overrides. Labels cannot be
replaced. This supports builds of selected binaries and `test --lib --no-run`;
labels are not attached to checks or executed tests. A preserved test binary reads
its fixtures from the checkout that built it when it runs (`src/test_fixture.rs`),
so run it from that checkout while it still matches the manifest's source hash.

A label hashes every source file again. An unlabelled run instead keeps each
file's digest in the checkout's own Git directory (`cargo-run-sources.json`), and
its next run reads only the files whose size, timestamps or file ID changed.

The manifest identifies source and executable bytes; it is **not** a hermetic
reproducibility claim. Ignored/local retail inputs, external dependencies, Cargo
user configuration and arbitrary build-script environment inputs are not sealed.
Capture and native-oracle tools retain responsibility for their own input evidence.
Debug-symbol sidecars are not copied. Retention preserves required debug objects
and sidecars; keep the source checkout when debugging a preserved binary.

Cargo runs check retention automatically, under the same build lock. A retention
pass inventories every registered cache, which takes seconds and grows with each
worktree, so the runner starts one only when it can matter:

- **Before compiling**, when the target volume is below the minimum free space
  (labelled builds also measure the saved-artifact volume).
- **After compiling**, also after failed builds, at most once every two hours
  (`AUTOMATIC_INTERVAL_SECONDS`), or at once when a volume is below the minimum
  or cannot be measured, or when a cache has been abandoned (below) since the
  newest applied pass. Any applied pass counts, including one that ended
  blocked or partial; a dry run does not. An unconditional `--trim-cache` always runs one.
- **Skipped** while the newest applied pass found nothing removable, finished
  within that interval and nothing deciding removability has changed since:
  cache directories, registered roots and profiles, protected executables,
  which cache profiles are idle, and the checkout locks that held an otherwise
  reclaimable executable or idle profile back. A recent file in a profile
  with an old registration sets a deadline to recheck eligibility. While the
  reserve is short, only a pass that found it short counts.

Between passes the cache can exceed its budgets; the free-space reserve is still
measured on every invocation. Defaults are **40 GiB total compiler
cache**, **16 GiB incremental cache**, and **12 GiB minimum free space** per cache
volume. When the reserve is short, retention aims to free **8 GiB of headroom**
above it using disposable files and idle profiles. **A profile used or
written in the past hour keeps its latest incremental state**, even below
the minimum. This applies to automatic cleanup, previews and explicit
trims. If safe cleanup falls short of the minimum, the runner declines
the build. Missing only the extra headroom never blocks a build. Set
`VERA20K_CACHE_GIB`, `VERA20K_INCREMENTAL_GIB`, `VERA20K_MIN_FREE_GIB` and
`VERA20K_FREE_HEADROOM_GIB`, or pass `--cache-gib`, `--incremental-gib`, and
`--min-free-gib` before `--`; they set the policy the next pass applies. Sizes
accept finite nonnegative decimal GiB.
Cache budgets are soft: protected files and the working sets of profiles used
within the hour (below) can keep the cache above them.
The minimum free-space target also controls build admission: after cleanup, the
runner measures the target volume again and blocks Cargo below that target.
Labelled builds also check the saved-artifact volume. Measurement failure blocks
the build; it never permits unsafe deletion. This reserve cannot predict the
peak size of a future build or prevent unrelated applications consuming space.

Before a large build, run the conditional preview.

```sh
python -m tools.cargo_run --trim-cache --dry-run --if-low-space
```

It measures the checkout's target and saved-build store, using the nearest
existing parent for a new directory. If both meet the reserve, `reserve_met`
reports the free bytes immediately without joining the build queue, scanning
cache files or writing a receipt. This check covers free space only. The runner
still measures space under the lock before admitting Cargo.

If either volume is short, the preview joins the queue and measures again.
If space is still short, it runs a full dry run. The JSON output includes the
second measurement in `prebuild_check`, even for a new target volume with no
registered caches. Resolve any remaining shortfall before a large build.
Preserve required files and report any space that still needs to be freed.
Measurement errors stop the check.

For the full file-by-file plan regardless of free space, omit `--if-low-space`.
Only the second command below applies cleanup. It always makes a fresh plan.

```sh
python -m tools.cargo_run --trim-cache --dry-run
python -m tools.cargo_run --trim-cache
```

The owner records every new target (including failed, unlabelled, check and custom
target invocations) in `owned-builds/cache-roots.json`, with the last run of the
cache and of each host profile directory it built. Historical labelled roots
are adopted only when their live checkout/common Git directory and namespace
prove ownership. A registered cache whose checkout no longer exists is abandoned
once it has been idle ten minutes (`ABANDONED_SECONDS`), it sits in this repository's
cache root under its checkout's namespace, and no run holds that checkout's lock.
Every pass then removes the Cargo profile output in it, host and `--target` builds
of any profile (such as `shipping` or `wasm`) included, whatever the budgets, apart
from files a preserved or latest build
still names; its latest record goes first, since only its live checkout could resolve
it. Empty directories go with it, and a cache left empty leaves the registry.
Unregistered or unverifiable caches stay untouched.
Only orphaned `deps/*.rcgu.o`, complete finalized incremental sessions, older
Mach-O/ELF executables in `deps` and, while the reserve is short, all of a profile
unused for an hour (below) are eligible; paths must belong to exact Cargo
profile directories. An older executable is a `<name>-<16 hex>` file with a newer
one of the same name beside it, no other link, and no preserved or latest record
naming it; a checkout whose `cargo_run` holds its lock keeps all of them, since
its recorded tests may still run. Objects only older executables name become
eligible after those executables, never ahead of them. Cross-target profiles require
an executable path reported by Cargo or retained in a preserved build manifest.
A session counts as complete when it holds only files rustc writes there: its
dependency graph, query cache, work-product index and metadata, and each codegen
unit's object and, under ThinLTO (the `fast` profile), pre-LTO bitcode and import
keys. While any target is unmet a pass first takes the disposable files: orphaned
objects, older executables and every finalized session but a crate's newest,
which rustc never reads again, oldest first. A crate's newest finalized session
is its profile's working set. Working sets leave whole, one cache profile
directory (`debug`, `fast`, `release`) at a time and least recently used first,
so the most recent work keeps all of its own. Recency is the last run the
registry records for that profile, or its cache's last run where none is
recorded. A run registers when it starts and when Cargo ends. Neither a
budget nor a short reserve can evict a working set until both the last
use and all file writes are at least an hour old (`ACTIVE_PROFILE_SECONDS`).
A held checkout lock protects its working sets as well. Just before deletion,
cleanup tries to acquire the affected checkout locks without waiting. If a
build queued during inspection, cleanup stops before removing any files.
Outside a clear, working sessions and sessions
containing links or unknown files stay protected. Shared compiler objects are eligible only when every inode alias
is accounted for in registered caches and required debug-reference paths survive.
Unknown external hardlinks remain protected; the cleaner never unlinks a required
debug path. Cache and reclaimed-space accounting counts each inode once, and
removing an alias does not claim freed allocation while another alias remains. Source, assets, native evidence,
labels and debug sidecars are never deletion candidates, nor are libraries and other
executables outside a clear. Every saved executable remains protected, including library-test binaries.
Already absent debug inputs are reported separately as degraded debugging support;
their absence does not block deletion of independently verified orphan objects.
Existing dependencies remain protected even when another input of the same binary
is missing. Restored/mutated dependencies invalidate an in-progress deletion plan.
This does not restore lost symbols or claim complete debugging support.

While the reserve is short, a profile unused for an hour is also cleared, least
recently used first like the working sets: its libraries, build scripts and their
output, fingerprints and executables go, the build `--resolve` names included,
then rustc's session lock files, sessions a stopped build left and the emptied
directories, so the profile's next build seeds it like a new one. A clear keeps the
files an executable it keeps names (one outside the profile, or with a link the
caches do not account for), PE images, PDBs and dSYM bundles, and all of a checkout
whose `cargo_run` holds its lock. When a clear leaves only recognized entries
in `deps/` or `build/`, the next build seeds around those units. It skips each
retained hash including its fingerprint, leaving Cargo to rebuild that unit.
An existing fingerprint tree, links or unknown entries prevent this seeding.
The budgets never clear a profile.

Mach-O inspection reads every N_OSO/N_AST reference directly from every symbol
table/universal slice, including missing inputs that dsymutil's debug-map output
omits. ELF embedded DWARF uses GNU `readelf`. PE32/PE32+ images are checked
directly. The only supported PE debug directory is the x64 MinGW linker’s
standalone 53-byte `.buildid` with a single identifier, empty filename and
embedded DWARF. A named PDB, legacy DBG, other debug directories,
external/split/compressed DWARF and thin archives stop trimming. PE executables
and PDBs remain protected. PE DWARF uses GNU `objdump` or, with Apple’s
system objdump, the Command Line Tools’ `llvm-dwarfdump`. The latter checks
abbreviations and accounts for every byte of the compilation units in ordinary
DWARF32 versions 2–4. Unsupported output or a missing inspector blocks cleanup.
The readers do not request external files and disable debuginfod servers.
Malformed inputs, links, unknown formats and inspector failures still block deletion.

Inspection results and preserved SHA checks are reused only while executable
identity (including inode and ctime), expected checksum and inspector revision match.
The cache retains the two most recently written inspector revisions for each
unchanged executable so switching between worktrees can reuse either result.
Older runners use a separate record. Each full pass computes the directory
digest from its inventory and checks all candidate paths again before deletion.
Dependency presence and identity are always checked anew. A pass also stops when the
registry, a latest record or a label manifest is rewritten under it, but not for a
ctime change alone: macOS changes theirs some time after each rewrite. Unknown inode identities
are never reused. Unchanged inspector failures are cached for at most five minutes;
changing the binary, inspector or readelf identity retries immediately. These caches
never authorize deletion without fresh inventory and dependency checks. Automatic
cleanup failure reports its reason; Cargo can proceed only when a fresh
measurement meets the configured free-space reserve. Explicit trimming returns
nonzero on inspection/deletion errors. The opt-in compiled checks run with
`VERA20K_CACHE_NATIVE_TEST=1 python -m unittest tools.tests.test_cargo_macho tools.tests.test_cargo_cache_native`.

Saved builds have a separate, explicit lifecycle. Default to unlabelled iteration;
preserve only binaries needed for active comparisons, captures or debugging.
Prefer `fast` binaries for ordinary captures and label debug tests selectively.
Evidence should reference the shared label, manifest, binary hash and results
instead of creating additional executable copies.

Run retirement, including its dry run, only to retire owned labels or to investigate
disk pressure; preserve required binaries, dependencies and evidence.
After a validated chain merges, review its exact owned labels. Keep the final
build and relevant control/debug binaries still required; archive manifests,
checksums, results and native inputs through their evidence owners. Preview
superseded labels, then apply the same exact selection without `--dry-run`, then
trim rebuildable compiler caches:

```sh
python -m tools.cargo_run --retire-label old-test-v1 --retire-label old-release-v1 --dry-run
python -m tools.cargo_run --retire-label old-test-v1 --retire-label old-release-v1
python -m tools.cargo_run --trim-cache
```

Retirement never selects labels by age or glob and never touches their former
checkout, compiler cache or external evidence. Original manifests and checksums
are durably recorded in `owned-builds/label-retirements/` before deletion; retired
executables themselves are not backed up. Partial failures retain progress receipts.
All selected labels are preflighted for hashes, unexpected content, links, shared
hardlinks and open files. Linux/macOS require working `lsof`; unsupported platforms
fail closed. Process visibility is limited to the invoking user; stop consumers
launched outside the shared build owner before retiring their labels. Never
select by age or glob, touch another task's work, or delete active binaries,
their required debugging/dependency files, source, assets or native evidence.
External legacy copies of Rust binaries need a checked retirement owner; do not
remove them with arbitrary `rm`. This review is manual: the runner has no
GitHub-aware saved-build retirement. Automatic retention trims compiler caches.

Legacy exported **Rust libtest** copies have an explicit, macOS-only retirement
mode. Review an exact JSON plan, preview it, then apply that same plan:

```sh
python -m tools.cargo_run --retire-export-plan /absolute/canonical/export-plan.json --dry-run
python -m tools.cargo_run --retire-export-plan /absolute/canonical/export-plan.json
```

The [export-plan contract](cargo_export_retirement.md) defines required fields.
The mode never discovers files by age, glob or GitHub state and never runs old
executables. It accepts only identified VERA Rust test harnesses in executable
Mach-O images; PE/native gamemd, apps, scripts, assets, ambiguous/stripped images,
links and shared hardlinks are rejected. Original ownership/results references
and a same-checkout retained libtest replacement must be pinned by SHA-256.
An explicit review must establish no active or required consumers. Missing debug
inputs, inspection errors or changed replacements block deletion. Every selection
preflights under the shared lock before any unlink. Original plan, identities,
provenance/results references, replacement manifest and progress are durably
recorded by the existing retirement owner in `owned-builds/label-retirements/`.
Only exact selected executable files are unlinked; directories, dependency files,
source, assets and native evidence remain. Old copies lacking pre-existing
ownership records or debug inputs remain blocked; do not manufacture metadata.

Each attempt writes `owned-builds/retention/<timestamp>-<id>.json`: selected and
removed files, allocated/logical bytes removed, observed free-space change, errors
and unmet targets, each cache profile's last use and the profiles whose working
sets it evicted, in eviction order, and the checkouts whose held lock alone kept
an otherwise reclaimable executable alive. Releasing one of those locks makes
that executable reclaimable, so a later pass stops trusting the receipt while
the lock is gone. A pass removes receipts older than seven days, and an applied
pass removes the inspection record of each executable that no longer exists.
Dry runs never remove files; their projected space is an estimate.
APFS clones/snapshots and unrelated volume activity can make observed reclamation
differ from file allocation; applying a plan rechecks real free space and tries
additional eligible cold entries when necessary. Plans are never reused for deletion.

`--resolve <BIN> --profile release|fast|debug --from-label <LABEL>` selects a
preserved executable from that label. It verifies the recorded artifact path,
host/profile classification and actual SHA-256; missing, ambiguous, malformed or
changed artifacts fail without falling back to a latest build. This uses the
same preserved manifest owner as `--label`, including existing schema-1 labels.
The original build source and toolchain metadata stay in the label's manifest.

For shell use, `--resolve <BIN> --profile release|fast|debug` prints only the absolute
verified path to stdout. Missing records/files or changed bytes produce a nonzero
exit and diagnostics on stderr. It never builds or falls back to another profile;
resolve mode accepts no Cargo arguments, label or build-wait option. For example:

```sh
asset_bin=$(python -m tools.cargo_run --resolve asset --profile release)
"$asset_bin" parse-check --all-mixes
```

Resolution checks recorded binary bytes, not whether they reflect current source.
Build after source changes; use a preserved label when exact build provenance is
needed. The Python API permits an omitted profile for the existing MCP preference.

The asset-browser MCP uses `cargo_run.resolve_binary` to discover emitted host
release/fast/debug executables from the per-checkout record in
`<git-common-dir>/owned-builds/latest/`. That record is updated atomically after
successful builds, and discovery verifies executable bytes. Cross-target and
other custom-profile builds (such as `shipping`) still support explicit
paths/labels; they are not auto-run by host tooling. Conventional target paths
are not a fallback.

### Architecture checks

`python -m tools.cargo_run -- test --locked -p vera20k-arch-guards --lib -- architecture_guards::`
scans the current checkout. On POSIX, the first build uses the usual build
lock. This package has no external dependencies. It can take the spare slot
with one Cargo worker even in a fresh checkout. If the primary build uses
another drive, the scanner can join on its own drive under the same retention
policy, with 256 MiB of headroom above the normal free-space reserve by default.
The pair must finish before the primary slot can be reused.

Repeat runs can use the same verified scanner without waiting for a
compiler slot. Only the executable is reused. Each run reads the current
source, checks for edits during the scan and registers with the benchmark
lock. A change to the scanner, build scripts, Cargo manifests, lockfile,
toolchain or executable sends the job back through Cargo. Custom Cargo
configuration and `VERA20K_SERIAL_CARGO=1` also use the ordinary route.

The scanner warns about files over 5,000 lines, changes in the total number
of functions accessing the whole simulation, and unused allowances for
whole-world access or raw INI reads. Unnecessary world access in a specific
function, new unreviewed raw INI reads, dependency violations and the
determinism, input safety and component ownership checks still fail tests.

## Measuring concurrent Cargo builds

`tools.bench_cargo` compares runners on the **same two dedicated, clean,
detached worktrees** of one source commit. Each worktree keeps its own
target throughout. Use two disposable checkouts because the harness edits
and restores a Rust source file in each. Leave both checkouts alone during
the run. Run the harness from the checkout containing the updated tools.

For example, with `TEST_TREE` and `GAME_TREE` set to the absolute paths of
two worktrees at `d588e6c6a7`, keep the output outside those worktrees.

```sh
python -m tools.cargo_run --trim-cache --dry-run --if-low-space
python -m tools.bench_cargo "$TEST_TREE" "$GAME_TREE" --runner "$TEST_TREE" --rounds 5 > before.jsonl
python -m tools.bench_cargo "$TEST_TREE" "$GAME_TREE" --rounds 5 > after.jsonl
```

The first invocation selects the runner from the baseline test tree. The
second uses the current tools. To check for changes in machine load, run
them again in reverse order with new output names. Each invocation excludes
its first solo test and game build (round zero) from the medians on stderr.
The JSON lines include those warm-ups, lock wait, Cargo and retention time,
and the packages Cargo reported compiling. Check for unrelated lock waits
or retention passes before interpreting the results.

Each round includes two solo edits and both orders of the pair. The second
edit starts when the first runner announces its Cargo command. Wall time
starts after writing the edit and ends when the runner exits, including
test execution or publishing the executable. Every edit has a unique tag.
The harness checks that the renamed pathfinding test passed among the five
history hash tests. After each native `--profile fast --bin vera20k` build it
uses `--resolve` and verifies the tag in the game's `--version` output outside
the timed interval. These are build latencies. Measure gameplay with
`tools.scale_bench`.

Use `--motion` to replace the pathfinding edit with a fresh marker in the
movement query. The harness runs the corresponding test by short name,
checks the marker and the passing case, and reports the compiled test count
as `registered`. For a slot handoff, use `--refill-tree "$THIRD_TREE"`
instead. This requires a third clean detached worktree at the same commit.
Each round starts a pathfinding test, then a playable build, then another
pathfinding test from the third tree. Check the game joined the first test
before interpreting the third test's wait. A third request still allows
at most two compilers at once.

On an Apple M4 Mac mini with 16 GB of RAM, Python 3.13.2 and Rust 1.98.1,
both trials used `d588e6c6a7` for the sources and baseline runner and
`09b947d84b` for the updated runner. The table gives median seconds from
baseline to updated. “Second” means an edit during the other build.

| Edit | First five rounds | Time saved | Three more rounds, reversed runner order |
| --- | ---: | ---: | ---: |
| Test second | 11.49 → 1.81 s | 84% | 12.73 → 1.67 s |
| Game second | 12.27 → 8.60 s | 30% | 11.77 → 9.19 s |
| Test first | 3.94 → 1.81 s | 54% | 4.47 → 2.47 s |
| Game first | 8.60 → 7.94 s | 8% | 10.80 → 7.50 s |
| Test solo | 5.20 → 2.29 s | 56% | 4.28 → 1.88 s |
| Game solo | 10.63 → 9.06 s | 15% | 11.40 → 8.00 s |

All 16 pairs shared the compile lock with the updated runner. In the first
five rounds median lock wait for a test arriving second fell from 7.1 s to
0.0 s and for a game from 1.6 s to 0.0 s, at 0.1 s reporting precision.
One game starting first in the repeat waited 20.6 s for an unrelated lock
owner before the pair started. That sample remains in the repeat. Machine
load varied and solo game builds retained the same worker count. These
figures cover warm edits on one host.

## Shell pitfalls

These fail quietly, so a broken run can read as a clean one.

- **Chain build steps with `&&`.** Some agent shells ignore `set -e`, so a step
  after a failed `cargo_run` still runs and the log can end in a false OK. Count
  one `Finished` line per compile before trusting a log.
- **Don't edit the checkout while `cargo_run` runs.** It compares the sources
  before and after; an edit anywhere in the checkout, even in another crate, ends
  the run with "Source changed during Cargo" (or "during the tests") and no
  results, although Cargo printed `Finished`.
- **zsh doesn't split unquoted variables.** In `cargo_run -- $args`, `$args` stays
  one word and `cargo_run` runs nothing; write `${=args}` or spell the arguments
  out. zsh also reads `$sha:r...` as a modifier, so `$sha:refs/heads/x` loses
  text; write `"${sha}:refs/heads/x"`.
- **`git grep -E '\bword\b'` matches nothing on macOS**, with no error. Use
  `git grep -w word` or `-P`, and before trusting an empty search, check that it
  finds a known use.
- **Not every file on `main` is rustfmt-clean.** Run
  `rustfmt --edition 2024 --check <file>` first; format only if the hunks are
  your own, otherwise re-apply your edit by hand.

## Python regression suite

```sh
python -m pip install -r tools/requirements-test.txt
python -m tools.run_tests --list
python -m tools.run_tests
```

Requires Python 3.12+ (including Windows junction detection). The runner finds
`test_*.py` recursively under `tools/` and authoritative `.agents/skills/`, including
folders without `__init__.py`; it excludes generated `.claude` mirrors and the
machine-local `ghidra-up` skill. It prints every module and its test count, fails
on import errors or empty test modules, and propagates test failures.

Before opening a PR for a Python tool or skill script, run the relevant test
modules with `python -m unittest <module> -v`. For Markdown-only skills, check
content, links, examples and skill sync as applicable. The `python-tools` workflow
runs the full suite and the skill-mirror check on Linux,
macOS and Windows when a maintainer dispatches it. No Cargo, game executable, GPU
or retail install is needed; Unicorn exercises synthetic x86 in the runner failure tests.
This protects native execution contracts; it does not reproduce retail goldens.

Two existing checks require private sealed evidence and are explicitly skipped
by default, even when a local `VERA.INI` happens to exist:

- Tactical environment preflight: the pinned archive and font from
  `tactical_certification/profiles/soviet-radar-online-v3.json`, a project `VERA.INI`,
  and that profile's Windows environment. Set `VERA20K_TEST_PROJECT_DIR` to the
  configured checkout (defaults to this checkout).
- Historical title differential: Windows plus `VERA20K_SHELL_GUARD`,
  `VERA20K_ORACLE_RUNS` and `VERA20K_SHELL_CAPTURE`, pointing to the original sealed
  title comparison evidence described in the shell-certification tests. Its
  expected mismatch counts describe that specific historical capture.

`python -m tools.run_tests --retail` opts into **both** checks; missing inputs fail
instead of silently passing or skipping. For just one, set `VERA20K_TEST_RETAIL=1`
and run its fully qualified unittest name. Platform-unavailable symlink creation
may also skip its rejection test with an explicit OS reason. The generated matrix
check now creates its own artifact, so it runs without a session-local target file.

### Shared worktree assets on macOS

From a trusted checkout, preview the static data an idle linked checkout could
share with the primary checkout on APFS. Add `--apply` only for a newly created
or confirmed idle, clean checkout.

```sh
python -m tools.share_worktree_assets /path/to/linked-checkout
```

The optional local `post-checkout` hook runs this once on worktree creation.
It checks both copies against the linked checkout's Git blob and keeps the
checkout's timestamps and permissions. Clones have separate inodes and edits
stay private. Linked, modified and already shared files are skipped. The sum
is logical bytes, measure real savings with free space on the volume.

### Optional macOS storage maintenance

On a busy development Mac, run from a trusted checkout using a persistent
Python 3.11+ installation. Supply the physical primary checkout, even when
installing from a linked worktree. The dry run is a single visit.

```sh
python -m tools.storage_maintenance /path/to/primary --dry-run
python -m tools.storage_hooks /path/to/primary
python -m tools.storage_hooks /path/to/primary --remove
```

Installation starts one low-priority worker. Local `post-checkout`,
`post-commit` and `post-merge` hooks restart it after logout or a crash.
Only the initial checkout shares static assets. Hooks run a fixed copy of the
tools under the common Git directory. Installation refuses existing hooks
and custom hooks paths. Removal checks the original hooks against their
recorded hashes even if the configured hooks directory has changed. It leaves
the new directory alone. A visit already underway can finish.

The worker checks the primary volume once per minute when idle. At 30 GB
free or more, it skips the eviction inventory. Below 30 GB it seeks another 6 GiB of
headroom from idle caches. It uses the build queue, existing ownership checks,
binary dependency inspection, fresh free-space readings and a ten-minute
cooldown between passes. It skips busy builds and tests. After three minutes
of continuous contention below 28 GB with a cold cache available, it can wait
its turn behind existing requests for up to 30 minutes. It reports when it is
queued and checks free space and the cooldown again on admission. The ordinary Cargo
admission threshold stays at 12 GiB.

Only registered caches in the primary target directory without a build
owner enter this sweep. Clearing a live profile requires at least an hour
of checkout inactivity and no profile files written in the past hour.
A verified removed checkout uses the runner's
ten-minute grace period when the parent directory is on the same volume. Open files in the
cache or checkout, including a running development server, protect the cache.
Live checkouts additionally require a recorded host profile use. The sweep
cannot select recent incremental sessions to reach its target. If nothing
qualifies, free space may remain below 30 GB. No user files, worktrees,
saved labels or external archives are managed by the worker.

Below 28 GB free, a closed checkout idle for ten minutes can also give
up old incremental variants. Focused test settings can give the same
crate several different hashes. Keep at least the two newest hashes
per crate and profile, ties included, and every session written in the
past hour. This pass needs at least 768 MiB of old compiler metadata to
justify a scan. It preserves current binaries, Cargo fingerprints,
compiled libraries and any session a saved executable references.
Revisiting an old feature combination can cost a fresh incremental
build of that crate after its source changes. The worker checks for
reopened files and new builds again after the scan.

Inspect `.git/vera20k-storage/status.json` for the latest check and
`.git/owned-builds/idle-sweep.json` for the most recent pass. A preview
writes `idle-preview.json` if it reaches inventory. These summaries replace
their predecessors and do not postpone normal Cargo retention.

When Homebrew's `/opt/homebrew/bin/afsctool` is available, a short reserve
also enables transparent APFS compression from 1 MiB, largest files first.
Finalized rustc dependency graphs and query caches qualify after ten
minutes. Below 20 GiB free, the normal admission floor plus one build
of headroom, graphs and query caches of at least 8 MiB qualify after two
minutes. Staging requires the admission floor plus 64 MiB and twice the
file's size. Debug workspace libraries and metadata with matching Cargo units
qualify after twenty minutes. So do private Mach-O object files listed in
a finalized session's work-products index when both are old enough. The
worker ignores unknown index formats and verifies the object type before
publishing. Other libraries require an hour, a matching Cargo library
fingerprint and, for `shipping`, a Cargo profile lock file. Cross builds
for `x86_64-pc-windows-gnu`, `aarch64-linux-android` and `wasm32-wasip1`
also qualify for compression of libraries and rustc metadata. They need a
valid Cargo cache tag, fingerprint directory and profile lock file at both
checks. Cross-target objects and executables are excluded. This does not
expand eviction eligibility. Only private, single-link files in registered,
unlocked caches qualify. Executables, linked files and shared clones are
skipped. The compressor receives a private
clone. The worker checks the memory-mapped contents against SHA-256, preserves
the exact modification time and rechecks the file and registration before
atomic replacement. A racing build wins. Compression and verification run
outside the build lock. Snapshot and publication require nonblocking checkout,
shared build and admission locks. An exclusive benchmark prevents new batches.
This does not change the compiler flags, require USB for building, or discard
an incremental graph. With at least two build tickets waiting, the worker can
start compression ahead of the next burst. It seeks the same 6 GiB of extra
space while making progress. Tickets never authorize eviction, and eviction
still requires less than 30 GB free. During long waits in the build queue, compaction
continues on unlocked checkouts using the same nonblocking locks. An
exclusive job still takes precedence. Worker counters show allocation
savings since startup.

For a one-time migration of older, dormant worktrees, preview a linked
checkout with `python -m tools.share_idle_sources /path/to/checkout` from
a trusted checkout. Add `--apply` to share matching tracked source and
documentation files. This command checks the Git blob and keeps each
file's content, mode and modification time. Its inode and change time
will change. It skips recently written files and refuses recent, dirty,
open, locked or built checkouts. Run only on a known inactive worktree.
The automatic hooks never run this command.

Use `--launcher-dependencies` on the same command for a separate, explicit
pass over installed launcher packages. It requires the same dormant checkout
checks, matching npm v3 lockfile integrity entries and equal file hashes.
It skips links, executable modes, nested installations, local generated caches
and files below 16 KiB. No npm command runs. The private APFS copies can
be edited or replaced independently.

### Verify a completed experiment archive

Keep a trusted index on the internal disk outside the checkout. The index
contains a README and one JSON manifest per archived directory. Compare that
index with the one on the mounted drive using physical absolute paths.

```sh
python -m tools.verify_storage_archive /path/to/local-index /Volumes/Archive/path/to/index
```

This optional read-only check streams every archived file. It checks the drive
UUID, both indexes, original shortcuts, directory contents, SHA-256 digests,
file modification times and modes. Internal links are compared as text, so a
matching link may still point to a missing file. The background worker never
runs a full archive read or moves new experiments. Only archive completed work
after reviewing the exact directories and their consumers.

To verify a restore, first copy one archived directory to a fresh local path
with `ditto`. Give the matching trusted JSON manifest and the restored directory
to the same tool. This second form works offline. Keep the archive and the
original shortcut until verification succeeds.

```sh
python -m tools.verify_storage_archive /path/to/local-index/study.json /path/to/restored-study
```
