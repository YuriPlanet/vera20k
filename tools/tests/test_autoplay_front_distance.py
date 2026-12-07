"""Front distance reference geometry and native receipt protocol.

The Python tree partitions with sorted medians, not Rust's select_nth.
These checks establish the geometric contract, not native implementation
correctness or performance.
"""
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

FLAG="AUTOPLAY_P2_FRONT_DISTANCE"


def distance(a,b):
    return max(abs(a[0]-b[0]),abs(a[1]-b[1]))


def scan(cells,at):
    return min((distance(cell,at) for cell in cells),default=2**31-1)


def use_index(enabled,n,m):
    return enabled and 128<=n<=65536 and m>=32


class Node:
    def __init__(self,cells,work):
        work["nodes"]+=1
        work["build_row_visits"]+=len(cells)
        self.lo=(min(p[0] for p in cells),min(p[1] for p in cells))
        self.hi=(max(p[0] for p in cells),max(p[1] for p in cells))
        self.children=None
        self.cells=None
        if len(cells)>16:
            axis=int(self.hi[1]-self.lo[1]>self.hi[0]-self.lo[0])
            ordered=sorted(cells,key=lambda p:(p[axis],p[1-axis]))
            mid=len(ordered)//2
            self.children=(Node(ordered[:mid],work),Node(ordered[mid:],work))
        else:
            self.cells=cells

    def bound(self,at,work):
        work["bounds"]+=1
        return max(self.lo[0]-at[0],at[0]-self.hi[0],
                   self.lo[1]-at[1],at[1]-self.hi[1],0)

    def visit(self,lower,at,best,work):
        if lower>=best:
            return best
        if self.children:
            a,b=self.children
            da,db=a.bound(at,work),b.bound(at,work)
            if da>db:
                a,b,da,db=b,a,db,da
            best=a.visit(da,at,best,work)
            return b.visit(db,at,best,work)
        for cell in self.cells:
            work["distance_checks"]+=1
            best=min(best,distance(cell,at))
            if best==lower:
                break
        return best


class Projection:
    def __init__(self,cells):
        self.work=dict(nodes=0,build_row_visits=0,bounds=0,distance_checks=0)
        self.root=Node(list(cells),self.work)

    def nearest(self,at):
        return self.root.visit(self.root.bound(at,self.work),at,2**31-1,self.work)


def synthetic_workload():
    cells=[((i%200)*16,(i//200)*16) for i in range(20000)]
    targets=[(((i*73)%200)*16+3,((i*47)%100)*16+5) for i in range(512)]
    tree=Projection(cells)
    expected=[scan(cells,at) for at in targets]
    actual=[tree.nearest(at) for at in targets]
    assert actual==expected
    return dict(pool=len(cells),targets=len(targets),
                full_scan_checks=len(cells)*len(targets),**tree.work)


def audit(mode="on",tick=600,**changes):
    counts=dict(plans=3,pool_rows=1200,option_rows=200,queries=200,tree_queries=160,
                scan_queries=40,builds=2,build_rows=1000,build_row_visits=7000,
                nodes=126,bounds=2000,distance_checks=16000,full_scan_checks=84000,
                assignments=1100,fronts=30,plan_digest="123456789abcdef0")
    if mode=="off":
        counts.update(tree_queries=0,scan_queries=200,builds=0,build_rows=0,
                      build_row_visits=0,nodes=0,bounds=0,distance_checks=84000)
    counts.update(changes)
    return (f"[INFO] {probe.FRONT_DISTANCE_MARKER}tick={tick} enabled={'true' if mode=='on' else 'false'} "
            +" ".join(f"{k}={counts[k]}" for k in (*probe.FRONT_DISTANCE_FIELDS,"plan_digest"))
            +"\n")


def trial(mode,profile="Vera",run_mode="equivalence"):
    return dict(seed=CASE["seed"],requested_profile=profile,label=mode,front_distance=mode,
                front_distance_receipt=probe.front_distance_receipt(audit(mode),mode,1200),
                determinism_receipt=probe.determinism_receipt(transcript(),True,1200)
                    if run_mode=="equivalence" else None,
                policy_environment={FLAG:"1" if mode=="on" else "0","AUTOPLAY_UCA":"1"},
                status="pass",rules_hash="0123456789abcdef",game_speed=1,
                cache_on=True,batch="R5f",mode=run_mode,case=CASE,command=["match"],
                houses=[{"profile":profile}],outcome="timeout",tick=1200,
                census=[[0,10000,50000,0,1,1,0,0,0],[600,4000,20000,100,12,40,2,0,0]],
                process_tick_per_second=None if run_mode=="equivalence" else 70)


class GeometryTests(unittest.TestCase):
    def test_extreme_coordinates_and_coincident_rows(self):
        for cells in [[(0,65535)],[(0,65535),(65535,0),(0,65535)],
                      [(400,600)]*257]:
            tree=Projection(cells)
            for at in [(0,0),(65535,65535),(65535,0),(0,65535),(500,800)]:
                before=tree.work["distance_checks"]
                self.assertEqual(tree.nearest(at),scan(cells,at))
                self.assertLessEqual(tree.work["distance_checks"]-before,len(cells))
        tree=Projection([(400,600)]*257)
        self.assertEqual(tree.nearest((500,800)),200)
        self.assertEqual(tree.work["distance_checks"],1)

    def test_randomized_exact_4800_queries(self):
        rng=random.Random(20261205)
        for i in range(120):
            n=rng.randrange(1,850)
            if i%4==0:
                cells=[(rng.randrange(65536),200) for _ in range(n)]
            elif i%4==1:
                cells=[(100,rng.randrange(65536)) for _ in range(n)]
            elif i%4==2:
                cells=[(rng.randrange(32),rng.randrange(32)) for _ in range(n)]
            else:
                cells=[(rng.randrange(65536),rng.randrange(65536)) for _ in range(n)]
            tree=Projection(cells)
            for j in range(40):
                at=rng.choice(cells) if j%4==0 else (rng.randrange(65536),rng.randrange(65536))
                before=tree.work["distance_checks"]
                self.assertEqual(tree.nearest(at),scan(cells,at))
                self.assertLessEqual(tree.work["distance_checks"]-before,n)

    def test_ordered_target_ranking_unchanged(self):
        cells=[((i%32)*16,(i//32)*16) for i in range(512)]
        tree=Projection(cells)
        options=[(i,((i%32)*16+3,(i%20)*16+3)) for i in reversed(range(160))]
        def key(e,near):
            i,at=e
            return (i%5!=0,i%7!=0,i%11!=0,near(at),i)
        self.assertEqual(sorted(options,key=lambda e:key(e,tree.nearest)),
                         sorted(options,key=lambda e:key(e,lambda at:scan(cells,at))))

    def test_thresholds_capacity_and_balanced_coincident_tree(self):
        for enabled,n,m,result in [(False,500,100,False),(True,127,32,False),
                                   (True,128,31,False),(True,128,32,True),
                                   (True,65536,32,True),(True,65537,32,False)]:
            self.assertEqual(use_index(enabled,n,m),result)
        tree=Projection([(1,1)]*65536)
        self.assertEqual(tree.work["nodes"],8191)
        self.assertEqual(tree.work["build_row_visits"],65536*13)
        self.assertEqual(tree.nearest((65535,65535)),65534)
        self.assertEqual(tree.work["distance_checks"],1)

    def test_fixed_large_workload(self):
        work=synthetic_workload()
        self.assertEqual(work["full_scan_checks"],10240000)
        self.assertLess(work["distance_checks"],work["full_scan_checks"]//100)
        self.assertGreater(work["bounds"],0)
        self.assertGreater(work["build_row_visits"],work["pool"])


class ProtocolTests(unittest.TestCase):
    def test_receipt_and_zero_plan(self):
        self.assertEqual(probe.front_distance_receipt(audit(),"on",1200)["tree_queries"],160)
        self.assertEqual(probe.front_distance_receipt(audit("off"),"off",1200)["distance_checks"],84000)
        self.assertIsNone(probe.front_distance_receipt("",None,1200))
        empty={k:0 for k in probe.FRONT_DISTANCE_FIELDS}
        self.assertEqual(probe.front_distance_receipt(
            audit(**empty,plan_digest="cbf29ce484222325"),"on",1200)["plans"],0)

    def test_invalid_mode_windows_counts_digest(self):
        for text,mode in [("","on"),(audit(),"off"),(audit(),None),
                          (audit()+audit(),"on"),(audit()+probe.FRONT_DISTANCE_MARKER+"bad","on"),
                          (audit(tick=601),"on"),(audit(tick=1800),"on"),
                          (audit()+audit(tick=1200,bounds=1),"on"),
                          (audit()+audit(tick=1200,plan_digest="aaaaaaaaaaaaaaaa"),"on")]:
            with self.assertRaises(ValueError):probe.front_distance_receipt(text,mode,1200)
        for edits in [dict(tree_queries=161),dict(option_rows=199),dict(builds=4),
                      dict(build_rows=255),dict(build_rows=131073),dict(build_row_visits=13001),
                      dict(nodes=16383),dict(bounds=159),dict(distance_checks=84001),
                      dict(plan_digest="bad")]:
            with self.assertRaises(ValueError):probe.front_distance_receipt(audit(**edits),"on",1200)
        with self.assertRaises(ValueError):probe.front_distance_receipt(audit("off",bounds=1),"off",1200)

    def test_pair_plan_command_and_state_digests(self):
        rows=[trial("on"),trial("off")]
        result=probe.front_distance_ab_results(rows)[0]
        self.assertTrue(result["valid"])
        self.assertTrue(result["same_plan_digest"])
        self.assertTrue(result["admitted_command_digest_equal"])
        self.assertTrue(result["sampled_native_state_hash_equal"])
        self.assertTrue(result["path_exercised_observed"])
        self.assertAlmostEqual(result["distance_check_reduction"],1-16000/84000)
        for key in ["command_hash","state_hash"]:
            rows=[trial("on"),trial("off")]
            rows[1]["determinism_receipt"][1][key]="aaaaaaaaaaaaaaaa"
            result=probe.front_distance_ab_results(rows)[0]
            self.assertFalse(result["valid"])
            self.assertEqual(result["first_command_difference_frame" if key=="command_hash"
                                    else "first_state_difference_frame"],600)

    def test_reject_plan_digest_counts_context_or_missing_arm(self):
        for key,value in [("plan_digest","aaaaaaaaaaaaaaaa"),
                          ("digest_checkpoints",[[600,"aaaaaaaaaaaaaaaa"]]),
                          ("assignments",1099),("full_scan_checks",84001)]:
            rows=[trial("on"),trial("off")]
            rows[1]["front_distance_receipt"][key]=value
            self.assertFalse(probe.front_distance_ab_results(rows)[0]["valid"])
        rows=[trial("on"),trial("off")]
        rows[1]["policy_environment"]["AUTOPLAY_UCA"]="0"
        self.assertFalse(probe.front_distance_ab_results(rows)[0]["valid"])
        self.assertFalse(probe.front_distance_ab_results(rows[:1])[0]["valid"])

    def test_unexercised_throughput_is_not_equivalence(self):
        rows=[trial("on",run_mode="throughput"),trial("off",run_mode="throughput")]
        rows[0]["front_distance_receipt"]=probe.front_distance_receipt(
            audit(tree_queries=0,scan_queries=200,builds=0,build_rows=0,build_row_visits=0,
                  nodes=0,bounds=0,distance_checks=84000),"on",1200)
        result=probe.front_distance_ab_results(rows)[0]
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
            self.assertEqual(row["front_distance"],"on")
            self.assertIn("--determinism-receipt",calls)
            self.assertIsNone(row["process_tick_per_second"])
            self.assertEqual(probe.inspect(native(),CASE,CONFIG,"Vera","R5f","throughput",0,False,
                                           front_distance="on")["status"],"fail")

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
                  "--ticks","1200","--mode","equivalence","--front-distance","ab"]
            with patch.object(probe,"source_receipt",return_value={"source_head":"fixture"}), patch.object(bench,"input_fingerprint",return_value={}), patch.object(probe,"run_one",side_effect=run_one):
                self.assertEqual(probe.main(args),0)
            self.assertEqual(set(calls),{(p,m) for p in ("Original","Vera") for m in ("on","off")})
            self.assertEqual(len(calls),4)
            result=json.loads((output/"summary.json").read_text())
            self.assertTrue(all(r["valid"] for r in result["front_distance_ab"]))
            with self.assertRaises(SystemExit): probe.main(args+["--squad-selection","ab"])


if __name__=="__main__":
    unittest.main()
