# Upstream patch inventory and export

Reference upstream revision: `f6e98531778c01784956454277a903eb20a7a837`.
Do not edit a running checkout or update main just to generate this inventory.
Export against a committed snapshot of the exact candidate (or a Git tree object
constructed in an isolated index). Example:

```sh
python -m tools.spatial_federation.patchset --target HEAD --out ../spatial-upstream-series
```

The manifest records immutable base/target identities, the actual patch SHA-256
values, every changed path, group, rationale, removal condition and regression
category. The generated files are disjoint:

1. `01-spatial-owned.patch`: independent code, tools and documents.
2. `02-engine-integration.patch`: all existing engine/client integration,
   including new source under native `src/`.
3. `03-build-and-tooling.patch`: workspace graph, lockfile and generic guards.

Apply all three in order to a clean **pinned upstream** tree to reproduce the
candidate. Do not mix with a cumulative handoff or treat any group as a complete
working server. This is a current patch-debt inventory, not a minimal final patch
set. In particular, old battle/transport/lifecycle receivers still require their
native state and execution interfaces. No upstream acceptance or removal is
claimed. The per-path rationale is category-level triage, not individual hunk
proof. Reduce the second group by replacing native changes with tested generic
upstream seams, and update the manifest after every validated checkpoint.

The core must remain a dependency-free leaf; the adapter must not be a dependency
of the engine. The independent server depends directly only on the adapter.
A static path closure cannot prove a feature-resolved GPU-free build; the new
`tools.spatial_federation.build_server` runs that actual gate when Cargo is available.

For upgrades, use the isolated replay and review procedure in
[R1-E](../../../docs/en/spatial-federation/R1-E-UPSTREAM-UPGRADE.md).
After a reviewed real upgrade, export with `--base <new full upstream SHA>`
and the accepted target tree; do not silently use the original default base.
The prior pin and corresponding series must remain available for rollback.
