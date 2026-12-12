"""Install in an isolated Git repository. Exercise real hooks with worker startup locked."""
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import time
import unittest
from unittest.mock import patch

from tools import cargo_run, share_worktree_assets, storage_hooks


@unittest.skipUnless(sys.platform == 'darwin', 'macOS only')
class Hooks(unittest.TestCase):
    def setUp(self):
        temporary = tempfile.TemporaryDirectory()
        self.addCleanup(temporary.cleanup)
        self.root = Path(temporary.name).resolve() / 'main'
        env = patch.dict(os.environ, GIT_CONFIG_GLOBAL=os.devnull, GIT_CONFIG_NOSYSTEM='1')
        env.start()
        self.addCleanup(env.stop)
        self.root.mkdir()
        self.git = ['git', '-C', self.root, '-c', 'user.name=Test', '-c', 'user.email=test@example.invalid']
        subprocess.run([*self.git, 'init', '-q'], check=True)
        self.folder = self.root / '.git/vera20k-storage'
        self.hooks = self.root / '.git/hooks'
        self.hooks.mkdir(exist_ok=True)

    def test_existing_hook_survives(self):
        existing = self.hooks / 'post-commit'
        existing.write_text('# custom')
        with self.assertRaises(ValueError):
            storage_hooks.configure(self.root)
        self.assertEqual(existing.read_text(), '# custom')
        self.assertFalse((self.hooks / 'post-checkout').exists())

    def test_initial_checkout_shares_without_running_branch_code(self):
        data = self.root / 'tools/data.json'
        data.parent.mkdir()
        data.write_bytes(b'a' * 70000)
        data.with_name('__init__.py').write_text('raise RuntimeError("untrusted")')
        subprocess.run([*self.git, 'add', '.'], check=True)
        subprocess.run([*self.git, 'commit', '-qm', 'seed'], check=True)
        linked = self.root.with_name('linked')
        with cargo_run.file_lock(self.folder / 'worker.lock', time.monotonic() + 1):
            storage_hooks.configure(self.root)
            subprocess.run([*self.git, 'worktree', 'add', '-q', '--detach', linked], check=True)
            copy = linked / 'tools/data.json'
            self.assertEqual(share_worktree_assets._clone_id(data), share_worktree_assets._clone_id(copy))
            copy.unlink()
            copy.write_bytes(data.read_bytes())
            before = copy.stat().st_ino
            subprocess.run([self.hooks / 'post-checkout', 'a' * 40, 'b' * 40, '1'], cwd=linked, check=True)
            self.assertEqual(before, copy.stat().st_ino)
            user_edit = self.hooks / 'post-commit'
            original = user_edit.read_bytes()
            user_edit.write_bytes(original + b'# edited')
            with self.assertRaises(ValueError):
                storage_hooks.configure(self.root, remove=True)
            user_edit.write_bytes(original)
            storage_hooks.configure(self.root, remove=True)
            self.assertFalse((self.folder / 'enabled').exists())
            self.assertFalse(any((self.hooks / name).exists() for name in storage_hooks.HOOKS))
