"""Transport protocol and evidence tests, not native gameplay."""
import unittest
from tools import autoplay_benchmark as b


class TransportTests(unittest.TestCase):
    def receipt(self, transport="true"):
        return ("autoplay-match: profile_rules rules_hash=48e0916096617de4 vera_enabled=true game_speed=1\n"
                "autoplay-match: ai_profile house=Computer1 human=false profile=Original difficulty=Hard\n"
                "auto play: p3_standoff_policy enabled=true\n"
                "auto play: p3_continuity_policy enabled=true\n"
                "auto play: p3_core_policy enabled=true\n"
                "auto play: p3_asset_policy enabled=true\n"
                "auto play: p3_endgame_policy enabled=true\n"
                f"auto play: p3_transport_policy enabled={transport}\n")

    def identity(self, transport="0", core="1", continuity="1", standoff="1",
                 asset="1", endgame="1", binary="same", profile="original"):
        return dict(config=b.CONFIG,retail_inputs={"rulesmd.ini":"hash"},jobs=1,
                    platform="win32",cpu_count=8,runner_sha256="runner",
                    ai_profile=profile,binary_sha256=binary,
                    performance_env={"AUTOPLAY_P3_STANDOFF":standoff,
                                     "AUTOPLAY_P3_CONTINUITY":continuity,
                                     "AUTOPLAY_P3_CORE":core,"AUTOPLAY_P3_ASSET":asset,
                                     "AUTOPLAY_P3_ENDGAME":endgame,
                                     "AUTOPLAY_P3_TRANSPORT":transport,"AUTOPLAY_TRACE":None})

    def test_transport_native_receipt(self):
        r=b.native_profile_receipt(self.receipt(),"original","1","1","1","1","1","1")
        for k in ("profile_verified","p3_policy_verified","p3_continuity_verified",
                  "p3_core_verified","p3_asset_verified","p3_endgame_verified","p3_transport_verified"):
            self.assertTrue(r[k])
        self.assertFalse(b.native_profile_receipt(self.receipt(),"original","1","1","1","1","1","0")["p3_transport_verified"])
        self.assertTrue(b.native_profile_receipt(self.receipt("false"),"original","1","1","1","1","1","0")["p3_transport_verified"])
        self.assertIsNone(b.native_profile_receipt(self.receipt(),"original","1","1","1","1","1")["p3_transport_verified"])

    def test_missing_conflicting_transport_receipts_fail(self):
        self.assertFalse(b.native_profile_receipt("","original","1","1","1","1","1","1")["p3_transport_verified"])
        text=self.receipt()+"auto play: p3_transport_policy enabled=false\n"
        self.assertFalse(b.native_profile_receipt(text,"original","1","1","1","1","1","1")["p3_transport_verified"])

    def test_ab_requires_same_binary_and_explicit_earlier_modes(self):
        a,c=self.identity(),self.identity("1")
        b.validate_pair_identity(a,c,p3_transport_ab=True)
        for other in (self.identity("1",core="0"),self.identity("1",continuity="0"),
                      self.identity("1",standoff="0"),self.identity("1",asset="0"),
                      self.identity("1",endgame="0"),self.identity("1",binary="other"),
                      self.identity("1",profile="vera"),self.identity()):
            with self.assertRaises(ValueError):
                b.validate_pair_identity(a,other,p3_transport_ab=True)
        with self.assertRaises(ValueError):
            b.validate_pair_identity(self.identity(endgame=None),self.identity("1",endgame=None),p3_transport_ab=True)
        with self.assertRaises(ValueError):
            b.validate_pair_identity(a,c,p3_transport_ab=True,p3_endgame_ab=True)
        with self.assertRaises(ValueError):
            b.validate_pair_identity(a,c)

    def test_report_separates_proposal_admission_boarding_and_handoff(self):
        s=self.receipt()+(
            "auto play: p3_ferry_transfer_proposed tick=10 carrier=2 actor=3 target=4\n"
            "auto play: p3_ferry_transfer_proposed tick=20 carrier=6 actor=7 target=8\n"
            "auto play: p3_ferry_transfer_settled tick=10 carrier=2 actor=3 target=4 admitted=true\n"
            "auto play: p3_ferry_transfer_settled tick=20 carrier=6 actor=7 target=8 admitted=false\n"
            "auto play: p3_ferry_transfer_unconfirmed tick=30 carrier=9 actor=10\n"
            "auto play: p3_ferry_pickup_walk tick=40 carrier=11 actor=12 post=(4, 5)\n"
            "auto play: p3_ferry_boarded tick=60 carrier=2 actor=3 target=4 capture=true gunner=true\n"
            "auto play: p3_ferry_boarded tick=61 carrier=11 actor=12 target=13 capture=false gunner=false\n"
            "auto play: p3_ferry_boarded tick=62 carrier=14 actor=15 target=16 capture=true gunner=false\n"
            "auto play: p3_ferry_exit_unconfirmed tick=70 carrier=14 actor=15 target=16 reason=exit_disconnected\n"
            "auto play: p3_ferry_capture_handoff tick=100 carrier=2 actor=3 target=4 native=false\n"
            "auto play: p3_ferry_combat_handoff tick=110 carrier=11 actor=12 target=13\n")
        self.assertEqual(tuple(b.diagnostics(s)[k] for k in b.TRANSPORT_FIELDS),(2,1,1,1,1,3,1,1,1,1))

    def test_disabled_unknown_and_conflicting_counters_are_unavailable(self):
        for s in ("",self.receipt("false"),self.receipt()+"auto play: p3_transport_policy enabled=false\n"):
            self.assertEqual(tuple(b.transport_diagnostics(s).values()),(None,)*len(b.TRANSPORT_FIELDS))
        self.assertEqual(tuple(b.transport_diagnostics(self.receipt()).values()),(0,)*len(b.TRANSPORT_FIELDS))

    def test_suite_reuses_frozen_cases_and_config(self):
        old=b.ROOT/"autoplay/benchmarks/p3-field15.json"
        new=b.ROOT/"autoplay/benchmarks/p3-transport15.json"
        olddata,oldcases=b.load_manifest(old,"all")
        newdata,newcases=b.load_manifest(new,"all")
        self.assertEqual(oldcases,newcases)
        self.assertEqual(olddata["config"],newdata["config"])
        _,smoke=b.load_manifest(new,"smoke")
        self.assertEqual([c["seed"] for c in smoke],[20764,20966,21092])
        self.assertEqual(set(newdata["suites"]["dev"])|set(newdata["suites"]["holdout"]),
                         set(newdata["suites"]["all"]))


if __name__=="__main__":
    unittest.main()
