"""Verify that only the compiler can be skipped, never the source scan."""
from contextlib import ExitStack, redirect_stderr
import io
import os
from pathlib import Path
import subprocess
import tempfile
import time
import unittest
from unittest.mock import patch

from tools import _cargo_guards as guards, _cargo_schedule as schedule, cargo_run
from tools._cargo_cache import CachePolicy


ARGS = ['test', '--locked', '-p', 'vera20k-arch-guards', '--lib']


class GuardSelection(unittest.TestCase):
    def test_only_the_default_guard_test_can_share_a_cold_slot(self):
        self.assertTrue(schedule.guard_test(cargo_run.cargo_args(ARGS, None)))
        self.assertTrue(schedule.guard_test(['test', '--package=vera20k-arch-guards', '--lib']))
        for extra in (['--workspace'], ['--all-features'], ['--target', 'other'], ['-p', 'another'],
                      ['--no-run'], ['--release'], ['--features=custom'], ['--jobs=2'], ['filter']):
            with self.subTest(extra=extra):
                self.assertFalse(schedule.guard_test([*ARGS, *extra]))
        self.assertFalse(schedule.guard_test(['test', '-p', 'vera20k-core', '--lib']))
        self.assertFalse(schedule.guard_test(['check', *ARGS[1:]]))


@unittest.skipUnless(os.name == 'posix', 'shared compile locks use flock')
class GuardRunner(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name).resolve()
        self.enterContext(patch.dict(os.environ, {'CARGO_HOME': str(self.root / 'home')}))
        for name in list(os.environ):
            if name.startswith(('CARGO_TARGET_', 'CARGO_BUILD_', 'CARGO_PROFILE_', 'CARGO_ENCODED_',
                                'RUSTC', 'RUSTFLAGS', 'VERA20K_SERIAL_CARGO')):
                del os.environ[name]
        subprocess.run(['git', 'init', '-q', str(self.root)], check=True)
        self.package = self.root / 'src/architecture_guards'
        self.package.mkdir(parents=True)
        (self.package / 'Cargo.toml').write_text(
            '[package]\nname="vera20k-arch-guards"\nbuild="../test_groups_build.rs"\n[lib]\npath="lib.rs"\n')
        (self.root / 'Cargo.lock').touch()
        for name in ('test_group_cfgs.rs', 'test_groups_build.rs'):
            (self.root / 'src' / name).touch()
        self.source = self.package / 'lib.rs'
        self.source.write_text('mod checks;')
        self.store, namespace = cargo_run.build_store(self.root)
        self.namespace = namespace
        self.target = cargo_run.owned_target(self.root, namespace)
        self.binary = self.target / 'debug/deps/vera20k_arch_guards-0123456789abcdef'
        self.record = self.root / '.git/cargo-arch-guards.json'
        self.enterContext(patch.object(cargo_run, 'build_processes', return_value=[]))
        self.enterContext(redirect_stderr(io.StringIO()))
        real = subprocess.check_output

        def commands(args, **kw):
            if args[0] in ('cargo', 'rustc'):
                self.assertEqual(args[1:], ['-Vv'])
                return b'test toolchain'
            return real(args, **kw)

        self.enterContext(patch.object(subprocess, 'check_output', side_effect=commands))

    def prepare(self):
        self.binary.parent.mkdir(parents=True)
        self.binary.write_text('test scanner')
        self.binary.chmod(0o700)
        key = guards.scanner_key(self.root, ARGS)
        self.assertIsNotNone(key)
        guards.remember(self.record, self.target, key, {self.binary})
        return key

    def test_reuse_checks_inputs_and_binary_but_scans_current_game_sources(self):
        key = self.prepare()
        (self.root / 'src/unit.rs').write_text('struct Unit;')
        self.assertEqual(guards.scanner_key(self.root, ARGS), key)
        self.assertEqual(guards.lookup(self.record, self.target, key), self.binary)
        for path in (self.source, self.package.parent / 'test_group_cfgs.rs', self.root / 'Cargo.lock'):
            old = path.read_bytes()
            path.write_bytes(b'changed')
            self.assertNotEqual(guards.scanner_key(self.root, ARGS), key)
            path.write_bytes(old)
        self.binary.write_text('replacement')
        self.assertIsNone(guards.lookup(self.record, self.target, key))
        self.record.write_text('not json')
        self.assertIsNone(guards.lookup(self.record, self.target, key))

    def test_reuse_declines_overrides_and_new_dependencies(self):
        self.prepare()
        for var in ('VERA20K_SERIAL_CARGO', 'CARGO_TARGET_NATIVE_RUNNER', 'RUSTFLAGS'):
            with patch.dict(os.environ, {var: '1'}):
                self.assertIsNone(guards.scanner_key(self.root, ARGS))
        with (self.package / 'Cargo.toml').open('a') as f:
            f.write('[dev-dependencies]\nfoo="1"\n')
        self.assertIsNone(guards.scanner_key(self.root, ARGS))

    def test_warm_scan_uses_no_compile_slot_and_keeps_benchmark_exclusion(self):
        self.prepare()
        args = [*ARGS, '--', 'architecture_guards::', '--test-threads=2']

        def scan(calls, **kwargs):
            self.assertEqual(calls[0]['command'], [str(self.binary), *args[-2:]])
            self.assertEqual(calls[0]['cwd'], self.package)
            self.assertTrue(schedule._occupied(self.store / 'tests' / (self.namespace + '.lock')))
            return 101

        with patch.object(schedule, 'admission', side_effect=AssertionError('joined build queue')), \
                patch.object(cargo_run, 'source_identity', return_value='same'), \
                patch.object(cargo_run, 'run_test_calls', side_effect=scan) as run:
            with cargo_run.file_lock(self.store / 'cargo.lock', time.monotonic(), shared=True):
                self.assertEqual(cargo_run.run(self.root, args, None, 0), 101)
            with cargo_run.build_lock(self.store / 'cargo.lock', 0), self.assertRaises(TimeoutError):
                cargo_run.run(self.root, args, None, 0)
            run.assert_called_once()

    def test_edit_during_scan_invalidates_a_pass(self):
        self.prepare()
        with patch.object(cargo_run, 'source_identity', side_effect=['old', 'new']), \
                patch.object(cargo_run, 'run_test_calls', return_value=0), \
                self.assertRaisesRegex(ValueError, 'Source changed'):
            cargo_run.run(self.root, ARGS, None, 0)

    def test_cold_guard_can_join_one_build_but_cannot_take_a_third_slot(self):
        other = self.target.parent / 'other'
        other.mkdir(parents=True)

        def admit(target, args):
            return schedule.admission(self.store, target, CachePolicy(min_free_bytes=0, free_headroom_bytes=0),
                                      time.monotonic(), args, profile='debug', labelled=False,
                                      focused=False, guards=schedule.guard_test(args))

        with admit(other, ['build']) as job:
            job.start_cargo()
            with admit(self.target, ARGS) as scan:
                self.assertEqual(scan.jobs, 1)
                scan.start_cargo()
                with self.assertRaises(TimeoutError), admit(self.target.parent / 'third', ARGS):
                    self.fail('third build admitted')
                self.assertFalse(scan.finish_cargo())
            self.assertTrue(job.finish_cargo())

    def test_isolated_drive_only_lends_a_guard_slot_and_preserves_reserve(self):
        primary = self.store / 'external' / 'owner'
        primary.mkdir(parents=True)
        self.target.parent.mkdir(parents=True)
        policy = CachePolicy()
        stat = Path.stat

        def devices(path, **kw):
            info = stat(path, **kw)
            if path == primary.parent:
                # The primary runs on a separate filesystem.
                return os.stat_result((*info[:2], info.st_dev + 1, *info[3:]))
            return info

        def admit(target, args, is_guard=False):
            return schedule.admission(self.store, target, policy, time.monotonic(), args, profile='debug',
                                      labelled=False, focused=True, guards=is_guard)

        with ExitStack() as first, ExitStack() as second, patch.object(schedule.shutil, 'disk_usage') as disk:
            owner = first.enter_context(admit(primary, ['build']))
            owner.start_cargo()
            disk.return_value.free = policy.min_free_bytes + schedule.GUARD_HEADROOM
            with self.assertRaises(TimeoutError), admit(self.target, ARGS, True):
                self.fail('accepted different cache roots on the same drive')
            with patch.object(Path, 'stat', devices):
                with self.assertRaises(TimeoutError), admit(self.target, ['test', '--lib', '-pother'], True):
                    self.fail('ordinary compiler crossed cache roots')
                disk.return_value.free -= 1
                with self.assertRaises(TimeoutError), admit(self.target, ARGS, True):
                    self.fail('guard consumed reserved space')
                disk.return_value.free += 1
                scan = second.enter_context(admit(self.target, ARGS, True))
                self.assertEqual(scan.jobs, 1)
                self.assertEqual(scan.peer_volume, primary.parent)
                scan.start_cargo()
                self.assertFalse(owner.finish_cargo())
                first.close()
                with self.assertRaises(TimeoutError), admit(self.target.parent / 'third', ARGS, True):
                    self.fail('another compiler inherited an incomplete retention record')
                self.assertTrue(scan.finish_cargo())
