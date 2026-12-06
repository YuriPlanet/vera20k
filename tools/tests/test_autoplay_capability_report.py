"""Synthetic protocol tests; no Rust execution or retail game assets."""
import copy
import json
from pathlib import Path
import tempfile
import unittest

from tools import autoplay_capability_report as report


def sample(tick=600, house=1):
    return {"schema": 1, "event": "sample", "tick": tick, "house_id": house,
            "honest": True, "forces_enabled": True, "production_enabled": True,
            "threat": [3,5,2,0,0,0,0], "able": [3,4,2,0,0,0,0],
            "policy_shortfall": [0,1,0,0,0,0,0],
            "sampled_able": [3,4,2,0,0,0,0],
            "available_coverage": [2,2,1,0,0,0,0],
            "main_coverage": [1,1,1,0,0,0,0],
            "coverage_records": 5, "missing_actors": 0,
            "squads": [{"role":"Attack", "state":"Muster", "want":10, "members":4,
                        "eligible_members":2, "coverage":[1,1,1,0,0,0,0]}],
            "lines": [
                {"category":"Vehicle","present":True,"product_type_id":4,
                 "product_entity":99,"ready_type_id":4,"suspended":False,"queued":2,
                 "product_in_coverage_sample":True,
                 "potential":{"status":"dynamic_gunner","mask":None}},
                *[{"category":c,"present":False} for c in ("Infantry","Aircraft","Ship")]]}


def proposal(house=1, status="static_profile", mask=6):
    return {"schema":1,"event":"proposal","tick":601,"house_id":house,
            "type_id":5,"type":"MODUNIT","category":"Vehicle","quote":800,
            "potential":{"status":status,"mask":mask},
            "policy_shortfall":[0,1,0,0,0,0,0]}


def line(row):
    return "INFO " + report.MARKER + json.dumps(row)


class CapabilityReportTests(unittest.TestCase):
    def summary(self, *rows):
        return report.summarize(report.parse(map(line, rows)))

    def test_missing_receipt_unknown(self):
        self.assertFalse(report.summarize(report.parse(["old log"]))["observed"])

    def test_projection_does_not_credit_held_or_proposed_product(self):
        h = self.summary(sample(), proposal())["houses"]["1"]
        gap = h["role_gap_screen"][1]
        self.assertEqual((gap["policy_gap_sample_sum"],gap["available_gap_sample_sum"],
                          gap["main_gap_sample_sum"]),(1,3,4))
        self.assertEqual(h["held_product_coverage_overlap_observations"],1)
        self.assertEqual(h["static_proposals_overlapping_policy_gap_by_role"]["AntiVehicle"],1)
        self.assertEqual(h["static_proposals_overlapping_policy_gap_by_role"]["AntiAir"],0)
        self.assertEqual(h["squad_screen"]["Attack"]["eligible_deficit_sample_sum"],8)

    def test_dynamic_gunner_not_credited(self):
        h = self.summary(proposal(status="dynamic_gunner",mask=None))["houses"]["1"]
        self.assertIsNone(h["role_gap_screen"])
        self.assertEqual(h["proposal_potential_status"],{"dynamic_gunner":1})
        self.assertFalse(any(h["static_proposals_overlapping_policy_gap_by_role"].values()))
        self.assertIsNone(h["held_product_coverage_overlap_observations"])

    def test_per_house_isolation_and_disabled_forces(self):
        off = sample(house=2)
        off["forces_enabled"] = False
        r = self.summary(sample(),off,proposal(house=2))["houses"]
        self.assertEqual(r["1"]["proposal_events"],0)
        self.assertEqual(r["2"]["proposal_events"],1)
        self.assertIsNone(r["2"]["role_gap_screen"])

    def test_census_exactness_and_missing_actor_rejected(self):
        for change in ({"sampled_able":[0]*7},{"missing_actors":1}):
            row = {**sample(),**change}
            with self.assertRaises(ValueError): self.summary(row)

    def test_shortfall_and_projection_validated(self):
        for change in ({"policy_shortfall":[0]*7},
                       {"main_coverage":[3]*7},
                       {"available_coverage":[8]*7}):
            with self.assertRaises(ValueError): self.summary({**sample(),**change})

    def test_squad_role_specific_bound(self):
        row = sample()
        row["squads"][0]["coverage"][1] = 2
        with self.assertRaisesRegex(ValueError,"squad coverage"): self.summary(row)
        row["squads"][0]["role"] = "Defend"
        self.summary(row)

    def test_native_line_presence_and_overlap_validation(self):
        row = sample()
        row["lines"][0]["product_entity"] = None
        with self.assertRaisesRegex(ValueError,"overlap"): self.summary(row)
        row = sample()
        row["lines"][0]["ready_type_id"] = 99
        with self.assertRaisesRegex(ValueError,"ready type"): self.summary(row)
        row = sample()
        row["lines"].pop()
        with self.assertRaisesRegex(ValueError,"missing mobile"): self.summary(row)

    def test_potential_unknown_must_not_invent_mask(self):
        for row in (proposal(status="dynamic_gunner",mask=1),proposal(mask=128)):
            with self.assertRaises(ValueError): self.summary(row)

    def test_duplicate_sample_not_duplicate_proposal(self):
        with self.assertRaisesRegex(ValueError,"duplicate sample"): self.summary(sample(),sample())
        self.assertEqual(self.summary(proposal(),proposal())["houses"]["1"]["proposal_events"],2)

    def test_shortfall_saturates_like_native_i32(self):
        self.assertEqual(report.gap([2**32-1,8],[2**31,2]),[0,6])

    def test_cli_refuses_overwrite_and_malformed_receipt(self):
        with tempfile.TemporaryDirectory() as tmp:
            log = Path(tmp)/"log"
            out = Path(tmp)/"report.json"
            log.write_text(report.MARKER+"{",encoding="utf-8")
            self.assertEqual(report.main([str(log),"--out",str(out)]),2)
            self.assertFalse(out.exists())
            log.write_text(line(sample()),encoding="utf-8")
            self.assertEqual(report.main([str(log),"--out",str(out)]),0)
            self.assertEqual(report.main([str(log),"--out",str(out)]),2)


if __name__ == "__main__":
    unittest.main()
