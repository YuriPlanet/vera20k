# Checkpoints

Worktree `E:/Projects/vera20k-cheat-buildings`, branch `feature/cheat-buildings`,
base `upstream/main @ 1f1b539107`. Main checkout `E:/Projects/vera20k-autoplay`
was untouched (other tasks' dirty state preserved).

Current checkpoint: **Cheat Panel building placement implemented and validated**;
local commit on `feature/cheat-buildings`, not published (no push / PR yet).

- Player-visible chain: **Unit Spawner → BLD filter → armed foundation cursor →
  left-click placement → buildings/ring packing**, plus `/spawn <BuildingID> N`
  and the offline trainer path. Favorites chosen by the user: BLD filter, ignore
  build-area proximity, full building catalog.
- Validation (via `python -m tools.cargo_run`, default profiles):
  - `check -p vera20k --lib`: ok
  - `test -p vera20k-sim-runtime --lib sim::skirmish_cheats::tests`: 5 passed
  - `test -p vera20k-sim-runtime --lib sim::production::placement_tests`: 30 passed
  - `test -p vera20k-arch-guards --lib`: 71 passed (baseline 475/141 updated)
  - `test -p vera20k-app-leaf --lib app::cheat_panel::`: 16 passed
- Coverage: ordinary 2x2 foundation alignment + ring packing, walls stamping
  their linked overlay, upgrade host installation, shrouded cheat preview,
  normal production placement regression, BLD catalog + layout + click.
- Residuals: no in-game interactive playthrough yet; `reg.exe` build.rs warning
  is a sandbox policy block unrelated to compilation. Independent critic review
  still pending before any PR.
- Next safe action: run the critic on the commit, then ask the user before
  publishing / opening a PR against `main`.
