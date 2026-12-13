"""Real, disposable, linked checkouts with a build lock and open-file checks."""
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import time
import unittest
from unittest.mock import patch

from tools import cargo_run, share_idle_sources as idle, share_worktree_assets as assets


@unittest.skipUnless(sys.platform == 'darwin', 'Requires APFS')
class DormantWorktrees(unittest.TestCase):
    def setUp(self):
        env = patch.dict(os.environ, GIT_CONFIG_GLOBAL=os.devnull, GIT_CONFIG_NOSYSTEM='1')
        env.start()
        self.addCleanup(env.stop)
        os.environ.pop('CARGO_TARGET_DIR', None)
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        base = Path(temp.name).resolve()
        self.root, self.other = base / 'main', base / 'linked'
        self.root.mkdir()
        git = ['git', '-C', self.root, '-c', 'user.name=Test', '-c', 'user.email=test@example.invalid']
        subprocess.run([*git, 'init', '-q'], check=True)
        self.data = b'// test\n' * 1000
        self.source = self.root / 'src/example.rs'
        self.source.parent.mkdir()
        for name in ('example.rs', 'local.ini', '.hidden.rs', 'run.py', 'small.rs'):
            self.source.with_name(name).write_bytes(self.data if name != 'small.rs' else b'small')
        self.source.with_name('run.py').chmod(0o755)
        subprocess.run([*git, 'add', '.'], check=True)
        subprocess.run([*git, 'commit', '-qm', 'seed'], check=True)
        subprocess.run([*git, 'worktree', 'add', '-q', '--detach', self.other], check=True)
        self.target = self.other / 'src/example.rs'
        self.store, self.ns = cargo_run.build_store(self.other)
        self.cache = self.root / 'target/owned-worktrees' / self.ns
        self.gitdir = cargo_run.checkout_git_dir(self.other)
        old = time.time() - idle.IDLE - 60
        for path in (self.other, self.gitdir / 'HEAD', self.gitdir / 'logs/HEAD', self.gitdir / 'index',
                     *self.target.parent.iterdir()):
            os.utime(path, (old, old))

    def test_preview_private_copy_and_repeat(self):
        before = self.target.stat()
        self.assertEqual(idle.share(self.other), (1, len(self.data)))
        self.assertEqual(before.st_ino, self.target.stat().st_ino)
        self.assertEqual(idle.share(self.other, apply=True), (1, len(self.data)))
        self.assertEqual(assets._metadata(before), assets._metadata(self.target.stat()))
        self.assertEqual(assets._clone_id(self.source), assets._clone_id(self.target))
        self.assertEqual(idle.share(self.other, apply=True), (0, 0))
        self.target.write_bytes(b'changed')
        self.assertEqual(self.source.read_bytes(), self.data)

    def test_busy_or_built_is_untouched(self):
        original = self.target.stat().st_ino
        with self.target.open('rb'), self.assertRaisesRegex(ValueError, 'is open'):
            idle.share(self.other, apply=True)
        with cargo_run.file_lock(self.store / 'checkouts' / (self.ns + '.lock'), time.monotonic()):
            with self.assertRaises(TimeoutError):
                idle.share(self.other, apply=True)
        (self.cache / 'debug').mkdir(parents=True)
        with self.assertRaisesRegex(ValueError, 'build outputs'):
            idle.share(self.other, apply=True)
        self.assertEqual(original, self.target.stat().st_ino)

    def test_changes_and_recent_or_locked_checkout(self):
        with self.assertRaises(ValueError):
            idle.share(self.root, apply=True)
        (self.gitdir / 'index.lock').touch()
        with self.assertRaisesRegex(ValueError, 'locked'):
            idle.share(self.other, apply=True)
        (self.gitdir / 'index.lock').unlink()
        self.source.write_bytes(b'a' * len(self.data))
        self.assertEqual(idle.share(self.other, apply=True), (0, 0))
        self.target.write_bytes(b'keep my edit')
        with self.assertRaisesRegex(ValueError, 'local changes'):
            idle.share(self.other, apply=True)
        os.utime(self.gitdir / 'index', None)
        with self.assertRaisesRegex(ValueError, 'Recently'):
            idle.share(self.other, apply=True)
        self.assertEqual(self.target.read_bytes(), b'keep my edit')

    def test_launcher_dependencies_are_opt_in_and_must_match_local_install(self):
        import json
        old = time.time() - idle.IDLE - 60
        data = b'abcd' * 8192
        for root in (self.root, self.other):
            modules = root / idle.MODULES
            package = modules / '@org/example'
            package.mkdir(parents=True)
            index = modules / '.package-lock.json'
            record = {'lockfileVersion': 3, 'packages': {
                'node_modules/@org/example': {'integrity': 'sha512-example'},
                'node_modules/../unsafe': {'integrity': 'sha512-example'},
            }}
            index.write_text(json.dumps(record))
            for filename in ('module.js', 'different.js', '.generated.js', 'recent.js',
                             'executable.js', 'node_modules/inner/another.js'):
                path = package / filename
                path.parent.mkdir(parents=True, exist_ok=True)
                path.write_bytes(data)
                if filename != 'recent.js':
                    os.utime(path, (old, old))
            (package / 'executable.js').chmod(0o755)
            (package / 'alias.js').symlink_to('module.js')
            os.utime(index, (old, old))
            os.utime(modules, (old, old))
        # Ignore the installation in both linked test checkouts.
        with (self.root / '.git/info/exclude').open('a') as handle:
            handle.write('\n/integrations/launcher/node_modules/\n')
        os.utime(self.other, (old, old))
        different = package / 'different.js'
        different.write_bytes(b'cdab' * 8192)
        os.utime(different, (old, old))
        path = package / 'module.js'
        donor = self.root / path.relative_to(self.other)
        before = path.stat()
        self.assertEqual(idle.share(self.other), (1, len(self.data)))
        self.assertEqual(idle.share(self.other, launcher_dependencies=True), (1, len(data)))
        self.assertEqual(path.stat().st_ino, before.st_ino)
        index.write_text(index.read_text().replace('sha512-example', 'sha512-other'))
        os.utime(index, (old, old))
        self.assertEqual(idle.share(self.other, apply=True, launcher_dependencies=True), (0, 0))
        index.write_text(json.dumps(record))
        self.assertEqual(idle.share(self.other, apply=True, launcher_dependencies=True), (0, 0))
        os.utime(index, (old, old))
        self.assertEqual(idle.share(self.other, apply=True, launcher_dependencies=True), (1, len(data)))
        self.assertEqual(assets._metadata(path.stat()), assets._metadata(before))
        self.assertEqual(assets._clone_id(path), assets._clone_id(donor))
        self.assertEqual(self.target.read_bytes(), self.data)
        self.assertEqual(different.read_bytes(), b'cdab' * 8192)
        path.write_bytes(b'local')
        self.assertEqual(donor.read_bytes(), data)
