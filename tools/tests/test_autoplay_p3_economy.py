"""P3-07A benchmark evidence contracts, not native gameplay."""
import unittest
from tools import autoplay_benchmark as b


class EconomyTests(unittest.TestCase):
    def receipt(self, economy="true"):
        return ("autoplay-match: profile_rules rules_hash=48e0916096617de4 vera_enabled=true game_speed=1\n"
                "autoplay-match: ai_profile house=Computer1 human=false profile=Original difficulty=Hard\n"
                "auto play: p3_standoff_policy enabled=true\n"
                "auto play: p3_continuity_policy enabled=true\n"
                "auto play: p3_core_policy enabled=true\n"
                "auto play: p3_asset_policy enabled=true\n"
                "auto play: p3_endgame_policy enabled=true\n"
                "auto play: p3_transport_policy enabled=true\n"
                f"auto play: p3_economy_policy enabled={economy}\n")

    def identity(self, economy="0", core="1", continuity="1", standoff="1",
                 asset="1", endgame="1", transport="1", binary="same", profile="original"):
        return dict(config=b.CONFIG,retail_inputs={"rulesmd.ini":"hash"},jobs=1,
                    platform="win32",cpu_count=8,runner_sha256="runner",
                    ai_profile=profile,binary_sha256=binary,
                    performance_env={"AUTOPLAY_P3_STANDOFF":standoff,
                                     "AUTOPLAY_P3_CONTINUITY":continuity,
                                     "AUTOPLAY_P3_CORE":core,"AUTOPLAY_P3_ASSET":asset,
                                     "AUTOPLAY_P3_ENDGAME":endgame,
                                     "AUTOPLAY_P3_TRANSPORT":transport,
                                     "AUTOPLAY_P3_ECONOMY":economy,"AUTOPLAY_TRACE":None})

    def test_economy_native_receipt(self):
        r=b.native_profile_receipt(self.receipt(),"original","1","1","1","1","1","1","1")
        for k in ("profile_verified","p3_policy_verified","p3_continuity_verified",
                  "p3_core_verified","p3_asset_verified","p3_endgame_verified",
                  "p3_transport_verified","p3_economy_verified"):
            self.assertTrue(r[k])
        self.assertFalse(b.native_profile_receipt(self.receipt(),"original","1","1","1","1","1","1","0")["p3_economy_verified"])
        self.assertTrue(b.native_profile_receipt(self.receipt("false"),"original","1","1","1","1","1","1","0")["p3_economy_verified"])
        self.assertIsNone(b.native_profile_receipt(self.receipt(),"original","1","1","1","1","1","1")["p3_economy_verified"])

    def test_missing_and_conflicting_receipts_fail(self):
        self.assertFalse(b.native_profile_receipt("","original","1","1","1","1","1","1","1")["p3_economy_verified"])
        text=self.receipt()+"auto play: p3_economy_policy enabled=false\n"
        self.assertFalse(b.native_profile_receipt(text,"original","1","1","1","1","1","1","1")["p3_economy_verified"])

    def test_ab_requires_same_binary_and_all_fixed_earlier_modes(self):
        a,c=self.identity(),self.identity("1")
        b.validate_pair_identity(a,c,p3_economy_ab=True)
        for other in (self.identity("1",core="0"),self.identity("1",continuity="0"),
                      self.identity("1",standoff="0"),self.identity("1",asset="0"),
                      self.identity("1",endgame="0"),self.identity("1",transport="0"),
                      self.identity("1",binary="other"),
                      self.identity("1",profile="vera"),self.identity()):
            with self.assertRaises(ValueError):
                b.validate_pair_identity(a,other,p3_economy_ab=True)
        with self.assertRaises(ValueError):
            b.validate_pair_identity(self.identity(transport=None),self.identity("1",transport=None),p3_economy_ab=True)
        with self.assertRaises(ValueError):
            b.validate_pair_identity(a,c,p3_economy_ab=True,p3_transport_ab=True)
        with self.assertRaises(ValueError):
            b.validate_pair_identity(a,c)

    def test_report_distinguishes_reopening_eviction_and_deploy_request(self):
        s=self.receipt()+(
            "auto play: p3_mine_district_reopened tick=120 district=(42, 42) cells=441\n"
            "auto play: p3_mine_memory_evicted tick=150 district=(2, 2)\n"
            "auto play: p3_mine_quarantine tick=600 districts=4 clear_candidates=1\n"
            "auto play: p3_mine_quarantine tick=1200 districts=2 clear_candidates=0\n"
            "auto play: p3_expansion_plot tick=1300 maker=None plot=Some((80, 90))\n"
            "auto play: p3_expansion_replan tick=1400 maker=31 plot=(80, 90) alternate=None\n"
            "auto play: p3_expansion_deploy_requested tick=1800 maker=31 plot=(85, 95)\n")
        self.assertEqual(tuple(b.diagnostics(s)[k] for k in b.P3_ECONOMY_FIELDS),(1,1,2,1,1,1))

    def test_disabled_unknown_and_conflicting_counters_are_unavailable(self):
        for s in ("",self.receipt("false"),self.receipt()+"auto play: p3_economy_policy enabled=false\n"):
            self.assertEqual(tuple(b.economy_diagnostics(s).values()),(None,)*len(b.P3_ECONOMY_FIELDS))
        self.assertEqual(tuple(b.economy_diagnostics(self.receipt()).values()),(0,)*len(b.P3_ECONOMY_FIELDS))

    def test_original_budget_columns_are_not_shadowed(self):
        self.assertIn("budget_samples", b.ECONOMY_FIELDS)
        self.assertEqual(len(b.CSV_FIELDS), len(set(b.CSV_FIELDS)))
        self.assertTrue(set(b.ECONOMY_FIELDS).issubset(b.CSV_FIELDS))
        self.assertTrue(set(b.P3_ECONOMY_FIELDS).issubset(b.CSV_FIELDS))
        self.assertTrue(set(b.RECOVERY_FIELDS).issubset(b.CSV_FIELDS))

    def test_recovery_expiry_and_receipts_are_distinct(self):
        s=self.receipt()+(
            "auto play: p3_economy_revision version=finite_lease_v2\n"
            "auto play: p3_mine_district_expired tick=100 count=3\n"
            "auto play: p3_mine_district_expired tick=110 count=2\n"
            "auto play: p3_mine_district_reopened tick=120 district=(42,42) cells=441\n"
            "auto play: p3_expansion_deploy_requested tick=100 maker=17 plot=(80,90)\n"
            "auto play: p3_expansion_deploy_filtered tick=100 maker=17\n"
            "auto play: p3_expansion_deploy_requested tick=115 maker=17 plot=(80,90)\n"
            "auto play: p3_expansion_deploy_admitted tick=115 maker=17\n")
        d=b.diagnostics(s)
        self.assertEqual(d["p3_mine_district_expirations"],5)
        self.assertEqual(d["p3_mine_district_reopens"],1)
        self.assertEqual(d["p3_expansion_deploy_requests"],2)
        self.assertEqual(d["p3_expansion_deploy_filtered"],1)
        self.assertEqual(d["p3_expansion_deploy_admitted"],1)
        self.assertIsNone(d["p3_expansion_plot_samples"])
        self.assertIsNone(d["p3_expansion_replans"])
        self.assertEqual(b.native_profile_receipt(s,"original","1")["p3_economy_revision"],
                         "finite_lease_v2")
        self.assertTrue(all(v is None for v in b.recovery_diagnostics(self.receipt()).values()))

    def test_recovery_revision_conflict_and_disabled_counters(self):
        revision="auto play: p3_economy_revision version=finite_lease_v2\n"
        conflict=revision+"auto play: p3_economy_revision version=other\n"
        for s in (self.receipt("false")+revision,self.receipt()+conflict,""):
            self.assertTrue(all(v is None for v in b.recovery_diagnostics(s).values()))

    def test_suite_preserves_frozen_cases_and_config(self):
        old=b.ROOT/"autoplay/benchmarks/p3-field15.json"
        new=b.ROOT/"autoplay/benchmarks/p3-economy15.json"
        olddata,oldcases=b.load_manifest(old,"all")
        newdata,newcases=b.load_manifest(new,"all")
        self.assertEqual(oldcases,newcases)
        self.assertEqual(olddata["config"],newdata["config"])
        _,smoke=b.load_manifest(new,"smoke")
        self.assertEqual([c["seed"] for c in smoke],[21020,21092,21099])
        self.assertEqual(set(newdata["suites"]["dev"])|set(newdata["suites"]["holdout"]),
                         set(newdata["suites"]["all"]))


if __name__=="__main__":
    unittest.main()
