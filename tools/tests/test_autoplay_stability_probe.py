import unittest
from tools import autoplay_stability_probe as probe
from tools import autoplay_benchmark as bench


class StabilityProbeTests(unittest.TestCase):
    case = dict(seed=17, map="Arena.mmx", local="america", opponent="russia")
    config = dict(bench.CONFIG, ticks=4000, progress=600)

    def log(self, level=3, batch="R5f", outcome="lost", mobile=True):
        lines = [
            f"autoplay-match: launch local=America options=SkirmishLaunchOptions {{ starting_credits: 10000, tech_level: {level}, unit_count: 0 }}",
            "autoplay-match: Player on Arena.mmx, seed 17, 4000 ticks, 512 per frame",
            "0 10000 50000 0 1 1 0 0 0",
            f"[INFO] auto play: ap020_revision tick=0 revision=AP-020 parent=AP-019 batch={batch} uca=true sbe=true barracks_first=false",
            f"[INFO] auto play: ap020r5b_tech_frontier tick=600 level=Some({level}) legal_labs=0 declared_capped_labs=2 other_unavailable_labs=1",
        ]
        if mobile:
            lines.append("[INFO] auto play: stable_u4_purchase_quote tick=610 type=E1 category=Infantry quote=200 cash=7000 spent_total=3000")
        lines += ["4000 5000 45000 30 10 12 0 0 0",
                  f"autoplay-match: {outcome} at tick 4000"]
        return "\n".join(lines) + "\n"

    def check(self, text, level=3, exit_code=0, capped=False):
        return probe.inspect(text, self.case, self.config, level, exit_code, capped)

    def test_normal_defeat_is_not_failure(self):
        self.assertEqual(self.check(self.log())["status"], "pass")

    def test_capped_or_crashing_process_fails(self):
        self.assertEqual(self.check(self.log(), capped=True)["status"], "fail")
        self.assertEqual(self.check(self.log(), exit_code=1)["status"], "fail")
        self.assertEqual(self.check(self.log()+"thread 'main' panicked at x\n")["status"], "fail")

    def test_runtime_level_and_version_must_be_observed(self):
        self.assertEqual(self.check(self.log(level=5))["status"], "fail")
        self.assertEqual(self.check(self.log(batch="R5b"))["status"], "fail")
        self.assertEqual(self.check(self.log().replace("level=Some(3)", "level=None"))["status"], "fail")

    def test_restricted_house_without_bay_still_observes_tech(self):
        text = self.log().replace(
            "ap020r5b_tech_frontier tick=600 level=Some(3) legal_labs=0 declared_capped_labs=2 other_unavailable_labs=1",
            "ap020r5e_house_tech tick=600 level=Some(3)")
        text += "[INFO] auto play: ap020r5e_income_yield tick=600 reason=all-native-bays-tech-excluded\n"
        row = self.check(text)
        self.assertEqual(row["status"], "pass")
        self.assertEqual(row["income_yields"], 1)
        self.assertEqual(row["frontier_samples"], 0)
        self.assertEqual(row["house_tech_samples"], 1)
        self.assertEqual(self.check(text.replace("level=Some(3)", "level=Some(5)"))["status"], "fail")

    def test_r5f_diagnostics_are_observations_not_outcomes(self):
        text=self.log()
        text+="[INFO] auto play: ap020r5f_income_yield tick=600 hold=0 free=500\n"
        text+="[INFO] auto play: ap020r5f_site_page tick=700 type=LAB next=128 paid=true\n"
        text+="[INFO] auto play: ap020r5f_strike_stall tick=800 actor=17 post=(8,9)\n"
        text+="[INFO] auto play: ap020r5f_strike_clear tick=900 leases=1\n"
        row=self.check(text)
        self.assertEqual(row["status"],"pass")
        self.assertEqual((row["income_yields"],row["site_pages"],row["strike_stalls"],row["strike_clears"]),
                         (1,1,1,1))

    def test_disallowed_research_fails(self):
        text = self.log()+"[INFO] auto play: ap020r5b_research_purchase tick=2000 type=LAB level=Some(3) required=5 proposed=true\n"
        self.assertEqual(self.check(text)["status"], "fail")

    def test_no_proposals_requires_review_not_fake_pass(self):
        self.assertEqual(self.check(self.log(mobile=False))["status"], "review")

    def test_stock_opening_and_duplicate_generator(self):
        lines = [
            "[INFO] auto play: build GAPOWR at tick 27 credits=10000",
            "[INFO] Placing building GAPOWR at (8,8) z=0",
            "[INFO] auto play: build GAREFN at tick 515 credits=9200",
            "[INFO] Placing building GAREFN at (12,12) z=0",
            "[INFO] auto play: build GAPILE at tick 1759 credits=7200",
            "[INFO] auto play: build GAWEAP at tick 2031 credits=6700",
        ]
        text = self.log(level=10,outcome="timeout")+"\n".join(lines)+"\n"
        self.assertEqual(self.check(text,level=10)["status"],"pass")
        duplicate = text.replace(lines[2],"[INFO] auto play: build GAPOWR at tick 515 credits=9200\n"+lines[2])
        self.assertEqual(self.check(duplicate,level=10)["status"],"fail")


if __name__ == "__main__":
    unittest.main()
