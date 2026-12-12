"""The compile lock remains exclusive except for a bounded pair of Cargo jobs."""
from concurrent.futures import ThreadPoolExecutor
from contextlib import ExitStack
from dataclasses import replace
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import time
import unittest
from unittest.mock import patch

from tools import _cargo_schedule as schedule, cargo_run, scale_bench
from tools._cargo_cache import CachePolicy


CHECK = ['check', '-p', 'one', '--lib']


GAME = ['build', '--profile', 'fast', '--locked', '-p', 'vera20k', '--bin', 'vera20k']


class SelectionTests(unittest.TestCase):
    def test_only_a_library_check_or_focused_test_is_small(self):
        self.assertTrue(schedule.small_build(CHECK, False))
        self.assertTrue(schedule.small_build(['test', '-pone', '--lib'], True))
        for options in (
            ['test', '-pone', '--lib'], ['build', '-pone', '--lib'],
            ['check', '--lib'], [*CHECK, '-ptwo'], ['check', '-p*', '--lib'], [*CHECK, '--all-targets'],
            [*CHECK, '--workspace'], [*CHECK, '--tests'], [*CHECK, '--bin=game'],
        ):
            with self.subTest(options=options):
                self.assertFalse(schedule.small_build(options, False))

    def test_fast_game_requires_only_the_expected_binary(self):
        self.assertTrue(schedule.game_build(cargo_run.cargo_args(GAME, None)))
        self.assertTrue(schedule.game_build(['build', '--bin=vera20k', '--profile=fast']))
        for args in (GAME[:-2], GAME[:-1], [*GAME, '--workspace'], [*GAME, '--features=perf'],
                     [*GAME, '--bin', 'asset'], [*GAME, '--lib'], ['test', *GAME[1:]]):
            self.assertFalse(schedule.game_build(args))


class RecordedTestLocks(unittest.TestCase):
    def test_two_checkouts_can_run_tests_while_only_the_benchmark_waits(self):
        with tempfile.TemporaryDirectory() as temporary, \
                patch.object(cargo_run, 'build_processes', return_value=[]):
            store = Path(temporary)
            with patch.object(cargo_run, 'build_store', return_value=(store, 'a')):
                with cargo_run.recorded_test_lock(store, 'a'):
                    # The second runner hands off while still holding the build lock.
                    with ExitStack() as second:
                        with cargo_run.build_lock(store / 'cargo.lock', 0):
                            second.enter_context(cargo_run.recorded_test_lock(store, 'b'))
                        with cargo_run.build_lock(store / 'cargo.lock', 0):
                            pass
                        with self.assertRaises(TimeoutError), scale_bench.quiet_machine(0):
                            self.fail('benchmark overlapped recorded tests')
                    with self.assertRaises(TimeoutError), scale_bench.quiet_machine(0):
                        self.fail('benchmark ignored the remaining test')
                with scale_bench.quiet_machine(0):
                    pass


@unittest.skipUnless(os.name == 'posix', 'shared compile locks use flock')
class ScheduleTests(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.store = Path(tmp.name).resolve()
        self.target = self.store / 'targets' / 'a'
        self.other = self.store / 'targets' / 'b'
        (self.other / 'debug' / '.fingerprint').mkdir(parents=True)
        self.policy = CachePolicy(min_free_bytes=10, free_headroom_bytes=20)
        env = patch.dict(os.environ)
        env.start()
        self.addCleanup(env.stop)
        for key in ('CARGO_BUILD_JOBS', 'CARGO_BUILD_TARGET', 'CARGO_BUILD_BUILD_DIR', 'VERA20K_SERIAL_CARGO'):
            os.environ.pop(key, None)
        idle = patch.object(cargo_run, 'build_processes', return_value=[])
        self.idle = idle.start()
        self.addCleanup(idle.stop)

    def admit(self, target, *, profile='debug', labelled=False, options=CHECK, policy=None, focused=False):
        return schedule.admission(self.store, target, policy or self.policy, time.monotonic(),
                                  options, profile=profile, labelled=labelled, focused=focused)

    def test_only_cargo_overlaps_and_the_last_job_out_can_trim(self):
        with self.admit(self.target, options=['build']) as first:
            # No overlap while registering, seeding or checking free space.
            with self.assertRaises(TimeoutError), self.admit(self.other):
                self.fail('shared the admission gate')
            first.start_cargo()
            with self.admit(self.other) as second:
                self.assertTrue(second.jobs)
                self.idle.assert_called_with(os.getpid())
                second.start_cargo()
                with self.assertRaises(TimeoutError), self.admit(self.other):
                    self.fail('admitted a third build')
                with self.assertRaises(TimeoutError), cargo_run.build_lock(self.store / 'cargo.lock', 0):
                    self.fail('exclusive work overlapped Cargo')
                self.assertFalse(second.finish_cargo())
            self.assertTrue(first.finish_cargo())
        with cargo_run.build_lock(self.store / 'cargo.lock', 0):
            with self.assertRaises(TimeoutError), self.admit(self.other):
                self.fail('entered during an exclusive build')

    def test_a_third_worktree_waits_without_holding_up_the_finishing_compiler(self):
        third = self.store / 'targets/c'
        (third / 'debug/.fingerprint').mkdir(parents=True)
        with self.admit(self.target) as first, ExitStack() as pair:
            first.start_cargo()
            second = pair.enter_context(self.admit(self.other))
            second.start_cargo()

            def finish_second(_delay):
                self.assertFalse(schedule._occupied(self.store / 'admission.lock'))
                self.assertFalse(second.finish_cargo())
                pair.close()

            with patch.object(schedule.time, 'sleep', side_effect=finish_second) as wait:
                with schedule.admission(self.store, third, self.policy, time.monotonic() + 10, CHECK,
                                        profile='debug', labelled=False, focused=False) as next_job:
                    wait.assert_called_once()
                    self.assertTrue(next_job.joining)
                    next_job.start_cargo()
                    self.assertFalse(next_job.finish_cargo())
            self.assertTrue(first.finish_cargo())

    def test_a_warm_third_checkout_reuses_a_vacated_primary_slot(self):
        third = self.store / 'targets/c'
        (third / 'debug/.fingerprint').mkdir(parents=True)
        (self.other / 'fast/.fingerprint').mkdir(parents=True)
        (self.other / 'fast/vera20k').touch()
        with ExitStack() as game_run:
            with self.admit(self.target) as first:
                first.start_cargo()
                game = game_run.enter_context(self.admit(self.other, profile='fast', options=GAME))
                game.start_cargo()
                self.assertFalse(first.finish_cargo())
            # All the normal peer, headroom and benchmark checks still apply.
            with self.assertRaises(TimeoutError), self.admit(third, options=['build']):
                self.fail('admitted a second heavy compiler')
            with self.assertRaises(TimeoutError), self.admit(third, policy=replace(self.policy, min_free_bytes=1)):
                self.fail('ignored a different retention policy')
            with patch.object(schedule.shutil, 'disk_usage') as disk:
                disk.return_value.free = 29
                with self.assertRaises(TimeoutError), self.admit(third):
                    self.fail('ignored the free-space reserve')
            with self.admit(third) as refill:
                self.assertTrue(refill.joining)
                self.assertLessEqual(refill.jobs, 2)
                refill.start_cargo()
                with self.assertRaises(TimeoutError), self.admit(self.other):
                    self.fail('three simultaneous compiles')
                with self.assertRaises(TimeoutError), cargo_run.build_lock(self.store / 'cargo.lock', 0):
                    self.fail('benchmark overlapped a refill')
                self.assertFalse(game.finish_cargo())
                game_run.close()
                self.assertTrue(refill.finish_cargo())

    def test_old_secondary_never_inherits_a_stale_owners_slot_record(self):
        with self.admit(self.target) as first:
            first.start_cargo()
            with self.admit(self.other) as second:
                second.start_cargo()
                self.assertFalse(second.finish_cargo())
            self.assertTrue(first.finish_cargo())
        with cargo_run.file_lock(self.store / 'secondary.lock', time.monotonic()):
            with self.assertRaises(TimeoutError), self.admit(self.other):
                self.fail('shared with a legacy runner using stale metadata')

    def test_longer_second_job_keeps_the_build_lock_if_the_first_finishes(self):
        with ExitStack() as second_run:
            with self.admit(self.target) as first:
                first.start_cargo()
                second = second_run.enter_context(self.admit(self.other))
                second.start_cargo()
                self.assertFalse(first.finish_cargo())
            with self.assertRaises(TimeoutError), self.admit(self.target):
                self.fail('started a new pair before the second build finished')
            self.assertTrue(second.finish_cargo())

    def test_cold_cache_labels_other_profiles_and_low_disk_space_wait(self):
        with self.admit(self.target) as first:
            first.start_cargo()
            with patch.dict(os.environ, {'VERA20K_SERIAL_CARGO': '1'}):
                with self.assertRaises(TimeoutError), self.admit(self.other):
                    self.fail('ignored a request for exclusive access')
            for name in ('CARGO_BUILD_TARGET', 'CARGO_BUILD_JOBS', 'CARGO_BUILD_BUILD_DIR'):
                with patch.dict(os.environ, {name: 'set'}), self.assertRaises(TimeoutError), self.admit(self.other):
                    self.fail('shared with an explicit target, build path or job count')
            for request in (
                self.admit(self.other, options=[*CHECK, '--jobs=2']), self.admit(self.other, options=[*CHECK, '-j4']),
                self.admit(self.store / 'targets' / 'cold'), self.admit(self.other, profile=None),
                self.admit(self.other, profile='release'), self.admit(self.other, labelled=True),
                self.admit(self.other, options=['test', '-pone', '--lib']),
                self.admit(self.other, policy=replace(self.policy, min_free_bytes=1)),
            ):
                with self.assertRaises(TimeoutError), request:
                    self.fail('admitted work that needs exclusive access')
            with patch.object(schedule.shutil, 'disk_usage') as disk:
                disk.return_value.free = 29
                with self.assertRaises(TimeoutError), self.admit(self.other):
                    self.fail('overlapped without headroom')
                disk.return_value.free = 30
                with self.admit(self.other) as second:
                    self.assertTrue(second.jobs)
            self.idle.return_value = ['123 rustc']
            with self.assertRaises(TimeoutError), self.admit(self.other):
                self.fail('ignored an unwrapped compiler')

    def test_a_warm_game_and_small_job_can_start_in_either_order(self):
        (self.target / 'fast/.fingerprint').mkdir(parents=True)
        for game_first in (True, False):
            with self.subTest(game_first=game_first), patch.object(os, 'cpu_count', return_value=10):
                game = self.admit(self.target, profile='fast', options=GAME)
                check = self.admit(self.other, options=['test', '-pone', '--lib'], focused=True)
                first, second = (game, check) if game_first else (check, game)
                with first as lead:
                    self.assertIsNone(lead.jobs)
                    lead.start_cargo()
                    if not game_first:
                        with self.assertRaises(TimeoutError), self.admit(self.target, profile='fast', options=GAME):
                            self.fail('joined without a built game')
                        (self.target / 'fast/vera20k').touch()
                    with second as peer:
                        self.assertEqual(peer.jobs, 2 if game_first else 4)
                        peer.start_cargo()
                        self.assertFalse(peer.finish_cargo())
                    self.assertTrue(lead.finish_cargo())
        with self.admit(self.other, profile='fast', options=GAME) as lead:
            lead.start_cargo()
            with self.assertRaises(TimeoutError), self.admit(self.target, profile='fast', options=GAME):
                self.fail('two optimized builds overlapped')

    def test_benchmark_excludes_compilers_and_recorded_tests(self):
        with patch.object(cargo_run, 'build_store', return_value=(self.store, 'test')):
            with self.admit(self.target) as first:
                first.start_cargo()
                with self.assertRaises(TimeoutError), scale_bench.quiet_machine(0):
                    self.fail('benchmark during Cargo')
            with cargo_run.recorded_test_lock(self.store, 'test'):
                with self.assertRaises(TimeoutError), scale_bench.quiet_machine(0):
                    self.fail('benchmark during libtest')
                with self.admit(self.target):
                    pass
            with scale_bench.quiet_machine(0):
                with self.assertRaises(TimeoutError), self.admit(self.target):
                    self.fail('compile during benchmark')
                with self.assertRaises(TimeoutError), cargo_run.file_lock(self.store / 'cargo.lock', time.monotonic()):
                    self.fail('legacy compile during benchmark')

    def test_queued_exclusive_owner_stops_new_readers_but_allows_a_running_job_to_finish(self):
        with self.admit(self.target) as first:
            first.start_cargo()
            with cargo_run.file_lock(self.store / 'cargo.queue', time.monotonic()):
                with self.assertRaises(TimeoutError), self.admit(self.other):
                    self.fail('cut ahead of a queued exclusive owner')
                self.assertTrue(first.finish_cargo())

    def test_waiting_cold_build_can_lend_one_spare_slot(self):
        cold = self.store / 'targets/cold'
        with ExitStack() as running:
            first = running.enter_context(self.admit(self.target, options=['build']))
            first.start_cargo()

            def while_waiting(_delay):
                # The cold checkout cannot join. A later warm check can,
                # but it must pass the same safety checks as a normal peer.
                self.idle.return_value = ['123 rustc']
                with self.assertRaises(TimeoutError), self.admit(self.other):
                    self.fail('overlapped unwrapped compiler')
                self.idle.return_value = []
                with self.admit(self.other) as check:
                    self.assertTrue(check.joining)
                    check.start_cargo()
                    self.assertFalse(check.finish_cargo())
                with self.assertRaises(TimeoutError), self.admit(self.other):
                    self.fail('bypassed the same waiter a second time')
                self.assertTrue(first.finish_cargo())
                running.close()

            with patch.object(schedule.time, 'sleep', side_effect=while_waiting) as wait:
                with schedule.admission(self.store, cold, self.policy, time.monotonic()+10,
                                        CHECK, profile='debug', labelled=False, focused=False) as next_job:
                    self.assertFalse(next_job.joining)
                    wait.assert_called_once()

    def test_new_request_cannot_steal_the_first_free_slot(self):
        with ExitStack() as running:
            first = running.enter_context(self.admit(self.target, options=['build']))
            first.start_cargo()

            def release(_delay):
                self.assertTrue(first.finish_cargo())
                running.close()
                with self.assertRaises(TimeoutError), self.admit(self.other):
                    self.fail('late arrival became primary ahead of the waiting build')
                with self.assertRaises(TimeoutError), cargo_run.build_lock(self.store / 'cargo.lock', 0):
                    self.fail('exclusive work overtook the waiting build')

            with patch.object(schedule.time, 'sleep', side_effect=release):
                with schedule.admission(self.store, self.other, self.policy, time.monotonic()+10,
                                        ['build'], profile='debug', labelled=False, focused=False) as next_job:
                    self.assertFalse(next_job.joining)
        self.assertEqual(list((self.store / 'cargo.waiters').glob('*.wait')), [])

    def test_crashed_exclusive_request_does_not_block_the_queue(self):
        code = """
import os, sys
from pathlib import Path
from unittest.mock import patch
from tools import cargo_run
with patch.object(cargo_run, 'build_processes', return_value=[]):
    with cargo_run.build_lock(Path(sys.argv[1]) / 'cargo.lock', 5):
        os._exit(17)
"""
        child = subprocess.run([sys.executable, '-c', code, str(self.store)], timeout=15)
        self.assertEqual(child.returncode, 17)
        with self.admit(self.target) as first:
            self.assertFalse(first.joining)
        self.assertEqual(list((self.store / 'cargo.waiters').glob('*.wait')), [])

    def test_benchmark_gives_queued_work_a_turn_while_recorded_tests_finish(self):
        order = []

        def wait_for_queue(length):
            deadline = time.monotonic() + 5
            while len(list((self.store / 'cargo.waiters').glob('*.wait'))) != length:
                if time.monotonic() >= deadline:
                    self.fail('request did not join the build queue')
                time.sleep(0.01)

        def benchmark():
            with scale_bench.quiet_machine(10):
                order.append('sample')

        def compile_one():
            with schedule.admission(self.store, self.other, self.policy, time.monotonic()+10,
                                    CHECK, profile='debug', labelled=False, focused=False) as job:
                job.start_cargo()
                order.append('compile')
                job.finish_cargo()

        with patch.object(cargo_run, 'build_store', return_value=(self.store, 'test')), \
                ThreadPoolExecutor(max_workers=2) as workers:
            with cargo_run.recorded_test_lock(self.store, 'test'):
                with cargo_run.file_lock(self.store / 'cargo.queue', time.monotonic()):
                    sample = workers.submit(benchmark)
                    wait_for_queue(1)
                    build = workers.submit(compile_one)
                    wait_for_queue(2)
                build.result(timeout=5)
                self.assertEqual(order, ['compile'])
            sample.result(timeout=5)
            self.assertEqual(order, ['compile', 'sample'])

    def test_warm_builds_still_require_space_above_the_hard_reserve(self):
        (self.target / 'debug/.fingerprint').mkdir(parents=True)
        policy = CachePolicy()
        with self.admit(self.target, policy=policy) as lead, patch.object(schedule.shutil, 'disk_usage') as disk:
            lead.start_cargo()
            minimum = policy.min_free_bytes + schedule.WARM_HEADROOM
            disk.return_value.free = minimum - 1
            with self.assertRaises(TimeoutError), self.admit(self.other, policy=policy):
                self.fail('joined below the warm-build threshold')
            disk.return_value.free = minimum
            with self.admit(self.other, policy=policy) as peer:
                self.assertTrue(peer.joining)

    def test_a_crashed_owner_leaves_no_live_slot(self):
        code = """
import os, sys, time
from pathlib import Path
from unittest.mock import patch
from tools._cargo_cache import CachePolicy
from tools._cargo_schedule import admission
store = Path(sys.argv[1])
with patch('tools.cargo_run.build_processes', return_value=[]):
    with admission(store, store / 'targets/a', CachePolicy(), time.monotonic()+2,
                   ['build'], profile='debug', labelled=False, focused=False) as run:
        run.start_cargo()
        os._exit(17)
"""
        result = subprocess.run([sys.executable, '-c', code, str(self.store)], timeout=15)
        self.assertEqual(result.returncode, 17)
        with self.admit(self.other) as session:
            self.assertFalse(session.jobs)
            session.start_cargo()
            self.assertTrue(session.finish_cargo())


@unittest.skipUnless(os.name == 'posix', 'POSIX process ancestry')
class ProcessTests(unittest.TestCase):
    def test_ignore_only_descendants_of_the_managed_peer(self):
        snapshot = ('50 1 /bin/python\n51 50 /a path/cargo\n52 51 /bin/wrapper\n'
                    '53 52 /bin/rustc\n63 1 /bin/rustc\n74 1 /bin/cargo\n')
        with patch.object(cargo_run.subprocess, 'run') as ps:
            ps.return_value.stdout = snapshot
            self.assertEqual(cargo_run.build_processes(50), ['63 /bin/rustc', '74 /bin/cargo'])
            self.assertEqual(len(cargo_run.build_processes()), 4)
