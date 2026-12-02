"""Regression checks of the build gate, not substitutes for Rust tests."""
import contextlib
import io
import json
from pathlib import Path
import subprocess
import tempfile
import unittest
from unittest.mock import patch

from tools import autoplay_candidate_check as gate


class CandidateCheckTests(unittest.TestCase):
    def test_discovery_rejects_zero_missing_and_ambiguous_tests(self):
        expected = {"ap010_a", "ap010_b"}
        for text in ("0 tests, 0 benchmarks\n", "m::ap010_a: test\n",
                     "m::ap010_a: test\nn::ap010_a: test\nm::ap010_b: test\n"):
            with self.assertRaises(RuntimeError):
                gate.discover(text, expected)
        self.assertEqual(gate.discover("m::ap010_a: test\nn::ap010_b: test\n", expected),
                         {"m::ap010_a", "n::ap010_b"})

    def test_results_reject_skip_ignored_missing_and_duplicate_receipts(self):
        names = {"m::ap010_a", "n::ap010_b"}
        ok = "test m::ap010_a ... ok\ntest n::ap010_b ... ok\n"
        gate.check_results(ok, names)
        for text in (ok + "SKIPPED: fixture absent\n", ok.replace("... ok", "... ignored"),
                     "test m::ap010_a ... ok\n", ok + "test m::ap010_a ... ok\n",
                     ok.replace("... ok", "... FAILED")):
            with self.assertRaises(RuntimeError):
                gate.check_results(text, names)

    def test_source_snapshot_detects_dirty_content_not_only_file_names(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            subprocess.run(["git", "init", "-q"], cwd=root, check=True)
            (root / "tracked.rs").write_text("old\n")
            subprocess.run(["git", "add", "tracked.rs"], cwd=root, check=True)
            subprocess.run(["git", "-c", "user.name=test", "-c", "user.email=test@example.invalid",
                            "commit", "-qm", "fixture"], cwd=root, check=True)
            clean = gate.source_snapshot(root)
            self.assertTrue(clean["clean"])
            (root / "new.rs").write_text("one\n")
            first = gate.source_snapshot(root)
            (root / "new.rs").write_text("two\n")
            second = gate.source_snapshot(root)
            self.assertFalse(first["clean"])
            self.assertNotEqual(first, second)
            (root / "tracked.rs").write_text("changed\n")
            self.assertNotEqual(second["diff_sha256"], gate.source_snapshot(root)["diff_sha256"])

    def test_missing_toolchain_is_failure_with_receipt(self):
        with tempfile.TemporaryDirectory() as tmp, \
                patch.object(gate, "source_snapshot", return_value={"clean": True}), \
                patch.object(gate.shutil, "which", return_value=None), \
                contextlib.redirect_stdout(io.StringIO()), contextlib.redirect_stderr(io.StringIO()):
            out = Path(tmp) / "report"
            code = gate.validate(Path(tmp), out, {"candidate": "AP-010", "expected_test_names": ["ap010_a"]},
                                 release=False, require_clean=True)
            self.assertEqual(code, 1)
            receipt = json.loads((out / "receipt.json").read_text())
            self.assertEqual(receipt["status"], "failed")
            self.assertFalse(receipt["gameplay_verified"])
            self.assertIn("toolchain", receipt["error"])

    def test_source_mutation_blocks_even_a_successful_mock_build(self):
        with tempfile.TemporaryDirectory() as tmp, \
                patch.object(gate, "source_snapshot", side_effect=[{"clean": True, "head": "a"}, {"clean": True, "head": "b"}]), \
                patch.object(gate.shutil, "which", return_value="mock"), \
                patch.object(gate, "run_step", side_effect=["", "", "", "m::ap010_a: test\n", "test m::ap010_a ... ok\n"]), \
                contextlib.redirect_stdout(io.StringIO()), contextlib.redirect_stderr(io.StringIO()):
            out = Path(tmp) / "report"
            code = gate.validate(Path(tmp), out, {"candidate": "AP-010", "expected_test_names": ["ap010_a"]},
                                 release=False, require_clean=True)
            self.assertEqual(code, 1)
            self.assertIn("source changed", json.loads((out / "receipt.json").read_text())["error"])


if __name__ == "__main__":
    unittest.main()
