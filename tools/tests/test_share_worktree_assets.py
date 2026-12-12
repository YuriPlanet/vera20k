"""Integration checks with a real linked worktree and independent APFS files."""
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest

from tools import share_worktree_assets as sharing


@unittest.skipUnless(sys.platform == 'darwin', 'macOS APFS required')
class WorktreeAssets(unittest.TestCase):
    def setUp(self):
        base = tempfile.TemporaryDirectory()
        self.addCleanup(base.cleanup)
        self.root = Path(base.name).resolve() / 'main'
        self.other = self.root.with_name('linked')
        self.git = ['git', '-C', self.root, '-c', 'core.hooksPath=/dev/null']
        self.root.mkdir()
        subprocess.run([*self.git, 'init', '-q'], check=True)
        self.data = b'x' * 70000
        self.source = self.root / 'tools/data.json'
        self.source.parent.mkdir()
        for path in (self.source, self.source.with_suffix('.rs')):
            path.write_bytes(self.data)
        self.source.with_name('small.json').write_bytes(b'tiny')
        subprocess.run([*self.git, 'add', '.'], check=True)
        subprocess.run([*self.git, '-c', 'user.name=Test', '-c', 'user.email=test@example.invalid',
                        'commit', '-qm', 'initial'], check=True)
        subprocess.run([*self.git, 'worktree', 'add', '-q', '--detach', self.other], check=True)
        self.target = self.other / 'tools/data.json'

    def test_share_only_assets_once(self):
        before = self.target.stat()
        self.assertEqual(sharing.share(self.other, apply=False), (1, len(self.data)))
        self.assertEqual(self.target.stat().st_ino, before.st_ino)
        self.assertEqual(sharing.share(self.other, apply=True), (1, len(self.data)))
        self.assertEqual(sharing.share(self.other, apply=True), (0, 0))
        self.assertEqual(sharing._clone_id(self.source), sharing._clone_id(self.target))
        self.assertNotEqual(self.source.stat().st_ino, self.target.stat().st_ino)
        self.assertEqual(sharing._metadata(before), sharing._metadata(self.target.stat()))
        self.target.write_bytes(b'changed')
        self.assertEqual(self.source.read_bytes(), self.data)

    def test_uncommitted_donor_dirty_destination_and_links(self):
        self.source.write_bytes(b'y' * len(self.data))
        self.assertEqual(sharing.share(self.other, apply=True), (0, 0))
        self.assertEqual(self.target.read_bytes(), self.data)
        self.source.write_bytes(self.data)
        os.link(self.target, self.root / 'hardlink')
        self.assertEqual(sharing.share(self.other, apply=True), (0, 0))
        self.target.unlink()
        self.target.symlink_to(self.source)
        self.assertEqual(sharing.share(self.other, apply=False), (0, 0))
        with self.assertRaises(ValueError):
            sharing.share(self.other, apply=True)
        with self.assertRaises(ValueError):
            sharing.share(self.root, apply=True)
