# WASM AI completion: AP-022 port and legal host/SDK interfaces (draft)

Status: draft, 2026-12-28. This document is the coordination and acceptance record for the follow-up work that completes the WASM AI path for AP-022-era modules. This initial commit adds this document only; it does not claim that the port is complete, runnable or qualified.

## Objective

Complete the WASM AI implementation so the AP-022-era modules are ported to independently buildable WASM modules and can be used through ordinary, legal VERA20K host/SDK interfaces. Host/SDK interface work and the port are expected to proceed in parallel, with each interface change versioned and tested together with its consumer.

## Acceptance criteria

This draft can be considered ready for review only when all of the following are demonstrated with reproducible evidence:

1. **Ported modules are fully usable.** Every module in the agreed AP-022 scope builds as a WASM module (`wasm32-unknown-unknown`) and executes through legal VERA20K interfaces in a real legal session. Ported behavior is not left as conditional/placeholder wiring where the required interface is in scope; missing or unauthorized facts remain explicit and are never replaced with fabricated values, holders or receipts.
2. **No large-scale performance regression.** Compare the ported WASM modules against the agreed baseline under the same recorded rules, initial conditions, seed/fixture settings and permissions. Report native-versus-module host cost (CPU per frame/tick, peak memory and relevant throughput where applicable) and demonstrate the absence of large regressions. State measurement scope, variance and remaining hot paths; do not substitute compile success or code size for runtime measurements.
3. **Legal host/SDK contract.** The minimal interfaces needed by the port are specified and implemented: StandardPlayer installation, seat claim, session/lifecycle and delegation authority; deterministic command identity (`order_at` with frame/ordinal) and its Guest binding; legal observation/fact access for the required seat-scoped facts; and module-readable confirmation of admission versus actual execution effects. Existing compatible mods, maps, hosted bots and ordinary player behavior must remain unchanged; no hidden enemy information or new unauthorized write channel is introduced.
4. **Verification evidence.** Native and wasm32 builds/tests pass, the module actually loads and is exercised in a legal independent environment, and a non-scoring build/production smoke run plus the performance comparison are recorded. A successful `cargo check` alone is not acceptance. Formal qualification, fairness and combat-benchmark gates remain separate and are not claimed by this draft.

## Current status and known gaps

The current AP-022 migration is a partial port (18 of 18 files have an implementation, 0 of 18 are fully closed): both native and wasm32 type checks pass, but no runnable WASM bot or five-minute build smoke has been established. The main gaps are:

- Host/SDK: Guest-side deterministic `order_at` binding, StandardPlayer installation and delegation lifecycle, and read-only module-readable receipt/attempt interfaces for actual effects.
- Facts: complete seat-scoped sources for wallet/spent, production commitment and queue identities, repair commitments, power totals/blackout, effective rule-set/revision bindings, and the complete owned roster/catalog/orderability surface.
- Port: remaining native business branches in AP-022 (composition, build, expand, census, scheduling and related paths) still need completion and real wiring.
- Verification: no real WASM build/load and no performance comparison has been recorded yet.

## Workstreams

- **Host/SDK interface adaptation:** develop the minimal legal read, command-identity and execution-feedback interfaces on an independent development branch while keeping the formal host frozen; preserve existing compatible behavior and record versioning/testing for each change.
- **AP-022 port:** continue the remaining native business migration in parallel and connect it to the legal interfaces as they become available.
- **Verification:** once a legal independent environment is ready, run the wasm32 build/load, non-scoring build smoke and the performance comparison against the baseline.

This draft tracks the scope and acceptance standard. It does not modify the formal host, does not grant new authority and does not replace upstream review or qualification.
