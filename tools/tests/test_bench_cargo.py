"""Protect benchmark inputs and reject stale or unverified samples."""
from contextlib import redirect_stderr
import io
from pathlib import Path
import tempfile
import threading
import unittest
from unittest.mock import patch

from tools import bench_cargo as bench


class BenchmarkTests(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)
        name, code, _ = bench.EDITS[bench.TEST]
        self.path = self.root / name
        self.path.parent.mkdir(parents=True)
        self.original = code.encode() + b' {}\r\n'
        self.path.write_bytes(self.original)
        git = patch.object(bench, 'git', return_value='')
        self.git = git.start()
        self.addCleanup(git.stop)

    def test_edit_refuses_dirty_inputs_and_never_undoes_another_writers_change(self):
        self.git.return_value = ' M source.rs'
        with self.assertRaises(ValueError), bench.edit(self.root, bench.TEST, 'test_tag'):
            self.fail('edited a dirty input')
        self.assertEqual(self.path.read_bytes(), self.original)
        self.git.return_value = ''
        with self.assertRaisesRegex(RuntimeError, 'Another writer'), bench.edit(self.root, bench.TEST, 'test_tag'):
            self.path.write_bytes(b'other edit')
        self.assertEqual(self.path.read_bytes(), b'other edit')

    def test_a_passing_stale_test_is_rejected_and_the_source_restored(self):
        with patch.object(bench.subprocess, 'Popen') as launch:
            child = launch.return_value.__enter__.return_value
            child.wait.return_value = 0
            child.stdout = iter(['Command: cargo test\n', 'test stale ... ok\n',
                                 'cargo_run: 1.2 s in all: 0.1 s waiting for the build lock, '
                                 '0.0 s cache retention, 0.9 s Cargo, 0.1 s tests\n'])
            with self.assertRaisesRegex(RuntimeError, 'edited test'):
                bench.measure(self.root, bench.TEST, self.root, threading.Event())
        self.assertEqual(self.path.read_bytes(), self.original)

    def test_motion_benchmark_verifies_the_probe_and_the_requested_case(self):
        name, code, _ = bench.EDITS[bench.MOTION]
        target = self.root / name
        target.parent.mkdir(parents=True)
        target.write_text(code)
        for tag in ['motion-edit123', 'motion-edit999']:
            with patch.object(bench.subprocess, 'Popen') as launch, patch.object(bench.time, 'time_ns', return_value=123):
                child = launch.return_value.__enter__.return_value
                child.wait.return_value = 0
                child.stdout = iter(['Command: cargo test\n', tag + '\n',
                                     f'test sim::movement::motion_query::tests::{bench.MOTION_CASE} ... ok\n',
                                     'test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 17 filtered out\n',
                                     'cargo_run: 1.2 s in all: 0.1 s waiting for the build lock, '
                                     '0.0 s cache retention, 0.9 s Cargo, 0.1 s tests\n'])
                if tag == 'motion-edit123':
                    row = bench.measure(self.root, bench.MOTION, self.root, threading.Event())
                    self.assertEqual(row['registered'], 18)
                else:
                    with self.assertRaisesRegex(RuntimeError, 'motion edit'):
                        bench.measure(self.root, bench.MOTION, self.root, threading.Event())
                self.assertEqual(target.read_text(), code)

    def test_summary_separates_both_positions_and_excludes_warmup(self):
        test = dict(job='test', seconds=1, wait=0, shared=False)
        game = dict(job='game', seconds=3, wait=1, shared=True)
        with redirect_stderr(io.StringIO()) as output:
            bench.summarize([dict(round=0, runs=[dict(test, seconds=100)]),
                             dict(round=1, runs=[test]), dict(round=1, runs=[test, game])])
            bench.summarize([dict(round=1, runs=[test, game, test])])
        self.assertIn('test third  1.000 s median', output.getvalue())
        self.assertIn('test solo  1.000 s median', output.getvalue())
        self.assertIn('test first  1.000 s median', output.getvalue())
        self.assertIn('game second  3.000 s median  1.0 s median wait  1/1 joined', output.getvalue())
