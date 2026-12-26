#!/usr/bin/env python3
"""Write a flat square TEMPERATE map for sim-bench scale runs, using only stdlib.

Usage:
    python -m tools.scale_map target/scale/flat500.map
    python -m tools.scale_map target/scale/flat200.map --size 100
    python -m tools.scale_map target/scale/match500.map --starts 30
    python -m tools.scale_map target/scale/battle30.map --starts 30 --battle

`--size N` writes `Size=0,0,N,N`. Its diamond spans 2N cells on each of the
rx and ry axes, so the default N=250 is a 500x500-cell map. gamemd's cell
array is 512 wide, which bounds N at 256. Every cell is clear level ground.
Larger maps automatically select the extended 1024-cell array (maximum N=500,
whose cells the y*1000+x [Terrain] and [Waypoints] keys can still name).
For example --size 500 writes a literal Size=0,0,500,500 map.

Without `--starts`, the eight start waypoints sit on a ring and the map has no
overlays or terrain objects: sim-bench's march scenario adds its own houses.

`--starts N` writes the map for sim-bench's match scenario instead: N start
waypoints on a grid across the diamond, an ore field beside each start, and
clumps of trees between the starts. Above eight starts it also
writes `[Basic] MaxPlayers=N`, so the lobby seats a player at each. A fixed seed places the ore and trees, so
the same arguments always write the same map.

`--battle` (with `--starts`) also writes the scale battle: a few Rules keys,
more waypoints, and the teams, scripts, triggers and Tags that give every
start's house an army, send its squads to patrol the fronts it shares with its
neighbours and replace them as they fall (see `tools.scale_battle`).
`--battle N` fields N units a house instead of that module's UNITS_PER_HOUSE.

`--ore-fields N` rings each start with N fields instead of one, spread evenly
round it, and `--ore-radius R` sets a field's radius in cells; both leave a
field where the committed maps have it when left alone. A crowded map wants
more: 169 starts on `--size 500` hold 94 ore cells each with one field and 458
with `--ore-fields 3 --ore-radius 7`.

`--airstrike` (with exactly two starts) writes the Phobos airstrike-colour
scene: one human Boris and MCV, one neutral construction yard, and map-level
`[AudioVisual]`/`[BORIS]` colour overrides. Its committed entry is
`tests/maps/airstrike.map`; see `tests/maps/airstrike.md`.

`--radiation` (with exactly two starts) writes the Phobos multi-radiation-type
scene: a green Desolator variant on the stock weapon plus blue, violet and amber
variants, each bound to a different `[RadiationTypes]` entry, with overlapping
fields, a detonating site warhead and high-strength neutral targets. Its
committed entry is `tests/maps/radiation.map`; see `tests/maps/radiation.md`.

`--sw-sidebar` (with exactly two starts) writes the Phobos superweapon-sidebar
scene: a human MCV and six engineers beside four neutral superweapon buildings
and two power plants, with map-level Phobos and sidebar rules. The UIMD switch
stays local; see `tests/maps/sw-sidebar.md`.

`--ore-spawners` (with exactly two starts) writes the Phobos ore-spawner scene:
three Tiberium-tree types on the same row, one stock control, one custom gem
field, and one cell-suppressed particle. Its committed entry is
`tests/maps/phobos-ore-spawners.map`; see `tests/maps/phobos-ore-spawners.md`.

`--power-plant-enhancers` (with exactly two starts) writes the Phobos
power-plant-enhancer scene: a human MCV and four engineers beside one neutral
power plant and three neutral pillboxes that name it as their
`PowerPlantEnhancer.PowerPlants`, with `Amount`, `Factor` and `MaxCount` keys.
Capturing them shows the output steps; see
`tests/maps/phobos-power-plant-enhancer.md`.

`--airburst-splits` (with exactly two starts) writes the Phobos airburst and
split scene: a human MCV, one Grizzly firing a `Splits=yes` projectile and one
IFV firing an `Airburst=yes` projectile, each beside a high-strength Neutral
target. The parent projectile uses the Dreadnought missile voxel (`DMISL`) and
the child is a Kirov bomb (`ZBOMB`) with an elite Kirov (`KTSTLEXP`) explosion;
see `tests/maps/phobos-airburst-splits.md`.

`--dropship` (with exactly two starts) writes the Tiberian Sun dropship
loadout scene: `[Basic] StartingDropships=2` with a short unit list, its
maximums and a separate budget, one `IsDropship=yes` aircraft, its team and two
timed reinforcement triggers. Its committed entry is `tests/maps/dropship.map`;
see `tests/maps/dropship.md` and `docs/en/dropship-loadout.md`.
"""

import argparse
import math
import random
import struct
from pathlib import Path

from tools.render_depth_fixture import pack_lcw, pack_lzo
from tools.scale_battle import LANE_SPREAD, SQUADS_PER_WAVE, UNITS_PER_HOUSE, battle_sections

CLEAR_TILE = 0
# TIB01..TIB20, the ore overlays: their positions in the retail [OverlayTypes] list.
ORE_OVERLAYS = range(102, 122)
# Ore growth stages run 0..11 in [OverlayDataPack].
ORE_DENSITIES = range(3, 12)
# TEMPERATE trees, all 1x1 in the retail artmd.ini.
TREES = [f'TREE{n:02}' for n in range(1, 21)]
CELL_ARRAY_WIDTH = 512
# Match starts at least this many cells apart. sim-bench builds a base about
# 11 cells across around each start; a field a third of this out, a tenth of it
# wide, keeps its near edge 12 cells from the start, and the trees stay
# 0.42 of it away.
MIN_PITCH = 52


def in_diamond(size: int, x: int, y: int) -> bool:
    # The Size=0,0,N,N diamond (see render_depth_fixture's N=48 map).
    return size < x + y <= 3 * size and abs(x - y) < size


def ring_starts(size: int) -> list[tuple[int, int]]:
    starts = []
    for index in range(8):
        angle = 2 * math.pi * index / 8
        # Screen-aligned ring: u = rx - ry, v = rx + ry around the centre.
        u = round(0.7 * size * math.cos(angle))
        v = 2 * size + round(0.7 * size * math.sin(angle))
        starts.append(((v + u) // 2, (v - u) // 2))
    return starts


def grid_starts(size: int, count: int) -> tuple[list[tuple[int, int]], float]:
    """Starts at the centres of a near-square grid over the diamond, and the
    grid's smaller pitch in cells.

    In screen-aligned (u, v) = (rx - ry, rx + ry) space the diamond is the
    rectangle |u| < size, size < v <= 3 size, so the grid is laid out there.
    """
    columns = math.ceil(math.sqrt(count))
    rows = math.ceil(count / columns)
    u_pitch, v_pitch = 2 * size / columns, 2 * size / rows
    starts = []
    for index in range(count):
        row, column = divmod(index, columns)
        u = round(-size + (column + 0.5) * u_pitch)
        v = round(size + (row + 0.5) * v_pitch)
        # rx and ry are whole cells only when u and v share their parity.
        v += (u + v) % 2
        starts.append(((v + u) // 2, (v - u) // 2))
    # One step in u or in v moves 1/sqrt(2) of a cell along each axis.
    return starts, min(u_pitch, v_pitch) / math.sqrt(2)


def match_layout(
    size: int,
    starts: list[tuple[int, int]],
    pitch: float,
    *,
    ore_fields: int = 1,
    ore_radius: float | None = None,
):
    """Ore cells {(rx, ry): (overlay, density)} and tree cells {(rx, ry): name}.

    `ore_fields` fields ring each start, the first a third of the pitch south
    of it on screen (+v) as the committed maps have it; extra fields sit at
    equal angles round the same distance. `ore_radius` overrides the field's
    own radius, which is a tenth of the pitch by default.
    """
    rng = random.Random(0x5CA1E)
    ore = {}
    # Each field lies a third of the pitch from its start, clear of the base
    # sim-bench builds around the start.
    offset, radius = pitch / 3, ore_radius if ore_radius is not None else max(2.0, pitch / 10)
    for rx, ry in starts:
        centres = []
        if ore_fields == 1:
            # The committed maps' single field: due south, offset/√2 per axis.
            centres.append((rx + offset / math.sqrt(2), ry + offset / math.sqrt(2)))
        else:
            for field in range(ore_fields):
                angle = math.pi / 2 + 2 * math.pi * field / ore_fields
                dv, du = offset * math.sin(angle), offset * math.cos(angle)
                centres.append((rx + (dv + du) / 2, ry + (dv - du) / 2))
        reach = math.ceil(radius)
        for centre in centres:
            for y in range(int(centre[1]) - reach, int(centre[1]) + reach + 2):
                for x in range(int(centre[0]) - reach, int(centre[0]) + reach + 2):
                    if in_diamond(size, x, y) and math.dist((x, y), centre) <= radius:
                        ore[(x, y)] = (rng.choice(ORE_OVERLAYS), rng.choice(ORE_DENSITIES))
    trees = {}
    # Clumps on a coarse lattice, kept off the bases and armies around each
    # start and off the ore and the cells beside it.
    clear = 0.42 * pitch
    step = max(4, round(pitch / 7))
    for cy in range(step // 2, 2 * size, step):
        for cx in range(step // 2, 2 * size, step):
            if not in_diamond(size, cx, cy) or rng.random() >= 0.35:
                continue
            spread = rng.choice((1, 1.5, 2))
            for y in range(cy - 2, cy + 3):
                for x in range(cx - 2, cx + 3):
                    if (
                        in_diamond(size, x, y)
                        and math.dist((x, y), (cx, cy)) <= spread
                        and all(math.dist((x, y), start) > clear for start in starts)
                        and not any((x + dx, y + dy) in ore for dx in (-1, 0, 1) for dy in (-1, 0, 1))
                    ):
                        trees[(x, y)] = rng.choice(TREES)
    return ore, trees


def radiation_deso_variant(name: str, secondary: str, label: str) -> str:
    """A Desolator-shaped infantry whose deploy weapon binds one RadType."""
    return f'''
[{name}]
UIName=Name:DESO
Name={label}
Image=DESO
Category=Soldier
Primary=RadBeamWeapon
Secondary={secondary}
Prerequisite=NAHAND,RADAR
CrushSound=InfantrySquish
Strength=150
Armor=plate
TechLevel=8
Pip=red
Sight=6
Speed=4
Owner=Americans
Cost=600
Soylent=300
Points=30
IsSelectableCombatant=yes
VoiceSelect=DesolatorSelect
VoiceMove=DesolatorMove
VoiceAttack=DesolatorAttackCommand
VoiceFeedback=
VoiceSpecialAttack=DesolatorMove
DieSound=DesolatorDie
Locomotor={{4A582744-9839-11d1-B709-00A024DDAFD1}}
PhysicalSize=1
MovementZone=Infantry
ThreatPosed=20
Deployer=yes
DeployFire=yes
ImmuneToRadiation=yes
Bombable=yes
AllowedToStartInMultiplayer=yes
VeteranAbilities=STRONGER,FIREPOWER,ROF,SIGHT,FASTER
EliteAbilities=SELF_HEAL,STRONGER,FIREPOWER,ROF
Size=1
Fearless=yes
SelfHealing=yes
Crushable=no
'''


def build_map(
    size: int,
    starts: int | None = None,
    *,
    cell_array_width: int | None = None,
    ore_fields: int = 1,
    ore_radius: float | None = None,
    battle: int | None = None,
    lane_spread: int = LANE_SPREAD,
    squads_per_wave: int = SQUADS_PER_WAVE,
    airstrike: bool = False,
    radiation: bool = False,
    sw_sidebar: bool = False,
    ore_spawners: bool = False,
    power_plant_enhancers: bool = False,
    airburst_splits: bool = False,
    dropship: bool = False,
) -> str:
    if cell_array_width is None:
        cell_array_width = 512 if size <= 256 else 1024
    # [Terrain] and [Waypoints] keys are y*1000+x, so x must stay below 1000.
    if cell_array_width not in (512, 1024) or not 16 <= size <= min(cell_array_width // 2, 500):
        raise ValueError('size must fit inside half the selected 512 or 1024 cell array, '
                         'and at most 500 for y*1000+x cell keys')
    if starts is not None and starts < 2:
        raise ValueError('a match needs at least two starts')
    if battle is not None and starts is None:
        raise ValueError('a battle needs the match map: give starts')
    if airstrike and starts != 2:
        raise ValueError('an airstrike map needs exactly two starts')
    if airstrike and battle is not None:
        raise ValueError('an airstrike map cannot also be a battle')
    if radiation and starts != 2:
        raise ValueError('a radiation map needs exactly two starts')
    if radiation and battle is not None:
        raise ValueError('a radiation map cannot also be a battle')
    if radiation and airstrike:
        raise ValueError('a radiation map cannot also be an airstrike map')
    if sw_sidebar and starts != 2:
        raise ValueError('a superweapon-sidebar map needs exactly two starts')
    if sw_sidebar and (battle is not None or airstrike or radiation):
        raise ValueError('a superweapon-sidebar map cannot also be a battle or colour scene')
    if ore_spawners and starts != 2:
        raise ValueError('an ore-spawner map needs exactly two starts')
    if ore_spawners and (battle is not None or airstrike or radiation or sw_sidebar
                         or power_plant_enhancers):
        raise ValueError('an ore-spawner map cannot also be a battle or other scene')
    if power_plant_enhancers and starts != 2:
        raise ValueError('a power-plant-enhancer map needs exactly two starts')
    if power_plant_enhancers and (battle is not None or airstrike or radiation or sw_sidebar
                                  or ore_spawners):
        raise ValueError('a power-plant-enhancer map cannot also be a battle or colour scene')
    if airburst_splits and starts != 2:
        raise ValueError('an airburst-splits map needs exactly two starts')
    if airburst_splits and (battle is not None or airstrike or radiation or sw_sidebar
                            or ore_spawners or power_plant_enhancers):
        raise ValueError('an airburst-splits map cannot also be another scene')
    if airburst_splits and dropship:
        raise ValueError('an airburst-splits map and a dropship map cannot both be specified')
    if dropship and starts != 2:
        raise ValueError('a dropship map needs exactly two starts')
    if dropship and (battle is not None or airstrike or radiation or sw_sidebar
                     or ore_spawners or power_plant_enhancers or airburst_splits):
        raise ValueError('a dropship map cannot also be another scene')
    cells = bytearray()
    for y in range(1, 2 * size):
        for x in range(1, 2 * size):
            if in_diamond(size, x, y):
                cells += struct.pack('<hHiBBB', x, y, CLEAR_TILE, 0, 0, 0)
    overlay = bytearray(b'\xff' * cell_array_width * cell_array_width)
    overlay_data = bytearray(cell_array_width * cell_array_width)
    terrain = ''
    battle_waypoints, battle_text = {}, ''
    if starts is None:
        start_cells = ring_starts(size)
        name = f'Scale Flat {2 * size}x{2 * size}'
    else:
        start_cells, pitch = grid_starts(size, starts)
        if pitch < MIN_PITCH:
            raise ValueError(f'{starts} starts on size {size} are {pitch:.1f} cells apart; '
                             f'a match base needs {MIN_PITCH}')
        ore, trees = match_layout(size, start_cells, pitch, ore_fields=ore_fields, ore_radius=ore_radius)
        airburst_units = ()
        if airburst_splits:
            sx, sy = start_cells[0]
            airburst_units = (
                ('<human player>', 'AMCV', sx - 6, sy),
                ('<human player>', 'MTNK', sx, sy + 2),
                ('Neutral', 'HTNK', sx + 4, sy + 2),
                ('<human player>', 'FV', sx, sy + 7),
                ('Neutral', 'HTNK', sx + 4, sy + 7),
            )
            if not all(in_diamond(size, x, y) for _, _, x, y in airburst_units):
                raise ValueError('an airburst-splits scene needs clear cells beside start 0')
            # Keep the observation lanes free of ore and trees; the map's
            # deterministic decoration would otherwise hide the impact cells.
            for _, _, x, y in airburst_units:
                ore.pop((x, y), None)
                trees.pop((x, y), None)
            keepalive = (sx + 12, sy + 20)
            if not in_diamond(size, *keepalive):
                raise ValueError('the airburst-splits keepalive building needs a clear cell')
            ore.pop(keepalive, None)
            trees.pop(keepalive, None)
            yard = (sx, sy - 10)
            ore.pop(yard, None)
            trees.pop(yard, None)
        for (x, y), (kind, density) in ore.items():
            overlay[y * cell_array_width + x] = kind
            overlay_data[y * cell_array_width + x] = density
        terrain = '\n[Terrain]\n' + ''.join(
            f'{y * 1000 + x}={tree}\n' for (x, y), tree in sorted(trees.items(), key=lambda item: (item[0][1], item[0][0]))
        )
        name = f'Scale Match {2 * size}x{2 * size} {starts} starts'
        if battle is not None:
            battle_waypoints, battle_text = battle_sections(
                size, start_cells, set(ore) | set(trees), battle,
                lane_spread=lane_spread, squads_per_wave=squads_per_wave)
            battle_text = '\n' + battle_text
            name = f'Scale Battle {2 * size}x{2 * size} {starts} starts'
    airstrike_text = ''
    home_cell = ''
    if airstrike:
        sx, sy = start_cells[0]
        if not all(in_diamond(size, x, sy) for x in (sx - 6, sx + 6)):
            raise ValueError('airstrike scene needs six clear cells on both sides of start 0')
        name = 'VERA Airstrike Flare Test'
        home_cell = 'HomeCell=0\n'
        airstrike_text = f'''
[Header]
Width={2 * size}
Height={2 * size}
StartX={sx}
StartY={sy}
NumberStartingPoints=2

[General]
Phobos=yes

[AudioVisual]
AirstrikeLineColor=0,200,0
AirstrikeLineZAdjust=-8

[BORIS]
AirstrikeLineColor=0,96,255
LaserTargetColor=1

[Structures]
0=Neutral,GACNST,256,{sx + 6},{sy},64,None,1,0,1,0,0,None,None,None,0,0

[Units]
0=<human player>,AMCV,256,{sx - 6},{sy},64,Guard,None,0,-1,0,-1,1,0

[Infantry]
0=<human player>,BORIS,256,{sx},{sy},0,Guard,None,0,-1,0,1,0
'''
    radiation_text = ''
    if radiation:
        sx, sy = start_cells[0]
        if not all(in_diamond(size, x, sy) for x in (sx - 6, sx + 18)):
            raise ValueError('radiation scene needs eighteen cells on the right of start 0')
        name = 'VERA Radiation Types Test'
        home_cell = 'HomeCell=0\n'
        variants = ''.join(
            radiation_deso_variant(name, weapon, label)
            for name, weapon, label in (
                ('RADGREEN_DESO', 'RadEruptionWeapon', 'Green Radiation Desolator'),
                ('RADBLUE_DESO', 'RadEruptionWeaponBlue', 'Blue Radiation Desolator'),
                ('RADVIOLET_DESO', 'RadEruptionWeaponViolet', 'Violet Radiation Desolator'),
                ('RADAMBER_DESO', 'RadEruptionWeaponAmber', 'Amber Radiation Desolator'),
            )
        )
        radiation_text = f'''
[Header]
Width={2 * size}
Height={2 * size}
StartX={sx}
StartY={sy}
NumberStartingPoints=2

[General]
Phobos=yes

[Structures]
0=Neutral,GAPOWR,256,{sx},{sy - 4},64,None,1,0,1,0,0,None,None,None,0,0
1=Neutral,GAPOWR,256,{sx + 6},{sy - 4},64,None,1,0,1,0,0,None,None,None,0,0
2=Neutral,GAPOWR,256,{sx + 12},{sy - 6},64,None,1,0,1,0,0,None,None,None,0,0
3=Neutral,GAPOWR,256,{sx + 12},{sy + 2},64,None,1,0,1,0,0,None,None,None,0,0

[Units]
0=<human player>,AMCV,256,{sx - 6},{sy},64,Guard,None,0,-1,0,-1,1,0

[Infantry]
0=<human player>,RADGREEN_DESO,256,{sx},{sy},0,Guard,None,0,-1,0,1,0
1=<human player>,RADBLUE_DESO,256,{sx + 6},{sy - 2},0,Guard,None,0,-1,0,1,0
2=<human player>,RADBLUE_DESO,256,{sx + 6},{sy + 2},0,Guard,None,0,-1,0,1,0
3=<human player>,RADVIOLET_DESO,256,{sx + 12},{sy - 4},0,Guard,None,0,-1,0,1,0
4=<human player>,RADAMBER_DESO,256,{sx + 12},{sy + 4},0,Guard,None,0,-1,0,1,0
5=<human player>,E1,256,{sx + 3},{sy},0,Guard,None,0,-1,0,1,0
6=<human player>,E1,256,{sx + 6},{sy},0,Guard,None,0,-1,0,1,0
7=<human player>,E1,256,{sx + 14},{sy},0,Guard,None,0,-1,0,1,0
8=<human player>,E1,256,{sx + 10},{sy + 2},0,Guard,None,0,-1,0,1,0

[Radiation]
UseGlobalRadApplicationDelay=no
RadApplicationDelay.Building=6

[RadiationTypes]
0=RADBLUE
1=RADVIOLET
2=RADAMBER

[RADBLUE]
RadDurationMultiple=3
RadApplicationDelay=24
RadApplicationDelay.Building=6
RadLevelMax=400
RadLevelDelay=75
RadLightDelay=75
RadLevelFactor=0.15
RadLightFactor=0.1
RadTintFactor=1.0
RadColor=0,128,255
RadSiteWarhead=RadSite
RadHasOwner=no
RadHasInvoker=no

[RADVIOLET]
RadDurationMultiple=8
RadApplicationDelay=32
RadApplicationDelay.Building=6
RadLevelMax=900
RadLevelDelay=60
RadLightDelay=60
RadLevelFactor=0.25
RadLightFactor=0.1
RadTintFactor=1.0
RadColor=255,0,255
RadSiteWarhead=RadDetonateWarhead
RadSiteWarhead.Detonate=yes
RadSiteWarhead.Detonate.Full=no
RadHasOwner=no
RadHasInvoker=no

[RADAMBER]
RadDurationMultiple=2
RadApplicationDelay=8
RadApplicationDelay.Building=6
RadLevelMax=250
RadLevelDelay=120
RadLightDelay=120
RadLevelFactor=0.35
RadLightFactor=0.1
RadTintFactor=1.0
RadColor=255,128,0
RadSiteWarhead=RadSite
RadHasOwner=yes
RadHasInvoker=yes

[WeaponTypes]
1000=RadEruptionWeaponBlue
1001=RadEruptionWeaponViolet
1002=RadEruptionWeaponAmber

[RadEruptionWeaponBlue]
Damage=1
ROF=60
Range=4
Speed=1
AreaFire=yes
FireOnce=no
Projectile=InvisibleLow
Warhead=RadEruptionWarheadBlue
RadLevel=300
RadType=RADBLUE
Report=DesolatorDeploy

[RadEruptionWeaponViolet]
Damage=1
ROF=60
Range=4
Speed=1
AreaFire=yes
FireOnce=no
Projectile=InvisibleLow
Warhead=RadEruptionWarheadViolet
RadLevel=700
RadType=RADVIOLET
Report=DesolatorDeploy

[RadEruptionWeaponAmber]
Damage=1
ROF=60
Range=4
Speed=1
AreaFire=yes
FireOnce=no
Projectile=InvisibleLow
Warhead=RadEruptionWarheadAmber
RadLevel=180
RadType=RADAMBER
Report=DesolatorDeploy

[Warheads]
1000=RadEruptionWarheadBlue
1001=RadEruptionWarheadViolet
1002=RadEruptionWarheadAmber
1003=RadDetonateWarhead

[RadEruptionWarhead]
CellSpread=4

[RadEruptionWarheadBlue]
Verses=100%,100%,100%,20%,10%,10%,0%,0%,0%,100%,100%
InfDeath=7
Radiation=yes
CellSpread=3

[RadEruptionWarheadViolet]
Verses=100%,100%,100%,20%,10%,10%,0%,0%,0%,100%,100%
InfDeath=7
Radiation=yes
CellSpread=5

[RadEruptionWarheadAmber]
Verses=100%,100%,100%,20%,10%,10%,0%,0%,0%,100%,100%
InfDeath=7
Radiation=yes
CellSpread=2

[RadDetonateWarhead]
Verses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%
InfDeath=7
CellSpread=2
PercentAtMax=.5

[InfantryTypes]
999=RADGREEN_DESO
1000=RADBLUE_DESO
1001=RADVIOLET_DESO
1002=RADAMBER_DESO
{variants}
[E1]
Primary=none
Secondary=none
Strength=1000
Armor=none

[GAPOWR]
Strength=100000
'''
    ore_spawners_text = ''
    if ore_spawners:
        sx, sy = start_cells[0]
        placements = (
            (sx + 6, sy, 'TIBTRE01'),
            (sx + 12, sy, 'TIBTRE02'),
            (sx + 18, sy, 'TIBTRE03'),
        )
        if not all(in_diamond(size, x, y) for x, y, _ in placements):
            raise ValueError('ore-spawner scene needs eighteen cells to the right of start 0')
        if any((x, y) in ore or (x, y) in trees for x, y, _ in placements):
            raise ValueError('ore-spawner scene needs clear cells to the right of start 0')
        terrain += ''.join(
            f'{y * 1000 + x}={kind}\n' for x, y, kind in placements
        )
        name = 'VERA Phobos Ore Spawners Test'
        home_cell = 'HomeCell=0\n'
        ore_spawners_text = f'''
[Header]
Width={2 * size}
Height={2 * size}
StartX={sx}
StartY={sy}
NumberStartingPoints=2

[Units]
0=<human player>,AMCV,256,{sx - 6},{sy},64,Guard,None,0,-1,0,-1,1,0

[TIBTRE01]
AnimationRate=2
AnimationProbability=1.0

[TIBTRE02]
AnimationRate=2
AnimationProbability=1.0
SpawnsTiberium.Type=1
SpawnsTiberium.Range=2
SpawnsTiberium.GrowthStage=6,10
SpawnsTiberium.CellsPerAnim=3

[TIBTRE03]
AnimationRate=2
AnimationProbability=1.0
SpawnsTiberium.CellsPerAnim=0
SpawnsTiberium.Particle=SmallGreySmoke
'''
    sidebar_text = ''
    if sw_sidebar:
        sx, sy = start_cells[0]
        placements = (
            ('GACSPH', sx + 10, sy),
            ('GAWEAT', sx + 14, sy - 4),
            ('NAIRON', sx + 14, sy + 4),
            ('YAGNTC', sx + 8, sy - 8),
            ('GAPOWR', sx + 4, sy + 8),
            ('GAPOWR', sx + 18, sy - 8),
        )
        engineers = (
            (sx + 10, sy + 4),
            (sx + 14, sy),
            (sx + 14, sy + 8),
            (sx + 8, sy - 4),
            (sx + 4, sy + 4),
            (sx + 18, sy - 4),
        )
        if not all(in_diamond(size, x, y) for _, x, y in placements):
            raise ValueError('superweapon-sidebar scene needs clear cells to the right of start 0')
        if not all(in_diamond(size, x, y) for x, y in engineers):
            raise ValueError('superweapon-sidebar engineers need clear cells beside the buildings')
        name = 'VERA SuperWeapon Sidebar Test'
        home_cell = 'HomeCell=0\n'
        sidebar_text = f'''
[Header]
Width={2 * size}
Height={2 * size}
StartX={sx}
StartY={sy}
NumberStartingPoints=2

[General]
Phobos=yes

[GlobalControls]
ToggleSuperWeaponSidebarKeyEnabled=yes
SuperWeaponSidebarKeysEnabled=yes

[AudioVisual]
SuperWeaponSidebar.AllowByDefault=yes

[Structures]
0=Neutral,GACSPH,256,{sx + 10},{sy},64,None,1,0,1,0,0,None,None,None,0,0
1=Neutral,GAWEAT,256,{sx + 14},{sy - 4},64,None,1,0,1,0,0,None,None,None,0,0
2=Neutral,NAIRON,256,{sx + 14},{sy + 4},64,None,1,0,1,0,0,None,None,None,0,0
3=Neutral,YAGNTC,256,{sx + 8},{sy - 8},64,None,1,0,1,0,0,None,None,None,0,0
4=Neutral,GAPOWR,256,{sx + 4},{sy + 8},64,None,1,0,1,0,0,None,None,None,0,0
5=Neutral,GAPOWR,256,{sx + 18},{sy - 8},64,None,1,0,1,0,0,None,None,None,0,0

[Units]
0=<human player>,AMCV,256,{sx - 6},{sy},64,Guard,None,0,-1,0,-1,1,0

[Infantry]
0=<human player>,ENGINEER,256,{sx + 10},{sy + 4},64,Guard,None,0,-1,0,0,0
1=<human player>,ENGINEER,256,{sx + 14},{sy},64,Guard,None,0,-1,0,0,0
2=<human player>,ENGINEER,256,{sx + 14},{sy + 8},64,Guard,None,0,-1,0,0,0
3=<human player>,ENGINEER,256,{sx + 8},{sy - 4},64,Guard,None,0,-1,0,0,0
4=<human player>,ENGINEER,256,{sx + 4},{sy + 4},64,Guard,None,0,-1,0,0,0
5=<human player>,ENGINEER,256,{sx + 18},{sy - 4},64,Guard,None,0,-1,0,0,0

[GACSPH]
Capturable=true
Strength=100000
[GAWEAT]
Capturable=true
Strength=100000
[NAIRON]
Capturable=true
Strength=100000
[YAGNTC]
Capturable=true
Strength=100000
[GAPOWR]
Capturable=true
Power=1000
Strength=100000
'''
    enhancer_text = ''
    if power_plant_enhancers:
        sx, sy = start_cells[0]
        # One capturable power plant and three capturable pillboxes: the plant
        # proves the base output, the pillboxes name it as their PowerPlants,
        # and MaxCount=2 makes the third one observable as a no-op.
        structures = (
            ('GAPOWR', sx + 4, sy - 2),
            ('GAPILL', sx + 10, sy - 2),
            ('GAPILL', sx + 5, sy + 5),
            ('GAPILL', sx + 9, sy - 7),
        )
        engineers = (
            (sx + 4, sy + 3),
            (sx + 10, sy + 2),
            (sx + 5, sy + 8),
            (sx + 9, sy - 10),
        )
        if not all(in_diamond(size, x, y) for _, x, y in structures):
            raise ValueError('power-plant-enhancer scene needs clear cells to the right of start 0')
        if not all(in_diamond(size, x, y) for x, y in engineers):
            raise ValueError('power-plant-enhancer engineers need clear cells beside the buildings')
        name = 'VERA Power Plant Enhancer Test'
        structure_lines = '\n'.join(
            f'{index}=Neutral,{kind},256,{x},{y},64,None,1,0,1,0,0,None,None,None,0,0'
            for index, (kind, x, y) in enumerate(structures))
        engineer_lines = '\n'.join(
            f'{index}=<human player>,ENGINEER,256,{x},{y},64,Guard,None,0,-1,0,0,0'
            for index, (x, y) in enumerate(engineers))
        enhancer_text = f'''
[Header]
Width={2 * size}
Height={2 * size}
StartX={sx}
StartY={sy}
NumberStartingPoints=2

[AudioVisual]
ShowPowerPlantEnhancerRange=yes

[Structures]
{structure_lines}

[Units]
0=<human player>,AMCV,256,{sx - 6},{sy},64,Guard,None,0,-1,0,-1,1,0

[Infantry]
{engineer_lines}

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
'''
    dropship_text, basic_extra = '', ''
    if dropship:
        sx, sy = start_cells[0]
        # Each start gets its own team, landing six cells right of that start:
        # a skirmish or online match seats either player at either start.
        # Action 7 creates the team at its TeamType waypoint, so both come in
        # from the neutral top edge (waypoint 10), never over a base. Waypoints
        # 0-7 are start positions, so the scene's own cells are 8 and up.
        landings = [(x + 6, y) for x, y in start_cells]
        entry = ((size + 4) // 2, (size + 4) // 2)
        if not all(in_diamond(size, *cell) for cell in [*landings, entry]):
            raise ValueError('dropship scene needs six clear cells right of each start')
        name = 'VERA Dropship Loadout Test'
        home_cell = 'HomeCell=0\n'
        battle_waypoints = {8: landings[0], 9: landings[1], 10: entry}
        basic_extra = ('StartingDropships=2\n'
                       'AllowableUnits=E1,E2,GGI,MTNK,HTNK,FV\n'
                       'AllowableUnitMaximums=3,3,2\n'
                       'DropshipLoadout.Money=6000\n')
        dropship_text = f'''
[Header]
Width={2 * size}
Height={2 * size}
StartX={sx}
StartY={sy}
NumberStartingPoints=2

[Units]
0=<human player>,AMCV,256,{sx - 6},{sy},64,Guard,None,0,-1,0,-1,1,0

[AircraftTypes]
90=VDROP

[VDROP]
Name=Dropship
Image=SHAD
Strength=600
Armor=heavy
Speed=14
Passengers=5
SizeLimit=20
IsDropship=yes
Landable=yes
MovementZone=Fly
Locomotor={{4A582746-9839-11D1-B709-00A024DDAFD1}}
PipScale=Passengers
TechLevel=-1
Cost=0

[TaskForces]
0=TFDS

[TFDS]
Name=Dropship
0=1,VDROP

[ScriptTypes]
0=SCDS
1=SCDB

[SCDS]
Name=Dropship landing A
0=3,8
1=8,8

[SCDB]
Name=Dropship landing B
0=3,9
1=8,9

[TeamTypes]
0=TTDS
1=TTDB

[TTDS]
Name=Dropship A
House=<Player @ A>
TaskForce=TFDS
Script=SCDS
Waypoint=K
Max=5
Priority=5
TransportsReturnOnUnload=yes

[TTDB]
Name=Dropship B
House=<Player @ B>
TaskForce=TFDS
Script=SCDB
Waypoint=K
Max=5
Priority=5
TransportsReturnOnUnload=yes

[Triggers]
RDS1=X,<none>,Dropship 1,0,1,1,1,0
RDS2=X,<none>,Dropship 2,0,1,1,1,0

[Events]
RDS1=1,13,0,3
RDS2=1,13,0,40

[Actions]
RDS1=2,7,1,TTDS,0,0,0,0,A,7,1,TTDB,0,0,0,0,A
RDS2=2,7,1,TTDS,0,0,0,0,A,7,1,TTDB,0,0,0,0,A

[Tags]
GDS1=0,Dropship 1,RDS1
GDS2=0,Dropship 2,RDS2
'''
    airburst_text = ''
    if airburst_splits:
        sx, sy = start_cells[0]
        unit_lines = '\n'.join(
            f'{index}={owner},{kind},256,{x},{y},64,Guard,None,0,-1,0,-1,1,1'
            for index, (owner, kind, x, y) in enumerate(airburst_units)
        )
        name = 'VERA Phobos Airburst Splits Test'
        home_cell = 'HomeCell=0\n'
        airburst_text = f'''
[Header]
Width={2 * size}
Height={2 * size}
StartX={sx}
StartY={sy}
NumberStartingPoints=2

[General]
Phobos=yes

[Houses]
0=VERA-OBSERVER
1=Neutral

[VERA-OBSERVER]
Country=Americans
PlayerControl=yes
IQ=0
TechLevel=10
Credits=10000
Edge=North
Allies=VERA-OBSERVER

[Neutral]
Country=Neutral
PlayerControl=no
MultiplayPassive=no
IQ=0
TechLevel=0
Credits=0
Edge=North
Allies=Neutral

[Units]
{unit_lines}

[Structures]
0=Neutral,GAPOWR,256,{sx + 12},{sy + 20},0,None,1,0,1,0,0,None,None,None,0,0
1=Neutral,GACNST,256,{sx},{sy - 10},0,None,1,0,1,0,0,None,None,None,0,0

[GAPOWR]
Strength=100000

[GACNST]
Strength=1000000

[MTNK]
Primary=AB_SPLIT_GUN
Strength=3000
Sight=10

[FV]
Primary=AB_AIRBURST_GUN
Strength=3000
Sight=10

[HTNK]
Strength=1000000
Primary=None
Secondary=None

[AB_SPLIT_GUN]
Projectile=AB_SPLIT_SHOT
Warhead=AB_PARENT_WH
Damage=0
Range=9
ROF=180
Speed=12
Anim=GUNFIRE
Bright=yes

[AB_SPLIT_SHOT]
Image=DMISL
ROT=25
Color=Green
VeryHigh=yes
High=yes
Proximity=yes
Ranged=yes
Splits=yes
AirburstWeapon=AB_CHILD_GUN
Cluster=8
AirburstSpread=3.0
Splits.TargetingDistance=5.0
Splits.TargetCellRange=4
Splits.AllowRepeatTargets=no
Splits.UseWeaponTargeting=yes
RetargetSelf=no
AirburstWeapon.HeadToTarget=yes
AirburstWeapon.RadialFireSegments=8
AirburstWeapon.SourceScatterMin=2.0
AirburstWeapon.SourceScatterMax=4.0
SubjectToCliffs=no
SubjectToElevation=no
SubjectToWalls=no

[AB_AIRBURST_GUN]
Projectile=AB_AIRBURST_SHOT
Warhead=AB_PARENT_WH
Damage=0
Range=9
ROF=180
Speed=12
Anim=GUNFIRE
Bright=yes

[AB_AIRBURST_SHOT]
Image=DMISL
ROT=25
Color=Green
Airburst=yes
AirburstWeapon=AB_CHILD_GUN
Cluster=12
Airburst.UseCluster=yes
AirburstSpread=4.0
Airburst.RandomClusters=no
AirburstWeapon.HeadToTarget=yes
AirburstWeapon.RadialFireSegments=8
AirburstWeapon.SourceScatterMin=2.0
AirburstWeapon.SourceScatterMax=4.0
RetargetSelf=no
VeryHigh=yes
High=yes
AA=no
Proximity=yes
Ranged=yes
SubjectToCliffs=no
SubjectToElevation=no
SubjectToWalls=no

[AB_PARENT_WH]
CellSpread=3.0
PercentAtMax=.5
Wall=yes
Wood=yes
Verses=100%,90%,90%,90%,90%,90%,95%,90%,85%,80%,80%
Conventional=yes
Rocker=yes
InfDeath=2
AnimList=brrlexp1
Deform=10%
DeformThreshhold=300
Tiberium=yes
Sparky=no
ProneDamage=70%

[AB_CHILD_GUN]
Projectile=AB_CHILD_SHOT
Warhead=AB_KIROV_3STAR
Damage=1
Range=6
ROF=45
Speed=2
Bright=yes
Report=KirovAttack

[AB_CHILD_SHOT]
Image=ZBOMB
Arm=1
ROT=60
Shadow=no
Proximity=yes
Ranged=yes
SubjectToCliffs=no
SubjectToElevation=no
SubjectToWalls=no

[AB_KIROV_3STAR]
CellSpread=3.0
PercentAtMax=.5
Wall=yes
Wood=yes
Verses=100%,90%,90%,90%,90%,90%,95%,90%,85%,80%,80%
Conventional=yes
Rocker=yes
InfDeath=2
AnimList=KTSTLEXP
Deform=10%
DeformThreshhold=300
Tiberium=yes
Sparky=no
ProneDamage=70%
ShakeXlo=4
ShakeXhi=6
ShakeYlo=4
ShakeYhi=6
WeaponShakeXlo=4
WeaponShakeXhi=6
WeaponShakeYlo=4
WeaponShakeYhi=6
IsLocalShake=yes
'''
    if (cell_array_width > 512 and not airstrike and not radiation and not sw_sidebar
            and not ore_spawners and not power_plant_enhancers and not airburst_splits
            and not dropship):
        name = f'Large Size {size}x{size} - {len(start_cells)} Starts'
    waypoints = '\n'.join(
        f'{index}={ry * 1000 + rx}'
        for index, (rx, ry) in (dict(enumerate(start_cells)) | battle_waypoints).items())
    # VERA's lobby seats more than the eight retail starts only on a map that
    # declares them (`skirmish_player_capacity`: MaxPlayers 9 to 30).
    max_players = f'MaxPlayers={len(start_cells)}\n' if len(start_cells) > 8 else ''
    fog_off = 'FogOfWar=no\n' if airburst_splits else ''
    margin = 4
    return f'''[Basic]
Name={name}
{home_cell}{basic_extra}{max_players}{fog_off}NewINIFormat=4
MultiplayerOnly=1
Official=no

[Map]
Theater=TEMPERATE
Size=0,0,{size},{size}
LocalSize={margin // 2},{margin},{size - margin},{size - 2 * margin}

[Lighting]
Ambient=1.0
Red=1.0
Green=1.0
Blue=1.0
Ground=0.0
Level=0.032

[Waypoints]
{waypoints}
{terrain}
[OverlayPack]
{pack_lcw(bytes(overlay))}

[OverlayDataPack]
{pack_lcw(bytes(overlay_data))}

[IsoMapPack5]
{pack_lzo(bytes(cells))}
{battle_text}{airstrike_text}{radiation_text}{ore_spawners_text}{sidebar_text}{enhancer_text}{airburst_text}{dropship_text}'''


def main() -> None:
    parser = argparse.ArgumentParser(
        description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter,
    )
    parser.add_argument('output', type=Path, help='Map path to write')
    parser.add_argument('--size', type=int, default=250, help='Size= width and height (default 250)')
    parser.add_argument('--starts', type=int, help='Grid starts with ore and trees, for the match scenario')
    parser.add_argument('--battle', type=int, nargs='?', const=UNITS_PER_HOUSE, metavar='UNITS',
                        help=f'with --starts: the scale battle, UNITS a house (default {UNITS_PER_HOUSE})')
    parser.add_argument('--airstrike', action='store_true',
                        help='with exactly two starts: the Phobos airstrike-colour scene')
    parser.add_argument('--radiation', action='store_true',
                        help='with exactly two starts: the Phobos multi-radiation-type scene')
    parser.add_argument('--sw-sidebar', action='store_true',
                        help='with exactly two starts: the Phobos superweapon-sidebar scene')
    parser.add_argument('--ore-spawners', action='store_true',
                        help='with exactly two starts: the Phobos ore-spawner scene')
    parser.add_argument('--power-plant-enhancers', action='store_true',
                        help='with exactly two starts: the Phobos power-plant-enhancer scene')
    parser.add_argument('--airburst-splits', action='store_true',
                        help='with exactly two starts: the Phobos airburst and splits scene')
    parser.add_argument('--dropship', action='store_true',
                        help='with exactly two starts: the dropship loadout scene')
    parser.add_argument('--cell-array-width', type=int, choices=(512, 1024), default=None,
                        help='overlay encoding width (default: select from map Size)')
    parser.add_argument('--ore-fields', type=int, default=1,
                        help='ore fields ringing each start (default 1, as the committed maps)')
    parser.add_argument('--ore-radius', type=float, default=None,
                        help='ore field radius in cells (default: a tenth of the start pitch)')
    args = parser.parse_args()
    if args.battle is not None and args.starts is None:
        parser.error('--battle needs --starts')
    if args.airstrike and args.starts != 2:
        parser.error('--airstrike needs exactly two starts')
    if args.airstrike and args.battle is not None:
        parser.error('--airstrike cannot be combined with --battle')
    if args.radiation and args.starts != 2:
        parser.error('--radiation needs exactly two starts')
    if args.radiation and args.battle is not None:
        parser.error('--radiation cannot be combined with --battle')
    if args.radiation and args.airstrike:
        parser.error('--radiation cannot be combined with --airstrike')
    if args.sw_sidebar and args.starts != 2:
        parser.error('--sw-sidebar needs exactly two starts')
    if args.sw_sidebar and (args.battle is not None or args.airstrike or args.radiation):
        parser.error('--sw-sidebar cannot be combined with --battle or colour scenes')
    if args.ore_spawners and args.starts != 2:
        parser.error('--ore-spawners needs exactly two starts')
    if args.ore_spawners and (
        args.battle is not None or args.airstrike or args.radiation or args.sw_sidebar
        or args.power_plant_enhancers
    ):
        parser.error('--ore-spawners cannot be combined with another scene')
    if args.power_plant_enhancers and args.starts != 2:
        parser.error('--power-plant-enhancers needs exactly two starts')
    if args.power_plant_enhancers and (
            args.battle is not None or args.airstrike or args.radiation or args.sw_sidebar
            or args.ore_spawners):
        parser.error('--power-plant-enhancers cannot be combined with --battle or colour scenes')
    if args.airburst_splits and args.starts != 2:
        parser.error('--airburst-splits needs exactly two starts')
    if args.airburst_splits and (
            args.battle is not None or args.airstrike or args.radiation or args.sw_sidebar
            or args.ore_spawners or args.power_plant_enhancers):
        parser.error('--airburst-splits cannot be combined with another scene')
    if args.airburst_splits and args.dropship:
        parser.error('--airburst-splits and --dropship cannot both be specified')
    if args.dropship and (args.starts != 2 or args.battle is not None or args.airstrike
                          or args.radiation or args.sw_sidebar or args.ore_spawners
                          or args.power_plant_enhancers or args.airburst_splits):
        parser.error('--dropship needs exactly two starts and no other scene')
    args.output.parent.mkdir(parents=True, exist_ok=True)
    # Explicit LF: the map is committed and regenerated byte-identically, so
    # the writer must not follow the host platform's newline translation.
    args.output.write_text(
        build_map(
            args.size,
            args.starts,
            cell_array_width=args.cell_array_width,
            ore_fields=args.ore_fields,
            ore_radius=args.ore_radius,
            battle=args.battle,
            airstrike=args.airstrike,
            radiation=args.radiation,
            sw_sidebar=args.sw_sidebar,
            ore_spawners=args.ore_spawners,
            power_plant_enhancers=args.power_plant_enhancers,
            airburst_splits=args.airburst_splits,
            dropship=args.dropship,
        ),
        encoding='ascii',
        newline='\n',
    )


if __name__ == '__main__':
    main()
