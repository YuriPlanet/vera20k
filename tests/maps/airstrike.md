# Airstrike colour test map

`tests/maps/airstrike.map` is the Phobos airstrike-colour scene: a human
`AMCV` and `BORIS` beside one neutral `GACNST`. It proves, on a normal build
without `--features phobos`, that map-level keys switch Phobos on at run time
and drive the airstrike line and target colours.

The map is generated, never hand-edited:

```powershell
python -m tools.scale_map tests/maps/airstrike.map --size 80 --starts 2 --airstrike
```

`tools/tests/test_test_map.py` runs the command registered in
`tools/run_test_map.py` and requires byte-identical output, so the committed
map and this command cannot drift apart.

Run it:

```powershell
python -m tools.run_test_map airstrike --interactive
```

The entry sets `spawn_units=""`: the map already has its MCV and Boris, so the
stock preview force is not added. `RA2_DEBUG_SPAWN_UNITS` still overrides the
entry when a run needs extra units.

`run_test_map list` shows the entry beside the other committed test maps.

## Scene

The map is 80x80 battlefield cells on a 160x160 terrain grid, with two starts:

| Object | Owner | Type | Cell |
| --- | --- | --- | --- |
| `AMCV` | `<human player>` | `AMCV` | `(54,100)` |
| `BORIS` | `<human player>` | `BORIS` | `(60,100)` |
| target | `Neutral` | `GACNST` | `(66,100)` |

The objects sit six cells apart along the line through waypoint 0 `(60,100)`;
`[Basic] HomeCell=0` puts the opening camera on Boris. Waypoint 1 is
`(100,60)`.

The generated rules are:

```ini
[General]
Phobos=yes

[AudioVisual]
AirstrikeLineColor=0,200,0
AirstrikeLineZAdjust=-8

[BORIS]
AirstrikeLineColor=0,96,255
LaserTargetColor=1
```

Expected result after ordering Boris to attack the construction yard:

- the line is blue (`BORIS` overrides the global green);
- the target end is red (`LaserTargetColor=1` from retail `ColorAdd`);
- `AirstrikeLineZAdjust=-8` keeps the line visible.

## Why `<human player>`

This is the trap that cost the most attempts. The house in the human start
slot has the internal key `Americans`, but the native scenario name the map
loader matches is `<human player>`. Writing

```ini
0=Americans,BORIS,...
```

is skipped with:

```text
Skipping map Techno BORIS owned by Americans before constructor resolution
```

Only `0=<human player>,BORIS,...` creates the unit. Adding `[Houses]` and
setting `PlayerControl=yes` does not change this.

## Why `HomeCell=0`

Without `HomeCell`, the opening camera falls outside the playable diamond and
the screen is black even though the map has terrain, fog and units. `[Header]`
alone does not fix that: the header supplies extents and starts, not the
opening camera. `HomeCell=0` ties the camera to waypoint 0, which is Boris's
cell.

## Why the MCV

A human player with only Boris has no base and is defeated immediately ("你失败了").
The `AMCV` is what keeps the match alive long enough to order the attack. Do
not reduce the scene to a lone infantryman.

## Failures seen while building it

These are observed failures, not guesses.

| Symptom | Cause | Fix |
| --- | --- | --- |
| `tools.scale_map --size 32 --starts 2` refuses to build | the two starts are closer than `MIN_PITCH=52` | use `--size 80 --starts 2` |
| client starts with "cannot read config.toml" and prints the game-file path | `Start-Process -WorkingDirectory` did not make the process find the checkout's `config.toml` | start through `cmd.exe /c "cd /d <checkout> && <exe>"`, or copy `config.toml` beside the exe |
| map Boris and E1 are both missing | owner was the start-slot name `Americans` | use `<human player>` |
| "你失败了" appears immediately | the human had no building or MCV | add the player `AMCV` |
| opening screen is black and the camera is off-map | no `HomeCell`, so the default camera is outside the diamond | set `[Basic] HomeCell=0` and put waypoint 0 on the player |
| `map_observation` reports `configured input delay differs from observation profile` | `config.toml` has `input_delay_ticks=15`, the profile had 2 | set the profile to 15 |
| a "您获胜了" banner covers the line during capture | an empty AI opponent was auto-defeated | set `ai_player_count=0` when observing |
| the line disappears with `AirstrikeLineZAdjust=200` | the extreme value pushes the line behind occlusion; it is a depth control, not the normal setting | keep `-8` in the committed map |
| startup says `VERARULES.INI 已不再读取` | a stale `VERARULES.INI` in the user directory; unrelated to the map | confirm and continue |

## Colour checks

The scene was captured through the production loader and read back from the
GPU. Pixel samples, not hand-drawn diagrams:

| Scene | Line-colour pixels | Typical RGB |
| --- | ---: | --- |
| committed map, blue `BORIS` override | 77 | `(0, 81, 222)` |
| same map without `[BORIS] AirstrikeLineColor` (global green) | 202 | `(0, 170, 0)` |
| `AirstrikeLineZAdjust=200` control | 0 | — |

The target building's red pixels are typically `(255, 12, 8)`. The green and
`200` variants were temporary comparison maps; they are not committed and are
not `run_test_map` entries. Only the blue scene is a regression fixture.

## Limits

- The map is flat. It does not prove depth ordering across cliffs; the `200`
  control only shows that the key reaches the draw depth. The normal value
  stays `-8`.
- There is no AI opponent, by design: this is an observation scene, not a
  balance or normal-match test.
- `LaserTargetColor=1` selects retail `ColorAdd` index 1. Changing the index
  changes the target-end colour without touching the line colour.
