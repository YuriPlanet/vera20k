"""The update test: its stand-in VERA.INI lasts only for its run, its key
survives Git Bash, and a program that hangs fails it."""
import os
import sys
from pathlib import Path
import tempfile
import unittest
from unittest import mock

from tools import update_test


@unittest.skipIf(update_test.platform() == "windows", "the Windows installer writes its own VERA.INI")
class FirstLaunchConfigTest(unittest.TestCase):
    def setUp(self):
        scratch = tempfile.TemporaryDirectory()
        self.addCleanup(scratch.cleanup)
        home = Path(scratch.name)
        environment = mock.patch.dict(os.environ, {"HOME": str(home), "XDG_DATA_HOME": str(home / "share")})
        environment.start()
        self.addCleanup(environment.stop)
        self.config = update_test.data_folder() / "VERA.INI"
        self.game = home / "game"

    def test_a_run_removes_the_config_it_wrote_so_the_next_run_names_its_own_game(self):
        with update_test.first_launch_config(self.game):
            self.assertIn(f'GameDir={self.game.as_posix()}', self.config.read_text())
        self.assertFalse(self.config.exists())

    def test_a_players_config_stays_as_it_was(self):
        self.config.parent.mkdir(parents=True)
        self.config.write_text('[Paths]\nGameDir=/Games/RA2\n')
        with update_test.first_launch_config(self.game):
            pass
        self.assertEqual(self.config.read_text(), '[Paths]\nGameDir=/Games/RA2\n')


    def test_previous_release_finds_the_same_game_without_a_second_config(self):
        self.game.mkdir()
        own = self.config.parent / "ra2"
        with update_test.first_launch_config(self.game, previous_release=True):
            self.assertEqual(own.resolve(), self.game.resolve())
            self.assertFalse((own.parent / "config.toml").exists())
        self.assertFalse(os.path.lexists(own))
        self.assertFalse(self.config.exists())


class UpgradeProfileTest(unittest.TestCase):
    def test_old_windows_installer_and_imported_profile_identify_the_same_game(self):
        with tempfile.TemporaryDirectory() as work:
            root = Path(work)
            game = update_test.Game(root / "vera20k", root, [], [])
            (root / "config.toml").write_text('[paths]\nra2_dir="game"\n')
            before = game.files()
            (root / "VERA.INI").write_bytes(b"[MultiPlayer]\nHandle=Jos\xe9\n[Paths]\nGameDir=game\n")
            self.assertEqual(game.files(), before)
            (root / "VERA.INI").write_text("[Paths]\nGameDir=other\n")
            self.assertNotEqual(game.files(), before)


class UpdateKeyTest(unittest.TestCase):
    def test_a_key_git_bash_would_rewrite_as_a_path_is_drawn_again(self):
        keys = [("pem", "/NtLEIKtreh/Pov9g+VmZOivzbKxYAmanXTFtZQI2iI="),
                ("pem", "NtLEIKtreh/Pov9g+VmZOivzbKxYAmanXTFtZQI2iI/=")]
        with mock.patch.object(update_test, "signing_key", side_effect=keys):
            self.assertEqual(update_test.update_key(Path("unused")), keys[1][1])

    def test_the_rekeyed_releases_new_key_is_drawn_again_too(self):
        keys = [("pem", "/NtLEIKtreh/Pov9g+VmZOivzbKxYAmanXTFtZQI2iI="),
                ("pem", "NtLEIKtreh/Pov9g+VmZOivzbKxYAmanXTFtZQI2iI/=")]
        with tempfile.TemporaryDirectory() as temp, \
                mock.patch.object(update_test, "signing_key", side_effect=keys) as drawn, \
                mock.patch.object(update_test, "publish") as publish:
            update_test.publish_rekeyed(Path(temp), "1.2.3", None)
        self.assertEqual(drawn.call_count, 2)
        publish.assert_called_once()


class RunTest(unittest.TestCase):
    def test_a_program_that_hangs_fails_the_run_instead_of_holding_it(self):
        with self.assertRaisesRegex(SystemExit, r"still running after 1 s"):
            update_test.run(sys.executable, "-c", "import time; time.sleep(60)", timeout=1)


class WaitForTest(unittest.TestCase):
    """A scenario reads only what the game it started wrote to logs/ra2.log."""

    def setUp(self):
        scratch = tempfile.TemporaryDirectory()
        self.addCleanup(scratch.cleanup)
        data = Path(scratch.name)
        self.game = update_test.Game(data / "vera20k", data, [], [])
        self.game.log.parent.mkdir()
        self.game.log.write_text("[2026-01-01T00:00:00Z INFO ] Updater: no newer release\n" * 20)
        self.mark = update_test.log_mark(self.game.log)
        self.outcomes = {"not offered": r"Updater: no newer release", "updated": r"VERA20k 0\.4\.5 starting"}

    def test_an_appended_log_is_read_past_its_earlier_lines(self):
        with open(self.game.log, "a") as log:
            log.write("[2026-01-01T00:01:00Z INFO ] VERA20k 0.4.5 starting\n")
        self.assertEqual(update_test.wait_for(self.game, self.mark, self.outcomes, 1)[0], "updated")

    def test_a_log_the_game_started_afresh_is_read_from_its_start(self):
        # A newer game archives the previous run's log and opens a fresh one.
        self.game.log.unlink()
        self.game.log.write_text("[2026-01-01T00:01:00Z INFO ] VERA20k 0.4.5 starting\n")
        self.assertEqual(update_test.wait_for(self.game, self.mark, self.outcomes, 1)[0], "updated")


if __name__ == "__main__":
    unittest.main()
