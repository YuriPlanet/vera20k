# Phobos power-plant-enhancer test map

`tests/maps/phobos-power-plant-enhancer.map` is an interactive scene for the
Phobos power plant enhancer work. A human MCV and four engineers start beside one
neutral power plant and three neutral pillboxes. The pillboxes carry
`PowerPlantEnhancer` keys naming the power plant, so capturing them raises its
output; the third pillbox is past `MaxCount` and must change nothing. Placing a
power plant shows the enhancers' range rings.

The map is generated, never hand-edited:

```powershell
python -m tools.scale_map tests/maps/phobos-power-plant-enhancer.map --size 80 --starts 2 --power-plant-enhancers
```

`tools/tests/test_test_map.py` pins the committed file to that command.

## Client switch

The map sets the rules switch `[AudioVisual] ShowPowerPlantEnhancerRange=yes`,
but the placement rings also need the client switch, which defaults to `no`.
Before launching, add this to the `[Phobos]` section of `VERA.INI` (RA2MD.INI's
`[Phobos]` section is imported into that profile once; edit either before the
first launch):

```ini
[Phobos]
ShowPowerPlantEnhancerRange=yes
```

Without it the power output still changes; only the rings are missing.

## Run it

```powershell
python -m tools.run_test_map phobos-power-plant-enhancer --interactive
```

The entry sets `spawn_units=""`: the map already carries its MCV and engineers,
so the stock preview force is not added. It also adds `--houses 2 --units 0` for
the headless path, so the second start gets a computer house without an army.

For a headless load check:

```powershell
python -m tools.run_test_map phobos-power-plant-enhancer --ticks 1
```

## Scene

The map is 80x80 battlefield cells on a 160x160 terrain grid, with two starts.
Start 0 is `(60,100)`. The scene sits to its right:

| Object | Owner | Type | Cell | Purpose |
| --- | --- | --- | --- | --- |
| MCV | `<human player>` | `AMCV` | `(54,100)` | keeps the match alive and deploys |
| engineer 0 | `<human player>` | `ENGINEER` | `(64,103)` | capture the power plant |
| engineer 1 | `<human player>` | `ENGINEER` | `(70,102)` | capture pillbox 1 |
| engineer 2 | `<human player>` | `ENGINEER` | `(65,108)` | capture pillbox 2 |
| engineer 3 | `<human player>` | `ENGINEER` | `(69,90)` | capture pillbox 3 |
| power plant | `Neutral` | `GAPOWR` | `(64,98)` | the enhanced plant |
| pillbox 1 | `Neutral` | `GAPILL` | `(70,98)` | enhancer, `Amount` and `Factor` |
| pillbox 2 | `Neutral` | `GAPILL` | `(65,105)` | second enhancer, up to `MaxCount` |
| pillbox 3 | `Neutral` | `GAPILL` | `(69,93)` | third enhancer, past `MaxCount` |

The buildings are neutral because player-authored buildings skip map spawn; the
engineers are player-owned units, so they can be ordered to capture. All four
buildings are within `Range=8` of the plant, so the third pillbox reaches the
plant and is excluded only by `MaxCount=2`. The pillboxes are within range of
the plant by `ObjectClass::Distance_To` after its foundation is subtracted.

## Rules

```ini
[AudioVisual]
ShowPowerPlantEnhancerRange=yes

[GAPOWR]
Capturable=true
Power=200
Strength=100000
PowerPlant.DamageFactor=0.5

[GAPILL]
Capturable=true
Strength=100000
PowerPlantEnhancer.PowerPlants=GAPOWR
PowerPlantEnhancer.Range=8
PowerPlantEnhancer.Amount=100
PowerPlantEnhancer.Factor=2.0
PowerPlantEnhancer.MaxCount=2
```

The map deliberately does not set `[General] Phobos=yes`: the `[AudioVisual]`
and per-type keys alone must turn Phobos on for this game. `Power=200` is the
stock power plant output, written down so the expected numbers are explicit.
`Strength=100000` keeps the scene alive long enough to capture.

## Expected result

Capture in this order and hover the sidebar power meter after each step. Its
tooltip shows produced and drained power as two numbers.

1. Capture the power plant: produced power is `200`.
2. Capture pillbox 1: `200 × 2 + 100 = 500`.
3. Capture pillbox 2: `200 × 2 × 2 + 100 + 100 = 1000`.
4. Capture pillbox 3: still `1000`. `MaxCount=2` drops it; without the cap it
   would be `200 × 2 × 2 × 2 + 300 = 1900`.
5. Deploy the MCV and build a `GAPOWR`. Place it beside the pillboxes: produced
   power becomes `2000`. Place it more than 8 cells from every pillbox: it
   contributes only `200`, so produced power becomes `1200`.
6. While placing that `GAPOWR`, each captured pillbox draws a range ring, because
   it names the placing type and both switches are on.

The order matters: the plant is the only power source until it is captured, and
the produced figure stays at `0` before that.

`PowerPlant.DamageFactor=0.5` only matters after the plant loses health, which
this scene does not arrange; the Rust test covers the half-health arithmetic.
The tooltip's exact `produced` value is what makes the `Amount`, `Factor` and
`MaxCount` steps distinguishable.

## Limits

- This is an observation scene, not an automated pixel or power assertion. The
  committed map is checked byte-for-byte against its generator; the output
  arithmetic, `MaxCount` and ring geometry are covered by the Rust tests.
- The client range switch is external to the map. A run without
  `[Phobos] ShowPowerPlantEnhancerRange=yes` shows no rings.
- Capture and placement are manual. The map does not force ownership, damage a
  plant, or fire an EMP.
- The second start is empty; `--houses 2 --units 0` gives it a computer house
  for the headless load path without adding an army.
