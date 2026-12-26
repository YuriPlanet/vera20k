Current checkpoint: **Cheat Panel local JSON-RPC 2.0 endpoint implemented,
critic-reviewed, live-tested and submitted as PR #6874**; awaiting upstream
review/merge.

- Worktree: `E:/Projects/vera20k-cheat-rpc`, branch `feature/cheat-rpc`,
  base `upstream/main @ ecf6c1dad2`, HEAD `8dd635798e`; main worktree
  `E:/Projects/vera20k-autoplay` untouched.
- Scope: panel-driven loopback `127.0.0.1:0` JSON-RPC 2.0 over HTTP (`POST /rpc`),
  per-launch 32-byte token, `rpc.capabilities` + 4 match queries + 5 cheat writes
  routed through `CheatPanelAction` / `apply_action`; `[VERA] CheatRpc=` auto-start;
  closing the panel keeps the endpoint up, leaving the match or losing offline
  admission stops it. No new third-party crates.
- Validation (all via `python -m tools.cargo_run`, default profiles):
  `check -p vera20k --lib` ok; `vera20k-arch-guards` 71 passed;
  `app::cheat_rpc::` 7 passed; `app::cheat_panel::` 16 passed;
  `app::persistence::options_profile::` 57 passed;
  `app::cheat_panel_runtime::` 11 passed; `build --locked --profile fast --bin vera20k` ok.
- Independent read-only critic found no blocking issues; all 4 confirmed important
  findings were fixed: cancel timed-out calls before game-thread execution,
  initialize replay log before `SpawnAt`, join workers on stop and check stop
  before enqueue, remove the token-bearing URL file on stop. Minor fixes:
  `on`/`house` validation, capabilities count range from `MAX_SPAWN_COUNT`,
  bounded roster JSON, explicit `app/cheat_rpc/` Leaf layer entry, 400 on missing
  Content-Length, docs note about token credential.
- Live playtest on `127.0.0.1:54356` and `127.0.0.1:54199`: token auth + 403
  without token, all 5 queries, `cheat.add_credits`, `cheat.set_flag` (on/off),
  `cheat.trainer_action`, At Base spawn, and Campaign `cheat.spawn` with `x/y`
  (`E1`, `GAPOWR`) verified; error-response `id` echo fixed in `8dd635798e`.
- PR: `https://github.com/YuriPlanet/vera20k/pull/6874` (OPEN, MERGEABLE).
  CI `Quick checks` failed on `tools/skill_sync.py --check`
  (`Different: _shared/handoff.md`); fixed by syncing the `.claude/skills` mirror.
- Residuals / coverage gaps: HTTP security matrix and lifecycle tests are narrow;
  no replay round-trip test for RPC `SpawnAt`; no direct unit test for the
  Campaign `SpawnAt` branch; JSON-RPC notifications and batch requests are out of
  scope (documented).
- Next safe action: push the mirror sync so CI turns green, then respond to any
  upstream review comments on PR #6874.
