# Spatial Federation — independent server workspace candidate

See [ADR-001](../docs/en/spatial-federation/ADR-001-upstream-decoupling.zh.md)
and [R1-C/D](../docs/en/spatial-federation/R1-CD-STANDALONE-SERVER.md).

- `crates/core`: standalone dependency-free locked Cargo workspace. Actual
  scheduler, owner/receipt contracts, entity columns and navigation planes.
- `crates/upstream-adapter`: server launch, native Session and JSONL protocol,
  native process configuration and logging. No copied game rules.
- `services/server`: independently selected Cargo binary for one headless native
  authority session. No public listener or complete independent region Tick.
- `patches/upstream`: reproducible export and current patch-debt inventory.

From the engine checkout root:

```sh
python -m tools.spatial_federation.build_server --repo . --bootstrap-lock
python -m tools.spatial_federation.verify --repo . --log spatial-r1cd-verification.log
```

The first command generates the independent `spatial/Cargo.lock` using actual
Cargo resolution of the pinned native lock seed, then checks resolved dependencies,
tests, builds and prints the actual binary path. Add `--retail-dir DIR` to run
native session smoke or `--release` for optimized runnable build. Once generated,
retain/review the lock. The source checkpoint does not ship a fabricated server
lock; root/native lock changes require actual verification too.

Core alone, without native dependencies or retail assets:

```sh
cargo test --manifest-path spatial/crates/core/Cargo.toml --offline --locked --lib
```

Server and adapter are excluded from the engine root workspace. They still depend
on the pinned patched engine via relative paths; native integration seams have
not yet been minimized. The existing diagnostic loopback gateway can launch the
new executable via `--play-bin`; set native spatial process environment explicitly
for regional mode. Ordinary native mode remains default. See the R1-C/D document
for limits and pending gates.

## Pinned upstream upgrade

See [R1-E](../docs/en/spatial-federation/R1-E-UPSTREAM-UPGRADE.md). The
`tools.spatial_federation.upgrade plan` command reconstructs the old patch
series and replays it in an isolated index against a fetched upstream SHA;
`validate` requires a reviewed exact staged candidate in a detached worktree.
A synthetic rehearsal is not a real upstream upgrade, and successful replay
alone is not semantic acceptance. Keep the previous pinned revision and lock
for rollback. The current source candidate still requires real native build
and upstream upgrade verification.
