"""Synthetic scoring and runner protocol checks, not native matches."""
import json
import random
import unittest
from pathlib import Path
from tempfile import TemporaryDirectory
from unittest.mock import patch
from tools.tests.autoplay_test_fixture import write_profile_manifest
from tools import autoplay_profile_probe as probe
from tools import autoplay_benchmark as bench

CASE = dict(seed=20866, map="Death.mmx", local="america", opponent="russia")
CONFIG = dict(bench.CONFIG, ticks=7200, progress=600)


def model(need, weights, candidates):
    """Python reference for the bounded normal-scorer credit only."""
    choices = [i for i in range(5) if need[i] > 0 and weights[i] >= .25]
    if not choices:
        return list(need)
    role = max(choices, key=lambda i: weights[i]*min(need[i],3))
    adjusted = list(need)
    adjusted[role] -= 1
    if min(need[role],3) == min(adjusted[role],3):
        return list(need)
    if not any(any(n>0 and w>=.25 for n,w in zip(adjusted,c)) for c in candidates):
        return list(need)
    return adjusted


def marker(tick=600, enabled=True, count=1):
    return f"[INFO] auto play: ap020_supply_credit_mode tick={tick} enabled={str(enabled).lower()} evaluations={count}\\n".replace("\\n","\n")


def row(mode, profile="Vera", count=1):
    return dict(seed=CASE["seed"], requested_profile=profile,
                status="pass", supply_credit=mode, rules_hash="hash", game_speed=1,
                cache_on=True, batch="R5f", mode="throughput", shot_cache="off",
                perimeter_cache="off", spatial_range="off", route_memo="off",
                command=["match"], case=CASE, houses=[{"profile":profile}],
                supply_receipt={"enabled":mode=="on", "evaluations_observed":count if mode=="on" else 0},
                outcome="won" if mode=="on" else "lost", tick=6000,
                census=[[600,4000,20000,100,1 if mode=="on" else 2,40,2,0,0]], process_tick_per_second=70)


class SupplyModelTests(unittest.TestCase):
    def test_one_credit_stable_tie(self):
        self.assertEqual(model([2,2,1,0,0,0,0],[.5,.5,.1,0,0,0,0],
                               [[0,1,0,0,0,0,0]]),[1,2,1,0,0,0,0])

    def test_no_weak_or_specialist_credit(self):
        n=[1,0,0,0,0,1,1]
        self.assertEqual(model(n,[.1,0,0,0,0,1,1],[[1]*7]),n)

    def test_no_residual_answer_keeps_original_gap(self):
        n=[1,0,0,0,0,0,0]
        self.assertEqual(model(n,[1,0,0,0,0,0,0],[[1]*7]),n)

    def test_saturated_gap_no_change(self):
        n=[4,0,0,0,0,0,0]
        self.assertEqual(model(n,[1,0,0,0,0,0,0],[[1]*7]),n)

    def test_randomized_bound_and_meaningful_residual(self):
        rng=random.Random(20261205)
        for _ in range(3000):
            n=[rng.randrange(8) for _ in range(7)]
            w=[rng.randrange(5)/4 for _ in range(7)]
            cs=[[rng.randrange(5)/4 for _ in range(7)] for _ in range(3)]
            result=model(n,w,cs)
            diff=[a-b for a,b in zip(n,result)]
            self.assertTrue(all(d in (0,1) for d in diff))
            self.assertLessEqual(sum(diff),1)
            if sum(diff):
                i=diff.index(1)
                self.assertLess(i,5)
                self.assertGreaterEqual(w[i],.25)
                self.assertNotEqual(min(n[i],3),min(result[i],3))
                self.assertTrue(any(any(a>0 and b>=.25 for a,b in zip(result,c)) for c in cs))


class SupplyProtocolTests(unittest.TestCase):
    def test_explicit_mode_and_counter(self):
        v=probe.supply_mode_receipt(marker(count=1)+marker(1200,count=2),"on",1800)
        self.assertEqual(v["evaluations_observed"],2)
        self.assertEqual(v["last_tick"],1200)
        self.assertEqual(probe.supply_mode_receipt(marker(enabled=False,count=0),"off",600)["evaluations_observed"],0)
        self.assertIsNone(probe.supply_mode_receipt("",None,600))

    def test_missing_wrong_or_unexpected_mode(self):
        for text,mode in (("", "on"),(marker(),"off"),(marker(),None),
                          (marker(enabled=False,count=1),"off"),(marker()+"auto play: ap020_supply_credit_mode malformed","on")):
            with self.assertRaises(ValueError): probe.supply_mode_receipt(text,mode,1200)

    def test_counter_or_window_violation(self):
        for text in (marker()+marker(),marker(count=3)+marker(1200,count=2),marker(601),marker(1800)):
            with self.assertRaises(ValueError): probe.supply_mode_receipt(text,"on",1200)

    def test_policy_ab_accepts_behavior_difference(self):
        p=probe.supply_ab_results([row("on"),row("off")])[0]
        self.assertTrue(p["valid"])
        self.assertFalse(p["same_sampled_census"])
        self.assertTrue(p["evaluation_exercised_observed"])
        self.assertNotEqual(p["outcomes"]["on"],p["outcomes"]["off"])

    def test_ab_missing_context_or_mode_rejected(self):
        self.assertFalse(probe.supply_ab_results([row("on")])[0]["valid"])
        off=row("off"); off["rules_hash"]="different"
        self.assertFalse(probe.supply_ab_results([row("on"),off])[0]["valid"])
        off=row("off"); off["supply_receipt"]=None
        self.assertFalse(probe.supply_ab_results([row("on"),off])[0]["valid"])

    def test_no_exercise_not_claimed_as_improvement(self):
        p=probe.supply_ab_results([row("on",count=0),row("off")])[0]
        self.assertTrue(p["valid"])
        self.assertFalse(p["evaluation_exercised_observed"])

    def test_cli_isolates_supply_setting(self):
        with TemporaryDirectory() as temp:
            root=Path(temp); binary=root/"match"; binary.write_bytes(b"mock binary")
            out=root/"out"; calls=[]
            def trial(binary,ra2,out,case,config,profile,batch,mode,cache_on,label,env,
                      shot,perimeter,spatial,route_memo):
                supply={"1":"on","0":"off"}[env["AUTOPLAY_P1_SUPPLY_CREDIT"]]
                calls.append((profile,supply))
                self.assertEqual(env["AUTOPLAY_P1_SHOT_CACHE"],"0")
                r=row(supply,profile)
                r.update(label=label,case=case,mode=mode,cache_on=cache_on)
                return r
            args=["--manifest",str(write_profile_manifest(root)),"--binary",str(binary),"--ra2-dir",str(root),"--out",str(out),
                  "--seed","20866","--mode","throughput","--shot-cache","off","--supply-credit","ab"]
            with patch.object(probe,"source_receipt",return_value={"source_head":"fixture"}), \
                 patch.object(bench,"input_fingerprint",return_value={}), \
                 patch.object(probe,"run_one",side_effect=trial):
                self.assertEqual(probe.main(args),0)
            self.assertEqual(set(calls),{(p,m) for p in ("Original","Vera") for m in ("on","off")})
            self.assertEqual(len(calls),4)
            result=json.loads((out/"summary.json").read_text())
            self.assertEqual(len(result["supply_ab"]),2)
            with self.assertRaises(SystemExit):
                probe.main(args+["--route-memo","ab"])


if __name__=="__main__":
    unittest.main()
