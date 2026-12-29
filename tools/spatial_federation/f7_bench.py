#!/usr/bin/env python3
"""Native F7 benchmark driver: build/run sim-bench and validate with bench.py.

This driver never invents timing or activity. It builds the native `sim-bench`
binary through `tools.cargo_run` (shared host build lock), generates real
scale battle maps for the requested tiers, writes the run metadata that the
native emitter cross-checks and patches, runs `sim-bench` once per (tier, mode,
repeat) with the same map/seed/rules/commands/RNG/seat/thread budget, and then
feeds the emitted strict `vera20k.bench.v1` profiles to the offline
`tools.spatial_federation.bench` validator/summarizer/comparator.

Short/exploratory runs are explicitly marked INCOMPLETE by bench.py (it
requires >=3000 measured committed frames, >=60s wall and 3 repeats per mode).
Use --acceptance for the full 3000-frame/3-repeat protocol; runtime and hardware
must actually support it. --smoke uses the existing tests/maps/battle.map.
"""
from __future__ import annotations

import argparse
import copy
import ctypes
import hashlib
import json
import os
from pathlib import Path
import platform
import re
import subprocess
import sys
import time

ROOT = Path(__file__).resolve().parents[2]
from tools import cargo_run
from tools.spatial_federation import bench as bench_tool

SCHEMA = bench_tool.SCHEMA
EMPTY_SHA256 = hashlib.sha256(b"").hexdigest()
MODES = ("ordinary", "regional_serial", "regional_parallel")

# The 30-house scale battlefield on a 500x500 map (tools.scale_map size=250).
# The dip before replacements is about 7/8 of the fielded army, so these
# counts keep every tier above its floor after the dip (20k uses the existing
# 780/house battle30 configuration).
TIERS = {
    "3k": {"target": 3000, "units_per_house": 118, "starts": 30, "size": 250},
    "5k": {"target": 5000, "units_per_house": 197, "starts": 30, "size": 250},
    "10k": {"target": 10000, "units_per_house": 394, "starts": 30, "size": 250},
    "15k": {"target": 15000, "units_per_house": 591, "starts": 30, "size": 250},
    "20k": {"target": 20000, "units_per_house": 780, "starts": 30, "size": 250},
}
TIER_ORDER = ("3k", "5k", "10k", "15k", "20k")


class DriverError(RuntimeError):
    pass


SHA_CACHE: dict[tuple[str, int, int], str] = {}


def sha256_file(path: Path) -> str:
    path = Path(path)
    info = path.stat()
    key = (str(path.resolve()), info.st_size, info.st_mtime_ns)
    cached = SHA_CACHE.get(key)
    if cached is not None:
        return cached
    digest = hashlib.sha256()
    with path.open("rb") as handle:
        for block in iter(lambda: handle.read(4 * 1024 * 1024), b""):
            digest.update(block)
    value = digest.hexdigest()
    SHA_CACHE[key] = value
    return value


def parse_ini_sections(text: str) -> dict[str, dict[str, str]]:
    sections: dict[str, dict[str, str]] = {}
    current: dict[str, str] | None = None
    for raw in text.splitlines():
        line = raw.strip()
        if line.startswith("[") and line.endswith("]"):
            current = sections.setdefault(line[1:-1].strip(), {})
        elif current is not None and "=" in line:
            key, value = line.split("=", 1)
            current[key.strip()] = value.strip()
    return sections


def _admitted_waypoint(value: str | None) -> bool:
    if value is None or value.strip() == "":
        return False
    try:
        number = int(value, 10)
    except ValueError:
        return False
    return number != 0


def map_start_count(sections: dict[str, dict[str, str]]) -> int:
    """Mirror native `skirmish_player_capacity` for the authored maps."""
    basic = sections.get("Basic", {})
    waypoints = sections.get("Waypoints", {})
    try:
        declared = int(basic.get("MaxPlayers", "0") or 0, 10)
    except ValueError:
        declared = 0
    if 9 <= declared <= 120 and all(
        _admitted_waypoint(waypoints.get(str(index))) for index in range(declared)
    ):
        return declared
    count = sum(
        1 for index in range(8) if _admitted_waypoint(waypoints.get(str(index)))
    )
    if count:
        return count
    try:
        random_players = int(sections.get("RandomMap", {}).get("NumPlayers", "0") or 0, 10)
    except ValueError:
        random_players = 0
    return random_players if random_players > 0 else 8


def parse_map_info(path: Path) -> dict:
    data = Path(path).read_bytes()
    text = data.decode("latin-1")
    sections = parse_ini_sections(text)
    size_raw = sections.get("Map", {}).get("Size")
    if not size_raw:
        raise DriverError(f"{path}: map has no [Map] Size")
    try:
        left, top, right, bottom = (int(part.strip(), 10) for part in size_raw.split(","))
    except (ValueError, TypeError) as error:
        raise DriverError(f"{path}: invalid [Map] Size={size_raw!r}") from error
    # RA2 maps name the half-extent/rectangle corner; the playable diamond spans
    # twice the Size width/height (scale_map documents Size=0,0,N,N as 2N cells).
    width = 2 * abs(right - left)
    height = 2 * abs(bottom - top)
    if width <= 0 or height <= 0:
        raise DriverError(f"{path}: non-positive map dimensions {width}x{height}")
    return {
        "name": sections.get("Basic", {}).get("Name") or Path(path).stem,
        "sha256": hashlib.sha256(data).hexdigest(),
        "width": width,
        "height": height,
        "starts": map_start_count(sections),
    }


def write_tier_map(tier: str, maps_dir: Path) -> tuple[Path, dict]:
    info = TIERS[tier]
    from tools.scale_map import build_map
    text = build_map(
        info["size"],
        info["starts"],
        battle=info["units_per_house"],
    )
    data = text.encode("ascii")
    digest = hashlib.sha256(data).hexdigest()
    name = f"battle-tier-{tier}-{info['units_per_house']}x{info['starts']}-{digest[:10]}.map"
    maps_dir.mkdir(parents=True, exist_ok=True)
    path = maps_dir / name
    if path.exists():
        if sha256_file(path) != digest:
            raise DriverError(f"existing map {path} does not match regenerated bytes")
    else:
        path.write_bytes(data)
    return path, parse_map_info(path)


def smoke_map() -> tuple[Path, dict]:
    path = ROOT / "tests" / "maps" / "battle.map"
    if not path.is_file():
        raise DriverError(f"smoke map missing: {path}")
    info = parse_map_info(path)
    if info["starts"] < 2:
        raise DriverError(f"smoke map {path} has {info['starts']} starts")
    return path, info


def hardware_info() -> dict:
    cpu_model = ""
    physical = logical = None
    memory = None
    try:
        import psutil  # optional local dependency; stdlib fallbacks below
        physical = psutil.cpu_count(logical=False)
        logical = psutil.cpu_count(logical=True)
        memory = int(psutil.virtual_memory().total)
    except Exception:
        pass
    if sys.platform == "win32":
        try:
            import winreg
            with winreg.OpenKey(
                winreg.HKEY_LOCAL_MACHINE,
                r"HARDWARE\DESCRIPTION\System\CentralProcessor\0",
            ) as key:
                value, _ = winreg.QueryValueEx(key, "ProcessorNameString")
                cpu_model = str(value).strip()
        except OSError:
            pass
        class MemoryStatus(ctypes.Structure):
            _fields_ = [
                ("dwLength", ctypes.c_ulong),
                ("dwMemoryLoad", ctypes.c_ulong),
                ("ullTotalPhys", ctypes.c_ulonglong),
                ("ullAvailPhys", ctypes.c_ulonglong),
                ("ullTotalPageFile", ctypes.c_ulonglong),
                ("ullAvailPageFile", ctypes.c_ulonglong),
                ("ullTotalVirtual", ctypes.c_ulonglong),
                ("ullAvailVirtual", ctypes.c_ulonglong),
                ("ullAvailExtendedVirtual", ctypes.c_ulonglong),
            ]
        if not memory:
            status = MemoryStatus()
            status.dwLength = ctypes.sizeof(MemoryStatus)
            if ctypes.windll.kernel32.GlobalMemoryStatusEx(ctypes.byref(status)):
                memory = int(status.ullTotalPhys)
    elif sys.platform.startswith("linux"):
        try:
            with open("/proc/meminfo", encoding="utf-8") as handle:
                for line in handle:
                    if line.startswith("MemTotal:"):
                        memory = int(line.split()[1]) * 1024
                        break
        except OSError:
            pass
    cpu_model = cpu_model or platform.processor() or platform.machine() or "unknown"
    logical = logical or os.cpu_count() or 1
    if not physical:
        physical = logical
    physical = max(1, min(int(physical), int(logical)))
    if not memory or memory <= 0:
        raise DriverError("could not determine system memory")
    return {
        "cpu_model": cpu_model,
        "physical_cores": physical,
        "logical_cpus": int(logical),
        "memory_bytes": int(memory),
        "os": platform.platform(),
    }


def toolchain_info(profile: str = "release") -> dict:
    rustc = subprocess.run(["rustc", "-vV"], cwd=ROOT, capture_output=True, text=True, check=True).stdout
    first = rustc.splitlines()[0] if rustc.splitlines() else "rustc"
    host = next(
        (line.split(": ", 1)[1].strip() for line in rustc.splitlines() if line.startswith("host: ")),
        "unknown",
    )
    cargo = subprocess.run(["cargo", "--version"], cwd=ROOT, capture_output=True, text=True, check=True).stdout.strip()
    return {"rustc": first, "cargo": cargo, "target": host, "profile": profile}


def rules_fingerprint(retail_dir: Path, map_path: Path) -> str:
    """Stable provenance digest of the retail rule archives/INI plus map INI."""
    digest = hashlib.sha256()
    digest.update(b"vera20k-f7-rules-provenance-v1\0")
    inputs: list[Path] = []
    for name in ("ra2.md", "ra2md.mix", "ra2.mix", "expandmd01.mix", "expandmd02.mix", "RA2MD.INI", "RA2.INI"):
        candidate = retail_dir / name
        if candidate.is_file():
            inputs.append(candidate)
    inputs.append(map_path)
    for path in sorted(inputs, key=lambda item: str(item).lower()):
        digest.update(path.name.encode("utf-8"))
        digest.update(b"\0")
        digest.update(bytes.fromhex(sha256_file(path)))
    return digest.hexdigest()


def release_flags(profile: str = "release") -> list[str]:
    if profile == "debug":
        flags = ["profile=debug", "dev-opt-level=1", "locked"]
    elif profile == "fast":
        flags = ["profile=fast", "inherits=release", "lto=false", "incremental=true", "locked"]
    else:
        flags = ["profile=release", "opt-level=3", "lto=false", "codegen-units=16", "locked"]
    dirty = cargo_run.git(ROOT, "status", "--porcelain")
    if dirty:
        flags.append("source_worktree_dirty")
    return flags


def build_sim_bench(profile: str = "release") -> tuple[Path, dict]:
    command = ["build", "--locked", "--profile", profile, "-p", "vera20k-core", "--bin", "sim-bench"]
    started = time.monotonic()
    status = cargo_run.invoke(command, cwd=ROOT)
    if status != 0:
        raise DriverError(f"building sim-bench failed with status {status} after {time.monotonic() - started:.1f}s")
    binary, resolved = cargo_run.resolve_binary(ROOT, "sim-bench", profile)
    if binary is None:
        _, namespace = cargo_run.build_store(ROOT)
        candidate = cargo_run.owned_target(ROOT, namespace) / profile / ("sim-bench.exe" if os.name == "nt" else "sim-bench")
        if candidate.is_file():
            binary = candidate
            resolved = profile
    if binary is None or not Path(binary).is_file():
        raise DriverError("built sim-bench binary could not be resolved")
    return Path(binary), {"build_seconds": round(time.monotonic() - started, 1), "profile": resolved or profile, "command": command}


def resolve_existing_sim_bench(profile: str = "release") -> Path:
    binary, _ = cargo_run.resolve_binary(ROOT, "sim-bench", profile)
    if binary is not None and Path(binary).is_file():
        return Path(binary)
    _, namespace = cargo_run.build_store(ROOT)
    candidate = cargo_run.owned_target(ROOT, namespace) / profile / ("sim-bench.exe" if os.name == "nt" else "sim-bench")
    if candidate.is_file():
        return candidate
    raise DriverError("--no-build: no recorded release sim-bench binary; run once without --no-build")


def base_metadata(
    *,
    binary: Path,
    retail_dir: Path,
    map_path: Path,
    map_info: dict,
    hardware: dict,
    toolchain: dict,
    seed: int,
    threads: int,
    warmup: int,
    workload_name: str,
    tier_target: int,
    retail_rule_sha: str,
    profile: str = "release",
) -> dict:
    lock_sha = sha256_file(ROOT / "Cargo.lock")
    revision = cargo_run.git(ROOT, "rev-parse", "HEAD")
    if not re.fullmatch(r"[0-9a-f]{40}", revision):
        raise DriverError(f"unexpected git revision {revision!r}")
    execution = {
        "worker_threads": threads,
        "pacing": "unpaced",
        "target_tps": bench_tool.TARGET_TPS,
        "warmup_committed_frames": warmup,
        "snapshot": "disabled",
        "network": "disabled",
        "trace": "native_frame_profile+raw_activity_sidecar",
    }
    if warmup < bench_tool.MIN_WARMUP_FRAMES:
        execution["warmup_note"] = (
            f"short exploratory run: {warmup} committed warmup frames before the measured window; "
            "not the 300-frame acceptance warmup"
        )
    return {
        "schema": SCHEMA,
        "profile_id": "placeholder",
        "mode": "ordinary",
        "created_at": time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime()),
        "build": {
            "revision": revision,
            "lock_sha256": lock_sha,
            "binary_sha256": sha256_file(binary),
            "release_flags": release_flags(profile),
            "toolchain": toolchain,
        },
        "hardware": dict(hardware),
        "map": {
            "name": Path(map_path).name,
            "sha256": map_info["sha256"],
            "width": map_info["width"],
            "height": map_info["height"],
        },
        "seed": seed,
        "rules": {"name": "retail-rule-archives+map-ini", "sha256": retail_rule_sha},
        "commands": {"sha256": EMPTY_SHA256, "count": 0},
        "rng_policy": "separated_turn_stream",
        "ai_difficulty": "hard",
        "cpu_budget": {
            "logical_cpus": hardware["logical_cpus"],
            "max_threads": threads,
            "affinity": "all_logical_cpus",
            "cache_policy": "single_process_warm_cache",
        },
        "execution": execution,
        "workload": {
            "name": workload_name,
            "seat_count": map_info["starts"],
            "activity": {
                "active_units": 0,
                "eligible": 0,
                "logic_visited": 0,
                "meaningful_active": 0,
                "moving": 0,
                "attacking": 0,
                "mining": 0,
                "producing": 0,
                "structures": 0,
                "projectiles": 0,
                "dead": 0,
                "limbo": 0,
                "dummy": 0,
                "static": 0,
                "synthetic": 0,
            },
        },
    }


def per_run_metadata(base: dict, mode: str, profile_id: str) -> dict:
    meta = copy.deepcopy(base)
    meta["profile_id"] = profile_id
    meta["mode"] = mode
    meta["created_at"] = time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime())
    return meta


def run_command(
    *,
    binary: Path,
    retail_dir: Path,
    map_path: Path,
    seed: int,
    computers: int,
    threads: int,
    ticks: int,
    mode: str,
    tile: int,
    warmup: int,
    floor: int,
    meta_path: Path,
    profile_id: str,
    run_dir: Path,
) -> list[str]:
    return [
        str(binary),
        "--ra2-dir", str(retail_dir),
        "--map", str(map_path),
        "--scenario", "battle",
        "--seed", str(seed),
        "--difficulty", "hard",
        "--computers", str(computers),
        "--threads", str(threads),
        "--ticks", str(ticks),
        "--spatial-mode", mode,
        "--spatial-tile", str(tile),
        "--bench-warmup", str(warmup),
        "--bench-meta", str(meta_path),
        "--bench-profile-id", profile_id,
        "--bench-jsonl", str(run_dir / "profile.jsonl"),
        "--bench-csv", str(run_dir / "profile.csv"),
        "--bench-raw", str(run_dir / "raw-activity.jsonl"),
        "--bench-state", str(run_dir / "state.json"),
        "--battle-units", str(floor),
    ]


def parse_f7_stdout(text: str) -> dict:
    result: dict = {}
    for line in text.splitlines():
        if line.startswith("f7_profile "):
            for token in line.split()[1:]:
                if "=" in token:
                    key, value = token.split("=", 1)
                    result[key] = value
        if line.startswith("loaded "):
            match = re.search(r": (\d+) houses \((\d+) computer\)", line)
            if match:
                result["houses"] = int(match.group(1))
                result["computers"] = int(match.group(2))
        if line.startswith("final_hash="):
            result["final_hash"] = line.split("=", 1)[1].strip()
        if line.startswith("spatial_mode="):
            parts = dict(token.split("=", 1) for token in line.split() if "=" in token)
            result["spatial_mode"] = parts.get("spatial_mode")
            result["tile_side"] = parts.get("tile_side")
    return result


def verify_sidecar_binding(run_dir: Path, measured: int, profile_id: str) -> list[str]:
    """Bind raw activity, state summary and profile bytes to one run.

    Failure keeps the run's logs but marks its profile validation INVALID.
    """
    errors: list[str] = []
    raw_path = run_dir / "raw-activity.jsonl"
    state_path = run_dir / "state.json"
    if not raw_path.is_file():
        return ["raw-activity.jsonl missing"]
    if not state_path.is_file():
        return ["state.json missing"]
    frames: list[dict] = []
    summary = None
    try:
        for line in raw_path.read_text(encoding="utf-8").splitlines():
            if not line.strip():
                continue
            record = json.loads(line)
            kind = record.get("record")
            if kind == "frame":
                frames.append(record)
            elif kind == "summary":
                if summary is not None:
                    errors.append("duplicate raw summary record")
                summary = record
    except (OSError, ValueError) as error:
        return [f"cannot parse raw-activity.jsonl: {error}"]
    if summary is None:
        errors.append("raw summary record missing")
    if len(frames) != measured:
        errors.append(f"raw frame count {len(frames)} != measured {measured}")
    if summary is not None and summary.get("committed_frames") != measured:
        errors.append("raw summary committed_frames does not match measured window")
    previous_tick = None
    for frame in frames:
        tick = frame.get("tick")
        if frame.get("committed") is not True:
            errors.append(f"raw frame {tick}: not committed")
        if frame.get("correctness_ok") is not True:
            errors.append(f"raw frame {tick}: correctness_ok is not true")
        if not isinstance(tick, int) or (previous_tick is not None and tick != previous_tick + 1):
            errors.append(f"raw frame tick sequence broken at {tick}")
        previous_tick = tick if isinstance(tick, int) else previous_tick
    try:
        state = json.loads(state_path.read_text(encoding="utf-8"))
    except (OSError, ValueError) as error:
        errors.append(f"cannot parse state.json: {error}")
        return errors
    if state.get("profile_id") != profile_id:
        errors.append("state profile_id mismatch")
    if state.get("measured_frames") != measured:
        errors.append("state measured_frames does not match measured window")
    if state.get("error") is not None:
        errors.append("state records an error")
    if state.get("correctness_ok") is not True:
        errors.append("state correctness_ok is not true")
    if summary is not None:
        for key in ("profile_id", "start_state_hash", "final_state_hash", "activity", "activity_detail"):
            if summary.get(key) != state.get(key):
                errors.append(f"raw summary and state disagree on {key}")
        if summary.get("profile_id") != profile_id:
            errors.append("raw summary profile_id mismatch")
        if summary.get("correctness_ok") is not True:
            errors.append("raw summary correctness_ok is not true")
        for filename, digest_key in (("profile.jsonl", "profile_sha256"), ("profile.csv", "csv_sha256")):
            path = run_dir / filename
            expected = summary.get(digest_key)
            if not path.is_file():
                errors.append(f"{filename} missing")
                continue
            if not isinstance(expected, str) or len(expected) != 64:
                errors.append(f"raw summary missing {digest_key}")
                continue
            actual = hashlib.sha256(path.read_bytes()).hexdigest()
            if actual != expected:
                errors.append(f"{filename} sha256 does not match raw summary {digest_key}")
    return errors


def executed_run(
    *,
    args: argparse.Namespace,
    binary: Path,
    retail_dir: Path,
    tier: str,
    tier_target: int,
    map_path: Path,
    map_info: dict,
    base_meta: dict,
    mode: str,
    repeat: int,
    warmup: int,
    measured: int,
    root: Path,
) -> dict:
    ticks = warmup + measured
    profile_id = f"f7-{tier}-{mode}-r{repeat + 1}-{int(time.time())}-{os.getpid()}"
    run_dir = root / "runs" / tier / mode / f"repeat-{repeat + 1}"
    run_dir.mkdir(parents=True, exist_ok=False)
    meta = per_run_metadata(base_meta, mode, profile_id)
    meta_path = run_dir / "meta.json"
    meta_path.write_text(json.dumps(meta, indent=2) + "\n", encoding="utf-8", newline="\n")
    floor = tier_target if tier != "smoke" else 3000
    command = run_command(
        binary=binary,
        retail_dir=retail_dir,
        map_path=map_path,
        seed=args.seed,
        computers=map_info["starts"] - 1,
        threads=args.threads,
        ticks=ticks,
        mode=mode,
        tile=args.spatial_tile,
        warmup=warmup,
        floor=floor,
        meta_path=meta_path,
        profile_id=profile_id,
        run_dir=run_dir,
    )
    started = time.monotonic()
    env = {**os.environ, "RA2_DIR": str(retail_dir)}
    proc = subprocess.run(
        command,
        cwd=ROOT,
        env=env,
        capture_output=True,
        text=True,
        encoding="utf-8",
        errors="replace",
    )
    elapsed = time.monotonic() - started
    (run_dir / "stdout.log").write_text(proc.stdout, encoding="utf-8", newline="\n")
    (run_dir / "stderr.log").write_text(proc.stderr, encoding="utf-8", newline="\n")
    (run_dir / "command.json").write_text(
        json.dumps({"command": command, "cwd": str(ROOT), "elapsed_s": elapsed}, indent=2) + "\n",
        encoding="utf-8", newline="\n",
    )
    info = parse_f7_stdout(proc.stdout)
    record: dict = {
        "tier": tier,
        "mode": mode,
        "repeat": repeat + 1,
        "profile_id": profile_id,
        "command": command,
        "returncode": proc.returncode,
        "elapsed_s": round(elapsed, 3),
        "run_dir": str(run_dir),
        "ticks": ticks,
        "warmup": warmup,
        "measured_frames_requested": measured,
        "threads": args.threads,
        "stdout_fields": info,
        "profiles": {},
        "validation": {},
        "observed": None,
        "state": None,
    }
    if proc.returncode != 0:
        record["error"] = f"sim-bench exited {proc.returncode}"
        record["stderr_tail"] = "\n".join(proc.stderr.splitlines()[-20:])
        return record
    state_path = run_dir / "state.json"
    if state_path.is_file():
        record["state"] = json.loads(state_path.read_text(encoding="utf-8"))
    for fmt, filename in (("jsonl", "profile.jsonl"), ("csv", "profile.csv")):
        path = run_dir / filename
        record["profiles"][fmt] = str(path)
        if not path.is_file():
            record["validation"][fmt] = {"status": "INVALID", "errors": ["profile file missing"]}
            continue
        validation = bench_tool.validate_paths([str(path)])
        record["validation"][fmt] = {
            "status": validation["status"],
            "errors": validation["errors"],
            "reasons": validation["reasons"],
        }
    binding_errors = verify_sidecar_binding(run_dir, measured, profile_id)
    record["sidecar_binding"] = {
        "status": "VALID" if not binding_errors else "INVALID",
        "errors": binding_errors,
    }
    if binding_errors:
        record["error"] = "sidecar binding failed: " + "; ".join(binding_errors)
        for fmt in record["validation"]:
            record["validation"][fmt]["status"] = "INVALID"
            record["validation"][fmt]["errors"] = list(binding_errors)
    jsonl = run_dir / "profile.jsonl"
    if jsonl.is_file():
        try:
            profile = bench_tool.load_profile(str(jsonl))
            metrics = bench_tool.compute_metrics(
                [profile.frames],
                target_tps=bench_tool.TARGET_TPS,
                activity=profile.metadata["workload"]["activity"],
                seat_count=profile.metadata["workload"]["seat_count"],
                mode=profile.mode,
            )
            record["observed"] = {
                "frames": metrics["frames"],
                "measurement_wall_s": metrics["measurement_wall_s"],
                "native_tick_wall_total_s": metrics["native_tick_wall_total_s"],
                "wall_tps": metrics["wall_tps"],
                "compute_tps": metrics["compute_tps"],
                "tick_wall_ms": metrics["tick_wall_ms"],
                "overrun": metrics["overrun"],
                "activity": metrics["activity"],
                "rss_mib_max": metrics["rss_mib_max"],
                "complete_floor": (
                    metrics["frames"] >= bench_tool.MIN_COMMITTED_FRAMES
                    and metrics["measurement_wall_s"] >= bench_tool.MIN_WALL_SECONDS
                ),
            }
        except Exception as error:
            record["observed_error"] = f"{type(error).__name__}: {error}"
    record["summarize_gate"] = bench_tool.summarize_paths([str(jsonl)]) if jsonl.is_file() else None
    return record


def compare_tier(root: Path, tier: str, runs: list[dict]) -> dict:
    groups: dict[str, list[str]] = {mode: [] for mode in MODES}
    for run in runs:
        if run["returncode"] != 0:
            continue
        path = run["profiles"].get("jsonl")
        if not path or not Path(path).is_file():
            continue
        if run["validation"].get("jsonl", {}).get("status") == "INVALID":
            continue
        groups[run["mode"]].append(path)
    report = bench_tool.compare_paths(
        groups["ordinary"], groups["regional_serial"], groups["regional_parallel"]
    )
    hashes = {}
    for run in runs:
        state = run.get("state") or {}
        if state.get("final_state_hash"):
            hashes.setdefault(run["mode"], set()).add(state["final_state_hash"])
    all_hashes = set().union(*hashes.values()) if hashes else set()
    parity = {
        "final_state_hashes": {mode: sorted(values) for mode, values in hashes.items()},
        "equal_across_modes_and_repeats": len(all_hashes) == 1 if all_hashes else None,
    }
    return {
        "tier": tier,
        "compare": report,
        "state_hash_parity": parity,
        "paths": groups,
    }


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--retail-dir", type=Path, default=None, help="legal local retail asset directory (falls back to RA2_DIR)")
    parser.add_argument("--out-dir", type=Path, default=ROOT / "target" / "f7-bench")
    parser.add_argument("--run-id", default=time.strftime("%Y%m%d-%H%M%S"))
    parser.add_argument("--smoke", action="store_true", help="use tests/maps/battle.map (4 houses, 3120 units) with a short window")
    parser.add_argument("--tiers", default="3k,5k,10k,15k,20k", help="comma-separated tiers")
    parser.add_argument("--modes", default="ordinary,regional_serial,regional_parallel", help="comma-separated schema modes (ordinary,regional_serial,regional_parallel)")
    parser.add_argument("--repeat", type=int, default=1, help="repeats per (tier, mode)")
    parser.add_argument("--warmup", type=int, default=None, help="committed warmup frames (default 300; smoke 110)")
    parser.add_argument("--measured-frames", type=int, default=None, help="committed measured frames (default 60 exploratory; acceptance 3000; smoke 110)")
    parser.add_argument("--acceptance", action="store_true", help="preset 300 warmup + 3000 measured frames + 3 repeats")
    parser.add_argument("--threads", type=int, default=None, help="worker pool size (default: physical cores)")
    parser.add_argument("--seed", type=int, default=24301)
    parser.add_argument("--spatial-tile", type=int, default=64)
    parser.add_argument("--no-build", action="store_true")
    parser.add_argument("--profile", choices=("release", "fast", "debug"), default="release", help="Cargo profile for sim-bench (debug/fast only for technical smoke; timings are not acceptance measurements)")
    args = parser.parse_args(argv)

    retail_arg = args.retail_dir if args.retail_dir is not None else os.environ.get("RA2_DIR")
    if not retail_arg:
        parser.error("--retail-dir or RA2_DIR is required")
    retail_dir = Path(retail_arg).resolve()
    if not retail_dir.is_dir():
        parser.error(f"--retail-dir is not a directory: {retail_dir}")
    if args.acceptance:
        if args.smoke:
            parser.error("--acceptance cannot be combined with --smoke")
        warmup = args.warmup if args.warmup is not None else 300
        measured = args.measured_frames if args.measured_frames is not None else 3000
        repeats = args.repeat if args.repeat != 1 else 3
    elif args.smoke:
        warmup = args.warmup if args.warmup is not None else 110
        measured = args.measured_frames if args.measured_frames is not None else 200
        repeats = args.repeat
    else:
        warmup = args.warmup if args.warmup is not None else 300
        measured = args.measured_frames if args.measured_frames is not None else 60
        repeats = args.repeat
    if warmup < 0 or measured < 1 or repeats < 1:
        parser.error("warmup must be >= 0, measured frames >= 1 and repeats >= 1")
    if args.spatial_tile < 8 or args.spatial_tile > 512:
        parser.error("--spatial-tile must be between 8 and 512")
    modes = [mode.strip() for mode in args.modes.split(",") if mode.strip()]
    for mode in modes:
        if mode not in MODES:
            parser.error(f"unknown mode {mode!r}; expected one of {MODES}")
    if not modes:
        parser.error("--modes must name at least one mode")
    if args.smoke:
        tiers = ["smoke"]
    else:
        tiers = [tier.strip() for tier in args.tiers.split(",") if tier.strip()]
        unknown = [tier for tier in tiers if tier not in TIERS]
        if unknown or not tiers:
            parser.error(f"unknown/empty tiers {unknown or tiers}; expected from {list(TIERS)}")

    root = args.out_dir.resolve() / args.run_id
    if root.exists():
        parser.error(f"output directory already exists; refusing to overwrite: {root}")
    root.mkdir(parents=True, exist_ok=False)
    hardware = hardware_info()
    if args.threads is None:
        args.threads = max(1, min(hardware["physical_cores"], hardware["logical_cpus"]))
    if args.threads < 1 or args.threads > hardware["logical_cpus"]:
        parser.error(f"--threads must be within 1..={hardware['logical_cpus']}")
    toolchain = toolchain_info(args.profile)
    try:
        if args.no_build:
            binary = resolve_existing_sim_bench(args.profile)
            build_info = {"no_build": True}
        else:
            binary, build_info = build_sim_bench(args.profile)
    except DriverError as error:
        print(f"f7_bench: {error}", file=sys.stderr)
        return 1
    maps_dir = root / "maps"
    retail_rule_sources: dict[str, str] = {}
    print(
        f"f7_bench: root={root} binary={binary} threads={args.threads} warmup={warmup} "
        f"measured={measured} repeats={repeats} tiers={tiers} modes={modes}",
        flush=True,
    )
    report: dict = {
        "schema": "vera20k.f7.driver.v1",
        "started_at": time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime()),
        "retail_dir": str(retail_dir),
        "root": str(root),
        "binary": str(binary),
        "build_info": build_info,
        "hardware": hardware,
        "toolchain": toolchain,
        "profile": args.profile,
        "threads": args.threads,
        "seed": args.seed,
        "spatial_tile": args.spatial_tile,
        "warmup": warmup,
        "measured_frames": measured,
        "repeats": repeats,
        "tiers": {},
    }
    for tier in tiers:
        tier_started = time.monotonic()
        if tier == "smoke":
            map_path, map_info = smoke_map()
            target = 3000
            workload_name = "smoke_battle_4houses_3120units"
        else:
            info = TIERS[tier]
            map_path, map_info = write_tier_map(tier, maps_dir)
            target = info["target"]
            workload_name = f"battle_{tier}_{info['starts']}houses_{info['units_per_house']}uph"
        rules_sha = rules_fingerprint(retail_dir, map_path)
        retail_rule_sources[str(map_path)] = map_info["sha256"]
        base = base_metadata(
            binary=binary,
            retail_dir=retail_dir,
            map_path=map_path,
            map_info=map_info,
            hardware=hardware,
            toolchain=toolchain,
            seed=args.seed,
            threads=args.threads,
            warmup=warmup,
            workload_name=workload_name,
            tier_target=target,
            retail_rule_sha=rules_sha,
            profile=args.profile,
        )
        tier_report: dict = {
            "tier": tier,
            "map_path": str(map_path),
            "map": map_info,
            "target": target,
            "workload_name": workload_name,
            "runs": [],
            "compare": None,
        }
        report["tiers"][tier] = tier_report
        for mode in modes:
            for repeat in range(repeats):
                print(f"f7_bench: run tier={tier} mode={mode} repeat={repeat + 1}/{repeats}", flush=True)
                record = executed_run(
                    args=args,
                    binary=binary,
                    retail_dir=retail_dir,
                    tier=tier,
                    tier_target=target,
                    map_path=map_path,
                    map_info=map_info,
                    base_meta=base,
                    mode=mode,
                    repeat=repeat,
                    warmup=warmup,
                    measured=measured,
                    root=root,
                )
                tier_report["runs"].append(record)
                state = record.get("state") or {}
                observed = record.get("observed") or {}
                print(
                    f"f7_bench: done tier={tier} mode={mode} r={repeat + 1} rc={record['returncode']} "
                    f"elapsed={record['elapsed_s']}s frames={observed.get('frames')} "
                    f"wall_tps={observed.get('wall_tps')} compute_tps={observed.get('compute_tps')} "
                    f"final_hash={state.get('final_state_hash')} "
                    f"validate={record['validation'].get('jsonl', {}).get('status')}",
                    flush=True,
                )
        tier_report["compare"] = compare_tier(root, tier, tier_report["runs"])
        compare = tier_report["compare"]["compare"]
        parity = tier_report["compare"]["state_hash_parity"]
        print(
            f"f7_bench: tier={tier} compare_status={compare['status']} "
            f"hash_parity={parity['equal_across_modes_and_repeats']} "
            f"elapsed={time.monotonic() - tier_started:.1f}s",
            flush=True,
        )
    report["finished_at"] = time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime())
    report["rules_sources"] = retail_rule_sources
    report_path = root / "report.json"
    report_path.write_text(json.dumps(report, indent=2) + "\n", encoding="utf-8", newline="\n")
    print(f"f7_bench: report={report_path}", flush=True)
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
