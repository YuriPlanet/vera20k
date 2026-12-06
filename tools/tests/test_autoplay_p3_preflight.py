"""Preflight scheduling and receipt tests; no native gameplay is simulated as fact."""
import argparse
import json
import os
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch
from tools import autoplay_benchmark as b

class PreflightTests(unittest.TestCase):
    def test_unique_subset_and_revision(self):
        cases=[dict(seed=s) for s in (17,18,19)]
        self.assertEqual(b.select_stage_cases(Path("unused"),cases,None,[19,17]),[cases[2],cases[0]])
        self.assertEqual(b.select_stage_cases(Path("unused"),cases,None,None),cases)
        for invalid in ([],[17,17],[20]):
            with self.assertRaises(ValueError):
                b.select_stage_cases(Path("unused"),cases,None,invalid)
        with self.assertRaises(ValueError):
            b.select_stage_cases(Path("unused"),cases,"smoke",[17])
        good="auto play: p3_recovery_revision version=preflight_v1\n"
        self.assertEqual(b.native_profile_receipt(good,None,None)["p3_recovery_revision"],"preflight_v1")
        self.assertIsNone(b.recovery_revision(""))
        self.assertIsNone(b.recovery_revision(good+"auto play: p3_recovery_revision version=other\n"))

    def test_staged_run_reuses_exact_receipts_and_refuses_binary_change(self):
        with tempfile.TemporaryDirectory() as tmp:
            root=Path(tmp)
            binary=root/"match.exe"; binary.write_bytes(b"one")
            ra2=root/"ra2"; ra2.mkdir(); (ra2/"rules.ini").write_text("rules")
            cases=[dict(seed=s,map="Arena.mmx",local="america",opponent="russia") for s in (17,18,19)]
            manifest=root/"cases.json"
            manifest.write_text(json.dumps(dict(schema=1,config=b.CONFIG,cases=cases,
                suites=dict(all=[17,18,19],smoke=[17],dev=[17,18],holdout=[19]))))
            run=root/"run"
            args=argparse.Namespace(manifest=manifest,suite="all",stage=None,stage_seeds=[17,19],
                require_recovery_revision="preflight_v1",binary=binary,ra2_dir=ra2,run_dir=run,
                jobs=1,ai_profile="original",label="test",source_dir=root)
            called=[]
            def fake(binary,ra2,case,config,run_dir,run_id,stop,profile,revision):
                self.assertEqual(revision,"preflight_v1")
                seed=case["seed"]; called.append(seed)
                log=run_dir/"logs"/f"{seed}.log";log.parent.mkdir(parents=True,exist_ok=True)
                log.write_text("synthetic fixture")
                row=dict(case,outcome="won",tick=1800,seconds=0.1,opening_matches=True,
                         run_id=run_id,log=log.relative_to(run_dir).as_posix(),log_sha256=b.sha(log),
                         p3_recovery_revision=revision)
                b.atomic_json(run_dir/"results"/f"{seed}.json",row)
                return row
            with patch.object(b,"run_case",side_effect=fake):
                self.assertEqual(b.execute(args),0)
                self.assertEqual(called,[17,19])
                args.stage_seeds=None
                self.assertEqual(b.execute(args),0)
                self.assertEqual(called,[17,19,18])
                binary.write_bytes(b"changed")
                with self.assertRaises(ValueError):
                    b.execute(args)

if __name__=="__main__":
    unittest.main()
