"""P2 scale runner protocol and fail-closed launcher tests (synthetic logs)."""
import json
import subprocess
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

from tools import autoplay_scale_probe as scale


def case(n=7, topology="allied", preflight=False, profile="Vera", **changes):
    row=dict(id="fixture",opponents=n,map="scale.map",map_input=None,
             seed=20866,topology=topology,profile=profile,local="america",
             opponent="russia",difficulty="normal",credits=10000,units=10,tech=10,
             ticks=1250,progress=600,per_frame=512,preflight=preflight,
             require_authored=True)
    row.update(changes)
    return row


def launch(c):
    n=c["opponents"]
    houses=[dict(house="Player" if i==0 else f"Computer{i}",human=i==0,
                 profile="Original" if i==0 else c["profile"],
                 country="Americans" if i==0 else "Russians",difficulty="Normal",
                 tech=10,defeated=False,objects=11,credits=10000)
            for i in range(n+1)]
    return dict(schema=2,latency_bounds_ns=list(scale.LATENCY_BOUNDS_NS),
                requested=n,actual=n,active_houses=n+1,seed=c["seed"],
                map=c["map"],map_bytes=7000,map_sha256="a"*64,rules_hash="b"*16,
                map_capacity=n+1,authored_starts=n+1,distinct_authored_starts=n+1,
                local_edges=0,enemy_edges=n*(n-1) if c["topology"]=="allied" else 0,
                topology=c["topology"],ticks=c["ticks"],progress=c["progress"],
                per_frame=c["per_frame"],preflight=c["preflight"],
                game_options=dict(starting_credits=c["credits"],unit_count=c["units"],
                                  tech_level=c["tech"],game_speed=1),houses=houses)


def samples(c,s,outcome="timeout",terminal=None):
    if terminal is None:
        terminal=c["ticks"]
    ticks=list(range(0,terminal+1,c["progress"]))
    if ticks[-1]!=terminal:
        ticks.append(terminal)
    rows=[]
    for tick in ticks:
        houses=[dict(h,objects=h["objects"]+tick//100) for h in s["houses"]]
        if tick==terminal and outcome=="lost":
            houses[0]["defeated"]=True
        if tick==terminal and outcome=="won":
            for h in houses[1:]:
                h["defeated"]=True
        rows.append(dict(tick=tick,frames=tick,host_ns=tick*1000,
                         host_max_ns=1000 if tick else 0,
                         advance_ns=tick*2000,advance_max_ns=2000 if tick else 0,
                         combined_ns=tick*3000,combined_max_ns=3000 if tick else 0,
                         latency_hist={stage:[tick]+[0]*len(scale.LATENCY_BOUNDS_NS)
                                       for stage in scale.STAGES},
                         local_edges=s["local_edges"],enemy_edges=s["enemy_edges"],
                         houses=houses))
    return rows


def transcript(c,s=None,rows=None,outcome="timeout",terminal=None):
    s=launch(c) if s is None else s
    text=scale.START+json.dumps(s)+"\n"
    if c["preflight"]:
        return text+scale.PREFLIGHT+"\n"
    if terminal is None:
        terminal=c["ticks"]
    if rows is None:
        rows=samples(c,s,outcome,terminal)
    return text+"".join(scale.SAMPLE+json.dumps(r)+"\n" for r in rows)+(
        f"autoplay-match: {outcome} at tick {terminal}\n")


class ScaleReceiptTests(unittest.TestCase):
    def check(self,c,text=None,code=0,capped=False):
        return scale.inspect(transcript(c) if text is None else text,c,code,capped,25.)

    def test_all_four_tiers_and_both_topologies(self):
        for n in scale.TIERS:
            for topology in ("ffa","allied"):
                c=case(n=n,topology=topology)
                row=self.check(c)
                self.assertEqual(row["status"],"pass",row["errors"])
                self.assertEqual(row["launch"]["active_houses"],n+1)
                self.assertTrue(row["reached_tick_limit"])
                self.assertEqual(row["peak_sampled_objects"],(n+1)*23)
                self.assertEqual(row["process_tick_per_second"],50.)
                self.assertEqual(row["host_mean_ms"],0.001)
                self.assertEqual(row["advance_mean_ms"],0.002)

    def test_preflight_is_launch_only(self):
        c=case(119,preflight=True)
        row=self.check(c)
        self.assertEqual(row["status"],"pass",row["errors"])
        self.assertEqual(row["acceptance_scope"],"native_launch_only")
        self.assertEqual(row["tick"],0)
        self.assertNotIn("process_tick_per_second",row)
        self.assertEqual(self.check(c,transcript(c)+scale.SAMPLE+"{}\n")["status"],"fail")

    def test_slot_count_must_be_actual_not_requested(self):
        c=case(119)
        s=launch(c)
        s["actual"]=7
        self.assertEqual(self.check(c,transcript(c,s))["status"],"fail")

    def test_directed_topology_mismatch_or_drift(self):
        c=case(29)
        s=launch(c)
        s["enemy_edges"]-=1
        self.assertEqual(self.check(c,transcript(c,s))["status"],"fail")
        s=launch(c)
        s["local_edges"]=1
        self.assertEqual(self.check(c,transcript(c,s))["status"],"fail")
        s=launch(c)
        rows=samples(c,s)
        rows[1]["enemy_edges"]-=1
        self.assertEqual(self.check(c,transcript(c,s,rows))["status"],"fail")

    def test_actual_profile_difficulty_and_roster(self):
        c=case(7,profile="Original")
        for key,value in (("profile","Vera"),("difficulty","Hard"),
                          ("house","Player"),("human",True),("country",None),
                          ("objects",0),("defeated",True)):
            s=launch(c)
            s["houses"][1][key]=value
            self.assertEqual(self.check(c,transcript(c,s))["status"],"fail",key)
        s=launch(c)
        rows=samples(c,s)
        rows[-1]["houses"][1]["house"]="DifferentComputer"
        self.assertEqual(self.check(c,transcript(c,s,rows))["status"],"fail")

    def test_authored_capacity_not_generated_capacity(self):
        c=case(119,preflight=True)
        s=launch(c)
        s.update(map_capacity=8,authored_starts=8,distinct_authored_starts=8)
        self.assertEqual(self.check(c,transcript(c,s))["status"],"fail")
        c["require_authored"]=False
        row=self.check(c,transcript(c,s))
        self.assertEqual(row["status"],"pass",row["errors"])
        self.assertFalse(row["authored_capacity_sufficient"])

    def test_map_bytes_and_options(self):
        c=case(map_input={"bytes":7000,"sha256":"a"*64,"path":"/tmp/scale.map"})
        self.assertEqual(self.check(c)["status"],"pass")
        for key,value in (("map_bytes",7001),("map_sha256","c"*64),
                          ("rules_hash","unknown"),("seed",1),("per_frame",8)):
            s=launch(c)
            s[key]=value
            self.assertEqual(self.check(c,transcript(c,s))["status"],"fail")
        s=launch(c)
        s["game_options"]["unit_count"]=0
        self.assertEqual(self.check(c,transcript(c,s))["status"],"fail")

    def test_sample_completeness_and_timers(self):
        c=case()
        s=launch(c)
        rows=samples(c,s)
        self.assertEqual(self.check(c,transcript(c,s,rows[:-1]))["status"],"fail")
        rows=samples(c,s)
        rows[1]["frames"]-=1
        self.assertEqual(self.check(c,transcript(c,s,rows))["status"],"fail")
        rows=samples(c,s)
        rows[2]["host_ns"]=0
        self.assertEqual(self.check(c,transcript(c,s,rows))["status"],"fail")
        rows=samples(c,s)
        rows[1]["advance_max_ns"]=rows[1]["advance_ns"]+1
        self.assertEqual(self.check(c,transcript(c,s,rows))["status"],"fail")

    def test_early_defeat_is_smoke_pass_but_not_full_duration(self):
        c=case()
        for outcome in ("won","lost"):
            row=self.check(c,transcript(c,outcome=outcome,terminal=751))
            self.assertEqual(row["status"],"pass",row["errors"])
            self.assertFalse(row["reached_tick_limit"])
            self.assertEqual(row["tick"],751)
        self.assertEqual(self.check(c,transcript(c,terminal=751))["status"],"fail")
        s=launch(c)
        self.assertEqual(self.check(c,transcript(c,s,samples(c,s),"won"))["status"],"fail")

    def test_failure_never_becomes_native_success(self):
        c=case()
        text=transcript(c)
        for invalid in ("",text+text,text+"[ERROR] failure\n",
                        text+scale.SAMPLE+"invalid JSON\n"):
            self.assertEqual(self.check(c,invalid)["status"],"fail")
        self.assertEqual(self.check(c,text,code=1)["status"],"fail")
        self.assertEqual(self.check(c,text,capped=True)["status"],"fail")


class LauncherTests(unittest.TestCase):
    def test_commands_for_allied_original_and_ffa_vera(self):
        c=case(119,profile="Original",preflight=True)
        cmd=scale.command(Path("match"),Path("ra2"),c)
        self.assertEqual(cmd[cmd.index("--opponents")+1],"119")
        self.assertEqual(cmd[cmd.index("--team")+1],"3")
        self.assertEqual(cmd[cmd.index("--original-ai")+1].split(","),
                         [str(i) for i in range(1,120)])
        self.assertIn("--scale-preflight",cmd)
        self.assertNotIn("--profile-receipt",cmd)
        c=case(7,topology="ffa")
        cmd=scale.command(Path("match"),Path("ra2"),c)
        self.assertNotIn("--team",cmd)
        self.assertNotIn("--original-ai",cmd)
        self.assertIn("--scale-receipt",cmd)

    def test_scenario_argument_bounds(self):
        self.assertEqual(scale.scenario_arg("119=big.map"),(119,"big.map"))
        for value in ("0=m.map","120=m.map","8=m.map","7=","7"):
            with self.assertRaises(Exception):
                scale.scenario_arg(value)

    def test_full_sequential_cli_matrix_and_provenance(self):
        with tempfile.TemporaryDirectory() as tmp:
            root=Path(tmp); ra2=root/"ra2";ra2.mkdir()
            (ra2/"rules.ini").write_text("fixture",encoding="utf-8")
            binary=root/"match";binary.write_bytes(b"mock binary")
            out=root/"result"
            calls=[]
            def execute(binary,ra2,out,c,env,wall):
                calls.append(c["id"])
                self.assertEqual(env["AUTOPLAY_HONEST"],"1")
                self.assertEqual(env["AUTOPLAY_U13_PROFILE"],"0")
                self.assertNotIn(scale.FLAGS[0],env)
                return scale.inspect(transcript(c),c,0,False,25.)
            args=["--binary",str(binary),"--ra2-dir",str(ra2),"--out",str(out),
                  "--scenario","1=duel.map","--scenario","7=eight.map",
                  "--scenario","119=large.map","--profile","both","--preflight-only"]
            with patch.object(scale.probe,"source_receipt",return_value={"source_head":"fixture"}), \
                    patch.object(scale,"run_one",side_effect=execute):
                self.assertEqual(scale.main(args),0)
            self.assertEqual(len(calls),10)
            self.assertEqual(len(set(calls)),10)
            summary=json.loads((out/"summary.json").read_text())
            self.assertTrue(summary["all_cases_pass"])
            self.assertTrue(summary["inputs_unchanged"])
            self.assertEqual(summary["requested_tiers"],[1,7,119])
            self.assertEqual(len(list(out.glob("1v*.json"))),10)

    def test_run_one_preserves_log_and_timeout(self):
        c=case()
        with tempfile.TemporaryDirectory() as tmp:
            out=Path(tmp)
            (out/"logs").mkdir()
            def launch(cmd,cwd,env,log,wall_seconds,**kw):
                log.write_bytes(transcript(c).encode())
                return dict(exit_code=-9,stop_reason="wall_limit",error=None,
                            timed_out=True,seconds=1.,log_bytes=log.stat().st_size,
                            log_truncated=False,memory={"samples":0})
            with patch.object(scale.resource,"capture",side_effect=launch):
                row=scale.run_one(Path("match"),out,out,c,{},1)
            self.assertEqual(row["status"],"fail")
            self.assertTrue(row["timed_out"])
            self.assertTrue((out/row["log"]).is_file())
            self.assertEqual(row["log_sha256"],scale.bench.sha(out/row["log"]))

    def test_explicit_loose_map_identity(self):
        with tempfile.TemporaryDirectory() as tmp:
            root=Path(tmp); m=root/"explicit.map";m.write_bytes(b"native map")
            count,name=scale.scenario_arg(f"29={m}")
            self.assertEqual(count,29)
            identity=scale.map_input_identity(name,root)
            self.assertEqual(identity["bytes"],10)
            self.assertEqual(identity["sha256"],scale.bench.sha(m))


if __name__=="__main__":
    unittest.main()
