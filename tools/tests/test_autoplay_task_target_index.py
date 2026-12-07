"""P2 reservation projection reference model and receipt protocol tests.

Python tests exercise the model and parser, not the native Rust ledger.
"""
from collections import Counter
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

FLAG = "AUTOPLAY_P2_TASK_TARGET_INDEX"


class Projection:
    def __init__(self, limit=65536, minimum=32, enabled=True):
        self.jobs = {}
        self.proposed = {}
        self.counts = {} if enabled else None
        self.limit, self.minimum, self.enabled = limit, minimum, enabled
        self.drops = self.rearms = 0

    @staticmethod
    def key(job):
        return None if job is None or job[1] is None else job[:2]

    def put(self, actor, job):
        old = self.key(self.jobs.get(actor))
        new = self.key(job)
        if job is None:
            self.jobs.pop(actor, None)
        else:
            self.jobs[actor] = job
        if self.counts is not None and len(self.jobs)>self.limit:
            self.counts = None
            self.drops += 1
        if self.counts is not None and old!=new:
            if old is not None:
                self.counts[old]-=1
                if not self.counts[old]:
                    del self.counts[old]
            if new is not None:
                self.counts[new]=self.counts.get(new,0)+1
        if self.enabled and self.counts is None and not self.jobs:
            self.counts={}
            self.rearms+=1

    def settle(self, actor, token, accepted):
        if actor not in self.proposed or self.proposed[actor][0]!=token:
            return False
        _,old=self.proposed.pop(actor)
        if not accepted:
            self.put(actor,old)
        return True

    def request(self,actor,token,job):
        if actor in self.proposed and self.proposed[actor][0]!=token:
            self.settle(actor,self.proposed[actor][0],False)
        self.proposed.setdefault(actor,(token,self.jobs.get(actor)))
        self.put(actor,job)

    def release(self,actor):
        self.proposed.pop(actor,None)
        self.put(actor,None)

    def pending(self,key):
        if self.counts is not None and len(self.jobs)>=self.minimum:
            return self.counts.get(key,0),0,1
        return sum(self.key(j)==key for j in self.jobs.values()),len(self.jobs),0

    def reserved(self,key,except_actor):
        if self.counts is not None and len(self.jobs)>=self.minimum:
            count=self.counts.get(key,0)
            return count>1 or (count==1 and self.key(self.jobs.get(except_actor))!=key)
        return any(a!=except_actor and self.key(j)==key for a,j in self.jobs.items())


def audit(mode="on",tick=600,**changes):
    counts=dict(pending_queries=30,reserved_queries=20,indexed=40,scanned=10,
                scan_rows=120,index_reads=40,actor_reads=5,pending_sum=42,reserved_true=11,
                adds=100,removes=10,cap_drops=0,cap_rearms=0,live_jobs=90,live_keys=40,
                projection="true")
    if mode=="off":
        counts.update(indexed=0,scanned=50,scan_rows=3000,index_reads=0,actor_reads=0,
                      adds=0,removes=0,live_keys=0,projection="false")
    counts.update(changes)
    return (f"[INFO] {probe.TASK_INDEX_MARKER}tick={tick} enabled={'true' if mode=='on' else 'false'} "
            +" ".join(f"{k}={counts[k]}" for k in (*probe.TASK_INDEX_FIELDS,"live_jobs","live_keys","projection"))
            +"\n")


def trial(mode,profile="Vera",run_mode="equivalence"):
    return dict(seed=CASE["seed"],requested_profile=profile,label=mode,task_target_index=mode,
                task_index_receipt=probe.task_index_receipt(audit(mode),mode,1200),
                determinism_receipt=probe.determinism_receipt(transcript(),True,1200) if run_mode=="equivalence" else None,
                policy_environment={FLAG:"1" if mode=="on" else "0","AUTOPLAY_UCA":"1"},
                status="pass",rules_hash="0123456789abcdef",game_speed=1,
                cache_on=True,batch="R5f",mode=run_mode,case=CASE,command=["match"],
                houses=[{"profile":profile}],outcome="timeout",tick=1200,
                census=[[0,10000,50000,0,1,1,0,0,0],[600,4000,20000,100,12,40,2,0,0]],
                process_tick_per_second=None if run_mode=="equivalence" else 70)


class ModelTests(unittest.TestCase):
    def test_exclusion_replacement_phase_and_rollback(self):
        p=Projection(minimum=0)
        p.put(1,("Engineer",20,0))
        self.assertFalse(p.reserved(("Engineer",20),1))
        self.assertTrue(p.reserved(("Engineer",20),2))
        p.put(2,("Engineer",20,0))
        self.assertTrue(p.reserved(("Engineer",20),1))
        p.put(2,("Engineer",20,1))
        self.assertEqual(p.pending(("Engineer",20))[0],2)
        p.request(1,7,("Spy",21,0))
        self.assertEqual(p.pending(("Engineer",20))[0],1)
        self.assertFalse(p.settle(1,8,False))
        self.assertTrue(p.settle(1,7,False))
        self.assertEqual(p.pending(("Engineer",20))[0],2)
        p.request(1,8,("Spy",21,0))
        p.release(1)
        self.assertFalse(p.settle(1,8,False))
        self.assertEqual(p.pending(("Spy",21))[0],0)

    def test_cap_drain_and_small_fallback(self):
        p=Projection(limit=4,minimum=2)
        p.put(0,("Engineer",0,0))
        self.assertEqual(p.pending(("Engineer",0)),(1,1,0))
        for i in range(1,5):
            p.put(i,("Engineer",i,0))
        self.assertIsNone(p.counts)
        p.release(0)
        self.assertIsNone(p.counts)
        self.assertEqual(p.pending(("Engineer",2)),(1,4,0))
        for i in range(1,5):
            p.release(i)
        self.assertEqual(p.counts,{})
        self.assertEqual((p.drops,p.rearms),(1,1))

    def test_6000_random_mutations_against_independent_scan(self):
        rng=random.Random(20261205)
        p=Projection()
        jobs={}
        proposals={}
        kinds=["Engineer","Spy","Bridge","Counter","Crate","Bunker","Garrison"]
        for step in range(6000):
            actor=rng.randrange(160)
            kind=rng.choice(kinds)
            target=rng.choice([None,*range(24)])
            job=(kind,target,rng.randrange(4))
            action=rng.randrange(6)
            if action==0:
                p.put(actor,job)
                jobs[actor]=job
            elif action==1:
                token=step
                if actor in proposals:
                    _,old=proposals.pop(actor)
                    if old is None: jobs.pop(actor,None)
                    else: jobs[actor]=old
                proposals[actor]=(token,jobs.get(actor))
                p.request(actor,token,job)
                jobs[actor]=job
            elif action==2:
                token=proposals.get(actor,(-1,None))[0]
                accepted=bool(rng.randrange(2))
                p.settle(actor,token,accepted)
                if actor in proposals:
                    _,old=proposals.pop(actor)
                    if not accepted:
                        if old is None: jobs.pop(actor,None)
                        else: jobs[actor]=old
            elif action==3:
                p.release(actor)
                jobs.pop(actor,None)
                proposals.pop(actor,None)
            elif action==4 and actor in jobs:
                k,t,_=jobs[actor]
                jobs[actor]=(k,t,step)
                p.put(actor,jobs[actor])
            else:
                self.assertFalse(p.settle(actor,-2,False))
            self.assertEqual(p.jobs,jobs)
            expected=Counter((k,t) for k,t,_ in jobs.values() if t is not None)
            self.assertEqual(p.counts,dict(expected))
            for _ in range(3):
                key=(rng.choice(kinds),rng.randrange(24))
                except_actor=rng.randrange(160)
                self.assertEqual(p.pending(key)[0],expected[key])
                self.assertEqual(p.reserved(key,except_actor),
                    any(a!=except_actor and j[:2]==key for a,j in jobs.items()))

    def test_distributed_20000_jobs_workload(self):
        p=Projection()
        for actor in range(20000):
            p.put(actor,("Engineer",actor%4000,0))
        scan_rows=index_reads=0
        for target in range(1000):
            count,rows,reads=p.pending(("Engineer",target))
            self.assertEqual(count,5)
            scan_rows+=rows
            index_reads+=reads
        self.assertEqual((scan_rows,index_reads),(0,1000))
        self.assertEqual(len(p.counts),4000)


class ProtocolTests(unittest.TestCase):
    def test_receipt_valid_and_unset(self):
        self.assertEqual(probe.task_index_receipt(audit(),"on",1200)["indexed"],40)
        self.assertEqual(probe.task_index_receipt(audit("off"),"off",1200)["scan_rows"],3000)
        self.assertIsNone(probe.task_index_receipt("",None,1200))
        dropped=audit(cap_drops=1,live_keys=0,projection="false")
        self.assertFalse(probe.task_index_receipt(dropped,"on",1200)["projection"])

    def test_rejects_missing_duplicate_wrong_mode_and_counters(self):
        for text,mode in [("","on"),(audit(),"off"),(audit(),None),
                          (audit()+audit(),"on"),(audit()+probe.TASK_INDEX_MARKER+"bad","on"),
                          (audit(tick=601),"on"),(audit(tick=1800),"on"),
                          (audit()+audit(tick=1200,scan_rows=1),"on")]:
            with self.assertRaises(ValueError):
                probe.task_index_receipt(text,mode,1200)
        for edits in [dict(indexed=41),dict(index_reads=39),dict(actor_reads=21),
                      dict(reserved_true=21),dict(live_keys=91),dict(cap_rearms=1),
                      dict(cap_drops=1),dict(live_jobs=65537),dict(projection="false")]:
            with self.assertRaises(ValueError):
                probe.task_index_receipt(audit(**edits),"on",1200)
        with self.assertRaises(ValueError):
            probe.task_index_receipt(audit("off",adds=1),"off",1200)

    def test_equivalence_pair_and_reductions(self):
        rows=[trial("on"),trial("off")]
        result=probe.task_index_ab_results(rows)[0]
        self.assertTrue(result["valid"])
        self.assertTrue(result["path_exercised_observed"])
        self.assertTrue(result["admitted_command_digest_equal"])
        self.assertTrue(result["sampled_native_state_hash_equal"])
        self.assertAlmostEqual(result["scan_row_reduction"],.96)

    def test_rejects_digest_counts_context_or_missing_arm(self):
        for key in ["command_hash","state_hash"]:
            rows=[trial("on"),trial("off")]
            rows[1]["determinism_receipt"][1][key]="aaaaaaaaaaaaaaaa"
            result=probe.task_index_ab_results(rows)[0]
            self.assertFalse(result["valid"])
            self.assertEqual(result["first_command_difference_frame" if key=="command_hash"
                                    else "first_state_difference_frame"],600)
        for key in ["pending_queries","reserved_true","pending_sum","live_jobs"]:
            rows=[trial("on"),trial("off")]
            rows[1]["task_index_receipt"][key]+=1
            self.assertFalse(probe.task_index_ab_results(rows)[0]["valid"])
        rows=[trial("on"),trial("off")]
        rows[1]["policy_environment"]["AUTOPLAY_UCA"]="0"
        self.assertFalse(probe.task_index_ab_results(rows)[0]["valid"])
        self.assertFalse(probe.task_index_ab_results(rows[:1])[0]["valid"])

    def test_no_indexed_query_is_not_exercised(self):
        rows=[trial("on",run_mode="throughput"),trial("off",run_mode="throughput")]
        rows[0]["task_index_receipt"]=probe.task_index_receipt(
            audit(indexed=0,scanned=50,index_reads=0,actor_reads=0,scan_rows=3000),"on",1200)
        result=probe.task_index_ab_results(rows)[0]
        self.assertTrue(result["valid"])
        self.assertFalse(result["path_exercised_observed"])
        self.assertIsNone(result["admitted_command_digest_equal"])

    def test_native_subprocess_and_inspect_wiring(self):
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
            self.assertEqual(row["task_target_index"],"on")
            self.assertIn("--determinism-receipt",calls)
            self.assertIsNone(row["process_tick_per_second"])
            self.assertEqual(probe.inspect(native(),CASE,CONFIG,"Vera","R5f","throughput",0,False,
                                           task_target_index="on")["status"],"fail")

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
                  "--ticks","1200","--mode","equivalence","--task-target-index","ab"]
            with patch.object(probe,"source_receipt",return_value={"source_head":"fixture"}), patch.object(bench,"input_fingerprint",return_value={}), patch.object(probe,"run_one",side_effect=run_one):
                self.assertEqual(probe.main(args),0)
            self.assertEqual(set(calls),{(p,m) for p in ("Original","Vera") for m in ("on","off")})
            self.assertEqual(len(calls),4)
            result=json.loads((output/"summary.json").read_text())
            self.assertTrue(all(r["valid"] for r in result["task_index_ab"]))
            with self.assertRaises(SystemExit): probe.main(args+["--known-enemy-range","ab"])


if __name__=="__main__":
    unittest.main()
