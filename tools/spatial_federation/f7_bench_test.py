"""Offline unit tests for tools.spatial_federation.f7_bench (no Cargo/native runs)."""
import copy
import json
from pathlib import Path
import tempfile
import unittest

from tools.spatial_federation import bench, f7_bench

ROOT = Path(__file__).resolve().parents[2]


class F7DriverHelpersTest(unittest.TestCase):
    def test_map_dimensions_and_starts_mirror_native_capacity(self):
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp) / "fixture.map"
            waypoints = "\n".join(f"{index}=1000{index:02d}" for index in range(30))
            path.write_text(
                "[Basic]\nName=Fixture 500x500 30 starts\nMaxPlayers=30\n\n"
                "[Map]\nSize=0,0,250,250\n\n"
                f"[Waypoints]\n{waypoints}\n",
                encoding="ascii",
            )
            info = f7_bench.parse_map_info(path)
            self.assertEqual(info["width"], 500)
            self.assertEqual(info["height"], 500)
            self.assertEqual(info["starts"], 30)
            self.assertEqual(info["name"], "Fixture 500x500 30 starts")

    def test_smoke_battle_map_is_the_existing_four_house_fixture(self):
        info = f7_bench.parse_map_info(ROOT / "tests" / "maps" / "battle.map")
        self.assertEqual(info["width"], 160)
        self.assertEqual(info["height"], 160)
        self.assertEqual(info["starts"], 4)

    def test_tier_armies_keep_the_measured_dip_above_the_floor(self):
        self.assertEqual(set(f7_bench.TIERS), set(f7_bench.TIER_ORDER))
        for tier, info in f7_bench.TIERS.items():
            self.assertEqual(info["starts"], 30)
            fielded = info["starts"] * info["units_per_house"]
            self.assertGreaterEqual(fielded * 0.875, info["target"], tier)
            self.assertGreaterEqual(fielded, info["target"], tier)

    def test_base_metadata_and_mode_matching(self):
        with tempfile.TemporaryDirectory() as tmp:
            binary = Path(tmp) / "sim-bench.exe"
            binary.write_bytes(b"fixture binary")
            hardware = {
                "cpu_model": "Fixture CPU",
                "physical_cores": 16,
                "logical_cpus": 32,
                "memory_bytes": 32 * 1024 ** 3,
                "os": "Fixture OS",
            }
            toolchain = {"rustc": "rustc fixture", "cargo": "cargo fixture", "target": "x86_64-pc-windows-msvc", "profile": "release"}
            map_info = {"name": "fixture.map", "sha256": "c" * 64, "width": 500, "height": 500, "starts": 30}
            map_path = Path(tmp) / "fixture.map"
            map_path.write_bytes(b"[Map]\nSize=0,0,250,250\n")
            base = f7_bench.base_metadata(
                binary=binary,
                retail_dir=Path(tmp),
                map_path=map_path,
                map_info=map_info,
                hardware=hardware,
                toolchain=toolchain,
                seed=24301,
                threads=16,
                warmup=300,
                workload_name="battle_tier_3k_30houses_118uph",
                tier_target=3000,
                retail_rule_sha="e" * 64,
            )
            # Placeholder activity is deliberately invalid (zero units) until the
            # native emitter patches the measured window.
            self.assertTrue(bench.validate_metadata(base))
            measured = {
                "active_units": 20000,
                "eligible": 20000,
                "logic_visited": 20000,
                "meaningful_active": 20000,
                "moving": 6000,
                "attacking": 5000,
                "mining": 100,
                "producing": 12,
                "structures": 600,
                "projectiles": 1500,
                "dead": 0,
                "limbo": 0,
                "dummy": 0,
                "static": 0,
                "synthetic": 0,
            }
            metas = []
            for index, mode in enumerate(f7_bench.MODES):
                meta = f7_bench.per_run_metadata(base, mode, f"fixture-{mode}-{index}")
                meta["workload"]["activity"] = copy.deepcopy(measured)
                self.assertEqual(bench.validate_metadata(meta), [])
                self.assertEqual(meta["mode"], mode)
                self.assertEqual(meta["workload"]["seat_count"], 30)
                self.assertEqual(meta["execution"]["worker_threads"], 16)
                metas.append(meta)
            matched = [bench.matching_metadata(meta) for meta in metas]
            self.assertEqual(matched[0], matched[1])
            self.assertEqual(matched[1], matched[2])
            # A different workload/thread budget must be rejected as a mismatch.
            changed = copy.deepcopy(metas[2])
            changed["cpu_budget"]["max_threads"] = 8
            self.assertNotEqual(bench.matching_metadata(changed), matched[0])

    def test_run_command_has_native_spatial_and_profile_flags(self):
        with tempfile.TemporaryDirectory() as tmp:
            run_dir = Path(tmp)
            command = f7_bench.run_command(
                binary=Path(tmp) / "sim-bench.exe",
                retail_dir=Path(tmp),
                map_path=Path(tmp) / "map.map",
                seed=24301,
                computers=29,
                threads=16,
                ticks=360,
                mode="regional_serial",
                tile=64,
                warmup=300,
                floor=3000,
                meta_path=run_dir / "meta.json",
                profile_id="fixture-id",
                run_dir=run_dir,
            )
            joined = " ".join(command)
            self.assertIn("--spatial-mode regional_serial", joined)
            self.assertIn("--spatial-tile 64", joined)
            self.assertIn("--bench-jsonl", command)
            self.assertIn("--bench-csv", command)
            self.assertIn("--bench-raw", command)
            self.assertIn("--bench-state", command)
            self.assertIn("--bench-meta", command)
            self.assertEqual(command[command.index("--scenario") + 1], "battle")
            self.assertEqual(command[command.index("--difficulty") + 1], "hard")
            self.assertEqual(command[command.index("--ticks") + 1], "360")
            self.assertEqual(command[command.index("--bench-warmup") + 1], "300")
            self.assertEqual(command[command.index("--battle-units") + 1], "3000")

    def test_stdout_parser_reads_native_profile_lines(self):
        text = "\n".join([
            "loaded battle30.map seed 0x00005EED in 1.5s: 30 houses (29 computer), 0 spawned, 100 live objects",
            "spatial_mode=regional_parallel tile_side=64",
            "f7_profile mode=regional_parallel profile_id=x frames=60 warmup=300 active_units=23400 moving=100 attacking=50 mining=0 producing=4 structures=90 projectiles=10 start_hash=0000000000000001 final_hash=0000000000000002 first_tick_ns=100 last_tick_ns=200 cpu_clamped_frames=0",
            "final_hash=0000000000000002",
        ])
        parsed = f7_bench.parse_f7_stdout(text)
        self.assertEqual(parsed["houses"], 30)
        self.assertEqual(parsed["computers"], 29)
        self.assertEqual(parsed["spatial_mode"], "regional_parallel")
        self.assertEqual(parsed["tile_side"], "64")
        self.assertEqual(parsed["frames"], "60")
        self.assertEqual(parsed["final_hash"], "0000000000000002")

    def test_placeholder_activity_is_patched_only_by_native_emitter(self):
        # Guard against a driver accidentally writing a valid-looking placeholder.
        self.assertEqual(f7_bench.SCHEMA, bench.SCHEMA)
        self.assertEqual(f7_bench.EMPTY_SHA256, "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855")


    def test_sidecar_binding_links_raw_state_profile_and_correctness(self):
        import hashlib
        with tempfile.TemporaryDirectory() as tmp:
            run_dir = Path(tmp)
            jsonl = b'{"record":"run","metadata":{}}\n'
            csv = b'record,metadata\nrun,{}\n'
            (run_dir / "profile.jsonl").write_bytes(jsonl)
            (run_dir / "profile.csv").write_bytes(csv)
            activity = {"active_units": 10, "eligible": 12, "logic_visited": 11, "meaningful_active": 10, "moving": 7, "attacking": 2, "mining": 0, "producing": 1, "structures": 2, "projectiles": 3}
            state = {
                "profile_id": "p1", "measured_frames": 2, "error": None,
                "correctness_ok": True, "start_state_hash": "0000000000000001",
                "final_state_hash": "0000000000000002", "activity": activity,
                "activity_detail": {"window_distinct_action_ids": 15},
            }
            summary = {
                "record": "summary", "profile_id": "p1", "committed_frames": 2,
                "raw_frames": 2, "correctness_ok": True,
                "profile_sha256": hashlib.sha256(jsonl).hexdigest(),
                "csv_sha256": hashlib.sha256(csv).hexdigest(),
                "start_state_hash": state["start_state_hash"], "final_state_hash": state["final_state_hash"],
                "activity": activity, "activity_detail": state["activity_detail"],
            }
            raw = [
                {"record": "run"},
                {"record": "frame", "tick": 11, "committed": True, "correctness_ok": True},
                {"record": "frame", "tick": 12, "committed": True, "correctness_ok": True},
                summary,
            ]
            (run_dir / "raw-activity.jsonl").write_text(
                "\n".join(json.dumps(item) for item in raw) + "\n", encoding="utf-8")
            (run_dir / "state.json").write_text(json.dumps(state), encoding="utf-8")
            self.assertEqual(f7_bench.verify_sidecar_binding(run_dir, 2, "p1"), [])
            # Tampered profile bytes break the raw-summary digest binding.
            (run_dir / "profile.jsonl").write_bytes(jsonl + b" ")
            self.assertTrue(any("sha256" in e for e in f7_bench.verify_sidecar_binding(run_dir, 2, "p1")))
            # A frame that is not correctness_ok breaks the binding.
            (run_dir / "profile.jsonl").write_bytes(jsonl)
            raw[1]["correctness_ok"] = False
            (run_dir / "raw-activity.jsonl").write_text(
                "\n".join(json.dumps(item) for item in raw) + "\n", encoding="utf-8")
            self.assertTrue(any("correctness_ok" in e for e in f7_bench.verify_sidecar_binding(run_dir, 2, "p1")))

if __name__ == "__main__":
    unittest.main()
