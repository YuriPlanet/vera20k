"""Merge-freeze configuration and receipt regression tests; no retail assets."""
import argparse
import json
import os
from pathlib import Path
import tempfile
import threading
import unittest
from unittest.mock import MagicMock, patch

from tools import autoplay_benchmark as bench
from tools import autoplay_candidate_check as gate
from tools.tests.autoplay_test_fixture import write_profile_manifest

FRONT = "AUTOPLAY_P3_FRONT_RETRY"
COUNTER = "AUTOPLAY_P3_COUNTER_ROUTE"
MARKER = "auto play: p35_integration_policy"


def marker(front="unset", counter="unset", revision="integration_v1"):
    return f"{MARKER} revision={revision} front_retry={front} counter_route={counter}"


class MergeFreezeTests(unittest.TestCase):
    def test_all_policy_pairs(self):
        for front in (None, "0", "1"):
            for counter in (None, "0", "1"):
                text = marker(front or "unset", counter or "unset")
                self.assertIs(bench.integration_receipt(text, front, counter)
                              ["p3_integration_verified"], True)
                self.assertIs(bench.integration_receipt(text + "\n" + text, front, counter)
                              ["p3_integration_verified"], True)

    def test_legacy_absence_is_not_explicit_control(self):
        self.assertIsNone(bench.integration_receipt("", None, None)["p3_integration_verified"])
        for front, counter in (("0", None), (None, "0"), ("0", "0"), ("1", "1")):
            self.assertIs(bench.integration_receipt("", front, counter)
                          ["p3_integration_verified"], False)

    def test_wrong_mixed_and_malformed_receipts(self):
        for text in (marker("1", "0"), marker("0", "0", "old"),
                     marker("0", "0") + "\n" + marker("0", "1"),
                     marker("0", "0") + "\n" + MARKER,
                     MARKER, marker("0", "0") + " extra"):
            self.assertIs(bench.integration_receipt(text, "0", "0")
                          ["p3_integration_verified"], False)
        self.assertIs(bench.integration_receipt(MARKER, None, None)
                      ["p3_integration_verified"], False)

    def test_invalid_request_is_not_a_valid_arm(self):
        for value in ("", "false", " 0 ", "2", "true"):
            for front, counter in ((value, None), (None, value)):
                with self.assertRaises(ValueError):
                    bench.integration_receipt(marker(), front, counter)

    def test_build_receipt_records_both_settings(self):
        with patch.dict(os.environ, {FRONT: "0", COUNTER: "1"}):
            env = gate.policy_environment()
            self.assertEqual((env[FRONT], env[COUNTER]), ("0", "1"))

    def test_execute_rejects_invalid_settings_before_launch(self):
        with patch.object(bench, "load_manifest", return_value=({}, [])):
            for key in (FRONT, COUNTER):
                with patch.dict(os.environ, {key: "bad"}):
                    with self.assertRaisesRegex(ValueError, key):
                        bench.execute(argparse.Namespace(manifest=Path("unused"), suite="all",
                                                         ai_profile="original"))

    def test_manifest_fixture_is_self_contained_and_not_v41(self):
        with tempfile.TemporaryDirectory() as temp:
            root = Path(temp)
            manifest = write_profile_manifest(root)
            data, cases = bench.load_manifest(manifest, "all")
            self.assertEqual(data["config"], bench.CONFIG)
            self.assertEqual([case["seed"] for case in cases], [20866])
            self.assertFalse((root / "v41.json").exists())

    def test_native_policy_gate_marks_mismatch_in_saved_match_receipt(self):
        case = dict(seed=20866, map="Fixture.mmx", local="america", opponent="russia")
        start = ("autoplay-match: fixture on Fixture.mmx, seed 20866, 200000 ticks, 512 per frame\n"
                 "0 10000 50000 0 1 1 0 0 0\n"
                 "autoplay-match: profile_rules rules_hash=0123456789abcdef test=true\n"
                 "autoplay-match: ai_profile house=Computer1 human=false profile=Original difficulty=Hard\n"
                 "auto play: p3_recovery_revision version=preflight_v1\n")
        terminal = "\nautoplay-match: won at tick 1800\n"
        for payload, expected in ((marker("0", "1"), "won"), (marker("1", "1"), "protocol_error"),
                                  ("", "protocol_error"), (MARKER, "protocol_error")):
            with self.subTest(payload=payload), tempfile.TemporaryDirectory() as temp:
                root = Path(temp)
                def launch(*args, **kwargs):
                    kwargs["stdout"].write((start + payload + terminal).encode())
                    proc = MagicMock()
                    proc.__enter__.return_value = proc
                    proc.poll.return_value = 0
                    return proc
                with patch.dict(os.environ, {FRONT: "0", COUNTER: "1"}, clear=True), \
                        patch.object(bench.subprocess, "Popen", side_effect=launch):
                    row = bench.run_case(root / "mock", root, case, bench.CONFIG,
                                         root, "fixture", threading.Event(),
                                         "original", "preflight_v1")
                self.assertEqual(row["outcome"], expected)
                self.assertTrue(row["opening_matches"])
                self.assertEqual(row["p3_integration_verified"], expected == "won")
                saved = json.loads((root / "results/20866.json").read_text())
                self.assertEqual(saved["outcome"], expected)
                self.assertEqual(saved["log_sha256"], bench.sha(root / saved["log"]))


if __name__ == "__main__":
    unittest.main()
