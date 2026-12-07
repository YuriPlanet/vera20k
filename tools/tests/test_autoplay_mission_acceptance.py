"""Synthetic receipt validation, not Rust execution or game acceptance."""
import json
import unittest
from pathlib import Path
from tempfile import TemporaryDirectory
from unittest.mock import patch

from tools.tests.autoplay_test_fixture import write_profile_manifest
from tools import autoplay_profile_probe as probe
from tools import autoplay_benchmark as bench

CASE = dict(seed=20866, map="Death.mmx", local="america", opponent="russia")
CONFIG = dict(bench.CONFIG, ticks=1200, progress=600)
INDEX = "AUTOPLAY_P1_RESUME_INDEX"
CONTINUITY = "AUTOPLAY_P1_MISSION_CONTINUITY"


def audit(index="on", continuity="off", tick=600, **changes):
    counts = dict.fromkeys(probe.RESUME_FIELDS, 0)
    counts.update(queries=10, empty=2, dense=5 if index=="on" else 8,
                  sparse=3 if index=="on" else 0, checks=100, candidates=8,
                  proposed=2)
    if continuity=="on":
        counts.update(continuity_wait=2, breach_wait=1)
    counts.update(changes)
    return (f"[INFO] {probe.RESUME_MARKER}tick={tick} index={index} continuity={continuity} "
            + " ".join(f"{k}={v}" for k,v in counts.items()) + "\n")


def checkpoint(frame, commands, command_hash="123456789abcdef0", state_hash="fedcba9876543210"):
    return (f"{probe.DETERMINISM_MARKER}frame={frame} commands={commands} "
            f"command_hash={command_hash} state_hash={state_hash}\n")


def transcript(endpoint=1200):
    text=checkpoint(0,0,"cbf29ce484222325")
    for frame in sorted(set(range(600,endpoint+1,600)) | {endpoint}):
        text+=checkpoint(frame,frame//3)
    return text


def trial(factor, mode, profile="Vera", run_mode="equivalence"):
    index = mode if factor=="resume_index" else "off"
    continuity = mode if factor=="mission_continuity" else "off"
    receipt=probe.resume_receipt(audit(index,continuity),index,continuity,1200)
    state=probe.determinism_receipt(transcript(),True,1200) if run_mode=="equivalence" else None
    return dict(seed=CASE["seed"], requested_profile=profile, label=mode,
                resume_index=index, mission_continuity=continuity,
                resume_receipt=receipt, determinism_receipt=state,
                policy_environment={INDEX:"1" if index=="on" else "0",
                                    CONTINUITY:"1" if continuity=="on" else "0",
                                    "AUTOPLAY_UCA":"1"},
                status="pass", rules_hash="0123456789abcdef", game_speed=1,
                cache_on=True, batch="R5f", mode=run_mode,
                shot_cache=None,perimeter_cache=None,spatial_range=None,route_memo=None,
                supply_credit=None, case=CASE, command=["match"],houses=[{"profile":profile}],
                outcome="timeout", tick=1200,
                census=[[0,10000,50000,0,1,1,0,0,0],[600,4000,20000,100,12,40,2,0,0]],
                process_tick_per_second=None if run_mode=="equivalence" else 70)


def native(profile="Vera"):
    return (f"autoplay-match: profile_rules rules_hash=0123456789abcdef vera_enabled=true game_speed=1\n"
            "autoplay-match: ai_profile house=Player human=true profile=Original difficulty=Normal tech=10 team_delay=2000 team_cap=30 extra_factory_credits=None war_factory_counts=None\n"
            f"autoplay-match: ai_profile house=Computer1 human=false profile={profile} difficulty=Hard tech=10 team_delay=900 team_cap=45 extra_factory_credits=Some(5000) war_factory_counts=Some(3)\n"
            f"autoplay-match: Player on Death.mmx, seed {CASE['seed']:#x}, 1200 ticks, 512 per frame\n"
            "0 10000 50000 0 1 1 0 0 0\n"
            "1200 4000 20000 100 20 40 2 0 0\n"
            "[INFO] auto play: ap020_revision tick=600 revision=AP-020 parent=AP-019 batch=R5f uca=true sbe=true barracks_first=false\n"
            "autoplay-match: timeout at tick 1200\n")


class MissionReceiptTests(unittest.TestCase):
    def test_counts_and_explicit_modes(self):
        a=probe.resume_receipt(audit()+"", "on","off",1200)
        self.assertEqual((a["queries"],a["sparse"],a["checks"]),(10,3,100))
        self.assertEqual(probe.resume_receipt(audit("unset","on"),None,"on",1200)["breach_wait"],1)
        self.assertIsNone(probe.resume_receipt("",None,None,1200))

    def test_missing_wrong_or_unexpected_audit(self):
        for text,i,c in [("","on","off"),(audit(),"off","off"),(audit(),None,None),
                         (audit()+"[INFO] "+probe.RESUME_MARKER+"bad","on","off"),
                         (audit()+audit(),"on","off")]:
            with self.assertRaises(ValueError): probe.resume_receipt(text,i,c,1200)

    def test_bad_counter_invariants(self):
        for change in [dict(queries=11),dict(candidates=101),dict(proposed=9),
                       dict(continuity_wait=1),dict(fallback=1)]:
            with self.assertRaises(ValueError): probe.resume_receipt(audit(**change),"on","off",1200)
        with self.assertRaises(ValueError):
            probe.resume_receipt(audit("off","off",dense=7,sparse=1),"off","off",1200)

    def test_bad_windows_and_nonmonotonic_counters(self):
        for text in [audit(tick=601),audit(tick=1800),
                     audit()+audit(tick=1200,checks=99)]:
            with self.assertRaises(ValueError): probe.resume_receipt(text,"on","off",1200)

    def test_exact_initial_periodic_and_terminal_checkpoints(self):
        a=probe.determinism_receipt(transcript(1255),True,1255)
        self.assertEqual([r["frame"] for r in a],[0,600,1200,1255])
        self.assertIsNone(probe.determinism_receipt("",False,1200))

    def test_checkpoint_missing_duplicate_bad_initial_or_counter(self):
        good=transcript()
        for text in ["",good+checkpoint(1200,400),good+checkpoint(1800,600),
                     good.replace("cbf29ce484222325","aaaaaaaaaaaaaaaa"),
                     checkpoint(0,0,"cbf29ce484222325")+checkpoint(600,100)+checkpoint(1200,99),
                     good+probe.DETERMINISM_MARKER+"malformed"]:
            with self.assertRaises(ValueError): probe.determinism_receipt(text,True,1200)
        with self.assertRaises(ValueError): probe.determinism_receipt(good,False,1200)

    def test_real_inspect_integration_and_mode_isolation(self):
        text=native()+audit()+transcript()
        def inspect(t,mode):
            return probe.inspect(t,CASE,CONFIG,"Vera","R5f",mode,0,False,
                                 resume_index="on",mission_continuity="off")
        self.assertEqual(inspect(text,"equivalence")["status"],"pass")
        self.assertEqual(inspect(native()+audit(),"equivalence")["status"],"fail")
        self.assertEqual(inspect(text,"throughput")["status"],"fail")


class RecoveryABTests(unittest.TestCase):
    def pair(self,factor="resume_index",run_mode="equivalence"):
        return [trial(factor,mode,run_mode=run_mode) for mode in ("on","off")]

    def test_equivalence_requires_both_digests(self):
        rows=self.pair()
        p=probe.recovery_ab_results(rows,"resume_index")[0]
        self.assertTrue(p["valid"])
        self.assertTrue(p["admitted_command_digest_equal"])
        self.assertTrue(p["sampled_native_state_hash_equal"])
        rows[1]["determinism_receipt"][1]["command_hash"]="aaaaaaaaaaaaaaaa"
        result=probe.recovery_ab_results(rows,"resume_index")[0]
        self.assertFalse(result["valid"])
        self.assertEqual(result["first_command_difference_frame"],600)
        rows=self.pair()
        rows[1]["determinism_receipt"][1]["state_hash"]="aaaaaaaaaaaaaaaa"
        result=probe.recovery_ab_results(rows,"resume_index")[0]
        self.assertFalse(result["valid"])
        self.assertEqual(result["first_state_difference_frame"],600)

    def test_throughput_comparison_is_not_equivalence_proof(self):
        rows=self.pair(run_mode="throughput")
        p=probe.recovery_ab_results(rows,"resume_index")[0]
        self.assertTrue(p["valid"])
        self.assertIsNone(p["admitted_command_digest_equal"])
        self.assertIsNone(p["sampled_native_state_hash_equal"])
        rows[1]["census"][1][4]+=1
        self.assertFalse(probe.recovery_ab_results(rows,"resume_index")[0]["valid"])

    def test_continuity_allows_behavior_difference(self):
        rows=self.pair("mission_continuity","throughput")
        rows[1]["census"][1][4]+=1
        rows[1]["outcome"]="lost"
        p=probe.recovery_ab_results(rows,"mission_continuity")[0]
        self.assertTrue(p["valid"])
        self.assertTrue(p["path_exercised_observed"])
        self.assertFalse(p["same_endpoint"])

    def test_missing_mode_context_or_environment(self):
        rows=self.pair()
        self.assertFalse(probe.recovery_ab_results(rows[:1],"resume_index")[0]["valid"])
        rows[1]["policy_environment"]["AUTOPLAY_UCA"]="0"
        self.assertFalse(probe.recovery_ab_results(rows,"resume_index")[0]["valid"])
        rows=self.pair()
        rows[1]["resume_receipt"]=None
        self.assertFalse(probe.recovery_ab_results(rows,"resume_index")[0]["valid"])
        rows=self.pair()
        rows[1]["rules_hash"]="different"
        self.assertFalse(probe.recovery_ab_results(rows,"resume_index")[0]["valid"])

    def test_traversal_candidate_count_mismatch_fails(self):
        rows=self.pair()
        rows[1]["resume_receipt"]["candidates"]+=1
        self.assertFalse(probe.recovery_ab_results(rows,"resume_index")[0]["valid"])

    def test_run_one_forwards_native_equivalence_flag_and_omits_speed(self):
        with TemporaryDirectory() as tmp:
            root=Path(tmp)
            (root/"logs").mkdir()
            binary=root/"match"
            command_log=[]
            def launch(command, **kwargs):
                command_log.extend(command)
                kwargs["stdout"].write((native()+audit()+transcript()).encode("utf-8"))
                return type("Finished",(),{"returncode":0})()
            env={INDEX:"1",CONTINUITY:"0","AUTOPLAY_U13_PROFILE":"0"}
            with patch.object(probe.subprocess,"run",side_effect=launch):
                r=probe.run_one(binary,root,root,CASE,CONFIG,"Vera","R5f",
                                "equivalence",True,"candidate",env)
            self.assertEqual(r["status"],"pass")
            self.assertIn("--determinism-receipt",command_log)
            self.assertNotIn("--replay-out",command_log)
            self.assertIsNone(r["process_tick_per_second"])
            self.assertEqual(r["policy_environment"],env)

    def test_no_sparse_path_is_not_exercised(self):
        rows=self.pair()
        rows[0]["resume_receipt"]=probe.resume_receipt(audit(sparse=0,dense=8),"on","off",1200)
        p=probe.recovery_ab_results(rows,"resume_index")[0]
        self.assertTrue(p["valid"])
        self.assertFalse(p["path_exercised_observed"])

    def test_cli_single_factor_and_separate_equivalence_mode(self):
        with TemporaryDirectory() as temp:
            root=Path(temp); binary=root/"match"; binary.write_bytes(b"mock")
            output=root/"out"; calls=[]
            def run_one(binary,ra2,out,case,config,profile,batch,mode,cache_on,label,env,
                        shot,perimeter,spatial,route_memo):
                idx="on" if env[INDEX]=="1" else "off"
                calls.append((profile,idx))
                self.assertEqual(env[CONTINUITY],"0")
                self.assertEqual(env["AUTOPLAY_U13_PROFILE"],"0")
                r=trial("resume_index",idx,profile,mode)
                r.update(case=case,label=label,policy_environment={k:v for k,v in env.items() if k.startswith("AUTOPLAY_")})
                return r
            args=["--manifest",str(write_profile_manifest(root)),"--binary",str(binary),"--ra2-dir",str(root),"--out",str(output),
                  "--seed","20866","--ticks","1200","--mode","equivalence",
                  "--resume-index","ab","--mission-continuity","off"]
            with patch.object(probe,"source_receipt",return_value={"source_head":"fixture"}), patch.object(bench,"input_fingerprint",return_value={}), patch.object(probe,"run_one",side_effect=run_one):
                self.assertEqual(probe.main(args),0)
            self.assertEqual(set(calls),{(p,m) for p in ("Original","Vera") for m in ("on","off")})
            self.assertEqual(len(calls),4)
            result=json.loads((output/"summary.json").read_text())
            self.assertEqual(len(result["resume_ab"]),2)
            self.assertTrue(all(r["admitted_command_digest_equal"] for r in result["resume_ab"]))
            for extra in [["--mission-continuity","ab"],["--mission-continuity","on"],["--route-memo","ab"]]:
                with self.assertRaises(SystemExit): probe.main(args+extra)


if __name__=="__main__":
    unittest.main()
