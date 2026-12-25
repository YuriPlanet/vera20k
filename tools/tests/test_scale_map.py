"""Check that the scale map decodes to the full Size diamond with in-map start waypoints."""

import configparser
import math
import unittest

from tools.scale_map import CELL_ARRAY_WIDTH, ORE_OVERLAYS, TREES, build_map, in_diamond
from tools.tests.test_render_depth_fixture import decode_iso_cells, decode_overlay_section, parse_ini


def start_cells(ini):
    return [(value % 1000, value // 1000) for value in map(int, ini['Waypoints'].values())]


class ScaleMapTests(unittest.TestCase):
    def test_small_map_covers_the_size_diamond(self):
        size = 16
        ini = parse_ini(build_map(size))
        self.assertEqual(ini['Map']['Size'], f'0,0,{size},{size}')
        self.assertNotIn('MaxPlayers', ini['Basic'])
        x, y, width, height = map(int, ini['Map']['LocalSize'].split(','))
        self.assertTrue(width > 0 and height > 0)
        cells = decode_iso_cells(ini['IsoMapPack5'])
        # Size=0,0,N,N has 2N-1 diagonal rows of N cells each.
        self.assertEqual(len(cells), (2 * size - 1) * size)
        self.assertTrue(all(value == (0, 0, 0) for value in cells.values()))
        waypoints = set(start_cells(ini))
        self.assertEqual(len(waypoints), 8)
        for waypoint in waypoints:
            self.assertIn(waypoint, cells)
        self.assertNotIn('Terrain', ini)
        self.assertEqual(set(decode_overlay_section(ini['OverlayPack'])), {0xFF})

    def test_size_is_bounded_by_the_playfield_and_the_cell_array(self):
        for size in (15, 501):
            with self.assertRaises(ValueError):
                build_map(size)
        with self.assertRaises(ValueError):
            build_map(500, cell_array_width=512)

    def test_extended_grid_keeps_high_coordinate_overlays_and_literal_map_size(self):
        ini = parse_ini(build_map(500, 30))
        self.assertEqual(ini['Map']['Size'], '0,0,500,500')
        cells = decode_iso_cells(ini['IsoMapPack5'])
        self.assertEqual(len(cells), 499500)
        self.assertIn((749, 750), cells)
        homes = start_cells(ini)
        self.assertEqual(len(set(homes)), 30)
        self.assertEqual(ini['Basic']['MaxPlayers'], '30')
        self.assertTrue(all(home in cells for home in homes))
        overlay = decode_overlay_section(ini['OverlayPack'])
        self.assertEqual(len(overlay), 1024 * 1024)
        self.assertTrue(any(kind != 255 and index // 1024 > 512 for index, kind in enumerate(overlay)))

    def test_match_map_gives_each_start_its_own_ore_and_keeps_trees_off_the_bases(self):
        size, starts = 128, 9
        text = build_map(size, starts)
        self.assertEqual(text, build_map(size, starts), 'a fixed seed writes the same map')
        ini = parse_ini(text)
        cells = decode_iso_cells(ini['IsoMapPack5'])
        homes = start_cells(ini)
        self.assertEqual(len(set(homes)), starts)
        self.assertTrue(all(home in cells for home in homes))
        overlay = decode_overlay_section(ini['OverlayPack'])
        density = decode_overlay_section(ini['OverlayDataPack'])
        ore = {
            (index % CELL_ARRAY_WIDTH, index // CELL_ARRAY_WIDTH): (kind, density[index])
            for index, kind in enumerate(overlay)
            if kind != 0xFF
        }
        self.assertTrue(all(kind in ORE_OVERLAYS and level <= 11 for kind, level in ore.values()))
        self.assertTrue(all(cell in cells for cell in ore))
        pitch = min(math.dist(a, b) for a in homes for b in homes if a != b)
        for home in homes:
            nearest = min(math.dist(home, cell) for cell in ore)
            # Its field is clear of the base, and nearer than any other start.
            self.assertGreater(nearest, 0.2 * pitch)
            self.assertLess(nearest, 0.5 * pitch)
        trees = {(int(key) % 1000, int(key) // 1000): name for key, name in ini['Terrain'].items()}
        self.assertTrue(trees)
        self.assertTrue(all(name in TREES and in_diamond(size, *cell) for cell, name in trees.items()))
        self.assertFalse(set(trees) & set(ore))
        self.assertGreater(min(math.dist(home, cell) for home in homes for cell in trees), 0.4 * pitch)

    def test_dropship_map_lands_each_start_beside_its_own_base_from_away(self):
        # A skirmish seats either player at either start, so each start needs
        # its own team; action 7 creates the team at its TeamType waypoint, so
        # that waypoint must be nearer no base than the landing is to its own.
        ini = configparser.ConfigParser(strict=False, interpolation=None)
        ini.optionxform = str
        ini.read_string(build_map(80, 2, dropship=True))
        cell = lambda index: divmod(int(ini['Waypoints'][str(index)]), 1000)[::-1]
        dist = lambda a, b: max(abs(a[0] - b[0]), abs(a[1] - b[1]))
        starts = {'A': cell(0), 'B': cell(1)}
        # Waypoints 0-7 are start positions: the scene's own cells must not add starts.
        self.assertEqual([int(i) for i in ini['Waypoints'] if int(i) < 8], [0, 1])
        teams = {ini[t]['House']: ini[t] for t in ini['TeamTypes'].values()}
        self.assertEqual(set(teams), {'<Player @ A>', '<Player @ B>'})
        for slot, start in starts.items():
            team = teams[f'<Player @ {slot}>']
            spawn = cell(ord(team['Waypoint']) - ord('A'))
            landing = cell(int(ini[team['Script']]['0'].split(',')[1]))
            self.assertLessEqual(dist(landing, start), 6, slot)
            for other in starts.values():
                self.assertGreater(dist(spawn, other), 20, slot)
            self.assertTrue(any(f',{team.name},' in action for action in ini['Actions'].values()), slot)

    def test_match_map_needs_two_starts_far_enough_apart_for_their_bases(self):
        for size, starts in ((128, 1), (250, 64)):
            with self.assertRaises(ValueError):
                build_map(size, starts)

    def test_sidebar_scene_places_four_superweapons_and_six_engineers(self):
        ini = parse_ini(build_map(80, 2, sw_sidebar=True))
        structures = [
            value.split(',') for value in ini['Structures'].values()
        ]
        self.assertEqual(
            [fields[1] for fields in structures],
            ['GACSPH', 'GAWEAT', 'NAIRON', 'YAGNTC', 'GAPOWR', 'GAPOWR'],
        )
        self.assertEqual(len(ini['Infantry']), 6)
        self.assertEqual(ini['Basic']['HomeCell'], '0')
        self.assertEqual(ini['General']['Phobos'], 'yes')
        self.assertEqual(ini['GlobalControls']['SuperWeaponSidebarKeysEnabled'], 'yes')
        self.assertEqual(ini['AudioVisual']['SuperWeaponSidebar.AllowByDefault'], 'yes')

    def test_airburst_split_scene_keeps_both_lanes_and_child_weapon(self):
        ini = parse_ini(build_map(80, 2, airburst_splits=True))
        units = [value.split(',') for value in ini['Units'].values()]
        self.assertEqual(len(units), 5)
        self.assertEqual(units[0][0], '<human player>')
        self.assertEqual(units[0][1], 'AMCV')
        self.assertEqual(units[1][1], 'MTNK')
        self.assertEqual(units[2][0], 'Neutral')
        self.assertEqual(units[2][1], 'HTNK')
        self.assertEqual(units[3][1], 'FV')
        self.assertEqual(units[4][1], 'HTNK')
        self.assertEqual(ini['Basic']['HomeCell'], '0')
        self.assertEqual(ini['Basic']['FogOfWar'], 'no')
        self.assertEqual(ini['Houses']['0'], 'VERA-OBSERVER')
        self.assertEqual(ini['Houses']['1'], 'Neutral')
        self.assertEqual(ini['Neutral']['MultiplayPassive'], 'no')
        self.assertEqual(ini['Structures']['0'].split(',')[0], 'Neutral')
        self.assertEqual(ini['Structures']['0'].split(',')[1], 'GAPOWR')
        self.assertEqual(ini['Structures']['1'].split(',')[1], 'GACNST')
        self.assertEqual(ini['GAPOWR']['Strength'], '100000')
        self.assertEqual(ini['GACNST']['Strength'], '1000000')
        self.assertEqual(ini['General']['Phobos'], 'yes')
        self.assertEqual(ini['MTNK']['Primary'], 'AB_SPLIT_GUN')
        self.assertEqual(ini['MTNK']['Sight'], '10')
        self.assertEqual(ini['FV']['Primary'], 'AB_AIRBURST_GUN')
        self.assertEqual(ini['FV']['Sight'], '10')
        self.assertEqual(ini['AB_SPLIT_SHOT']['Splits'], 'yes')
        self.assertEqual(ini['AB_SPLIT_SHOT']['Image'], 'DMISL')
        self.assertEqual(ini['AB_SPLIT_SHOT']['AirburstWeapon'], 'AB_CHILD_GUN')
        self.assertEqual(ini['AB_SPLIT_SHOT']['Cluster'], '8')
        self.assertEqual(ini['AB_SPLIT_SHOT']['Splits.TargetCellRange'], '4')
        self.assertEqual(ini['AB_SPLIT_SHOT']['Splits.AllowRepeatTargets'], 'no')
        self.assertEqual(ini['AB_SPLIT_SHOT']['AirburstWeapon.HeadToTarget'], 'yes')
        self.assertEqual(ini['AB_SPLIT_SHOT']['AirburstWeapon.SourceScatterMax'], '4.0')
        self.assertEqual(ini['AB_SPLIT_SHOT']['RetargetSelf'], 'no')
        self.assertEqual(ini['AB_SPLIT_GUN']['Warhead'], 'AB_PARENT_WH')
        self.assertEqual(ini['AB_AIRBURST_GUN']['Warhead'], 'AB_PARENT_WH')
        self.assertEqual(ini['AB_PARENT_WH']['AnimList'], 'brrlexp1')
        self.assertEqual(ini['AB_AIRBURST_SHOT']['Airburst'], 'yes')
        self.assertEqual(ini['HTNK']['Strength'], '1000000')
        self.assertEqual(ini['HTNK']['Primary'], 'None')
        self.assertEqual(ini['HTNK']['Secondary'], 'None')
        self.assertEqual(ini['AB_AIRBURST_SHOT']['Image'], 'DMISL')
        self.assertEqual(ini['AB_AIRBURST_SHOT']['AirburstWeapon'], 'AB_CHILD_GUN')
        self.assertEqual(ini['AB_AIRBURST_SHOT']['Cluster'], '12')
        self.assertEqual(ini['AB_AIRBURST_SHOT']['Airburst.UseCluster'], 'yes')
        self.assertEqual(ini['AB_AIRBURST_SHOT']['AirburstWeapon.RadialFireSegments'], '8')
        self.assertEqual(ini['AB_AIRBURST_SHOT']['AirburstWeapon.HeadToTarget'], 'yes')
        self.assertEqual(ini['AB_AIRBURST_SHOT']['AirburstWeapon.SourceScatterMax'], '4.0')
        self.assertEqual(ini['AB_AIRBURST_SHOT']['RetargetSelf'], 'no')
        self.assertEqual(ini['AB_CHILD_GUN']['Projectile'], 'AB_CHILD_SHOT')
        self.assertEqual(ini['AB_CHILD_GUN']['Warhead'], 'AB_KIROV_3STAR')
        self.assertEqual(ini['AB_CHILD_GUN']['Damage'], '1')
        self.assertEqual(ini['AB_CHILD_GUN']['Speed'], '2')
        self.assertEqual(ini['AB_CHILD_GUN']['Range'], '6')
        self.assertEqual(ini['AB_CHILD_SHOT']['Image'], 'ZBOMB')
        self.assertEqual(ini['AB_CHILD_SHOT']['ROT'], '60')
        self.assertEqual(ini['AB_KIROV_3STAR']['AnimList'], 'KTSTLEXP')
        self.assertEqual(ini['AB_KIROV_3STAR']['CellSpread'], '3.0')
        # The observation lanes must not be covered by the deterministic ore
        # or tree decoration.
        terrain = ini['Terrain'] if 'Terrain' in ini else {}
        for fields in units:
            x, y = int(fields[3]), int(fields[4])
            self.assertNotIn(str(y * 1000 + x), terrain)
        with self.assertRaises(ValueError):
            build_map(80, 3, airburst_splits=True)

    def test_power_plant_enhancer_scene_names_one_plant_and_caps_three_enhancers(self):
        ini = parse_ini(build_map(80, 2, power_plant_enhancers=True))
        structures = [value.split(',') for value in ini['Structures'].values()]
        self.assertEqual(
            [fields[1] for fields in structures],
            ['GAPOWR', 'GAPILL', 'GAPILL', 'GAPILL'],
        )
        self.assertEqual(len(ini['Infantry']), 4)
        # The scene's keys alone must turn Phobos on, so no [General] switch.
        self.assertNotIn('General', ini)
        self.assertEqual(ini['AudioVisual']['ShowPowerPlantEnhancerRange'], 'yes')
        self.assertEqual(ini['GAPOWR']['Power'], '200')
        self.assertEqual(ini['GAPOWR']['PowerPlant.DamageFactor'], '0.5')
        self.assertEqual(ini['GAPILL']['PowerPlantEnhancer.PowerPlants'], 'GAPOWR')
        self.assertEqual(ini['GAPILL']['PowerPlantEnhancer.MaxCount'], '2')
        with self.assertRaises(ValueError):
            build_map(80, 3, power_plant_enhancers=True)


if __name__ == '__main__':
    unittest.main()
