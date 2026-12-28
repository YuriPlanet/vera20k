# WASM AI completion: upstream host/SDK interfaces (draft)

Status: draft, 2026-12-28. This document is the scope and acceptance record for the upstream VERA20K work that completes the WASM AI host/SDK interfaces needed by standard-player-style modules. It is a coordination document; this PR does not claim that the port or qualification is complete.

## Objective and repository boundary

Complete the minimal, legal upstream WASM AI host/SDK interfaces so independently built WASM modules can run as standard players through ordinary VERA20K mechanisms. The interfaces should be versioned and tested with their consumers.

**Repository boundary:**
- **YuriPlanet/vera20k (this PR):** upstream host-side interface completion and its tests/fixtures: legal seat-scoped observation/facts, StandardPlayer installation/seat/lifecycle/delegation, deterministic command identity (`order_at` with frame/ordinal) and its published SDK binding, admission versus actual execution-effect confirmation, and the legal independent test runner/harness hooks required by external modules. This PR intentionally does **not** contain AP-022 business/strategy migration code.
- **skylyn-vera20k:** SkyLyn's integration repository where the AP-022 migration is implemented and validated against the completed upstream interfaces; that repository owns AP-022 port code and its own branches/reviews.
- **wasm-sdk:** the cross-boundary SDK/ABI contract and bindings consumed by modules; any interface addition is tracked there with an exact version/commit and linked to this PR.

## Acceptance criteria

This draft can be considered ready for review only when all of the following are demonstrated with reproducible evidence:

1. **Ported AP-022 modules are fully usable.** The AP-022 scope is fully ported in skylyn-vera20k and its modules build as WASM (`wasm32-unknown-unknown`) and execute through the legal interfaces supplied here in a real legal session. In-scope behavior is not left as conditional/placeholder wiring; missing or unauthorized facts remain explicit and are never replaced with fabricated values, holders or receipts.
2. **No large-scale performance regression.** Compare the ported WASM modules against the agreed baseline under the same recorded rules, initial conditions, seed/fixture settings and permissions. Report runtime host/module cost (CPU per frame/tick, peak memory and relevant throughput where applicable) and demonstrate the absence of large regressions. State measurement scope, variance and remaining hot paths; compile success or code size alone is not acceptance.
3. **Legal, compatible host/SDK contract.** The interfaces needed by the port are implemented with clear semantics, ABI version and L0–L4 visibility/permission boundaries, and are tested. Existing compatible mods, maps, hosted bots and ordinary player behavior remain unchanged; no hidden enemy information or new unauthorized write channel is introduced, and existing legal writes remain the single gateway.
4. **Verification evidence.** Native and wasm32 builds/tests pass, the ported module actually loads and is exercised in a legal independent environment, and the non-scoring build smoke plus the performance comparison are recorded. Formal qualification, fairness and combat-benchmark gates remain separate and are not claimed by this draft.

## Current status and known gaps

The AP-022 migration (in skylyn-vera20k) is currently partial: all 18 Batch 1 files have some implementation, none are fully closed; native and wasm32 type checks pass, but no runnable WASM bot, non-scoring build smoke or performance benchmark has been established yet. Upstream interface gaps that this PR addresses include:

- StandardPlayer installation, seat claim, session/lifecycle and delegation authority that can be proven from the host.
- Guest-side deterministic `order_at` binding with frame/ordinal identity.
- Seat-scoped legal observation/fact pages for wallet/spent, production commitment and ready identities, repair commitments, power totals/blackout, effective rule-set/revision bindings, and the owned roster/catalog/orderability surface as needed by the port.
- Module-readable confirmation that separates admission from actual execution effects; existing asynchronous mailbox receipts and trusted diagnostic journals are not substitutes.
- A legal independent harness/frame runner for non-scoring verification; no formal qualification or combat benchmark is granted here.

## Workstreams and gates

- **Upstream interfaces (this PR):** implement and test the minimal host/SDK interface increments required by the port, starting with the smallest real legal end-to-end loop.
- **wasm-sdk:** publish and version the corresponding SDK/ABI contract; pin the exact commit consumed by the port.
- **skylyn-vera20k:** continue the AP-022 port in parallel and consume the versioned interfaces; keep its own migration ledger.
- **Verification:** local operators build wasm32 and native targets, run contract/load tests, and measure the ported module against the baseline; the maintainer decides any formal host invariant, fairness boundary, or qualification/combat-gate change.

This draft does not modify the formal host by itself, does not grant new authority, and does not replace upstream review or qualification.
