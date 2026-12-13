"""Machine-local checkout preparation: links, copies, VERA.INI and the readiness report."""
from contextlib import redirect_stdout
import importlib.util
import io
import os
from pathlib import Path
import shlex
import subprocess
import tempfile
from tools import vera_ini
import unittest
from unittest.mock import patch

from tools import cargo_run, prepare_checkout as checkout

SYMLINKS = 'symlink privilege varies on Windows'


def git(root, *arguments):
    subprocess.run(['git', '-c', 'user.name=t', '-c', 'user.email=t@t', '-c', 'commit.gpgsign=false',
                    '-c', 'core.hooksPath=/dev/null', *arguments],
                   cwd=root, check=True, capture_output=True)


class CheckoutTest(unittest.TestCase):
    def setUp(self):
        directory = tempfile.TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        self.base = Path(directory.name).resolve()
        self.game = self.base / 'game'
        self.game.mkdir()
        (self.game / 'RA2MD.MIX').write_bytes(b'')
        (self.game / 'gamemd.exe').write_bytes(b'MZ')
        self.main = self.base / 'main'
        self.main.mkdir()
        (self.main / 'VERA.INI.example').write_text(
            (checkout.REPO / 'VERA.INI.example').read_text(encoding='utf-8'), encoding='utf-8')
        # Report readiness from the checkout alone, not from this shell's game folder.
        environment = patch.dict(os.environ)
        environment.start()
        self.addCleanup(environment.stop)
        for name in ('RA2_DIR', 'VERA20K_GAMEMD_EXE'):
            os.environ.pop(name, None)

    def add_ini(self, root):
        (root / 'ini').mkdir()
        (root / 'ini' / 'rulesmd.ini').write_text('[General]\n')

    def report(self, root, main):
        lines, ready = checkout.report(root, main)
        return '\n'.join(lines), ready


class LinkedWorktreeTests(CheckoutTest):
    def setUp(self):
        super().setUp()
        git(self.main, 'init', '-q')
        git(self.main, 'add', '-A')
        git(self.main, 'commit', '-q', '-m', 'c')
        self.add_ini(self.main)
        checkout.write_config(self.main, self.game)
        # One level deeper than the main checkout, so relative paths differ.
        self.worktree = self.base / 'trees' / 'topic'
        git(self.main, 'worktree', 'add', '-q', '-b', 'topic', str(self.worktree))

    @unittest.skipIf(os.name == 'nt', SYMLINKS)
    def test_links_ini_and_copies_config_once(self):
        self.assertEqual(checkout.main_checkout(self.worktree), self.main)
        self.assertEqual(checkout.prepare(self.worktree, self.main, None),
                         [f'copied VERA.INI startup settings from {self.main}', f'linked ini to {self.main / "ini"}'])
        self.assertEqual((self.worktree / 'ini').resolve(), self.main / 'ini')
        profile = (self.worktree / 'VERA.INI').read_bytes()
        self.assertEqual(vera_ini.game_dir(profile), self.game.as_posix())
        self.assertEqual(vera_ini.value(profile, 'VERA', 'InputDelayTicks'), '15')
        self.assertEqual(checkout.prepare(self.worktree, self.main, None), [])
        text, ready = self.report(self.worktree, self.main)
        self.assertFalse(ready)
        self.assertIn(f'fix: set RA2_DIR to "{self.game}" in the shell that runs them', text)
        os.environ['RA2_DIR'] = str(self.game)
        text, ready = self.report(self.worktree, self.main)
        self.assertTrue(ready, text)
        self.assertIn(f'(worktree of {self.main})', text.splitlines()[0])

    def test_a_relative_ra2_dir_keeps_its_folder(self):
        (self.main / 'VERA.INI').write_text('[paths]\nGameDir="../game"\n')
        self.assertIn(f'copied VERA.INI startup settings from {self.main}, with its relative GameDir made absolute',
                      checkout.prepare(self.worktree, self.main, None))
        self.assertEqual(vera_ini.game_dir((self.worktree / 'VERA.INI').read_bytes()), self.game.as_posix())

    def test_portable_game_dir_uses_the_installation_as_its_base(self):
        install = self.base / 'drive' / 'app'
        install.mkdir(parents=True)
        (self.main / 'VERA.INI').write_text(f'[Paths]\nInstallDir={install}\nGameDir=../../game\n')
        (self.main / 'config.toml.launcher-bak').write_bytes(b'broken')
        checkout.prepare(self.worktree, self.main, None)
        data = (self.worktree / 'VERA.INI').read_bytes()
        self.assertEqual(vera_ini.game_dir(data), self.game.as_posix())
        self.assertNotIn(b'InstallDir=', data)

    def test_only_startup_options_follow_a_linked_checkout(self):
        (self.main / 'VERA.INI').write_bytes(b'[Paths]\nGameDir=../game\n[VERA]\nInputDelayTicks=2\nPlayerName=private\n[MultiPlayer]\nHandle=Jos\xe9\n')
        checkout.prepare(self.worktree, self.main, None)
        data = (self.worktree / 'VERA.INI').read_bytes()
        self.assertIn(b'InputDelayTicks=2',data)
        self.assertNotIn(b'PlayerName',data)
        self.assertNotIn(b'Handle',data)

    def test_an_unmigrated_main_checkout_can_seed_a_private_profile(self):
        (self.main / 'VERA.INI').unlink()
        old = self.main / 'config.toml'
        original = b'[paths]\nra2_dir="../game"\n[gameplay]\ninput_delay_ticks=2\n[profile]\nname="DoNotCopyThisName"\n'
        old.write_bytes(original)
        checkout.prepare(self.worktree, self.main, None)
        profile = (self.worktree / 'VERA.INI').read_bytes()
        self.assertEqual(vera_ini.game_dir(profile), self.game.as_posix())
        self.assertIn(b'InputDelayTicks=2', profile)
        self.assertNotIn(b'DoNotCopyThisName', profile)
        self.assertEqual(old.read_bytes(), original)
        self.assertFalse((self.worktree / 'config.toml').exists())
        self.assertFalse((self.main / 'VERA.INI').exists())

    def test_existing_files_and_folders_are_never_replaced(self):
        (self.worktree / 'VERA.INI').write_text('[paths]\nGameDir="elsewhere"\n')
        (self.worktree / 'ini').mkdir()
        self.assertEqual(checkout.prepare(self.worktree, self.main, None), [])
        self.assertEqual((self.worktree / 'VERA.INI').read_text(), '[paths]\nGameDir="elsewhere"\n')
        self.assertEqual(list((self.worktree / 'ini').iterdir()), [])
        text, ready = self.report(self.worktree, self.main)
        self.assertFalse(ready)
        self.assertIn(f'{self.worktree / "elsewhere"} is not a folder', text)
        self.assertIn(f'fix: remove {self.worktree / "ini"}, then run python -m tools.prepare_checkout', text)

    @unittest.skipIf(os.name == 'nt', SYMLINKS)
    def test_a_broken_config_link_is_not_written_through(self):
        os.symlink(self.base / 'gone.ini', self.worktree / 'VERA.INI')
        checkout.prepare(self.worktree, self.main, None)
        self.assertFalse((self.base / 'gone.ini').exists())
        text, ready = self.report(self.worktree, self.main)
        self.assertFalse(ready)
        self.assertIn('problem   VERA.INI: cannot read VERA.INI', text)

    def test_without_symlink_rights_the_folder_is_copied(self):
        with patch.object(checkout.os, 'symlink', side_effect=OSError('no symlink privilege')):
            self.assertIn(f'copied ini/ from {self.main}', checkout.prepare(self.worktree, self.main, None))
        self.assertFalse((self.worktree / 'ini').is_symlink())
        self.assertEqual((self.worktree / 'ini' / 'rulesmd.ini').read_text(), '[General]\n')

    def test_check_changes_nothing(self):
        with redirect_stdout(io.StringIO()) as output:
            self.assertEqual(checkout.main(['--check'], root=self.worktree), 1)
        self.assertFalse(os.path.lexists(self.worktree / 'ini'))
        self.assertFalse(os.path.lexists(self.worktree / 'VERA.INI'))
        self.assertIn('fix: python -m tools.prepare_checkout\n', output.getvalue())


class MainCheckoutTests(CheckoutTest):
    def test_ra2_dir_writes_config_from_the_example(self):
        with redirect_stdout(io.StringIO()):
            checkout.main(['--ra2-dir', str(self.game)], root=self.main)
        config = (self.main / 'VERA.INI').read_bytes()
        self.assertEqual(vera_ini.game_dir(config), self.game.as_posix())
        self.assertEqual(vera_ini.value(config,'Paths','ImportSettings'), 'yes')
        self.assertEqual(vera_ini.value(config,'INI','Profile'), 'yr')
        self.assertEqual(checkout.prepare(self.main, self.main, self.game),
                         ['kept the existing VERA.INI; edit its GameDir to change the game folder'])

    def test_only_the_game_folder_is_accepted(self):
        with self.assertRaisesRegex(SystemExit, "must be the Yuri's Revenge game folder"):
            checkout.prepare(self.main, self.main, self.base)
        self.assertFalse((self.main / 'VERA.INI').exists())

    def test_only_retail_tests_need_the_executable(self):
        # The game reads no gamemd.exe bytes; RA2_DIR's table checks do.
        (self.game / 'gamemd.exe').unlink()
        self.add_ini(self.main)
        checkout.write_config(self.main, self.game)
        os.environ['RA2_DIR'] = str(self.game)
        text, ready = self.report(self.main, self.main)
        self.assertIn('ok        VERA.INI: GameDir', text)
        self.assertIn('problem   RA2_DIR: ' + str(self.game) + ' has no gamemd.exe; retail tests read it', text)
        self.assertFalse(ready)

    def test_missing_ini_names_the_extractor(self):
        checkout.write_config(self.main, self.game)
        text, ready = self.report(self.main, self.main)
        self.assertFalse(ready)
        build = next(line.strip().removeprefix('fix: ') for line in text.splitlines()
                     if 'fix: python -m tools.cargo_run -- ' in line)
        arguments = shlex.split(build)
        options = arguments[arguments.index('--') + 1:]
        self.assertIn('--bin', options)
        self.assertEqual(options[options.index('--bin') + 1], 'extract-ini')
        self.assertEqual(cargo_run.cargo_args(options, None)[0], 'build')

    def test_missing_ini_extractor_resolves_its_recorded_debug_binary(self):
        checkout.write_config(self.main, self.game)
        text, ready = self.report(self.main, self.main)
        self.assertFalse(ready)
        command = next(line.strip().removeprefix('resolve: ') for line in text.splitlines()
                       if 'resolve: python -m tools.cargo_run ' in line)
        executable = self.main / 'recorded extractor'
        with patch.object(cargo_run, 'git', return_value=str(self.main)), \
             patch.object(cargo_run, 'resolve_binary', return_value=(executable, 'debug')) as resolve, \
             redirect_stdout(io.StringIO()) as output:
            self.assertEqual(cargo_run.main(shlex.split(command)[3:]), 0)
            resolve.assert_called_once_with(self.main, 'extract-ini', 'debug')
            self.assertEqual(output.getvalue().strip(), str(executable))
        self.assertFalse((self.main / 'ini').exists())

    def test_relative_ra2_dir_starts_at_the_config_folder(self):
        # GameConfig::load_in's rule, which src/util/config.rs tests on the Rust side.
        (self.main / 'VERA.INI').write_text('[paths]\nGameDir="../game"\n')
        self.add_ini(self.main)
        os.environ['RA2_DIR'] = str(self.game)
        text, ready = self.report(self.main, self.main)
        self.assertTrue(ready, text)

    @unittest.skipIf(os.name == 'nt', SYMLINKS)
    def test_stray_link_and_bad_ra2_dir_are_reported(self):
        checkout.write_config(self.main, self.game)
        self.add_ini(self.main)
        os.symlink(self.main / 'ini', self.main / 'ini' / 'ini')
        os.environ['RA2_DIR'] = str(self.game)
        text, ready = self.report(self.main, self.main)
        self.assertTrue(ready, text)
        self.assertIn('is a stray link inside the INI folder', text)
        for value, problem in ((str(self.base / 'missing'), 'is not a folder'), ('', 'set but empty')):
            os.environ['RA2_DIR'] = value
            text, ready = self.report(self.main, self.main)
            self.assertFalse(ready)
            self.assertIn(problem, text)
            self.assertIn('fix: point RA2_DIR at the game folder', text)

    @unittest.skipUnless(importlib.util.find_spec('unicorn'), 'native oracles need Unicorn')
    def test_native_oracles_accept_any_executable(self):
        os.environ['RA2_DIR'] = str(self.game)
        text, _ = self.report(self.main, self.main)
        self.assertIn('ok        native oracles: retail gamemd.exe at', text)

    def test_check_and_ra2_dir_conflict(self):
        with self.assertRaises(SystemExit), redirect_stdout(io.StringIO()), \
                patch('sys.stderr', io.StringIO()):
            checkout.main(['--check', '--ra2-dir', str(self.game)], root=self.main)


if __name__ == '__main__':
    unittest.main()
