"""Tests for tools.ai_match_batch plan expansion, dry runs and outcome mapping."""
from __future__ import annotations

import json
from pathlib import Path
import tempfile
import unittest

from tools import ai_match_batch


class AiMatchBatchTests(unittest.TestCase):
    def _config(self, root: Path) -> Path:
        config = {
            "engine": "fake-sim-bench",
            "out": "runs",
            "map": "TestMap.mmx",
            "computers": 2,
            "ticks": 30,
            "seeds": [1],
            "swap_seats": True,
            "base_args": ["--watchers", "1"],
            "contestants": {
                "baseline": [],
                "candidate": ["--seat-vera-ai-ini", "{seat}:candidate.ini"],
            },
        }
        path = root / "experiment.json"
        path.write_text(json.dumps(config), encoding="utf-8")
        (root / "fake-sim-bench").write_text("", encoding="utf-8")
        return path

    def test_plan_swaps_contestant_seats(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            config_path = self._config(root)
            config = json.loads(config_path.read_text(encoding="utf-8"))
            plan = ai_match_batch.build_match_plan(config, root)
            self.assertEqual(len(plan), 2)
            self.assertEqual(plan[0]["assignments"], {"baseline": [1], "candidate": [2]})
            self.assertEqual(plan[1]["assignments"], {"baseline": [2], "candidate": [1]})
            self.assertEqual(plan[1]["order"], ["candidate", "baseline"])

    def test_seat_args_expand_and_resolve_relative_ini(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            expanded = ai_match_batch.expand_args(
                ["--seat-vera-ai-ini", "{seat}:candidate.ini"],
                [1, 2],
                root,
            )
            self.assertEqual(
                expanded,
                [
                    "--seat-vera-ai-ini",
                    f"1:{(root / 'candidate.ini').resolve()}",
                    "--seat-vera-ai-ini",
                    f"2:{(root / 'candidate.ini').resolve()}",
                ],
            )

    def test_dry_run_writes_batch_manifest_and_report(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            config_path = self._config(root)
            code = ai_match_batch.main(["--config", str(config_path), "--dry-run"])
            self.assertEqual(code, 0)
            out = root / "runs"
            batch = json.loads((out / "batch_summary.json").read_text(encoding="utf-8"))
            self.assertEqual(len(batch["matches"]), 2)
            self.assertTrue(all(match["outcome"]["result"] == "dry-run" for match in batch["matches"]))
            self.assertIn("Headless AI comparison", (out / "batch_report.md").read_text(encoding="utf-8"))

    def test_boolean_flag_does_not_swallow_next_flag_or_skip_path(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            expanded = ai_match_batch.expand_args(
                [
                    "--fix-original-bugs",
                    "--seat-vera-ai-ini",
                    "{seat}:candidate.ini",
                ],
                [1, 2],
                root,
            )
            self.assertEqual(
                expanded,
                [
                    "--fix-original-bugs",
                    "--seat-vera-ai-ini",
                    f"1:{(root / 'candidate.ini').resolve()}",
                    "--seat-vera-ai-ini",
                    f"2:{(root / 'candidate.ini').resolve()}",
                ],
            )
            resolved = ai_match_batch.resolve_relative_file_args(
                ["--fix-original-bugs", "--seat-vera-ai-ini", "1:candidate.ini"],
                root,
            )
            self.assertEqual(
                resolved,
                [
                    "--fix-original-bugs",
                    "--seat-vera-ai-ini",
                    f"1:{(root / 'candidate.ini').resolve()}",
                ],
            )

    def test_duplicate_seeds_are_rejected(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            config_path = self._config(root)
            config = json.loads(config_path.read_text(encoding="utf-8"))
            config["seeds"] = [1, 1]
            with self.assertRaises(SystemExit):
                ai_match_batch.build_match_plan(config, root)

    def test_failed_match_counts_once_as_error(self) -> None:
        plan = [{"contestant_args": {"baseline": [], "candidate": []}}]
        entry = {
            "id": "seed-1-baseline-first",
            "seed": 1,
            "order": ["baseline", "candidate"],
            "assignments": {"baseline": [1], "candidate": [2]},
            "command": [],
            "report_dir": "runs/matches/seed-1-baseline-first",
            "returncode": 0,
            "status": "failed",
            "error": "sim-bench exited 1",
            "summary": {
                "completed": False,
                "decided": True,
                "winner_seats": [2],
                "duration_s": 5.0,
                "ticks_completed": 100,
                "houses": [],
            },
        }
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            batch = ai_match_batch.aggregate({}, plan, [entry], root / "config.json", root)
        self.assertEqual(batch["matches"][0]["outcome"]["result"], "error")
        for name in ("baseline", "candidate"):
            stats = batch["contestants"][name]
            self.assertEqual(stats["matches"], 1)
            self.assertEqual(stats["errors"], 1)
            self.assertEqual(stats["wins"], 0)
            self.assertEqual(stats["losses"], 0)
            self.assertEqual(stats["timeouts"], 0)
            self.assertEqual(stats["draws"], 0)

    def test_outcome_maps_winner_seat_to_contestant(self) -> None:
        entry = {
            "status": "completed",
            "assignments": {"baseline": [1], "candidate": [2]},
            "summary": {
                "completed": True,
                "decided": True,
                "winner_seats": [2],
                "winners": ["Computer2"],
                "duration_s": 12.5,
                "ticks_completed": 100,
                "houses": [
                    {
                        "name": "Computer1",
                        "seat": 1,
                        "defeated": True,
                        "final_sample": {
                            "credits": 10,
                            "spent": 20,
                            "built": 3,
                            "units_lost": 1,
                            "buildings_lost": 0,
                            "counts": {"unit": 2, "infantry": 4, "aircraft": 0, "structure": 5},
                        },
                        "peak_units": 7,
                    },
                    {"name": "Computer2", "seat": 2, "defeated": False},
                ],
            },
        }
        outcome = ai_match_batch.outcome_for_match(entry)
        self.assertEqual(outcome["result"], "decided")
        self.assertEqual(outcome["winner"], "candidate")
        self.assertEqual(outcome["per_contestant"]["baseline"]["metrics"]["structures"], 5.0)
        self.assertEqual(outcome["per_contestant"]["baseline"]["metrics"]["units"], 2.0)


if __name__ == "__main__":
    unittest.main()