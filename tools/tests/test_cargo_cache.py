"""Retention safety contracts: disposable caches versus validation dependencies.

Synthetic binaries below exercise retention policy, not executable-format parity.
Dependency inspector tests are separate and do not mock the parser being tested.
"""
from contextlib import ExitStack, contextmanager, redirect_stderr, redirect_stdout
import hashlib
import io
import json
import os
from pathlib import Path
import shutil
import subprocess
import tempfile
import time
from types import SimpleNamespace
import unittest
from unittest.mock import MagicMock, patch

from tools import _cargo_cache as cache
from tools import cargo_run, storage_maintenance


class CacheTests(unittest.TestCase):
    def setUp(self):
        self.temporary = tempfile.TemporaryDirectory()
        self.addCleanup(self.temporary.cleanup)
        self.root = Path(self.temporary.name).resolve()
        subprocess.run(['git', 'init', '-q', str(self.root)], check=True)
        self.environment = patch.dict(os.environ)
        self.environment.start()
        self.addCleanup(self.environment.stop)
        os.environ.pop('CARGO_TARGET_DIR', None)
        self.store, self.namespace = cargo_run.build_store(self.root)
        self.target = self.root / 'target' / 'owned-worktrees' / self.namespace
        self.target.mkdir(parents=True)
        self.idle = patch.object(cargo_run, 'build_processes', return_value=[])
        self.idle.start()
        self.addCleanup(self.idle.stop)

    def write(self, relative, *, content=None, age=100):
        path = self.target / relative
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_bytes(content if content is not None else b'x' * 8192)
        os.utime(path, (age, age))
        return path

    def label(self, *, name='validation', profile='debug/deps'):
        directory = self.store / 'artifacts' / name
        binary = directory / '0' / ('libtest-hash.exe' if os.name == 'nt' else 'libtest-hash')
        binary.parent.mkdir(parents=True)
        binary.write_bytes(b'\xcf\xfa\xed\xfe' + b'validation binary')
        manifest = {
            'schema': 1, 'checkout': str(self.root), 'target_dir': str(self.target),
            'artifacts': [{'source': str(self.target / profile / binary.name),
                           'file': '0/' + binary.name,
                           'sha256': hashlib.sha256(binary.read_bytes()).hexdigest()}],
        }
        manifest_path = directory / 'manifest.json'
        manifest_path.write_text(json.dumps(manifest))
        return binary, manifest_path

    def trim(self, policy=None, *, dry_run=False, dependencies=None):
        with patch.object(cache, '_dependencies', side_effect=dependencies or (lambda binary: set())):
            return cache.trim(self.root, policy or cache.CachePolicy(0, 0, 0), 0,
                              dry_run=dry_run)

    def assert_blocked(self, receipt, *paths):
        self.assertEqual(receipt['state'], 'blocked', receipt)
        self.assertTrue(receipt['errors'], receipt)
        self.assertEqual(receipt['removed_files'], [])
        self.assertEqual(receipt['removed_allocated_bytes'], 0)
        for path in paths:
            self.assertTrue(path.exists(), path)

    def test_dry_run_records_plan_but_does_not_delete_or_claim_reclamation(self):
        object_file = self.write('debug/deps/orphan.rcgu.o')
        original = object_file.read_bytes()
        result = self.trim(dry_run=True)
        self.assertEqual(result['state'], 'planned', result)
        self.assertEqual(result['selected_files'], [str(object_file)])
        self.assertGreater(result['projected_removed_allocated_bytes'], 0)
        self.assertEqual(result['removed_allocated_bytes'], 0)
        self.assertEqual(result['removed_files'], [])
        self.assertEqual(object_file.read_bytes(), original)
        receipt = json.loads(Path(result['receipt_path']).read_text())
        self.assertTrue(receipt['dry_run'])
        self.assertEqual(receipt['state'], 'planned')

    def test_prebuild_preview_checks_space_without_joining_queue_or_creating_target(self):
        os.environ['CARGO_TARGET_DIR'] = str(self.root / 'new-target')
        stdout = io.StringIO()
        with patch.object(Path, 'cwd', return_value=self.root), \
             patch.object(cargo_run, 'build_lock', side_effect=AssertionError('joined the queue')), \
             patch.object(cache, 'trim_locked', side_effect=AssertionError('inventoried cache')), \
             redirect_stdout(stdout):
            status = cargo_run.main(['--trim-cache', '--dry-run', '--if-low-space', '--min-free-gib', '0'])
        check = json.loads(stdout.getvalue())
        self.assertEqual(status, 0)
        self.assertEqual(check['state'], 'reserve_met')
        self.assertEqual(check['min_free_bytes'], 0)
        self.assertEqual(set(check['free_bytes']), {'target', 'store'})
        self.assertFalse((self.root / 'new-target').exists())
        self.assertFalse(self.store.exists())

    def test_prebuild_preview_remeasures_both_volumes_after_waiting(self):
        policy = cache.CachePolicy(0, 0, 100)
        for before in ((99, 100), (100, 99)):
            with self.subTest(before=before), \
                 patch.object(cache, '_free_bytes', side_effect=[*before, 100, 100]) as measure, \
                 patch.object(cargo_run, 'build_lock', wraps=cargo_run.build_lock) as lock, \
                 patch.object(cache, 'trim_locked', side_effect=AssertionError('already recovered')):
                check = cache.trim(self.root, policy, 0, dry_run=True, if_low_space=True)
                self.assertEqual(check['state'], 'reserve_met')
                self.assertEqual([call.args[0] for call in measure.call_args_list], [self.target, self.store] * 2)
                lock.assert_called_once()

    def test_prebuild_preview_short_reserve_runs_full_plan_and_apply_rechecks(self):
        orphan = self.write('debug/deps/orphan.rcgu.o')
        policy = cache.CachePolicy(0, 0, 100, 0)
        with patch.object(cache.shutil, 'disk_usage', return_value=SimpleNamespace(free=99)):
            plan = cache.trim(self.root, policy, 0, dry_run=True, if_low_space=True)
        self.assertEqual(plan['state'], 'planned', plan)
        self.assertEqual(plan['prebuild_check']['state'], 'reserve_short')
        self.assertEqual(plan['selected_files'], [str(orphan)])
        self.assertTrue(orphan.exists())
        self.label()
        applied = self.trim(dependencies=lambda _: {orphan})
        self.assertEqual(applied['state'], 'trimmed', applied)
        self.assertTrue(orphan.exists())
        self.assertEqual(applied['removed_files'], [])

    def test_prebuild_preview_fails_closed_on_measurement_error_and_cannot_apply(self):
        with patch.object(cache.shutil, 'disk_usage', side_effect=PermissionError('unreadable')), \
             patch.object(cache, 'trim_locked', side_effect=AssertionError('unexpected trim')):
            with self.assertRaises(PermissionError):
                cache.trim(self.root, cache.CachePolicy(), 0, dry_run=True, if_low_space=True)
            with self.assertRaises(ValueError):
                cache.trim(self.root, cache.CachePolicy(), 0, if_low_space=True)

    def test_prebuild_preview_reports_shortfall_even_for_an_unregistered_volume(self):
        os.environ['CARGO_TARGET_DIR'] = str(self.root / 'new-target')
        with patch.object(cache, '_free_bytes', side_effect=[80, 110, 90, 110]):
            plan = cache.trim(self.root, cache.CachePolicy(0, 0, 100), 0, dry_run=True, if_low_space=True)
        self.assertEqual(plan['roots'], [])
        self.assertEqual(plan['prebuild_check']['free_bytes'], {'target': 90, 'store': 110})
        self.assertEqual(plan['prebuild_check']['state'], 'reserve_short')

    def test_labelled_libtest_preserves_required_object_and_all_other_inputs(self):
        binary, manifest = self.label()
        dependency = self.write('debug/deps/required.rcgu.o')
        orphan = self.write('debug/deps/orphan.rcgu.o')
        evidence = self.root / 'native-evidence.json'
        evidence.write_text('native observations')
        source = self.root / 'source.rs'
        source.write_text('fn main() {}')
        asset = self.root / 'retail.mix'
        asset.write_bytes(b'retail data')
        kept = {path: path.read_bytes() for path in (binary, manifest, dependency,
                                                    evidence, source, asset)}
        result = self.trim(dependencies=lambda executable: {dependency})
        self.assertEqual(result['state'], 'trimmed', result)
        self.assertEqual(result['removed_files'], [str(orphan)])
        self.assertEqual(result['removed_logical_bytes'], 8192)
        self.assertFalse(orphan.exists())
        for path, contents in kept.items():
            self.assertEqual(path.read_bytes(), contents, path)
        # Protecting lib tests must not turn them into host CLI executables.
        with self.assertRaisesRegex(ValueError, 'not a debug host bin'):
            cargo_run.resolve_labeled_binary(self.root, 'validation', 'libtest-hash', 'debug')

    def test_unlabelled_cached_executable_dependency_is_protected(self):
        binary = self.write('debug/examples/toy', content=b'\xcf\xfa\xed\xfeexample')
        dependency = self.write('debug/deps/required.rcgu.o')
        orphan = self.write('debug/deps/orphan.rcgu.o')
        seen = []
        def inspect(path):
            seen.append(path)
            return {dependency}
        result = self.trim(dependencies=inspect)
        self.assertEqual(result['state'], 'trimmed', result)
        self.assertIn(binary, seen)
        self.assertTrue(dependency.exists())
        self.assertFalse(orphan.exists())

    def test_missing_historical_debug_input_does_not_block_unrelated_orphan(self):
        binary, manifest = self.label()
        present = self.write('debug/deps/keep.rcgu.o')
        missing = self.target / 'debug/deps/already-gone.rcgu.o'
        orphan = self.write('debug/deps/orphan.rcgu.o')
        receipt = self.trim(dependencies=lambda _: {present, missing})
        self.assertEqual(receipt['state'], 'trimmed', receipt)
        self.assertFalse(orphan.exists())
        self.assertTrue(present.exists())
        self.assertTrue(binary.exists())
        self.assertEqual(receipt['degraded_debug_inputs'],
                         {str(binary): [str(missing)]})

    def test_dependency_cache_reuses_inspection_but_rechecks_missing_inputs(self):
        binary, _ = self.label()
        missing = self.target / 'debug/deps/restored.rcgu.o'
        with patch.object(cache, '_dependencies', return_value={missing}) as inspect:
            first = cache.trim(self.root, cache.CachePolicy(0, 0, 1 << 60), 0, dry_run=True)
            self.assertEqual(first['state'], 'planned', first)
            missing.parent.mkdir(parents=True, exist_ok=True)
            missing.write_bytes(b'restored object')
            second = cache.trim(self.root, cache.CachePolicy(0, 0, 0), 0, dry_run=True)
        self.assertEqual(inspect.call_count, 1)
        self.assertEqual(second['degraded_debug_inputs'], {})
        self.assertNotIn(str(missing), second['selected_files'])
        self.assertEqual(second['inspection_cache']['hits'], 1)

    def test_inspector_versions_reuse_only_their_own_references_and_stay_bounded(self):
        binary, _ = self.label()
        objects = {rev: self.write(f'debug/deps/{rev}.rcgu.o') for rev in 'abc'}
        legacy = self.store / 'inspections' / (hashlib.sha256(str(binary).encode()).hexdigest() + '.json')
        for revision, hits in [('a', 0), ('b', 0), ('a', 1), ('b', 1), ('c', 0), ('a', 0)]:
            with self.subTest(revision=revision), patch.object(cache, '_inspection_revision', return_value=revision):
                result = self.trim(dry_run=True, dependencies=lambda _: {objects[revision]})
                self.assertEqual(result['state'], 'planned', result)
                self.assertEqual(result['inspection_cache']['hits'], hits)
                self.assertEqual(set(result['selected_files']),
                                 {str(path) for name, path in objects.items() if name != revision})
                # A checkout using the old format still replaces its own record.
                legacy.write_text(json.dumps({'binary': str(binary), 'revision': 'legacy'}))

    def test_full_preview_builds_matching_digest_without_a_second_directory_walk(self):
        self.label()
        self.write('debug/incremental/crate-1/s-final/object.o')
        self.write('debug/deps/orphan.rcgu.o')
        with patch.object(cache, '_cache_state', side_effect=AssertionError('walked the cache twice')):
            preview = self.trim(dry_run=True)
        self.assertEqual(preview['state'], 'planned', preview)
        self.assertEqual(preview['cache_state'], cache._cache_state(self.root, self.store))
        self.write('debug/deps/new.rcgu.o')
        self.assertNotEqual(preview['cache_state'], cache._cache_state(self.root, self.store))

    def test_changed_label_checksum_invalidates_both_inspector_results(self):
        binary, manifest = self.label()
        orphan = self.write('debug/deps/orphan.rcgu.o')
        for revision in ('a', 'b'):
            with patch.object(cache, '_inspection_revision', return_value=revision):
                self.assertEqual(self.trim(dry_run=True)['state'], 'planned')
        changed = json.loads(manifest.read_text())
        changed['artifacts'][0]['sha256'] = '0' * 64
        manifest.write_text(json.dumps(changed))
        for revision in ('a', 'b'):
            with patch.object(cache, '_inspection_revision', return_value=revision):
                result = self.trim()
            self.assert_blocked(result, orphan, binary)
            self.assertIn('SHA-256 mismatch', result['errors'][0])

    def test_missing_dependency_appearing_during_inspection_blocks_deletion(self):
        binary, _ = self.label()
        missing = self.target / 'debug/deps/restored.rcgu.o'
        orphan = self.write('debug/deps/orphan.rcgu.o')
        original = cache._dependency_identity
        calls = 0
        def raced(path):
            nonlocal calls
            result = original(path)
            if path == missing:
                calls += 1
                if calls == 1:
                    missing.write_bytes(b'restored')
            return result
        with patch.object(cache, '_dependency_identity', side_effect=raced):
            result = self.trim(dependencies=lambda _: {missing})
        self.assert_blocked(result, orphan)

    @unittest.skipIf(os.name == 'nt', 'symlink privilege varies on Windows')
    def test_missing_path_beneath_dangling_symlink_is_not_accepted(self):
        self.label()
        orphan = self.write('debug/deps/orphan.rcgu.o')
        link = self.root / 'linked'
        link.symlink_to(self.root / 'gone', target_is_directory=True)
        result = self.trim(dependencies=lambda _: {link / 'missing.o'})
        self.assert_blocked(result, orphan)

    def test_cached_failure_retries_after_binary_or_inspector_changes(self):
        binary, manifest = self.label()
        orphan = self.write('debug/deps/orphan.rcgu.o')
        with patch.object(cache, '_dependencies', side_effect=ValueError('unsupported fixture')) as inspect:
            first = cache.trim(self.root, cache.CachePolicy(0, 0, 0), 0)
            second = cache.trim(self.root, cache.CachePolicy(0, 0, 0), 0)
        self.assertEqual(inspect.call_count, 1)
        self.assert_blocked(first, orphan)
        self.assert_blocked(second, orphan)
        self.assertEqual(second['inspection_cache']['failure_hits'], 1)
        with patch.object(cache, '_inspection_revision', return_value='updated-inspector'):
            third = self.trim()
        self.assertEqual(third['state'], 'trimmed', third)
        self.assertFalse(orphan.exists())

    def test_cached_label_identity_does_not_hide_replaced_binary(self):
        binary, manifest = self.label()
        self.write('debug/deps/orphan.rcgu.o')
        first = self.trim(dry_run=True)
        self.assertEqual(first['state'], 'planned', first)
        previous = binary.stat()
        binary.write_bytes(b'changed bytes with restored timestamp')
        os.utime(binary, ns=(previous.st_atime_ns, previous.st_mtime_ns))
        result = self.trim(dry_run=True)
        self.assert_blocked(result, binary)
        self.assertIn('SHA-256 mismatch', result['errors'][0])

    def test_unknown_inode_inspections_are_never_reused(self):
        binary, _ = self.label()
        self.write('debug/deps/orphan.rcgu.o')
        original = cache._identity
        def unidentified(path):
            identity = original(path)
            return (identity[0], 0, *identity[2:]) if path == binary else identity
        with patch.object(cache, '_identity', side_effect=unidentified), \
             patch.object(cache, '_dependencies', return_value=set()) as inspect:
            for _ in range(2):
                receipt = cache.trim(self.root, cache.CachePolicy(0, 0, 0), 0, dry_run=True)
                self.assertEqual(receipt['state'], 'planned', receipt)
        self.assertEqual(inspect.call_count, 2)

    def test_unchanged_failed_inspection_retries_after_backoff(self):
        self.label()
        self.write('debug/deps/orphan.rcgu.o')
        with patch.object(cache.time, 'time', return_value=1000), \
             patch.object(cache, '_dependencies', side_effect=ValueError('temporary failure')):
            first = cache.trim(self.root, cache.CachePolicy(0, 0, 0), 0, dry_run=True)
        self.assert_blocked(first)
        with patch.object(cache.time, 'time', return_value=1301):
            result = self.trim(dry_run=True)
        self.assertEqual(result['state'], 'planned', result)

    def test_total_budget_stops_after_oldest_sufficient_object(self):
        oldest = self.write('release/deps/old.rcgu.o', age=10)
        newest = self.write('release/deps/new.rcgu.o', age=20)
        allocated = cache._allocated(newest.stat())
        result = self.trim(cache.CachePolicy(allocated, 1 << 40, 0))
        self.assertEqual(result['removed_files'], [str(oldest)], result)
        self.assertTrue(newest.exists())
        self.assertEqual(result['unmet_targets']['cache_bytes'], 0)

    def test_directory_entry_zero_file_ids_do_not_hide_or_make_objects_shared(self):
        first = self.write('debug/deps/first.rcgu.o', age=10)
        second = self.write('debug/deps/second.rcgu.o', age=20)
        expected_bytes = cache._allocated(first.lstat()) + cache._allocated(second.lstat())
        original_scandir = os.scandir
        class WindowsEntry:
            def __init__(self, entry):
                self.entry = entry

            def __getattr__(self, name):
                return getattr(self.entry, name)

            def stat(self, **kwargs):
                original = self.entry.stat(**kwargs)
                fields = {name: getattr(original, name) for name in dir(original)
                          if name.startswith('st_')}
                # CPython's Windows DirEntry.stat reports zero for these fields,
                # while Path.lstat supplies the file's usable identity/link count.
                fields.update(st_dev=0, st_ino=0, st_nlink=0)
                return SimpleNamespace(**fields)

        @contextmanager
        def windows_entries(path):
            with original_scandir(path) as entries:
                yield (WindowsEntry(entry) for entry in entries)

        with patch.object(cache.os, 'scandir', side_effect=windows_entries):
            result = self.trim(dry_run=True)
        self.assertEqual(result['cache_allocated_bytes'], expected_bytes, result)
        self.assertEqual(set(result['selected_files']), {str(first), str(second)}, result)
        self.assertEqual(result['state'], 'planned', result)
        self.assertTrue(first.exists())
        self.assertTrue(second.exists())

    def test_unidentified_file_ids_are_accounted_individually_for_cache_budget(self):
        first = self.write('debug/deps/first.rcgu.o', age=10)
        second = self.write('debug/deps/second.rcgu.o', content=b'x' * 16384, age=20)
        third = self.write('debug/deps/third.rcgu.o', content=b'x' * 24576, age=30)
        original_lstat = Path.lstat
        sizes = {path: cache._allocated(path.lstat()) for path in (first, second, third)}
        def no_file_id(path, *args, **kwargs):
            actual = original_lstat(path, *args, **kwargs)
            if path in sizes:
                fields = {name: getattr(actual, name) for name in dir(actual)
                          if name.startswith('st_')}
                fields['st_ino'] = 0
                return SimpleNamespace(**fields)
            return actual
        with patch.object(Path, 'lstat', new=no_file_id):
            result = self.trim(cache.CachePolicy(sizes[second] + sizes[third], 1 << 40, 0))
        self.assertEqual(result['cache_allocated_bytes'], sum(sizes.values()), result)
        self.assertEqual(result['removed_files'], [str(first)], result)
        self.assertFalse(first.exists())
        self.assertTrue(second.exists())
        self.assertTrue(third.exists())

    def test_free_space_target_trims_even_under_cache_budgets(self):
        orphan = self.write('debug/deps/orphan.rcgu.o')
        with patch.object(cache.shutil, 'disk_usage', return_value=SimpleNamespace(free=100)):
            result = self.trim(cache.CachePolicy(1 << 40, 1 << 40, 200))
        self.assertEqual(result['removed_files'], [str(orphan)], result)
        self.assertEqual(result['free_before'], result['free_after'])
        # Allocated bytes unlinked and the actual volume free-space observation
        # are separate facts; a clone/snapshot may prevent observed recovery.
        self.assertGreater(result['removed_allocated_bytes'], 0)
        self.assertEqual(set(result['unmet_targets']['free_bytes'].values()), {100})

    def test_actual_free_space_shortfall_uses_more_cold_objects_than_dry_plan(self):
        first = self.write('debug/deps/first.rcgu.o', age=10)
        second = self.write('debug/deps/second.rcgu.o', age=20)
        policy = cache.CachePolicy(1 << 40, 1 << 40, 200, 0)
        with patch.object(cache.shutil, 'disk_usage', return_value=SimpleNamespace(free=100)):
            plan = self.trim(policy, dry_run=True)
            result = self.trim(policy)
        self.assertEqual(plan['selected_files'], [str(first)], plan)
        self.assertEqual(result['removed_files'], [str(first), str(second)], result)
        self.assertEqual(set(result['unmet_targets']['free_bytes'].values()), {100})

    def test_short_reserve_is_restored_with_headroom(self):
        first = self.write('debug/deps/first.rcgu.o', age=10)
        second = self.write('debug/deps/second.rcgu.o', age=20)
        allocated = cache._allocated(first.stat())
        with patch.object(cache.shutil, 'disk_usage', return_value=SimpleNamespace(free=100)):
            exact = self.trim(cache.CachePolicy(1 << 40, 1 << 40, 200, 0), dry_run=True)
            roomy = self.trim(cache.CachePolicy(1 << 40, 1 << 40, 200, allocated), dry_run=True)
        self.assertEqual(exact['selected_files'], [str(first)], exact)
        self.assertEqual(roomy['selected_files'], [str(first), str(second)], roomy)
        # Headroom applies once the reserve is short, never to an intact one.
        with patch.object(cache.shutil, 'disk_usage', return_value=SimpleNamespace(free=200)):
            intact = self.trim(cache.CachePolicy(1 << 40, 1 << 40, 200, 1 << 40))
        self.assertEqual(intact['state'], 'under_budget', intact)
        self.assertTrue(first.exists() and second.exists())

    def used(self, profile, seconds_ago, *, checkout=None, target=None):
        """Register a run of `profile` that long ago, as cargo_run does around Cargo."""
        with patch.object(cache.time, 'time', return_value=time.time() - seconds_ago):
            cache.register_locked(checkout or self.root, self.store, target or self.target, profile=profile)

    def worktree(self, name):
        """Another live checkout of this repository and its owned cache directory."""
        if subprocess.run(['git', '-C', str(self.root), 'rev-parse', '-q', '--verify', 'HEAD'],
                          capture_output=True).returncode:
            subprocess.run(['git', '-C', str(self.root), '-c', 'user.name=Test', '-c',
                            'user.email=test@example.invalid', 'commit', '-q', '--allow-empty', '-m', 'initial'],
                           check=True)
        checkout = self.root / 'worktrees' / name
        subprocess.run(['git', '-C', str(self.root), 'worktree', 'add', '-q', '--detach', str(checkout)],
                       check=True)
        target = cargo_run.owned_target(checkout, cargo_run.build_store(checkout)[1])
        target.mkdir(parents=True)
        return checkout, target

    def sessions(self, target, profile):
        """The newest finalized session of two crates in one cache profile."""
        paths = [self.put(target, f'{profile}/incremental/{crate}/s-final/object.o')
                 for crate in ('crate-1', 'crate-2')]
        # A warm no-op build updates the registry without rewriting its files.
        for path in paths:
            os.utime(path, (100, 100))
        return paths

    def test_budgets_evict_idle_profiles_whole_and_least_recently_used_first(self):
        hour = cache.ACTIVE_PROFILE_SECONDS
        sessions = {profile: self.sessions(self.target, profile) for profile in ('fast', 'debug', 'release')}
        self.used('fast', 3 * hour)
        self.used('debug', 2 * hour)
        self.used('release', 60)
        size = cache._allocated(sessions['fast'][0].stat())
        # One session over the budget takes the least recently used profile whole.
        result = self.trim(cache.CachePolicy(5 * size, 1 << 40, 0))
        self.assertEqual(set(result['removed_files']), set(map(str, sessions['fast'])), result)
        self.assertEqual(result['evicted_profiles'], [str(self.target / 'fast')], result)
        # No budget takes the working set of a profile used within the window.
        result = self.trim(cache.CachePolicy(0, 0, 0))
        self.assertEqual(set(result['removed_files']), set(map(str, sessions['debug'])), result)
        self.assertTrue(all(path.exists() for path in sessions['release']))
        self.assertGreater(result['unmet_targets']['incremental_bytes'], 0)

    def test_other_caches_are_ranked_by_their_registered_runs(self):
        hour = cache.ACTIVE_PROFILE_SECONDS
        sessions = {}
        for name, ago in (('newer', 2 * hour), ('older', 3 * hour)):
            checkout, target = self.worktree(name)
            sessions[name] = self.sessions(target, 'debug')
            self.used('debug', ago, checkout=checkout, target=target)
        sessions['current'] = self.sessions(self.target, 'debug')
        self.used('debug', 60)
        size = cache._allocated(sessions['current'][0].stat())
        result = self.trim(cache.CachePolicy(5 * size, 1 << 40, 0))
        self.assertEqual(set(result['removed_files']), set(map(str, sessions['older'])), result)
        self.assertTrue(all(path.exists() for path in sessions['newer'] + sessions['current']))

    def test_low_space_keeps_recent_working_sets_even_when_below_the_floor(self):
        older = self.sessions(self.target, 'debug')
        self.used('debug', 120)
        checkout, other = self.worktree('other')
        recent = self.sessions(other, 'fast')
        self.used('fast', 30, checkout=checkout, target=other)
        policy = cache.CachePolicy(0, 0, 200, 1 << 30)
        with patch.object(cache.shutil, 'disk_usage', return_value=SimpleNamespace(free=100)):
            for preview in (True, False):
                result = self.trim(policy, dry_run=preview)
                self.assertEqual(result['errors'], [])
                self.assertEqual(result['removable_groups'], 0)
                self.assertEqual(result['selected_files'], [])
                self.assertEqual(result['evicted_profiles'], [])
                self.assertEqual(set(result['unmet_targets']['free_bytes'].values()), {100})
        self.assertTrue(all(path.exists() for path in older + recent))

    def test_cold_profile_can_restore_reserve_without_sacrificing_warm_one_for_headroom(self):
        cold = self.sessions(self.target, 'fast')
        warm = self.sessions(self.target, 'debug')
        self.used('fast', 2 * cache.ACTIVE_PROFILE_SECONDS)
        self.used('debug', 60)
        size = cache._allocated(cold[0].stat())
        policy = cache.CachePolicy(0, 0, 100 + size, 10 * size)
        def available(_):
            return SimpleNamespace(free=100 + sum(size for path in cold if not path.exists()))
        with patch.object(cache.shutil, 'disk_usage', side_effect=available):
            plan = self.trim(policy, dry_run=True)
            result = self.trim(policy)
        self.assertEqual(set(plan['selected_files']), set(map(str, cold)), plan)
        self.assertEqual(plan['evicted_profiles'], [str(self.target / 'fast')])
        self.assertEqual(result['removed_files'], plan['selected_files'])
        self.assertEqual(set(result['unmet_targets']['free_bytes'].values()), {0})
        self.assertTrue(all(path.exists() for path in warm))
        self.assertEqual(plan['profile_last_use'][str(self.target / 'debug')],
                         json.loads((self.store / 'cache-roots.json').read_text())['roots'][
                             str(self.target)]['profile_use_unix']['debug'])

    def test_shortfall_after_disposal_never_falls_back_to_recent_sessions(self):
        recent = self.sessions(self.target, 'debug')
        orphan = self.write('debug/deps/orphan.rcgu.o')
        self.used('debug', 60)
        # Shared blocks can make a deletion release less than the plan predicted.
        with patch.object(cache.shutil, 'disk_usage', return_value=SimpleNamespace(free=100)):
            result = self.trim(cache.CachePolicy(0, 0, 101, 0))
        self.assertEqual(result['removed_files'], [str(orphan)], result)
        self.assertEqual(set(result['unmet_targets']['free_bytes'].values()), {1})
        self.assertTrue(all(path.exists() for path in recent))

    def test_queued_checkout_protects_its_idle_incremental_sessions(self):
        kept = self.sessions(self.target, 'debug')
        self.used('debug', 7200)
        with cargo_run.file_lock(self.store / 'checkouts' / f'{self.namespace}.lock', time.monotonic() + 1):
            result = self.trim(cache.CachePolicy(0, 0, 0))
        self.assertEqual(result['removed_files'], [])
        self.assertEqual(result['lock_protected_namespaces'], [self.namespace])
        self.assertTrue(all(path.exists() for path in kept))

    def test_build_queuing_during_inspection_stops_cleanup_before_any_unlink(self):
        kept = self.sessions(self.target, 'debug')
        orphan = self.write('debug/deps/orphan.rcgu.o')
        self.used('debug', 7200)
        self.label()
        lock = self.store / 'checkouts' / f'{self.namespace}.lock'
        lock.parent.mkdir(exist_ok=True)
        lock.touch()
        for preview in (True, False):
            with self.subTest(preview=preview), ExitStack() as queued:
                def inspect(binary):
                    queued.enter_context(cargo_run.file_lock(lock, time.monotonic()))
                    return set()
                with patch.object(cache, '_inspection_revision', return_value=str(preview)):
                    result = self.trim(dry_run=preview, dependencies=inspect)
                self.assert_blocked(result, orphan, *kept)
                self.assertIn('requested an idle cache', result['errors'][0])
        self.assertEqual(self.trim()['state'], 'trimmed')
        self.assertFalse(any(path.exists() for path in [orphan, *kept]))

    def test_checkout_reserved_through_working_set_deletion_and_released_afterward(self):
        kept = self.sessions(self.target, 'debug')
        self.used('debug', 7200)
        unlink = Path.unlink
        reserved = []
        def verify_lock(path, *args, **kwargs):
            if path in kept:
                reserved.append(cache._checkout_running(self.store, self.namespace))
            return unlink(path, *args, **kwargs)
        with patch.object(Path, 'unlink', new=verify_lock):
            result = self.trim()
        self.assertEqual(result['state'], 'trimmed', result)
        self.assertEqual(reserved, [True, True])
        self.assertFalse(cache._checkout_running(self.store, self.namespace))

    def test_short_reserve_clears_an_idle_profile(self):
        hour = cache.ACTIVE_PROFILE_SECONDS
        tests = self.write('debug/deps/vera20k_core-0123456789abcdef', content=b'\xcf\xfa\xed\xfetests')
        named = self.write('debug/deps/vera20k_core-0123456789abcdef.core.0.rcgu.o')
        game = self.write('debug/vera20k', content=b'\xcf\xfa\xed\xfegame')
        cargo_run.publish_binaries(self.store, self.namespace, self.target, {game})
        output = [tests, named, game] + [self.write(relative) for relative in (
            'debug/.cargo-lock', 'debug/.fingerprint/crate-0123/lib-crate',
            'debug/build/crate-0123/out/generated.rs', 'debug/deps/libcrate-0123456789abcdef.rlib')]
        required = self.write('debug/deps/required.rcgu.o')
        label, _ = self.label()
        # A link outside the caches keeps an executable, and so what it names.
        linked = self.write('debug/deps/tool-0123456789abcdef', content=b'\xcf\xfa\xed\xfetool')
        os.link(linked, self.root / 'tool')
        linked_object = self.write('debug/deps/tool-0123456789abcdef.tool.0.rcgu.o')
        sidecar = self.write('debug/vera20k.dSYM/Contents/Resources/DWARF/vera20k')
        active = self.write('fast/deps/libcrate-0123456789abcdef.rlib')
        checkout, busy = self.worktree('busy')
        running = self.put(busy, 'debug/deps/libcrate-0123456789abcdef.rlib')
        os.utime(running, (100, 100))
        self.used('debug', 2 * hour)
        self.used('fast', 60)
        self.used('debug', 2 * hour, checkout=checkout, target=busy)
        names = {tests: {named}, label: {required}, linked: {linked_object}}
        dependencies = lambda binary: names.get(binary, set())
        # The budgets alone never clear a profile.
        budgets = self.trim(cache.CachePolicy(0, 0, 0), dependencies=dependencies)
        self.assertEqual(budgets['removed_files'], [], budgets)
        with patch.object(cache.shutil, 'disk_usage', return_value=SimpleNamespace(free=100)), \
                cargo_run.file_lock(self.store / 'checkouts' / f'{busy.name}.lock', time.monotonic() + 5):
            result = self.trim(cache.CachePolicy(1 << 40, 1 << 40, 200, 0), dependencies=dependencies)
        self.assertEqual(result['state'], 'trimmed', result)
        self.assertEqual(set(result['removed_files']), set(map(str, output)), result)
        self.assertEqual(result['evicted_profiles'], [str(self.target / 'debug')], result)
        self.assertEqual(result['lock_protected_namespaces'], [busy.name], result)
        # What a saved or kept executable names stays, and so does a debug sidecar;
        # a profile used within the hour and a checkout whose run holds its lock
        # keep their files.
        self.assertTrue(all(path.exists() for path in (
            required, label, linked, linked_object, sidecar, active, running)))
        # No empty fingerprint tree is left to pass for a seed source (_cargo_seed).
        self.assertFalse((self.target / 'debug' / '.fingerprint').exists())

    def test_idle_maintenance_preserves_whole_recent_checkout_and_saved_inputs(self):
        old = self.write('debug/deps/libold.rlib')
        needed = self.write('debug/deps/saved.rcgu.o')
        self.write('debug/.fingerprint/crate/fingerprint')
        self.used('debug', 7200)
        label, _ = self.label()
        active, target = self.worktree('active')
        cached = [self.put(target, 'debug/deps/orphan.rcgu.o'), *self.sessions(target, 'debug')]
        self.used('debug', 20, checkout=active, target=target)
        self.put(target, 'debug/.fingerprint/crate/fingerprint')
        with patch.object(cache.shutil, 'disk_usage', return_value=SimpleNamespace(free=100)), \
                patch.object(storage_maintenance, '_open_roots', return_value=set()), \
                patch.object(cache, '_dependencies', side_effect=lambda binary: {needed}):
            preview = storage_maintenance.maintain(self.root, dry_run=True)
            self.assertEqual(preview['state'], 'planned', preview)
            self.assertTrue(old.exists())
            result = storage_maintenance.maintain(self.root)
            self.assertEqual(result['state'], 'trimmed', result)
            self.assertEqual(storage_maintenance.maintain(self.root)['state'], 'cooldown')
        self.assertFalse(old.exists())
        self.assertTrue(all(path.exists() for path in [label, needed, *cached]))
        self.assertIsNone(cache._last_applied_pass(self.store))
        self.assertEqual(json.loads(Path(result['receipt']).read_text())['removed_count'], 2)

    def test_recent_incremental_file_protects_profile_with_stale_registration(self):
        self.used('debug', 7200)
        library = self.write('debug/deps/libold.rlib')
        fingerprint = self.write('debug/.fingerprint/crate/fingerprint')
        graph = self.write('debug/incremental/crate-1/s-final/dep-graph.bin',
                           age=time.time() - 60)
        with (patch.object(cache.shutil, 'disk_usage', return_value=SimpleNamespace(free=100)),
              patch.object(storage_maintenance, '_open_roots', return_value=set())):
            result = storage_maintenance.maintain(self.root)
        self.assertEqual(result['state'], 'trimmed', result)
        self.assertEqual(result['removed_bytes'], 0)
        self.assertTrue(all(path.exists() for path in (library, fingerprint, graph)))

    def test_idle_maintenance_never_queues_or_scans_above_trigger(self):
        with patch.object(cache.shutil, 'disk_usage', return_value=SimpleNamespace(free=30_000_000_000)), \
                patch.object(cargo_run, 'build_store', side_effect=AssertionError):
            self.assertEqual(storage_maintenance.maintain(self.root)['state'], 'reserve_met')
        with patch.object(cache.shutil, 'disk_usage', return_value=SimpleNamespace(free=1)), \
                cargo_run.file_lock(self.store / 'cargo.lock', time.monotonic() + 1):
            self.assertEqual(storage_maintenance.maintain(self.root)['state'], 'busy')
            self.assertFalse(list((self.store / 'cargo.waiters').glob('*.wait')))
        with patch.object(cache.shutil, 'disk_usage', side_effect=[
                SimpleNamespace(free=1), SimpleNamespace(free=30_000_000_000)]):
            self.assertEqual(storage_maintenance.maintain(self.root)['state'], 'reserve_met')

    def test_maintenance_joins_fifo_only_with_sustained_pressure_and_cold_cache(self):
        self.used('debug', 7200)
        self.write('debug/.fingerprint/crate/fingerprint')
        with patch.object(cache.shutil, 'disk_usage', return_value=SimpleNamespace(free=27_000_000_000)), \
                patch.object(storage_maintenance, '_open_roots', return_value=set()), \
                patch.object(cargo_run, 'build_processes', return_value=['cargo']), \
                patch.object(cargo_run, 'build_lock', side_effect=TimeoutError) as lock:
            self.assertEqual(storage_maintenance.maintain(self.root)['state'], 'busy')
            lock.assert_not_called()
            self.assertEqual(storage_maintenance.maintain(self.root, sustained=True)['state'], 'busy')
            lock.assert_called_once_with(self.store / 'cargo.lock', 1800)

    def test_queued_visit_refreshes_measurements_and_honors_a_new_sweep(self):
        self.used('debug', 7200)
        queued = []
        low = SimpleNamespace(free=24_000_000_000)
        high = SimpleNamespace(free=34_000_000_000)
        with patch.object(cache.shutil, 'disk_usage', side_effect=[low, high]), \
                patch.object(storage_maintenance, '_cold_roots', return_value={self.target}), \
                patch.object(cargo_run, 'build_lock', side_effect=TimeoutError):
            result = storage_maintenance.maintain(self.root, sustained=True, on_queue=queued.append)
            self.assertEqual(queued, [dict(state='queued', free_bytes=low.free)])
            self.assertEqual(result, dict(state='reserve_met', free_bytes=high.free))

        @contextmanager
        def wait_for_sweep(path, seconds):
            cache._write(self.store / 'idle-sweep.json', {})
            yield

        with patch.object(cache.shutil, 'disk_usage', return_value=low), \
                patch.object(storage_maintenance, '_cold_roots', return_value={self.target}), \
                patch.object(cargo_run, 'build_lock', side_effect=wait_for_sweep), \
                patch.object(cache, 'trim_locked', side_effect=AssertionError):
            result = storage_maintenance.maintain(self.root, sustained=True)
            self.assertEqual(result['state'], 'cooldown')

    @unittest.skipUnless(os.name == 'posix', 'lsof process inspection')
    def test_development_server_protects_only_its_checkout(self):
        target = self.target.with_name('other')
        checkouts = {self.target: self.root, target: self.root.with_name('linked')}
        other = checkouts[target]
        names = [other / 'launcher/node_modules/server', self.store / 'cargo.lock',
                 self.target.with_name('unrelated') / 'debug/game', self.root.with_name(self.root.name + '2')]
        output = b''.join(b'fcwd\0n' + os.fsencode(name) + b'\0\n' for name in names)
        with patch.object(subprocess, 'check_output', return_value=output):
            self.assertEqual(storage_maintenance._open_roots(checkouts), {target})
        with patch.object(subprocess, 'check_output', return_value=b'n' + os.fsencode(self.target / 'debug/app')):
            self.assertEqual(storage_maintenance._open_roots(checkouts), {self.target})

    def test_maintenance_observes_distinct_abandoned_and_live_grace_periods(self):
        gone = self.abandoned()
        recent = self.abandoned('recent', idle=cache.ABANDONED_SECONDS - 60)
        timing = self.abandoned('timing')
        self.used('debug', 1200)
        self.put(timing, 'cargo-timings/report.html')
        for target in (gone, recent, self.target):
            self.put(target, 'debug/.fingerprint/crate/fingerprint')
        with patch.object(cache.shutil, 'disk_usage', return_value=SimpleNamespace(free=1)), \
                patch.object(storage_maintenance, '_open_roots', return_value=set()):
            result = storage_maintenance.maintain(self.root)
            self.assertEqual(result['state'], 'trimmed', result)
        self.assertFalse(gone.exists())
        self.assertTrue(all(path.exists() for path in (recent, timing, self.target)))

    def test_idle_maintenance_skips_open_and_locked_caches(self):
        self.used('debug', 7200)
        file = self.write('debug/.fingerprint/crate/fingerprint')
        with patch.object(cache.shutil, 'disk_usage', return_value=SimpleNamespace(free=1)), \
                patch.object(storage_maintenance, '_open_roots', return_value={self.target}):
            self.assertEqual(storage_maintenance.maintain(self.root)['state'], 'no_idle_cache')
        with patch.object(cache.shutil, 'disk_usage', return_value=SimpleNamespace(free=1)), \
                cargo_run.file_lock(self.store / 'checkouts' / f'{self.namespace}.lock', time.monotonic() + 1):
            self.assertEqual(storage_maintenance.maintain(self.root)['state'], 'no_idle_cache')
        self.assertTrue(file.exists())

    def _variants(self, ages, profile='debug', name='example'):
        self.write(f'{profile}/.fingerprint/crate/fingerprint')
        result = []
        for i, seconds in enumerate(ages):
            path = f'{profile}/incremental/{name}-{i:013d}/s-hp0mw9luv5-02f270t-3ng930jof3hmy262n56hrmjzq'
            for marker in ('query-cache.bin', 'dep-graph.bin', 'work-products.bin'):
                self.write(f'{path}/{marker}', content=b'RSIC' + bytes(8192), age=100000 - seconds)
            result.append(self.target / path)
        self.used(profile, 1200)
        return result

    def test_old_variants_never_evict_profile_or_two_newest_hashes(self):
        old, middle, newest = self._variants([12000, 11000, 10000])
        other = self._variants([14000], name='unrelated')
        fast = self._variants([13000, 12000], profile='fast')
        kept = self.write('debug/deps/current.rcgu.o')
        fingerprint = self.target / 'debug/.fingerprint/crate/fingerprint'
        with patch.object(cache.shutil, 'disk_usage', return_value=SimpleNamespace(free=21_000_000_000)), \
                patch.object(storage_maintenance, '_open_roots', return_value=set()), \
                patch.object(storage_maintenance, 'VARIANT_MINIMUM', 1):
            preview = storage_maintenance.maintain(self.root, dry_run=True)
            self.assertEqual(preview['state'], 'planned', preview)
            self.assertTrue(old.is_dir())
            result = storage_maintenance.maintain(self.root)
        self.assertEqual(result['state'], 'trimmed', result)
        self.assertEqual(result['profiles'], [])
        self.assertFalse(old.exists())
        self.assertTrue(all(path.exists() for path in (middle, newest, *other, *fast, kept, fingerprint)))
        receipt = json.loads(Path(result['receipt']).read_text())
        self.assertEqual(receipt['eligible_old_variants'], [str(old)])
        self.assertEqual(receipt['removed_count'], 3)

    def test_old_variants_require_age_unambiguous_order_and_complete_sessions(self):
        now = 100000
        old, middle, newest = self._variants([9000, 9000, 7200])
        def eligible():
            return storage_maintenance._variant_sessions(self.target / 'debug', now)
        self.assertEqual(eligible(), {})
        os.utime(middle / 'work-products.bin', (now - 8000, now - 8000))
        self.assertEqual(set(eligible()), {old})
        extra = old.parent / 's-hp0mw9luv5-02f270t-working'
        extra.mkdir()
        self.assertEqual(eligible(), {})
        extra.rmdir()
        os.utime(old / 'dep-graph.bin', (now - 1200, now - 1200))
        # The refreshed graph becomes newest, making the former middle
        # hash the only candidate. None qualify within the hour.
        self.assertEqual(set(eligible()), {middle})
        self.assertEqual(storage_maintenance._variant_sessions(self.target / 'debug', now - 5400), {})
        os.utime(old / 'dep-graph.bin', (now - 9000, now - 9000))
        (newest / 'work-products.bin').unlink()
        self.assertEqual(eligible(), {})

    def test_old_variant_policy_respects_minimum_backoff_locks_and_open_handles(self):
        old, _, _ = self._variants([20000, 12000, 7000])
        def query():
            return storage_maintenance._old_variants(self.root, self.store, time.time())
        self.assertEqual(query(), set())
        with patch.object(storage_maintenance, 'VARIANT_MINIMUM', 1), \
                patch.object(storage_maintenance, '_open_roots', return_value=set()) as opened:
            self.assertEqual(query(), {old})
            with cargo_run.file_lock(self.store / 'checkouts' / (self.namespace + '.lock'), time.monotonic()):
                self.assertEqual(query(), set())
            opened.return_value = {self.target}
            self.assertEqual(query(), set())
            opened.return_value = set()
            self.used('debug', 120)
            self.assertEqual(query(), set())

    def test_opening_checkout_during_inspection_cancels_variant_removal(self):
        old, _, _ = self._variants([20000, 12000, 7000])
        with patch.object(cache.shutil, 'disk_usage', return_value=SimpleNamespace(free=21_000_000_000)), \
                patch.object(storage_maintenance, '_open_roots', side_effect=[set(), {self.target}]), \
                patch.object(storage_maintenance, 'VARIANT_MINIMUM', 1):
            result = storage_maintenance.maintain(self.root)
        self.assertEqual(result['state'], 'blocked')
        self.assertTrue(old.is_dir())
        self.assertIn('activity changed', result['errors'][0])

    def test_old_variant_with_label_input_or_recent_object_stays_whole(self):
        required, warm, _, _ = self._variants([22000, 20000, 12000, 7000])
        label, _ = self.label()
        dependency = self.write(required.relative_to(self.target) / 'required.o')
        recent = self.write(warm.relative_to(self.target) / 'new.o', age=time.time())
        with patch.object(cache.shutil, 'disk_usage', return_value=SimpleNamespace(free=21_000_000_000)), \
                patch.object(storage_maintenance, '_open_roots', return_value=set()), \
                patch.object(storage_maintenance, 'VARIANT_MINIMUM', 1), \
                patch.object(cache, '_dependencies', side_effect=lambda binary: {dependency}):
            result = storage_maintenance.maintain(self.root)
        self.assertEqual(result['state'], 'trimmed', result)
        self.assertEqual(result['removed_bytes'], 0)
        self.assertTrue(all(path.exists() for path in (recent, dependency, label,
                                                       required / 'dep-graph.bin', warm / 'dep-graph.bin')))

    def test_a_cleared_profile_leaves_no_directory_so_its_next_build_seeds(self):
        # rustc keeps a lock file beside each session, and a stopped build leaves
        # its session -working; cargo_run seeds only a missing profile directory.
        files = [self.write(relative) for relative in (
            'debug/deps/libcrate-0123456789abcdef.rlib', 'debug/.fingerprint/crate-0123/lib-crate',
            'debug/incremental/crate-1/s-final-1abc/object.o',
            'debug/incremental/crate-2/s-stopped-working/object.o')]
        files += [self.write(relative, content=b'') for relative in (
            'debug/incremental/crate-1/s-final.lock', 'debug/incremental/crate-2/s-stopped.lock')]
        self.used('debug', 2 * cache.ACTIVE_PROFILE_SECONDS)
        with patch.object(cache.shutil, 'disk_usage', return_value=SimpleNamespace(free=100)):
            result = self.trim(cache.CachePolicy(1 << 40, 1 << 40, 200, 0))
        self.assertEqual(set(result['removed_files']), set(map(str, files)), result)
        self.assertFalse((self.target / 'debug').exists())

    def test_idle_profiles_are_cleared_least_recently_used_first(self):
        hour = cache.ACTIVE_PROFILE_SECONDS
        outputs = {}
        for name, ago in (('older', 3 * hour), ('newer', 2 * hour)):
            checkout, target = self.worktree(name)
            outputs[name] = [self.put(target, relative) for relative in (
                'debug/deps/libcrate-0123456789abcdef.rlib', 'debug/.fingerprint/crate-0123/lib-crate')]
            for path in outputs[name]:
                os.utime(path, (100, 100))
            self.used('debug', ago, checkout=checkout, target=target)
        size = sum(cache._allocated(path.stat()) for path in outputs['older'])
        with patch.object(cache.shutil, 'disk_usage', return_value=SimpleNamespace(free=100)):
            plan = self.trim(cache.CachePolicy(1 << 40, 1 << 40, 100 + size, 0), dry_run=True)
        # Restoring the reserve takes the older profile whole and leaves the newer.
        self.assertEqual(set(plan['selected_files']), set(map(str, outputs['older'])), plan)
        self.assertEqual(plan['evicted_profiles'], [str(outputs['older'][0].parents[1])], plan)

    def test_disposable_files_of_active_profiles_go_before_any_working_set(self):
        previous = self.write('debug/incremental/crate-1/s-previous/object.o', age=100)
        current = self.write('debug/incremental/crate-1/s-current/object.o', age=200)
        orphan = self.write('debug/deps/orphan.rcgu.o', age=300)
        idle = self.write('fast/incremental/crate-2/s-final/object.o', age=50)
        self.used('fast', 3 * cache.ACTIVE_PROFILE_SECONDS)
        self.used('debug', 60)
        size = cache._allocated(idle.stat())
        with patch.object(cache.shutil, 'disk_usage', return_value=SimpleNamespace(free=100)):
            plan = self.trim(cache.CachePolicy(1 << 40, 1 << 40, 100 + 2 * size, 0), dry_run=True)
        self.assertEqual(plan['selected_files'], [str(previous), str(orphan)], plan)
        self.assertEqual(plan['evicted_profiles'], [], plan)
        self.assertTrue(current.exists() and idle.exists())

    def test_a_working_session_never_makes_the_finalized_one_disposable(self):
        # rustc starts from the newest finalized session; a stopped build's
        # working session beside it is newer but is never reused.
        finalized = self.write('debug/incremental/crate-1/s-final/object.o', age=100)
        working = self.write('debug/incremental/crate-1/s-next-working/object.o', age=200)
        self.used('debug', 60)
        result = self.trim()
        self.assertEqual(result['removed_files'], [], result)
        self.assertTrue(finalized.exists() and working.exists())

    def test_thin_lto_sessions_are_complete_rustc_sessions(self):
        session = 'fast/incremental/vera20k-1/s-final/'
        files = [self.write(session + name) for name in (
            'cgu.o', 'cgu.pre-lto.bc', 'thin-lto-past-keys.bin', 'dep-graph.bin', 'query-cache.bin',
            'work-products.bin', 'metadata.rmeta')]
        unknown = [self.write('fast/incremental/vera20k-2/s-final/' + name) for name in ('cgu.o', 'cgu.ll')]
        result = self.trim()
        self.assertEqual(set(result['removed_files']), set(map(str, files)), result)
        self.assertTrue(all(path.exists() for path in unknown))

    def test_registry_records_when_each_profile_last_ran(self):
        entry = lambda: json.loads((self.store / 'cache-roots.json').read_text())['roots'][str(self.target)]
        for when, profile in ((1000.0, 'debug'), (2000.0, 'fast'), (3000.0, None)):
            with patch.object(cache.time, 'time', return_value=when):
                cache.register_locked(self.root, self.store, self.target, profile=profile)
        self.assertEqual(entry()['profile_use_unix'], {'debug': 1000.0, 'fast': 2000.0})
        self.assertEqual(entry()['last_use_unix'], 3000.0)
        # Use times only rank caches: a malformed record starts over, never blocks a build.
        registry = json.loads((self.store / 'cache-roots.json').read_text())
        registry['roots'][str(self.target)]['profile_use_unix'] = ['debug']
        (self.store / 'cache-roots.json').write_text(json.dumps(registry))
        with patch.object(cache.time, 'time', return_value=4000.0):
            cache.register_locked(self.root, self.store, self.target, profile='release')
        self.assertEqual(entry()['profile_use_unix'], {'release': 4000.0})

    def abandoned(self, name='gone-checkout', *, idle=cache.ABANDONED_SECONDS + 60, namespace=None):
        """The registered cache of a checkout path that does not exist."""
        checkout = self.root / name
        namespace = namespace or hashlib.sha256(os.fsencode(str(checkout))).hexdigest()[:16]
        target = self.target.parent / namespace
        target.mkdir()
        registry = self.store / 'cache-roots.json'
        data = json.loads(registry.read_text()) if registry.exists() else {'schema': 1, 'roots': {}}
        data['roots'][str(target)] = {'checkout': str(checkout), 'last_use_unix': time.time() - idle,
                                      'profiles': ['debug']}
        registry.parent.mkdir(parents=True, exist_ok=True)
        registry.write_text(json.dumps(data))
        return target

    def put(self, cache_root, relative):
        path = cache_root / relative
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_bytes(b'x' * 8192)
        return path

    def test_cache_of_a_removed_checkout_is_reclaimed_whatever_the_budgets(self):
        gone = self.abandoned()
        outputs = [self.put(gone, relative) for relative in (
            'debug/deps/libcrate-0123456789abcdef.rlib', 'debug/.fingerprint/crate-0123/lib-crate',
            'debug/incremental/crate-123/s-new/object.o', 'debug/build/crate-123/out/generated.rs',
            'debug/vera20k', 'fast/deps/orphan.rcgu.o', 'CACHEDIR.TAG', '.future-incompat-report.json')]
        cargo_run.publish_binaries(self.store, gone.name, gone, {outputs[4]})
        live = self.write('debug/deps/live.rcgu.o')
        result = self.trim(cache.CachePolicy(1 << 40, 1 << 40, 0))
        self.assertEqual(result['state'], 'trimmed', result)
        self.assertEqual(result['abandoned_roots'], [str(gone)])
        self.assertEqual(set(result['removed_files']), set(map(str, outputs)), result)
        self.assertFalse(gone.exists())
        self.assertEqual(result['removed_abandoned_roots'], [str(gone)])
        registry = json.loads((self.store / 'cache-roots.json').read_text())
        self.assertNotIn(str(gone), registry['roots'])
        self.assertFalse((self.store / 'latest' / f'{gone.name}.json').exists())
        self.assertTrue(live.exists())

    def test_abandoned_target_builds_are_reclaimed_whatever_their_profile(self):
        # tools/wasm/build.py builds the `wasm` profile, which the runner has no name for.
        gone = self.abandoned()
        outputs = [self.put(gone, relative) for relative in (
            'wasm32-unknown-unknown/CACHEDIR.TAG',
            'wasm32-unknown-unknown/debug/.cargo-lock',
            'wasm32-unknown-unknown/debug/.fingerprint/crate-0123/lib-crate',
            'wasm32-unknown-unknown/debug/deps/libcrate-0123456789abcdef.rlib',
            'wasm32-unknown-unknown/wasm/.fingerprint/vera20k-0123/lib-vera20k',
            'wasm32-unknown-unknown/wasm/deps/vera20k.wasm',
            'wasm32-unknown-unknown/wasm/vera20k.wasm')]
        result = self.trim(cache.CachePolicy(1 << 40, 1 << 40, 0))
        self.assertEqual(result['state'], 'trimmed', result)
        self.assertEqual(set(result['removed_files']), set(map(str, outputs)), result)
        self.assertFalse(gone.exists())
        self.assertEqual(result['removed_abandoned_roots'], [str(gone)])
        registry = json.loads((self.store / 'cache-roots.json').read_text())
        self.assertNotIn(str(gone), registry['roots'])

    def test_abandoned_host_builds_of_other_profiles_are_reclaimed(self):
        # tools/scale_bench.py builds the `shipping` profile into the cache root.
        gone = self.abandoned()
        outputs = [self.put(gone, relative) for relative in (
            'shipping/.cargo-lock',
            'shipping/.fingerprint/vera20k-core-0123/lib-vera20k_core',
            'shipping/deps/libvera20k_core-0123456789abcdef.rlib',
            'shipping/sim-bench', 'shipping/sim-bench.d')]
        result = self.trim(cache.CachePolicy(1 << 40, 1 << 40, 0))
        self.assertEqual(set(result['removed_files']), set(map(str, outputs)), result)
        self.assertFalse(gone.exists())

    def test_target_build_left_by_a_stopped_pass_still_goes(self):
        # A pass unlinks files first and directories last, so a stopped pass
        # leaves the emptied .fingerprint directory but maybe not the tag.
        gone = self.abandoned()
        (gone / 'wasm32-unknown-unknown/wasm/.fingerprint').mkdir(parents=True)
        rest = self.put(gone, 'wasm32-unknown-unknown/wasm/deps/vera20k.wasm')
        result = self.trim(cache.CachePolicy(1 << 40, 1 << 40, 0))
        self.assertEqual(result['removed_files'], [str(rest)], result)
        self.assertFalse(gone.exists())

    def test_abandoned_cache_keeps_what_saved_builds_name_and_foreign_files(self):
        gone = self.abandoned()
        required = self.put(gone, 'debug/deps/required.rcgu.o')
        orphan = self.put(gone, 'debug/deps/orphan.rcgu.o')
        foreign = self.put(gone, 'research/native-evidence.bin')
        # Shaped like a target build, but no Cargo fingerprints beside it.
        target_shaped = self.put(gone, 'wasm32-evidence/debug/native.bin')
        binary, _ = self.label()
        result = self.trim(cache.CachePolicy(1 << 40, 1 << 40, 0),
                           dependencies=lambda executable: {required} if executable == binary else set())
        self.assertEqual(result['removed_files'], [str(orphan)], result)
        self.assertTrue(required.exists() and foreign.exists() and target_shaped.exists())
        registry = json.loads((self.store / 'cache-roots.json').read_text())
        self.assertIn(str(gone), registry['roots'])

    def test_recent_running_live_or_misnamed_cache_is_never_abandoned(self):
        recent = self.put(self.abandoned('recent', idle=60), 'debug/deps/kept.rcgu.o')
        running = self.abandoned('running')
        running_object = self.put(running, 'debug/deps/kept.rcgu.o')
        live = self.abandoned('live')
        live_object = self.put(live, 'debug/deps/libkept-0123456789abcdef.rlib')
        (self.root / 'live').mkdir()
        misnamed = self.put(self.abandoned('misnamed', namespace='0123456789abcdef'),
                            'debug/deps/kept.rcgu.o')
        with cargo_run.file_lock(self.store / 'checkouts' / f'{running.name}.lock', time.monotonic() + 5):
            result = self.trim(cache.CachePolicy(1 << 40, 1 << 40, 0))
        self.assertEqual(result['abandoned_roots'], [], result)
        for path in (recent, running_object, live_object, misnamed):
            self.assertTrue(path.exists(), path)

    def test_checkout_reappearing_during_inspection_blocks_but_a_newly_abandoned_cache_does_not(self):
        gone = self.abandoned()
        orphan = self.put(gone, 'debug/deps/orphan.rcgu.o')
        binary, _ = self.label()
        later = self.put(self.abandoned('later', idle=60), 'debug/deps/later.rcgu.o')
        crossing = patch.object(cache, 'ABANDONED_SECONDS', 30)
        def idle_threshold_passes(executable):
            crossing.start()  # The second cache becomes abandoned mid-pass.
            return set()
        try:
            result = self.trim(cache.CachePolicy(1 << 40, 1 << 40, 0), dependencies=idle_threshold_passes)
        finally:
            crossing.stop()
        self.assertEqual(result['removed_files'], [str(orphan)], result)
        self.assertTrue(later.exists())
        kept = self.put(self.abandoned('back'), 'debug/deps/kept.rcgu.o')
        self.label(name='uninspected')  # Its inspection runs the hook below.
        def recreate(executable):
            (self.root / 'back').mkdir()
            return set()
        self.assert_blocked(self.trim(cache.CachePolicy(1 << 40, 1 << 40, 0), dependencies=recreate), kept)

    def test_a_pass_removes_receipts_older_than_a_week(self):
        receipts = self.store / 'retention'
        receipts.mkdir(parents=True)
        old = receipts / f'{time.time_ns() - (cache.RECEIPT_SECONDS + 60) * 10 ** 9}-00000000.json'
        recent = receipts / f'{time.time_ns() - 60 * 10 ** 9}-00000001.json'
        other = receipts / 'notes.txt'
        for path in (old, recent, other):
            path.write_text('{}')
        result = self.trim(dry_run=True)
        self.assertFalse(old.exists())
        for path in (recent, other, Path(result['receipt_path'])):
            self.assertTrue(path.exists(), path)

    def test_an_applied_pass_drops_inspections_of_executables_that_are_gone(self):
        binary, _ = self.label()
        inspections = self.store / 'inspections'
        inspections.mkdir(parents=True)
        def record(executable):
            path = inspections / (hashlib.sha256(str(executable).encode()).hexdigest() + '.json')
            path.write_text(json.dumps({'binary': str(executable), 'references': []}))
            return path
        live, stale = record(binary), record(self.target / 'debug/deps/retired-test-hash')
        self.trim(dry_run=True)
        self.assertTrue(stale.exists())
        result = self.trim()
        self.assertFalse(stale.exists())
        self.assertTrue(live.exists())
        self.assertEqual(result['removed_inspection_records'], 1, result)

    def test_incremental_budget_keeps_hottest_if_it_fits_after_cold_eviction(self):
        cold = [self.write('debug/incremental/crate-123/s-old/object.o', age=10),
                self.write('debug/incremental/crate-123/s-old/dep-graph.bin', age=10)]
        hot = self.write('debug/incremental/crate-123/s-hot/object.o', age=20)
        outside = self.write('debug/deps/orphan.rcgu.o', age=1)
        result = self.trim(cache.CachePolicy(1 << 40, cache._allocated(hot.stat()), 0))
        self.assertEqual(set(result['removed_files']), {str(path) for path in cold}, result)
        self.assertFalse(cold[0].parent.exists())
        self.assertTrue(hot.exists())
        self.assertTrue(outside.exists())
        self.assertEqual(result['unmet_targets']['incremental_bytes'], 0)

    def test_incremental_pressure_evicts_hottest_when_cold_cache_is_insufficient(self):
        cold = self.write('debug/incremental/crate-123/s-old/object.o', age=10)
        hot = self.write('debug/incremental/crate-123/s-hot/object.o', age=20)
        result = self.trim(cache.CachePolicy(1 << 40, 0, 0))
        self.assertEqual(result['removed_files'], [str(cold), str(hot)], result)
        self.assertEqual(result['unmet_targets']['incremental_bytes'], 0)

    def test_native_style_incremental_aliases_preserve_debug_paths_and_release_metadata(self):
        binary, _ = self.label()
        dependency = self.write('debug/deps/required.rcgu.o')
        aliases, metadata = [], []
        for name in ('s-old', 's-hot'):
            directory = self.target / 'debug/incremental/crate-123' / name
            directory.mkdir(parents=True)
            alias = directory / 'object.o'
            os.link(dependency, alias)
            aliases.append(alias)
            metadata.append(self.write(str((directory / 'dep-graph.bin').relative_to(self.target))))
        kept = {path: path.read_bytes() for path in (binary, dependency)}
        metadata_bytes = sum(cache._allocated(path.stat()) for path in metadata)
        dependency_bytes = cache._allocated(dependency.stat())
        policy = cache.CachePolicy(1 << 40, 0, 0)
        dry = self.trim(policy, dry_run=True, dependencies=lambda executable: {dependency})
        self.assertEqual(dry['projected_removed_allocated_bytes'], metadata_bytes, dry)
        self.assertEqual(dry['projected_remaining_incremental_bytes'], 0, dry)
        self.assertTrue(all(path.exists() for path in aliases + metadata))
        with patch.object(cache.time, 'monotonic', side_effect=iter(range(100))):
            result = self.trim(policy, dependencies=lambda executable: {dependency})
        self.assertEqual(result['state'], 'trimmed', result)
        self.assertEqual(set(result['removed_files']), set(map(str, aliases + metadata)))
        self.assertEqual(result['removed_allocated_bytes'], metadata_bytes)
        self.assertEqual(result['remaining_incremental_allocated_bytes'], 0)
        self.assertEqual(result['remaining_cache_allocated_bytes'],
                         result['cache_allocated_bytes'] - metadata_bytes)
        self.assertGreaterEqual(result['remaining_cache_allocated_bytes'], dependency_bytes)
        for path, contents in kept.items():
            self.assertEqual(path.read_bytes(), contents)
        self.assertEqual(dependency.stat().st_nlink, 1)

    def test_same_session_hardlinks_release_once_in_plan_and_actual_trim(self):
        obj = self.write('debug/incremental/crate-1/s-final/first.o')
        os.link(obj, obj.with_name('second.o'))
        size = cache._allocated(obj.stat())
        plan = self.trim(dry_run=True)
        self.assertEqual(plan['projected_removed_allocated_bytes'], size)
        self.assertEqual(plan['projected_remaining_incremental_bytes'], 0)
        self.assertEqual(plan['projected_remaining_cache_bytes'], 0)
        actual = self.trim()
        self.assertEqual(actual['removed_files'], plan['selected_files'])
        self.assertEqual(actual['removed_allocated_bytes'], size)
        self.assertEqual(actual['remaining_incremental_allocated_bytes'], 0)

    def test_known_hardlinks_release_allocation_only_after_last_alias(self):
        first = self.write('debug/deps/first.rcgu.o', age=10)
        second = self.target / 'debug/deps/second.rcgu.o'
        os.link(first, second)
        allocated = cache._allocated(first.stat())
        dry = self.trim(dry_run=True)
        self.assertEqual(dry['projected_removed_allocated_bytes'], allocated, dry)
        self.assertEqual(dry['projected_remaining_cache_bytes'], 0)
        result = self.trim()
        self.assertEqual(set(result['removed_files']), {str(first), str(second)}, result)
        self.assertEqual(result['removed_allocated_bytes'], allocated)
        self.assertEqual(result['removed_logical_bytes'], 2 * 8192)

    def test_unknown_external_hardlink_preserves_entire_incremental_session(self):
        object_file = self.write('debug/incremental/crate-123/s-final/object.o')
        metadata = self.write('debug/incremental/crate-123/s-final/dep-graph.bin')
        external = self.root / 'required-external-object'
        os.link(object_file, external)
        result = self.trim()
        self.assertEqual(result['removed_files'], [], result)
        for path in (object_file, metadata, external):
            self.assertTrue(path.exists())

    def test_debug_reference_to_incremental_path_preserves_whole_session(self):
        self.label()
        object_file = self.write('debug/incremental/crate-123/s-final/object.o')
        metadata = self.write('debug/incremental/crate-123/s-final/dep-graph.bin')
        sibling = self.target / 'debug/deps/alias.rcgu.o'
        sibling.parent.mkdir(parents=True)
        os.link(object_file, sibling)
        result = self.trim(dependencies=lambda executable: {object_file})
        self.assertEqual(result['removed_files'], [str(sibling)], result)
        self.assertEqual(result['removed_allocated_bytes'], 0)
        self.assertTrue(object_file.exists())
        self.assertTrue(metadata.exists())

    def test_working_session_is_preserved_even_when_cache_pressure_remains(self):
        working = self.write('debug/incremental/crate-123/s-new-working/object.o', age=20)
        metadata = self.write('debug/incremental/crate-123/s-new-working/dep-graph.part.bin', age=20)
        finalized = self.write('debug/incremental/crate-123/s-final/object.o', age=10)
        result = self.trim()
        self.assertEqual(result['removed_files'], [str(finalized)], result)
        self.assertTrue(working.exists())
        self.assertTrue(metadata.exists())
        self.assertGreater(result['unmet_targets']['incremental_bytes'], 0)

    def test_external_mutation_after_own_alias_unlink_stops_deletion(self):
        self.label()
        dependency = self.write('debug/deps/required.rcgu.o')
        alias = self.target / 'debug/incremental/crate-123/s-final/a-object.o'
        alias.parent.mkdir(parents=True)
        os.link(dependency, alias)
        metadata = self.write('debug/incremental/crate-123/s-final/query-cache.bin')
        original_unlink = Path.unlink
        def mutate_after_alias(path, *args, **kwargs):
            result = original_unlink(path, *args, **kwargs)
            if path == alias:
                dependency.write_bytes(b'external modification')
            return result
        with patch.object(Path, 'unlink', new=mutate_after_alias):
            result = self.trim(dependencies=lambda executable: {dependency})
        self.assertEqual(result['state'], 'partial', result)
        self.assertEqual(result['removed_files'], [str(alias)])
        self.assertEqual(result['removed_allocated_bytes'], 0)
        self.assertTrue(metadata.exists())
        self.assertTrue(result['errors'])

    def test_hardlinks_symlinks_unknown_source_and_debug_files_are_preserved(self):
        hard = self.write('debug/deps/shared.rcgu.o')
        alias = self.root / 'hardlink-backup'
        os.link(hard, alias)
        external = self.root / 'external-object'
        external.write_bytes(b'outside cache')
        linked = self.target / 'debug/deps/linked.rcgu.o'
        linked.symlink_to(external)
        cold = self.write('debug/incremental/crate-123/s-old/objects.o', age=1)
        source = self.write('debug/incremental/crate-123/s-old/source.rs', age=1)
        hot = self.write('debug/incremental/crate-123/s-hot/objects.o', age=20)
        sidecars = [self.write('debug/deps/' + name) for name in
                    ('symbols.pdb', 'symbols.dwo', 'symbols.dwp', 'archive.rlib', 'unknown.o')]
        outside_profile = self.write('research/deps/native.rcgu.o')
        result = self.trim()
        self.assertEqual(result['removed_files'], [str(hot)], result)
        self.assertTrue(linked.is_symlink())
        for path in [hard, alias, external, cold, source, outside_profile, *sidecars]:
            self.assertTrue(path.exists(), path)

    def test_link_inside_cold_session_prevents_partial_session_deletion(self):
        cold = self.write('debug/incremental/crate-123/s-old/object.o', age=1)
        hot = self.write('debug/incremental/crate-123/s-hot/object.o', age=20)
        link = cold.parent / 'unknown.bin'
        link.symlink_to(self.root / 'missing-input')
        result = self.trim(cache.CachePolicy(1 << 40, 0, 0))
        self.assertEqual(result['removed_files'], [str(hot)], result)
        self.assertTrue(cold.exists())
        self.assertTrue(link.is_symlink())

    def test_directory_link_inside_cold_session_prevents_partial_session_deletion(self):
        cold = self.write('debug/incremental/crate-123/s-old/object.o', age=1)
        hot = self.write('debug/incremental/crate-123/s-hot/object.o', age=20)
        external = self.root / 'source-directory'
        external.mkdir()
        source = external / 'evidence.json'
        source.write_text('native evidence')
        link = cold.parent / 'source'
        link.symlink_to(external, target_is_directory=True)
        result = self.trim(cache.CachePolicy(1 << 40, 0, 0))
        self.assertEqual(result['removed_files'], [str(hot)], result)
        self.assertTrue(cold.exists())
        self.assertTrue(link.is_symlink())
        self.assertEqual(source.read_text(), 'native evidence')

    def test_unknown_native_evidence_binary_protects_whole_incremental_session(self):
        cold = self.write('debug/incremental/crate-123/s-old/object.o', age=1)
        evidence = self.write('debug/incremental/crate-123/s-old/native-evidence.bin',
                              content=b'captured native instructions', age=1)
        hot = self.write('debug/incremental/crate-123/s-hot/object.o', age=20)
        result = self.trim(cache.CachePolicy(1 << 40, 0, 0))
        self.assertEqual(result['removed_files'], [str(hot)], result)
        self.assertTrue(cold.exists())
        self.assertEqual(evidence.read_bytes(), b'captured native instructions')

    def test_symlinked_owned_root_never_adopts_external_cache_for_deletion(self):
        self.target.rmdir()
        external = self.root / 'external-cache'
        external.mkdir()
        self.target.symlink_to(external, target_is_directory=True)
        orphan = self.write('debug/deps/orphan.rcgu.o')
        result = self.trim()
        self.assert_blocked(result, orphan)

    def test_missing_malformed_duplicate_or_corrupted_label_blocks_all_deletion(self):
        binary, manifest = self.label()
        orphan = self.write('debug/deps/orphan.rcgu.o')
        original_manifest = manifest.read_text()
        original_binary = binary.read_bytes()
        for failure in ('missing_manifest', 'malformed_manifest', 'duplicate_key',
                        'missing_binary', 'wrong_binary_hash'):
            with self.subTest(failure=failure):
                manifest.write_text(original_manifest)
                binary.write_bytes(original_binary)
                if failure == 'missing_manifest':
                    manifest.unlink()
                elif failure == 'malformed_manifest':
                    manifest.write_text('{broken')
                elif failure == 'duplicate_key':
                    manifest.write_text('{"schema": 1, "schema": 1}')
                elif failure == 'missing_binary':
                    binary.unlink()
                else:
                    binary.write_bytes(b'changed')
                self.assert_blocked(self.trim(), orphan)

    def test_dependency_inspection_failure_or_missing_dependency_blocks_every_unlink(self):
        self.label()
        orphan = self.write('debug/deps/orphan.rcgu.o')
        for inspector in (lambda path: (_ for _ in ()).throw(ValueError('unknown format')),
                          lambda path: {self.root / 'missing.rcgu.o'}):
            with self.subTest(inspector=inspector):
                self.assert_blocked(self.trim(dependencies=inspector), orphan)

    def test_fast_profile_record_and_caches_follow_the_host_profile_rules(self):
        game = self.write('fast/game', content=b'\xcf\xfa\xed\xfefast')
        cargo_run.publish_binaries(self.store, self.namespace, self.target, {game})
        required = self.write('fast/deps/required.rcgu.o')
        disposable = [self.write('fast/deps/orphan.rcgu.o'),
                      self.write('fast/incremental/crate-123/s-old/object.o', age=1),
                      self.write('fast/incremental/crate-123/s-hot/object.o', age=20)]
        outside_profile = self.write('research/deps/native.rcgu.o')
        result = self.trim(dependencies=lambda binary: {required} if binary == game else set())
        self.assertEqual(set(result['removed_files']), {str(path) for path in disposable}, result)
        for path in (game, required, outside_profile):
            self.assertTrue(path.exists(), path)
        self.assertEqual(cargo_run.resolve_binary(self.root, 'game', 'fast'), (game, 'fast'))

    def test_stale_latest_record_protects_replacement_executable_dependencies(self):
        original = self.write('release/game', content=b'\xcf\xfa\xed\xfeold')
        cargo_run.publish_binaries(self.store, self.namespace, self.target, {original})
        original.write_bytes(b'\xcf\xfa\xed\xfechanged by failed compile')
        required = self.write('release/deps/replacement.rcgu.o')
        orphan = self.write('release/deps/orphan.rcgu.o')
        latest = self.store / 'latest' / f'{self.namespace}.json'
        recorded = latest.read_bytes()
        seen = []
        def inspect(binary):
            seen.append(binary)
            return {required}
        result = self.trim(dependencies=inspect)
        self.assertEqual(result['removed_files'], [str(orphan)], result)
        self.assertIn(original, seen)
        self.assertTrue(required.exists())
        self.assertEqual(latest.read_bytes(), recorded)
        self.assertTrue(result['notes'])
        self.assertEqual(cargo_run.resolve_binary(self.root, 'game'), (None, None))

    def test_a_runner_record_blocks_a_pass_only_when_rewritten(self):
        game = self.write('debug/game', content=b'\xcf\xfa\xed\xfegame')
        cargo_run.publish_binaries(self.store, self.namespace, self.target, {game})
        cache.register_locked(self.root, self.store, self.target)
        records = [self.store / 'cache-roots.json', self.store / 'latest' / f'{self.namespace}.json']
        orphans = [self.write(f'debug/deps/orphan-{index}.rcgu.o') for index in range(2)]
        touched = []
        def touch(binary):
            # Ctime alone, as macOS changes it some time after each rewrite.
            for record in records:
                before = record.stat()
                os.chmod(record, before.st_mode & 0o7777)
                touched.append(record.stat().st_ctime_ns != before.st_ctime_ns)
            return set()
        result = self.trim(dependencies=touch)
        if not any(touched):
            self.skipTest('chmod leaves ctime unchanged on this platform')
        self.assertEqual(result['state'], 'trimmed', result)
        self.assertEqual(set(result['removed_files']), set(map(str, orphans)))
        orphan = self.write('debug/deps/orphan.rcgu.o')
        game.write_bytes(b'\xcf\xfa\xed\xfegame rebuilt')  # Inspected again.
        rewrites = []
        def rewrite(binary):
            rewrites.append(cache.register_locked(self.root, self.store, self.target))
            return set()
        result = self.trim(dependencies=rewrite)
        self.assert_blocked(result, orphan)
        self.assertTrue(rewrites)
        self.assertIn(str(records[0]), result['errors'][0])

    def test_candidate_mutation_during_dependency_inspection_blocks_deletion(self):
        self.label()
        orphan = self.write('debug/deps/orphan.rcgu.o')
        def inspect(binary):
            orphan.write_bytes(b'changed after inventory')
            return set()
        self.assert_blocked(self.trim(dependencies=inspect), orphan)

    def test_new_validation_publication_during_inspection_blocks_deletion(self):
        self.label()
        orphan = self.write('debug/deps/orphan.rcgu.o')
        def inspect(binary):
            self.label(name='new-validation')
            return set()
        self.assert_blocked(self.trim(dependencies=inspect), orphan)

    def test_unlabelled_binary_published_at_end_of_inventory_blocks_deletion(self):
        required = self.write('debug/deps/new-test-dependency.rcgu.o')
        original_files = cache._files
        published = []
        def inventory_then_publish(root, *args, **kwargs):
            # Deterministic inventory/snapshot gap: the new binary is created
            # after the walker emits its last entry, before inventory completes.
            yield from original_files(root, *args, **kwargs)
            published.append(self.write('debug/deps/new-libtest',
                                        content=b'\xcf\xfa\xed\xfefresh libtest'))
        def inspect(binary):
            return {required} if binary in published else set()
        with patch.object(cache, '_files', side_effect=inventory_then_publish):
            result = self.trim(dependencies=inspect)
        self.assert_blocked(result, required, *published)

    def test_nested_native_evidence_paths_are_not_compiler_cache_candidates(self):
        base = 'debug/build/native-oracle/out/debug'
        evidence = self.write(base + '/deps/native-evidence.rcgu.o')
        cold = self.write(base + '/incremental/capture-123/s-old/object.o', age=1)
        metadata = self.write(base + '/incremental/capture-123/s-old/dep-graph.bin', age=1)
        hot = self.write(base + '/incremental/capture-123/s-hot/object.o', age=20)
        disposable = self.write('debug/deps/orphan.rcgu.o')
        kept = {path: path.read_bytes() for path in (evidence, cold, metadata, hot)}
        result = self.trim()
        self.assertEqual(result['removed_files'], [str(disposable)], result)
        for path, contents in kept.items():
            self.assertEqual(path.read_bytes(), contents, path)

    def test_cross_target_cache_requires_recorded_cargo_executable_profile(self):
        profile = 'aarch64-unknown-linux-gnu/debug'
        cross_object = self.write(profile + '/deps/orphan.rcgu.o')
        cold = self.write(profile + '/incremental/crate-123/s-old/object.o', age=1)
        hot = self.write(profile + '/incremental/crate-123/s-hot/object.o', age=20)
        binary = self.write(profile + '/toy', content=b'\xcf\xfa\xed\xfefixture')
        host_object = self.write('debug/deps/orphan.rcgu.o')
        guessed = self.trim()
        self.assertEqual(guessed['removed_files'], [str(host_object)], guessed)
        self.assertTrue(cross_object.exists())
        self.assertTrue(cold.exists())
        # This is the owner's post-Cargo registration API: an exact emitted
        # executable proves the cross profile; a directory name alone does not.
        # The run is older than the active window, so its working set may go too.
        with cargo_run.build_lock(self.store / 'cargo.lock', 0), \
             patch.object(cache.time, 'time', return_value=time.time() - cache.ACTIVE_PROFILE_SECONDS - 60):
            cache.register_locked(self.root, self.store, self.target, artifacts={binary})
        recorded = self.trim()
        self.assertEqual(set(recorded['removed_files']), {str(cross_object), str(cold), str(hot)}, recorded)
        self.assertTrue(binary.exists())

    def test_preserved_label_original_source_proves_cross_target_profile(self):
        profile = 'x86_64-unknown-linux-gnu/release'
        self.label(profile=profile + '/deps')
        orphan = self.write(profile + '/deps/orphan.rcgu.o')
        result = self.trim()
        self.assertEqual(result['removed_files'], [str(orphan)], result)

    def test_inspector_mutation_of_previously_verified_binary_blocks_deletion(self):
        first, _ = self.label(name='first')
        self.label(name='second')
        orphan = self.write('debug/deps/orphan.rcgu.o')
        def inspect(binary):
            if binary != first:
                first.write_bytes(b'changed after verification')
            return set()
        self.assert_blocked(self.trim(dependencies=inspect), orphan)

    def test_active_unwrapped_build_blocks_deletion(self):
        orphan = self.write('debug/deps/orphan.rcgu.o')
        # Call the already-locked owner to model a compiler appearing after
        # lock acquisition; the public lock gate is covered by cargo_run tests.
        with patch.object(cargo_run, 'build_processes', return_value=['123 rustc']):
            result = cache.trim_locked(self.root, self.store, cache.CachePolicy(0, 0, 0))
        self.assert_blocked(result, orphan)

    def test_partial_unlink_failure_stops_and_records_actual_reclamation(self):
        first = self.write('debug/deps/first.rcgu.o', age=10)
        second = self.write('debug/deps/second.rcgu.o', age=20)
        third = self.write('debug/deps/third.rcgu.o', age=30)
        unlink = Path.unlink
        def fail_one(path, *args, **kwargs):
            if path == second:
                raise OSError('simulated disk failure')
            return unlink(path, *args, **kwargs)
        with patch.object(Path, 'unlink', new=fail_one):
            result = self.trim()
        self.assertEqual(result['state'], 'partial', result)
        self.assertEqual(result['removed_files'], [str(first)])
        self.assertEqual(result['removed_logical_bytes'], 8192)
        self.assertTrue(result['errors'])
        self.assertFalse(first.exists())
        self.assertTrue(second.exists())
        self.assertTrue(third.exists())
        saved = json.loads(Path(result['receipt_path']).read_text())
        self.assertEqual(saved['removed_files'], [str(first)])
        self.assertEqual(saved['state'], 'partial')

    def test_final_free_space_failure_saves_partial_receipt_without_escaping(self):
        orphan = self.write('debug/deps/orphan.rcgu.o')
        def sample(root):
            if not orphan.exists():
                raise OSError('final free-space observation unavailable')
            return SimpleNamespace(free=100)
        with patch.object(cache.shutil, 'disk_usage', side_effect=sample):
            result = self.trim()
        self.assertEqual(result['state'], 'partial', result)
        self.assertEqual(result['removed_files'], [str(orphan)])
        self.assertEqual(result['removed_logical_bytes'], 8192)
        self.assertTrue(result['errors'])
        self.assertTrue(any('free-space' in error for error in result['errors']))
        saved = json.loads(Path(result['receipt_path']).read_text())
        self.assertEqual(saved['state'], 'partial')
        self.assertEqual(saved['removed_files'], [str(orphan)])

    def test_initial_free_space_failure_saves_blocked_receipt(self):
        orphan = self.write('debug/deps/orphan.rcgu.o')
        with patch.object(cache.shutil, 'disk_usage', side_effect=OSError('volume unavailable')):
            result = self.trim()
        self.assert_blocked(result, orphan)
        saved = json.loads(Path(result['receipt_path']).read_text())
        self.assertEqual(saved['state'], 'blocked')
        self.assertTrue(saved['errors'])

    def test_later_dependency_change_stops_remaining_deletions(self):
        self.label()
        dependency = self.write('debug/deps/required.rcgu.o')
        first = self.write('debug/deps/first.rcgu.o', age=10)
        second = self.write('debug/deps/second.rcgu.o', age=20)
        original_unlink = Path.unlink
        def mutate_after_first(path, *args, **kwargs):
            result = original_unlink(path, *args, **kwargs)
            if path == first:
                dependency.write_bytes(b'changed during deletion')
            return result
        # Advance the periodic guard's clock at every read to exercise the
        # promised repeated checks, without making this a wall-clock wait test.
        with patch.object(Path, 'unlink', new=mutate_after_first), \
             patch.object(cache.time, 'monotonic', side_effect=iter(range(100))):
            result = self.trim(dependencies=lambda executable: {dependency})
        self.assertEqual(result['state'], 'partial', result)
        self.assertEqual(result['removed_files'], [str(first)])
        self.assertTrue(second.exists())
        self.assertTrue(result['errors'])

    def test_registry_tracks_custom_failed_and_unlabelled_build_without_publishing(self):
        custom = self.root / 'custom-target'
        os.environ['CARGO_TARGET_DIR'] = str(custom)
        real_popen = subprocess.Popen
        for status in (7, 0):
            child = MagicMock()
            child.__enter__.return_value = child
            child.stdout = io.StringIO('')
            child.wait.return_value = status
            def start(command, **kwargs):
                return child if command[0] == 'cargo' else real_popen(command, **kwargs)
            with patch.object(cargo_run, 'source_identity', return_value={'same': True}), \
                 patch.object(cargo_run.subprocess, 'Popen', side_effect=start), \
                 patch.object(cache, 'automatic_locked') as automatic, \
                 redirect_stderr(io.StringIO()), redirect_stdout(io.StringIO()):
                result = cargo_run.run(self.root, ['check'], None, 0,
                                       policy=cache.CachePolicy(1 << 40, 1 << 40, 0))
            self.assertEqual(result, status)
            registry = json.loads((self.store / 'cache-roots.json').read_text())
            owned = custom / 'owned-worktrees' / self.namespace
            self.assertEqual(registry['roots'][str(owned)]['checkout'], str(self.root))
            # The reserve is intact, so the one pass follows the build, failed or not.
            self.assertEqual(automatic.call_count, 1)
            self.assertFalse((self.store / 'artifacts').exists())

    def test_runner_blocks_before_cargo_instead_of_deleting_its_own_warm_cache(self):
        kept = self.sessions(self.target, 'debug')
        self.used('debug', 7200)
        policy = cache.CachePolicy()
        with (patch.object(cache.shutil, 'disk_usage',
                           return_value=SimpleNamespace(free=policy.min_free_bytes - 1)),
              patch.object(cargo_run, 'source_identity', side_effect=AssertionError('admitted Cargo')),
              redirect_stderr(io.StringIO()), self.assertRaisesRegex(ValueError, 'Build blocked')):
            cargo_run.run(self.root, ['check'], None, 0, policy=policy)
        self.assertTrue(all(path.exists() for path in kept))
        _, receipt, _ = cache._last_applied_pass(self.store)
        self.assertEqual(receipt['state'], 'trimmed', receipt)
        self.assertEqual(receipt['evicted_profiles'], [])

    def test_fresh_output_overrides_stale_registration_until_it_ages_out(self):
        kept = self.sessions(self.target, 'debug')
        self.used('debug', 7200)
        now = time.time()
        marker = self.write('debug/.fingerprint/crate/fingerprint', age=now - 60)
        policy = cache.CachePolicy(0, 0, 200)
        def automatic():
            with (patch.object(cache.shutil, 'disk_usage', return_value=SimpleNamespace(free=100)),
                  redirect_stderr(io.StringIO())):
                cache.automatic_locked(self.root, self.store, policy, [self.target])
            return len(list((self.store / 'retention').glob('*.json')))
        self.assertEqual(automatic(), 1)
        self.assertEqual(automatic(), 1)
        self.assertTrue(all(p.exists() for p in [marker, *kept]))
        with patch.object(cache.time, 'time', return_value=now + cache.ACTIVE_PROFILE_SECONDS):
            self.assertEqual(automatic(), 2)
        self.assertFalse(any(p.exists() for p in [marker, *kept]))

    def test_retention_free_space_failure_blocks_cargo_admission(self):
        real_popen = subprocess.Popen
        launched = []
        child = MagicMock()
        child.__enter__.return_value = child
        child.stdout = io.StringIO('')
        child.wait.return_value = 0
        def start(command, **kwargs):
            if command[0] == 'cargo':
                launched.append(command)
                return child
            return real_popen(command, **kwargs)
        with patch.object(cache.shutil, 'disk_usage', side_effect=OSError('volume unavailable')), \
             patch.object(cargo_run, 'source_identity', return_value={'same': True}), \
             patch.object(cargo_run.subprocess, 'Popen', side_effect=start), \
             redirect_stderr(io.StringIO()), redirect_stdout(io.StringIO()), \
             self.assertRaisesRegex(OSError, 'volume unavailable'):
            cargo_run.run(self.root, ['check'], None, 0,
                          policy=cache.CachePolicy(0, 0, 0))
        self.assertEqual(launched, [])
        # An unmeasurable reserve blocks admission before any pass could delete.
        self.assertEqual(list((self.store / 'retention').glob('*.json')), [])

    def test_second_run_within_the_interval_starts_no_pass(self):
        policy = cache.CachePolicy(1 << 40, 1 << 40, 0)
        child = MagicMock()
        child.__enter__.return_value = child
        child.wait.return_value = 0
        real_popen = subprocess.Popen
        def start(command, **kwargs):
            if command[0] == 'cargo':
                child.stdout = io.StringIO('')
                return child
            return real_popen(command, **kwargs)
        receipts = self.store / 'retention'
        with patch.object(cargo_run, 'source_identity', return_value={'same': True}), \
             patch.object(cargo_run.subprocess, 'Popen', side_effect=start), \
             redirect_stderr(io.StringIO()), redirect_stdout(io.StringIO()):
            for expected in (1, 1):
                self.assertEqual(cargo_run.run(self.root, ['check'], None, 0, policy=policy), 0)
                self.assertEqual(len(list(receipts.glob('*.json'))), expected)
            with patch.object(cache, 'AUTOMATIC_INTERVAL_SECONDS', 0):
                self.assertEqual(cargo_run.run(self.root, ['check'], None, 0, policy=policy), 0)
            self.assertEqual(len(list(receipts.glob('*.json'))), 2)

    def test_automatic_pass_is_due_without_a_recent_applied_pass(self):
        policy = cache.CachePolicy(1 << 40, 1 << 40, 0)
        volumes = [self.target]
        self.assertTrue(cache.retention_due(self.root, self.store, policy, volumes))
        self.trim(policy, dry_run=True)  # A preview trims nothing.
        self.assertTrue(cache.retention_due(self.root, self.store, policy, volumes))
        finished = self.trim(policy)['finished_unix']
        self.assertFalse(cache.retention_due(self.root, self.store, policy, volumes))
        for later, due in ((cache.AUTOMATIC_INTERVAL_SECONDS - 1, False),
                           (cache.AUTOMATIC_INTERVAL_SECONDS, True), (-1, True)):
            with self.subTest(later=later), patch.object(cache.time, 'time', return_value=finished + later):
                self.assertEqual(cache.retention_due(self.root, self.store, policy, volumes), due)
        (self.store / 'retention' / f'{time.time_ns()}-00000000.json').write_text('{broken')
        self.assertTrue(cache.retention_due(self.root, self.store, policy, volumes))

    def test_a_newly_abandoned_cache_makes_a_pass_due_once(self):
        policy = cache.CachePolicy(1 << 40, 1 << 40, 0)
        volumes = [self.target]
        self.trim(policy)
        self.assertFalse(cache.retention_due(self.root, self.store, policy, volumes))
        gone = self.abandoned()
        required = self.put(gone, 'debug/deps/required.rcgu.o')
        self.assertTrue(cache.retention_due(self.root, self.store, policy, volumes))
        binary, _ = self.label()
        result = self.trim(policy, dependencies=lambda executable: {required} if executable == binary else set())
        self.assertEqual(result['abandoned_roots'], [str(gone)], result)
        # A saved build still names a file in it: that pass left the cache, and
        # the next build starts no pass for it.
        self.assertTrue(required.exists())
        self.assertFalse(cache.retention_due(self.root, self.store, policy, volumes))
        self.abandoned('also-gone')
        self.assertTrue(cache.retention_due(self.root, self.store, policy, volumes))

    def test_short_or_unmeasured_reserve_makes_a_pass_due_despite_a_recent_one(self):
        policy = cache.CachePolicy(1 << 40, 1 << 40, 4096)
        volumes = [self.target]
        with patch.object(cache.shutil, 'disk_usage', return_value=SimpleNamespace(free=4096)):
            self.trim(policy)
            self.assertFalse(cache.retention_due(self.root, self.store, policy, volumes))
        with patch.object(cache.shutil, 'disk_usage', return_value=SimpleNamespace(free=4095)):
            self.assertTrue(cache.retention_due(self.root, self.store, policy, volumes))
        with patch.object(cache.shutil, 'disk_usage', side_effect=OSError('volume unavailable')):
            self.assertTrue(cache.retention_due(self.root, self.store, policy, volumes))

    def test_automatic_pass_that_found_nothing_removable_repeats_only_after_a_change(self):
        policy = cache.CachePolicy(1 << 40, 1 << 40, 1 << 62)  # Every volume is short.
        binary, _ = self.label()
        kept = self.write('debug/deps/kept.rcgu.o')
        receipts = self.store / 'retention'
        def automatic():
            with patch.object(cache, '_dependencies', return_value={kept}), \
                 redirect_stderr(io.StringIO()):
                cache.automatic_locked(self.root, self.store, policy)
            return len(list(receipts.glob('*.json')))
        self.assertEqual(automatic(), 1)
        self.assertEqual(automatic(), 1)  # Same protected cache: no second inventory.
        with patch.object(cache, 'AUTOMATIC_INTERVAL_SECONDS', 0):
            self.assertEqual(automatic(), 2)
        orphan = self.write('debug/deps/orphan.rcgu.o')  # A build added a removable file.
        self.assertEqual(automatic(), 3)
        self.assertFalse(orphan.exists())
        self.assertEqual(automatic(), 4)  # That pass removed files; it was no evidence.
        self.assertEqual(automatic(), 4)
        shutil.rmtree(binary.parents[1])  # Retiring the label unprotects its object.
        self.assertEqual(automatic(), 5)
        self.assertFalse(kept.exists())

    def futile_working_set(self):
        """An active profile's working set, and a pass the budgets alone made futile."""
        kept = self.write('debug/incremental/crate-1/s-final/object.o')
        self.used('debug', 60)
        receipts = self.store / 'retention'
        policy = cache.CachePolicy(0, 0, 4096)
        def automatic(free):
            with patch.object(cache.shutil, 'disk_usage', return_value=SimpleNamespace(free=free)), \
                 redirect_stderr(io.StringIO()):
                cache.automatic_locked(self.root, self.store, policy, [self.target])
            return len(list(receipts.glob('*.json')))
        self.assertEqual(automatic(4096), 1)
        self.assertEqual(automatic(4096), 1)
        self.assertTrue(kept.exists())
        return kept, automatic

    def test_a_pass_the_reserve_did_not_start_never_skips_a_short_reserve(self):
        kept, automatic = self.futile_working_set()
        self.assertEqual(automatic(4095), 2)
        self.assertTrue(kept.exists())
        self.assertEqual(automatic(4095), 2)

    def test_a_profile_going_idle_makes_a_futile_pass_worth_repeating(self):
        kept, automatic = self.futile_working_set()
        with patch.object(cache.time, 'time', return_value=time.time() + cache.ACTIVE_PROFILE_SECONDS):
            self.assertEqual(automatic(4096), 2)
        self.assertFalse(kept.exists())

    def older_executable(self):
        """An older and a newer core test executable; the newer one shares an object."""
        objects = {name: self.write(f'debug/deps/{name}.rcgu.o', age=age)
                   for name, age in (('old', 100), ('shared', 100), ('new', 300))}
        older = self.write('debug/deps/vera20k_core-0123456789abcdef',
                           content=b'\xcf\xfa\xed\xfeolder', age=200)
        newer = self.write('debug/deps/vera20k_core-fedcba9876543210',
                           content=b'\xcf\xfa\xed\xfenewer', age=400)
        names = {older: {objects['old'], objects['shared']}, newer: {objects['new'], objects['shared']}}
        return older, newer, objects, lambda binary: names.get(binary, set())

    def test_older_executable_and_objects_only_it_names_are_removed(self):
        older, newer, objects, dependencies = self.older_executable()
        result = self.trim(dependencies=dependencies)
        self.assertEqual(result['state'], 'trimmed', result)
        self.assertEqual(result['superseded_executables'], [str(older)])
        self.assertFalse(older.exists())
        self.assertFalse(objects['old'].exists())
        for path in (newer, objects['new'], objects['shared']):
            self.assertTrue(path.exists(), path)

    def test_executable_object_is_never_removed_ahead_of_it(self):
        older, _, objects, dependencies = self.older_executable()
        total = self.trim(dry_run=True, dependencies=dependencies)['cache_allocated_bytes']
        result = self.trim(cache.CachePolicy(total - 1, 1 << 40, 0), dependencies=dependencies)
        # The older object sorts after the executable naming it; one removal meets the budget.
        self.assertEqual(result['removed_files'], [str(older)], result)
        self.assertTrue(objects['old'].exists())

    def test_running_checkout_keeps_its_older_executables(self):
        older, _, objects, dependencies = self.older_executable()
        # Its run may still execute a recorded test executable after Cargo.
        with cargo_run.file_lock(self.store / 'checkouts' / f'{self.namespace}.lock', time.monotonic() + 5):
            result = self.trim(dependencies=dependencies)
        self.assertEqual(result['superseded_executables'], [], result)
        self.assertEqual(result['removed_files'], [])
        self.assertTrue(older.exists())
        self.assertTrue(objects['old'].exists())

    def test_automatic_pass_reclaims_older_executable_after_checkout_unlocks(self):
        older, newer, objects, dependencies = self.older_executable()
        self.used('debug', 60)  # Recently built, so the reserve leaves its output.
        policy = cache.CachePolicy(1 << 40, 1 << 40, 1 << 62)  # Keep the reserve short.
        lock = self.store / 'checkouts' / f'{self.namespace}.lock'
        receipts = self.store / 'retention'

        def automatic():
            with cargo_run.build_lock(self.store / 'cargo.lock', 0):
                cache.automatic_locked(self.root, self.store, policy, [self.target])

        with patch.object(cache, '_dependencies', side_effect=dependencies), redirect_stderr(io.StringIO()):
            with cargo_run.file_lock(lock, time.monotonic() + 5):
                automatic()
                (receipt,) = receipts.glob('*.json')
                self.assertEqual(json.loads(receipt.read_text())['removable_groups'], 0)
                automatic()
                self.assertEqual(list(receipts.glob('*.json')), [receipt])
                self.assertTrue(older.exists())
            automatic()

        self.assertFalse(older.exists())
        self.assertFalse(objects['old'].exists())
        for path in (newer, objects['new'], objects['shared']):
            self.assertTrue(path.exists(), path)

    def test_under_budget_never_invokes_expensive_dependency_inspection(self):
        self.label()
        orphan = self.write('debug/deps/orphan.rcgu.o')
        with patch.object(cache, '_dependencies', side_effect=AssertionError('unnecessary inspection')):
            result = cache.trim(self.root, cache.CachePolicy(1 << 40, 1 << 40, 0), 0)
        self.assertEqual(result['state'], 'under_budget', result)
        self.assertTrue(orphan.exists())

    def test_standalone_cli_dry_run_reports_plan_and_never_dispatches_cargo(self):
        orphan = self.write('debug/deps/orphan.rcgu.o')
        stdout, stderr = io.StringIO(), io.StringIO()
        with patch.object(Path, 'cwd', return_value=self.root), \
             patch.object(cargo_run, 'run') as build, \
             redirect_stdout(stdout), redirect_stderr(stderr):
            result = cargo_run.main(['--trim-cache', '--dry-run', '--cache-gib', '0',
                                     '--incremental-gib', '0', '--min-free-gib', '0',
                                     '--wait-seconds', '0'])
        self.assertEqual(result, 0, stderr.getvalue())
        build.assert_not_called()
        receipt = json.loads(stdout.getvalue())
        self.assertEqual(receipt['state'], 'planned')
        self.assertEqual(receipt['selected_files'], [str(orphan)])
        self.assertTrue(orphan.exists())

    def test_cli_retirement_uses_shared_owner_with_exact_labels(self):
        with patch('tools._cargo_labels.retire', return_value={'errors': []}) as retire, \
             redirect_stdout(io.StringIO()):
            result = cargo_run.main(['--retire-label', 'old-one', '--retire-label',
                                     'old-two', '--dry-run', '--wait-seconds', '0'])
        self.assertEqual(result, 0)
        self.assertEqual(retire.call_args.args[1:], (['old-one', 'old-two'], 0))
        self.assertTrue(retire.call_args.kwargs['dry_run'])

    def test_cli_rejects_ambiguous_retention_and_build_or_resolve_requests(self):
        for arguments in (
            ['--if-low-space', '--', 'build'],
            ['--trim-cache', '--if-low-space'],
            ['--retire-label', 'old', '--dry-run', '--if-low-space'],
            ['--dry-run', '--', 'build'],
            ['--retire-label', 'old', '--', 'build'],
            ['--retire-label', 'old', '--cache-gib', '0'],
            ['--retire-label', 'old', '--trim-cache'],
            ['--retire-label', 'old', '--profile', 'debug'],
            ['--trim-cache', '--label', 'validation'],
            ['--trim-cache', '--', 'build'],
            ['--resolve', 'game', '--profile', 'release', '--cache-gib', '0'],
        ):
            with self.subTest(arguments=arguments), \
                 patch.object(cargo_run, 'run') as build, \
                 redirect_stderr(io.StringIO()), self.assertRaises(SystemExit) as failure:
                cargo_run.main(arguments)
            self.assertEqual(failure.exception.code, 2)
            build.assert_not_called()


class DebugDependencyTests(unittest.TestCase):
    def test_inspector_zero_status_with_warning_still_fails_closed(self):
        good = "---\ntriple: 'arm64-apple-darwin'\nbinary-path: '/tmp/game'\nobjects: []\n...\n"
        for status, diagnostic in ((0, 'warning: missing object\n'), (1, ''), (0, '')):
            def start(command, **kwargs):
                kwargs['stderr'].write(diagnostic)
                child = MagicMock()
                child.__enter__.return_value = child
                child.stdout = io.StringIO(good)
                child.wait.return_value = status
                return child
            with self.subTest(status=status, diagnostic=diagnostic), \
                 patch.object(cache.subprocess, 'Popen', side_effect=start):
                if status or diagnostic:
                    with self.assertRaisesRegex(ValueError, 'inspection failed'):
                        cache._stream(['inspector'], lambda lines: set(lines))
                else:
                    self.assertEqual(cache._stream(['inspector'], lambda lines: set(lines)), set(good.splitlines(keepends=True)))

    def test_non_native_or_pe_format_blocks_cleanup_instead_of_guessing_dependencies(self):
        with tempfile.TemporaryDirectory() as directory:
            binary = Path(directory) / 'program'
            for content in (b'text fixture', b'MZ\x90\x00unknown PE'):
                binary.write_bytes(content)
                with self.subTest(content=content), self.assertRaisesRegex(ValueError, 'Unsupported'):
                    cache._dependencies(binary)


class PolicyTests(unittest.TestCase):
    def test_defaults_keep_a_twelve_gib_reserve(self):
        with patch.dict(os.environ):
            for key in ('VERA20K_CACHE_GIB', 'VERA20K_INCREMENTAL_GIB', 'VERA20K_MIN_FREE_GIB',
                        'VERA20K_FREE_HEADROOM_GIB'):
                os.environ.pop(key, None)
            self.assertEqual(cache.CachePolicy.from_env(), cache.CachePolicy())
            self.assertEqual(cache.CachePolicy().min_free_bytes, 12 * cache.GIB)
            self.assertEqual(cache.CachePolicy().free_headroom_bytes, 8 * cache.GIB)

    def test_decimal_environment_and_cli_overrides_have_exact_integer_byte_values(self):
        with patch.dict(os.environ, {'VERA20K_CACHE_GIB': '1.5',
                                     'VERA20K_INCREMENTAL_GIB': '0',
                                     'VERA20K_MIN_FREE_GIB': '2',
                                     'VERA20K_FREE_HEADROOM_GIB': '0.5'}):
            policy = cache.CachePolicy.from_env()
            self.assertEqual(policy, cache.CachePolicy(3 * cache.GIB // 2, 0, 2 * cache.GIB, cache.GIB // 2))
            self.assertEqual(cache.CachePolicy.from_env('0.25', free='0'),
                             cache.CachePolicy(cache.GIB // 4, 0, 0, cache.GIB // 2))

    def test_invalid_nonfinite_negative_or_fractional_byte_limits_are_rejected(self):
        for value in ('nan', 'Infinity', '-1', 'not-a-size'):
            with self.subTest(value=value), self.assertRaises(ValueError):
                cache.gib_bytes(value)
        for value in (-1, True, 1.5):
            with self.subTest(value=value), self.assertRaises(ValueError):
                cache.CachePolicy(value, 0, 0)


if __name__ == '__main__':
    unittest.main()
