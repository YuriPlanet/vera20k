# VERA20k — Project contract

**Outside contributors and their agents:** follow the README's
[Contributing](README.md#contributing) section and your issue, and skip the rest of this file.
Keep each PR small: one fix, one to three regression tests that fail without it, the
native function address cited next to the code, no native-execution corpora, and a PR
description of about 15 lines. Leave code marked as a sim-scale deviation as it is: it
differs from gamemd on purpose, so VERA can run 20,000 units. If it plays visibly wrong,
open an issue. Don't put game code behind a build feature: Ares code checks the game's
switch, `rules.ares()`. The rest is the contract for the maintainer's own agents:
its build runner, retail-data checks, critic reviews, checkpoints and native comparisons
don't apply to you. Where the two differ, the README wins.

VERA20k is a cross-platform Rust reimplementation of the Command & Conquer:
Yuri's Revenge engine (`gamemd.exe`), using original retail rules and assets.
It must build and run on Linux, macOS and Windows, and its browser preview must keep
compiling; keep architecture and dependencies compatible.

What it is for, in the order that decides when two of these pull apart:

1. **It works.** No crash, no desync, and a match that starts. A fault players hit in
   a released build comes before other work.
2. **It plays like the original.** With nothing turned on, a player sees and gets what
   `gamemd.exe` gives: native code and retail data establish what to reproduce, through
   a Rust-native architecture.
3. **It runs big battles.** **20,000 units and 30 players**, also on older PCs. Where a
   player cannot notice the difference, speed wins over gamemd's execution order.
4. **It adds to the original.** Ares and Phobos features, and new ones only VERA has,
   are wanted: extensions switch on from a mod's or map's data, VERA's own features
   from INI files or the Options screen. The original stays the default.
5. **Playing online is easy.** A match starts from inside the game, and an older
   version is told plainly when it can no longer join.

## Intent and autonomy

Complete authorized work without routine approval; the user's specific instructions
override these defaults. Ask only for missing authority or consequential preferences
you cannot discover. Authority to implement includes the design choices; research or
review alone authorizes no implementation. Keep scope changes, exclusions and stop
instructions across continuations. Be brief, plain and result-first.

## Exactness and evidence

Native evidence is the instructions you read, with their active callers and retail
data: cite the native function name and address next to the Rust; that is enough for
control flow, ordering, gameplay rules, timers and plain arithmetic. Ghidra annotations
are often wrong: leads, not proof ([Ghidra reference](docs/ghidra-workflow.md)).
Confirm active-YR reachability; an unreachable claim needs a breakpoint or flag-to-leaf
trace. Never invent offsets, identities or behavior. Comments are claims: when behavior
changes, search for the address and fix every comment that states the old behavior.
Avoid unqualified “VERIFIED”/“complete”.

Differences a player cannot see, such as 1–2 px offsets or small color deltas, get a
one-line residual, not investigation; when a visual detail matters, port the drawing
code instead of fitting captures.

Tests are regression tests: per fix, one to three focused tests through production code
that fail without the fix. See each fail, by writing it first or running it once with
the fix reverted, and say so in the PR. Use boundary cases, not sweeps or tests that
mirror the implementation: a 20-line fix gets tens of test lines, not hundreds.

Execute native code ([Unicorn](tools/native_oracle.md) or capture) only for a shared
numeric kernel, RNG draws, arithmetic with a known trap (x87 precision, rounding,
overflow, signed division or shifts) that retail data reaches, or behavior a playtest
or bug report shows differing. Goldens come from that execution, a capture or retail
bytes, never hand calculations or prior Rust. Commit at most about 20 cases holding
only the inputs and outputs a Rust test asserts, under 100 KB per file; keep a harness
only while a Rust test consumes its output, with a sidecar recording the command.

Every gamemd.exe build is the same game: code, tests and comments cite no hash of it,
and sidecars pin none of it or of repository sources. Commit no receipts, run logs,
capture screenshots, critic reviews or disassembly packets. A PR description says what
changed, why (native address) and how it was tested, in about 15 lines, no templates.

## Retail data

gamemd behavior is native code plus the INI keys it reads; port both. For each key,
port the native read: file and layer, section, exact-case key, default, parser, clamps,
read order and any post-read pass. Defaults come from the constructor or the reader's
default argument, never from retail values. Take type names and tuning values from the
keys gamemd reads; hard-code a name only where gamemd holds the literal. Parse with the
native readers in `src/rules/ini_value.rs`, not `str::parse`.

Check retail values in every layer ([retail INI reference](src/rules/mod.rs); gamemd
never reads the RA2 base INIs in `ini/`) with `asset ini-get`
([INI lookup](tools/ini_lookup.md)), not grep, before choosing constants, priorities
or fixtures. A branch gated on a key retail rules leave unset is dormant, not
unreachable. When INI values decide an outcome, test through the production reader on
retail INIs.

## Stability, extensions and online play

Outside data never stops the game: clamp or refuse values from INI files, maps, saves
and the network, never `unwrap`, `expect` or index on them, and carry on wherever
gamemd would. When something fails for a player, say in the game what happened and
what they can do, not only in the log.

Game behavior switches on at run time, never behind `cfg(feature = "...")`, `cfg!` or a
build constant; only platform and tool features (`wasm`, `dev-overlays`,
`test-support`) are build features. An engine extension (Ares, Phobos, NPatch, Kratos,
VeraX) is in every build and switches on from the game's data (its keys, or a mod that
ships it); its code reads its keys or its switch (`RuleSet::ares`, `phobos`, `npatch`,
`kratos`). Code still behind the `phobos` or `verax` feature may stay; VeraX's first
run-time code adds its switch. Document a VERA feature's INI keys under `docs/`. A bug
gamemd has stays unless the maintainer asks for an opt-in fix (NPatch's NPExt fix
chains). A change in or beside a [capability](docs/capabilities.md) compiles with it
on and off.

An extension behavior is a hook into gamemd: cite the hook address, the stock
instructions it replaces and where it resumes, with the extension's source. Stock code
the hook skips does not run; code it resumes into still does. Read its keys with the
extension's own reader rules and defaults. Extensions mix: none assumes another is
absent or re-owns its state ([rule](docs/npatch.md#cross-extension-compatibility)).

A change to what game, relay and lobby exchange keeps [Networking](docs/Networking.md)
current and says in its PR what a released game, a mixed room and a rollback do with
it: the older side is refused with a message or the feature stays off, and nothing
hangs or crashes.

Multiplayer rules: whatever a player's game can set that changes what a match plays (a
file, an Options switch such as `PersonalRules`, an Ares or mod setting, a resource
selection) enters, in the same PR, the rules digest
(`ProcessAssets::multiplayer_rules_digest`) and the [rules parts](docs/spawn.md#rules-parts)
named for players, left out while off; its PR says what the launcher's
`src/lib/rulesDiff.ts` must add. A VERA.INI key whose value changes the digest (a
launch setting such as `Ares` or `Kratos`, or a switch the player's own network match
plays) also enters `rules_parts::agreed_ini`, with the value as VERA.INI writes it.

## Architecture and delivery

Prefer data-oriented design for simulation hot loops: match gamemd's results, not its
execution strategy, and batch, vectorize or parallelize freely. Update order may differ
from gamemd's when it stays deterministic and changes nothing a player notices; within
one object's update, only for a hot spot a profile shows. Record each order change in
its PR and next to its code as a sim-scale deviation. Keep them: moving one back toward
native needs the maintainer's agreement.

The live object pass is being restructured into systems, one at a time: each kind of
work decides for all units at once from the world as its phase began, then applies in
order what touches shared things. Per-frame unit state lives in arrays its system owns.

Preserve state authority, lifecycle, tick phase order, timers, same-tick effects,
persistence and numeric semantics; storage order and active-object order differ. The
simulation is deterministic across platforms and CPUs for identical state, inputs and
RNG, and presentation never affects it. Use `SimFixed` for simulation math, documenting
differences from native precision and checking range and overflow; emulate x87 only
when gameplay demonstrably needs it, and document floating-point use where native
behavior requires it.

`sim/` never depends on `render/`, `ui/`, `audio/` or `net/`. The engine (`util`,
`assets`, `rules`, `map`, `sim`, `net`, the headless and skirmish roots) is the
`vera20k-core` crate and the client (`app`, `render`, `ui`, `audio`, `asset_tools`) is
`vera20k`. Core's test-only code also compiles under its `test-support` feature; only
test modules and their hooks stay `#[cfg(test)]`. Name coordinate frames and units.

Simulation state and shared decisions have one owner. Before adding state or decision
logic, find its existing writers and name the owner in the PR. Keep that state private
to its owner and change it through the owner; extend or fix the owner instead of adding
competing state, duplicated decisions or wider visibility. Derived caches and indexes
need an explicit source of truth, invalidation and consistency check. A function takes
the owners it uses, not the whole `Simulation` or `AppState`, and takes one for writing
only where it writes. Simulation state holds nothing only this player's game knows
(selection, the local house, discovery). A unit's update that changes what it does not
own says so as data for that owner to carry out; no statics, thread-locals or interior
mutability carry simulation state, and hot loops allocate nothing per unit per frame.

Write Rust, not C++ or Java in Rust syntax. When the borrow checker refuses code, fix
who borrows what (split the borrow, pass a reference or an index, end a borrow sooner,
reorder the writes) before reaching for `.clone()`, `Rc`, `RefCell`, `Arc` or a lock;
clone only where an owned copy is the intent, and split parallel work by owner. Owners
offer operations, not a `get_`/`set_` pair per field. Model gamemd's class tree with
enums and data, not trait hierarchies, and loop with iterators unless the index is the
data.

Before porting a native function, search the code for its address (e.g. `703850`) and
name: each native function has one Rust port, and new callers call it. When an existing
owner is wrong for your chain, correct it for every caller, with evidence for each
affected path, or use it as it is and record the residual. A copy, re-inlined body,
caller-specific wrapper or competing owner is a defect to remove before merge.

One owner completes one player-visible gameplay chain at a time, from native evidence
through implementation, production integration and review, bounded to one common unit,
weapon or screen path; research may run ahead, but implementation and refactoring stay
on the chain. One chain is one PR: don't split it or open one per gap, and don't stack
unmerged implementation branches. Trace the state, call chains and native dependencies
the chain needs across classes and subsystems (trigger, prerequisites, admission,
effects, consumers, cleanup), and fix wrong or missing prerequisites, ownership and
duplication through their owners in the same change, finishing migrations and removing
superseded code; leave a residual only for a large separate mechanism, and tell the
user. Unrelated findings become follow-ups, and `refactor` issues (`tooling` for tools,
tests, CI or workflow) are for work outside the chain or too large for it: search for
an open match first, describe location and impact, not a fix, and close or correct an
issue in the PR that changes it.

Residuals name trigger, effect, frequency and downstream risk. Record the RNG draws,
timer writes and detach calls the chain passes in its residuals or ledger row, even
when not ported. Behavior invented where a native body exists is a recorded residual
with a reason, never a silent default. Missing or unproven required behavior keeps an
exhaustive task open; a residual does not close it.

Changes to gameplay behavior or online play get one read-only critic before their PR
([critic rules](.agents/skills/_shared/review.md)). Keep a concise
[checkpoint](.agents/skills/_shared/handoff.md) for sustained work.

## Git and validation

Check actual Git, worktree and process state before mutating, and verify current source
before trusting past conclusions. Never alter another task's files, refs or processes;
find the cause of a failure in a file you didn't touch.

Start `feature/<topic>` from fetched `origin/main` in a checkout of its own and commit
validated increments; never commit or push to `main`. Publishing needs user or goal
authority; PRs target `main`. Remove a worktree or branch only once its work is merged
or saved, with `git worktree remove` and `git branch -d`, never forced. Before merging
someone else's work, follow the
[attribution rule](.agents/skills/review-pr/SKILL.md#contributor-attribution) and
verify the resulting commit.

After each fetch, fast-forward the main checkout (`merge --ff-only origin/main`) when it
is on `main` with no tracked changes and no Cargo run from it: sessions load this
contract from it. Its `ini/`, config and `LOCAL.md` are machine-local.

Tests, builds and runs cost time: spend only what the change needs. Before a run (test,
build, capture, replay), ask which result would change your next step, and skip it if
none would; when reading the code settles the question, say so and offer to close the
task. Batch edits into one compile, run the narrowest command that answers your
question, don't repeat a check on unchanged code, and add no tests, harnesses or runs
to complete a set. Run a benchmark (sim-bench, `tools.scale_bench`), a timing run or a
profiler only when the user asks for one: find performance waste by reading the code,
starting where existing profiles point, and fix it. Start the Release workflow (a dev
build or release) or another CI workflow only when asked.

In a goal, "native comparison" means reading gamemd's instructions against the Rust,
with native execution only where this contract calls for it, and "production
validation" means the changed path ran once in the game or a headless map. Never run
gamemd as a whole game under Wine. A check counts only if it ran: the test filter
matched tests, no retail test printed `SKIPPED`, each build printed `Finished`, and an
empty search counts only after the same search finds a known use.

Run Cargo through `python -m tools.cargo_run -- <cargo arguments>` from the checkout:
it waits for and serializes other builds, so never look for, compete with or kill one.
Each compile blocks every other session's Cargo, so run builds, test runs, benchmarks
and retail-asset scans one at a time. Use `--profile fast` for captures and
play-tests, `--release` for timing, and the
[Cargo ownership procedure](tools/README.md#cargo-ownership-and-labeled-builds) for
labels. A long battle on a `test-support` build grows test-only recorders until the OS
kills it. Run `python -m tools.prepare_checkout` in a new worktree or clone, and
`rustfmt --edition 2024` only the leaf files you edited, never a `mod.rs`.

Each compile leaves a multi-gigabyte Rust cache, so worktrees can fill the disk:
check `python -m tools.cargo_run --trim-cache --dry-run` before a large build, keep
`CARGO_TARGET_DIR` unset or shared, and rely on the runner's free-space retention
([cache budgets](tools/README.md#cargo-ownership-and-labeled-builds)).

- Working Rust: focused tests named by the module's crate and its path from the crate
  root, which builds one [test group](tools/README.md#test-groups):
  `python -m tools.cargo_run -- test -p vera20k-core --lib sim::combat::`.
- PR readiness: after any critic fixes, focused tests for the touched modules and their
  direct consumers, with retail `ini/`, `RA2_DIR`, `VERA20K_REQUIRE_RETAIL_INI=1` and
  `VERA20K_REQUIRE_RETAIL_ASSETS=1`. `#[ignore = "slow; …"]` tests only when the change
  touches what they cover; baseline runs and the full suite only when asked.
- Production code touching anything behind `test-support` (which tests switch on) or
  `#[cfg(test)]` also needs `python -m tools.cargo_run -- check -p vera20k --lib --bins`,
  and a file with a browser switch (`feature = "wasm"`, `target_arch = "wasm32"`) the
  [wasm check](docs/wasm.md#checks). Otherwise skip `cargo check` when a planned test
  answers the same question.
- Asset binding, loader or rules-closure changes: a `--profile fast` retail map load
  before merge.
- Python tools and skill scripts: `python -m tools.run_tests` once on the final
  candidate (with `tools/requirements-test.txt`); it passes on `main`.
- Docs and Markdown-only skills: check content, links and skill sync; no Cargo or full
  Python suite. Clippy runs monthly on `main`, not per PR.

Don't poll: each check re-reads the whole session context, so wait through one
blocking call or the host's completion notice. When merging is authorized, merge the
validated PR with `gh pr merge <number> --merge` (no `--auto`: `main` requires no
checks) and confirm it merged before publishing the next.

## Knowledge and guidance

Keep current contracts, rationale and reproducible native evidence close to their code
or tools, updating the current owner instead of chaining superseded reports. CPU-only
tests do not show what the GPU draws: when the picture is the question, look at a
capture or GPU readback. A successful parse or plausible render is not proof.

Tools follow the one-owner rule too: extend an existing tool in `tools/` or `src/bin/`
instead of writing a copy. Tools and fixtures another session would need go in the
repo; one-off scripts and run artifacts stay in scratch. Edit skills in
`.agents/skills/`, then run `python tools/skill_sync.py --write` and `--check`.
