"""Reference spatial geometry and same-binary acceptance protocol tests.

These exercise Python models and parsers; the native Rust projection has
separate registered tests and still requires a real Rust build.
"""
from bisect import bisect_left, bisect_right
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

FLAG = "AUTOPLAY_P2_KNOWN_ENEMY_RANGE"


def scan(rows, cell, reach):
    return [i for i,(_,x,y) in enumerate(rows)
            if (x-cell[0])**2+(y-cell[1])**2 <= reach]


class Projection:
    def __init__(self, rows):
        self.replace(rows)

    def replace(self, rows):
        self.rows = list(rows)
        self.index = None
        self.builds = 0

    def query(self, cell, radius, reach, enabled=True):
        extent = min(abs(radius),65535)
        x0,x1 = max(0,cell[0]-extent)//16,min(65535,cell[0]+extent)//16
        y0,y1 = max(0,cell[1]-extent)//16,min(65535,cell[1]+extent)//16
        ids = None
        if enabled and 128 <= len(self.rows) <= 65536 and x1-x0+1 <= 32:
            if self.index is None:
                self.index = sorted((x//16,y//16,i) for i,(_,x,y) in enumerate(self.rows))
                self.builds += 1
            ranges = [(bisect_left(self.index,(x,y0,-1)),
                       bisect_right(self.index,(x,y1,len(self.rows))))
                      for x in range(x0,x1+1)]
            if sum(b-a for a,b in ranges) <= len(self.rows)//2:
                ids = sorted(self.index[j][2] for a,b in ranges for j in range(a,b))
        path = "indexed" if ids is not None else "scan"
        ids = list(range(len(self.rows))) if ids is None else ids
        matched = [i for i in ids if
                   (self.rows[i][1]-cell[0])**2+(self.rows[i][2]-cell[1])**2 <= reach]
        return matched,len(ids),path


def audit(mode="on",tick=600,**changes):
    counts = dict(queries=20,indexed=12,scanned=8,dense_fallback=2,
                  builds=4,built_rows=2048,candidate_checks=2000,matches=12)
    if mode=="off":
        counts.update(indexed=0,scanned=20,dense_fallback=0,builds=0,
                      built_rows=0,candidate_checks=8000)
    counts.update(changes)
    return (f"[INFO] {probe.KNOWN_RANGE_MARKER}tick={tick} enabled={'true' if mode=='on' else 'false'} "
            + " ".join(f"{k}={counts[k]}" for k in probe.KNOWN_RANGE_FIELDS) + "\n")


def trial(mode,profile="Vera",run_mode="equivalence"):
    receipt = probe.known_range_receipt(audit(mode),mode,1200)
    state = probe.determinism_receipt(transcript(),True,1200) if run_mode=="equivalence" else None
    return dict(seed=CASE["seed"],requested_profile=profile,label=mode,
                known_enemy_range=mode,known_range_receipt=receipt,determinism_receipt=state,
                policy_environment={FLAG:"1" if mode=="on" else "0","AUTOPLAY_UCA":"1"},
                status="pass",rules_hash="0123456789abcdef",game_speed=1,
                cache_on=True,batch="R5f",mode=run_mode,case=CASE,
                command=["match"],houses=[{"profile":profile}],
                outcome="timeout",tick=1200,
                census=[[0,10000,50000,0,1,1,0,0,0],[600,4000,20000,100,12,40,2,0,0]],
                process_tick_per_second=None if run_mode=="equivalence" else 70)


class GeometryTests(unittest.TestCase):
    def test_order_duplicates_boundaries_and_lazy_replacement(self):
        rows=[(i,400+(i%32)*16,400+(i//32)*16) for i in range(512)]
        rows.insert(3,(999,14,16))
        rows.insert(100,(999,14,16))
        rows.insert(200,(3,16,14))
        rows.append((5000,19,19))
        model=Projection(rows)
        self.assertEqual(model.query((16,16),4,16),([3,100,200],4,"indexed"))
        self.assertEqual(model.query((16,16),-4,16),([3,100,200],4,"indexed"))
        self.assertEqual(model.builds,1)
        rows[3]=(999,600,600)
        model.replace(rows)
        self.assertEqual(model.query((16,16),4,16)[0],[100,200])
        self.assertEqual(model.builds,1)
        model.replace([])
        self.assertEqual(model.query((16,16),4,16),([],0,"scan"))
        self.assertEqual(model.builds,0)

    def test_dense_small_wide_and_memory_bound(self):
        model=Projection([(i,1,1) for i in range(256)])
        self.assertEqual(model.query((0,0),16,256)[1:],(256,"scan"))
        self.assertEqual(model.builds,1)
        model=Projection([(i,1,1) for i in range(127)])
        self.assertEqual(model.query((0,0),16,256)[1:],(127,"scan"))
        self.assertEqual(model.builds,0)
        model=Projection([(i,1,1) for i in range(128)])
        self.assertEqual(model.query((0,0),65535,65535**2)[1:],(128,"scan"))
        self.assertEqual(model.builds,0)
        model=Projection([(i,1,1) for i in range(65537)])
        self.assertEqual(model.query((0,0),16,256)[1:],(65537,"scan"))
        self.assertEqual(model.builds,0)

    def test_extreme_coordinates_and_distinct_reach_contracts(self):
        model=Projection([(1,65535,65535),(2,0,0)])
        self.assertEqual(model.query((0,0),4,16)[0],[1])
        self.assertEqual(model.query((0,0),-2**31,2**31-1)[0],[1])
        self.assertEqual(model.query((0,0),-2**31,2**62)[0],[0,1])

    def test_randomized_order_and_exact_geometry(self):
        rng=random.Random(20261205)
        for _ in range(1200):
            n=rng.randrange(0,512)
            cell=(rng.randrange(65536),rng.randrange(65536))
            radius=rng.choice([0,1,4,12,16,24,64,256,1024,65535,-4,-2**31])
            rows=[(rng.randrange(20),rng.randrange(65536),rng.randrange(65536)) for _ in range(n)]
            # Include near matches, duplicates, and coordinates near the edges.
            rows += [(i,max(0,min(65535,cell[0]+rng.randrange(-20,21))),
                         max(0,min(65535,cell[1]+rng.randrange(-20,21)))) for i in range(8)]
            rng.shuffle(rows)
            reach=radius**2
            if rng.randrange(2): reach=min(reach,2**31-1)
            model=Projection(rows)
            expected=scan(rows,cell,reach)
            actual,checks,_=model.query(cell,radius,reach)
            self.assertEqual(actual,expected)
            self.assertLessEqual(checks,len(rows))
            self.assertEqual(model.query(cell,radius,reach,False)[0],expected)

    def test_distributed_20000_row_synthetic_workload(self):
        rows=[(i,(i%200)*16+8,(i//200)*16+8) for i in range(20000)]
        model=Projection(rows)
        total=0
        for i in range(100):
            cell=((i%20)*16+8,(i//20)*16+8)
            actual,checks,path=model.query(cell,12,144)
            self.assertEqual(actual,scan(rows,cell,144))
            self.assertEqual(path,"indexed")
            total+=checks
        self.assertEqual(model.builds,1)
        self.assertLess(total,1000)


class ProtocolTests(unittest.TestCase):
    def test_receipt_accepts_actual_modes_and_totals(self):
        self.assertEqual(probe.known_range_receipt(audit(),"on",1200)["built_rows"],2048)
        self.assertEqual(probe.known_range_receipt(audit("off"),"off",1200)["indexed"],0)
        self.assertIsNone(probe.known_range_receipt("",None,1200))

    def test_receipt_rejects_missing_malformed_wrong_mode_and_duplicates(self):
        for text,mode in [("","on"),(audit(),"off"),(audit(),None),
                          (audit()+audit(),"on"),
                          (audit()+probe.KNOWN_RANGE_MARKER+"bad","on")]:
            with self.assertRaises(ValueError): probe.known_range_receipt(text,mode,1200)

    def test_receipt_rejects_incoherent_counters_and_windows(self):
        for updates in [dict(queries=21),dict(dense_fallback=9),dict(builds=15),
                        dict(built_rows=511),dict(built_rows=262145),dict(matches=2001)]:
            with self.assertRaises(ValueError):
                probe.known_range_receipt(audit(**updates),"on",1200)
        for text,mode in [(audit("off",builds=1,built_rows=128,dense_fallback=1),"off"),
                          (audit(tick=601),"on"),(audit(tick=1800),"on"),
                          (audit()+audit(tick=1200,candidate_checks=1999),"on")]:
            with self.assertRaises(ValueError): probe.known_range_receipt(text,mode,1200)

    def test_pair_equivalence_and_candidate_count_reduction(self):
        p=probe.known_range_ab_results([trial("on"),trial("off")])[0]
        self.assertTrue(p["valid"])
        self.assertTrue(p["path_exercised_observed"])
        self.assertTrue(p["admitted_command_digest_equal"])
        self.assertTrue(p["sampled_native_state_hash_equal"])
        self.assertEqual(p["candidate_check_reduction"],.75)

    def test_pair_rejects_digest_context_mode_and_count_mismatches(self):
        changes=[("command_hash","first_command_difference_frame"),("state_hash","first_state_difference_frame")]
        for field,first in changes:
            rows=[trial("on"),trial("off")]
            rows[1]["determinism_receipt"][1][field]="aaaaaaaaaaaaaaaa"
            p=probe.known_range_ab_results(rows)[0]
            self.assertFalse(p["valid"])
            self.assertEqual(p[first],600)
        for key,value in [("queries",21),("matches",13),("candidate_checks",1)]:
            rows=[trial("on"),trial("off")]
            rows[1]["known_range_receipt"][key]=value
            self.assertFalse(probe.known_range_ab_results(rows)[0]["valid"])
        rows=[trial("on"),trial("off")]
        rows[1]["policy_environment"]["AUTOPLAY_UCA"]="0"
        self.assertFalse(probe.known_range_ab_results(rows)[0]["valid"])
        rows=[trial("on"),trial("off")]
        rows[1]["known_range_receipt"]=None
        self.assertFalse(probe.known_range_ab_results(rows)[0]["valid"])
        self.assertFalse(probe.known_range_ab_results([trial("on")])[0]["valid"])

    def test_throughput_not_equivalence_and_unexercised_mode(self):
        rows=[trial("on",run_mode="throughput"),trial("off",run_mode="throughput")]
        rows[0]["known_range_receipt"]=probe.known_range_receipt(
            audit(indexed=0,scanned=20,dense_fallback=0,builds=0,built_rows=0,candidate_checks=8000),
            "on",1200)
        p=probe.known_range_ab_results(rows)[0]
        self.assertTrue(p["valid"])
        self.assertFalse(p["path_exercised_observed"])
        self.assertIsNone(p["admitted_command_digest_equal"])

    def test_inspect_and_native_subprocess_wiring(self):
        with TemporaryDirectory() as tmp:
            root=Path(tmp)
            (root/"logs").mkdir()
            command_log=[]
            def launch(command,**kwargs):
                command_log.extend(command)
                kwargs["stdout"].write((native()+audit()+transcript()).encode("utf-8"))
                return type("Finished",(),{"returncode":0})()
            env={FLAG:"1","AUTOPLAY_U13_PROFILE":"0"}
            with patch.object(probe.subprocess,"run",side_effect=launch):
                row=probe.run_one(root/"match",root,root,CASE,CONFIG,"Vera","R5f",
                                  "equivalence",True,"candidate",env)
            self.assertEqual(row["status"],"pass")
            self.assertEqual(row["known_enemy_range"],"on")
            self.assertIn("--determinism-receipt",command_log)
            self.assertIsNone(row["process_tick_per_second"])
            self.assertEqual(probe.inspect(native()+audit(),CASE,CONFIG,"Vera","R5f","equivalence",0,False,
                                           known_enemy_range="on")["status"],"fail")

    def test_cli_isolates_factor_and_records_all_pairs(self):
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
            args=["--manifest",str(write_profile_manifest(root)),"--binary",str(binary),"--ra2-dir",str(root),"--out",str(output),
                  "--seed","20866","--ticks","1200","--mode","equivalence","--known-enemy-range","ab"]
            with patch.object(probe,"source_receipt",return_value={"source_head":"fixture"}), patch.object(bench,"input_fingerprint",return_value={}), patch.object(probe,"run_one",side_effect=run_one):
                self.assertEqual(probe.main(args),0)
            self.assertEqual(set(calls),{(p,m) for p in ("Original","Vera") for m in ("on","off")})
            self.assertEqual(len(calls),4)
            result=json.loads((output/"summary.json").read_text())
            self.assertEqual(len(result["known_range_ab"]),2)
            self.assertTrue(all(r["admitted_command_digest_equal"] for r in result["known_range_ab"]))
            with self.assertRaises(SystemExit): probe.main(args+["--resume-index","ab"])


if __name__=="__main__":
    unittest.main()
