"""The release contains one optional, portable mod, with no replacement game INIs."""

import configparser
from hashlib import sha256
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

    def test_extended_combines_the_bank_and_the_complete_firefinder(self):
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
            for key, base, bank, radar in (
                ("Rules", "rulesmd.ini", "vault-rules.ini", "vehicle.ini"),
                ("Art", "artmd.ini", "vault-art.ini", "graphics.ini"),
            ):
                root = read_ini(mod["Files"][key])
                self.assertEqual(dict(root["$Include"]), {"1": base, "2": bank, "3": radar})
                self.assertNotIn(base, z.namelist())
                self.assertIn("VTRDC", read_ini(bank))
                self.assertIn("DXSGNL", read_ini(radar))
            strings = read_ini("strings.ini")["Strings"]
            for unit, art, name in (
                ("VTRDC", "vault-art.ini", "Trade Center"),
                ("DXSGNL", "graphics.ini", "Firefinder"),
            ):
                self.assertEqual(strings["NAME:" + unit], name)
                self.assertTrue(strings["STT:" + unit])
                self.assertIn(read_ini(art)[unit]["CameoPicture"], z.namelist())
            original = package.SOURCE.parent / "Firefinder"
            for name in (
                "DXSGNL.png", "dxsgnl.vxl", "dxsgnl.hva", "dxsgnltur.vxl",
                "dxsgnltur.hva", "vehicle.ini", "graphics.ini",
            ):
                self.assertEqual(z.read(name), (original / name).read_bytes(), name)

    def test_missing_turret_blocks_packaging(self):
        source = self.root / "partial"
        shutil.copytree(package.SOURCE, source)
        (source / "dxsgnltur.hva").unlink()
        with self.assertRaisesRegex(ValueError, "dxsgnltur.hva"):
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
        # Each APNG's second half supplies the shadow frames. The same
        # 25 buildup poses as the Lab give the same construction control.
        for name, count in (("VTRDC", 2), ("VTRDCMK", 25), ("VTLIFT", 90)):
            for suffix in (".png", ".mask.png"):
                art = (package.SOURCE / (name + suffix)).read_bytes()
                self.assertEqual(art[:8], b"\x89PNG\r\n\x1a\n")
                self.assertEqual(struct.unpack_from(">II", art, 16), (240, 200))
                self.assertEqual(struct.unpack_from(">I", art, art.index(b"acTL") + 4)[0], 2 * count)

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
