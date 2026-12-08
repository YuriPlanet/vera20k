# Phobos multi-radiation test map

`tests/maps/radiation.map` is an interactive scene for the Phobos
`[RadiationTypes]` work. Five player-owned Desolators deploy one stock
`Radiation` field and three custom types over overlapping cells, with separate
foot and building targets.

The map is generated, never hand-edited:

```powershell
python -m tools.scale_map tests/maps/radiation.map --size 80 --starts 2 --radiation
```

`tools/tests/test_test_map.py` pins the committed file to that command.

Run it:

```powershell
python -m tools.run_test_map radiation --interactive
```

The entry sets `spawn_units=""`: the map already carries the MCV, the five
Desolators and the targets, so the stock preview force is not added.
`RA2_DEBUG_SPAWN_UNITS` still overrides the entry for a run that needs extra
units.

For a headless load check, the entry adds `--houses 2 --units 0`:

```powershell
python -m tools.run_test_map radiation --ticks 1
```

That fills the two start waypoints with one local and one computer house and
leaves the map's nine scene objects in place instead of burying them under a
scale army.

## Scene

The map is 80x80 battlefield cells on a 160x160 terrain grid, with two starts.
Start 0 is `(60,100)`; the camera opens there through `[Basic] HomeCell=0`.

| Object | Owner | Type | Cell |
| --- | --- | --- | --- |
| MCV | `<human player>` | `AMCV` | `(54,100)` |
| default source | `<human player>` | `RADGREEN_DESO` | `(60,100)` |
| blue source A | `<human player>` | `RADBLUE_DESO` | `(66,98)` |
| blue source B | `<human player>` | `RADBLUE_DESO` | `(66,102)` |
| violet source | `<human player>` | `RADVIOLET_DESO` | `(72,96)` |
| amber source | `<human player>` | `RADAMBER_DESO` | `(72,104)` |
| green foot target | `<human player>` | `E1` | `(63,100)` |
| blue foot target | `<human player>` | `E1` | `(66,100)` |
| violet foot target | `<human player>` | `E1` | `(74,100)` |
| amber foot target | `<human player>` | `E1` | `(70,102)` |
| green building target | `Neutral` | `GAPOWR` | `(60,96)` |
| blue building target | `Neutral` | `GAPOWR` | `(66,96)` |
| violet building target | `Neutral` | `GAPOWR` | `(72,94)` |
| amber building target | `Neutral` | `GAPOWR` | `(72,102)` |

Select the five Desolators and give each a Deploy order (`D`). Their deployment
warheads create the fields; the two blue sources are deliberately in the same
type and overlap in the central row, while the violet, amber and green fields
cross the same cells from different rows.

## Rules

The map carries the Phobos switch and its own registry additions:

```ini
[General]
Phobos=yes

[Radiation]
UseGlobalRadApplicationDelay=no
RadApplicationDelay.Building=6

[RadiationTypes]
0=RADBLUE
1=RADVIOLET
2=RADAMBER
```

`RADGREEN_DESO` keeps the stock `RadEruptionWeapon` secondary and therefore
binds the default `Radiation` type. The other three variants use
`RadEruptionWeaponBlue`, `RadEruptionWeaponViolet` and
`RadEruptionWeaponAmber`, whose `RadType=` and `RadLevel=` select and size the
custom fields.

| Type | Colour | Level | Spread | Lifetime | Application |
| --- | --- | ---: | ---: | --- | --- |
| `Radiation` | green | 500 | 4 | stock | stock |
| `RADBLUE` | blue `0,128,255` | 300 | 3 | short | 24 frames |
| `RADVIOLET` | violet `255,0,255` | 700 | 5 | long | 32 frames |
| `RADAMBER` | amber `255,128,0` | 180 | 2 | shortest | 8 frames |

The registry keys are added at a high index (`999` and `1000`+) so the map layer
does not replace a retail `[InfantryTypes]`, `[WeaponTypes]` or `[Warheads]`
entry.

`RADVIOLET` uses `RadSiteWarhead=RadDetonateWarhead` with
`RadSiteWarhead.Detonate=yes` and `RadSiteWarhead.Detonate.Full=no`, so its foot
damage takes the bare area-damage path around each victim instead of a direct
`ReceiveDamage` call. `RADAMBER` sets `RadHasOwner=yes` and `RadHasInvoker=yes`
and is the attribution variant. `RADBLUE` is the two-source same-type case.

`E1` is given `Primary=none`/`Secondary=none`, `Strength=1000` and `Armor=none`
so the foot targets stay in place and survive long enough to show the damage
cadence. `GAPOWR` is raised to `Strength=100000` so the building path can be
observed without the targets disappearing during the first few pulses.

## Expected result

- Five distinct fields: green, blue, violet and amber. The two blue fields are
  independent sites of one type; where their cells overlap, that cell's blue
  contribution is the sum of both sites, not a single merged retail site.
- Violet lasts visibly longer than blue and amber because
  `RadDurationMultiple` and `RadLevelDelay` differ; amber drops first.
- The blue and amber cadences differ because
  `UseGlobalRadApplicationDelay=no` makes each type's own
  `RadApplicationDelay` gate its sites.
- The four neutral `GAPOWR` lose health through the building radiation path
  (`RadApplicationDelay.Building=6`), while the four `E1` targets show the foot
  path.
- The violet field's foot damage detonates around the victim, so adjacent
  targets can be hit by the site warhead rather than only the direct target.
- Amber is the only type that copies the firer/house onto the site. The nearest
  neutral `GAPOWR` is a kill-credit target for `RadHasOwner`; `RadHasInvoker`
  needs debug logging or an enemy-target variant to observe directly.

## Why the scene is laid out this way

- The map is a normal two-start shape, but only start 0 has a force. Start 1 is
  empty and has no scripted army; the headless entry fills it with one computer
  house only so `sim-bench` can load the two-start map.
- The Desolators are player-owned rather than neutral so the player can give
  the Deploy order. The map's custom infantry types are `Owner=Americans` to
  match the `<human player>` start slot.
- The two blue sources are on opposite sides of the central target row, so
  their fields overlap without the units blocking one another.
- The neutral `GAPOWR` targets are separate from the `E1` targets: building and foot
  radiation can be read independently in the same frame.
- The map does not use `tools.scale_map`'s normal ore/tree layout for the
  targets; it adds the objects after the generated terrain, as the airstrike
  scene does.

## Limits

- The map is an observation scene, not an automated assertion. The committed
  file is checked byte-for-byte against its generator; the radiation values are
  checked by the code tests under `src/sim` and `src/rules`.
- Deploying is manual. The map does not force a deployment mission on load.
- There is no scripted AI army by design. Start 1 has no force; the only
  opposing objects are the neutral building targets. The headless entry adds a
  computer house only to satisfy `sim-bench`'s two-house launch.
- `RADAMBER` attribution is not visible as a separate colour; use an enemy
  target or a debug build when checking who receives credit for a kill.
