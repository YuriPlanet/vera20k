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

    def test_ap019_architecture_plan_is_mandatory_and_unique(self):
        for candidate in ("AP-019", "AP-020", "AP-021"):
            with self.assertRaises(ValueError):
                gate.architecture_tests({"candidate": candidate})
        with self.assertRaises(ValueError):
            gate.architecture_tests({"required_architecture_tests": ["x", "x"]})
        required = sorted(gate.REQUIRED_ARCHITECTURE)
        self.assertEqual(gate.architecture_tests({"candidate": "AP-019", "required_architecture_tests": required}),
                         {"architecture_guards::" + n for n in required})
        self.assertIn("tests-rules-a-n", gate.FOCUSED[gate.FOCUSED.index("--features") + 1])
        self.assertIn("tests-sim-a-b", gate.FOCUSED[gate.FOCUSED.index("--features") + 1])

    def test_architecture_discovery_does_not_accept_unrelated_or_duplicate(self):
        name = "architecture_guards::sim_ai_layers_depend_one_way"
        self.assertEqual(gate.discover_architecture(name + ": test\n", {name}), {name})
        for text in ("other::sim_ai_layers_depend_one_way: test\n", (name + ": test\n") * 2):
            with self.assertRaises(RuntimeError):
                gate.discover_architecture(text, {name})

    def test_architecture_failed_result_blocks_native_release(self):
        name = "architecture_guards::sim_ai_layers_depend_one_way"
        with tempfile.TemporaryDirectory() as tmp, \
                patch.object(gate, "source_snapshot", return_value={"clean": True}), \
                patch.object(gate.shutil, "which", return_value="mock"), \
                patch.object(gate, "run_step", side_effect=["", "", "", "m::ap010_a: test\n", "test m::ap010_a ... ok\n",
                                                             name + ": test\n", "test " + name + " ... ignored\n"]) as steps, \
                contextlib.redirect_stdout(io.StringIO()), contextlib.redirect_stderr(io.StringIO()):
            out = Path(tmp) / "report"
            code = gate.validate(Path(tmp), out, {"candidate": "fixture", "expected_test_names": ["ap010_a"],
                          "required_architecture_tests": ["sim_ai_layers_depend_one_way"]}, release=True, require_clean=True)
            self.assertEqual(code, 1)
            receipt = json.loads((out / "receipt.json").read_text())
            self.assertFalse(receipt["architecture_verified"])
            self.assertEqual(receipt["binaries"], {})
            self.assertEqual(steps.call_count, 7)

    def test_fast_build_receipt_hashes_only_actual_fast_binaries(self):
        with tempfile.TemporaryDirectory() as tmp, \
                patch.object(gate, "source_snapshot", return_value={"clean": True}), \
                patch.object(gate.shutil, "which", return_value="mock"), \
                contextlib.redirect_stdout(io.StringIO()), contextlib.redirect_stderr(io.StringIO()):
            out = Path(tmp) / "report"
            calls = []
            def fake_step(root, report, receipt, name, argv):
                calls.append((name, argv))
                if name == "focused-list":
                    return "m::ap010_a: test\n"
                if name == "focused-tests":
                    return "test m::ap010_a ... ok\n"
                if name == "fast-build":
                    native = report / "native-target" / "fast"
                    native.mkdir(parents=True)
                    suffix = ".exe" if gate.os.name == "nt" else ""
                    for binary in ("vera20k", "autoplay-match"):
                        (native / (binary + suffix)).write_bytes(binary.encode())
                return ""
            with patch.object(gate, "run_step", side_effect=fake_step):
                self.assertEqual(gate.validate(Path(tmp), out, {"candidate": "fixture",
                    "expected_test_names": ["ap010_a"]}, release=False, fast=True,
                    require_clean=True), 0)
            receipt = json.loads((out / "receipt.json").read_text())
            self.assertEqual(receipt["build_profile"], "fast")
            self.assertEqual(receipt["status"], "passed_build_and_focused_tests")
            self.assertEqual(calls[-1][0], "fast-build")
            self.assertIn("--profile", calls[-1][1])
            self.assertNotIn("--release", calls[-1][1])
            self.assertEqual(receipt["binaries"]["autoplay-match"]["sha256"],
                             gate.digest(b"autoplay-match"))
            self.assertFalse(receipt["gameplay_verified"])

    def test_architecture_success_is_recorded_without_gameplay_claim(self):
        name = "architecture_guards::sim_ai_layers_depend_one_way"
        with tempfile.TemporaryDirectory() as tmp, \
                patch.object(gate, "source_snapshot", return_value={"clean": True}), \
                patch.object(gate.shutil, "which", return_value="mock"), \
                patch.object(gate, "run_step", side_effect=["", "", "", "m::ap010_a: test\n", "test m::ap010_a ... ok\n",
                                                             name + ": test\n", "test " + name + " ... ok\n"]), \
                contextlib.redirect_stdout(io.StringIO()), contextlib.redirect_stderr(io.StringIO()):
            out = Path(tmp) / "report"
            self.assertEqual(gate.validate(Path(tmp), out, {"candidate": "fixture", "expected_test_names": ["ap010_a"],
                      "required_architecture_tests": ["sim_ai_layers_depend_one_way"]}, release=False, require_clean=True), 0)
            receipt = json.loads((out / "receipt.json").read_text())
            self.assertTrue(receipt["architecture_verified"])
            self.assertEqual(receipt["passed_architecture_tests"], [name])
            self.assertFalse(receipt["gameplay_verified"])
            self.assertFalse(receipt["performance_verified"])


    def test_policy_receipt_records_all_four_cache_flags_and_task_traces(self):
        flags = ("AUTOPLAY_P1_SHOT_CACHE", "AUTOPLAY_P1_PERIMETER_CACHE",
                 "AUTOPLAY_P1_SPATIAL_RANGE", "AUTOPLAY_P1_ROUTE_MEMO",
                 "AUTOPLAY_P1_PRODUCTION_TRACE", "AUTOPLAY_P1_TASK_RECEIPT",
                 "AUTOPLAY_P1_ORDER_INDEX", "AUTOPLAY_P1_CAPABILITY_RECEIPT", "AUTOPLAY_P1_SUPPLY_CREDIT",
                             "AUTOPLAY_P1_RESUME_INDEX", "AUTOPLAY_P1_MISSION_CONTINUITY", "AUTOPLAY_P2_KNOWN_ENEMY_RANGE", "AUTOPLAY_P2_TASK_TARGET_INDEX", "AUTOPLAY_P2_SQUAD_SELECTION", "AUTOPLAY_P2_FRONT_DISTANCE")
        with patch.dict(gate.os.environ, {**dict.fromkeys(flags, "1"),
                                         "UNRELATED_SECRET": "do-not-export"}, clear=True):
            receipt = gate.policy_environment()
        for flag in flags:
            self.assertEqual(receipt[flag], "1")
        self.assertNotIn("UNRELATED_SECRET", receipt)

    def test_unset_policy_flags_are_distinct_from_explicit_zero(self):
        with patch.dict(gate.os.environ, {"AUTOPLAY_P1_ROUTE_MEMO": "0"}, clear=True):
            receipt = gate.policy_environment()
        self.assertEqual(receipt["AUTOPLAY_P1_ROUTE_MEMO"], "0")
        self.assertIsNone(receipt["AUTOPLAY_P1_SPATIAL_RANGE"])

    def test_mod_knowledge_records_content_not_path(self):
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp) / "hints.json"
            path.write_bytes(b"first")
            with patch.dict(gate.os.environ, {"AUTOPLAY_MOD_KNOWLEDGE": str(path)}, clear=True):
                first = gate.policy_environment()
                path.write_bytes(b"second")
                second = gate.policy_environment()
            self.assertNotEqual(first["mod_knowledge"], second["mod_knowledge"])
            self.assertEqual(first["mod_knowledge"], {"present": True, "sha256": gate.digest(b"first")})
            self.assertNotIn(str(path), json.dumps(first))

    def test_changed_policy_blocks_successful_mock_native_gate(self):
        with tempfile.TemporaryDirectory() as tmp, \
                patch.object(gate, "source_snapshot", return_value={"clean": True}), \
                patch.object(gate.shutil, "which", return_value="mock"), \
                patch.object(gate, "run_step", side_effect=["", "", "", "m::ap010_a: test\n", "test m::ap010_a ... ok\n"]), \
                patch.object(gate, "policy_environment", side_effect=[{"x": "0"}, {"x": "1"}]), \
                contextlib.redirect_stdout(io.StringIO()), contextlib.redirect_stderr(io.StringIO()):
            out = Path(tmp) / "report"
            code = gate.validate(Path(tmp), out, {"candidate": "fixture",
                "expected_test_names": ["ap010_a"]}, release=False, require_clean=True)
            self.assertEqual(code, 1)
            receipt = json.loads((out / "receipt.json").read_text())
            self.assertEqual(receipt["status"], "failed")
            self.assertIn("policy inputs changed", receipt["error"])
            self.assertEqual(receipt["policy_environment_after"], {"x": "1"})


if __name__ == "__main__":
    unittest.main()
