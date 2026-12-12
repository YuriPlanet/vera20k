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

    def test_prioritize_large_files_then_compact_smaller_metadata(self):
        smaller = self.graph.with_name('query-cache.bin')
        smaller.write_bytes(b'Q' * (2 * 1024**2))
        os.utime(smaller, (self.old - 10, self.old - 10))
        order = []
        compress = comp._compress
        def track(store, folder, candidate):
            order.append(candidate[2])
            return compress(store, folder, candidate)
        with patch.object(comp, '_compress', side_effect=track):
            self.assertEqual(self.visit()['files'], 2)
        self.assertEqual(order, [self.graph, smaller])

    def test_staging_shortfall_skips_inventory(self):
        with patch.object(comp.shutil, 'disk_usage', return_value=SimpleNamespace(free=comp.STAGING_RESERVE)), \
                patch.object(comp, '_candidates') as scan:
            self.assertEqual(self.visit()['files'], 0)
            scan.assert_not_called()

    def test_finalized_objects_require_record_and_header_and_still_link(self):
        os.utime(self.graph, None)
        obj = self.graph.with_name('8s8kqvj6ixcxt76vu1ys1h9s6.o')
        index = obj.with_name('work-products.bin')
        record = b'RSIC\x00\x1b' + os.fsencode(obj.name) + b'\xc1'
        def write_index(data):
            index.write_bytes(data)
            os.utime(index, (self.old, self.old))

        # File type MH_EXECUTE is never eligible, even if the name matches.
        write_index(record)
        obj.write_bytes(b'\xcf\xfa\xed\xfe' + bytes(8) + b'\x02' + bytes(2 * 1024**2))
        os.utime(obj, (self.old, self.old))
        self.assertEqual(self.visit()['files'], 0)
        index.unlink()
        source = b'const unsigned char a[2100000] = {23,41}; int main(void) {return a[1] != 41;}'
        subprocess.run(['/usr/bin/cc', '-x', 'c', '-c', '-', '-o', obj], input=source, check=True)
        os.utime(obj, (self.old, self.old))
        initial = obj.stat()
        checksum = comp._digest(obj)
        self.assertEqual(self.visit()['files'], 0)
        write_index(b'RSIC\x00')
        self.assertEqual(self.visit()['files'], 0)
        write_index(record)
        os.link(obj, self.root / 'alias')
        self.assertEqual(self.visit()['files'], 0)
        (self.root / 'alias').unlink()
        os.utime(index, None)
        self.assertEqual(self.visit()['files'], 0)
        write_index(record)
        self.assertEqual(self.visit()['files'], 1)
        self.assertEqual(checksum, comp._digest(obj))
        self.assertEqual(initial.st_mtime_ns, obj.stat().st_mtime_ns)
        executable = self.root / 'linked'
        subprocess.run(['/usr/bin/cc', obj, '-o', executable], check=True)
        subprocess.run([executable], check=True)

    def test_refreshed_product_index_prevents_object_publication(self):
        os.utime(self.graph, None)
        obj = self.graph.with_name('3qxkut7bupc6lihp7ze0b6bj0.o')
        obj.write_bytes(b'\xcf\xfa\xed\xfe' + bytes(8) + b'\x01' + bytes(2 * 1024**2))
        index = obj.with_name('work-products.bin')
        index.write_bytes(b'RSIC\x00\x1b' + os.fsencode(obj.name) + b'\xc1')
        for path in (obj, index):
            os.utime(path, (self.old, self.old))
        before = obj.stat()
        run = subprocess.run
        def intervening_build(command, **kwargs):
            result = run(command, **kwargs)
            if command[0] == comp.COMPRESSOR:
                os.utime(index, None)
            return result
        with patch.object(subprocess, 'run', side_effect=intervening_build):
            self.assertEqual(self.visit()['files'], 0)
        self.assertGreater(index.stat().st_mtime, self.old)
        self.assertEqual(obj.stat().st_ino, before.st_ino)

    def test_only_large_finalized_graphs_qualify_sooner_under_pressure(self):
        smaller = self.graph.with_name('query-cache.bin')
        smaller.write_bytes(b'Q' * (2 * 1024**2))
        stamp = time.time() - 3 * 60
        for path in (self.graph, smaller):
            os.utime(path, (stamp, stamp))
        with patch.object(comp.shutil, 'disk_usage', return_value=SimpleNamespace(free=comp.LOW_SPACE)):
            self.assertEqual(self.visit()['files'], 0)
        with patch.object(comp.shutil, 'disk_usage', return_value=SimpleNamespace(free=comp.LOW_SPACE - 1)):
            with cargo_run.file_lock(self.store / 'checkouts' / (self.namespace + '.lock'), time.monotonic()):
                self.assertEqual(self.visit()['files'], 0)
            self.assertEqual(self.visit()['files'], 1)
        self.assertTrue(self.graph.stat().st_flags & comp.UF_COMPRESSED)
        self.assertFalse(smaller.stat().st_flags)

    def test_small_batch_fits_without_crossing_cargo_reserve(self):
        small = self.graph.with_name('query-cache.bin')
        small.write_bytes(b'Q' * (2 * 1024**2))
        os.utime(small, (self.old, self.old))
        free = comp.STAGING_RESERVE + 2 * small.stat().st_size
        self.assertGreater(free - 2 * small.stat().st_size, cache.CachePolicy().min_free_bytes)
        with patch.object(comp.shutil, 'disk_usage', return_value=SimpleNamespace(free=free)):
            self.assertEqual(self.visit()['files'], 1)
        self.assertTrue(small.stat().st_flags & comp.UF_COMPRESSED)
        self.assertEqual(self.graph.stat().st_ino, self.info.st_ino)

    def cross_graph(self, triple='x86_64-pc-windows-gnu'):
        os.utime(self.graph, None)
        target = self.target / triple
        path = target / self.graph.relative_to(self.target)
        path.parent.mkdir(parents=True)
        (target / 'debug/.fingerprint').mkdir()
        path.write_bytes(b'RSIC' + bytes(3 * 1024**2))
        os.utime(path, (self.old, self.old))
        return target, path

    def test_only_tagged_cross_profiles_with_compiler_metadata_qualify(self):
        target, path = self.cross_graph()
        stamp = target / 'CACHEDIR.TAG'
        lock = target / 'debug/.cargo-lock'
        self.assertEqual(self.visit()['files'], 0)
        stamp.write_bytes(comp.CARGO_TAG)
        self.assertEqual(self.visit()['files'], 0)
        lock.touch()
        stamp.write_bytes(b'unknown origin')
        self.assertEqual(self.visit()['files'], 0)
        stamp.write_bytes(comp.CARGO_TAG)
        for other in (path.with_name('query-cache.bin'), target / 'debug/game.exe'):
            other.write_bytes(bytes(2 * 1024**2))
            os.utime(other, (self.old, self.old))
        before = comp._digest(path), path.stat().st_mtime_ns
        with cargo_run.file_lock(self.store / 'checkouts' / (self.namespace + '.lock'), time.monotonic()):
            self.assertEqual(self.visit()['files'], 0)
        self.assertEqual(self.visit()['files'], 1)
        self.assertEqual((comp._digest(path), path.stat().st_mtime_ns), before)
        self.assertFalse((target / 'debug/game.exe').stat().st_flags)
        self.assertFalse(path.with_name('query-cache.bin').stat().st_flags)

    def test_linked_or_unrecognized_cross_targets_are_skipped(self):
        target, path = self.cross_graph('other-triple')
        (target / 'CACHEDIR.TAG').write_bytes(comp.CARGO_TAG)
        (target / 'debug/.cargo-lock').touch()
        (self.target / 'aarch64-linux-android').symlink_to(target)
        self.assertEqual(self.visit()['files'], 0)
        self.assertFalse(path.stat().st_flags)

    def test_cross_profile_must_still_exist_at_publication(self):
        target, path = self.cross_graph('aarch64-linux-android')
        tag = target / 'CACHEDIR.TAG'
        tag.write_bytes(comp.CARGO_TAG)
        (target / 'debug/.cargo-lock').touch()
        before = path.stat()
        run = subprocess.run
        def intervening_build(command, **kwargs):
            result = run(command, **kwargs)
            if command[0] == comp.COMPRESSOR:
                tag.unlink()
            return result
        with patch.object(subprocess, 'run', side_effect=intervening_build):
            self.assertEqual(self.visit()['files'], 0)
        self.assertFalse(tag.exists())
        self.assertEqual(before.st_ino, path.stat().st_ino)
