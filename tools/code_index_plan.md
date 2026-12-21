# Code Index & PR Blast-Radius Pipeline Plan

Status: **Implemented (Tier 1: P1–P3)** — `tools/code_index.py`, `tools/tests/test_code_index.py`, and advisory `pr-fast.yml` summary step are live; Tier 2 (ColGREP) remains deferred/optional.  
Baseline measured at commit `3e42e10ae1` (`2026-12-20`)

---

## 1. Problem & Constraints

VERA20k has grown to **2.53M+ lines of Rust** across **4,079 source files** (`src/`, `crates/`, `services/`, `android/`) organized into **54 workspace crates** (`Cargo.toml`), **35 canonical subsystems** (`tools/code_stats.py`), and **25 GitHub Actions workflows** (`.github/workflows/`, including the advisory sticky-comment workflow).

This plan addresses two coupled bottlenecks under strict budget constraints:

1. **Agent harness scanning cost**: Coding and review agents burn large token budgets and 15–30 exploratory `grep`/`read_file` turns locating symbol owners, `gamemd.exe` virtual-address ports, crate/layer boundaries, and downstream dependents across 4,079 files.
2. **PR review cost (human time + agent tokens)**: Assessing how far a pull request drifts from VERA20k canon — its structural blast radius, architectural invariants, and retail `gamemd.exe` parity anchors — currently happens manually or via expensive frontier-model exploration.

### Operating constraints

- **$0 additional infrastructure**: No paid vector databases, no GPU runners, no cloud object storage, and no new mandatory CI workflows on top of the existing 24.
- **Same pipeline locally and in GitHub Actions**: Contributors, local agent harnesses, `review-pr` / critic subagents, and `.github/workflows/pr-fast.yml` all run the same deterministic tool.
- **No binary index bloat in Git**: Persisted caches stay out of Git history (`.git/vera-index.sqlite` locally; rolling Release asset only if the optional semantic tier is enabled later).
- **Reuse existing repository owners**: Build directly on `tools/group_tests.py`, `tools/code_stats.py`, `tools/pr_fast_plan.py`, `src/architecture_guards/mod.rs` (`LAYER_RULES`), and `.agents/skills/review-pr/scripts/pr_guard.py` rather than duplicating taxonomies.

---

## 2. Verified Repository Baseline

Measured directly on this checkout (`3e42e10ae1`) with single-threaded Python 3 stdlib (zero external packages):

| Metric | Measured Value |
| --- | --- |
| Rust source files (`src/`, `crates/`, `services/`, `android/`) | **4,079 files** (**96.5 MB**) |
| Pure test files (`tools.code_stats.is_pure_test_path`) | **1,414 files** (**26.3 MB**, 27% of bytes) |
| Production-holding files (still contain inline `#[cfg(test)]`) | **2,665 files** (**70.3 MB**) |
| Workspace crates (`Cargo.toml`) | **54** (root `vera20k` + 53 workspace members) |
| Canonical subsystems (`tools/code_stats.py`) | **35** |
| Single-threaded raw read of all 4,079 files | **0.08s** (0.03s stat + 0.05s read) |
| Full cold scan (symbols + `use` + VAs + `sim-scale`) | **~9.2s** single-threaded stdlib Python |
| Extracted `pub` / `pub(...)` items | **45,641** |
| Extracted `use` import statements | **47,050** |
| Extracted `gamemd.exe` VA citations (`0x004xxxxx`–`0x008xxxxx`) | **37,538** |
| Extracted `sim-scale deviation` markers | **98** |
| SQLite FTS5 in stdlib `sqlite3` (macOS & Ubuntu 24.04 Python 3.12+) | **Available natively** |

**Key takeaway**: Pure stdlib Python scans the entire 2.53M LoC workspace cold in **~9.2 seconds** with zero compilation and zero dependencies. That fits directly inside the already-booted `plan` job of `.github/workflows/pr-fast.yml` (`ubuntu-24.04`, Python 3.12) at effectively **$0.00 extra CI cost**.

---

## 3. Architecture: Two-Tier Unified Pipeline

### Tier 1 (Required Spine — Build First): `tools/code_index.py`

A single stdlib-only Python module (Python ≥ 3.12) backed by a local incremental SQLite + FTS5 cache (`.git/vera-index.sqlite`, ignored by Git, keyed by file size/mtime with a per-file content SHA-1; cold build ~9.2s, incremental refresh <150ms, queries ~10–30ms). In CI, it runs cold in ~9.2s in memory with zero cache fragility and works identically on fork PRs.

#### 3.1 Indexed Graph & Canon Anchors

1. **Crate dependency DAG**: Parsed from root `Cargo.toml` and all 53 member manifests via `tomllib` — direct and transitive downstream crates for every workspace package.
2. **File ownership & taxonomy**: Reuses `tools.group_tests` (crate, module path, `#[path = "..."]` targets, test groups) and `tools.code_stats` (`subsystem_of`, `is_pure_test_path`, prod/test SLOC, `unsafe`, `unwrap`/`expect`, `clone`).
3. **Public API surface**: Every `pub` / `pub(crate)` / `pub(super)` item (`fn`, `struct`, `enum`, `trait`, `type`, `const`, `static`, `mod`) with normalized signature hash and line span — separating *private body edits* from *cross-crate API changes*.
4. **Module & symbol import edges**: Parsed `use` trees resolved to target crate/module/symbol so reverse-importers can be queried in O(1).
5. **Canon anchors**:
   - `gamemd.exe` virtual addresses (`0x004xxxxx`–`0x008xxxxx`) mapped bidirectionally (`va -> [(file, line, enclosing_item)]`).
   - `sim-scale deviation` markers (`file -> [lines]`).
   - Static `LAYER_RULES` reverse-dependency check mirroring `src/architecture_guards/mod.rs` (catches upward imports in the ~9.2s cold scan before `cargo` starts).
   - Protected, bridge/ABI, and frozen-save paths (`AGENTS.md`, `Cargo.toml`/`Cargo.lock`, `build.rs`, `.github/`, `src/architecture_guards/`, `android/`, `crates/wasm-ext/abi/`, `services/relay-protocol/`, `tools/save_compatibility/fixtures/`).
6. **FTS5 BM25 search table** (local cache): Tokenized identifier splits (`CamelCase` / `snake_case`), `pub` signatures, doc comments (`///`, `//!`), module paths, and `gamemd.exe` VAs — excluding pure test files by default (`--include-tests` opt-in).

#### 3.2 Agent Harness CLI (Goal 1 — Scanning 2.53M LoC Cheaply)

All commands support `--json` and compact Markdown (token-budgeted by default):

| Command | Purpose | Typical Cost |
| --- | --- | --- |
| `python -m tools.code_index map` | Full 54-crate & 35-subsystem topology (SLOC, deps, reverse-dep count, hotspots, test groups) in ~150 lines. | ~1.5k tokens once vs. 20+ grep turns |
| `python -m tools.code_index search "<query>" [--subsystem S] [--limit 15]` | SQLite FTS5 BM25 search over prod symbols, doc comments, module paths, and VAs. | ~20ms local, ~500 tokens |
| `python -m tools.code_index symbol <name>` | Exact definition locations, signatures, owning crate/subsystem, and importing files across all 54 crates. | ~15ms local |
| `python -m tools.code_index va <0x00...>` | Every file and item citing a `gamemd.exe` VA (catches duplicate ports / competing owners instantly). | ~10ms local |
| `python -m tools.code_index slice <crate\|subsystem\|path>` | Compact structural skeleton (files, `pub` API signatures, VAs, `sim-scale` sites, test groups) without bodies. | ~200 lines vs. 15k raw lines |
| `python -m tools.code_index impact <paths...>` | Direct + transitive downstream crates, reverse-importers, and affected test groups before editing. | ~30ms local |

#### 3.3 PR Blast-Radius & Canon-Drift Assessment (Goal 2 — Same Pipeline in CI)

```sh
# In GitHub Actions (.github/workflows/pr-fast.yml `plan` job):
python -m tools.code_index pr-assess --pr-merge-head --summary-out "$GITHUB_STEP_SUMMARY" --json-out pr-blast-radius.json

# Locally (contributors before opening a PR, or `review-pr` / critic subagents):
python -m tools.code_index pr-assess --base origin/main --head HEAD --packet
```

`pr-assess` diffs the structural index between `base` (`origin/main`) and `head` (only re-parsing changed files on top of the base graph) and evaluates three auditable dimensions:

1. **Structural Blast Radius**
   - Touched files, prod vs. test SLOC delta, touched crates and subsystems.
   - Public API churn: `pub` items added, removed, or signature-changed (distinguishes private body edits from cross-crate contract changes).
   - Direct reverse-importers and transitive downstream crates (weighted by whether `pub` items changed).
2. **Architectural & Ownership Canon Drift**
   - Pre-compile `LAYER_RULES` violations (`assets`, `util`, `rules`, `map`, `render`, `ui`, `sim`).
   - Touched or removed `sim-scale deviation` markers (98 sites; reverting one risks 20,000-unit frame regressions).
   - Protected, bridge/ABI, and frozen-save-fixture path touches.
   - Prod hygiene deltas: net `+unsafe`, `+unwrap`/`expect`, monolith file growth (>2,000 prod SLOC).
3. **Retail `gamemd.exe` Parity Canon Drift**
   - **Competing VA owner detector (zero-ML)**: flags when a PR adds or edits a `0x00xxxxxx` VA citation that already exists in another production file (automates step 4 of `.agents/skills/review-pr/SKILL.md`: *"must not add a second port, a wrapper or a competing owner"*).
   - Removed VA anchors or prod edits in `src/sim/` / `src/rules/` with 0 test or oracle changes.

#### 3.4 Transparent Blast-Radius Tiers (Advisory Only in Phase 1)

Every score is an explicit sum of auditable factors (no opaque heuristics) mapping to five tiers:

- **`Trivial`**: Docs/comments/tests only, or single leaf file with 0 `pub` changes and 0 canon flags.
- **`Low`**: Localized private-body edits in 1–2 crates, ≤ 2 downstream crates, 0 canon flags.
- **`Medium`**: Multi-subsystem edits, `pub` API changes with moderate fan-out, or minor hygiene/coverage warnings.
- **`High`**: Cross-crate `pub` API changes affecting core crates (`vera20k-rules`, `vera20k-sim-*`, `vera20k-core`), ABI/bridge/save-fixture touches, or competing VA / `sim-scale` flags.
- **`Critical`**: `LAYER_RULES` violation, protected-file + wide core churn, or high transitive fan-out combined with multiple canon-drift alerts.

Output includes a **Ranked Top-5 Review Targets** table (exact files, changed `pub` items, and VA claims to inspect first) so a human reviewer or critic agent starts at the highest-risk hunks immediately.

---

### Tier 2 (Optional Future Upgrade): Offloaded ColGREP Semantic Layer

ColGREP (`lightonai/next-plaid` / `LateOn-Code-edge` + PLAID 2-bit/4-bit multi-vector index) is **intentionally deferred from Phase 1**:

- Tier 1 + SQLite FTS5 covers structural blast radius, exact canon invariants, competing `gamemd.exe` VA ports, and ~90% of agent search needs at **$0 infra and 0 extra CI workflows**.
- ColGREP adds unique value only for **renamed / copy-pasted semantic duplicates** (where no symbol name or `gamemd.exe` VA matches) and fuzzy concept queries across undocumented code.

If later justified, Tier 2 plugs into the exact same CLI and `pr-assess` report with **$0 server cost** via compute offload:

1. **Scope with `.colgrepignore`**: Exclude the 1,414 pure test files (26.3 MB), `tools/*_oracle*` JSON fixtures, and non-`en` doc mirrors under `docs/` so only production Rust + `docs/en/` are embedded.
2. **One-time cold seed offloaded locally**: Encode the initial ~70 MB of production Rust once on a maintainer's Apple Silicon Mac (CoreML/Accelerate) or local GPU and upload the compressed index tarball to a **rolling GitHub Release tag** (`colgrep-index-main`, free up to 2 GB/asset on public repos, never committed to Git, immune to the 10 GB Actions cache cap).
3. **Incremental `main` updates on free GitHub CPU**: A `main`-only workflow downloads the rolling asset, runs incremental `colgrep init` over only files changed since the last update (seconds on free `ubuntu-24.04` CPU), and replaces the asset.
4. **Query-only on PRs**: `pr-assess --semantic-index <dir>` restores the `main` index read-only, encodes only the PR's added/modified functions (~1–2s on CPU), and appends a **Semantic Drift & Competing-Owner** section to the same report — gracefully skipped when no index artifact is present.

---

## 4. Compute & Review-Cost Offload Model

| Bottleneck | Where Compute Runs | Effect on Cost |
| --- | --- | --- |
| Exploratory repo scanning & PR impact discovery | Free public-repo GitHub Actions `ubuntu-24.04` (`pr-fast.yml` `plan` job, ~9.2s) + local SQLite FTS5 (<150ms) | Offloads paid frontier LLM input tokens onto **$0 deterministic CPU** |
| Pre-PR hygiene, layer & duplicate-VA checks | Contributor's local machine (`python -m tools.code_index pr-assess`) | Shifts mechanical fixes left before maintainer review begins |
| PR review triage | Risk-tiered routing using `pr-assess` tier + `--packet` (~1–2 KB briefing) | `Trivial`/`Low` PRs → fast human skim or cheap/local model; `Medium`+ / canon-flagged PRs → frontier critic + maintainer focus with ~80% fewer exploratory tokens |
| Optional semantic embeddings (Tier 2) | One-time local seed + incremental free GitHub `ubuntu-24.04` updates on `main` + rolling Release asset | **$0 cloud/server hosting**; zero cold indexing on PRs |

---

## 5. Phased Rollout, Measured Performance & Known v1 Limits

| Phase | Status | Deliverables & Notes |
| --- | --- | --- |
| **P1: Core Indexer & Local Agent CLI** | **Done** | `tools/code_index.py` with workspace crate DAG, `tools.group_tests` (`file_owner`) + `tools.code_stats` integration, incremental SQLite + FTS5 cache (`<git-dir>/vera-index.sqlite`), and `map` / `search` / `symbol` / `va` / `slice` / `impact` commands. Cold single-threaded full scan measures **~11s** on Rust diffs (and **<0.1s** on non-Rust diffs by skipping Rust indexing). |
| **P2: PR Blast-Radius & Canon-Drift Engine** | **Done** | `pr-assess` and `pr-packet` subcommands (merge-base vs. head structural diff, production-only `pub` API churn, transitive crate fan-out, live `LAYER_RULES`, `sim-scale deviation`, competing VA owners, protected/ABI/save-fixture paths, hygiene deltas, ranked Top-5 review targets). Verified on real PR `#6662` (`3e42e10ae1`), `test/blast-radius-good`, `test/blast-radius-bad`, and synthetic git-diff fixtures in `tools/tests/test_code_index.py`. |
| **P3: CI Integration & Sticky PR Comment** | **Done** | Advisory step in the existing `plan` job of `.github/workflows/pr-fast.yml` (`fetch-depth: 2`, `permissions: contents: read`, writes `$GITHUB_STEP_SUMMARY`, uploads `blast-radius-report` artifact) paired with fork-safe `.github/workflows/pr-blast-radius-comment.yml` (`workflow_run`, no PR code checkout, validates positive integer PR number + `state == "open"` + `pr.head.sha == head_sha`, renders the sticky comment from validated/sanitized `blast-radius.json`). |
| **P4: Optional Tier 2 (ColGREP Offload)** | Deferred | Only if P1–P3 leaves measurable blind spots in renamed/copy-pasted duplicate detection: `.colgrepignore`, rolling-release `colgrep-index.yml`, `fetch-semantic-index` helper, and `--semantic-index` flag in `pr-assess`. |

### Trust Boundary & Known v1 Limitations

- **Advisory trust boundary (fork PRs):** `pr-blast-radius-comment.yml` never checks out or executes PR code inside `workflow_run`, so privileged `pull-requests: write` tokens stay isolated, and renders the sticky comment from schema-validated, sanitized `blast-radius.json` rather than echoing raw PR-generated Markdown. However, `blast-radius.json` is still produced by `pr-fast.yml` running on the PR branch, so a PR that edits `tools/code_index.py` can still emit a misleading advisory score. Treat the sticky comment strictly as a triage aid, never as a security clearance or merge gate.
- **Move/refactor noise:** `head_from_git` overlays changed files' VAs so VA moves across edited files do not self-collide, while cross-file `LAYER_RULES` refactors are still checked per file.
- **Non-Rust blind spots:** `pr-assess` flags protected non-Rust paths (e.g. `.github/workflows/*.yml`, `AGENTS.md`, `Cargo.toml`) without scanning Rust files (<0.1s), and does not compute SLOC or fan-out deltas for Python, YAML, docs, or configs.
- **Follow-ups:** Optionally add queue-level PR labels (`blast:<tier>`, `canon-drift`) in `pr-blast-radius-comment.yml` and surface `tools.group_tests` test groups in `map`/`slice`/`impact`.
