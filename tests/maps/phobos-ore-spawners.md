# Phobos ore-spawner test map

`tests/maps/phobos-ore-spawners.map` is the runtime-switch scene for
`SpawnsTiberium.*`: three Tiberium trees stand in a row to the right of the
human start. The map-level keys are read in every build, so this map needs no
`--features phobos`; the keys themselves open the per-game Phobos switch.

The map is generated, never hand-edited:

```powershell
python -m tools.scale_map tests/maps/phobos-ore-spawners.map --size 80 --starts 2 --ore-spawners
```

`tools/tests/test_test_map.py` runs the command registered in
`tools/run_test_map.py` and requires byte-identical output.

Run it:

```powershell
python -m tools.run_test_map ore-spawners --interactive
```

The entry sets `spawn_units=""`: the map already has its MCV. For an
observation without an empty AI opponent, set `ai_player_count = 0` in
`config.toml`.

## Scene

Waypoint 0 is `(60,100)`. The three trees are at `(66,100)`, `(72,100)` and
`(78,100)`, each with `AnimationRate=2` and `AnimationProbability=1.0` so the
spread is visible immediately.

| Cell | Type | Map keys | Phobos on | Phobos off |
| --- | --- | --- | --- | --- |
| `(66,100)` | `TIBTRE01` | stock gate only | Phobos defaults: one cell, Riparius, growth 3 | stock eight-neighbour Riparius scan, density 3 |
| `(72,100)` | `TIBTRE02` | `Type=1`, `Range=2`, `GrowthStage=6,10`, `CellsPerAnim=3` | up to three Cruentus gem cells per animation over the 21-cell disk | stock eight-neighbour Riparius scan, density 3 |
| `(78,100)` | `TIBTRE03` | `CellsPerAnim=0`, `Particle=SmallGreySmoke` | no ore cell, one grey smoke particle per animation midpoint | stock eight-neighbour Riparius scan, density 3 |

With the map unmodified, the three `SpawnsTiberium.*` keys open the switch
automatically. To compare against stock, set the game's Phobos option to
`Off`; all three trees then use the original scan and no particle appears.

`TIBTRE02` uses `[Tiberiums]` index 1 (`Cruentus`). `TIBTRE03` deliberately
suppresses cells while still emitting its particle, proving the particle tail
does not depend on a successful germination.

## Limits

- This is a visual scene, not a balance test. It has no AI opponent; the
  second start is only a waypoint so the map loads as a two-start match.
- `AnimationProbability=1.0` is a test-map override, not a proposed rules
  value.
- A `Type=` outside `[Tiberiums]` is not covered here; the code documents that
  residual rather than placing invalid retail data.
