import io
import os
from pathlib import Path
import tempfile
import unittest
from unittest import mock

from tools._cargo_cache import CachePolicy
from tools.spatial_federation import console_io, disk_space, verify
from tools.spatial_federation.verify import GateResults


class GateResultsTests(unittest.TestCase):
    def result(self, *lines):
        result = GateResults()
        for line in lines:
            result.feed(line + '\n')
        return result

    def test_parallel_captured_success(self):
        result = self.result('running 3 tests', 'test sim::b ... ok',
                             'test sim::ignored ... ignored, needs retail',
                             'test sim::a ... ok',
                             'test result: ok. 2 passed; 0 failed; 1 ignored; 0 measured;')
        self.assertIsNone(result.error({'a', 'b'}))
        self.assertIsNotNone(result.error({'ignored'}))

    def test_historical_interleaved_diagnostic_is_not_a_pass(self):
        result = self.result('stats=test sim::target ... ok', 'test sim::other ... ok',
                             'test result: ok. 2 passed; 0 failed; 0 ignored; 0 measured;')
        self.assertIn('incomplete', result.error({'target'}))

    def test_substring_and_ignored_do_not_cover_gate(self):
        result = self.result('test sim::target_extended ... ok', 'test sim::target ... ignored',
                             'test result: ok. 1 passed; 0 failed; 1 ignored; 0 measured;')
        self.assertIn('target', result.error({'target'}))

    def test_zero_passes_rejected_even_with_positive_running_count(self):
        result = self.result('running 1 test', 'test sim::a ... ignored',
                             'test result: ok. 0 passed; 0 failed; 1 ignored; 0 measured;')
        self.assertIsNotNone(result.error(set()))

    def test_failure_and_missing_summary(self):
        self.assertIsNotNone(self.result('test sim::a ... ok').error({'a'}))
        result = self.result('test sim::a ... FAILED',
                             'test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured;')
        self.assertIsNotNone(result.error({'a'}))

    def test_duplicate_terminal_record_is_rejected(self):
        result = self.result('test sim::a ... ok', 'test sim::a ... ok',
                             'test result: ok. 2 passed; 0 failed; 0 ignored; 0 measured;')
        self.assertIn('duplicate', result.error({'a'}))

    def test_missing_terminal_record_is_rejected(self):
        result = self.result('test sim::a ... ok',
                             'test result: ok. 2 passed; 0 failed; 0 ignored; 0 measured;')
        self.assertIn('incomplete', result.error({'a'}))

    def test_named_gate_must_be_observed_not_only_a_positive_total(self):
        result = self.result('test sim::a ... ok',
                             'test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured;')
        error = result.error({'a', 'missing_gate'})
        self.assertIn('required native gates', error)
        self.assertIn('missing_gate', error)


class RustBaselineTests(unittest.TestCase):
    def baseline(self):
        return {'schema': 1, 'passed': ['m::old_a', 'm::old_b'], 'ignored': ['m::retail_gate'], 'rename_map': {}}

    def test_all_old_passed_and_ignored_are_required(self):
        baseline = self.baseline()
        self.assertIsNone(verify.baseline_error({'m::old_a', 'm::old_b'}, {'m::retail_gate'}, baseline))
        error = verify.baseline_error({'m::old_a'}, {'m::retail_gate'}, baseline)
        self.assertIn('missing_passed=1', error)
        self.assertIn('m::old_b', error)

    def test_missing_old_ignored_gate_is_rejected(self):
        error = verify.baseline_error({'m::old_a', 'm::old_b'}, set(), self.baseline())
        self.assertIn('missing_ignored=1', error)
        self.assertIn('m::retail_gate', error)

    def test_retail_ignored_gate_may_run_as_passed(self):
        self.assertIsNone(verify.baseline_error({'m::old_a', 'm::old_b', 'm::retail_gate'}, set(), self.baseline()))

    def test_new_tests_may_only_add_and_rename_requires_explicit_mapping(self):
        baseline = self.baseline()
        self.assertIsNone(verify.baseline_error({'m::old_a', 'm::old_b', 'm::new_test'}, {'m::retail_gate'}, baseline))
        self.assertIsNotNone(verify.baseline_error({'m::old_a', 'm::renamed_b'}, {'m::retail_gate'}, baseline))
        mapped = dict(baseline, rename_map={'m::old_b': 'm::renamed_b'})
        self.assertIsNone(verify.baseline_error({'m::old_a', 'm::renamed_b'}, {'m::retail_gate'}, mapped))

    def test_repository_baseline_has_exact_old_100_passed_and_1_ignored(self):
        baseline = verify.load_rust_baseline()
        self.assertEqual(len(baseline['passed']), 100)
        self.assertEqual(len(baseline['ignored']), 1)
        self.assertIn('spatial_air_slot_receiver_native_flight_history', baseline['ignored'][0])


class RequiredGateClosureTests(unittest.TestCase):
    def passed_lines(self, names):
        ordered = sorted(names)
        return (
            [f'test sim::{name} ... ok\n' for name in ordered]
            + [f'test result: ok. {len(ordered)} passed; 0 failed; 0 ignored; 0 measured; 0 filtered out;\n']
        )

    def run_step(self, cmd, lines):
        class FakeProcess:
            def __init__(self, command, **kwargs):
                self.stdout = io.StringIO(''.join(lines))

            def __enter__(self):
                return self

            def __exit__(self, *args):
                return False

            def wait(self):
                return 0

        written = []
        with mock.patch.object(verify.subprocess, 'Popen', side_effect=FakeProcess), \
             mock.patch.object(verify.disk_space, 'require_free_space'):
            rc = verify.run_steps([(cmd, True)], Path('.'), {}, written.append,
                                  ['server-gate'], 'standalone-target')
        return rc, ''.join(written)

    def test_client_required_gates_fail_if_any_preview_gate_is_missing(self):
        self.assertEqual(len(verify.CLIENT_REQUIRED_GATES), 3)
        for omitted in sorted(verify.CLIENT_REQUIRED_GATES):
            result = GateResults()
            for line in self.passed_lines(verify.CLIENT_REQUIRED_GATES - {omitted}):
                result.feed(line)
            error = result.error(verify.CLIENT_REQUIRED_GATES)
            self.assertIn('required native gates', error)
            self.assertIn(omitted, error)

    def test_client_preview_step_requires_every_client_gate(self):
        omitted = sorted(verify.CLIENT_REQUIRED_GATES)[0]
        others = verify.CLIENT_REQUIRED_GATES - {omitted}
        cmd = ['python', '-m', 'tools.cargo_run', '--', 'test', '-p', 'vera20k-app-match',
               '--lib', '--features', 'test-focus,tests-app-match', 'spatial_',
               '--', '--format=pretty']
        rc, log = self.run_step(cmd, self.passed_lines(others))
        self.assertEqual(rc, 1)
        self.assertIn(omitted, log)
        self.assertIn('required native gates', log)

    def test_upstream_rule_gates_are_explicit_complete_and_prefixed(self):
        self.assertEqual(set(verify.UPSTREAM_RULE_GATES),
                         {'damage_fires_', 'voxel_recoil_', 'rocking_', 'berserk_',
                          'wall_', 'copilot_host_'})
        all_names = []
        for filter_name, names in verify.UPSTREAM_RULE_GATES.items():
            self.assertTrue(names)
            for name in names:
                self.assertTrue(name.startswith(filter_name), (filter_name, name))
            all_names.extend(names)
        self.assertEqual(len(all_names), len(set(all_names)))
        self.assertEqual([len(verify.UPSTREAM_RULE_GATES[key]) for key in
                          ('damage_fires_', 'voxel_recoil_', 'rocking_', 'berserk_',
                           'wall_', 'copilot_host_')], [7, 8, 9, 8, 2, 2])

    def test_upstream_rule_step_requires_every_named_gate(self):
        for filter_name, names in verify.UPSTREAM_RULE_GATES.items():
            omitted = sorted(names)[0]
            cmd = ['python', '-m', 'tools.cargo_run', '--', 'test', '-p', 'vera20k-sim-world',
                   '--lib', '--features', 'test-focus,tests-sim-world', filter_name,
                   '--', '--format=pretty']
            rc, log = self.run_step(cmd, self.passed_lines(names - {omitted}))
            self.assertEqual(rc, 1, filter_name)
            self.assertIn(omitted, log)


class Cp936Stream:
    encoding = 'cp936'

    def __init__(self):
        self.parts = []
        self.flushed = False

    def write(self, text):
        text.encode(self.encoding)  # raises UnicodeEncodeError for U+2714
        self.parts.append(text)
        return len(text)

    def flush(self):
        self.flushed = True


class MinimalTextStream:
    """Text sink without .buffer, .encoding, .reconfigure, or .flush."""

    def __init__(self):
        self.text = ''

    def write(self, text):
        self.text += text
        return len(text)


class FailingLog:
    def write(self, text):
        raise OSError('disk full')

    def flush(self):
        pass


class ConsoleIoTests(unittest.TestCase):
    def test_cp936_console_gets_safe_escape_while_log_keeps_exact_utf8(self):
        stream = Cp936Stream()
        with tempfile.TemporaryDirectory() as d:
            logpath = Path(d) / 'verify.log'
            with logpath.open('w', encoding='utf-8', newline='') as log:
                writer = console_io.LogWriter(log, stream)
                writer.write('✔ 中文\n')
                writer.write('second line\n')
            self.assertEqual(logpath.read_bytes(),
                             '✔ 中文\nsecond line\n'.encode('utf-8'))
        console_text = ''.join(stream.parts)
        self.assertIn('中文', console_text)
        self.assertIn('\\u2714', console_text)
        self.assertNotIn('✔', console_text)

    def test_text_stream_without_buffer_or_reconfigure_is_supported(self):
        stream = MinimalTextStream()
        console_io.safe_print('✔ 中文', file=stream)
        self.assertEqual(stream.text, '✔ 中文\n')

    def test_stringio_console_is_utf8_safe(self):
        stream = io.StringIO()
        console_io.safe_print('✔ 中文', file=stream)
        self.assertEqual(stream.getvalue(), '✔ 中文\n')

    def test_log_writer_reports_log_write_failure_without_console_output(self):
        console = io.StringIO()
        with self.assertRaises(console_io.LogWriteError) as caught:
            console_io.LogWriter(FailingLog(), console).write('must not reach console\n')
        self.assertIn('disk full', str(caught.exception))
        self.assertIn('cannot write verification log', str(caught.exception))
        self.assertEqual(console.getvalue(), '')

    def test_child_environment_forces_utf8_and_retains_values(self):
        env = console_io.utf8_child_env({'KEEP': '1', 'PYTHONUTF8': '0'})
        self.assertEqual(env['KEEP'], '1')
        self.assertEqual(env['PYTHONUTF8'], '1')
        self.assertEqual(env['PYTHONIOENCODING'], 'utf-8')

    def test_verification_environment_sets_retail_and_clears_nocapture(self):
        with mock.patch.dict(os.environ, {'RUST_TEST_NOCAPTURE': '1', 'KEEP': 'value'}):
            env = verify.verification_env(Path('D:/retail'))
        self.assertNotIn('RUST_TEST_NOCAPTURE', env)
        self.assertEqual(env['KEEP'], 'value')
        self.assertEqual(env['PYTHONUTF8'], '1')
        self.assertEqual(env['PYTHONIOENCODING'], 'utf-8')
        self.assertEqual(env['RA2_DIR'], str(Path('D:/retail')))
        self.assertEqual(env['VERA20K_REQUIRE_RETAIL_ASSETS'], '1')


class DiskSpaceTests(unittest.TestCase):
    policy = CachePolicy(cache_bytes=0, incremental_bytes=0, min_free_bytes=100, free_headroom_bytes=0)

    def test_require_free_space_blocks_with_stage_volume_and_bytes(self):
        with tempfile.TemporaryDirectory() as d:
            marker = Path(d) / 'keep.txt'
            marker.write_text('keep', encoding='utf-8')
            usage = lambda path: type('Usage', (), {'free': 99})()
            with self.assertRaises(disk_space.SpaceBlocked) as caught:
                disk_space.require_free_space(
                    'spatial server build',
                    {'server workspace target': Path(d) / 'target'},
                    policy=self.policy, disk_usage=usage)
            message = str(caught.exception)
            self.assertIn('BLOCKED', message)
            self.assertIn('spatial server build', message)
            self.assertIn('volume', message)
            self.assertIn('99', message)
            self.assertIn('100', message)
            self.assertEqual(marker.read_text(encoding='utf-8'), 'keep')

    def test_require_free_space_passes_at_reserve_and_returns_measurements(self):
        usage = lambda path: type('Usage', (), {'free': 100})()
        with tempfile.TemporaryDirectory() as d:
            report = disk_space.require_free_space(
                'standalone core build',
                {'standalone core temp target': Path(d)},
                policy=self.policy, disk_usage=usage)
        self.assertEqual(len(report), 1)
        self.assertEqual(next(iter(report.values()))['reserve_bytes'], 100)

    def test_require_free_space_fails_closed_if_measurement_fails(self):
        def denied(path):
            raise OSError('access denied')
        with tempfile.TemporaryDirectory() as d:
            with self.assertRaises(disk_space.SpaceBlocked) as caught:
                disk_space.require_free_space(
                    'engine cargo build/test',
                    {'checkout': Path(d)},
                    policy=self.policy, disk_usage=denied)
        self.assertIn('cannot measure free space', str(caught.exception))


class VerifyMainTests(unittest.TestCase):
    def repo_fixture(self, root):
        marker = root / 'src/sim/movement/parallel_pass.rs'
        marker.parent.mkdir(parents=True)
        marker.write_text('fixture', encoding='utf-8')
        return root

    def test_verify_main_propagates_child_error_exit_and_retains_log(self):
        class FakeProcess:
            def __init__(self, command, **kwargs):
                self.command = command
                self.kwargs = kwargs
                self.stdout = io.StringIO('')
            def __enter__(self):
                return self
            def __exit__(self, *args):
                return False
            def wait(self):
                return 7

        with tempfile.TemporaryDirectory() as d:
            root = self.repo_fixture(Path(d))
            logpath = root / 'verify.log'
            stdout = io.StringIO()
            with mock.patch.object(verify.subprocess, 'Popen', side_effect=FakeProcess) as popen, \
                 mock.patch.object(verify.sys, 'argv', ['verify.py', '--repo', str(root), '--log', str(logpath)]), \
                 mock.patch.object(verify.sys, 'stdout', stdout):
                rc = verify.main()
            self.assertEqual(rc, 7)
            text = logpath.read_text(encoding='utf-8')
            self.assertIn('Retail gate: False', text)
            self.assertIn('FAILED (exit 7).', text)
            self.assertEqual(popen.call_count, 1)

    def test_verify_main_returns_failure_when_log_cannot_open(self):
        with tempfile.TemporaryDirectory() as d:
            root = self.repo_fixture(Path(d))
            logpath = root / 'log-is-a-directory'
            logpath.mkdir()
            stderr = io.StringIO()
            with mock.patch.object(verify.sys, 'argv', ['verify.py', '--repo', str(root), '--log', str(logpath)]), \
                 mock.patch.object(verify.sys, 'stderr', stderr), \
                 mock.patch.object(verify.subprocess, 'Popen') as popen:
                rc = verify.main()
            self.assertEqual(rc, 1)
            self.assertIn('cannot write verification log', stderr.getvalue())
            popen.assert_not_called()

    def test_verify_main_handles_mid_run_log_write_failure(self):
        with tempfile.TemporaryDirectory() as d:
            root = self.repo_fixture(Path(d))
            logpath = root / 'verify.log'
            stderr = io.StringIO()
            failure = console_io.LogWriteError('cannot write verification log: disk full')
            with mock.patch.object(verify.sys, 'argv', ['verify.py', '--repo', str(root), '--log', str(logpath)]), \
                 mock.patch.object(verify.sys, 'stderr', stderr), \
                 mock.patch.object(verify.sys, 'stdout', io.StringIO()), \
                 mock.patch.object(console_io.LogWriter, 'write', side_effect=[None, failure]), \
                 mock.patch.object(verify.subprocess, 'Popen') as popen:
                rc = verify.main()
            self.assertEqual(rc, 1)
            self.assertIn('disk full', stderr.getvalue())
            popen.assert_not_called()


if __name__ == '__main__':
    unittest.main()
