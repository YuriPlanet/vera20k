"""Synthetic protocol tests: not native Rust or real-match acceptance."""
import unittest
from pathlib import Path
from tempfile import TemporaryDirectory
from unittest.mock import patch
from tools.tests.autoplay_test_fixture import write_profile_manifest
from tools import autoplay_profile_probe as probe
from tools import autoplay_benchmark as bench

CASE = dict(seed=20866, map="Death.mmx", local="america", opponent="russia")
CONFIG = dict(bench.CONFIG, ticks=7200, progress=600)


def window(tick, mean, high, bins):
    p95 = probe.percentile95(bins)
    fields = " ".join(f"{p}={mean//7}" for p in probe.PHASES)
    cache = " ".join(f"{m}=3/2/1" for m in probe.MEMOS)
    return (f"[INFO] auto play: stable_u13_profile tick={tick} samples=600 own=20 known=40 mean_us={mean} peak_us={high} orders=10 intents=2 phase_mean_us {fields}\n"
            f"[INFO] auto play: stable_u19_latency tick={tick} samples=600 p95_upper_us={p95} buckets={bins}\n"
            f"[INFO] auto play: stable_u13_cache tick={tick} hit/miss/capacity_bypass {cache}\n")


def native(profile="Vera", rules="0123456789abcdef"):
    return (f"autoplay-match: profile_rules rules_hash={rules} vera_enabled=true game_speed=1\n"
            "autoplay-match: ai_profile house=Player human=true profile=Original difficulty=Normal tech=10 team_delay=2000 team_cap=30 extra_factory_credits=None war_factory_counts=None\n"
            f"autoplay-match: ai_profile house=Computer1 human=false profile={profile} difficulty=Hard tech=10 team_delay=900 team_cap=45 extra_factory_credits=Some(5000) war_factory_counts=Some(3)\n"
            f"autoplay-match: Player on Death.mmx, seed {CASE['seed']:#x}, 7200 ticks, 512 per frame\n"
            "0 10000 50000 0 1 1 0 0 0\n"
            "7200 4000 20000 100 20 40 2 0 0\n"
            "[INFO] auto play: ap020_revision tick=600 revision=AP-020 parent=AP-019 batch=R5f uca=true sbe=true barracks_first=false\n"
            "autoplay-match: timeout at tick 7200\n")


def shot_window(tick=600, enabled=True, full=2, target=3, passes=1,
                projected=8, builds=1, indexed=8):
    return (f"[INFO] auto play: p1_shot_projection tick={tick} samples=600 "
            f"enabled={str(enabled).lower()} full_queries={full} target_queries={target} "
            f"projection_passes={passes} projected_rows={projected} "
            f"index_builds={builds} indexed_rows={indexed}\n")


def perimeter_window(tick=600, enabled=True, queries=9, hits=6, scans=3,
                     bypass=0, offsets=48, emitted=24, stores=3, stored=24):
    return (f"[INFO] auto play: p1_perimeter_projection tick={tick} samples=600 "
            f"enabled={str(enabled).lower()} queries={queries} hits={hits} scans={scans} "
            f"bypasses={bypass} offsets={offsets} emitted_rows={emitted} "
            f"stores={stores} stored_rows={stored}\n")


def perimeter_trial(mode, profile="Vera", throughput=False):
    text = native(profile)
    if not throughput:
        text += window(600,100,100,[600]+[0]*10)
        text += perimeter_window() if mode == "on" else perimeter_window(
            enabled=False,hits=0,scans=9,offsets=144,emitted=72,stores=0,stored=0)
    row = probe.inspect(text, CASE, CONFIG, profile, "R5f",
                        "throughput" if throughput else "profile", 0, False, None, mode)
    row.update(seed=CASE["seed"], perimeter_cache=mode, shot_cache=None, cache_on=True,
               process_tick_per_second=100)
    return row


def spatial_window(tick=600, enabled=True, queries=9, columns=5,
                   seeks=14, entries=40, selected=30, candidates=60):
    return (f"[INFO] auto play: p1_spatial_range tick={tick} samples=600 "
            f"enabled={str(enabled).lower()} queries={queries} column_queries={columns} "
            f"range_seeks={seeks} bucket_entries={entries} selected_buckets={selected} "
            f"candidate_rows={candidates}\n")


def spatial_trial(mode, profile="Vera", throughput=False):
    text = native(profile)
    if not throughput:
        text += window(600,100,100,[600]+[0]*10)
        text += spatial_window() if mode == "on" else spatial_window(
            enabled=False,columns=0,seeks=9,entries=240)
    row = probe.inspect(text, CASE, CONFIG, profile, "R5f",
                        "throughput" if throughput else "profile", 0, False,
                        spatial_range=mode)
    row.update(seed=CASE["seed"], spatial_range=mode, shot_cache=None,
               perimeter_cache=None, cache_on=True, process_tick_per_second=100)
    return row


def route_window(tick=600, enabled=True, searches=2, queries=100,
                 evaluations=30, hits=70, allocations=2, cells=960):
    return (f"[INFO] auto play: p1_route_memo tick={tick} samples=600 "
            f"enabled={str(enabled).lower()} searches={searches} queries={queries} "
            f"evaluations={evaluations} hits={hits} allocations={allocations} "
            f"allocated_cells={cells}\n")


def route_trial(mode, profile="Vera", throughput=False):
    text = native(profile)
    if not throughput:
        text += window(600,100,100,[600]+[0]*10)
        text += route_window() if mode == "on" else route_window(
            enabled=False,evaluations=100,hits=0,allocations=0,cells=0)
    row = probe.inspect(text, CASE, CONFIG, profile, "R5f",
                        "throughput" if throughput else "profile", 0, False,
                        route_memo=mode)
    row.update(seed=CASE["seed"], route_memo=mode, shot_cache=None,
               perimeter_cache=None, spatial_range=None, cache_on=True,
               process_tick_per_second=100)
    return row


class RouteMemoTests(unittest.TestCase):
    def test_route_stats_and_actual_switch(self):
        text = window(600,100,100,[600]+[0]*10)+route_window()
        stats = probe.route_timing(text,probe.timing(text),"on")
        self.assertEqual(stats["hits"],70)
        self.assertEqual(stats["allocated_cells"],960)
        with self.assertRaises(ValueError):
            probe.route_timing(text,probe.timing(text),"off")

    def test_route_stats_reject_invalid_and_accept_zero_queries(self):
        text = window(600,100,100,[600]+[0]*10)
        for line in (route_window(hits=71),route_window(allocations=3),
                     route_window(cells=131073),route_window(cells=29),
                     route_window(enabled=False),route_window(searches=0)):
            with self.assertRaises(ValueError):
                probe.route_timing(text+line,probe.timing(text+line),None)
        zero = route_window(searches=2,queries=0,evaluations=0,hits=0,allocations=0,cells=0)
        self.assertEqual(probe.route_timing(text+zero,probe.timing(text+zero),"on")["searches"],2)

    def test_route_stats_require_complete_windows(self):
        text = window(600,100,100,[600]+[0]*10)
        self.assertIsNone(probe.route_timing(text,probe.timing(text),None))
        for line in ("",route_window(tick=1200),route_window()+route_window(),
                     route_window().replace("allocated_cells=960","allocated_cells=960x")):
            with self.assertRaises(ValueError):
                probe.route_timing(text+line,probe.timing(text+line),"on")

    def test_route_ab_savings_and_context(self):
        rows = [route_trial("on"),route_trial("off")]
        pair = probe.route_ab_results(rows)[0]
        self.assertTrue(pair["valid"],pair)
        self.assertTrue(pair["actual_mode_verified"])
        self.assertTrue(pair["exercised"])
        self.assertEqual(pair["evaluations_saved"],70)
        self.assertEqual(pair["memo_payload_bytes"],960)
        rows[0]["spatial_range"]="on"
        self.assertFalse(probe.route_ab_results(rows)[0]["valid"])
        rows[0]["spatial_range"]=None
        rows[0]["timing"]["route_memo"]["queries"]+=1
        self.assertFalse(probe.route_ab_results(rows)[0]["valid"])

    def test_route_ab_no_hits_and_throughput(self):
        rows = [route_trial("on"),route_trial("off")]
        rows[0]["timing"]["route_memo"].update(hits=0,evaluations=100)
        pair = probe.route_ab_results(rows)[0]
        self.assertTrue(pair["valid"])
        self.assertFalse(pair["exercised"])
        pair = probe.route_ab_results([route_trial("on",throughput=True),
                                       route_trial("off",throughput=True)])[0]
        self.assertTrue(pair["valid"])
        self.assertFalse(pair["actual_mode_verified"])

    def test_route_legacy_binary_and_throughput_protocol(self):
        text = native()+window(600,100,100,[600]+[0]*10)
        self.assertEqual(probe.inspect(text,CASE,CONFIG,"Vera","R5f","profile",0,False)["status"],"pass")
        self.assertEqual(probe.inspect(text,CASE,CONFIG,"Vera","R5f","profile",0,False,
                                       route_memo="off")["status"],"fail")
        self.assertEqual(probe.inspect(native()+route_window(),CASE,CONFIG,"Vera","R5f",
                                       "throughput",0,False)["status"],"fail")

    def test_route_cli_single_factor(self):
        with TemporaryDirectory() as temp:
            root = Path(temp)
            binary = root/"match"
            binary.write_bytes(b"mock binary")
            output = root/"out"
            calls = []
            def trial(binary,ra2,out,case,config,profile,batch,mode,cache_on,label,env,
                      shot,perimeter,spatial,route_memo):
                calls.append((profile,shot,perimeter,spatial,route_memo))
                self.assertEqual(env["AUTOPLAY_P1_ROUTE_MEMO"],"1" if route_memo=="on" else "0")
                row = route_trial(route_memo,profile)
                row.update(label=label,shot_cache=shot,perimeter_cache=perimeter,
                           spatial_range=spatial,cache_on=cache_on)
                return row
            args = ["--manifest",str(write_profile_manifest(root)),"--binary",str(binary),"--ra2-dir",str(root),"--out",str(output),
                    "--seed","20866","--shot-cache","off","--perimeter-cache","off",
                    "--spatial-range","off","--route-memo","ab"]
            with patch.object(probe,"source_receipt",return_value={"source_head":"fixture"}), \
                 patch.object(bench,"input_fingerprint",return_value={}), \
                 patch.object(probe,"run_one",side_effect=trial):
                self.assertEqual(probe.main(args),0)
            self.assertEqual(set(calls),{(p,"off","off","off",m)
                                        for p in ("Original","Vera") for m in ("on","off")})
            self.assertEqual(len(calls),4)
            with self.assertRaises(SystemExit):
                probe.main(args+["--spatial-range","ab"])


class SpatialRangeTests(unittest.TestCase):
    def test_spatial_aggregate_and_actual_switch(self):
        text = window(600,100,100,[600]+[0]*10) + spatial_window()
        stats = probe.spatial_timing(text,probe.timing(text),"on")
        self.assertEqual(stats["bucket_entries"],40)
        self.assertEqual(stats["column_queries"],5)
        with self.assertRaises(ValueError):
            probe.spatial_timing(text,probe.timing(text),"off")

    def test_spatial_missing_duplicate_and_malformed_windows_rejected(self):
        text = window(600,100,100,[600]+[0]*10)
        self.assertIsNone(probe.spatial_timing(text,probe.timing(text),None))
        for line in ("",spatial_window(tick=1200),
                     spatial_window()+spatial_window(),
                     spatial_window().replace("candidate_rows=60","candidate_rows=60x")):
            with self.assertRaises(ValueError):
                probe.spatial_timing(text+line,probe.timing(text+line),"on")

    def test_spatial_count_constraints(self):
        text = window(600,100,100,[600]+[0]*10)
        for line in (spatial_window(columns=10),spatial_window(seeks=8),
                     spatial_window(seeks=165),spatial_window(entries=29),
                     spatial_window(candidates=29),spatial_window(enabled=False),
                     spatial_window(queries=0,columns=0,seeks=0)):
            with self.assertRaises(ValueError):
                probe.spatial_timing(text+line,probe.timing(text+line),None)
        zero = spatial_window(queries=0,columns=0,seeks=0,entries=0,selected=0,candidates=0)
        self.assertEqual(probe.spatial_timing(text+zero,probe.timing(text+zero),"on")["queries"],0)

    def test_spatial_ab_reports_entries_and_additional_seeks(self):
        rows = [spatial_trial("on"),spatial_trial("off")]
        pair = probe.spatial_ab_results(rows)[0]
        self.assertTrue(pair["valid"],pair)
        self.assertTrue(pair["actual_mode_verified"])
        self.assertTrue(pair["exercised"])
        self.assertEqual(pair["bucket_entries_saved"],200)
        self.assertEqual(pair["additional_range_seeks"],5)
        rows[0]["timing"]["spatial_range"]["candidate_rows"] += 1
        self.assertFalse(probe.spatial_ab_results(rows)[0]["valid"])

    def test_spatial_ab_requires_context_and_does_not_call_zero_work_exercised(self):
        rows = [spatial_trial("on"),spatial_trial("off")]
        self.assertFalse(probe.spatial_ab_results(rows[:1])[0]["valid"])
        rows[1]["shot_cache"] = "on"
        self.assertFalse(probe.spatial_ab_results(rows)[0]["valid"])
        rows[1]["shot_cache"] = None
        rows[0]["timing"]["spatial_range"].update(column_queries=0,range_seeks=9,
                                                 bucket_entries=240)
        pair = probe.spatial_ab_results(rows)[0]
        self.assertTrue(pair["valid"],pair)
        self.assertFalse(pair["exercised"])

    def test_spatial_throughput_scope_and_old_binary_compatibility(self):
        rows = [spatial_trial("on",throughput=True),spatial_trial("off",throughput=True)]
        pair = probe.spatial_ab_results(rows)[0]
        self.assertTrue(pair["valid"])
        self.assertFalse(pair["actual_mode_verified"])
        text = native()+window(600,100,100,[600]+[0]*10)
        self.assertEqual(probe.inspect(text,CASE,CONFIG,"Vera","R5f","profile",0,False)["status"],"pass")
        self.assertEqual(probe.inspect(text,CASE,CONFIG,"Vera","R5f","profile",0,False,
                                       spatial_range="off")["status"],"fail")
        self.assertEqual(probe.inspect(native()+"auto play: p1_spatial_range bad\n",
                                       CASE,CONFIG,"Vera","R5f","throughput",0,False)["status"],"fail")

    def test_spatial_cli_single_factor(self):
        with TemporaryDirectory() as temp:
            root = Path(temp)
            binary = root/"match"
            binary.write_bytes(b"mock binary, not a native build")
            output = root/"out"
            calls = []
            def trial(binary,ra2,out,case,config,profile,batch,mode,cache_on,label,env,
                      shot,perimeter,spatial,route_memo):
                calls.append((profile,shot,perimeter,spatial,
                              env["AUTOPLAY_P1_SPATIAL_RANGE"]))
                self.assertEqual(env["AUTOPLAY_P1_SHOT_CACHE"],"0")
                self.assertEqual(env["AUTOPLAY_P1_PERIMETER_CACHE"],"0")
                row = spatial_trial(spatial,profile)
                row.update(label=label,shot_cache=shot,perimeter_cache=perimeter,cache_on=cache_on)
                return row
            args = ["--manifest",str(write_profile_manifest(root)),"--binary",str(binary),"--ra2-dir",str(root),"--out",str(output),
                    "--seed","20866","--shot-cache","off","--perimeter-cache","off",
                    "--spatial-range","ab"]
            with patch.object(probe,"source_receipt",return_value={"source_head":"fixture"}), \
                 patch.object(bench,"input_fingerprint",return_value={}), \
                 patch.object(probe,"run_one",side_effect=trial):
                self.assertEqual(probe.main(args),0)
            self.assertEqual(set(calls),{(p,"off","off",m,"1" if m=="on" else "0")
                                        for p in ("Original","Vera") for m in ("on","off")})
            self.assertEqual(len(calls),4)
            self.assertTrue((output/"summary.json").is_file())
            with self.assertRaises(SystemExit):
                probe.main(args+["--shot-cache","ab"])


class ProfileProbeTests(unittest.TestCase):
    def test_perimeter_aggregates_and_checks_switch(self):
        text = window(600,100,100,[600]+[0]*10)+perimeter_window()
        result = probe.perimeter_timing(text,probe.timing(text),"on")
        self.assertEqual(result["hits"],6)
        self.assertEqual(result["offsets"],48)
        with self.assertRaises(ValueError):
            probe.perimeter_timing(text,probe.timing(text),"off")

    def test_perimeter_missing_or_malformed_windows_rejected(self):
        text = window(600,100,100,[600]+[0]*10)
        self.assertIsNone(probe.perimeter_timing(text,probe.timing(text),None))
        for line in ("",perimeter_window(tick=1200),
                     perimeter_window()+perimeter_window(),
                     perimeter_window()+"auto play: p1_perimeter_projection bad\n"):
            with self.assertRaises(ValueError):
                probe.perimeter_timing(text+line,probe.timing(text+line),"on")

    def test_perimeter_counts_and_capacity_are_validated(self):
        text = window(600,100,100,[600]+[0]*10)
        invalid = (perimeter_window(queries=10),
                   perimeter_window(stores=4),
                   perimeter_window(stored=25),
                   perimeter_window(offsets=23),
                   perimeter_window(bypass=1),
                   perimeter_window(enabled=False),
                   perimeter_window(queries=400000,hits=0,scans=400000,stores=400000),
                   perimeter_window(queries=1,hits=0,scans=1,stores=1,
                                    offsets=10000000,emitted=10000000,stored=10000000))
        for line in invalid:
            with self.assertRaises(ValueError):
                probe.perimeter_timing(text+line,probe.timing(text+line),None)

    def test_perimeter_bypass_and_empty_cache_are_valid(self):
        text = window(600,100,100,[600]+[0]*10)
        for line in (perimeter_window(bypass=1,stores=2,stored=16),
                     perimeter_window(queries=0,hits=0,scans=0,offsets=0,
                                      emitted=0,stores=0,stored=0)):
            result = probe.perimeter_timing(text+line,probe.timing(text+line),"on")
            self.assertTrue(result["enabled"])

    def test_perimeter_profile_ab_reports_work_not_speed_claim(self):
        rows = [perimeter_trial("on"),perimeter_trial("off")]
        self.assertTrue(all(r["status"]=="pass" for r in rows), rows)
        pair = probe.perimeter_ab_results(rows)[0]
        self.assertTrue(pair["valid"],pair)
        self.assertTrue(pair["actual_mode_verified"])
        self.assertTrue(pair["exercised"])
        self.assertEqual(pair["scans_saved"],6)
        self.assertEqual(pair["offsets_saved"],96)
        rows[1]["timing"]["perimeter_projection"]["queries"]+=1
        self.assertFalse(probe.perimeter_ab_results(rows)[0]["valid"])

    def test_perimeter_ab_rejects_changed_context_or_missing_mode(self):
        rows = [perimeter_trial("on"),perimeter_trial("off")]
        self.assertFalse(probe.perimeter_ab_results(rows[:1])[0]["valid"])
        rows[1]["shot_cache"]="on"
        self.assertFalse(probe.perimeter_ab_results(rows)[0]["valid"])
        rows[1]["shot_cache"]=None
        rows[0]["timing"]=None
        self.assertFalse(probe.perimeter_ab_results(rows)[0]["valid"])

    def test_perimeter_throughput_does_not_claim_actual_mode_verified(self):
        pair = probe.perimeter_ab_results(
            [perimeter_trial("on",throughput=True),perimeter_trial("off",throughput=True)])[0]
        self.assertTrue(pair["valid"],pair)
        self.assertFalse(pair["actual_mode_verified"])
        self.assertNotIn("offsets_saved",pair)

    def test_perimeter_old_binary_compatible_only_without_explicit_mode(self):
        text = native()+window(600,100,100,[600]+[0]*10)
        self.assertEqual(probe.inspect(text,CASE,CONFIG,"Vera","R5f","profile",0,False)["status"],"pass")
        self.assertEqual(probe.inspect(text,CASE,CONFIG,"Vera","R5f","profile",0,False,
                                       perimeter_cache="off")["status"],"fail")
        self.assertEqual(probe.inspect(native()+perimeter_window(),CASE,CONFIG,
                                       "Vera","R5f","throughput",0,False)["status"],"fail")

    def test_perimeter_cli_isolates_one_factor_and_preserves_other_switches(self):
        with TemporaryDirectory() as temp:
            root = Path(temp)
            binary = root/"match"
            binary.write_bytes(b"mock binary, not a native build")
            output = root/"out"
            calls = []
            def trial(binary,ra2,out,case,config,profile,batch,mode,cache_on,label,env,shot,perimeter,spatial,route_memo):
                self.assertIsNone(spatial)
                calls.append((profile,shot,perimeter,env["AUTOPLAY_P1_SHOT_CACHE"],
                              env["AUTOPLAY_P1_PERIMETER_CACHE"]))
                row = perimeter_trial(perimeter,profile)
                row.update(label=label,shot_cache=shot,cache_on=cache_on)
                return row
            with patch.object(probe,"source_receipt",return_value={"source_head":"fixture"}), \
                 patch.object(bench,"input_fingerprint",return_value={}), \
                 patch.object(probe,"run_one",side_effect=trial):
                code = probe.main(["--manifest",str(write_profile_manifest(root)),"--binary",str(binary),"--ra2-dir",str(root),
                                   "--out",str(output),"--seed","20866",
                                   "--shot-cache","off","--perimeter-cache","ab"])
            self.assertEqual(code,0)
            self.assertEqual(set(calls),{(p,"off",m,"0","1" if m=="on" else "0")
                                        for p in ("Original","Vera") for m in ("on","off")})
            self.assertEqual(len(calls),4)
            self.assertTrue((output/"summary.json").is_file())

    def test_shot_cache_aggregates_work_and_checks_actual_mode(self):
        text = window(600, 100, 100, [600]+[0]*10) + shot_window()
        stats = probe.shot_timing(text, probe.timing(text), "on")
        self.assertEqual(stats["projection_passes"], 1)
        self.assertEqual(stats["projected_rows"], 8)
        self.assertTrue(stats["enabled"])
        with self.assertRaises(ValueError):
            probe.shot_timing(text, probe.timing(text), "off")

    def test_shot_cache_off_must_not_materialize_index(self):
        text = window(600, 100, 100, [600]+[0]*10)
        bad = text + shot_window(enabled=False, passes=5, projected=40)
        with self.assertRaises(ValueError):
            probe.shot_timing(bad, probe.timing(bad), "off")
        good = text + shot_window(enabled=False, passes=5, projected=40, builds=0, indexed=0)
        self.assertEqual(probe.shot_timing(good, probe.timing(good), "off")["projected_rows"], 40)

    def test_shot_cache_bound_is_checked(self):
        text = window(600, 100, 100, [600]+[0]*10)
        for log in (shot_window(full=700, target=0, passes=601, builds=0, indexed=0),
                    shot_window(builds=2),
                    shot_window(indexed=9),
                    shot_window(passes=0)):
            with self.assertRaises(ValueError):
                probe.shot_timing(text+log, probe.timing(text+log), "on")

    def test_explicit_shot_mode_requires_complete_receipts(self):
        text = native() + window(600, 100, 100, [600]+[0]*10)
        old_binary = probe.inspect(text, CASE, CONFIG, "Vera", "R5f", "profile", 0, False)
        self.assertEqual(old_binary["status"], "pass")
        self.assertEqual(probe.inspect(text, CASE, CONFIG, "Vera", "R5f", "profile", 0, False,
                                       "on")["status"], "fail")
        two = text + window(1200, 100, 100, [600]+[0]*10) + shot_window()
        self.assertEqual(probe.inspect(two, CASE, CONFIG, "Vera", "R5f", "profile", 0, False,
                                       "on")["status"], "fail")

    def test_ab_requires_matching_census_and_work(self):
        rows = []
        for mode in ("on", "off"):
            line = shot_window() if mode == "on" else shot_window(
                enabled=False, passes=5, projected=40, builds=0, indexed=0)
            text = native() + window(600, 100, 100, [600]+[0]*10) + line
            row = probe.inspect(text, CASE, CONFIG, "Vera", "R5f", "profile", 0, False, mode)
            row.update(seed=CASE["seed"], shot_cache=mode, process_tick_per_second=100)
            rows.append(row)
        pair = probe.shot_ab_results(rows)[0]
        self.assertTrue(pair["valid"], pair)
        self.assertEqual(pair["projected_rows_saved"], 32)
        self.assertEqual(pair["projection_passes_saved"], 4)
        rows[1]["census"] = []
        self.assertFalse(probe.shot_ab_results(rows)[0]["valid"])

    def test_ab_rejects_missing_condition(self):
        row = dict(seed=CASE["seed"], requested_profile="Vera", shot_cache="on")
        self.assertFalse(probe.shot_ab_results([row])[0]["valid"])

    def test_ab_rejects_query_count_mismatch(self):
        rows = []
        for mode in ("on", "off"):
            line = shot_window() if mode == "on" else shot_window(
                enabled=False, target=4, passes=6, projected=48, builds=0, indexed=0)
            text = native() + window(600, 100, 100, [600]+[0]*10) + line
            row = probe.inspect(text, CASE, CONFIG, "Vera", "R5f", "profile", 0, False, mode)
            row.update(seed=CASE["seed"], shot_cache=mode, process_tick_per_second=100)
            rows.append(row)
        self.assertFalse(probe.shot_ab_results(rows)[0]["valid"])

    def test_aggregate_histogram_not_mean_of_percentiles(self):
        first = window(600, 100, 100, [600]+[0]*10)
        second = window(1200, 500, 2000, [0,0,540,0,60]+[0]*6)
        r = probe.timing(first+second)
        self.assertEqual(r["samples"], 1200)
        self.assertEqual(r["mean_us_approx"], 300)
        self.assertEqual(r["p95_upper_us"], 500)
        self.assertEqual(r["peak_us"], 2000)
        self.assertEqual(r["memo"]["native_fire"]["hits"], 6)
        self.assertAlmostEqual(r["memo"]["native_fire"]["hit_rate"], .6)

    def test_missing_window_rejected(self):
        text = window(600, 100, 100, [600]+[0]*10)
        with self.assertRaises(ValueError):
            probe.timing(text.split("[INFO] auto play: stable_u13_cache")[0])

    def test_duplicate_window_rejected(self):
        text = window(600, 100, 100, [600]+[0]*10)
        with self.assertRaises(ValueError):
            probe.timing(text+text)

    def test_wrong_profile_fails_even_with_normal_terminal(self):
        row = probe.inspect(native("Original"), CASE, CONFIG, "Vera", "R5f", "throughput", 0, False)
        self.assertEqual(row["status"], "fail")

    def test_correct_profile_passes_without_instrumentation(self):
        row = probe.inspect(native(), CASE, CONFIG, "Vera", "R5f", "throughput", 0, False)
        self.assertEqual(row["status"], "pass", row["errors"])

    def test_instrumentation_required_when_enabled(self):
        row = probe.inspect(native(), CASE, CONFIG, "Vera", "R5f", "profile", 0, False)
        self.assertEqual(row["status"], "fail")

    def test_instrumentation_not_allowed_in_throughput(self):
        text = native()+window(600, 100, 100, [600]+[0]*10)
        row = probe.inspect(text, CASE, CONFIG, "Vera", "R5f", "throughput", 0, False)
        self.assertEqual(row["status"], "fail")

    def test_native_timeout_is_not_program_failure(self):
        text = native()+window(600, 100, 100, [600]+[0]*10)
        row = probe.inspect(text, CASE, CONFIG, "Vera", "R5f", "profile", 0, False)
        self.assertEqual(row["status"], "pass", row["errors"])
        self.assertEqual(row["outcome"], "timeout")

    def test_wall_cap_is_not_completed_probe(self):
        row = probe.inspect(native(), CASE, CONFIG, "Vera", "R5f", "throughput", None, True)
        self.assertEqual(row["status"], "fail")

    def test_rules_mismatch_invalidates_pair(self):
        rows = []
        for profile, rules in (("Original", "0123456789abcdef"), ("Vera", "1123456789abcdef")):
            r = probe.inspect(native(profile, rules), CASE, CONFIG, profile, "R5f", "throughput", 0, False)
            r.update(seed=CASE["seed"], label="candidate")
            rows.append(r)
        self.assertFalse(probe.pair_results(rows)[0]["valid"])

    def test_speed_mismatch_invalidates_pair(self):
        rows = []
        for profile, speed in (("Original", 1), ("Vera", 2)):
            text = native(profile).replace("game_speed=1", f"game_speed={speed}")
            r = probe.inspect(text, CASE, CONFIG, profile, "R5f", "throughput", 0, False)
            r.update(seed=CASE["seed"], label="candidate")
            rows.append(r)
        self.assertFalse(probe.pair_results(rows)[0]["valid"])

    def test_overflow_bucket_is_not_finite(self):
        self.assertEqual(probe.percentile95([0]*10+[600]), "over64000")

    def test_malformed_histogram_is_rejected(self):
        text = window(600, 100, 100, [600]+[0]*10)
        with self.assertRaises(ValueError):
            probe.timing(text.replace("buckets=[600,", "buckets=[599,"))

    def test_bypass_cannot_exceed_misses(self):
        text = window(600, 100, 100, [600]+[0]*10)
        with self.assertRaises(ValueError):
            probe.timing(text.replace("native_fire=3/2/1", "native_fire=3/2/3"))


if __name__ == "__main__":
    unittest.main()
