# Phobos superweapon-sidebar test map

`tests/maps/sw-sidebar.map` is an interactive scene for the Phobos
`SuperWeaponSidebar` work. A human MCV and six engineers start beside four
neutral superweapon buildings and two neutral power plants. Capturing them gives
the player four ready superweapon cameos for the left-edge column.

The map is generated, never hand-edited:

```powershell
python -m tools.scale_map tests/maps/sw-sidebar.map --size 80 --starts 2 --sw-sidebar
```

`tools/tests/test_test_map.py` pins the committed file to that command.

## UIMD switch

The map can set `[General] Phobos=yes`, but it cannot set
`[Sidebar] SuperWeaponSidebar=yes`: that switch lives in `UIMD.INI` and defaults
to `no`. Before launching, add `SuperWeaponSidebar=yes` to the existing
`[Sidebar]` section in your `UIMD.INI` (create that section only if the file has
none), and do not add a second `[Sidebar]` section:

```ini
[Sidebar]
SuperWeaponSidebar=yes
```

`SuperWeaponSidebar.CameoHeight=48`, `Max=0` and `MaxColumns=` may stay at their
defaults. With the four cameos here the default layout keeps them in one column,
which makes the positional `FireTacticalSW1..4` commands easy to check.

## Run it

```powershell
python -m tools.run_test_map sw-sidebar --interactive
```

The entry sets `spawn_units=""`: the map already carries its MCV and engineers,
so the stock preview force is not added.

For a headless load check:

```powershell
python -m tools.run_test_map sw-sidebar --ticks 1
```

The entry adds `--houses 2 --units 0`, so the two starts still have houses but
the scene objects are not buried under a scale army.

## Scene

The map is 80x80 battlefield cells on a 160x160 terrain grid, with two starts.
Start 0 is `(60,100)`; the camera opens there through `[Basic] HomeCell=0`.

| Object | Owner | Type | Cell | Purpose |
| --- | --- | --- | --- | --- |
| MCV | `<human player>` | `AMCV` | `(54,100)` | keeps the match alive |
| engineer 0 | `<human player>` | `ENGINEER` | `(70,104)` | capture Chronosphere |
| engineer 1 | `<human player>` | `ENGINEER` | `(74,100)` | capture Weather Control |
| engineer 2 | `<human player>` | `ENGINEER` | `(74,108)` | capture Iron Curtain |
| engineer 3 | `<human player>` | `ENGINEER` | `(68,96)` | capture Genetic Mutator |
| engineer 4 | `<human player>` | `ENGINEER` | `(64,104)` | capture power plant |
| engineer 5 | `<human player>` | `ENGINEER` | `(78,96)` | capture power plant |
| Chronosphere | `Neutral` | `GACSPH` | `(70,100)` | `Chronosphere` cameo |
| Weather Control | `Neutral` | `GAWEAT` | `(74,96)` | Weather Control cameo |
| Iron Curtain | `Neutral` | `NAIRON` | `(74,104)` | Iron Curtain cameo |
| Genetic Mutator | `Neutral` | `YAGNTC` | `(68,92)` | Genetic Mutator cameo |
| power plant | `Neutral` | `GAPOWR` | `(64,108)` | clears superweapon hold |
| power plant | `Neutral` | `GAPOWR` | `(78,92)` | clears superweapon hold |

The four superweapon buildings are neutral because player-authored buildings
skip map spawn. The engineers are player-owned units, so they can be ordered to
capture. `[GACSPH]`, `[GAWEAT]`, `[NAIRON]` and `[YAGNTC]` set
`Capturable=true`; `[GAPOWR] Power=1000` gives the two plants enough output for
the four superweapons in this scene.

## Rules

```ini
[General]
Phobos=yes

[GlobalControls]
ToggleSuperWeaponSidebarKeyEnabled=yes
SuperWeaponSidebarKeysEnabled=yes

[AudioVisual]
SuperWeaponSidebar.AllowByDefault=yes
```

`AllowByDefault=yes` makes the four stock superweapons eligible without adding
per-type `SuperWeaponSidebar.Allow=yes` entries. The two global controls expose
the toggle command and the positional fire commands for this test.

## Expected result

1. Capture both `GAPOWR` and all four superweapon buildings with the six
   engineers.
2. Wait for the superweapons to charge. The left edge should show four cameos
   in one column, with the ordinary right-sidebar cameos also present until the
   column takes them.
3. Click the collapse button: the column should shrink to the expand button;
   click it again to restore the column.
4. With `SuperWeaponSidebarKeysEnabled=yes`, press `1` through `4` to fire the
   first four positional commands. Assigning a key replaces the ready text on
   the cameo.
5. Save the game with the column collapsed, load it, and confirm the collapsed
   state is restored. A save made before the collapse flag existed starts
   expanded; the migration fixture covers that case.

## Limits

- This is an observation scene, not an automated pixel assertion. The committed
  map is checked byte-for-byte against its generator; sidebar membership,
  geometry, input, and save/restore are covered by the Rust tests.
- The UIMD switch is external to the map, so the scene cannot enable the sidebar
  by itself. A run without the `[Sidebar] SuperWeaponSidebar=yes` entry shows the
  normal right sidebar only.
- Capture is manual. The map does not force ownership or charge the
  superweapons, and the two power plants are the scene's only power source.
- The second start is empty; `--houses 2 --units 0` gives it a computer house
  for the headless load path without adding an army.
