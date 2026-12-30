---
layout: default
title: "Telemetry dashboard and AI observer matches"
lang: en
---

# Telemetry dashboard and AI observer matches

`--features telemetry-dashboard` builds a local, read-only console for watching
a match: the whole map, populations, production, AI teams, frame timing and the
process log. It is a development build. The feature is off in ordinary release
builds, starts no server without `VERA_TELEMETRY_ADDR`, and the console can ask
the engine only to start, pause or resume, and end the match — each the same
command the game's own menus take.

```sh
python -m tools.cargo_run -- build --locked --profile fast -p vera20k --features telemetry-dashboard --bin vera20k
VERA_TELEMETRY_ADDR=127.0.0.1:9741 "$(python -m tools.cargo_run --resolve vera20k --profile fast)"
```

From the checkout root, with the build above already made, one block does the
whole launch — stop a previous instance, set the environment, start the game,
wait for its URL, open the page:

```powershell
cd <checkout-root>                                  # the checkout you built in
Get-Process vera20k -ErrorAction SilentlyContinue | Stop-Process -Force
Remove-Item logs\dashboard-url.txt -ErrorAction SilentlyContinue

$env:RA2_DIR = '<retail install>'                   # e.g. H:\Red-Alert-2-Yuris-Revenge
$env:VERA_TELEMETRY_ADDR = '127.0.0.1:9741'
$env:RA2_QUICKPLAY = 'GoldSt.mmx'                   # any skirmish map
$env:RA2_QUICKPLAY_AI_COUNT = '3'

$exe = python -m tools.cargo_run --resolve vera20k --profile fast
Start-Process -FilePath $exe -WorkingDirectory (Get-Location)

$deadline = (Get-Date).AddSeconds(90)
while (-not (Test-Path logs\dashboard-url.txt) -and (Get-Date) -lt $deadline) {
    Start-Sleep -Seconds 2
}
Start-Process (Get-Content logs\dashboard-url.txt)
```

The game loads and waits at its first frame; press **Start** in the page. Set
`$env:RA2_HOLD_MATCH_START = '0'` to start it as it loads.

The launch prints `Read-only telemetry dashboard: <url>` to its terminal, and
every launch also writes that URL to `logs/dashboard-url.txt` — the place to
look when the game was started without a terminal to read, such as a
double-click or a windowed launch. Its fragment is a fresh session
credential: the page consumes it, so a reload needs the URL again. The
server answers only the matching loopback Host, Origin and credential, serves
fixed assets, and refuses a non-loopback bind. The URL is access to the running
match and its logs; closing the game revokes it.

## Watching AI play each other

`RA2_QUICKPLAY` with `RA2_QUICKPLAY_AI_COUNT=N` (`N >= 2`) turns the quickplay
shortcut into an AI-only match: the local slot is a seated observer with no base
and no starting forces. On frame 1 the observer enters `MPlayer_Defeated` and
reveals the entire map in the game window as well as in the dashboard.

A match loaded in this launch waits at its first frame until the dashboard asks
it to start, so a recording opens on the match's own frame zero.
`RA2_HOLD_MATCH_START=0` starts it as it loads (an explicit `1`/`0` decides;
`RA2_QUICKPLAY_HOLD` is the older name). Save loads and network games never
wait.

## Headless AI records and comparison runs

`sim-bench --scenario skirmish` runs an AI-only match with no window or
renderer. Add `--ai-report-dir <dir>` (skirmish only; incompatible with
`--record-skirmish-replay` and `--state-isolation-report`) and, optionally,
`--ai-sample-every <ticks>` (default about one simulated second) to write a
structured record:

- `meta.json`: map, seed, inputs, houses and final tick/hash/status.
- `samples.jsonl`: one snapshot per interval with per-house credits, power,
  population/roster, factories and queues, teams/composition and base plans.
- `events.jsonl`: AI decision reason codes (`team_creation.*`, `building.*`,
  `production.*`) with tick, house, subject and detail numbers, plus
  `derived.*` transition markers observed from snapshots.
- `summary.json`, `digest.json` and `digest.md`: final totals, outcome,
  downsampled curves and reason-code counts for batch comparison or sending
  the compact digest to an analysis model.

Use `--watchers 1` with at least two computers to record the winning
computer seats when only one side survives. Without an observer, an
offline benchmark records statistics for its tick budget without
determining a winner. Choose a fresh report directory for each run.
Existing report files are never overwritten.

For a watched skirmish, pass `--ticks 6000 --keep-vrep match.vrep` alongside
the report options to save a seekable replay of that same run. Choose a new
file. Timings include recording. Run `--verify-replay-seeks match.vrep`
separately to check seeking and playback. For recording alone, pass
`--ticks 6000 --record-skirmish-replay match.vrep --live-vrep` and optionally
`--verify-recording`. Use the JSON format for checkpoints.

The recorder observes the simulation without changing commands, timers or
random draws. To compare two AI profiles, save this example as `experiment.json`
beside the candidate's tuning file.

```json
{
  "map": "GoldSt.mmx",
  "computers": 2,
  "ticks": 9000,
  "seeds": [1, 2, 3],
  "swap_seats": true,
  "base_args": ["--difficulty", "vera"],
  "contestants": {
    "baseline": [],
    "candidate": ["--seat-vera-ai-ini", "{seat}:candidate.ini"]
  }
}
```

Run `sim-bench --ai-batch experiment.json --out comparison` with `RA2_DIR` set
or add `ra2_dir` to the JSON. The output directory must be new. Add
`--dry-run` to inspect the plan without playing, `--jobs 2` to run two
matches at once or `--seeds 2,3` to select seeds. Each match runs the
same benchmark executable with one observer. Each contestant controls half
the computer seats. Mirrored games exchange those seats for each seed.
Use `{seat}` for contestant-specific arguments. INI paths are relative to
the experiment file.

Read `batch_report.md` for the comparison and `batch_summary.json` for
the per-match assignments, decision counts and metrics. Timeouts are
reported separately from draws. Failed matches cause a nonzero exit
and are excluded from win rates and averages.

## The four controls

- **Start** releases the pre-match hold. It is ignored once the match runs.
- **Pause / resume** takes the game's own pause: the world, the credit clock and
  the audio pump stop, the picture keeps streaming. A request against a held
  match is ignored, so "waiting to start" and "paused while running" stay
  distinct.
- **Record** captures the visible picture (30 fps) and the same mix the speakers
  get, and saves one `.webm` (VP9/Opus, falling back to VP8). Chromium's file
  picker writes two-second chunks straight to disk; a browser without it keeps
  them in memory and stops at 512 MB. The tab must stay open for the whole
  capture. The recording follows the world rather than the button: any pause —
  this console's, the game's Esc menu, a network hold — pauses `MediaRecorder`,
  so the file's timeline is the match's timeline. Pressing it while a match
  waits picks the file first and arms it.
- **End** leaves the match as the game's Abort box does when confirmed: the
  score page follows. It takes two presses within four seconds, and the
  recording closes with it because the score page is not part of the match.

## The whole-map picture

The fifth header tab renders the entire battlefield in **one frame** into a
fixed 1920x1080 target, cropped to the rectangle retail lets the camera reach,
so a wide map fills the picture without black bands. It is a spectator mode, not
a second camera: while a viewer is subscribed the tactical camera is fixed at
the map's corner, shroud and fog are lifted and the sidebar is not drawn; the
game window shows a one-line notice instead of the player's view. Closing the
tab restores the camera, zoom and visibility the player had. Frames are
published as one complete picture per WebSocket frame, captured asynchronously
so a multi-megabyte readback never sits in the render loop, and the shared audio
mix is streamed with the picture so the viewer hears what the machine outputs.

None of this touches the simulation: the picture mode never pauses, steps or
mutates the world. The whole-map pass costs about 4.7 ms of `render.world_ms`
while a viewer is attached and does nothing when none is.

## Known risk in ordinary builds

The live audio needs the engine's own mix, so `src/audio/tap_output.rs` replaces
rodio's `MixerDeviceSink` as the desktop audio output **in every build**, feature
or not. Without a dashboard it is meant to behave as before — same device choice,
same mute when the window is deactivated, same 512-frame SFX period — but it is
the one part of this feature an ordinary player can hear, and it is not
compile-time excluded.

If the tapped output cannot open — the device refuses the fixed 512-frame period,
its default format is neither F32 nor I16, or there is no device — both players
fall back to rodio's default sink. Sound continues, but possibly on the system
default rather than the device picked in Options, and the dashboard has no audio
stream while this lasts. Verified on Windows at 48 kHz F32 with 512-frame periods;
other devices and rates, exclusive mode, unplugging the device during play and
the Linux and macOS backends are untested.

Deliberate, not a defect: while a dashboard subscribes to audio, the local
speaker is muted and retail's score stops, so the stream carries the match's
effects and EVA alone.

## Limits

Snapshots update at most ten times per second, including while paused; the
console caps detail at 32 houses, 20,000 map objects, 16 roster types per house,
8 production lines, 16 AI teams and 32 base nodes per house. A slow client skips
snapshots. The build has no trainer and no step controls, and every value it
shows describes the current instrumented run, instrumentation included.

The deeper reference — architecture of the streams, the synthetic
`telemetry-serve` fixture, the offline debug-tools build and the frontend
commands — is [tools/telemetry-dashboard/README.md](../../tools/telemetry-dashboard/README.md).
