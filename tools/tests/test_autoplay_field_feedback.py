"""Tests of command-only evidence and independent policy reference boundaries."""
import gzip
import json
import tempfile
import unittest
from pathlib import Path
from tools.autoplay_field_replay_report import read_replay,summarize,main


def replay():
    def cmd(kind,body):
        return dict(owner=0,payload={kind:body})
    move=cmd("Move",dict(entity_id=3,target_rx=40,target_ry=50))
    deploy=cmd("DeployMcv",dict(entity_id=4))
    capture=cmd("CaptureBuilding",dict(engineer_id=5,target_building_id=6))
    return dict(header=dict(map_name="fixture",rules_hash=1,seed=2,tick_hz=45),
                ticks=[dict(tick=1,commands=[move,deploy,capture]),
                       dict(tick=150,commands=[move,deploy],state_hash=9)])


class FieldReplayTests(unittest.TestCase):
    def test_command_groups_are_not_success_receipts(self):
        row=summarize(replay())
        self.assertEqual(row["command_count"],5)
        self.assertEqual(row["repeated_move"][0]["count"],2)
        self.assertEqual(row["repeated_capture"][0]["count"],1)
        self.assertEqual(row["deploy_requests"][0]["ticks"],[1,150])
        self.assertEqual(row["state_hash_rows"],1)
        self.assertFalse(row["startup_present"])
        self.assertEqual(row["evidence_scope"],"recorded_command_stream_only")

    def test_gzip_and_plain_are_equivalent(self):
        with tempfile.TemporaryDirectory() as tmp:
            root=Path(tmp)
            data=json.dumps(replay()).encode()
            plain=root/"a.json"
            zipped=root/"a.json.gz"
            plain.write_bytes(data)
            zipped.write_bytes(gzip.compress(data))
            self.assertEqual(summarize(read_replay(plain)),summarize(read_replay(zipped)))

    def test_non_increasing_ticks_fail(self):
        d=replay()
        d["ticks"][1]["tick"]=1
        with self.assertRaises(ValueError):
            summarize(d)

    def test_final_hash_only_repeat_is_native_receipt(self):
        d=replay()
        d["ticks"].append(dict(tick=150,commands=[],state_hash=42))
        row=summarize(d)
        self.assertEqual(row["recorded_rows"],3)
        self.assertEqual(row["distinct_tick_rows"],2)
        self.assertTrue(row["terminal_hash_repeat"])
        self.assertEqual(row["command_count"],5)

    def test_ambiguous_payload_fails(self):
        d=replay()
        d["ticks"][0]["commands"][0]["payload"]["Stop"]={}
        with self.assertRaises(ValueError):
            summarize(d)

    def test_cli_no_overwrite(self):
        with tempfile.TemporaryDirectory() as tmp:
            root=Path(tmp)
            source=root/"a.json"
            source.write_text(json.dumps(replay()),encoding="utf-8")
            out=root/"report.json"
            self.assertEqual(main([str(source),"--out",str(out)]),0)
            self.assertEqual(json.loads(out.read_text())["replays"][0]["command_count"],5)
            with self.assertRaises(FileExistsError):
                main([str(source),"--out",str(out)])


if __name__=="__main__":
    unittest.main()
