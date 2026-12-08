# AutoPlay documentation maintenance

This directory documents the AutoPlay feature, architecture, design and usage.
It is not a place for benchmark results, win rates, per-round validation
records, native receipts or historical experiment logs. Those are runtime
artifacts or external archives, not source documentation.

## Document ownership

- [spec.md](spec.md): product definition and behavior boundaries. Requirements
  and design changes belong here only.
- [architecture.md](architecture.md): system boundary, module ownership and
  data contracts. Structural changes belong here only.
- [coverage.md](coverage.md): implemented and observable game capabilities,
  judged from current source and native receipts.
- [autoplay-configuration.md](autoplay-configuration.md): environment switch
  semantics, defaults and experimental boundaries.
- [README.md](README.md): the entry point and maintenance rules.

The native test plan consumed by `tools/autoplay_candidate_check.py` lives at
`tools/autoplay_test_plan.json`. It is tool data, not prose documentation; do
not move it back into this directory, replace it with a checklist or delete it.

## Conventions

- Keep one owner per topic. Do not add a second competing specification,
  status log or per-round record.
- Describe capabilities in terms of player-visible behavior and native
  legality. An emitted command or a log line is not proof of an effect.
- Link to code, tools and other documents instead of copying their contents;
  stale copies drift out of sync with the source.
- Before removing a document, check its links in scripts, code comments and
  other documents, then update those references in the same change.

Repo-wide rules remain in [AGENTS.md](../../AGENTS.md),
[tools/README.md](../../tools/README.md) and [LEGAL.md](../../LEGAL.md).
