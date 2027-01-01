"""Pin the committed test maps to the commands that regenerate them.

Each entry in tools/run_test_map.py records its `tools.scale_map` invocation; this
runs that invocation and requires byte-identical output, so a hand-edited map
fails instead of silently diverging from the shape its entry documents.
"""

import unittest
from pathlib import Path
from unittest import mock

from tools import run_test_map
from tools.scale_map import build_map
from tools.run_test_map import MAPS

ROOT = Path(__file__).resolve().parents[2]


def regenerate(entry) -> bytes:
    """Run the entry's recorded regeneration command in-process."""
    command = list(entry.regenerate)
    size, starts, battle, airstrike, radiation = 250, None, None, False, False
    sw_sidebar = False
    ore_spawners = False
    power_plant_enhancers = False
    airburst_splits = False
    dropship = False
    index = 0
    while index < len(command):
        if command[index] == "--size":
            size = int(command[index + 1])
            index += 2
        elif command[index] == "--starts":
            starts = int(command[index + 1])
            index += 2
        elif command[index] == "--battle":
            battle = int(command[index + 1])
            index += 2
        elif command[index] == "--airstrike":
            airstrike = True
            index += 1
        elif command[index] == "--radiation":
            radiation = True
            index += 1
        elif command[index] == "--sw-sidebar":
            sw_sidebar = True
            index += 1
        elif command[index] == "--ore-spawners":
            ore_spawners = True
            index += 1
        elif command[index] == "--power-plant-enhancers":
            power_plant_enhancers = True
            index += 1
        elif command[index] == "--airburst-splits":
            airburst_splits = True
            index += 1
        elif command[index] == "--dropship":
            dropship = True
            index += 1
        else:
            index += 1
    return build_map(
        size, starts, battle=battle, airstrike=airstrike, radiation=radiation,
        sw_sidebar=sw_sidebar, ore_spawners=ore_spawners,
        power_plant_enhancers=power_plant_enhancers,
        airburst_splits=airburst_splits,
        dropship=dropship,
    ).encode("ascii")


class TestMapRegistryTests(unittest.TestCase):
    def test_every_registered_map_matches_its_regeneration_command(self):
        for entry in MAPS:
            with self.subTest(map=entry.name):
                path = ROOT / entry.path
                self.assertTrue(path.is_file(), f"{entry.path} is missing")
                committed = path.read_bytes()
                committed.decode("ascii")  # scale_map writes ASCII
                self.assertEqual(
                    committed,
                    regenerate(entry),
                    f"{entry.path} does not match its recorded command "
                    f"({' '.join(entry.regenerate)})",
                )

    def test_map_names_are_unique(self):
        names = [entry.name for entry in MAPS]
        self.assertEqual(len(names), len(set(names)))

    def test_every_map_declares_a_scenario_and_a_regeneration(self):
        for entry in MAPS:
            self.assertTrue(entry.scenario, entry.name)
            self.assertIn("tools.scale_map", " ".join(entry.regenerate), entry.name)

    def test_documented_headless_command_forwards_scenario_and_ticks(self):
        with mock.patch.object(run_test_map, "headless", return_value=7) as headless:
            self.assertEqual(run_test_map.main(["match", "--ticks", "300"]), 7)
            headless.assert_called_once_with(MAPS[1], "match", True, ["--ticks", "300"])

    def test_documented_interactive_command_selects_client(self):
        with mock.patch.object(run_test_map, "interactive", return_value=0) as interactive:
            self.assertEqual(run_test_map.main(["flat", "--interactive"]), 0)
            interactive.assert_called_once_with(MAPS[0], [])

    def test_interactive_preview_has_a_base_unit_and_preserves_explicit_spawns(self):
        executable = ROOT / "target" / "recorded-game"
        for requested in (None, "SMCV:1,E2:2"):
            environment = {} if requested is None else {"RA2_DEBUG_SPAWN_UNITS": requested}
            with (
                self.subTest(spawns=requested),
                mock.patch.dict(run_test_map.os.environ, environment, clear=True),
                mock.patch.object(run_test_map.cargo_run, "invoke", return_value=0),
                mock.patch.object(
                    run_test_map.cargo_run, "resolve_binary", return_value=(executable, "fast")
                ),
                mock.patch.object(run_test_map.subprocess, "call", return_value=0) as launch,
            ):
                self.assertEqual(run_test_map.interactive(MAPS[0], []), 0)
                spawns = launch.call_args.kwargs["env"].get("RA2_DEBUG_SPAWN_UNITS")
                self.assertIsInstance(spawns, str)
                if requested is None:
                    self.assertIn("AMCV", [entry.split(":")[0] for entry in spawns.split(",")])
                else:
                    self.assertEqual(spawns, requested)

    def test_airstrike_preview_does_not_add_the_stock_force(self):
        executable = ROOT / "target" / "recorded-game"
        with (
            mock.patch.dict(run_test_map.os.environ, {}, clear=True),
            mock.patch.object(run_test_map.cargo_run, "invoke", return_value=0),
            mock.patch.object(
                run_test_map.cargo_run, "resolve_binary", return_value=(executable, "fast")
            ),
            mock.patch.object(run_test_map.subprocess, "call", return_value=0) as launch,
        ):
            self.assertEqual(run_test_map.interactive(run_test_map.BY_NAME["airstrike"], []), 0)
            self.assertEqual(
                launch.call_args.kwargs["env"]["RA2_DEBUG_SPAWN_UNITS"], ""
            )

    def test_radiation_scene_keeps_its_force_and_fills_both_starts_headlessly(self):
        entry = run_test_map.BY_NAME["radiation"]
        self.assertEqual(entry.spawn_units, "")
        self.assertEqual(entry.extra, ("--houses", "2", "--units", "0"))

    def test_sidebar_scene_keeps_its_force_and_fills_both_starts_headlessly(self):
        entry = run_test_map.BY_NAME["sw-sidebar"]
        self.assertEqual(entry.spawn_units, "")
        self.assertEqual(entry.extra, ("--houses", "2", "--units", "0"))

    def test_enhancer_scene_keeps_its_force_and_fills_both_starts_headlessly(self):
        entry = run_test_map.BY_NAME["phobos-power-plant-enhancer"]
        self.assertEqual(entry.spawn_units, "")
        self.assertEqual(entry.extra, ("--houses", "2", "--units", "0"))

    def test_airburst_scene_keeps_its_lanes_and_declares_both_arms(self):
        entry = run_test_map.BY_NAME["phobos-airburst-splits"]
        self.assertEqual(entry.spawn_units, "")
        self.assertEqual(entry.extra, ("--houses", "2", "--units", "0"))
        text = (ROOT / entry.path).read_text(encoding="ascii")
        self.assertIn("0=<human player>,AMCV", text)
        self.assertIn("1=<human player>,MTNK", text)
        self.assertIn("3=<human player>,FV", text)
        self.assertIn("2=Neutral,HTNK", text)
        self.assertIn("FogOfWar=no", text)
        self.assertIn("[Houses]\n0=VERA-OBSERVER\n1=Neutral", text)
        self.assertIn("[Neutral]\nCountry=Neutral\nPlayerControl=no\nMultiplayPassive=no", text)
        self.assertIn("[Structures]\n0=Neutral,GAPOWR", text)
        self.assertIn("[GACNST]\nStrength=1000000", text)
        self.assertIn("[AB_SPLIT_SHOT]\nImage=DMISL\nROT=25\nColor=Green", text)
        self.assertIn(
            "[AB_AIRBURST_SHOT]\nImage=DMISL\nROT=25\nColor=Green\nAirburst=yes", text
        )
        self.assertIn("[AB_CHILD_SHOT]\nImage=ZBOMB\nArm=1\nROT=60", text)
        self.assertIn(
            "[AB_CHILD_GUN]\nProjectile=AB_CHILD_SHOT\nWarhead=AB_KIROV_3STAR\nDamage=1", text
        )
        self.assertIn("[AB_CHILD_GUN]\nProjectile=AB_CHILD_SHOT", text)
        self.assertIn("Airburst.UseCluster=yes", text)
        self.assertIn("Speed=2", text)
        self.assertIn("AirburstWeapon.SourceScatterMin=2.0", text)
        self.assertIn("AirburstWeapon.SourceScatterMax=4.0", text)
        self.assertIn("[AB_SPLIT_GUN]\nProjectile=AB_SPLIT_SHOT\nWarhead=AB_PARENT_WH", text)
        self.assertIn("[AB_AIRBURST_GUN]\nProjectile=AB_AIRBURST_SHOT\nWarhead=AB_PARENT_WH", text)
        self.assertIn("[AB_PARENT_WH]\nCellSpread=3.0", text)
        self.assertIn("AnimList=brrlexp1", text)
        self.assertIn("[HTNK]\nStrength=1000000\nPrimary=None\nSecondary=None", text)
        self.assertIn("[MTNK]\nPrimary=AB_SPLIT_GUN\nStrength=3000\nSight=10", text)
        self.assertIn("[FV]\nPrimary=AB_AIRBURST_GUN\nStrength=3000\nSight=10", text)
        self.assertIn("[AB_KIROV_3STAR]\nCellSpread=3.0", text)
        self.assertIn("AnimList=KTSTLEXP", text)

    def test_dropship_scene_doc_matches_its_limits_and_landing_waypoints(self):
        entry = run_test_map.BY_NAME["dropship"]
        self.assertEqual(entry.spawn_units, "")
        self.assertEqual(entry.extra, ("--houses", "2", "--units", "0"))
        text = (ROOT / entry.path).read_text(encoding="ascii")
        units = text.split("AllowableUnits=", 1)[1].splitlines()[0].split(",")
        maximums = [
            int(value)
            for value in text.split("AllowableUnitMaximums=", 1)[1].splitlines()[0].split(",")
        ]
        caps = dict(zip(units, maximums + [-1] * (len(units) - len(maximums))))
        self.assertEqual(caps["E1"], 3)
        self.assertEqual(caps["GGI"], 2)
        waypoints = {}
        section = text.split("[Waypoints]\n", 1)[1].split("\n\n", 1)[0]
        for line in section.splitlines():
            key, value = line.split("=", 1)
            waypoints[int(key)] = int(value)
        self.assertIn(8, waypoints)
        self.assertIn(9, waypoints)
        self.assertNotIn(2, waypoints)
        doc = (ROOT / "tests/maps/dropship.md").read_text(encoding="utf-8")
        expected = doc.split("## Expected result", 1)[1]
        self.assertIn("Three GIs are accepted and a fourth GI is refused", expected)
        self.assertNotIn("A third GI is refused", expected)
        self.assertIn("lands at\n   waypoint 8 for player A (waypoint 9 for player B)", expected)
        self.assertNotIn("waypoint 2", expected)

    def test_interactive_build_resolves_owned_binary_before_launch(self):
        executable = ROOT / "target" / "recorded-game"
        with (
            mock.patch.object(run_test_map.cargo_run, "invoke", return_value=0) as build,
            mock.patch.object(
                run_test_map.cargo_run, "resolve_binary", return_value=(executable, "fast")
            ) as resolve,
            mock.patch.object(run_test_map.subprocess, "call", return_value=7) as launch,
        ):
            self.assertEqual(run_test_map.interactive(MAPS[0], ["--features", "perf"]), 7)
            build.assert_called_once_with(
                ["build", "-p", "vera20k", "--bin", "vera20k", "--profile", "fast",
                 "--features", "perf"], cwd=ROOT,
            )
            resolve.assert_called_once_with(ROOT, "vera20k", "fast")
            self.assertEqual(launch.call_args.args[0], [str(executable)])
            self.assertEqual(launch.call_args.kwargs["env"]["RA2_QUICKPLAY"], str(MAPS[0].absolute))

    def test_failed_map_build_does_not_launch_an_old_binary(self):
        with (
            mock.patch.object(run_test_map.cargo_run, "invoke", return_value=101),
            mock.patch.object(run_test_map.cargo_run, "resolve_binary") as resolve,
            mock.patch.object(run_test_map.subprocess, "call") as launch,
        ):
            self.assertEqual(run_test_map.headless(MAPS[1], "match", True, []), 101)
            resolve.assert_not_called()
            launch.assert_not_called()
