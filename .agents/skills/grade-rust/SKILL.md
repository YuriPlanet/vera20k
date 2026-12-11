---
name: grade-rust
description: "Audit and grade VERA20k's Rust subsystems for idiomatic practices, architecture, safety, and technical debt, updating docs/stats/rust-grades.json and rebuilding the Engine Stats & Rust Health page and README badges."
---

# Grade Rust Code Health & Technical Debt

Maintain VERA20k's hash-pinned AI Rust engineering scorecard (`docs/stats/rust-grades.json`)
and rebuild the static Engine Stats & Rust Health site (`docs/stats/`).

Deterministic source metrics (SLOC, test SLOC, `unsafe` blocks, production `.unwrap()`/`.expect()`
density, large-file hotspots, and `architecture_guards` ratchets) come from `tools/code_stats.py`.
AI auditors evaluate actual Rust source files per subsystem and cache scores by the subsystem's
Git tree SHA-256 (`tree_hash`) so untouched subsystems never drift randomly.

## Workflow

1. Resolve the checkout root with `git rev-parse --show-toplevel` and run commands from it.
2. Refresh deterministic daily Git metrics (fast batch scan, zero LLM calls):

   ```sh
   python -m tools.code_stats backfill-daily --days 150
   ```

3. Inspect which subsystems are ungraded or drifted since their last `tree_hash`:

   ```sh
   python -m tools.code_stats drift
   ```

   If `needs_grading_count` is `0` (and no historical checkpoints are requested), skip directly
   to step 6 (`python -m tools.code_stats build`).

4. For every drifted or ungraded subsystem returned by `drift`:
   - Read the subsystem's largest hotspot files (listed in `hotspots`) plus 2–4 representative
     module/entry/test files in that directory so the evaluation reflects both hotspots and
     typical code.
   - Ground judgments in the scanner's deterministic facts (`prod_sloc`, `test_sloc`,
     `unwrap_per_1k`, `clone_per_1k`, `unsafe_blocks`, `large_files_1500`) alongside direct code
     inspection. Fan out parallel read-only subagents when grading multiple subsystems.
   - Score all 5 pillars (`0`–`100` integers) and `tech_debt_pct` (`0`–`100`) using the anchored
     rubric below, and list 1–3 concrete, file-specific refactoring targets (`debt_items`).

5. Record the validated JSON into `docs/stats/rust-grades.json`:

   ```sh
   python -m tools.code_stats record --input <grades.json>
   ```

   Input JSON shape:

   ```json
   {
     "subsystems": {
       "sim/combat": {
         "tree_hash": "<exact tree_hash from drift output>",
         "graded_commit": "<10-char commit>",
         "pillars": {
           "idiomatic_rust": 85,
           "ownership_modularity": 80,
           "safety_resilience": 90,
           "engine_craft": 88,
           "test_confidence": 86
         },
         "tech_debt_pct": 15,
         "summary": "1-2 sentence architectural assessment.",
         "strengths": ["Short concrete strength"],
         "debt_items": [
           {
             "file": "src/sim/combat/example.rs",
             "issue": "Concrete refactoring opportunity and why it matters.",
             "impact": "high"
           }
         ]
       }
     }
   }
   ```

6. Rebuild `docs/stats/index.html`, `docs/stats/stats-data.json`, and `docs/stats/badges/*.svg`:

   ```sh
   python -m tools.code_stats build
   ```

## Historical Checkpoint Backfill (Optional)

To populate or densify the 150-day AI Rust Health & Technical Debt trend line:

```sh
python -m tools.code_stats checkpoints --days 150 --step-days 10 --missing-only --with-packs
```

For each missing checkpoint commit, inspect its `pack` metrics and representative source files at
that revision (`git show <commit>:<path>`), score the 5 pillars and `tech_debt_pct` on the exact
same rubric, include a concise 1-sentence `note` naming what drove code health or debt at that
milestone, and pass `"history_checkpoints": [...]` to `python -m tools.code_stats record`.

## Anchored 5-Pillar Rubric (0–100)

Calibrate honestly across the full scale so refactoring improvements visibly move scores:

- **92–100 (A-/A):** Exemplary Rust—cohesive modules, strong domain types, single-owner data flow,
  graceful error handling, thorough edge-case tests, minimal debt (`<= 8%` tech debt).
- **83–91 (B/B+):** Solid production engine code with localized rough edges or a few large
  orchestrator files (`9%–17%` tech debt).
- **73–82 (C/C+/B-):** Works reliably, but carries noticeable technical debt—2,000–4,500 line
  multi-responsibility files, world/app-state borrow knots, repeated boilerplate, or elevated
  `.unwrap()`/`.clone()` churn (`18%–28%` tech debt).
- **60–72 (D/C-):** Heavy structural debt—god-files, fragile panics on external inputs, leaky
  mutable state, or sparse tests (`29%–42%` tech debt).
- **< 60 (F):** Severe safety, determinism, or architectural breakdown (`> 42%` tech debt).

### Pillar Definitions & Weights

1. **`idiomatic_rust` (20%) — Idiomatic Rust & Type Design**
   - Strong newtypes, enums, and slices/iterators vs. primitive integer/boolean parameter soup,
     stringly-typed dispatch, or gratuitous `.clone()` churn.
2. **`ownership_modularity` (25%) — Ownership & Modularity**
   - Single-owner state, narrow borrows, small single-purpose files, and clean crate boundaries vs.
     3,000+ line multi-concern files, whole-world `&mut Simulation` / `&mut AppState` coupling, or
     borrow-escape interior mutability cells.
3. **`safety_resilience` (20%) — Safety & Error Handling**
   - Graceful `Result`/`Option` handling on untrusted external data (INI rules, maps, saves,
     network packets, Wasm guests); zero or tightly encapsulated, documented `unsafe`; avoiding
     production `.unwrap()`/`.expect()` outside proven internal invariants.
4. **`engine_craft` (20%) — Engine Craft & Determinism**
   - Deterministic data-oriented phases, deferred commits, and clean `gamemd.exe` rule fidelity.
   - **VERA20k rule:** Never penalize intentional retail parity tables, explicit fixed-point/x87 or
     bitmask logic, or documented `gamemd.exe` address parity—judge whether that parity is
     expressed cleanly vs. tangled copy-paste patches.
5. **`test_confidence` (15%) — Test & Oracle Confidence**
   - Depth and signal of unit tests, headless scenario tests, determinism checks, and native-oracle
     verifications relative to the subsystem's complexity.
