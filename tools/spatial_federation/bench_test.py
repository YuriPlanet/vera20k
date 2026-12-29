"""Offline unit tests for tools.spatial_federation.bench (no Cargo/native runs)."""
import contextlib
import copy
import csv
import hashlib
import io
import json
import tempfile
import unittest
from pathlib import Path

from tools.spatial_federation import bench
from tools.spatial_federation.bench import (
    DEFAULT_POLICY, Frame, Policy, Profile, ProfileFormatError,
    ProfileMissingError, ProfileValidationError, SCHEMA,
)


def make_metadata(mode="ordinary"):
    return {
        "schema": SCHEMA,
        "profile_id": f"{mode}-repeat-0",
        "mode": mode,
        "created_at": "2026-12-29T00:00:00Z",
        "build": {
            "revision": "c7d5fe380d434579f9d87673b5fc0f3634c3fb17",
            "lock_sha256": "a" * 64,
            "binary_sha256": "b" * 64,
            "release_flags": ["opt-level=3", "lto=thin"],
            "toolchain": {
                "rustc": "rustc 1.99.1",
                "cargo": "cargo 1.99.1",
                "target": "x86_64-pc-windows-msvc",
                "profile": "release",
            },
        },
        "hardware": {
            "cpu_model": "Fixture CPU",
            "physical_cores": 8,
            "logical_cpus": 16,
            "memory_bytes": 32 * 1024 ** 3,
            "os": "Windows 11 fixture",
        },
        "map": {"name": "fixture.map", "sha256": "c" * 64, "width": 512, "height": 512},
        "seed": 24301,
        "rules": {"name": "retail", "sha256": "d" * 64},
        "commands": {"sha256": "e" * 64, "count": 1200},
        "rng_policy": "separated_turn_stream",
        "ai_difficulty": "hard",
        "cpu_budget": {
            "logical_cpus": 16,
            "max_threads": 4,
            "affinity": "0-15",
            "cache_policy": "warm",
        },
        "execution": {
            "worker_threads": 1,
            "pacing": "real_paced",
            "target_tps": 45,
            "warmup_committed_frames": 300,
            "warmup_note": "predeclared stable fixture state",
            "snapshot": "disabled",
            "network": "disabled",
            "trace": "minimal",
        },
        "workload": {
            "name": "cluster_combat",
            "seat_count": 8,
            "activity": {
                "active_units": 20000,
                "eligible": 20000,
                "logic_visited": 20000,
                "meaningful_active": 20000,
                "moving": 6000,
                "attacking": 5000,
                "mining": 4000,
                "producing": 5000,
                "structures": 600,
                "projectiles": 1500,
                "dead": 0,
                "limbo": 0,
                "dummy": 0,
                "static": 0,
                "synthetic": 0,
            },
        },
    }


def set_path(obj, dotted, value):
    parts = dotted.split(".")
    target = obj
    for part in parts[:-1]:
        target = target[part]
    if parts[-1] not in target:
        raise KeyError(dotted)
    target[parts[-1]] = value


def delete_path(obj, dotted):
    parts = dotted.split(".")
    target = obj
    for part in parts[:-1]:
        target = target[part]
    del target[parts[-1]]


def make_frames(tick_ns, spacing_ns, count=3000, repeat=0, start_frame=301, phase_ns=None):
    if phase_ns is None:
        phase_ns = {"movement": tick_ns // 2, "combat": tick_ns - tick_ns // 2}
    base = repeat * 500_000_000_000
    frames = []
    for index in range(count):
        frames.append(Frame(
            frame=start_frame + index,
            committed=True,
            wall_start_ns=base + index * spacing_ns,
            native_tick_wall_ns=tick_ns,
            phase_ns=dict(phase_ns),
            cpu_percent=750.0,
            rss_bytes=2 * 1024 ** 3,
        ))
    return frames


def make_profile(mode="ordinary", tick_ns=15_000_000, spacing_ns=21_000_000,
                 count=3000, repeat=0, metadata=None, frames=None, source=None,
                 profile_id=None):
    if metadata is None:
        metadata = make_metadata(mode)
        metadata["profile_id"] = profile_id or f"{mode}-repeat-{repeat}"
    else:
        metadata = copy.deepcopy(metadata)
        if profile_id is not None:
            metadata["profile_id"] = profile_id
    if frames is None:
        frames = make_frames(tick_ns, spacing_ns, count=count, repeat=repeat)
    if source is None:
        source = f"/fixture/{mode}-repeat-{repeat}.jsonl"
    digest = hashlib.sha256(f"{source}|{metadata.get('profile_id')}|{repeat}".encode()).hexdigest()
    return Profile(metadata=metadata, frames=frames, fmt="jsonl", source=source,
                   file_sha256=digest)


def clone_profile(profile, metadata=None, frames=None, profile_id=None, source=None,
                  file_sha256=None):
    meta = copy.deepcopy(profile.metadata if metadata is None else metadata)
    if profile_id is not None:
        meta["profile_id"] = profile_id
    return Profile(
        metadata=meta,
        frames=list(profile.frames) if frames is None else list(frames),
        fmt=profile.fmt,
        source=profile.source if source is None else source,
        file_sha256=profile.file_sha256 if file_sha256 is None else file_sha256,
    )


def make_point_profiles(mode, tick_ns, spacing_ns, repeats=3, count=3000):
    return [make_profile(mode=mode, tick_ns=tick_ns, spacing_ns=spacing_ns,
                         count=count, repeat=repeat) for repeat in range(repeats)]


_BASE_GROUPS = None


def base_groups():
    global _BASE_GROUPS
    if _BASE_GROUPS is None:
        _BASE_GROUPS = {
            "ordinary": make_point_profiles("ordinary", 25_000_000, 28_000_000),
            "regional_serial": make_point_profiles("regional_serial", 20_000_000, 21_000_000),
            "regional_parallel": make_point_profiles("regional_parallel", 10_000_000, 21_000_000),
        }
    return _BASE_GROUPS


def frame_record(frame):
    return {
        "record": "frame",
        "frame": frame.frame,
        "committed": frame.committed,
        "wall_start_ns": frame.wall_start_ns,
        "native_tick_wall_ns": frame.native_tick_wall_ns,
        "phase_ns": frame.phase_ns,
        "cpu_percent": frame.cpu_percent,
        "rss_bytes": frame.rss_bytes,
        "correctness_ok": frame.correctness_ok,
        "error": frame.error,
    }


def write_jsonl(path, metadata, frames):
    lines = [json.dumps({"record": "run", "metadata": metadata}, separators=(",", ":"))]
    lines.extend(json.dumps(frame_record(frame), separators=(",", ":")) for frame in frames)
    Path(path).write_text("\n".join(lines) + "\n", encoding="utf-8")


def write_csv(path, metadata, frames):
    with Path(path).open("w", newline="", encoding="utf-8") as handle:
        writer = csv.DictWriter(handle, fieldnames=bench.CSV_COLUMNS)
        writer.writeheader()
        writer.writerow({
            "record": "run", "metadata": json.dumps(metadata, separators=(",", ":")),
            "frame": "", "committed": "", "wall_start_ns": "", "native_tick_wall_ns": "",
            "phase_ns": "", "cpu_percent": "", "rss_bytes": "", "error": "",
            "correctness_ok": "",
        })
        for frame in frames:
            writer.writerow({
                "record": "frame", "metadata": "", "frame": str(frame.frame),
                "committed": "true" if frame.committed else "false",
                "wall_start_ns": str(frame.wall_start_ns),
                "native_tick_wall_ns": str(frame.native_tick_wall_ns),
                "phase_ns": json.dumps(frame.phase_ns, separators=(",", ":")),
                "cpu_percent": repr(float(frame.cpu_percent)),
                "rss_bytes": str(frame.rss_bytes),
                "error": frame.error or "",
                "correctness_ok": "" if frame.correctness_ok else "false",
            })


class StatisticsTests(unittest.TestCase):
    def test_percentile_linear_interpolation(self):
        values = [1.0, 2.0, 3.0, 4.0]
        self.assertAlmostEqual(bench.percentile(values, 0.0), 1.0)
        self.assertAlmostEqual(bench.percentile(values, 0.5), 2.5)
        self.assertAlmostEqual(bench.percentile(values, 0.95), 3.85)
        self.assertAlmostEqual(bench.percentile(values, 0.99), 3.97)
        self.assertAlmostEqual(bench.percentile(values, 1.0), 4.0)
        self.assertEqual(bench.percentile([7.0], 0.5), 7.0)
        with self.assertRaises(ValueError):
            bench.percentile([], 0.5)

    def test_summary_stats_with_duplicate_values(self):
        stats = bench.summary_stats([5, 5, 5, 5])
        self.assertEqual(stats["count"], 4)
        for key in ("min", "p50", "p95", "p99", "max", "mean"):
            self.assertEqual(stats[key], 5.0)

    def test_compute_metrics_phases_tps_wall_compute_cpu_rss(self):
        frames = make_frames(10_000_000, 20_000_000, count=4,
                             phase_ns={"movement": 4_000_000, "combat": 5_000_000})
        metrics = bench.compute_metrics([frames])
        self.assertEqual(metrics["frames"], 4)
        self.assertEqual(metrics["committed_frames"], 4)
        self.assertEqual(metrics["tick_wall_ms"]["p50"], 10.0)
        self.assertEqual(metrics["tick_wall_ms"]["p95"], 10.0)
        self.assertEqual(metrics["tick_wall_ms"]["p99"], 10.0)
        self.assertEqual(metrics["tick_wall_ms"]["max"], 10.0)
        # 4 frames, spacing 20ms, tick 10ms: wall span 70ms; compute sum 40ms.
        self.assertAlmostEqual(metrics["wall_tps"], round(4e9 / 70_000_000, 6))
        self.assertAlmostEqual(metrics["compute_tps"], 100.0)
        self.assertAlmostEqual(metrics["wall_to_compute_ratio"], 1.75)
        self.assertEqual(metrics["overrun"]["count"], 0)
        self.assertEqual(metrics["overrun"]["ratio"], 0.0)
        self.assertAlmostEqual(metrics["overrun"]["budget_ms"], 22.222222)
        self.assertEqual(metrics["phases"]["movement"]["p50"], 4.0)
        self.assertEqual(metrics["phases"]["combat"]["p50"], 5.0)
        self.assertAlmostEqual(metrics["phases"]["movement"]["share_of_tick"], 0.4)
        self.assertEqual(metrics["phases"]["combat"]["share_of_tick"], 0.5)
        self.assertEqual(metrics["cpu_percent"]["p50"], 750.0)
        self.assertEqual(metrics["rss_bytes"]["p50"], float(2 * 1024 ** 3))
        self.assertEqual(metrics["rss_mib_max"], 2048.0)

    def test_compute_metrics_percentiles_and_overrun_from_actual_frames(self):
        phase = {"p": 1}
        frames = [
            Frame(1, True, 0, 10_000_000, {"p": 10_000_000}, 100.0, 1024),
            Frame(2, True, 50_000_000, 20_000_000, {"p": 20_000_000}, 100.0, 1024),
            Frame(3, True, 100_000_000, 30_000_000, {"p": 30_000_000}, 100.0, 2048),
            Frame(4, True, 150_000_000, 40_000_000, {"p": 40_000_000}, 100.0, 2048),
        ]
        metrics = bench.compute_metrics([frames])
        self.assertAlmostEqual(metrics["tick_wall_ms"]["p50"], 25.0)
        self.assertAlmostEqual(metrics["tick_wall_ms"]["p95"], 38.5)
        self.assertAlmostEqual(metrics["tick_wall_ms"]["p99"], 39.7)
        self.assertEqual(metrics["tick_wall_ms"]["max"], 40.0)
        self.assertEqual(metrics["overrun"]["count"], 2)
        self.assertEqual(metrics["overrun"]["ratio"], 0.5)
        self.assertAlmostEqual(metrics["compute_tps"], 40.0)
        self.assertAlmostEqual(metrics["wall_tps"], round(4e9 / 190_000_000, 6))
        self.assertAlmostEqual(metrics["wall_to_compute_ratio"], 1.9)
        boundary = [
            Frame(1, True, 0, 22_222_222, {"p": 22_222_222}, 1.0, 1),
            Frame(2, True, 30_000_000, 22_222_223, {"p": 22_222_223}, 1.0, 1),
        ]
        self.assertEqual(bench.compute_metrics([boundary])["overrun"]["count"], 1)

    def test_stats_reject_empty_and_nonpositive_inputs(self):
        with self.assertRaises(ValueError):
            bench.summary_stats([])
        with self.assertRaises(ValueError):
            bench.compute_metrics([])
        with self.assertRaises(ValueError):
            bench.compute_metrics([[]])


class ParsingTests(unittest.TestCase):
    def test_jsonl_and_csv_roundtrip_are_equivalent(self):
        metadata = make_metadata("ordinary")
        frames = make_frames(12_000_000, 21_000_000, count=5)
        jsonl_lines = [json.dumps({"record": "run", "metadata": metadata})]
        jsonl_lines.extend(json.dumps(frame_record(frame)) for frame in frames)
        meta_jsonl, frames_jsonl = bench.parse_jsonl("\n".join(jsonl_lines), "fixture.jsonl")
        with tempfile.TemporaryDirectory() as temp:
            jsonl_path = Path(temp) / "profile.jsonl"
            csv_path = Path(temp) / "profile.csv"
            write_jsonl(jsonl_path, metadata, frames)
            write_csv(csv_path, metadata, frames)
            jsonl_profile = bench.load_profile(jsonl_path)
            csv_profile = bench.load_profile(csv_path)
            self.assertEqual(jsonl_profile.fmt, "jsonl")
            self.assertEqual(csv_profile.fmt, "csv")
            self.assertEqual(meta_jsonl, metadata)
            self.assertEqual(frames_jsonl, frames)
            self.assertEqual(bench.validate_profile(jsonl_profile), [])
            self.assertEqual(bench.validate_profile(csv_profile), [])
            self.assertEqual(jsonl_profile.metadata, csv_profile.metadata)
            self.assertEqual(jsonl_profile.frames, csv_profile.frames)
            self.assertEqual(bench.profile_metrics(jsonl_profile)["frames"], 5)
            self.assertEqual(bench.profile_metrics(csv_profile)["frames"], 5)
            # Content sniffing without a known suffix.
            sniffed = Path(temp) / "profile.txt"
            sniffed.write_text(jsonl_path.read_text(encoding="utf-8"), encoding="utf-8")
            self.assertEqual(bench.load_profile(sniffed).fmt, "jsonl")
            csv_sniffed = Path(temp) / "profile.data"
            csv_sniffed.write_text(csv_path.read_text(encoding="utf-8"), encoding="utf-8")
            self.assertEqual(bench.load_profile(csv_sniffed).fmt, "csv")

    def test_malformed_records_raise_format_error(self):
        metadata = make_metadata("ordinary")
        valid_run = json.dumps({"record": "run", "metadata": metadata})
        frame = make_frames(10_000_000, 20_000_000, count=1)[0]
        valid_frame = json.dumps(frame_record(frame))
        with self.assertRaises(ProfileFormatError):
            bench.parse_jsonl("{not json", "bad.jsonl")
        with self.assertRaises(ProfileFormatError):
            bench.parse_jsonl(valid_frame + "\n" + valid_run, "order.jsonl")
        with self.assertRaises(ProfileFormatError):
            bench.parse_jsonl(valid_frame, "missing-run.jsonl")
        with self.assertRaises(ProfileFormatError):
            bench.parse_jsonl(valid_run + "\n" + valid_run, "double-run.jsonl")
        with self.assertRaises(ProfileFormatError):
            bench.parse_jsonl(valid_run + "\n" + valid_frame.replace('"record": "frame"', '"record": "other"'), "bad-kind.jsonl")
        with self.assertRaises(ProfileFormatError):
            bench.parse_jsonl('{"record":"run","metadata":{}}\n{"record":"frame","frame":1,"committed":true,"wall_start_ns":0,"native_tick_wall_ns":1,"phase_ns":{"p":1},"cpu_percent":NaN,"rss_bytes":1}', "nan.jsonl")
        with tempfile.TemporaryDirectory() as temp:
            empty = Path(temp) / "empty.jsonl"
            empty.write_text("  \n", encoding="utf-8")
            with self.assertRaises(ProfileMissingError) as ctx:
                bench.load_profile(empty)
            self.assertEqual(ctx.exception.code, "empty_profile")
            malformed = Path(temp) / "bad.csv"
            malformed.write_text("record,metadata\nrun,{}\n", encoding="utf-8")
            with self.assertRaises(ProfileFormatError):
                bench.load_profile(malformed)
            report = bench.validate_paths([malformed])
            self.assertEqual(report["status"], "INVALID")
            self.assertTrue(report["errors"])

    def test_csv_rejects_bad_values_and_extra_columns(self):
        metadata = make_metadata("ordinary")
        frames = make_frames(10_000_000, 20_000_000, count=1)
        with tempfile.TemporaryDirectory() as temp:
            good = Path(temp) / "good.csv"
            write_csv(good, metadata, frames)
            text = good.read_text(encoding="utf-8")
            bad_bool = Path(temp) / "bad_bool.csv"
            bad_bool.write_text(text.replace(",true,", ",yes,", 1), encoding="utf-8")
            with self.assertRaises(ProfileFormatError):
                bench.load_profile(bad_bool)
            bad_int = Path(temp) / "bad_int.csv"
            bad_int.write_text(text.replace('frame\n', 'frame\n').replace(',301,', ',abc,', 1), encoding="utf-8")
            with self.assertRaises(ProfileFormatError):
                bench.load_profile(bad_int)
            extra = Path(temp) / "extra.csv"
            extra.write_text(text.replace("record,metadata,", "record,metadata,extra,", 1), encoding="utf-8")
            with self.assertRaises(ProfileFormatError):
                bench.load_profile(extra)
            nan = Path(temp) / "nan.csv"
            nan.write_text(text.replace("750.0", "NaN", 1), encoding="utf-8")
            with self.assertRaises(ProfileFormatError):
                bench.load_profile(nan)


class ValidationTests(unittest.TestCase):
    def test_valid_profile_has_no_errors(self):
        profile = make_profile()
        self.assertEqual(bench.validate_profile(profile), [])
        report = bench.validate_paths([])
        self.assertEqual(report["status"], "NOT_RUN")
        self.assertIn("no_profiles", report["reasons"])

    def test_padding_categories_are_rejected(self):
        for key in ("dead", "limbo", "dummy", "static", "synthetic"):
            metadata = make_metadata()
            set_path(metadata, f"workload.activity.{key}", 25)
            errors = bench.validate_profile(make_profile(metadata=metadata))
            self.assertTrue(any(key in error for error in errors), (key, errors))
            self.assertTrue(any("must be 0" in error for error in errors), (key, errors))

    def test_active_units_must_be_meaningful_and_within_visited(self):
        metadata = make_metadata()
        set_path(metadata, "workload.activity.active_units", 20001)
        errors = bench.validate_profile(make_profile(metadata=metadata))
        self.assertTrue(any("active_units must equal meaningful_active" in e for e in errors))
        metadata = make_metadata()
        set_path(metadata, "workload.activity.logic_visited", 19999)
        errors = bench.validate_profile(make_profile(metadata=metadata))
        self.assertTrue(any("meaningful_active" in e and "logic_visited" in e for e in errors))
        # Peak per-frame eligible and Logic-visited counts are independent of the
        # peak meaningful active_units headline and may exceed it.
        metadata = make_metadata()
        set_path(metadata, "workload.activity.eligible", 20100)
        set_path(metadata, "workload.activity.logic_visited", 20050)
        errors = bench.validate_profile(make_profile(metadata=metadata))
        self.assertEqual(errors, [])
        metadata = make_metadata()
        set_path(metadata, "workload.activity.eligible", 20000)
        set_path(metadata, "workload.activity.logic_visited", 20001)
        errors = bench.validate_profile(make_profile(metadata=metadata))
        self.assertTrue(any("logic_visited" in e and "eligible" in e for e in errors))
        metadata = make_metadata()
        set_path(metadata, "workload.activity.logic_visited", 19999)
        errors = bench.validate_profile(make_profile(metadata=metadata))
        self.assertTrue(any("meaningful_active" in e and "logic_visited" in e for e in errors))
        metadata = make_metadata()
        set_path(metadata, "workload.activity.producing", 25000)
        errors = bench.validate_profile(make_profile(metadata=metadata))
        self.assertEqual(errors, [])
        metadata = make_metadata()
        set_path(metadata, "workload.activity.moving", 20001)
        errors = bench.validate_profile(make_profile(metadata=metadata))
        self.assertTrue(any("moving" in e for e in errors))
        metadata = make_metadata()
        metadata["workload"]["activity"]["sneaky_static"] = 5
        errors = bench.validate_profile(make_profile(metadata=metadata))
        self.assertTrue(any("sneaky_static" in e and "unexpected" in e for e in errors))

    def test_uncommitted_failed_and_error_frames_are_invalid(self):
        frames = make_frames(10_000_000, 20_000_000, count=3)
        bad = list(frames); bad[1] = Frame(**{**bad[1].__dict__, "committed": False})
        errors = bench.validate_profile(make_profile(frames=bad))
        self.assertTrue(any("not committed" in error for error in errors))
        bad = list(frames); bad[1] = Frame(**{**bad[1].__dict__, "correctness_ok": False})
        errors = bench.validate_profile(make_profile(frames=bad))
        self.assertTrue(any("correctness_ok" in error for error in errors))
        bad = list(frames); bad[1] = Frame(**{**bad[1].__dict__, "error": "native panic"})
        errors = bench.validate_profile(make_profile(frames=bad))
        self.assertTrue(any("recorded error" in error for error in errors))

    def test_frame_sequence_duplicates_overlap_and_phase_invariants(self):
        frames = make_frames(10_000_000, 20_000_000, count=3)
        duplicate = [frames[0], frames[0], frames[2]]
        errors = bench.validate_profile(make_profile(frames=duplicate))
        self.assertTrue(any("consecutive and unique" in error for error in errors))
        overlap_frames = [
            Frame(1, True, 0, 10_000_000, {"p": 5_000_000}, 10.0, 1024),
            Frame(2, True, 5_000_000, 10_000_000, {"p": 5_000_000}, 10.0, 1024),
        ]
        errors = bench.validate_profile(make_profile(frames=overlap_frames))
        self.assertTrue(any("overlaps previous tick" in error for error in errors))
        phase_bad = [Frame(1, True, 0, 10_000_000, {"p": 11_000_000}, 10.0, 1024)]
        errors = bench.validate_profile(make_profile(frames=phase_bad))
        self.assertTrue(any("exceeds native_tick_wall_ns" in error for error in errors))
        changed_phases = [
            Frame(1, True, 0, 10_000_000, {"p": 5_000_000}, 10.0, 1024),
            Frame(2, True, 20_000_000, 10_000_000, {"q": 5_000_000}, 10.0, 1024),
        ]
        errors = bench.validate_profile(make_profile(frames=changed_phases))
        self.assertTrue(any("phase set" in error for error in errors))

    def test_metadata_hash_warmup_budget_and_cpu_checks(self):
        metadata = make_metadata()
        set_path(metadata, "build.revision", "not-a-sha")
        errors = bench.validate_profile(make_profile(metadata=metadata))
        self.assertTrue(any("revision" in error for error in errors))
        metadata = make_metadata()
        set_path(metadata, "build.lock_sha256", "0" * 63)
        errors = bench.validate_profile(make_profile(metadata=metadata))
        self.assertTrue(any("lock_sha256" in error for error in errors))
        metadata = make_metadata()
        set_path(metadata, "execution.warmup_committed_frames", 299)
        delete_path(metadata, "execution.warmup_note")
        errors = bench.validate_profile(make_profile(metadata=metadata))
        self.assertTrue(any("warmup" in error for error in errors))
        metadata = make_metadata()
        set_path(metadata, "execution.warmup_committed_frames", 299)
        set_path(metadata, "execution.warmup_note", "predeclared stable state")
        self.assertEqual(bench.validate_profile(make_profile(metadata=metadata)), [])
        metadata = make_metadata()
        set_path(metadata, "execution.worker_threads", 5)
        errors = bench.validate_profile(make_profile(metadata=metadata))
        self.assertTrue(any("worker_threads" in error for error in errors))
        metadata = make_metadata()
        set_path(metadata, "cpu_budget.logical_cpus", 17)
        errors = bench.validate_profile(make_profile(metadata=metadata))
        self.assertTrue(any("logical_cpus" in error for error in errors))
        metadata = make_metadata()
        delete_path(metadata, "build.toolchain.rustc")
        errors = bench.validate_profile(make_profile(metadata=metadata))
        self.assertTrue(any("rustc" in error for error in errors))
        frames = make_frames(10_000_000, 20_000_000, count=2)
        hot = [Frame(**{**frames[0].__dict__, "cpu_percent": 1600.1}), frames[1]]
        errors = bench.validate_profile(make_profile(frames=hot))
        self.assertTrue(any("cpu_percent" in error for error in errors))


class SummarizeTests(unittest.TestCase):
    def test_summarize_single_and_repeated_profiles(self):
        groups = base_groups()
        profiles = groups["regional_parallel"]
        with tempfile.TemporaryDirectory() as temp:
            paths = []
            for index, profile in enumerate(profiles):
                path = Path(temp) / f"parallel-{index}.jsonl"
                write_jsonl(path, profile.metadata, profile.frames)
                paths.append(path)
            single = bench.summarize_paths([paths[0]])
            self.assertEqual(single["status"], "OK")
            self.assertTrue(single["ok"])
            self.assertEqual(single["aggregate"]["frames"], 3000)
            self.assertEqual(single["aggregate"]["repeats"], 1)
            self.assertAlmostEqual(single["aggregate"]["compute_tps"], 100.0)
            repeat = bench.summarize_paths(paths)
            self.assertEqual(repeat["status"], "OK")
            self.assertEqual(repeat["aggregate"]["frames"], 9000)
            self.assertEqual(repeat["aggregate"]["repeats"], 3)
            self.assertEqual(len(repeat["aggregate"]["per_repeat"]), 3)
            self.assertEqual(repeat["aggregate"]["repeat_spread"]["compute_tps"]["min"], 100.0)
            self.assertEqual(repeat["aggregate"]["repeat_spread"]["compute_tps"]["max"], 100.0)

    def test_summarize_reports_not_run_for_short_missing_and_empty_samples(self):
        with tempfile.TemporaryDirectory() as temp:
            short = Path(temp) / "short.jsonl"
            write_jsonl(short, make_metadata(), make_frames(10_000_000, 20_000_000, count=100))
            report = bench.summarize_paths([short])
            self.assertEqual(report["status"], "NOT_RUN")
            self.assertFalse(report["ok"])
            self.assertIsNone(report["aggregate"])
            reasons = report["profiles"][0]["reasons"]
            self.assertIn("insufficient_committed_frames", reasons)
            self.assertIn("insufficient_wall_seconds", reasons)
            self.assertIsNone(report["profiles"][0]["metrics"])
            short_wall = Path(temp) / "short_wall.jsonl"
            write_jsonl(short_wall, make_metadata(),
                        make_frames(10_000_000, 19_000_000, count=3000))
            report = bench.summarize_paths([short_wall])
            self.assertEqual(report["status"], "NOT_RUN")
            self.assertIn("insufficient_wall_seconds", report["profiles"][0]["reasons"])
            self.assertNotIn("insufficient_committed_frames", report["profiles"][0]["reasons"])
            missing = bench.summarize_paths([Path(temp) / "absent.jsonl"])
            self.assertEqual(missing["status"], "NOT_RUN")
            self.assertIn("profile_missing", missing["profiles"][0]["reasons"])
            self.assertIsNone(missing["aggregate"])
            empty = Path(temp) / "empty.jsonl"
            empty.write_text("", encoding="utf-8")
            empty_report = bench.summarize_paths([empty])
            self.assertEqual(empty_report["status"], "NOT_RUN")
            self.assertIn("empty_profile", empty_report["profiles"][0]["reasons"])
            no_frames = Path(temp) / "run_only.jsonl"
            no_frames.write_text(json.dumps({"record": "run", "metadata": make_metadata()}) + "\n",
                                 encoding="utf-8")
            report = bench.summarize_paths([no_frames])
            self.assertEqual(report["status"], "NOT_RUN")
            self.assertIn("no_committed_frames", report["profiles"][0]["reasons"])
            valid_report = bench.validate_paths([no_frames])
            self.assertEqual(valid_report["status"], "NOT_RUN")

    def test_summarize_rejects_mismatched_metadata_between_files(self):
        groups = base_groups()
        profiles = groups["ordinary"]
        with tempfile.TemporaryDirectory() as temp:
            first = Path(temp) / "a.jsonl"
            second = Path(temp) / "b.jsonl"
            write_jsonl(first, profiles[0].metadata, profiles[0].frames)
            metadata = copy.deepcopy(profiles[1].metadata)
            set_path(metadata, "seed", 999)
            write_jsonl(second, metadata, profiles[1].frames)
            report = bench.summarize_paths([first, second])
            self.assertEqual(report["status"], "INVALID")
            self.assertTrue(any(m["field"] == "seed" for m in report["mismatches"]))
            self.assertIsNone(report["aggregate"])


class CompareTests(unittest.TestCase):
    def test_matched_three_modes_compute_speedup_and_pass_gates(self):
        report = bench.compare_loaded(base_groups())
        self.assertEqual(report["status"], "PASS")
        self.assertTrue(report["passed"])
        self.assertTrue(report["matched"])
        self.assertEqual(report["errors"], [])
        self.assertEqual(report["mismatches"], [])
        self.assertAlmostEqual(report["speedups"]["parallel_vs_ordinary"], 2.5)
        self.assertAlmostEqual(report["speedups"]["parallel_vs_serial"], 2.0)
        self.assertAlmostEqual(report["speedups"]["serial_vs_ordinary"], 1.25)
        self.assertTrue(report["targets"]["speedup_met"])
        self.assertTrue(report["targets"]["tps_45_met"])
        self.assertTrue(report["targets"]["passed"])
        self.assertAlmostEqual(report["targets"]["budget_ms"], 22.222222)
        for mode in bench.MODES:
            aggregate = report["modes"][mode]["aggregate"]
            self.assertEqual(aggregate["repeats"], 3)
            self.assertEqual(aggregate["frames"], 9000)
        self.assertEqual(report["modes"]["ordinary"]["aggregate"]["overrun"]["count"], 9000)
        self.assertEqual(report["modes"]["regional_parallel"]["aggregate"]["overrun"]["count"], 0)
        self.assertTrue(report["targets"]["modes"]["regional_parallel"]["tps_45_met"])
        self.assertFalse(report["targets"]["modes"]["ordinary"]["tps_45_met"])

    def test_worker_threads_may_differ_but_must_fit_cpu_budget(self):
        groups = {mode: [clone_profile(profile) for profile in profiles]
                  for mode, profiles in base_groups().items()}
        for index, profile in enumerate(groups["ordinary"]):
            set_path(profile.metadata, "execution.worker_threads", 2)
        for index, profile in enumerate(groups["regional_parallel"]):
            set_path(profile.metadata, "execution.worker_threads", 4)
        report = bench.compare_loaded(groups)
        self.assertEqual(report["status"], "PASS")
        self.assertTrue(report["matched"])
        bad = {mode: [clone_profile(profile) for profile in profiles]
               for mode, profiles in base_groups().items()}
        set_path(bad["regional_parallel"][0].metadata, "execution.worker_threads", 5)
        report = bench.compare_loaded(bad)
        self.assertEqual(report["status"], "INVALID")
        self.assertFalse(report["passed"])

    def test_mismatched_scene_metadata_is_invalid_with_field_list(self):
        cases = [
            ("build.revision", "0" * 40),
            ("build.lock_sha256", "1" * 64),
            ("build.binary_sha256", "2" * 64),
            ("build.release_flags", ["opt-level=2"]),
            ("build.toolchain.rustc", "rustc other"),
            ("hardware.cpu_model", "Other CPU"),
            ("map.sha256", "3" * 64),
            ("seed", 999),
            ("rules.sha256", "4" * 64),
            ("commands.sha256", "5" * 64),
            ("commands.count", 999),
            ("rng_policy", "native_shared"),
            ("ai_difficulty", "easy"),
            ("cpu_budget.max_threads", 2),
            ("cpu_budget.affinity", "0-7"),
            ("workload.name", "dispersed"),
            ("workload.seat_count", 7),
            ("workload.activity.structures", 599),
            ("workload.activity.moving", 6001),
            ("execution.pacing", "unpaced"),
            ("execution.target_tps", 60),
            ("execution.warmup_committed_frames", 301),
            ("execution.snapshot", "enabled"),
            ("execution.network", "enabled"),
            ("execution.trace", "full"),
        ]
        for field, value in cases:
            with self.subTest(field=field):
                groups = {mode: [clone_profile(profile) for profile in profiles]
                          for mode, profiles in base_groups().items()}
                metadata = copy.deepcopy(groups["ordinary"][0].metadata)
                set_path(metadata, field, value)
                groups["ordinary"][0] = clone_profile(
                    groups["ordinary"][0], metadata=metadata)
                report = bench.compare_loaded(groups)
                self.assertEqual(report["status"], "INVALID")
                self.assertFalse(report["passed"])
                self.assertFalse(report["matched"])
                self.assertTrue(any(m["field"] == field for m in report["mismatches"]),
                                report["mismatches"])
                self.assertIsNone(report["speedups"])
                self.assertIsNone(report["targets"])

    def test_tampered_repeat_metadata_is_invalid(self):
        groups = {mode: [clone_profile(profile) for profile in profiles]
                  for mode, profiles in base_groups().items()}
        metadata = copy.deepcopy(groups["regional_serial"][1].metadata)
        set_path(metadata, "build.toolchain.cargo", "cargo tampered")
        groups["regional_serial"][1] = clone_profile(
            groups["regional_serial"][1], metadata=metadata)
        report = bench.compare_loaded(groups)
        self.assertEqual(report["status"], "INVALID")
        self.assertFalse(report["matched"])
        self.assertTrue(any(m["scope"] == "repeats:regional_serial"
                            and m["field"] == "build.toolchain.cargo"
                            for m in report["mismatches"]))

    def test_duplicate_repeat_identifiers_and_samples_are_invalid(self):
        groups = {mode: [clone_profile(profile) for profile in profiles]
                  for mode, profiles in base_groups().items()}
        duplicate_id = copy.deepcopy(groups["regional_parallel"][1].metadata)
        duplicate_id["profile_id"] = groups["regional_parallel"][0].profile_id
        groups["regional_parallel"][1] = clone_profile(
            groups["regional_parallel"][1], metadata=duplicate_id)
        report = bench.compare_loaded(groups)
        self.assertEqual(report["status"], "INVALID")
        self.assertTrue(any("duplicate profile_id" in error for error in report["errors"]))
        groups = {mode: [clone_profile(profile) for profile in profiles]
                  for mode, profiles in base_groups().items()}
        duplicate_frames = clone_profile(
            groups["regional_parallel"][1],
            frames=groups["regional_parallel"][2].frames,
            profile_id="parallel-duplicate-frames",
            source="/fixture/parallel-duplicate-frames.jsonl",
            file_sha256="9" * 64,
        )
        groups["regional_parallel"][1] = duplicate_frames
        report = bench.compare_loaded(groups)
        self.assertEqual(report["status"], "INVALID")
        self.assertTrue(any("duplicate frames_sha256" in error for error in report["errors"]))
        groups = {mode: [clone_profile(profile) for profile in profiles]
                  for mode, profiles in base_groups().items()}
        duplicate_file = clone_profile(
            groups["regional_parallel"][1],
            file_sha256=groups["regional_parallel"][0].file_sha256,
        )
        groups["regional_parallel"][1] = duplicate_file
        report = bench.compare_loaded(groups)
        self.assertEqual(report["status"], "INVALID")
        self.assertTrue(any("duplicate file_sha256" in error for error in report["errors"]))

    def test_mode_group_mismatch_and_insufficient_repeats_not_run(self):
        groups = {mode: [clone_profile(profile) for profile in profiles]
                  for mode, profiles in base_groups().items()}
        metadata = copy.deepcopy(groups["ordinary"][0].metadata)
        metadata["mode"] = "regional_serial"
        groups["ordinary"][0] = clone_profile(groups["ordinary"][0], metadata=metadata)
        report = bench.compare_loaded(groups)
        self.assertEqual(report["status"], "INVALID")
        self.assertIn("does not match group", " ".join(report["errors"]))
        fewer = {mode: list(profiles[:2]) for mode, profiles in base_groups().items()}
        report = bench.compare_loaded(fewer)
        self.assertEqual(report["status"], "NOT_RUN")
        self.assertFalse(report["passed"])
        self.assertTrue(any("insufficient_repeats" in reason for reason in report["reasons"]))
        self.assertIsNone(report["speedups"])
        self.assertIsNone(report["targets"])
        for mode in bench.MODES:
            self.assertIsNone(report["modes"][mode]["aggregate"])
        missing = {mode: list(profiles) for mode, profiles in base_groups().items()
                   if mode != "ordinary"}
        report = bench.compare_loaded(missing)
        self.assertEqual(report["status"], "NOT_RUN")
        self.assertTrue(any("missing_mode:ordinary" in reason for reason in report["reasons"]))
        self.assertIsNone(report["matched"])

    def test_mixed_invalid_and_missing_mode_reports_missing_mode_not_run(self):
        groups = {
            "ordinary": [clone_profile(profile) for profile in base_groups()["ordinary"]],
            "regional_parallel": [
                clone_profile(profile) for profile in base_groups()["regional_parallel"]
            ],
        }
        metadata = copy.deepcopy(groups["ordinary"][0].metadata)
        set_path(metadata, "workload.activity.static", 5)
        groups["ordinary"][0] = clone_profile(groups["ordinary"][0], metadata=metadata)
        report = bench.compare_loaded(groups)
        self.assertEqual(report["status"], "INVALID")
        self.assertFalse(report["passed"])
        self.assertEqual(report["modes"]["ordinary"]["status"], "INVALID")
        missing = report["modes"]["regional_serial"]
        self.assertEqual(missing["status"], "NOT_RUN")
        self.assertEqual(missing["repeats"], 0)
        self.assertEqual(missing["profiles"], [])
        self.assertIsNone(missing["aggregate"])
        self.assertEqual(report["modes"]["regional_parallel"]["status"], "VALID")

    def test_compare_insufficient_frames_or_wall_is_not_run(self):
        groups = {mode: [clone_profile(profile) for profile in profiles]
                  for mode, profiles in base_groups().items()}
        groups["ordinary"][0] = make_profile(
            mode="ordinary", tick_ns=25_000_000, spacing_ns=28_000_000, count=2999, repeat=0)
        report = bench.compare_loaded(groups)
        self.assertEqual(report["status"], "NOT_RUN")
        self.assertTrue(any("insufficient_committed_frames" in reason
                            for reason in report["reasons"]))
        groups = {mode: [clone_profile(profile) for profile in profiles]
                  for mode, profiles in base_groups().items()}
        groups["regional_parallel"][0] = make_profile(
            mode="regional_parallel", tick_ns=10_000_000, spacing_ns=19_000_000,
            count=3000, repeat=0)
        report = bench.compare_loaded(groups)
        self.assertEqual(report["status"], "NOT_RUN")
        self.assertTrue(any("insufficient_wall_seconds" in reason
                            for reason in report["reasons"]))

    def test_below_target_when_speedup_or_tps_gate_misses(self):
        slow = {mode: make_point_profiles(mode, 25_000_000, 28_000_000)
                for mode in bench.MODES}
        # Same tick time for all modes (but profile ids/modes differ); 1.0x speedup.
        report = bench.compare_loaded(slow)
        self.assertEqual(report["status"], "BELOW_TARGET")
        self.assertFalse(report["passed"])
        self.assertTrue(report["matched"])
        self.assertAlmostEqual(report["speedups"]["parallel_vs_ordinary"], 1.0)
        self.assertFalse(report["targets"]["speedup_met"])
        self.assertFalse(report["targets"]["tps_45_met"])
        # Good compute throughput and speedup, but pacing misses sustained 45 TPS.
        tps_short = {mode: [clone_profile(profile) for profile in profiles]
                     for mode, profiles in base_groups().items()}
        for index in range(3):
            tps_short["regional_parallel"][index] = make_profile(
                mode="regional_parallel", tick_ns=10_000_000, spacing_ns=24_000_000,
                count=3000, repeat=index)
        report = bench.compare_loaded(tps_short)
        self.assertEqual(report["status"], "BELOW_TARGET")
        self.assertTrue(report["targets"]["speedup_met"])
        self.assertFalse(report["targets"]["tps_45_met"])
        self.assertFalse(report["targets"]["passed"])

    def test_padding_tamper_in_compare_is_invalid(self):
        groups = {mode: [clone_profile(profile) for profile in profiles]
                  for mode, profiles in base_groups().items()}
        metadata = copy.deepcopy(groups["regional_parallel"][0].metadata)
        set_path(metadata, "workload.activity.static", 5000)
        groups["regional_parallel"][0] = clone_profile(
            groups["regional_parallel"][0], metadata=metadata)
        report = bench.compare_loaded(groups)
        self.assertEqual(report["status"], "INVALID")
        self.assertFalse(report["passed"])
        self.assertTrue(any("static" in error for error in report["errors"]))


class CliTests(unittest.TestCase):
    def run_cli(self, argv):
        output = io.StringIO()
        with contextlib.redirect_stdout(output):
            code = bench.main(argv)
        return code, json.loads(output.getvalue())

    def test_cli_validate_summarize_and_json_out_exit_codes(self):
        metadata = make_metadata()
        frames = make_frames(25_000_000, 28_000_000, count=3000)
        with tempfile.TemporaryDirectory() as temp:
            temp_path = Path(temp)
            valid = temp_path / "valid.jsonl"
            write_jsonl(valid, metadata, frames)
            json_out = temp_path / "report.json"
            code, report = self.run_cli(["validate", str(valid), "--json-out", str(json_out)])
            self.assertEqual(code, 0)
            self.assertEqual(report["status"], "VALID")
            self.assertTrue(report["valid"])
            self.assertEqual(json.loads(json_out.read_text(encoding="utf-8")), report)
            code, report = self.run_cli(["summarize", str(valid)])
            self.assertEqual(code, 0)
            self.assertEqual(report["status"], "OK")
            self.assertEqual(report["aggregate"]["frames"], 3000)
            short = temp_path / "short.jsonl"
            write_jsonl(short, metadata, make_frames(25_000_000, 28_000_000, count=10))
            code, report = self.run_cli(["summarize", str(short)])
            self.assertEqual(code, 2)
            self.assertEqual(report["status"], "NOT_RUN")
            invalid = temp_path / "invalid.jsonl"
            invalid.write_text("{\"record\":\"run\"}\n", encoding="utf-8")
            code, report = self.run_cli(["validate", str(invalid)])
            self.assertEqual(code, 1)
            self.assertEqual(report["status"], "INVALID")
            code, report = self.run_cli(["validate", str(temp_path / "absent.jsonl")])
            self.assertEqual(code, 2)
            self.assertEqual(report["status"], "NOT_RUN")
            csv_path = temp_path / "valid.csv"
            write_csv(csv_path, metadata, frames)
            code, report = self.run_cli(["summarize", str(csv_path)])
            self.assertEqual(code, 0)
            self.assertEqual(report["status"], "OK")

    def test_cli_json_out_refuses_existing_and_requires_fresh_output(self):
        metadata = make_metadata()
        frames = make_frames(25_000_000, 28_000_000, count=3000)
        with tempfile.TemporaryDirectory() as temp:
            temp_path = Path(temp)
            valid = temp_path / "valid.jsonl"
            write_jsonl(valid, metadata, frames)
            existing = temp_path / "existing-report.json"
            existing.write_text("ORIGINAL EVIDENCE\n", encoding="utf-8")
            code, report = self.run_cli(["validate", str(valid), "--json-out", str(existing)])
            self.assertEqual(code, 1)
            self.assertEqual(report["status"], "INVALID")
            self.assertFalse(report["valid"])
            self.assertTrue(any("already exists" in error for error in report["errors"]))
            self.assertEqual(existing.read_text(encoding="utf-8"), "ORIGINAL EVIDENCE\n")
            empty = temp_path / "empty-report.json"
            empty.write_text("", encoding="utf-8")
            code, report = self.run_cli(["summarize", str(valid), "--json-out", str(empty)])
            self.assertEqual(code, 1)
            self.assertEqual(report["status"], "INVALID")
            self.assertEqual(empty.read_text(encoding="utf-8"), "")
            directory = temp_path / "dir-report.json"
            directory.mkdir()
            code, report = self.run_cli(["validate", str(valid), "--json-out", str(directory)])
            self.assertEqual(code, 1)
            self.assertEqual(report["status"], "INVALID")
            self.assertTrue(directory.is_dir())
            missing_parent = temp_path / "absent-dir" / "report.json"
            code, report = self.run_cli(["validate", str(valid), "--json-out", str(missing_parent)])
            self.assertEqual(code, 1)
            self.assertEqual(report["status"], "INVALID")
            self.assertFalse(missing_parent.exists())
            fresh = temp_path / "fresh-report.json"
            code, report = self.run_cli(["validate", str(valid), "--json-out", str(fresh)])
            self.assertEqual(code, 0)
            self.assertEqual(report["status"], "VALID")
            written = fresh.read_text(encoding="utf-8")
            self.assertEqual(json.loads(written), report)
            code, report = self.run_cli(["validate", str(valid), "--json-out", str(fresh)])
            self.assertEqual(code, 1)
            self.assertEqual(report["status"], "INVALID")
            self.assertEqual(fresh.read_text(encoding="utf-8"), written)

    def test_cli_compare_pass_not_run_and_mismatched(self):
        groups = base_groups()
        with tempfile.TemporaryDirectory() as temp:
            temp_path = Path(temp)
            paths = {mode: [] for mode in bench.MODES}
            for mode in bench.MODES:
                for index, profile in enumerate(groups[mode]):
                    path = temp_path / f"{mode}-{index}.jsonl"
                    write_jsonl(path, profile.metadata, profile.frames)
                    paths[mode].append(path)
            argv = ["compare"]
            for mode in bench.MODES:
                for path in paths[mode]:
                    argv.extend([f"--{mode.replace('_', '-')}", str(path)])
            json_out = temp_path / "compare.json"
            code, report = self.run_cli(argv + ["--json-out", str(json_out)])
            self.assertEqual(code, 0)
            self.assertEqual(report["status"], "PASS")
            self.assertTrue(report["passed"])
            self.assertAlmostEqual(report["speedups"]["parallel_vs_ordinary"], 2.5)
            self.assertEqual(json.loads(json_out.read_text(encoding="utf-8")), report)
            # Two repeats only -> NOT_RUN, exit 2.
            code, report = self.run_cli([
                "compare", "--ordinary", str(paths["ordinary"][0]), str(paths["ordinary"][1]),
                "--serial", str(paths["regional_serial"][0]), str(paths["regional_serial"][1]),
                "--parallel", str(paths["regional_parallel"][0]), str(paths["regional_parallel"][1]),
            ])
            self.assertEqual(code, 2)
            self.assertEqual(report["status"], "NOT_RUN")
            # Missing mode -> NOT_RUN.
            code, report = self.run_cli([
                "compare", "--ordinary", *map(str, paths["ordinary"]),
                "--serial", *map(str, paths["regional_serial"]),
            ])
            self.assertEqual(code, 2)
            self.assertEqual(report["status"], "NOT_RUN")
            # Mismatched seed on tiny files -> INVALID (mismatch dominates short samples).
            tiny_paths = {"ordinary": [], "regional_serial": [], "regional_parallel": []}
            for mode in bench.MODES:
                for index in range(3):
                    metadata = copy.deepcopy(groups[mode][index].metadata)
                    if mode == "ordinary" and index == 0:
                        set_path(metadata, "seed", 999)
                    path = temp_path / f"tiny-{mode}-{index}.jsonl"
                    write_jsonl(path, metadata, make_frames(10_000_000, 20_000_000, count=5, repeat=index))
                    tiny_paths[mode].append(path)
            code, report = self.run_cli([
                "compare", "--ordinary", *map(str, tiny_paths["ordinary"]),
                "--serial", *map(str, tiny_paths["regional_serial"]),
                "--parallel", *map(str, tiny_paths["regional_parallel"]),
            ])
            self.assertEqual(code, 1)
            self.assertEqual(report["status"], "INVALID")
            self.assertFalse(report["matched"])
            self.assertTrue(any(m["field"] == "seed" for m in report["mismatches"]))


if __name__ == "__main__":
    unittest.main()
