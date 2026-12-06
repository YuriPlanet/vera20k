"""P3-05A protocol and sampling tests, not native gameplay tests."""
import unittest
from tools import autoplay_benchmark as b


class EndgameTests(unittest.TestCase):
    def receipt(self, endgame="true"):
        return ("autoplay-match: profile_rules rules_hash=48e0916096617de4 vera_enabled=true game_speed=1\n"
                "autoplay-match: ai_profile house=Computer1 human=false profile=Original difficulty=Hard\n"
                "auto play: p3_standoff_policy enabled=true\n"
                "auto play: p3_continuity_policy enabled=true\n"
                "auto play: p3_core_policy enabled=true\n"
                "auto play: p3_asset_policy enabled=true\n"
                f"auto play: p3_endgame_policy enabled={endgame}\n")

    def identity(self, endgame="0", core="1", continuity="1", standoff="1",
                 asset="1", binary="same", profile="original"):
        return dict(config=b.CONFIG,retail_inputs={"rulesmd.ini":"hash"},jobs=1,
                    platform="win32",cpu_count=8,runner_sha256="runner",
                    ai_profile=profile,binary_sha256=binary,
                    performance_env={"AUTOPLAY_P3_STANDOFF":standoff,
                                     "AUTOPLAY_P3_CONTINUITY":continuity,
                                     "AUTOPLAY_P3_CORE":core,"AUTOPLAY_P3_ASSET":asset,
                                     "AUTOPLAY_P3_ENDGAME":endgame,"AUTOPLAY_TRACE":None})

    def test_endgame_native_receipt(self):
        r=b.native_profile_receipt(self.receipt(),"original","1","1","1","1","1")
        for k in ("profile_verified","p3_policy_verified","p3_continuity_verified",
                  "p3_core_verified","p3_asset_verified","p3_endgame_verified"):
            self.assertTrue(r[k])
        self.assertFalse(b.native_profile_receipt(self.receipt(),"original","1","1","1","1","0")["p3_endgame_verified"])
        self.assertTrue(b.native_profile_receipt(self.receipt("false"),"original","1","1","1","1","0")["p3_endgame_verified"])
        self.assertIsNone(b.native_profile_receipt(self.receipt(),"original","1","1","1","1")["p3_endgame_verified"])

    def test_missing_and_conflicting_receipt(self):
        self.assertFalse(b.native_profile_receipt("","original","1","1","1","1","1")["p3_endgame_verified"])
        text=self.receipt()+"auto play: p3_endgame_policy enabled=false\n"
        self.assertFalse(b.native_profile_receipt(text,"original","1","1","1","1","1")["p3_endgame_verified"])

    def test_single_factor_requires_same_binary_and_fixed_policies(self):
        a,c=self.identity(),self.identity("1")
        b.validate_pair_identity(a,c,p3_endgame_ab=True)
        for other in (self.identity("1",core="0"),self.identity("1",continuity="0"),
                      self.identity("1",standoff="0"),self.identity("1",asset="0"),
                      self.identity("1",binary="other"),self.identity("1",profile="vera"),
                      self.identity()):
            with self.assertRaises(ValueError):
                b.validate_pair_identity(a,other,p3_endgame_ab=True)
        with self.assertRaises(ValueError):
            b.validate_pair_identity(self.identity(asset=None),self.identity("1",asset=None),
                                     p3_endgame_ab=True)
        with self.assertRaises(ValueError):
            b.validate_pair_identity(a,c,p3_endgame_ab=True,p3_asset_ab=True)
        with self.assertRaises(ValueError):
            b.validate_pair_identity(a,c)

    def test_report_counts_samples_not_native_effects(self):
        s=self.receipt()+(
            "auto play: p3_cross_region tick=600 target=12 ground=180 idle=165 age=360 yard_quote=1000\n"
            "auto play: p3_cross_region tick=1200 target=12 ground=190 idle=175 age=960 yard_quote=1000\n"
            "auto play: p3_cross_region tick=1800 target=21 ground=190 idle=175 age=360 yard_quote=0\n"
            "auto play: p3_cross_funding_start tick=601 target=12 quote=1000 free=230 until=2401\n"
            "auto play: p3_cross_funding_yield tick=1200 target=12 free=600\n"
            "auto play: p3_cross_purchase tick=1900 target=21 category=Ship type=DEST\n")
        self.assertEqual(tuple(b.diagnostics(s)[k] for k in b.ENDGAME_FIELDS),(3,2,1,1,1))

    def test_disabled_or_unknown_is_not_zero_success(self):
        for s in ("",self.receipt("false"),self.receipt()+"auto play: p3_endgame_policy enabled=false\n"):
            self.assertEqual(tuple(b.endgame_diagnostics(s).values()),(None,)*len(b.ENDGAME_FIELDS))
        self.assertEqual(tuple(b.endgame_diagnostics(self.receipt()).values()),(0,)*len(b.ENDGAME_FIELDS))

    def test_manifest_reuses_frozen_cases_and_config(self):
        old=b.ROOT/"autoplay/benchmarks/p3-field15.json"
        new=b.ROOT/"autoplay/benchmarks/p3-endgame15.json"
        olddata,oldcases=b.load_manifest(old,"all")
        newdata,newcases=b.load_manifest(new,"all")
        self.assertEqual(oldcases,newcases)
        self.assertEqual(olddata["config"],newdata["config"])
        _,smoke=b.load_manifest(new,"smoke")
        self.assertEqual([c["seed"] for c in smoke],[20342,20345,20259])
        self.assertEqual(set(newdata["suites"]["dev"])|set(newdata["suites"]["holdout"]),
                         set(newdata["suites"]["all"]))


if __name__=="__main__":
    unittest.main()
