# AutoPlay documentation

This directory documents only the AutoPlay feature, architecture, design and
usage. Build, run and player-delegation operations are in the
[usage guide](handover.md).

## Feature and design documents

| Document | Scope |
|---|---|
| [spec.md](spec.md) | product definition, three-layer responsibilities, game rules and optional mod knowledge, player delegation, general solutions. The single authority for requirements and behavior boundaries. |
| [architecture.md](architecture.md) | system boundary, module ownership, data contracts and migration discipline; code structure and responsibility split. |
| [coverage.md](coverage.md) | list of implemented and observable game capabilities. |
| [autoplay-configuration.md](autoplay-configuration.md) | environment switch semantics, defaults and experimental boundaries. |
| [autoplay-maintenance.md](autoplay-maintenance.md) | maintenance rules and document ownership for this directory. |
| [skylyn-development.md](skylyn-development.md) | approved native migration sequence, work packages, cleanup criteria and validation gates. |

## Engine-side reference

- [Native commands and operation contract](../../docs/autoplay.md) and
  [code-layer contract](../../docs/ai-layers.md) are engine-side background,
  not a second product specification.

## Maintenance rules

1. Change requirements and behavior boundaries only in `spec.md`; algorithm
   tuning does not create a new product specification.
2. Maintain module ownership and architecture only in `architecture.md`; mark
   target boundaries that the code has not yet migrated to.
3. Maintain the capability list only in `coverage.md`, judged from source and
   observable results.
4. This directory does not record benchmark results, win rates, per-round
   validation or temporary diagnostics; those are runtime artifacts or external
   archives. The native test plan consumed by tooling lives in
   `tools/autoplay_test_plan.json`.
5. Do not create new per-round files such as `optimization-vNN.md`,
   `round-N.md` or `status-vNN.md`.

The repository also follows [AGENTS.md](../../AGENTS.md),
[tools/README.md](../../tools/README.md) and [LEGAL.md](../../LEGAL.md).
