"""Reference squad selection and native receipt protocol tests.

The Python model uses heap-based prefix selection to check the required
membership semantics, not to benchmark Rust's partition implementation.
"""
from heapq import nsmallest
import json
import random
import unittest
from pathlib import Path
from tempfile import TemporaryDirectory
from unittest.mock import patch

from tools.tests.autoplay_test_fixture import write_profile_manifest
from tools import autoplay_profile_probe as probe
from tools import autoplay_benchmark as bench
from tools.tests.test_autoplay_mission_acceptance import CASE, CONFIG, native, transcript

FLAG="AUTOPLAY_P2_SQUAD_SELECTION"


def full(rows,want,aa_want=None):
    ordered=sorted(rows,key=lambda r:r[1])
    if aa_want is None:
        return {r[0] for r in ordered[:want]}
    members={r[0] for r in [r for r in ordered if r[2]][:aa_want]}
    for row in ordered:
        if len(members)>=want: break
        members.add(row[0])
    return members


def partial(rows,want,aa_want=None,enabled=True):
    n=len(rows)
    if not(enabled and 128<=n<=65536 and 0<want<=n//4):
        return full(rows,want,aa_want),n,0,False
    ranked=[(rank,i,actor,aa) for i,(actor,rank,aa) in enumerate(rows)]
    first=nsmallest(want,ranked)
    if aa_want is None:
        return {r[2] for r in first},want,0,False
    members={r[2] for r in nsmallest(aa_want,(r for r in ranked if r[3]))}
    for row in first:
        if len(members)>=want: break
        members.add(row[2])
    tail=0
    if len(members)<want:
        used={r[1] for r in first}
        remaining=sorted(r for r in ranked if r[1] not in used)
        tail=len(remaining)
        for row in remaining:
            if len(members)>=want: break
            members.add(row[2])
    return members,want,tail,tail>0


def audit(mode="on",tick=600,**changes):
    counts=dict(regroups=3,defend_lists=3,harass_lists=2,partial_lists=4,full_lists=1,
                candidate_rows=1800,rank_evals=3000,prefix_sorted=320,tail_sorted=0,
                tail_fallbacks=0,member_rows=1000,membership_digest="123456789abcdef0")
    if mode=="off":
        counts.update(partial_lists=0,full_lists=5,rank_evals=13000,prefix_sorted=1800)
    counts.update(changes)
    return (f"[INFO] {probe.SQUAD_MARKER}tick={tick} enabled={'true' if mode=='on' else 'false'} "
            +" ".join(f"{k}={counts[k]}" for k in (*probe.SQUAD_FIELDS,"membership_digest"))
            +"\n")


def trial(mode,profile="Vera",run_mode="equivalence"):
    return dict(seed=CASE["seed"],requested_profile=profile,label=mode,squad_selection=mode,
                squad_selection_receipt=probe.squad_selection_receipt(audit(mode),mode,1200),
                determinism_receipt=probe.determinism_receipt(transcript(),True,1200) if run_mode=="equivalence" else None,
                policy_environment={FLAG:"1" if mode=="on" else "0","AUTOPLAY_UCA":"1"},
                status="pass",rules_hash="0123456789abcdef",game_speed=1,
                cache_on=True,batch="R5f",mode=run_mode,case=CASE,command=["match"],
                houses=[{"profile":profile}],outcome="timeout",tick=1200,
                census=[[0,10000,50000,0,1,1,0,0,0],[600,4000,20000,100,12,40,2,0,0]],
                process_tick_per_second=None if run_mode=="equivalence" else 70)


class SelectionTests(unittest.TestCase):
    def test_far_aa_reserve_and_stable_duplicate_fallback(self):
        rows=[(1,(0,1),False)]*12+[(i,(i,i),i>=140) for i in range(2,151)]
        actual,k,tail,fallback=partial(rows,5,2)
        self.assertEqual(actual,full(rows,5,2))
        self.assertEqual(actual,{1,2,3,140,141})
        self.assertEqual((k,tail,fallback),(5,len(rows)-5,True))
        self.assertEqual(partial(rows,4)[0],{1})

    def test_aa_duplicate_rows_count_before_unique_fill(self):
        rows=[(i,(i,i),False) for i in range(200)]
        rows.extend([(999,(-10,999),True),(999,(-10,999),True),(998,(-9,998),True)])
        self.assertEqual(partial(rows,4,2)[0],full(rows,4,2))
        self.assertEqual(partial(rows,4,2)[0],{999,998,0,1})

    def test_small_dense_cap_and_zero_quota(self):
        for n,k in [(0,0),(127,4),(128,33),(65537,4),(200,0)]:
            rows=[(i,(i,i),False) for i in range(n)]
            self.assertEqual(partial(rows,k),(full(rows,k),n,0,False))
        rows=[(i,(i,i),False) for i in range(128)]
        self.assertEqual(partial(rows,32)[1:],(32,0,False))
        self.assertEqual(partial(rows,4,enabled=False)[1:],(128,0,False))

    def test_randomized_membership_3000_rosters(self):
        rng=random.Random(20261205)
        for _ in range(3000):
            n=rng.randrange(0,420)
            rows=[]
            for i in range(n):
                actor=rng.randrange(1,max(2,n//2)) if rng.random()<.3 else i
                # Stable ID is part of both original production rank keys.
                rank=(rng.randrange(2),rng.randrange(2),rng.randrange(4),
                      rng.randrange(40),actor)
                rows.append((actor,rank,rng.randrange(8)==0))
            rng.shuffle(rows)
            want=rng.randrange(0,max(1,n//3+1))
            aa_want=2 if want>=4 else int(want>=2)
            for quota,aa in [(want,aa_want),(4,None)]:
                a,k,tail,_=partial(rows,quota,aa)
                self.assertEqual(a,full(rows,quota,aa))
                self.assertLessEqual(k+tail,n)

    def test_20000_candidates_small_quota_reference(self):
        rng=random.Random(919)
        rows=[(i,(rng.randrange(2),rng.randrange(2),rng.randrange(100000),i),i%601==0)
              for i in range(20000)]
        for quota,aa in [(7,2),(4,None)]:
            a,k,tail,fallback=partial(rows,quota,aa)
            self.assertEqual(a,full(rows,quota,aa))
            self.assertEqual((k,tail,fallback),(quota,0,False))


class ProtocolTests(unittest.TestCase):
    def test_valid_receipt_and_zero_regroup(self):
        self.assertEqual(probe.squad_selection_receipt(audit(),"on",1200)["sorted_rows"],320)
        self.assertEqual(probe.squad_selection_receipt(audit("off"),"off",1200)["sorted_rows"],1800)
        self.assertIsNone(probe.squad_selection_receipt("",None,1200))
        empty={k:0 for k in probe.SQUAD_FIELDS}
        self.assertEqual(probe.squad_selection_receipt(
            audit(**empty,membership_digest="cbf29ce484222325"),"on",1200)["regroups"],0)

    def test_invalid_mode_windows_counts_and_digest(self):
        for text,mode in [("","on"),(audit(),"off"),(audit(),None),
                          (audit()+audit(),"on"),(audit()+probe.SQUAD_MARKER+"bad","on"),
                          (audit(tick=601),"on"),(audit(tick=1800),"on"),
                          (audit()+audit(tick=1200,rank_evals=1),"on"),
                          (audit()+audit(tick=1200,membership_digest="aaaaaaaaaaaaaaaa"),"on")]:
            with self.assertRaises(ValueError): probe.squad_selection_receipt(text,mode,1200)
        for edits in [dict(partial_lists=5),dict(defend_lists=4),dict(tail_fallbacks=5),
                      dict(prefix_sorted=1801),dict(membership_digest="bad")]:
            with self.assertRaises(ValueError):
                probe.squad_selection_receipt(audit(**edits),"on",1200)
        with self.assertRaises(ValueError):
            probe.squad_selection_receipt(audit("off",prefix_sorted=1700),"off",1200)

    def test_pair_membership_and_native_hash_checks(self):
        rows=[trial("on"),trial("off")]
        result=probe.squad_selection_ab_results(rows)[0]
        self.assertTrue(result["valid"])
        self.assertTrue(result["same_membership_digest"])
        self.assertTrue(result["admitted_command_digest_equal"])
        self.assertTrue(result["sampled_native_state_hash_equal"])
        self.assertTrue(result["path_exercised_observed"])
        self.assertAlmostEqual(result["sorted_row_reduction"],1-320/1800)
        self.assertAlmostEqual(result["rank_evaluation_reduction"],1-3000/13000)
        for key in ["command_hash","state_hash"]:
            rows=[trial("on"),trial("off")]
            rows[1]["determinism_receipt"][1][key]="aaaaaaaaaaaaaaaa"
            result=probe.squad_selection_ab_results(rows)[0]
            self.assertFalse(result["valid"])
            self.assertEqual(result["first_command_difference_frame" if key=="command_hash"
                                    else "first_state_difference_frame"],600)

    def test_rejects_member_digest_counts_context_or_missing_arm(self):
        for key,value in [("membership_digest","aaaaaaaaaaaaaaaa"),
                          ("digest_checkpoints",[[600,"aaaaaaaaaaaaaaaa"]]),
                          ("member_rows",999),("candidate_rows",1801)]:
            rows=[trial("on"),trial("off")]
            rows[1]["squad_selection_receipt"][key]=value
            self.assertFalse(probe.squad_selection_ab_results(rows)[0]["valid"])
        rows=[trial("on"),trial("off")]
        rows[1]["policy_environment"]["AUTOPLAY_UCA"]="0"
        self.assertFalse(probe.squad_selection_ab_results(rows)[0]["valid"])
        self.assertFalse(probe.squad_selection_ab_results(rows[:1])[0]["valid"])

    def test_unexercised_throughput_is_not_equivalence(self):
        rows=[trial("on",run_mode="throughput"),trial("off",run_mode="throughput")]
        rows[0]["squad_selection_receipt"]=probe.squad_selection_receipt(
            audit(partial_lists=0,full_lists=5,prefix_sorted=1800),"on",1200)
        result=probe.squad_selection_ab_results(rows)[0]
        self.assertTrue(result["valid"])
        self.assertFalse(result["path_exercised_observed"])
        self.assertIsNone(result["admitted_command_digest_equal"])

    def test_native_subprocess_and_inspect(self):
        with TemporaryDirectory() as tmp:
            root=Path(tmp)
            (root/"logs").mkdir()
            calls=[]
            def launch(command,**kwargs):
                calls.extend(command)
                kwargs["stdout"].write((native()+audit()+transcript()).encode())
                return type("Finished",(),{"returncode":0})()
            with patch.object(probe.subprocess,"run",side_effect=launch):
                row=probe.run_one(root/"match",root,root,CASE,CONFIG,"Vera","R5f",
                    "equivalence",True,"candidate",{FLAG:"1","AUTOPLAY_U13_PROFILE":"0"})
            self.assertEqual(row["status"],"pass")
            self.assertEqual(row["squad_selection"],"on")
            self.assertIn("--determinism-receipt",calls)
            self.assertIsNone(row["process_tick_per_second"])
            self.assertEqual(probe.inspect(native(),CASE,CONFIG,"Vera","R5f","throughput",0,False,
                                           squad_selection="on")["status"],"fail")

    def test_cli_single_factor_pairing(self):
        with TemporaryDirectory() as tmp:
            root=Path(tmp); binary=root/"match"; binary.write_bytes(b"mock")
            output=root/"out"; calls=[]
            def run_one(binary,ra2,out,case,config,profile,batch,mode,cache_on,label,env,
                        shot,perimeter,spatial,route_memo):
                arm="on" if env[FLAG]=="1" else "off"
                calls.append((profile,arm))
                self.assertEqual(env["AUTOPLAY_U13_PROFILE"],"0")
                self.assertEqual(env["AUTOPLAY_HONEST"],"1")
                r=trial(arm,profile,mode)
                r.update(case=case,label=label,policy_environment={k:v for k,v in env.items() if k.startswith("AUTOPLAY_")})
                return r
            args=["--manifest",str(write_profile_manifest(root)),"--binary",str(binary),"--ra2-dir",str(root),"--out",str(output),"--seed","20866",
                  "--ticks","1200","--mode","equivalence","--squad-selection","ab"]
            with patch.object(probe,"source_receipt",return_value={"source_head":"fixture"}), patch.object(bench,"input_fingerprint",return_value={}), patch.object(probe,"run_one",side_effect=run_one):
                self.assertEqual(probe.main(args),0)
            self.assertEqual(set(calls),{(p,m) for p in ("Original","Vera") for m in ("on","off")})
            self.assertEqual(len(calls),4)
            result=json.loads((output/"summary.json").read_text())
            self.assertTrue(all(r["valid"] for r in result["squad_selection_ab"]))
            with self.assertRaises(SystemExit): probe.main(args+["--task-target-index","ab"])


if __name__=="__main__":
    unittest.main()
