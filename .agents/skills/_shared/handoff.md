# Checkpoints

Worktree `E:/Projects/vera20k-cheat-buildings`, branch `feature/cheat-buildings`,
base `upstream/main @ 1b60e6fa8d` (rebased onto latest upstream before PR).
Main checkout `E:/Projects/vera20k-autoplay` was untouched (other tasks' dirty
state preserved).

Current checkpoint: **Cheat Panel building placement implemented, critic-reviewed
and validated**; PR opened at https://github.com/YuriPlanet/vera20k/pull/6824
against `YuriPlanet/vera20k` `main`.

- Player-visible chain: **Unit Spawner → BLD filter → armed foundation cursor →
  left-click placement → buildings/ring packing**, plus `/spawn <BuildingID> N`
  and the offline trainer path. Favorites chosen by the user: BLD filter, ignore
  build-area proximity, full building catalog.
- Validation (via `python -m tools.cargo_run`, default profiles, after rebase):
  - `check -p vera20k --lib`: ok
  - `test -p vera20k-sim-runtime --lib sim::skirmish_cheats::tests`: 5 passed
  - `test -p vera20k-sim-runtime --lib sim::production::placement_tests`: 30 passed
  - `test -p vera20k-arch-guards --lib`: 71 passed (baseline 475/141; advisory
    hot +20 comes from existing world functions becoming reachable through the
    cheat-building path, not from new hot orchestrators in `skirmish_cheats.rs`)
  - `test -p vera20k-app-leaf --lib app::cheat_panel::`: 16 passed
  - `build --locked --profile fast --bin vera20k`: ok; user completed an
    interactive in-game playthrough before approving the PR.
- Coverage: ordinary 2x2 foundation alignment + ring packing, walls stamping
  their linked overlay, upgrade host installation, normal production placement
  regression, BLD catalog + layout + click.
- Residuals: `reg.exe` build.rs warning is a sandbox policy block unrelated to
  compilation. Critic found no blocking issues; direct replay round-trip,
  cheat-preview admission and cancellation-path unit tests remain as coverage
  gaps for follow-up.
- Next safe action: address upstream PR review feedback if any; do not merge
  without maintainer approval.
