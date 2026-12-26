# Checkpoints

Current checkpoint: **Cheat Panel local JSON-RPC 2.0 endpoint implemented,
critic-reviewed and validated**; awaiting author's in-game playtest before PR.

- Worktree: `E:/Projects/vera20k-cheat-rpc`, branch `feature/cheat-rpc`,
  base `upstream/main @ ecf6c1dad2`. Main worktree `E:/Projects/vera20k-autoplay`
  untouched.
- Scope: panel-driven loopback `127.0.0.1:0` JSON-RPC 2.0 over HTTP (`POST /rpc`),
  per-launch 32-byte token, `rpc.capabilities` + 4 match queries + 5 cheat writes
  routed through `CheatPanelAction` / `apply_action`; `[VERA] CheatRpc=` auto-start;
  closing the panel keeps the endpoint up, leaving the match or losing offline
  admission stops it. No new third-party crates.
- Validation (all via `python -m tools.cargo_run`, default profiles):
  `check -p vera20k --lib` ok; `vera20k-arch-guards` 71 passed;
  `app::cheat_rpc::` 6 passed; `app::cheat_panel::` 16 passed;
  `app::persistence::options_profile::` 57 passed;
  `app::cheat_panel_runtime::` 11 passed; `build --locked --profile fast --bin vera20k` ok.
- Independent read-only critic found no blocking issues; all 4 confirmed important
  findings were fixed: cancel timed-out calls before game-thread execution,
  initialize replay log before `SpawnAt`, join workers on stop and check stop
  before enqueue, remove the token-bearing URL file on stop. Minor fixes:
  `on`/`house` validation, capabilities count range from `MAX_SPAWN_COUNT`,
  bounded roster JSON, explicit `app/cheat_rpc/` Leaf layer entry, 400 on missing
  Content-Length, docs note about token credential.
- Residuals / coverage gaps: HTTP security matrix and lifecycle tests are narrow
  (Host/Origin rejection, bearer header, worker cap, token-file cleanup are not
  individually unit-tested); no replay round-trip test for RPC `SpawnAt`;
  JSON-RPC notifications and batch requests are not implemented (documented scope).
- Next safe action: author playtests `vera20k.exe` from `E:/Projects/vera20k-cheat-rpc`,
  then push `feature/cheat-rpc` and open PR against `YuriPlanet/vera20k` `main`.
