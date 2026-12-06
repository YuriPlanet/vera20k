"""Synthetic task-receipt protocol tests; no game or Rust execution."""
import copy
import json
from pathlib import Path
import tempfile
import unittest

from tools import autoplay_task_report as report


def activity(**values):
    row = dict.fromkeys(report.FIELDS, 0)
    row.update(values)
    return row


def sample(tick=600, house=1):
    a = activity(eligible=4, native_target=1, native_destination=1,
                 no_goal_parked_intent=1, no_goal_unclaimed=1,
                 front_assigned=2, front_no_goal=1)
    return {"schema": 1, "event": "sample", "house_id": house, "tick": tick,
            "forces_enabled": True, "main": a, "no_squad": activity(),
            "multiple_squad_memberships": 0,
            "squads": [{"role": "Attack", "state": "Muster", "want": 10,
                        "members": 5, "target": None, "activity": a.copy()}],
            "jobs": 1, "jobs_by_kind": {"Engineer": 1},
            "jobs_by_phase": {"Traveling": 1}}


def end(house=1, reason="Unconfirmed"):
    return {"schema": 1, "event": "end", "house_id": house, "tick": 601,
            "actor": 12, "kind": "Engineer", "phase": "Interrupted", "reason": reason,
            "target": 88, "cell": [1, 2], "assigned_at": 200,
            "last_progress": 500, "last_requested": 550, "refusals": 1}


def line(row):
    return "INFO " + report.MARKER + json.dumps(row)


class TaskReportTests(unittest.TestCase):
    def summarize(self, *rows):
        return report.summarize(report.parse(map(line, rows)))

    def test_missing_instrumentation_is_unknown(self):
        r = report.summarize(report.parse(["unrelated log"]))
        self.assertFalse(r["observed"])
        self.assertEqual(r["houses"], {})

    def test_house_separation_and_activity_ratios(self):
        r = self.summarize(sample(), sample(house=2), end(reason="EffectObserved"))
        first = r["houses"]["1"]
        self.assertEqual(first["main_forces_enabled"]["no_goal_unclaimed_fraction"], .25)
        self.assertEqual(first["main_forces_enabled"]["front_no_goal_fraction_of_assigned"], .5)
        self.assertEqual(first["squads_forces_enabled"]["Attack"]["eligible_deficit_sample_sum"], 6)
        self.assertEqual(first["end_reasons"], {"EffectObserved": 1})
        self.assertEqual(r["houses"]["2"]["end_events"], 0)

    def test_disabled_forces_are_not_mixed_into_utilization(self):
        off = sample()
        off["forces_enabled"] = False
        r = self.summarize(off, sample(tick=1200))["houses"]["1"]
        self.assertEqual(r["sample_count"], 2)
        self.assertEqual(r["forces_enabled_samples"], 1)
        self.assertEqual(r["main_forces_enabled"]["samples"], 1)
        self.assertIsNone(self.summarize(off)["houses"]["1"]["main_forces_enabled"])

    def test_duplicate_sample_rejected_but_terminal_events_preserved(self):
        with self.assertRaisesRegex(ValueError, "duplicate sample"):
            self.summarize(sample(), sample())
        r = self.summarize(end(), end())["houses"]["1"]
        self.assertEqual(r["end_reasons"], {"Unconfirmed": 2})
        self.assertEqual(r["sample_count"], 0)
        self.assertIsNone(r["main_forces_enabled"])

    def test_invalid_partition_rejected(self):
        row = sample()
        row["main"]["eligible"] = 5
        with self.assertRaisesRegex(ValueError, "partition"):
            self.summarize(row)

    def test_front_intersection_inconsistency_rejected(self):
        row = sample()
        row["main"]["front_no_goal"] = 3
        with self.assertRaisesRegex(ValueError, "front counts"):
            self.summarize(row)

    def test_job_kind_and_phase_totals_required(self):
        row = sample()
        row["jobs_by_kind"] = {}
        with self.assertRaisesRegex(ValueError, "total mismatch"):
            self.summarize(row)

    def test_overlap_is_visible_not_double_counted_as_main(self):
        row = sample()
        row["squads"].append(copy.deepcopy(row["squads"][0]))
        row["squads"][1]["role"] = "Defend"
        row["multiple_squad_memberships"] = 4
        r = self.summarize(row)["houses"]["1"]
        self.assertEqual(r["overlap_samples"], 1)
        self.assertEqual(r["main_forces_enabled"]["sample_sums"]["eligible"], 4)
        self.assertEqual(len(r["squads_forces_enabled"]), 2)

    def test_inconsistent_membership_rejected(self):
        row = sample()
        row["squads"] = []
        with self.assertRaisesRegex(ValueError, "membership projection"):
            self.summarize(row)

    def test_bad_schema_and_malformed_json_fail_with_line(self):
        row = sample()
        row["schema"] = True
        for bad in (line(row), report.MARKER + "{"):
            with self.assertRaisesRegex(ValueError, "line 2"):
                report.parse(["ignored", bad])

    def test_reason_validation_and_chronology(self):
        for row in (end(reason="Success"), {**end(), "last_progress": 999}):
            with self.assertRaises(ValueError):
                self.summarize(row)

    def test_cli_no_overwrite_and_missing_sample(self):
        with tempfile.TemporaryDirectory() as tmp:
            log = Path(tmp) / "log.txt"
            out = Path(tmp) / "report.json"
            log.write_text("old log", encoding="utf-8")
            self.assertEqual(report.main([str(log), "--out", str(out)]), 0)
            self.assertFalse(json.loads(out.read_text())["observed"])
            self.assertEqual(report.main([str(log), "--out", str(out)]), 2)


if __name__ == "__main__":
    unittest.main()
