"""Integrity checks for the USB archive format. No project data or physical drive needed."""
import hashlib
import json
import os
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch

from tools import verify_storage_archive as archive


@unittest.skipIf(os.name == 'nt', 'POSIX archive metadata and symlinks')
class ArchiveTests(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        home = Path(temp.name).resolve()
        self.local = home / 'local'
        self.mount = home / 'drive'
        self.remote = self.mount / 'index'
        self.folder = self.mount / 'evidence'
        for path in (self.local, self.mount, self.remote, self.folder):
            path.mkdir()
        self.link = home / 'shortcut'
        self.link.symlink_to(self.folder, target_is_directory=True)
        self.file = self.folder / 'sample'
        self.file.write_bytes(b'abc')
        self.reference = self.folder / 'reference'
        self.reference.symlink_to('absent')
        info = self.file.stat()
        self.record = {
            'source': str(self.link), 'destination': str(self.folder), 'volume': 'ID',
            'bytes': 3, 'entries': {
                '.': ['directory', self.folder.stat().st_mode & 0o7777],
                'reference': ['link', 'absent'],
                'sample': ['file', 3, hashlib.sha256(b'abc').hexdigest(), info.st_mtime_ns,
                           info.st_mode & 0o7777],
            },
        }
        for directory in (self.local, self.remote):
            (directory / 'README.md').write_text('inventory')
            (directory / 'data.json').write_text(json.dumps(self.record))

    def verify(self, volume='ID'):
        with patch.object(archive, '_volume', return_value=(self.mount, volume)):
            return archive.verify_index(self.local, self.remote)

    def test_original_and_restore_can_be_verified_independently(self):
        self.assertEqual(self.verify(), (1, 1, 3, 1))
        self.link.unlink()
        with self.assertRaises(ValueError):
            self.verify()
        restored = self.folder.rename(self.local / 'restored')
        self.assertEqual(archive.verify_tree(restored, self.record), (1, 3, 1))

    def test_changed_bytes_with_same_length_and_mtime(self):
        before = self.file.stat()
        self.file.write_bytes(b'xyz')
        os.utime(self.file, ns=(before.st_atime_ns, before.st_mtime_ns))
        with self.assertRaisesRegex(ValueError, 'Changed archive entry'):
            self.verify()

    def test_extra_missing_or_replaced_entry(self):
        extra = self.folder / 'extra'
        extra.touch()
        with self.assertRaises(ValueError):
            self.verify()
        extra.unlink()
        self.file.unlink()
        with self.assertRaises(ValueError):
            self.verify()
        self.file.symlink_to(self.local / 'README.md')
        with self.assertRaises(ValueError):
            self.verify()

    def test_links_are_compared_without_following_them(self):
        self.reference.unlink()
        self.reference.symlink_to('different')
        with self.assertRaisesRegex(ValueError, 'reference'):
            self.verify()

    def test_wrong_volume_index_or_redirected_manifest(self):
        with self.assertRaises(ValueError):
            self.verify('another-disk')
        record = self.remote / 'data.json'
        record.write_text('{}')
        with self.assertRaisesRegex(ValueError, 'manifest'):
            self.verify()
        record.unlink()
        with self.assertRaises(ValueError):
            self.verify()
        record.symlink_to(self.local / 'data.json')
        with self.assertRaises((OSError, ValueError)):
            self.verify()
