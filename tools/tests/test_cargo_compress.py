"""APFS compaction of verified rustc metadata. All inputs are synthetic."""
from pathlib import Path
import os
import subprocess
import sys
import tempfile
import time
from types import SimpleNamespace
import unittest
from unittest.mock import patch

from tools import _cargo_cache as cache
from tools import _cargo_compress as comp
from tools import cargo_run


@unittest.skipUnless(sys.platform == 'darwin' and comp.COMPRESSOR.is_file(), 'macOS with afsctool')
class Graphs(unittest.TestCase):
    def setUp(self):
        temporary = tempfile.TemporaryDirectory()
        self.addCleanup(temporary.cleanup)
        self.root = Path(temporary.name).resolve()
        subprocess.run(['git', 'init', '-q', self.root], check=True)
        self.store, self.namespace = cargo_run.build_store(self.root)
        self.target = self.root / 'target/owned-worktrees' / self.namespace
        cache.register_locked(self.root, self.store, self.target, profile='debug')
        self.folder = self.root / 'scratch'
        self.folder.mkdir()
        (self.target / 'debug/.fingerprint').mkdir(parents=True)
        self.graph = self.target / ('debug/incremental/example-0qakyx1kb3pp3/'
                                    's-hp0mw9luv5-02f270t-3ng930jof3hmy262n56hrmjzq/dep-graph.bin')
        self.graph.parent.mkdir(parents=True)
        self.graph.write_bytes(bytes(range(256)) * 32768)
        self.old = time.time() - 1800
        os.utime(self.graph, (self.old, self.old))
        self.info = self.graph.stat()
        usage = patch.object(comp.shutil, 'disk_usage', return_value=SimpleNamespace(free=20 * cache.GIB))
        usage.start()
        self.addCleanup(usage.stop)

    def visit(self):
        return comp.compact(self.root, self.folder, sys.maxsize)

    def test_reserve_covers_staged_bytes_and_emergency_space(self):
        with patch.object(comp.shutil, 'disk_usage', return_value=SimpleNamespace(free=comp.STAGING_RESERVE)):
            self.assertEqual(self.visit()['files'], 0)
        self.assertEqual(self.graph.stat().st_ino, self.info.st_ino)

    def test_round_trip_and_second_visit(self):
        original = comp._digest(self.graph)
        result = self.visit()
        self.assertEqual(result['files'], 1)
        self.assertGreater(result['saved_allocated_bytes'], 0)
        self.assertEqual(comp._digest(self.graph), original)
        self.assertEqual(self.graph.stat().st_mtime_ns, self.info.st_mtime_ns)
        self.assertEqual(self.visit()['files'], 0)

    def test_libraries_need_owned_units_and_private_blocks(self):
        os.utime(self.graph, None)
        profile = self.target / 'debug'
        lib = profile / 'deps/libvera20k_rules-0123456789abcdef.rlib'
        lib.parent.mkdir()
        data = b'!<arch>\n' + b'xyz' * 3_000_000
        lib.write_bytes(data)
        os.utime(lib, (self.old, self.old))
        self.assertEqual(self.visit()['files'], 0)
        unit = profile / '.fingerprint/vera20k-rules-0123456789abcdef'
        unit.mkdir()
        self.assertEqual(self.visit()['files'], 0)
        (unit / 'lib-vera20k_rules').write_text('fingerprint')
        copy = self.root / 'clone'
        subprocess.run(['/bin/cp', '-c', lib, copy], check=True)
        self.assertEqual(self.visit()['files'], 0)
        copy.unlink()
        self.assertEqual(self.visit()['files'], 1)
        self.assertEqual(lib.read_bytes(), data)

    def test_older_shipping_library_requires_both_markers_and_never_touches_binary(self):
        os.utime(self.graph, None)
        profile = self.target / 'shipping'
        lib = profile / 'deps/libexample-0123456789abcdef.rmeta'
        lib.parent.mkdir(parents=True)
        data = b'rust\x00' + b'xyz' * 3_000_000
        lib.write_bytes(data)
        exe = lib.with_suffix('')
        exe.write_bytes(data)
        old = self.old - 3600
        for path in (lib, exe):
            os.utime(path, (old, old))
        unit = profile / '.fingerprint/example-0123456789abcdef'
        unit.mkdir(parents=True)
        (unit / 'lib-example').write_text('fingerprint')
        self.assertEqual(self.visit()['files'], 0)
        (profile / '.cargo-lock').touch()
        os.utime(lib, (self.old, self.old))
        self.assertEqual(self.visit()['files'], 0)
        os.utime(lib, (old, old))
        self.assertEqual(self.visit()['files'], 1)
        self.assertEqual(lib.read_bytes(), data)
        self.assertEqual(exe.stat().st_flags, 0)
        self.assertEqual(exe.read_bytes(), data)

    def test_incompressible_content_is_skipped_until_changed(self):
        # A compressor which declines a file leaves its clone untouched.
        original = subprocess.run
        def decline(command, **kwargs):
            if command[0] != comp.COMPRESSOR:
                return original(command, **kwargs)
        with patch.object(subprocess, 'run', side_effect=decline):
            self.assertEqual(self.visit()['files'], 0)
        self.assertEqual(self.visit()['files'], 0)
        os.utime(self.graph, (self.old - 1, self.old - 1))
        self.assertEqual(self.visit()['files'], 1)

    def test_busy_or_unrecognized_sessions_are_untouched(self):
        for lock in ('cargo.lock', 'admission.lock', f'checkouts/{self.namespace}.lock'):
            with cargo_run.file_lock(self.store / lock, time.monotonic() + 1):
                self.assertEqual(self.visit()['files'], 0)
        os.link(self.graph, self.root / 'alias')
        self.assertEqual(self.visit()['files'], 0)
        (self.root / 'alias').unlink()
        os.utime(self.graph, None)
        self.assertEqual(self.visit()['files'], 0)
        os.utime(self.graph, (self.old, self.old))
        self.graph.parent.rename(self.graph.parent.with_name('s-hp0mw9luv5-02f270t-working'))
        self.assertEqual(self.visit()['files'], 0)

    def test_lost_race_keeps_new_source_even_if_compression_succeeds(self):
        compress = subprocess.run
        def intervening_build(command, **kwargs):
            result = compress(command, **kwargs)
            if command[0] == comp.COMPRESSOR:
                self.graph.write_bytes(b'new')
            return result
        with patch.object(subprocess, 'run', side_effect=intervening_build):
            self.assertEqual(self.visit()['files'], 0)
        self.assertEqual(self.graph.read_bytes(), b'new')

    def test_corrupted_copy_never_published(self):
        digest = comp._digest(self.graph)
        with patch.object(comp, '_digest', side_effect=[digest, b'corrupt']):
            with self.assertRaisesRegex(ValueError, 'verification failed'):
                self.visit()
        self.assertEqual(self.graph.stat().st_ino, self.info.st_ino)
        self.assertEqual(comp._digest(self.graph), digest)
