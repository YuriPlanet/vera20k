"""P3-04A benchmark and receipt protocol tests; not native gameplay."""
import unittest
from tools import autoplay_benchmark as b


class AssetTests(unittest.TestCase):
    def receipt(self, asset="true"):
        return ("autoplay-match: profile_rules rules_hash=48e0916096617de4 vera_enabled=true game_speed=1\n"
                "autoplay-match: ai_profile house=Computer1 human=false profile=Original difficulty=Hard\n"
                "auto play: p3_standoff_policy enabled=true\n"
                "auto play: p3_continuity_policy enabled=true\n"
                "auto play: p3_core_policy enabled=true\n"
                f"auto play: p3_asset_policy enabled={asset}\n")

    def identity(self, asset="0", core="1", continuity="1", standoff="1", binary="same", profile="original"):
        return dict(config=b.CONFIG,retail_inputs={"rulesmd.ini":"hash"},jobs=1,
                    platform="win32",cpu_count=8,runner_sha256="runner",
                    ai_profile=profile,binary_sha256=binary,
                    performance_env={"AUTOPLAY_P3_STANDOFF":standoff,
                                     "AUTOPLAY_P3_CONTINUITY":continuity,
                                     "AUTOPLAY_P3_CORE":core,"AUTOPLAY_P3_ASSET":asset,
                                     "AUTOPLAY_TRACE":None})

    def test_asset_receipt_verifies_actual_policy(self):
        r=b.native_profile_receipt(self.receipt(),"original","1","1","1","1")
        for k in ("profile_verified","p3_policy_verified","p3_continuity_verified",
                  "p3_core_verified","p3_asset_verified"):
            self.assertTrue(r[k])
        self.assertFalse(b.native_profile_receipt(self.receipt(),"original","1","1","1","0")["p3_asset_verified"])
        self.assertTrue(b.native_profile_receipt(self.receipt("false"),"original","1","1","1","0")["p3_asset_verified"])
        self.assertIsNone(b.native_profile_receipt(self.receipt(),"original","1","1","1")["p3_asset_verified"])

    def test_missing_conflicting_receipts_fail(self):
        self.assertFalse(b.native_profile_receipt("","original","1","1","1","1")["p3_asset_verified"])
        text=self.receipt()+"auto play: p3_asset_policy enabled=false\n"
        self.assertFalse(b.native_profile_receipt(text,"original","1","1","1","1")["p3_asset_verified"])

    def test_ab_requires_same_binary_and_fixed_earlier_modes(self):
        a,c=self.identity(),self.identity("1")
        b.validate_pair_identity(a,c,p3_asset_ab=True)
        for other in (self.identity("1",core="0"),self.identity("1",continuity="0"),
                      self.identity("1",standoff="0"),self.identity("1",binary="other"),
                      self.identity("1",profile="vera"),self.identity()):
            with self.assertRaises(ValueError):
                b.validate_pair_identity(a,other,p3_asset_ab=True)
        with self.assertRaises(ValueError):
            b.validate_pair_identity(self.identity(core=None),self.identity("1",core=None),p3_asset_ab=True)
        with self.assertRaises(ValueError):
            b.validate_pair_identity(a,c,p3_asset_ab=True,p3_core_ab=True)
        with self.assertRaises(ValueError):
            b.validate_pair_identity(a,c)

    def test_counts_distinguish_pack_arrival_deploy_and_capture(self):
        text=self.receipt()+(
            "auto play: stable_u11_pack_requested tick=10 yard=1 origin=(2, 2) home=(30, 30)\n"
            "auto play: stable_u11_pack_observed tick=11 yard=1 maker=2 anchor=(30, 30)\n"
            "auto play: p3_asset_home_arrived tick=40 source=1 maker=2 anchor=3\n"
            "auto play: p3_asset_redeploy_observed tick=50 source=1 maker=2 yard=4 mode=home captured=true\n"
            "auto play: p3_asset_redeploy_observed tick=70 source=5 maker=6 yard=7 mode=home captured=false\n"
            "auto play: p3_asset_redeploy_observed tick=90 source=8 maker=9 yard=10 mode=no_anchor captured=true\n"
            "auto play: p3_asset_pack_unconfirmed tick=20 yard=8 reason=ambiguous\n"
            "auto play: p3_asset_redeploy_unconfirmed tick=30 source=12 maker=13\n"
            "auto play: p3_asset_anchor_lost tick=31 source=12 maker=13\n"
            "auto play: p3_asset_scope_released tick=32 source=14 maker=15\n"
            "auto play: p3_yard_deploy_observed tick=50 maker=2 yard=4\n")
        row=b.diagnostics(text)
        self.assertEqual(tuple(row[k] for k in b.ASSET_FIELDS),(1,1,1,1,3,1,1,1,1,1))

    def test_disabled_diagnostics_are_not_false_zero_success(self):
        self.assertEqual(tuple(b.asset_diagnostics("").values()),(None,)*len(b.ASSET_FIELDS))
        r=b.asset_diagnostics(self.receipt("false")+"auto play: stable_u11_pack_requested tick=1 yard=1\n")
        self.assertEqual(tuple(r.values()),(1,0)+(None,)*(len(b.ASSET_FIELDS)-2))

    def test_manifest_reuses_existing_cases(self):
        old=b.ROOT/"autoplay/benchmarks/p3-field15.json"
        new=b.ROOT/"autoplay/benchmarks/p3-asset15.json"
        olddata,oldcases=b.load_manifest(old,"all")
        newdata,newcases=b.load_manifest(new,"all")
        self.assertEqual(oldcases,newcases)
        self.assertEqual(olddata["config"],newdata["config"])
        _,smoke=b.load_manifest(new,"smoke")
        self.assertEqual([c["seed"] for c in smoke],[20764,20866,20444])
        self.assertEqual(set(newdata["suites"]["dev"])|set(newdata["suites"]["holdout"]),
                         set(newdata["suites"]["all"]))


if __name__=="__main__":
    unittest.main()
