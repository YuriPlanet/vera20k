"""P2-06 resource monitor and schema-2 receipt regression tests."""
import json
import os
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

from tools import autoplay_resource_monitor as resource
from tools import autoplay_scale_probe as scale
from tools.tests.test_autoplay_scale_probe import case,launch,samples,transcript


class HistogramTests(unittest.TestCase):
    def inspect(self,c,s=None,rows=None):
        return scale.inspect(transcript(c,s,rows),c,0,False,5.)

    def test_fixed_percentile_bounds_and_exact_budget_counts(self):
        # 100 frames with 90 at 1 ms, 5 at exactly 16.666667 ms,
        # 3 at 40 ms, 1 at 100 ms and 1 above the final bin.
        c=case(ticks=100,progress=100)
        s=launch(c)
        rows=samples(c,s)
        durations=[1_000_000]*90+[16_666_667]*5+[40_000_000]*3+[
            100_000_000,10_000_000_001]
        def hist(values):
            bins=[0]*(len(scale.LATENCY_BOUNDS_NS)+1)
            for v in values:
                bins[sum(b<v for b in scale.LATENCY_BOUNDS_NS)]+=1
            return bins
        values={"host":durations,"advance":[0]*100,"combined":durations}
        for stage,ns in values.items():
            rows[-1][stage+"_ns"]=sum(ns)
            rows[-1][stage+"_max_ns"]=max(ns)
            rows[-1]["latency_hist"][stage]=hist(ns)
        row=self.inspect(c,s,rows)
        self.assertEqual(row["status"],"pass",row["errors"])
        h=row["latency"]["host"]
        self.assertEqual(h["p50"],dict(lower_ns=500001,upper_ns=1000000))
        self.assertEqual(h["p95"],dict(lower_ns=8000001,upper_ns=16666667))
        self.assertEqual(h["p99"],dict(lower_ns=66666668,upper_ns=100000000))
        self.assertEqual([r["frames"] for r in h["over_budget"]],[5,5,2])
        self.assertAlmostEqual(h["over_budget"][0]["fraction"],.05)
        self.assertEqual(h["histogram"][-1],1)

    def test_overflow_percentile_interval_uses_observed_max(self):
        c=case(ticks=2,progress=2)
        s=launch(c); rows=samples(c,s)
        ns=11_000_000_000
        for stage in scale.STAGES:
            value=0 if stage=="advance" else ns
            rows[-1][stage+"_ns"]=2*value
            rows[-1][stage+"_max_ns"]=value
            rows[-1]["latency_hist"][stage]=[2 if i==(len(scale.LATENCY_BOUNDS_NS) if value else 0)
                else 0 for i in range(len(scale.LATENCY_BOUNDS_NS)+1)]
        row=self.inspect(c,s,rows)
        self.assertEqual(row["status"],"pass",row["errors"])
        self.assertEqual(row["latency"]["combined"]["p99"],
                         {"lower_ns":10_000_000_001,"upper_ns":ns})

    def test_old_schema_or_wrong_boundaries_rejected(self):
        c=case()
        for update in [dict(schema=1),dict(latency_bounds_ns=[1,2])]:
            s=launch(c);s.update(update)
            self.assertEqual(self.inspect(c,s)["status"],"fail")

    def test_bad_histograms_or_inconsistent_sums_rejected(self):
        c=case()
        for kind in ("missing","wrong_count","decreasing","negative","bool","impossible_bin",
                     "combined","new_max","zero"):
            s=launch(c);rows=samples(c,s)
            r=rows[1]
            if kind=="missing":
                del r["latency_hist"]
            elif kind=="wrong_count":
                r["latency_hist"]["host"][0]-=1
            elif kind=="decreasing":
                rows[2]["latency_hist"]["host"][0]=1
                rows[2]["latency_hist"]["host"][1]=1199
            elif kind=="negative":
                r["latency_hist"]["host"][0]+=1
                r["latency_hist"]["host"][1]=-1
            elif kind=="bool":
                r["latency_hist"]["host"][1]=False
            elif kind=="impossible_bin":
                r["latency_hist"]["host"][0]-=1
                r["latency_hist"]["host"][-1]=1
            elif kind=="combined":
                r["combined_ns"]+=1
            elif kind=="new_max":
                r["host_max_ns"]=r["host_ns"]+1
            else:
                rows[0]["latency_hist"]["host"][0]=1
            self.assertEqual(self.inspect(c,s,rows)["status"],"fail",kind)

    def test_streamed_parser_bound_and_compact_samples(self):
        c=case(119)
        row=self.inspect(c)
        self.assertEqual(row["status"],"pass",row["errors"])
        self.assertNotIn("houses",row["samples"][0])
        self.assertEqual(row["samples"][0]["objects"],120*11)
        from io import BytesIO
        data=BytesIO(b"x"*(scale.MAX_LINE_BYTES+1)+b"\n")
        row=scale.inspect_lines(scale.bounded_lines(data),c,0,False,5.)
        self.assertEqual(row["status"],"fail")
        self.assertIn("line exceeds",row["errors"][0])

    def test_streamed_parser_detects_missing_sample_and_late_sample(self):
        c=case()
        s=launch(c);rows=samples(c,s)
        self.assertEqual(self.inspect(c,s,rows[:1]+rows[2:])["status"],"fail")
        text=transcript(c)+scale.SAMPLE+json.dumps(rows[-1])+"\n"
        self.assertEqual(scale.inspect(text,c,0,False,1.)["status"],"fail")


class MemoryTests(unittest.TestCase):
    def test_trace_capacity_exact_peaks_and_last(self):
        t=resource.MemoryTrace(16)
        for i in range(10000):
            t.add(i*.25,(1000000 if i==517 else i,
                         2000000 if i==517 else max(i,100)))
        t.add(2501,None)
        r=t.report("fixture",None,.25)
        self.assertEqual(r["samples"],10000)
        self.assertEqual(r["missed_samples"],1)
        self.assertLessEqual(len(r["trace"]),16)
        self.assertEqual(r["first"]["sample"],0)
        self.assertEqual(r["last"]["sample"],9999)
        self.assertEqual(r["sampled_peak_rss_bytes"],1000000)
        self.assertEqual(r["os_peak_observed_bytes"],2000000)
        self.assertEqual(r["first_to_last_rss_change_bytes"],9999)
        t.observe_final_peak((0,3000000))
        self.assertEqual(t.report("fixture",None,.25)["os_peak_observed_bytes"],3000000)
        self.assertEqual(t.last["sample"],9999)

    def test_unavailable_memory_is_null_not_zero(self):
        t=resource.MemoryTrace()
        t.add(0,None)
        r=t.report("unavailable",None,.25)
        self.assertEqual(r["status"],"unavailable")
        self.assertIsNone(r["sampled_peak_rss_bytes"])
        self.assertIsNone(r["first_to_last_rss_change_bytes"])

    @unittest.skipUnless(Path("/proc/self/status").is_file(),"Linux proc status required")
    def test_live_linux_process_memory(self):
        r=resource.linux_memory(os.getpid())
        self.assertIsNotNone(r)
        self.assertGreater(r[0],0)
        if r[1] is not None:
            self.assertGreaterEqual(r[1],r[0])


class CaptureTests(unittest.TestCase):
    def capture(self,code,**kw):
        with tempfile.TemporaryDirectory() as tmp:
            root=Path(tmp)
            log=root/"child.log"
            r=resource.capture([sys.executable,"-S","-c",code],root,dict(os.environ),
                               log,kw.pop("wall_seconds",3),**kw)
            self.assertEqual(r["log_bytes"],log.stat().st_size)
            return r,log.read_bytes()

    def test_actual_subprocess_normal_and_exact_log_cap(self):
        r,data=self.capture("import sys;sys.stdout.buffer.write(b'x'*8192)",log_bytes=8192)
        self.assertEqual(r["exit_code"],0)
        self.assertIsNone(r["stop_reason"])
        self.assertEqual(data,b"x"*8192)
        self.assertFalse(r["log_truncated"])

    def test_actual_subprocess_overflow_never_writes_past_cap(self):
        r,data=self.capture("import sys;sys.stdout.buffer.write(b'x'*1000000);sys.stdout.flush()",
                            log_bytes=10000)
        self.assertEqual(len(data),10000)
        self.assertEqual(r["stop_reason"],"log_limit")
        self.assertTrue(r["log_truncated"])

    def test_actual_subprocess_wall_stop_retains_prefix(self):
        r,data=self.capture("import time;print('opening',flush=True);time.sleep(20)",
                            wall_seconds=.35,log_bytes=4096)
        self.assertEqual(r["stop_reason"],"wall_limit")
        self.assertTrue(r["timed_out"])
        self.assertIn(b"opening",data)
        self.assertLess(r["seconds"],5)

    def test_rss_stop_uses_high_water_even_if_current_is_small(self):
        class MockMemory:
            source="fixture"
            error=None
            def __init__(self,pid):pass
            def sample(self):return (1000,3000)
            def close(self):pass
        with patch.object(resource,"ProcessMemory",MockMemory):
            r,_=self.capture("import time;time.sleep(20)",rss_bytes=2000)
        self.assertEqual(r["stop_reason"],"rss_limit")
        self.assertEqual(r["memory"]["os_peak_observed_bytes"],3000)

    def test_required_rss_unavailable_fails_closed(self):
        class MockMemory:
            source="unavailable"
            error="fixture"
            def __init__(self,pid):pass
            def sample(self):return None
            def close(self):pass
        with patch.object(resource,"ProcessMemory",MockMemory):
            r,_=self.capture("import time;time.sleep(20)",rss_bytes=2000)
        self.assertEqual(r["stop_reason"],"memory_unavailable")
        self.assertEqual(r["memory"]["status"],"unavailable")

    def test_launch_error_retained(self):
        with tempfile.TemporaryDirectory() as tmp:
            root=Path(tmp);log=root/"failed.log"
            r=resource.capture([str(root/"missing_executable")],root,{},log,1)
            self.assertEqual(r["stop_reason"],"launch_error")
            self.assertIsNone(r["exit_code"])
            self.assertEqual(log.stat().st_size,0)

    def test_run_one_cannot_pass_truncated_or_required_memory_missing(self):
        c=case(require_memory=True)
        with tempfile.TemporaryDirectory() as tmp:
            root=Path(tmp);(root/"logs").mkdir()
            for i,reason in enumerate(("log_limit",None)):
                c["id"]=str(i)
                def fake(cmd,cwd,env,log,wall_seconds,**kwargs):
                    log.write_text(transcript(c),encoding="utf-8")
                    return dict(exit_code=0,timed_out=False,seconds=1.,
                                stop_reason=reason,error=None,memory={"samples":0},
                                log_bytes=log.stat().st_size,log_truncated=bool(reason))
                with patch.object(resource,"capture",side_effect=fake):
                    row=scale.run_one(Path("match"),root,root,c,{},1)
                self.assertEqual(row["status"],"fail")
                self.assertIn("required process memory observation unavailable",row["errors"])


if __name__=="__main__":
    unittest.main()
