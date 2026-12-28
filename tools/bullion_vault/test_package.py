"""The release contains one optional, portable mod, with no replacement game INIs."""

from bisect import bisect_right
import configparser
from hashlib import sha256
import json
import math
from pathlib import Path
import shutil
import struct
import tempfile
import unittest
import zipfile

from tools.bullion_vault import package


class ExtendedRelease(unittest.TestCase):
    def setUp(self):
        scratch = tempfile.TemporaryDirectory()
        self.addCleanup(scratch.cleanup)
        self.root = Path(scratch.name)
        self.zip = self.root / "BundledMods" / "VERA20kExtended.zip"

    def test_clean_package_and_installed_archive(self):
        source = self.root / "input"
        shutil.copytree(package.SOURCE, source)
        (source / "rulesmd.ini").write_bytes(b"local rules")
        (source / "artmd.ini").write_bytes(b"local art")
        (source / "unrelated.png").write_bytes(b"other")
        package.build(self.zip, source)
        package.check(self.zip)
        with zipfile.ZipFile(self.zip) as z:
            self.assertTrue({"rulesmd.ini", "artmd.ini", "unrelated.png"}.isdisjoint(z.namelist()))
            ini = configparser.ConfigParser()
            ini.read_string(z.read("mod.ini").decode())
            for key, base in (("Rules", "rulesmd.ini"), ("Art", "artmd.ini")):
                root = configparser.ConfigParser()
                root.read_string(z.read(ini["Files"][key]).decode())
                self.assertEqual(root["$Include"]["1"], base)
                self.assertIn(root["$Include"]["2"], z.namelist())
            for name in ("rules.wasm", "ui.wasm"):
                self.assertEqual(z.read(name)[:8], b"\0asm\x01\0\0\0")
        original = self.zip.read_bytes()
        package.build(self.zip)
        self.assertEqual(self.zip.read_bytes(), original)
        with zipfile.ZipFile(self.zip, "a") as z:
            z.writestr("artmd.ini", b"unexpected")
        with self.assertRaisesRegex(ValueError, "Unexpected contents"):
            package.check(self.zip)

    def test_game_file_list_covers_every_checked_file(self):
        package.build(self.zip)
        with zipfile.ZipFile(self.zip) as z:
            header, *entries = z.read("mod-files.txt").decode("ascii").splitlines()
            self.assertEqual(header, "VERA20K mod files 1")
            checked = set(z.namelist()) - {"mod.ini", "strings.ini", "mod-files.txt"}
            self.assertCountEqual([entry.split()[2] for entry in entries], checked)
            for entry in entries:
                digest, size, name = entry.split()
                self.assertEqual(int(size), z.getinfo(name).file_size)
                self.assertEqual(digest, sha256(z.read(name)).hexdigest())

    def test_extended_combines_the_bank_and_the_complete_skywarden(self):
        package.build(self.zip)
        with zipfile.ZipFile(self.zip) as z:
            def read_ini(name):
                ini = configparser.ConfigParser(delimiters=("=",), interpolation=None)
                ini.read_string(z.read(name).decode("utf-8"))
                return ini

            mod = read_ini("mod.ini")
            self.assertEqual(mod["Mod"]["Name"], "VERA20k Extended")
            self.assertTrue(mod["HUD"].getboolean("UnitCommandPanel"))
            self.assertTrue(mod["HUD"].getboolean("RadarCoverage"))
            rules = read_ini(mod["Files"]["Rules"])
            self.assertTrue(rules["General"].getboolean("SpySatPasses"))
            for key, base, bank, radar, fuel in (
                ("Rules", "rulesmd.ini", "vault-rules.ini", "vehicle.ini", "fuel.ini"),
                ("Art", "artmd.ini", "vault-art.ini", "graphics.ini", "fuel-art.ini"),
            ):
                root = read_ini(mod["Files"][key])
                expected = {"1": base, "2": bank, "3": radar, "4": fuel}
                if key == "Rules":
                    expected["5"] = "flight.ini"
                self.assertEqual(dict(root["$Include"]), expected)
                self.assertNotIn(base, z.namelist())
                self.assertIn("VTRDC", read_ini(bank))
                self.assertIn("DXSGNL", read_ini(radar))
                self.assertIn("VFUEL", read_ini(fuel))
                self.assertIn("VFOIL", read_ini(fuel))
                self.assertIn("VFBUNK", read_ini(fuel))
            strings = read_ini("strings.ini")["Strings"]
            for unit, art, name in (
                ("VTRDC", "vault-art.ini", "Treasury"),
                ("DXSGNL", "graphics.ini", "Skywarden"),
                ("VFUEL", "fuel-art.ini", "Fuel Truck"),
                ("VFOIL", "fuel-art.ini", "Oil Refinery"),
                ("VFBUNK", "fuel-art.ini", "Fuel Storage Bunker"),
            ):
                self.assertEqual(strings["NAME:" + unit], name)
                self.assertTrue(strings["STT:" + unit])
                self.assertIn(read_ini(art)[unit]["CameoPicture"], z.namelist())
            self.assertEqual(read_ini("vault-rules.ini")["VTRDC"]["Name"], "Treasury")
            fuel = read_ini("fuel.ini")
            self.assertNotIn("VTRDC", fuel)
            self.assertEqual(fuel["VFUEL"].getint("Fuel.Radius"), 1)
            self.assertEqual(fuel["VFUEL"].getint("Fuel.Initial"), 0)
            self.assertEqual(fuel["BuildingTypes"]["OilRefinery"], "VFOIL")
            self.assertEqual(fuel["VFOIL"]["Prerequisite"], "FACTORY")
            self.assertNotIn("RequiredHouses", fuel["VFOIL"])
            self.assertEqual(fuel["VFOIL"]["Owner"], fuel["VFUEL"]["Owner"])
            for faction in ("Americans", "Russians", "YuriCountry"):
                self.assertIn(faction, fuel["VFOIL"]["Owner"].split(","))
            self.assertTrue(fuel["VFOIL"].getboolean("Powered"))
            self.assertGreater(fuel["VFOIL"].getint("Fuel.Production"), 0)
            self.assertEqual(fuel["BuildingTypes"]["FuelStorage"], "VFBUNK")
            bunker = fuel["VFBUNK"]
            self.assertEqual(bunker["Prerequisite"], "VFOIL")
            self.assertEqual(bunker["Owner"], fuel["VFOIL"]["Owner"])
            self.assertEqual(bunker.getint("Fuel.Cargo"), 6)
            self.assertEqual(bunker.getint("Fuel.Production", 0), 0)
            self.assertEqual(bunker.getint("Fuel.Radius", 0), 0)
            self.assertFalse(bunker.getboolean("Fuel.Well", False))
            self.assertTrue(fuel["CAOILD"].getboolean("Fuel.Well"))
            for asset in ("vfuel.vxl", "vfuel.hva", "VFOIL.png", "VFOIL.mask.png",
                          "VFOILMK.png", "VFOILMK.mask.png"):
                self.assertGreater(len(z.read(asset)), 0)
            original = package.SOURCE.parent / "Firefinder"
            vehicle = read_ini("vehicle.ini")
            self.assertEqual(vehicle["DXSGNL"]["Name"], "Skywarden")
            self.assertEqual(vehicle["VehicleTypes"]["Skywarden"], "DXSGNL")
            standalone = configparser.ConfigParser(delimiters=("=",), interpolation=None)
            standalone.read([original / "mod.ini", original / "strings.ini"], encoding="utf-8")
            self.assertEqual(standalone["Mod"]["Name"], "Skywarden")
            self.assertEqual(standalone["Strings"]["NAME:DXSGNL"], strings["NAME:DXSGNL"])
            for name in ("DXSGNL.png", "vehicle.ini"):
                self.assertEqual(z.read(name), (original / name).read_bytes(), name)
            standalone.read(original / "graphics.ini", encoding="utf-8")
            voxel = standalone["DXSGNL"]
            self.assertTrue(voxel.getboolean("Voxel"))
            self.assertNotIn("Model", voxel)
            for name in ("dxsgnl.vxl", "dxsgnl.hva", "dxsgnltur.vxl", "dxsgnltur.hva"):
                self.assertTrue((original / name).read_bytes(), name)
                self.assertNotIn(name, z.namelist())

            art = read_ini("graphics.ini")["DXSGNL"]
            self.assertTrue(art.getboolean("Voxel"))
            self.assertEqual(art["TurretOffset"], voxel["TurretOffset"])
            self.assertEqual(art["Model"], "Skywarden.glb")
            self.assertEqual(art.getint("ModelSize"), 265)
            self.assertEqual(art["ModelVoxels"], "50,35")
            mask = z.read(Path(art["Model"]).with_suffix(".mask.png").name)
            self.assertEqual(mask[:8], b"\x89PNG\r\n\x1a\n")
            self.assertFalse(any(n.lower().endswith((".blend", ".py")) for n in z.namelist()))

    def test_flight_choices_keep_the_original_ground_missile(self):
        package.build(self.zip)
        with zipfile.ZipFile(self.zip) as z:
            flight = configparser.ConfigParser()
            flight.read_string(z.read("flight.ini").decode("ascii"))
            for jet in ("ORCA", "BEAG"):
                self.assertNotIn("Primary", flight[jet])
                self.assertNotIn("ElitePrimary", flight[jet])
                self.assertGreater(flight[jet].getint("Fuel.Range"), 0)
                aa = flight[flight[jet]["Flight.AA"]]
                self.assertEqual(aa["Projectile"], "AAHeatSeeker")
                self.assertEqual(aa.getfloat("Range"), 13.5)
                bomb = flight[flight[jet]["Flight.Bomb"]]
                self.assertEqual(bomb.getint("Burst"), 1)
                projectile = flight[bomb["Projectile"]]
                self.assertTrue(projectile.getboolean("AG"))
                self.assertFalse(projectile.getboolean("AA"))
                self.assertTrue(projectile.getboolean("Dropping"))
                self.assertTrue(projectile.getboolean("Floater"))
                self.assertEqual(projectile.getint("ROT"), 0)

    def test_game_mesh_has_the_animated_array_and_no_external_dependencies(self):
        package.build(self.zip)
        with zipfile.ZipFile(self.zip) as z:
            data = z.read("Skywarden.glb")
        magic, version, size, length, chunk = struct.unpack_from("<4sIII4s", data)
        self.assertEqual((magic, version, size, chunk), (b"glTF", 2, len(data), b"JSON"))
        model = json.loads(data[20:20 + length])
        for resource in model["buffers"] + model.get("images", []):
            self.assertNotIn("uri", resource)
        nodes = {node["name"]: i for i, node in enumerate(model["nodes"]) if "name" in node}
        self.assertIn("body", nodes)
        turret = model["nodes"][nodes["turret"]]
        self.assertIn(nodes["ELEVATION"], turret["children"])
        clip = next(a for a in model["animations"] if a["name"] == "turret")
        rotation = next(
            c for c in clip["channels"]
            if c["target"]["node"] == nodes["ELEVATION"] and c["target"]["path"] == "rotation"
        )
        sampler = clip["samplers"][rotation["sampler"]]
        self.assertGreater(model["accessors"][sampler["input"]]["count"], 1)

    def test_the_antenna_reaches_every_tilt_and_keeps_it_while_the_tracks_roll(self):
        data = (package.SOURCE / "Skywarden.glb").read_bytes()
        length = struct.unpack_from("<I", data, 12)[0]
        model = json.loads(data[20:20 + length])
        clips = {clip["name"]: clip for clip in model["animations"]}

        def read(index):
            accessor = model["accessors"][index]
            width = {"SCALAR": 1, "VEC3": 3, "VEC4": 4}[accessor["type"]]
            view = model["bufferViews"][accessor["bufferView"]]
            start = 28 + length + view.get("byteOffset", 0) + accessor.get("byteOffset", 0)
            values = struct.unpack_from(f"<{width * accessor['count']}f", data, start)
            return [values[i:i + width] for i in range(0, len(values), width)]

        def keys(clip):
            return max((read(s["input"]) for s in clips[clip]["samplers"]), key=len)

        def pose(sampler, key):
            return read(sampler["output"])[max(0, bisect_right(read(sampler["input"]), key) - 1)]

        # Live radar control spreads 0 to 60 degrees evenly over the turret's keys.
        # The panel leans back about -X.
        tilts = keys("turret")
        panel = next(
            clips["turret"]["samplers"][c["sampler"]] for c in clips["turret"]["channels"]
            if model["nodes"][c["target"]["node"]]["name"] == "ELEVATION"
        )
        for degree in range(61):
            x, y, z, w = pose(panel, tilts[(degree * (len(tilts) - 1) + 30) // 60])
            self.assertAlmostEqual(math.degrees(2 * math.atan(-x / w)), degree, 2)
            self.assertAlmostEqual(math.hypot(y, z), 0, 4)

        # Without it the turret draws the body's key number, so those keys must
        # hold one pose. Channels with fewer keys only hold theirs with STEP.
        rolling = keys("body")
        self.assertGreater(len(rolling), 1)
        for sampler in clips["turret"]["samplers"]:
            self.assertEqual(sampler.get("interpolation"), "STEP")
            self.assertEqual(len({pose(sampler, key) for key in tilts[:len(rolling)]}), 1)

        # Each of the body's keys shows its own set of tracks and hides the others.
        shown = [
            [model["nodes"][c["target"]["node"]]["name"] for c in clips["body"]["channels"]
             if any(pose(clips["body"]["samplers"][c["sampler"]], key))]
            for key in rolling
        ]
        self.assertEqual(shown, [[f"Running gear {n + 1}"] for n in range(len(rolling))])

    def test_missing_radar_art_blocks_packaging(self):
        for name in ("Skywarden.glb", "Skywarden.mask.png", "graphics.ini"):
            with self.subTest(missing=name):
                source = self.root / name
                shutil.copytree(package.SOURCE, source)
                (source / name).unlink()
                with self.assertRaisesRegex(ValueError, name):
                    package.build(self.zip, source)
                self.assertFalse(self.zip.exists())

    def test_allied_construction_yard_and_radar_tier(self):
        rules = configparser.ConfigParser()
        rules.read(package.SOURCE / "vault-rules.ini")
        bank = rules["VTRDC"]
        allies = {"British", "French", "Germans", "Americans", "Alliance"}
        self.assertEqual(set(bank["Owner"].split(",")), allies)
        self.assertEqual(set(bank["RequiredHouses"].split(",")), allies)
        self.assertEqual(set(bank["Prerequisite"].split(",")), {"GACNST", "RADAR"})
        self.assertEqual(bank.getint("TechLevel"), 3)

    def test_art_timing_and_complete_masks(self):
        # Each APNG's second half supplies matching shadows. Body frames
        # are intact and damaged. Buildup length sets construction timing.
        for name, count in (
            ("VTRDC", 2), ("VTRDCMK", 25), ("VTLIFT", 90),
            ("VFOIL", 2), ("VFOILMK", 18),
            ("VFBUNK", 2), ("VFBUNKMK", 14),
        ):
            for suffix in (".png", ".mask.png"):
                art = (package.SOURCE / (name + suffix)).read_bytes()
                self.assertEqual(art[:8], b"\x89PNG\r\n\x1a\n")
                size = (160, 144) if name.startswith("VFBUNK") else (240, 200)
                self.assertEqual(struct.unpack_from(">II", art, 16), size)
                self.assertEqual(struct.unpack_from(">I", art, art.index(b"acTL") + 4)[0], 2 * count)

    def test_refinery_art_bindings(self):
        art = configparser.ConfigParser()
        art.read(package.SOURCE / "fuel-art.ini")
        refinery = art["VFOIL"]
        self.assertEqual(refinery["Foundation"], "3x3")
        self.assertEqual(refinery["Picture"], "VFOIL.png")
        self.assertEqual(refinery["PictureSize"], "240,200")
        self.assertEqual(refinery["Buildup"], "VFOILMK")
        self.assertTrue(refinery.getboolean("Remapable"))
        icon = (package.SOURCE / refinery["CameoPicture"]).read_bytes()
        self.assertEqual(struct.unpack_from(">II", icon, 16), (60, 48))

    def test_bunker_art_bindings(self):
        package.build(self.zip)
        with zipfile.ZipFile(self.zip) as z:
            art = configparser.ConfigParser()
            art.read_string(z.read("fuel-art.ini").decode())
            bunker = art["VFBUNK"]
            self.assertEqual(bunker["Foundation"], "2x2")
            self.assertEqual(bunker["Picture"], "VFBUNK.png")
            self.assertEqual(bunker["PictureSize"], "160,144")
            self.assertEqual(bunker["Buildup"], "VFBUNKMK")
            self.assertTrue(bunker.getboolean("Remapable"))
            icon = z.read(bunker["CameoPicture"])
            self.assertEqual(struct.unpack_from(">II", icon, 16), (60, 48))

    def test_missing_or_modified_files_fail(self):
        source = self.root / "input"
        shutil.copytree(package.SOURCE, source)
        package.build(self.zip)
        (source / "ui.wasm").write_bytes(b"other")
        with self.assertRaisesRegex(ValueError, "content mismatch"):
            package.check(self.zip, source)
        (source / "VTRDC.png").unlink()
        with self.assertRaisesRegex(ValueError, "VTRDC.png"):
            package.build(self.zip, source)
