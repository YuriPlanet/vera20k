"""P3-03A benchmark protocol tests, not native gameplay tests."""
import unittest
from pathlib import Path
from tools import autoplay_benchmark as b


class CoreTests(unittest.TestCase):
    def receipt(self, core="true", continuity="true", standoff="true"):
        return ("autoplay-match: profile_rules rules_hash=48e0916096617de4 vera_enabled=true game_speed=1\n"
                "autoplay-match: ai_profile house=Computer1 human=false profile=Original difficulty=Hard\n"
                f"auto play: p3_standoff_policy enabled={standoff}\n"
                f"auto play: p3_continuity_policy enabled={continuity}\n"
                f"auto play: p3_core_policy enabled={core}\n")

    def identity(self, core="0", continuity="1", standoff="1", binary="same", profile="original"):
        return dict(config=b.CONFIG,retail_inputs={"rulesmd.ini":"hash"},jobs=1,
                    platform="win32",cpu_count=8,runner_sha256="runner",
                    ai_profile=profile,binary_sha256=binary,
                    performance_env={"AUTOPLAY_P3_STANDOFF":standoff,
                                     "AUTOPLAY_P3_CONTINUITY":continuity,
                                     "AUTOPLAY_P3_CORE":core,"AUTOPLAY_TRACE":None})

    def test_receipt_requires_actual_core_mode(self):
        r=b.native_profile_receipt(self.receipt(),"original","1","1","1")
        for k in ("profile_verified","p3_policy_verified","p3_continuity_verified","p3_core_verified"):
            self.assertTrue(r[k])
        self.assertFalse(b.native_profile_receipt(self.receipt(),"original","1","1","0")["p3_core_verified"])
        self.assertTrue(b.native_profile_receipt(self.receipt("false"),"original","1","1","0")["p3_core_verified"])
        self.assertIsNone(b.native_profile_receipt(self.receipt(),"original","1","1")["p3_core_verified"])

    def test_missing_or_conflicting_mode(self):
        self.assertFalse(b.native_profile_receipt("","original","1","1","1")["p3_core_verified"])
        s=self.receipt()+"auto play: p3_core_policy enabled=false\n"
        self.assertFalse(b.native_profile_receipt(s,"original","1","1","1")["p3_core_verified"])

    def test_core_ab_is_single_factor(self):
        a,c=self.identity(),self.identity("1")
        b.validate_pair_identity(a,c,p3_core_ab=True)
        for other in (self.identity("1",continuity="0"),self.identity("1",standoff="0"),
                      self.identity("1",binary="other"),self.identity("1",profile="vera"),self.identity()):
            with self.assertRaises(ValueError):
                b.validate_pair_identity(a,other,p3_core_ab=True)
        with self.assertRaises(ValueError):
            b.validate_pair_identity(self.identity(continuity=None),self.identity("1",continuity=None),p3_core_ab=True)
        with self.assertRaises(ValueError):
            b.validate_pair_identity(a,c,p3_core_ab=True,p3_continuity_ab=True)
        with self.assertRaises(ValueError):
            b.validate_pair_identity(a,c)

    def test_core_requests_are_not_spending_receipts(self):
        self.assertEqual(tuple(b.core_diagnostics("").values()),(None,None,None))
        self.assertEqual(tuple(b.core_diagnostics(self.receipt("false")).values()),(0,0,0))
        s=self.receipt()+(
            "auto play: p3_core_repair_request tick=12 asset=11 priority=0 hp_permille=800 quoted=150 free=2000\n"
            "auto play: p3_core_repair_request tick=25 asset=12 priority=2 hp_permille=830 quoted=80 free=1900\n"
            "auto play: p3_core_counter_request tick=15 type=HTNK category=Vehicle\n")
        r=b.diagnostics(s)
        self.assertEqual(tuple(r[k] for k in b.CORE_FIELDS),(2,230,1))

    def test_manifest_reuses_existing_cases(self):
        old=b.ROOT/"autoplay/benchmarks/p3-field15.json"
        new=b.ROOT/"autoplay/benchmarks/p3-core15.json"
        olddata,oldcases=b.load_manifest(old,"all")
        newdata,newcases=b.load_manifest(new,"all")
        self.assertEqual(oldcases,newcases)
        self.assertEqual(olddata["config"],newdata["config"])
        _,smoke=b.load_manifest(new,"smoke")
        self.assertEqual([c["seed"] for c in smoke],[20035,20568,21099])
        self.assertEqual(set(newdata["suites"]["dev"])|set(newdata["suites"]["holdout"]),
                         set(newdata["suites"]["all"]))

if __name__=="__main__":
    unittest.main()
