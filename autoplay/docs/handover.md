# Development and in-game usage guide

This page covers building, running and delegating in the current workspace. New
requirements live in [spec.md](spec.md), architecture boundaries in
[architecture.md](architecture.md) and capability coverage in
[coverage.md](coverage.md).

## 1. Preparation

Run from the root of a real Git workspace. Check the branch, HEAD and local
changes; keep a working version and do not force-overwrite from old patches.
Retail game assets are supplied by the user; `RA2_DIR`, `config.toml` and `ini/`
follow the repository's local configuration.

```text
git status --short
git rev-parse HEAD
git rev-parse --is-shallow-repository
python -m tools.prepare_checkout
```

Follow [AGENTS.md](../../AGENTS.md) and [tools/README.md](../../tools/README.md).
Normal Cargo work goes through `python -m tools.cargo_run --` to serialize
builds; focused tests use the correct crate and test group, and missing retail
fixtures are not a pass. Do not run multiple builds or benchmarks in the same
workspace at once.

## 2. Build, test and run

```text
python -m tools.cargo_run -- test --locked -p vera20k -p vera20k-app-presentation --lib --features vera20k/test-focus,vera20k/tests-app-match-host,vera20k-app-presentation/test-focus,vera20k-app-presentation/tests-app-presentation-chrome autoplay_v4_
python -m tools.cargo_run -- test --locked -p vera20k-sim-runtime --lib --features test-focus,tests-sim-a-b,tests-sim-c-g,tests-sim-p-s ap0
python -m tools.cargo_run -- build --locked --profile fast --bin vera20k
```

Resolve the actual binary location from build output and repository tools, not
a guessed local `target` path. Tests of the old v2 crate do not prove the
default AssistBrain passes.

The native candidate's designated tests and architecture guards are run by
`tools/autoplay_candidate_check.py`, reading a machine-readable test plan from
`tools/autoplay_test_plan.json`. The plan now also requires client integration
tests in the Entry and presentation owners; a core-only gate does not establish
that the client steps the host. The existing core/architecture/build steps
invoke Cargo directly and must run without concurrent builds; the added client
step uses `tools.cargo_run`. For an upstream-focused client repair prefer the
explicit wrapped commands above. For Markdown-only changes, checking content and
links is sufficient.

Run the GUI from a writable working directory so logs and replays can be
written. The current engine has `ra2.log` logging and replay support; when
recording, save the actual output path, rule identity, random seed and version.
A missing startup or mismatched rules can make a replay irreproducible; do not
silently ignore rule differences to force a replay to pass.

## 3. Current delegation controls (confirmed in source, not re-verified in game)

| Switch | Current meaning |
|---|---|
| Global | if any of the three work domains is off, turn all on; if all on, turn all off. Group scope and installed sessions are preserved. |
| Production | production commands |
| Forces | force commands |
| Abilities | ability commands (e.g. superweapons) |
| Group scope | toggles between "only non-player-group members" and "only player-group members"; does not open or close the three work domains. |

The default is `grouped_only=false`: the AI receives object-level tasks only for
units not in player control groups 0-9; switching to `true` inverts this. These
are the player's control groups, not the bot's internal tactical squads.
Faction-level production or superweapons are not disabled by group scope; they
still depend on the work domains. The scope key alone can create a paused
session without opening other domains. Actual keys follow the client's hotkey
settings, so no key combination is hard-coded here.

A sixth item, "AutoPlay: take over / return selected units", must be bound
manually in the VERA20k keyboard settings. An explicit takeover survives pause,
resume and group-scope switches; mixed selections take over everything, and a
fully taken-over selection returns everything on the next press. Ordinary
pending input gets only a 90-frame object / 15-frame domain yield and has no
reliable human/AI source tag; AP019 adds unload deferral that preserves the crew.

Switching currently acts through `AutoPlayDomains` and `ControlBoard`; native
commands already queued or executing are not guaranteed to be undone. Pause is
therefore not "stop every unit immediately". Full manual takeover, cancel and
resume still follow H03/H04.

The default is AssistBrain; `VERA20K_BRAIN=v2` selects the old strategy only for
deliberate comparison. Do not change the default bot without recording it.

## 4. Feedback and diagnosis

Submit only the `ra2.log`, replay, map/campaign, seed, rule/asset identity and
build or validation receipt belonging to that run, and state the time and scope
of manual player participation. A command-only replay cannot automatically
distinguish player from AI or prove all native effects.

Investigate the log's task / admission / actual-result chain first; a single
emitted command is not success. The existing `AUTOPLAY_U13_PROFILE=1` stage-timer
entry can be used for targeted performance diagnosis (how to set it depends on
the local shell; record the environment). Do not treat whole-match tick/s as
standalone AI CPU time.

## 5. Release notes

- The fork candidate workflow `.github/workflows/autoplay-release.yml` is
  manually triggered with read-only repository permissions; it uploads
  artifacts after validation and does not create or delete releases.
- Before release, follow [LEGAL.md](../../LEGAL.md), open-source and asset
  licenses, independent branding and corresponding-source requirements. Do not
  publish retail assets, private paths, tokens or unlicensed personal research
  data.
- The rich-start experiment is enabled by setting `AUTOPLAY_BARRACKS_FIRST=1`
  before launch and is off by default. Record experiments separately from normal
  runs; do not reuse results across different switch settings.
