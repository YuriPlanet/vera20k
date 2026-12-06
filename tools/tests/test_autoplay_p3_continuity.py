"""P3-02 policy receipts and bounded decision reference checks.

These test the benchmark/parser and reference boundaries, not native execution.
"""
import unittest
from tools import autoplay_benchmark as b


class ContinuityTests(unittest.TestCase):
    def receipt(self, mode="true", standoff="true", profile="Original"):
        return (f"autoplay-match: profile_rules rules_hash=48e0916096617de4 vera_enabled=true game_speed=1\n"
                f"autoplay-match: ai_profile house=Computer1 human=false profile={profile} difficulty=Hard\n"
                f"auto play: p3_standoff_policy enabled={standoff}\n"
                f"auto play: p3_continuity_policy enabled={mode}\n")

    def identity(self, continuity="0", standoff="1", binary="same", profile="original"):
        return dict(config=b.CONFIG, retail_inputs={"rulesmd.ini":"hash"}, jobs=1,
                    platform="win32", cpu_count=8, runner_sha256="runner",
                    ai_profile=profile, binary_sha256=binary,
                    performance_env={"AUTOPLAY_P3_STANDOFF":standoff,
                                     "AUTOPLAY_P3_CONTINUITY":continuity,
                                     "AUTOPLAY_TRACE":None})

    def test_native_continuity_receipt(self):
        r=b.native_profile_receipt(self.receipt(),"original","1","1")
        self.assertTrue(r["p3_continuity_verified"])
        self.assertTrue(r["p3_policy_verified"])
        self.assertTrue(r["profile_verified"])
        self.assertFalse(b.native_profile_receipt(self.receipt(),"original","1","0")["p3_continuity_verified"])
        self.assertTrue(b.native_profile_receipt(self.receipt("false"),"original","1","0")["p3_continuity_verified"])

    def test_missing_and_conflicting_native_mode(self):
        self.assertFalse(b.native_profile_receipt("","original","1","0")["p3_continuity_verified"])
        text=self.receipt()+"auto play: p3_continuity_policy enabled=false\n"
        self.assertFalse(b.native_profile_receipt(text,"original","1","1")["p3_continuity_verified"])
        self.assertIsNone(b.native_profile_receipt(text,"original","1")["p3_continuity_verified"])

    def test_continuity_ab_requires_fixed_other_policy(self):
        a,c=self.identity(),self.identity("1")
        b.validate_pair_identity(a,c,p3_continuity_ab=True)
        for other in (self.identity("1",standoff="0"), self.identity("1",binary="different"),
                      self.identity("1",profile="vera"), self.identity("0")):
            with self.assertRaises(ValueError):
                b.validate_pair_identity(a,other,p3_continuity_ab=True)
        with self.assertRaises(ValueError):
            b.validate_pair_identity(self.identity(standoff=None),self.identity("1",standoff=None),
                                     p3_continuity_ab=True)
        with self.assertRaises(ValueError):
            b.validate_pair_identity(a,c,p3_ab=True,p3_continuity_ab=True)
        with self.assertRaises(ValueError):
            b.validate_pair_identity(a,c)

    def test_trace_and_environment_must_match(self):
        a,c=self.identity(),self.identity("1")
        c["performance_env"]["AUTOPLAY_TRACE"]="42"
        with self.assertRaisesRegex(ValueError,"performance_env"):
            b.validate_pair_identity(a,c,p3_continuity_ab=True)

    def test_sampled_peaks_are_not_summed_over_time(self):
        def sample(t, values):
            names=("ordinary_retreat_wait","resume_retreat_wait","ordinary_native_wait",
                   "resume_native_wait","resume_native_replan","soft_fire_hold")
            return f"auto play: p3_continuity tick={t} "+" ".join(f"{k}={v}" for k,v in zip(names,values))+"\n"
        self.assertEqual(tuple(b.continuity_diagnostics("")[k] for k in b.CONTINUITY_FIELDS),(None,)*6)
        s=sample(600,(5,1,3,2,0,1))+sample(1200,(8,2,4,4,1,3))
        r=b.diagnostics(s)
        self.assertEqual(tuple(r[k] for k in b.CONTINUITY_FIELDS),(8,2,4,4,1,3))

    def test_disabled_sample_is_zero_not_missing(self):
        s=("auto play: p3_continuity tick=600 ordinary_retreat_wait=0 resume_retreat_wait=0 "
           "ordinary_native_wait=0 resume_native_wait=0 resume_native_replan=0 soft_fire_hold=0\n")
        self.assertEqual(tuple(b.continuity_diagnostics(s).values()),(0,)*6)

if __name__=="__main__":
    unittest.main()
