# Phobos airburst and splits test map

`tests/maps/phobos-airburst-splits.map` is the manual scene for the Phobos
projectile airburst, split and child-weapon path. It puts one `Splits=yes`
parent and one `Airburst=yes` parent in parallel lanes, both sharing the same
child weapon, so the two cluster shapes can be compared visually.

The map is generated, never hand-edited:

```powershell
python -m tools.scale_map tests/maps/phobos-airburst-splits.map --size 80 --starts 2 --airburst-splits
```

`tools/tests/test_test_map.py` runs the command registered in
`tools/run_test_map.py` and requires byte-identical output.

Run it:

```powershell
python -m tools.run_test_map phobos-airburst-splits --interactive
```

The entry sets `spawn_units=""`: the map already carries its MCV, tanks and
targets. The headless form is also registered:

```powershell
python -m tools.run_test_map phobos-airburst-splits -- --ticks 600
```

## Scene

Waypoint 0 is `(60,100)`. The player force is an MCV at `(54,100)`, a Grizzly
at `(60,102)` and an IFV at `(60,107)`; each firing lane has a `Neutral`
`HTNK` target four cells to its right, at `(64,102)` and `(64,107)`. The map's
`[Neutral]` sets `MultiplayPassive=no`, so those targets are hostile: the Grizzly
and IFV acquire them on `Guard` and fire without any manual order. The two
keepalive structures (`GACNST` and `GAPOWR`, both `Neutral`) are outside the
firing lanes; they keep `ShortGame` from ending the sandbox before the second
volley. `FogOfWar=no` and `Sight=10` keep both targets visible from the start.
The target distance and child flight time are deliberately wide and slow: the
Kirov bombs stay in the air long enough to count individually.

The parent shells use the Dreadnought missile voxel (`DMISL`); every child is
a Kirov bomb (`ZBOMB`) whose `KTSTLEXP` warhead plays the elite Kirov
explosion, so the fan is obvious without counting scorch marks. The targets
use `Strength=1000000` and `Primary=None`/`Secondary=None`, so they neither
shoot back nor disappear before several volleys.

Both parent shots use `RetargetSelf=no`, so a child cannot pick the shooter as
its target; the targets are four cells away and remain in the revealed area.

| Lane | Shooter | Parent projectile | Child weapon | Pattern |
| --- | --- | --- | --- | --- |
| Upper | `MTNK` | `AB_SPLIT_SHOT`: `Image=DMISL`, `VeryHigh=yes`, `High=yes`, `Splits=yes`, `Cluster=8`, `AirburstSpread=3.0`, `Splits.TargetCellRange=4`, `Splits.AllowRepeatTargets=no`, `Splits.UseWeaponTargeting=yes`, `RetargetSelf=no`, `AirburstWeapon.HeadToTarget=yes`, `AirburstWeapon.RadialFireSegments=8`, `AirburstWeapon.SourceScatterMin=2.0`, `AirburstWeapon.SourceScatterMax=4.0` | `AB_CHILD_GUN` | eight split children spread over nearby cells |
| Lower | `FV` | `AB_AIRBURST_SHOT`: `Image=DMISL`, `VeryHigh=yes`, `High=yes`, `Airburst=yes`, `Cluster=12`, `Airburst.UseCluster=yes`, `Airburst.RandomClusters=no`, `AirburstSpread=4.0`, `AirburstWeapon.RadialFireSegments=8`, `AirburstWeapon.HeadToTarget=yes`, `AirburstWeapon.SourceScatterMin=2.0`, `AirburstWeapon.SourceScatterMax=4.0`, `RetargetSelf=no` | `AB_CHILD_GUN` | twelve airburst clusters with radial child fire |

Both parents use `Damage=0` and `Warhead=AB_PARENT_WH`; only their children
damage the targets. `AB_PARENT_WH` uses a three-cell parent burst
(`CellSpread=3.0`, `PercentAtMax=.5`, the Kirov `Verses` line) and
`AnimList=brrlexp1`, the large airburst explosion, so the parent burst is
visible in the air before the children arrive. `AB_CHILD_GUN` is `Damage=1`,
`Speed=2`, `Warhead=AB_KIROV_3STAR`, `Projectile=AB_CHILD_SHOT` (`Image=ZBOMB`,
`ROT=60`). The tiny damage and slow speed are test-scene choices: the target
stays alive and the bombs remain visible instead of disappearing into a single
flash.
`AB_KIROV_3STAR` uses the `CellSpread`, `PercentAtMax`, `Verses`, `Deform`
and shake fields, with `AnimList=KTSTLEXP` for the elite Kirov explosion. The
map sets `[General] Phobos=yes`; all visuals are stock assets (`DMISL`,
`ZBOMB`, `brrlexp1`, `KTSTLEXP`), so no new art is needed.

## Limits

- This is a visual scene, not a balance test. The targets are deliberately
  hostile and close to the human start, so both lanes self-start; keepalive
  structures are map scaffolding, not a proposed rule.
- The scene covers the core `Splits` and `Airburst` arms and their child
  weapon. It does not cover `ClusterScatter`, `BallisticScatter`, `Gravity`,
  `Shrapnel.*` or laser tracking; those are covered by the existing unit tests
  and their own feature maps if/when added.
- A `Phobos=no` comparison removes these arms; the map's sibling target values
  and `Phobos=yes` are test-map overrides, not proposed retail rules.
