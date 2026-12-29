"""Offline benchmark profile tooling for VERA20k Spatial Federation.

Reads retained JSONL/CSV profiles, validates only measurements that were
actually recorded, computes percentile/TPS/CPU/RSS summaries, and compares
matched ordinary / regional serial / regional parallel runs. It never runs
Cargo, the native engine or a real benchmark and never invents missing results.
"""
from __future__ import annotations

import argparse
import copy
import csv
from dataclasses import dataclass
from functools import cached_property
import hashlib
import io
import json
import math
from pathlib import Path
import re
import sys

TOOL = "tools.spatial_federation.bench"
SCHEMA = "vera20k.bench.v1"
MODES = ("ordinary", "regional_serial", "regional_parallel")
TARGET_TPS = 45.0
SPEEDUP_THRESHOLD = 1.25
MIN_REPEATS = 3
MIN_COMMITTED_FRAMES = 3000
MIN_WALL_SECONDS = 60.0
MIN_WARMUP_FRAMES = 300

_SHA256 = re.compile(r"^[0-9a-f]{64}$")
_GIT_SHA1 = re.compile(r"^[0-9a-f]{40}$")
_INT_TEXT = re.compile(r"^[+-]?[0-9]+$")

LIMITATIONS = [
    "Offline profile validation only: this tool does not launch Cargo, the native engine or a benchmark.",
    "Metadata (hardware, toolchain, revision, lock, commands and activity) is supplied by the producing harness; this tool checks consistency, not provenance.",
    "No real performance result is implied or fabricated; 45 TPS and 1.25x gates require authorized native measurements.",
]

CSV_COLUMNS = (
    "record", "metadata", "frame", "committed", "wall_start_ns",
    "native_tick_wall_ns", "phase_ns", "cpu_percent", "rss_bytes",
    "error", "correctness_ok",
)

ACTIVITY_REQUIRED = (
    "active_units", "eligible", "logic_visited", "meaningful_active",
    "moving", "attacking", "mining", "producing", "structures", "projectiles",
)
ACTIVITY_FORBIDDEN_ZERO = ("dead", "limbo", "dummy", "static", "synthetic")
ACTIVITY_ACTIONS = ("moving", "attacking", "mining", "producing")


@dataclass(frozen=True)
class Policy:
    target_tps: float = TARGET_TPS
    speedup_threshold: float = SPEEDUP_THRESHOLD
    min_repeats: int = MIN_REPEATS
    min_committed_frames: int = MIN_COMMITTED_FRAMES
    min_wall_seconds: float = MIN_WALL_SECONDS
    min_warmup_frames: int = MIN_WARMUP_FRAMES

    def as_dict(self):
        return {
            "target_tps": self.target_tps,
            "speedup_threshold": self.speedup_threshold,
            "min_repeats": self.min_repeats,
            "min_committed_frames": self.min_committed_frames,
            "min_wall_seconds": self.min_wall_seconds,
            "min_warmup_frames": self.min_warmup_frames,
        }


DEFAULT_POLICY = Policy()


class BenchError(Exception):
    """Base error for profile loading; .code is a stable report reason."""

    code = "bench_error"

    def __init__(self, message, code=None):
        super().__init__(message)
        if code is not None:
            self.code = code


class ProfileMissingError(BenchError):
    code = "profile_missing"


class ProfileFormatError(BenchError):
    code = "profile_format_error"


class ProfileValidationError(BenchError):
    code = "profile_validation_error"

    def __init__(self, errors):
        self.errors = list(errors)
        super().__init__("; ".join(self.errors))


@dataclass(frozen=True)
class Frame:
    frame: int
    committed: bool
    wall_start_ns: int
    native_tick_wall_ns: int
    phase_ns: dict
    cpu_percent: float
    rss_bytes: int
    correctness_ok: bool = True
    error: str | None = None


@dataclass
class Profile:
    metadata: dict
    frames: list
    fmt: str
    source: str
    file_sha256: str

    @property
    def mode(self):
        return self.metadata.get("mode") if isinstance(self.metadata, dict) else None

    @property
    def profile_id(self):
        return self.metadata.get("profile_id") if isinstance(self.metadata, dict) else None

    @cached_property
    def frames_sha256(self):
        rows = []
        for frame in self.frames:
            rows.append([
                frame.frame, frame.wall_start_ns, frame.native_tick_wall_ns,
                [[key, frame.phase_ns[key]] for key in sorted(frame.phase_ns)],
                float(frame.cpu_percent), frame.rss_bytes,
                frame.correctness_ok, frame.error,
            ])
        return hashlib.sha256(_canonical_json(rows).encode("utf-8")).hexdigest()


def _canonical_json(value):
    return json.dumps(value, sort_keys=True, separators=(",", ":"),
                      ensure_ascii=True, allow_nan=False)


def _is_int(value):
    return type(value) is int


def _is_number(value):
    return type(value) in (int, float) and math.isfinite(value)


def _is_text(value):
    return isinstance(value, str) and bool(value.strip())


def _is_sha256(value):
    return isinstance(value, str) and bool(_SHA256.fullmatch(value))


def _is_git_sha1(value):
    return isinstance(value, str) and bool(_GIT_SHA1.fullmatch(value))


def _round(value, digits=6):
    return round(float(value), digits)


def _check_keys(errors, obj, path, required, optional=()):
    for key in required:
        if key not in obj:
            errors.append(f"{path}.{key}: missing field")
    allowed = set(required) | set(optional)
    for key in sorted(set(obj) - allowed):
        errors.append(f"{path}.{key}: unexpected field")


def _object(errors, value, path, required, optional=()):
    if not isinstance(value, dict):
        errors.append(f"{path}: expected object")
        return None
    _check_keys(errors, value, path, required, optional)
    return value


def _str_field(errors, obj, key, path):
    if key in obj and not _is_text(obj[key]):
        errors.append(f"{path}.{key}: expected nonempty string")


def _int_field(errors, obj, key, path, minimum=None):
    if key not in obj:
        return
    value = obj[key]
    if not _is_int(value):
        errors.append(f"{path}.{key}: expected integer")
    elif minimum is not None and value < minimum:
        errors.append(f"{path}.{key}: must be >= {minimum}")


def _positive_number_field(errors, obj, key, path):
    if key not in obj:
        return
    value = obj[key]
    if not _is_number(value):
        errors.append(f"{path}.{key}: expected finite number")
    elif value <= 0:
        errors.append(f"{path}.{key}: must be > 0")


def _sha_field(errors, obj, key, path, git_sha=False):
    if key not in obj:
        return
    value = obj[key]
    if git_sha:
        if not _is_git_sha1(value):
            errors.append(f"{path}.{key}: expected 40 lowercase hex characters")
    elif not _is_sha256(value):
        errors.append(f"{path}.{key}: expected 64 lowercase hex characters")


def _validate_build(errors, build):
    obj = _object(errors, build, "metadata.build",
                  ["revision", "lock_sha256", "binary_sha256", "release_flags", "toolchain"])
    if obj is None:
        return
    _sha_field(errors, obj, "revision", "metadata.build", git_sha=True)
    _sha_field(errors, obj, "lock_sha256", "metadata.build")
    _sha_field(errors, obj, "binary_sha256", "metadata.build")
    if "release_flags" in obj:
        flags = obj["release_flags"]
        if not (isinstance(flags, list) and flags and all(_is_text(item) for item in flags)):
            errors.append("metadata.build.release_flags: expected nonempty list of strings")
    if "toolchain" in obj:
        tc = _object(errors, obj["toolchain"], "metadata.build.toolchain",
                     ["rustc", "cargo", "target", "profile"])
        if tc is not None:
            for key in ("rustc", "cargo", "target", "profile"):
                _str_field(errors, tc, key, "metadata.build.toolchain")


def _validate_hardware(errors, hardware):
    obj = _object(errors, hardware, "metadata.hardware",
                  ["cpu_model", "physical_cores", "logical_cpus", "memory_bytes", "os"])
    if obj is None:
        return
    _str_field(errors, obj, "cpu_model", "metadata.hardware")
    _str_field(errors, obj, "os", "metadata.hardware")
    _int_field(errors, obj, "physical_cores", "metadata.hardware", minimum=1)
    _int_field(errors, obj, "logical_cpus", "metadata.hardware", minimum=1)
    _int_field(errors, obj, "memory_bytes", "metadata.hardware", minimum=1)


def _validate_map(errors, map_value):
    obj = _object(errors, map_value, "metadata.map", ["name", "sha256", "width", "height"])
    if obj is None:
        return
    _str_field(errors, obj, "name", "metadata.map")
    _sha_field(errors, obj, "sha256", "metadata.map")
    _int_field(errors, obj, "width", "metadata.map", minimum=1)
    _int_field(errors, obj, "height", "metadata.map", minimum=1)


def _validate_rules(errors, rules):
    obj = _object(errors, rules, "metadata.rules", ["sha256"], optional=["name"])
    if obj is None:
        return
    _sha_field(errors, obj, "sha256", "metadata.rules")
    if "name" in obj:
        _str_field(errors, obj, "name", "metadata.rules")


def _validate_commands(errors, commands):
    obj = _object(errors, commands, "metadata.commands", ["sha256", "count"])
    if obj is None:
        return
    _sha_field(errors, obj, "sha256", "metadata.commands")
    _int_field(errors, obj, "count", "metadata.commands", minimum=0)


def _validate_cpu_budget(errors, cpu_budget):
    obj = _object(errors, cpu_budget, "metadata.cpu_budget",
                  ["logical_cpus", "max_threads", "affinity", "cache_policy"])
    if obj is None:
        return
    _int_field(errors, obj, "logical_cpus", "metadata.cpu_budget", minimum=1)
    _int_field(errors, obj, "max_threads", "metadata.cpu_budget", minimum=1)
    _str_field(errors, obj, "affinity", "metadata.cpu_budget")
    _str_field(errors, obj, "cache_policy", "metadata.cpu_budget")


def _validate_execution(errors, execution):
    required = [
        "worker_threads", "pacing", "target_tps", "warmup_committed_frames",
        "snapshot", "network", "trace",
    ]
    obj = _object(errors, execution, "metadata.execution", required, optional=["warmup_note"])
    if obj is None:
        return
    _int_field(errors, obj, "worker_threads", "metadata.execution", minimum=1)
    if "pacing" in obj and obj["pacing"] not in ("real_paced", "unpaced"):
        errors.append("metadata.execution.pacing: expected real_paced or unpaced")
    _positive_number_field(errors, obj, "target_tps", "metadata.execution")
    _int_field(errors, obj, "warmup_committed_frames", "metadata.execution", minimum=0)
    for key in ("snapshot", "network", "trace"):
        _str_field(errors, obj, key, "metadata.execution")
    if "warmup_note" in obj:
        _str_field(errors, obj, "warmup_note", "metadata.execution")
    warmup = obj.get("warmup_committed_frames")
    note = obj.get("warmup_note")
    if _is_int(warmup) and warmup < MIN_WARMUP_FRAMES and not _is_text(note):
        errors.append(
            f"metadata.execution.warmup: require >= {MIN_WARMUP_FRAMES} committed frames "
            "or a nonempty warmup_note describing the predeclared stable state"
        )


def _validate_activity(errors, activity):
    path = "metadata.workload.activity"
    if not isinstance(activity, dict):
        errors.append(f"{path}: expected object")
        return
    _check_keys(errors, activity, path, ACTIVITY_REQUIRED, optional=ACTIVITY_FORBIDDEN_ZERO)
    for key in ACTIVITY_REQUIRED:
        _int_field(errors, activity, key, path, minimum=0)
    for key in ACTIVITY_FORBIDDEN_ZERO:
        if key not in activity:
            continue
        value = activity[key]
        if not _is_int(value) or value < 0:
            errors.append(f"{path}.{key}: expected non-negative integer")
        elif value != 0:
            errors.append(f"{path}.{key}: must be 0; dead/limbo/dummy/static/synthetic rows cannot pad a workload")
    active = activity.get("active_units")
    eligible = activity.get("eligible")
    visited = activity.get("logic_visited")
    meaningful = activity.get("meaningful_active")
    if _is_int(active):
        if active <= 0:
            errors.append(f"{path}.active_units: must be > 0")
        if _is_int(meaningful) and meaningful != active:
            errors.append(
                f"{path}: active_units must equal meaningful_active; "
                "idle/static/dead/limbo/dummy rows cannot pad the workload"
            )
        if _is_int(meaningful) and _is_int(visited) and meaningful > visited:
            errors.append(f"{path}.meaningful_active: must not exceed logic_visited")
        if _is_int(visited) and _is_int(eligible) and visited > eligible:
            errors.append(f"{path}.logic_visited: must not exceed eligible")
        # moving/attacking/mining are peak per-frame mobile-unit counts;
        # producing counts running native factory holders (structures), so it
        # is reported independently rather than bounded by active mobile units.
        for action in ("moving", "attacking", "mining"):
            value = activity.get(action)
            if _is_int(value) and value > active:
                errors.append(f"{path}.{action}: must not exceed active_units")
        action_values = [activity.get(action) for action in ACTIVITY_ACTIONS]
        if all(_is_int(value) for value in action_values) and sum(action_values) <= 0:
            errors.append(f"{path}: at least one of moving/attacking/mining/producing must be positive")


def _validate_workload(errors, workload):
    obj = _object(errors, workload, "metadata.workload", ["name", "seat_count", "activity"])
    if obj is None:
        return
    _str_field(errors, obj, "name", "metadata.workload")
    _int_field(errors, obj, "seat_count", "metadata.workload", minimum=1)
    if "activity" in obj:
        _validate_activity(errors, obj["activity"])


def validate_metadata(meta):
    errors = []
    if not isinstance(meta, dict):
        return ["metadata: expected object"]
    required = [
        "schema", "profile_id", "mode", "build", "hardware", "map", "seed",
        "rules", "commands", "rng_policy", "ai_difficulty", "cpu_budget",
        "execution", "workload",
    ]
    _check_keys(errors, meta, "metadata", required, optional=["created_at"])
    if "schema" in meta and meta["schema"] != SCHEMA:
        errors.append(f"metadata.schema: expected {SCHEMA!r}")
    _str_field(errors, meta, "profile_id", "metadata")
    if "mode" in meta and meta["mode"] not in MODES:
        errors.append(f"metadata.mode: expected one of {list(MODES)!r}")
    if "created_at" in meta:
        _str_field(errors, meta, "created_at", "metadata")
    if "seed" in meta:
        value = meta["seed"]
        if not _is_int(value) or value < 0:
            errors.append("metadata.seed: expected non-negative integer")
    _str_field(errors, meta, "rng_policy", "metadata")
    _str_field(errors, meta, "ai_difficulty", "metadata")
    if "build" in meta:
        _validate_build(errors, meta["build"])
    if "hardware" in meta:
        _validate_hardware(errors, meta["hardware"])
    if "map" in meta:
        _validate_map(errors, meta["map"])
    if "rules" in meta:
        _validate_rules(errors, meta["rules"])
    if "commands" in meta:
        _validate_commands(errors, meta["commands"])
    if "cpu_budget" in meta:
        _validate_cpu_budget(errors, meta["cpu_budget"])
    if "execution" in meta:
        _validate_execution(errors, meta["execution"])
    if "workload" in meta:
        _validate_workload(errors, meta["workload"])
    # Cross-field budget checks.
    hardware = meta.get("hardware")
    budget = meta.get("cpu_budget")
    execution = meta.get("execution")
    if isinstance(hardware, dict) and isinstance(budget, dict):
        hw_logical = hardware.get("logical_cpus")
        hw_physical = hardware.get("physical_cores")
        budget_logical = budget.get("logical_cpus")
        budget_threads = budget.get("max_threads")
        if _is_int(hw_logical) and _is_int(hw_physical) and hw_physical > hw_logical:
            errors.append("metadata.hardware.physical_cores: must not exceed logical_cpus")
        if _is_int(hw_logical) and _is_int(budget_logical) and budget_logical > hw_logical:
            errors.append("metadata.cpu_budget.logical_cpus: must not exceed hardware.logical_cpus")
        if _is_int(budget_logical) and _is_int(budget_threads) and budget_threads > budget_logical:
            errors.append("metadata.cpu_budget.max_threads: must not exceed cpu_budget.logical_cpus")
        if isinstance(execution, dict):
            workers = execution.get("worker_threads")
            if _is_int(workers) and _is_int(budget_threads) and workers > budget_threads:
                errors.append("metadata.execution.worker_threads: must not exceed cpu_budget.max_threads")
    return errors


def _validate_frames(frames, metadata):
    errors = []
    if not frames:
        return errors
    budget = metadata.get("cpu_budget") if isinstance(metadata, dict) else None
    logical = budget.get("logical_cpus") if isinstance(budget, dict) else None
    if not _is_int(logical) or logical <= 0:
        logical = None
    phase_keys = None
    previous = None
    for index, frame in enumerate(frames):
        where = f"frames[{index}] (frame {frame.frame})"
        if frame.committed is not True:
            errors.append(f"{where}: not committed; profiles may contain only actual committed frames")
        if frame.correctness_ok is not True:
            errors.append(f"{where}: correctness_ok is false; failed run is invalid")
        if frame.error not in (None, ""):
            errors.append(f"{where}: recorded error: {frame.error}")
        if frame.frame < 0:
            errors.append(f"{where}: frame index must be non-negative")
        if frame.wall_start_ns < 0:
            errors.append(f"{where}: wall_start_ns must be non-negative")
        if frame.native_tick_wall_ns <= 0:
            errors.append(f"{where}: native_tick_wall_ns must be positive")
        if not frame.phase_ns:
            errors.append(f"{where}: phase_ns must not be empty")
        else:
            keys = tuple(sorted(frame.phase_ns))
            if phase_keys is None:
                phase_keys = keys
            elif keys != phase_keys:
                errors.append(
                    f"{where}: phase set {list(keys)} differs from first frame {list(phase_keys)}"
                )
            phase_total = 0
            phase_ok = True
            for name, value in frame.phase_ns.items():
                if not _is_text(name):
                    errors.append(f"{where}: phase name must be a nonempty string")
                    phase_ok = False
                if not _is_int(value) or value < 0:
                    errors.append(f"{where}: phase {name!r} timing must be a non-negative integer ns")
                    phase_ok = False
                else:
                    phase_total += value
            if phase_ok and phase_total > frame.native_tick_wall_ns:
                errors.append(
                    f"{where}: phase timings sum ({phase_total} ns) exceeds "
                    f"native_tick_wall_ns ({frame.native_tick_wall_ns} ns)"
                )
        if not _is_number(frame.cpu_percent) or frame.cpu_percent < 0:
            errors.append(f"{where}: cpu_percent must be a non-negative finite number")
        elif logical is not None and frame.cpu_percent > logical * 100:
            errors.append(
                f"{where}: cpu_percent {frame.cpu_percent} exceeds "
                f"cpu_budget.logical_cpus*100 ({logical * 100})"
            )
        if not _is_int(frame.rss_bytes) or frame.rss_bytes <= 0:
            errors.append(f"{where}: rss_bytes must be a positive integer")
        if previous is not None:
            if frame.frame != previous.frame + 1:
                errors.append(
                    f"{where}: committed frame sequence must be consecutive and unique "
                    f"(previous {previous.frame})"
                )
            previous_end = previous.wall_start_ns + previous.native_tick_wall_ns
            if frame.wall_start_ns < previous_end:
                errors.append(
                    f"{where}: wall_start_ns overlaps previous tick end ({previous_end} ns)"
                )
        previous = frame
    return errors


def validate_profile(profile):
    errors = validate_metadata(profile.metadata)
    errors.extend(_validate_frames(profile.frames, profile.metadata))
    return errors


def _reject_constant(value):
    raise ValueError(f"non-finite JSON constant {value}")


def _json_loads(text, location):
    try:
        return json.loads(text, parse_constant=_reject_constant)
    except (json.JSONDecodeError, ValueError) as exc:
        raise ProfileFormatError(f"{location}: invalid JSON: {exc}") from exc


def _make_frame(raw, location):
    if not isinstance(raw, dict):
        raise ProfileFormatError(f"{location}: frame must be an object")
    required = {
        "frame", "committed", "wall_start_ns", "native_tick_wall_ns",
        "phase_ns", "cpu_percent", "rss_bytes",
    }
    allowed = required | {"correctness_ok", "error"}
    missing = required - set(raw)
    if missing:
        raise ProfileFormatError(f"{location}: missing frame field(s): {sorted(missing)}")
    unknown = set(raw) - allowed
    if unknown:
        raise ProfileFormatError(f"{location}: unexpected frame field(s): {sorted(unknown)}")
    def need_int(key):
        value = raw[key]
        if not _is_int(value):
            raise ProfileFormatError(f"{location}: {key} must be an integer")
        return value
    frame = need_int("frame")
    committed = raw["committed"]
    if type(committed) is not bool:
        raise ProfileFormatError(f"{location}: committed must be a boolean")
    wall_start = need_int("wall_start_ns")
    wall_ns = need_int("native_tick_wall_ns")
    phase = raw["phase_ns"]
    if not isinstance(phase, dict):
        raise ProfileFormatError(f"{location}: phase_ns must be an object")
    phase_clean = {}
    for name, value in phase.items():
        if not _is_text(name):
            raise ProfileFormatError(f"{location}: phase_ns keys must be nonempty strings")
        if not _is_int(value):
            raise ProfileFormatError(f"{location}: phase_ns.{name} must be an integer")
        phase_clean[name] = value
    cpu_percent = raw["cpu_percent"]
    if not _is_number(cpu_percent):
        raise ProfileFormatError(f"{location}: cpu_percent must be a finite number")
    rss_bytes = need_int("rss_bytes")
    correctness_ok = raw.get("correctness_ok", True)
    if type(correctness_ok) is not bool:
        raise ProfileFormatError(f"{location}: correctness_ok must be a boolean")
    error = raw.get("error")
    if error is not None and not isinstance(error, str):
        raise ProfileFormatError(f"{location}: error must be a string or null")
    return Frame(
        frame=frame, committed=committed, wall_start_ns=wall_start,
        native_tick_wall_ns=wall_ns, phase_ns=phase_clean,
        cpu_percent=float(cpu_percent), rss_bytes=rss_bytes,
        correctness_ok=correctness_ok, error=error,
    )


def parse_jsonl(text, source="<string>"):
    if not text.strip():
        raise ProfileMissingError(f"{source}: profile is empty", code="empty_profile")
    metadata = None
    metadata_seen = False
    frames = []
    for line_number, line in enumerate(text.splitlines(), 1):
        if not line.strip():
            continue
        location = f"{source}:{line_number}"
        obj = _json_loads(line, location)
        if not isinstance(obj, dict):
            raise ProfileFormatError(f"{location}: record must be a JSON object")
        kind = obj.get("record")
        if kind == "run":
            if metadata_seen:
                raise ProfileFormatError(f"{location}: multiple run records")
            if frames:
                raise ProfileFormatError(f"{location}: run record must precede frame records")
            if set(obj) != {"record", "metadata"}:
                raise ProfileFormatError(f"{location}: run record must contain exactly record and metadata")
            if not isinstance(obj["metadata"], dict):
                raise ProfileFormatError(f"{location}: metadata must be an object")
            metadata = obj["metadata"]
            metadata_seen = True
        elif kind == "frame":
            if not metadata_seen:
                raise ProfileFormatError(f"{location}: frame record before run record")
            raw = {key: value for key, value in obj.items() if key != "record"}
            frames.append(_make_frame(raw, location))
        else:
            raise ProfileFormatError(f"{location}: unknown record type {kind!r}")
    if not metadata_seen:
        raise ProfileFormatError(f"{source}: missing run record")
    return metadata, frames


def _csv_bool(text, location):
    value = text.strip()
    if value == "true":
        return True
    if value == "false":
        return False
    raise ProfileFormatError(f"{location}: expected true or false, got {text!r}")


def _csv_int(text, location):
    value = text.strip()
    if not _INT_TEXT.fullmatch(value):
        raise ProfileFormatError(f"{location}: expected integer, got {text!r}")
    return int(value)


def _csv_float(text, location):
    value = text.strip()
    if not value:
        raise ProfileFormatError(f"{location}: expected float, got empty value")
    try:
        parsed = float(value)
    except ValueError as exc:
        raise ProfileFormatError(f"{location}: expected float, got {text!r}") from exc
    if not math.isfinite(parsed):
        raise ProfileFormatError(f"{location}: expected finite float, got {text!r}")
    return parsed


def parse_csv(text, source="<string>"):
    if not text.strip():
        raise ProfileMissingError(f"{source}: profile is empty", code="empty_profile")
    reader = csv.DictReader(io.StringIO(text, newline=""))
    if reader.fieldnames is None:
        raise ProfileFormatError(f"{source}: missing CSV header")
    if len(reader.fieldnames) != len(set(reader.fieldnames)):
        raise ProfileFormatError(f"{source}: duplicate CSV columns")
    if set(reader.fieldnames) != set(CSV_COLUMNS):
        missing = sorted(set(CSV_COLUMNS) - set(reader.fieldnames))
        extra = sorted(set(reader.fieldnames) - set(CSV_COLUMNS))
        raise ProfileFormatError(f"{source}: unexpected CSV columns (missing={missing}, extra={extra})")
    metadata = None
    metadata_seen = False
    frames = []
    row_count = 0
    for row_number, row in enumerate(reader, 2):
        if None in row:
            raise ProfileFormatError(f"{source}:{row_number}: too many CSV fields")
        if all(value is None or value == "" for value in row.values()):
            continue
        row_count += 1
        location = f"{source}:{row_number}"
        for key in CSV_COLUMNS:
            if row.get(key) is None:
                raise ProfileFormatError(f"{location}: missing CSV field {key}")
        kind = row["record"].strip()
        if kind == "run":
            if metadata_seen:
                raise ProfileFormatError(f"{location}: multiple run records")
            if frames:
                raise ProfileFormatError(f"{location}: run record must precede frame records")
            for key in CSV_COLUMNS:
                if key not in ("record", "metadata") and row[key] != "":
                    raise ProfileFormatError(f"{location}: run row field {key} must be empty")
            if not row["metadata"].strip():
                raise ProfileFormatError(f"{location}: run row metadata is empty")
            meta = _json_loads(row["metadata"], f"{location} metadata")
            if not isinstance(meta, dict):
                raise ProfileFormatError(f"{location}: metadata must be an object")
            metadata = meta
            metadata_seen = True
        elif kind == "frame":
            if not metadata_seen:
                raise ProfileFormatError(f"{location}: frame record before run record")
            if row["metadata"] != "":
                raise ProfileFormatError(f"{location}: frame row metadata must be empty")
            raw = {
                "frame": _csv_int(row["frame"], f"{location} frame"),
                "committed": _csv_bool(row["committed"], f"{location} committed"),
                "wall_start_ns": _csv_int(row["wall_start_ns"], f"{location} wall_start_ns"),
                "native_tick_wall_ns": _csv_int(
                    row["native_tick_wall_ns"], f"{location} native_tick_wall_ns"
                ),
                "phase_ns": _json_loads(row["phase_ns"], f"{location} phase_ns"),
                "cpu_percent": _csv_float(row["cpu_percent"], f"{location} cpu_percent"),
                "rss_bytes": _csv_int(row["rss_bytes"], f"{location} rss_bytes"),
                "error": None if row["error"] == "" else row["error"],
                "correctness_ok": (
                    True if row["correctness_ok"] == ""
                    else _csv_bool(row["correctness_ok"], f"{location} correctness_ok")
                ),
            }
            frames.append(_make_frame(raw, location))
        else:
            raise ProfileFormatError(f"{location}: unknown record type {kind!r}")
    if row_count == 0:
        raise ProfileMissingError(f"{source}: CSV contains no records", code="empty_profile")
    if not metadata_seen:
        raise ProfileFormatError(f"{source}: missing run record")
    return metadata, frames


def load_profile(path):
    file_path = Path(path)
    if not file_path.exists() or not file_path.is_file():
        raise ProfileMissingError(f"profile not found: {path}")
    try:
        data = file_path.read_bytes()
    except OSError as exc:
        raise ProfileMissingError(f"cannot read profile {path}: {exc}") from exc
    if not data.strip():
        raise ProfileMissingError(f"{path}: profile is empty", code="empty_profile")
    try:
        text = data.decode("utf-8")
    except UnicodeDecodeError as exc:
        raise ProfileFormatError(f"{path}: profile is not valid UTF-8: {exc}") from exc
    suffix = file_path.suffix.lower()
    if suffix == ".csv":
        fmt = "csv"
    elif suffix in (".jsonl", ".ndjson", ".json"):
        fmt = "jsonl"
    else:
        fmt = "jsonl" if text.lstrip().startswith("{") else "csv"
    if fmt == "csv":
        metadata, frames = parse_csv(text, str(path))
    else:
        metadata, frames = parse_jsonl(text, str(path))
    profile = Profile(
        metadata=metadata, frames=frames, fmt=fmt,
        source=str(file_path.resolve()),
        file_sha256=hashlib.sha256(data).hexdigest(),
    )
    errors = validate_profile(profile)
    if errors:
        raise ProfileValidationError(errors)
    return profile


def percentile(sorted_values, p):
    """Linear-interpolation percentile (numpy/Excel PERCENTILE.INC)."""
    if not sorted_values:
        raise ValueError("percentile requires at least one sample")
    if not 0.0 <= p <= 1.0:
        raise ValueError("percentile must be within [0, 1]")
    rank = (len(sorted_values) - 1) * p
    lower = math.floor(rank)
    upper = math.ceil(rank)
    if lower == upper:
        return float(sorted_values[lower])
    fraction = rank - lower
    low = sorted_values[lower]
    high = sorted_values[upper]
    return low + (high - low) * fraction


def summary_stats(values):
    if not values:
        raise ValueError("summary_stats requires at least one sample")
    ordered = sorted(float(value) for value in values)
    return {
        "count": len(ordered),
        "min": _round(ordered[0]),
        "p50": _round(percentile(ordered, 0.50)),
        "p95": _round(percentile(ordered, 0.95)),
        "p99": _round(percentile(ordered, 0.99)),
        "max": _round(ordered[-1]),
        "mean": _round(math.fsum(ordered) / len(ordered)),
    }


def _wall_span_ns(frames):
    return (frames[-1].wall_start_ns + frames[-1].native_tick_wall_ns) - frames[0].wall_start_ns


def compute_metrics(frame_groups, target_tps=TARGET_TPS, activity=None, seat_count=None, mode=None):
    """Compute statistics from actual committed frames grouped by repeat."""
    if not frame_groups or any(not group for group in frame_groups):
        raise ValueError("compute_metrics requires nonempty frame groups")
    if not _is_number(target_tps) or target_tps <= 0:
        raise ValueError("target_tps must be positive")
    frames = [frame for group in frame_groups for frame in group]
    count = len(frames)
    compute_ns = sum(frame.native_tick_wall_ns for frame in frames)
    wall_ns = sum(_wall_span_ns(group) for group in frame_groups)
    if compute_ns <= 0 or wall_ns <= 0:
        raise ValueError("frame wall times must be positive")
    tick_stats = summary_stats([frame.native_tick_wall_ns / 1_000_000.0 for frame in frames])
    phases = {}
    phase_names = sorted(frames[0].phase_ns)
    compute_ms = compute_ns / 1_000_000.0
    for name in phase_names:
        values_ms = [frame.phase_ns[name] / 1_000_000.0 for frame in frames]
        stats = summary_stats(values_ms)
        stats["sum_ms"] = _round(math.fsum(values_ms))
        stats["share_of_tick"] = _round(math.fsum(values_ms) / compute_ms)
        phases[name] = stats
    overrun_count = sum(1 for frame in frames if frame.native_tick_wall_ns * target_tps > 1_000_000_000)
    wall_tps = count * 1_000_000_000.0 / wall_ns
    compute_tps = count * 1_000_000_000.0 / compute_ns
    metrics = {
        "frames": count,
        "committed_frames": count,
        "tick_wall_ms": tick_stats,
        "measurement_wall_s": _round(wall_ns / 1_000_000_000.0, 9),
        "native_tick_wall_total_s": _round(compute_ns / 1_000_000_000.0, 9),
        "wall_tps": _round(wall_tps),
        "compute_tps": _round(compute_tps),
        "wall_to_compute_ratio": _round(wall_ns / compute_ns),
        "overrun": {
            "target_tps": target_tps,
            "budget_ms": _round(1000.0 / target_tps),
            "frames": count,
            "count": overrun_count,
            "ratio": _round(overrun_count / count),
            "all_within_budget": overrun_count == 0,
        },
        "phases": phases,
        "cpu_percent": summary_stats([frame.cpu_percent for frame in frames]),
        "rss_bytes": summary_stats([float(frame.rss_bytes) for frame in frames]),
        "rss_mib_max": _round(max(frame.rss_bytes for frame in frames) / (1024.0 * 1024.0)),
    }
    if mode is not None:
        metrics["mode"] = mode
    if seat_count is not None:
        metrics["seat_count"] = seat_count
    if activity is not None:
        metrics["activity"] = copy.deepcopy(activity)
    return metrics


def profile_metrics(profile, policy=DEFAULT_POLICY):
    workload = profile.metadata["workload"]
    metrics = compute_metrics(
        [profile.frames], target_tps=policy.target_tps,
        activity=workload["activity"], seat_count=workload["seat_count"],
        mode=profile.mode,
    )
    metrics["profile_id"] = profile.profile_id
    metrics["path"] = profile.source
    return metrics


def aggregate_metrics(profiles, policy=DEFAULT_POLICY):
    if not profiles:
        raise ValueError("aggregate_metrics requires at least one profile")
    first = profiles[0]
    workload = first.metadata["workload"]
    metrics = compute_metrics(
        [profile.frames for profile in profiles], target_tps=policy.target_tps,
        activity=workload["activity"], seat_count=workload["seat_count"],
        mode=first.mode,
    )
    per_repeat = []
    wall_tps_values = []
    compute_tps_values = []
    for profile in profiles:
        repeat = compute_metrics([profile.frames], target_tps=policy.target_tps)
        wall_tps_values.append(repeat["wall_tps"])
        compute_tps_values.append(repeat["compute_tps"])
        per_repeat.append({
            "profile_id": profile.profile_id,
            "path": profile.source,
            "frames": repeat["frames"],
            "measurement_wall_s": repeat["measurement_wall_s"],
            "native_tick_wall_total_s": repeat["native_tick_wall_total_s"],
            "wall_tps": repeat["wall_tps"],
            "compute_tps": repeat["compute_tps"],
            "tick_wall_ms": repeat["tick_wall_ms"],
            "overrun": repeat["overrun"],
        })
    metrics["repeats"] = len(profiles)
    metrics["profile_ids"] = [profile.profile_id for profile in profiles]
    metrics["per_repeat"] = per_repeat
    metrics["repeat_spread"] = {
        "wall_tps": {
            "min": _round(min(wall_tps_values)),
            "max": _round(max(wall_tps_values)),
            "mean": _round(math.fsum(wall_tps_values) / len(wall_tps_values)),
        },
        "compute_tps": {
            "min": _round(min(compute_tps_values)),
            "max": _round(max(compute_tps_values)),
            "mean": _round(math.fsum(compute_tps_values) / len(compute_tps_values)),
        },
    }
    return metrics


def _mode_totals(profiles):
    frames = sum(len(profile.frames) for profile in profiles)
    compute_ns = sum(
        frame.native_tick_wall_ns for profile in profiles for frame in profile.frames
    )
    wall_ns = sum(_wall_span_ns(profile.frames) for profile in profiles)
    return {
        "frames": frames,
        "compute_ns": compute_ns,
        "wall_ns": wall_ns,
        "compute_tps": frames * 1_000_000_000.0 / compute_ns,
        "wall_tps": frames * 1_000_000_000.0 / wall_ns,
    }


def flatten_metadata(value, prefix=""):
    if isinstance(value, dict):
        flattened = {}
        for key in sorted(value):
            child = f"{prefix}.{key}" if prefix else key
            flattened.update(flatten_metadata(value[key], child))
        return flattened
    return {prefix: value}


def diff_metadata(labelled):
    """Return dotted field mismatches across [(label, metadata_subset), ...]."""
    flattened = [(label, flatten_metadata(subset)) for label, subset in labelled]
    keys = sorted(set().union(*(flat.keys() for _, flat in flattened))) if flattened else []
    mismatches = []
    for key in keys:
        present = [key in flat for _, flat in flattened]
        if all(present):
            values = [flat[key] for _, flat in flattened]
            if all(value == values[0] for value in values[1:]):
                continue
        elif not any(present):
            continue
        mismatch_values = {
            label: flat[key] if key in flat else None
            for label, flat in flattened
        }
        mismatches.append({"field": key, "values": mismatch_values})
    return mismatches


def comparable_metadata(meta):
    """Feedback for repeats of one point: exclude per-run identifiers only."""
    return {key: copy.deepcopy(value) for key, value in meta.items()
            if key not in ("profile_id", "created_at")}


def matching_metadata(meta):
    """Metadata that must match across ordinary/serial/parallel runs."""
    out = {}
    for key in (
        "schema", "build", "hardware", "map", "seed", "rules", "commands",
        "rng_policy", "ai_difficulty", "cpu_budget", "workload",
    ):
        out[key] = copy.deepcopy(meta[key])
    execution = meta["execution"]
    out["execution"] = {
        key: copy.deepcopy(value) for key, value in execution.items()
        if key != "worker_threads"
    }
    return out


def _sample_floor_reasons(profile, policy):
    count = len(profile.frames)
    if count == 0:
        return ["no_committed_frames"]
    reasons = []
    if count < policy.min_committed_frames:
        reasons.append("insufficient_committed_frames")
    wall_s = _wall_span_ns(profile.frames) / 1_000_000_000.0
    if wall_s < policy.min_wall_seconds:
        reasons.append("insufficient_wall_seconds")
    return reasons


def _duplicate_errors(labelled_profiles):
    errors = []
    getters = (
        ("profile_id", lambda profile: profile.profile_id),
        ("file_sha256", lambda profile: profile.file_sha256),
        ("frames_sha256", lambda profile: profile.frames_sha256),
        ("source", lambda profile: profile.source),
    )
    for kind, getter in getters:
        seen = {}
        for label, profile in labelled_profiles:
            value = getter(profile)
            if value in seen:
                errors.append(
                    f"duplicate {kind} across samples: {value!r} ({seen[value]} and {label})"
                )
            else:
                seen[value] = label
    return errors


def _repeat_mismatches(mode, profiles):
    labels = [(f"repeat{index}:{profile.profile_id}", comparable_metadata(profile.metadata))
              for index, profile in enumerate(profiles)]
    mismatches = diff_metadata(labels)
    for mismatch in mismatches:
        mismatch["scope"] = f"repeats:{mode}"
    return mismatches


def _mode_mismatches(groups):
    labelled = [(mode, matching_metadata(groups[mode][0].metadata))
                for mode in MODES if groups.get(mode)]
    mismatches = diff_metadata(labelled)
    for mismatch in mismatches:
        mismatch["scope"] = "modes"
    return mismatches


def _load_entry(path):
    entry = {"path": str(path)}
    try:
        profile = load_profile(path)
    except ProfileMissingError as exc:
        entry.update(status="NOT_RUN", reasons=[exc.code], errors=[])
        return None, entry
    except ProfileValidationError as exc:
        entry.update(status="INVALID", reasons=[], errors=list(exc.errors))
        return None, entry
    except ProfileFormatError as exc:
        entry.update(status="INVALID", reasons=[], errors=[str(exc)])
        return None, entry
    entry.update(
        format=profile.fmt, profile_id=profile.profile_id, mode=profile.mode,
        committed_frames=len(profile.frames),
    )
    if not profile.frames:
        entry.update(status="NOT_RUN", reasons=["no_committed_frames"], errors=[])
        return profile, entry
    entry.update(status="VALID", reasons=[], errors=[])
    return profile, entry


def validate_paths(paths, policy=DEFAULT_POLICY):
    entries = []
    for path in paths:
        _, entry = _load_entry(path)
        entries.append(entry)
    if not paths:
        status = "NOT_RUN"
        reasons = ["no_profiles"]
    elif any(entry["status"] == "INVALID" for entry in entries):
        status = "INVALID"
        reasons = [f"{entry['path']}: {reason}" for entry in entries
                   if entry["status"] == "NOT_RUN" for reason in entry["reasons"]]
    elif any(entry["status"] == "NOT_RUN" for entry in entries):
        status = "NOT_RUN"
        reasons = [f"{entry['path']}: {reason}" for entry in entries
                   if entry["status"] == "NOT_RUN" for reason in entry["reasons"]]
    else:
        status = "VALID"
        reasons = []
    errors = [f"{entry['path']}: {error}" for entry in entries
              if entry["status"] == "INVALID" for error in entry["errors"]]
    return {
        "tool": TOOL,
        "schema": SCHEMA,
        "command": "validate",
        "status": status,
        "valid": status == "VALID",
        "profiles": entries,
        "errors": errors,
        "reasons": reasons,
        "policy": policy.as_dict(),
        "limitations": list(LIMITATIONS),
    }


def summarize_paths(paths, policy=DEFAULT_POLICY):
    entries = []
    loaded = []
    errors = []
    reasons = []
    if not paths:
        reasons.append("no_profiles")
    for path in paths:
        profile, entry = _load_entry(path)
        entry["metrics"] = None
        if entry["status"] == "INVALID":
            errors.append(f"{entry['path']}: " + "; ".join(entry["errors"]))
            entries.append(entry)
            continue
        if entry["status"] == "NOT_RUN":
            reasons.extend(f"{entry['path']}: {reason}" for reason in entry["reasons"])
            entries.append(entry)
            continue
        floor_reasons = _sample_floor_reasons(profile, policy)
        entry["observed_frames"] = len(profile.frames)
        entry["observed_wall_s"] = _round(_wall_span_ns(profile.frames) / 1_000_000_000.0, 9)
        if floor_reasons:
            entry.update(status="NOT_RUN", reasons=floor_reasons)
            reasons.extend(f"{entry['path']}: {reason}" for reason in floor_reasons)
            entries.append(entry)
            continue
        entry["metrics"] = profile_metrics(profile, policy)
        loaded.append(profile)
        entries.append(entry)
    mismatches = []
    if len(loaded) > 1:
        for error in _duplicate_errors([(profile.source, profile) for profile in loaded]):
            errors.append(error)
        for mismatch in _repeat_mismatches("summarize", loaded):
            mismatches.append(mismatch)
            errors.append(f"metadata mismatch (summarize): {mismatch['field']}")
    if errors:
        status = "INVALID"
    elif reasons:
        status = "NOT_RUN"
    else:
        status = "OK"
    aggregate = aggregate_metrics(loaded, policy) if status == "OK" else None
    return {
        "tool": TOOL,
        "schema": SCHEMA,
        "command": "summarize",
        "status": status,
        "ok": status == "OK",
        "profiles": entries,
        "aggregate": aggregate,
        "mismatches": mismatches,
        "errors": errors,
        "reasons": reasons,
        "policy": policy.as_dict(),
        "limitations": list(LIMITATIONS),
    }


def _mode_report_status(entries):
    """Status of one mode's own entries; empty entries are NOT_RUN, never VALID."""
    if any(entry["status"] == "INVALID" for entry in entries):
        return "INVALID"
    if any(entry["status"] == "NOT_RUN" for entry in entries):
        return "NOT_RUN"
    if entries:
        return "VALID"
    return "NOT_RUN"


def _assemble_compare(pairs_by_mode, entries_by_mode, initial_invalid, initial_not_run, policy):
    errors = list(initial_invalid)
    reasons = list(initial_not_run)
    mismatches = []
    groups = {mode: [profile for _, profile in pairs_by_mode[mode]] for mode in MODES}
    for mode in MODES:
        if not entries_by_mode[mode] and not pairs_by_mode[mode]:
            token = f"missing_mode:{mode}"
            if token not in reasons:
                reasons.append(token)
    for mode in MODES:
        profiles = groups[mode]
        if not profiles:
            continue
        labelled = [(f"{mode}[{index}]:{profile.profile_id}", profile)
                    for index, profile in enumerate(profiles)]
        errors.extend(_duplicate_errors(labelled))
        mismatches.extend(_repeat_mismatches(mode, profiles))
    if all(groups[mode] for mode in MODES):
        mismatches.extend(_mode_mismatches(groups))
    for mismatch in mismatches:
        errors.append(f"metadata mismatch ({mismatch['scope']}): {mismatch['field']}")
    if mismatches:
        matched = False
    elif errors or initial_not_run or not all(groups[mode] for mode in MODES):
        matched = None
    else:
        matched = True
    if not errors:
        for mode in MODES:
            profiles = groups[mode]
            if not profiles:
                continue
            if len(profiles) < policy.min_repeats:
                reasons.append(f"insufficient_repeats:{mode}:{len(profiles)}")
            for entry, profile in pairs_by_mode[mode]:
                floor_reasons = _sample_floor_reasons(profile, policy)
                if floor_reasons:
                    entry.update(status="NOT_RUN", reasons=floor_reasons, errors=[])
                    reasons.extend(f"{mode}:{profile.profile_id}: {reason}" for reason in floor_reasons)
    if errors:
        status = "INVALID"
        speedups = None
        targets = None
        mode_reports = {}
        for mode in MODES:
            mode_reports[mode] = {
                "mode": mode,
                "status": _mode_report_status(entries_by_mode[mode]),
                "repeats": len(groups[mode]),
                "profiles": entries_by_mode[mode],
                "aggregate": None,
            }
        return {
            "tool": TOOL, "schema": SCHEMA, "command": "compare",
            "status": status, "passed": False, "matched": matched,
            "mismatches": mismatches, "errors": errors, "reasons": reasons,
            "modes": mode_reports, "speedups": speedups, "targets": targets,
            "policy": policy.as_dict(), "limitations": list(LIMITATIONS),
        }
    if reasons:
        mode_reports = {}
        for mode in MODES:
            mode_reports[mode] = {
                "mode": mode,
                "status": _mode_report_status(entries_by_mode[mode]),
                "repeats": len(groups[mode]),
                "profiles": entries_by_mode[mode],
                "aggregate": None,
            }
        return {
            "tool": TOOL, "schema": SCHEMA, "command": "compare",
            "status": "NOT_RUN", "passed": False, "matched": matched,
            "mismatches": mismatches, "errors": errors, "reasons": reasons,
            "modes": mode_reports, "speedups": None, "targets": None,
            "policy": policy.as_dict(), "limitations": list(LIMITATIONS),
        }
    aggregates = {mode: aggregate_metrics(groups[mode], policy) for mode in MODES}
    totals = {mode: _mode_totals(groups[mode]) for mode in MODES}
    ordinary = totals["ordinary"]
    serial = totals["regional_serial"]
    parallel = totals["regional_parallel"]
    speedup_raw = {
        "parallel_vs_ordinary": parallel["compute_tps"] / ordinary["compute_tps"],
        "parallel_vs_serial": parallel["compute_tps"] / serial["compute_tps"],
        "serial_vs_ordinary": serial["compute_tps"] / ordinary["compute_tps"],
    }
    speedups = {
        "basis": "compute_tps",
        **{key: _round(value) for key, value in speedup_raw.items()},
    }
    mode_targets = {}
    for mode in MODES:
        aggregate = aggregates[mode]
        mode_targets[mode] = {
            "wall_tps": aggregate["wall_tps"],
            "compute_tps": aggregate["compute_tps"],
            "tps_45_met": totals[mode]["wall_tps"] >= policy.target_tps,
            "overrun_count": aggregate["overrun"]["count"],
            "overrun_ratio": aggregate["overrun"]["ratio"],
        }
    tps_45_met = totals["regional_parallel"]["wall_tps"] >= policy.target_tps
    speedup_met = (
        speedup_raw["parallel_vs_ordinary"] >= policy.speedup_threshold
        and speedup_raw["parallel_vs_serial"] >= policy.speedup_threshold
    )
    passed = tps_45_met and speedup_met
    targets = {
        "target_tps": policy.target_tps,
        "speedup_threshold": policy.speedup_threshold,
        "budget_ms": _round(1000.0 / policy.target_tps),
        "modes": mode_targets,
        "tps_45_met": tps_45_met,
        "speedup_met": speedup_met,
        "passed": passed,
    }
    mode_reports = {}
    for mode in MODES:
        mode_reports[mode] = {
            "mode": mode,
            "status": "VALID",
            "repeats": len(groups[mode]),
            "profiles": entries_by_mode[mode],
            "aggregate": aggregates[mode],
        }
    return {
        "tool": TOOL, "schema": SCHEMA, "command": "compare",
        "status": "PASS" if passed else "BELOW_TARGET",
        "passed": passed, "matched": True,
        "mismatches": [], "errors": [], "reasons": [],
        "modes": mode_reports, "speedups": speedups, "targets": targets,
        "policy": policy.as_dict(), "limitations": list(LIMITATIONS),
    }


def compare_paths(ordinary_paths, serial_paths, parallel_paths, policy=DEFAULT_POLICY):
    raw_groups = {
        "ordinary": list(ordinary_paths or []),
        "regional_serial": list(serial_paths or []),
        "regional_parallel": list(parallel_paths or []),
    }
    pairs_by_mode = {mode: [] for mode in MODES}
    entries_by_mode = {mode: [] for mode in MODES}
    initial_invalid = []
    initial_not_run = []
    for mode in MODES:
        paths = raw_groups[mode]
        if not paths:
            initial_not_run.append(f"missing_mode:{mode}")
            continue
        for raw_path in paths:
            profile, entry = _load_entry(raw_path)
            if entry["status"] == "INVALID":
                entries_by_mode[mode].append(entry)
                initial_invalid.append(f"{mode}:{entry['path']}: " + "; ".join(entry["errors"]))
                continue
            if entry["status"] == "NOT_RUN":
                entries_by_mode[mode].append(entry)
                initial_not_run.extend(
                    f"{mode}:{entry['path']}: {reason}" for reason in entry["reasons"]
                )
                continue
            if profile.mode != mode:
                message = f"profile mode {profile.mode!r} does not match group {mode!r}"
                entry.update(status="INVALID", errors=[message], reasons=[])
                entries_by_mode[mode].append(entry)
                initial_invalid.append(f"{mode}:{entry['path']}: {message}")
                continue
            entry["observed_frames"] = len(profile.frames)
            entry["observed_wall_s"] = _round(
                _wall_span_ns(profile.frames) / 1_000_000_000.0, 9
            )
            pairs_by_mode[mode].append((entry, profile))
            entries_by_mode[mode].append(entry)
    return _assemble_compare(
        pairs_by_mode, entries_by_mode, initial_invalid, initial_not_run, policy
    )


def compare_loaded(groups, policy=DEFAULT_POLICY):
    """Compare in-memory Profile objects grouped by mode (used by tests too)."""
    pairs_by_mode = {mode: [] for mode in MODES}
    entries_by_mode = {mode: [] for mode in MODES}
    initial_invalid = []
    initial_not_run = []
    for mode in MODES:
        profiles = list(groups.get(mode, []) or [])
        if not profiles:
            initial_not_run.append(f"missing_mode:{mode}")
            continue
        for profile in profiles:
            entry = {
                "path": profile.source,
                "format": profile.fmt,
                "profile_id": profile.profile_id,
                "mode": profile.mode,
                "committed_frames": len(profile.frames),
            }
            errors = validate_profile(profile)
            if not errors and profile.mode != mode:
                errors = [f"profile mode {profile.mode!r} does not match group {mode!r}"]
            if errors:
                entry.update(status="INVALID", errors=errors, reasons=[])
                entries_by_mode[mode].append(entry)
                initial_invalid.append(f"{mode}:{profile.source}: " + "; ".join(errors))
                continue
            if not profile.frames:
                entry.update(status="NOT_RUN", errors=[], reasons=["no_committed_frames"])
                entries_by_mode[mode].append(entry)
                initial_not_run.append(f"{mode}:{profile.source}: no_committed_frames")
                continue
            entry.update(
                status="VALID", errors=[], reasons=[],
                observed_frames=len(profile.frames),
                observed_wall_s=_round(_wall_span_ns(profile.frames) / 1_000_000_000.0, 9),
            )
            pairs_by_mode[mode].append((entry, profile))
            entries_by_mode[mode].append(entry)
    return _assemble_compare(
        pairs_by_mode, entries_by_mode, initial_invalid, initial_not_run, policy
    )


def _build_parser():
    parser = argparse.ArgumentParser(
        prog="python -m tools.spatial_federation.bench",
        description="Validate, summarize and compare retained VERA20k Spatial Federation benchmark profiles (never runs a benchmark).",
    )
    subparsers = parser.add_subparsers(dest="command", required=True)
    p_validate = subparsers.add_parser("validate", help="Parse and validate profile files")
    p_validate.add_argument("profiles", nargs="+", metavar="PROFILE")
    p_validate.add_argument("--json-out", metavar="PATH")
    p_summarize = subparsers.add_parser("summarize", help="Compute statistics from committed frames")
    p_summarize.add_argument("profiles", nargs="+", metavar="PROFILE")
    p_summarize.add_argument("--json-out", metavar="PATH")
    p_compare = subparsers.add_parser("compare", help="Compare matched ordinary/serial/parallel points")
    p_compare.add_argument("--ordinary", action="extend", nargs="+", default=None, metavar="PROFILE")
    p_compare.add_argument("--regional-serial", "--serial", dest="regional_serial",
                           action="extend", nargs="+", default=None, metavar="PROFILE")
    p_compare.add_argument("--regional-parallel", "--parallel", dest="regional_parallel",
                           action="extend", nargs="+", default=None, metavar="PROFILE")
    p_compare.add_argument("--json-out", metavar="PATH")
    return parser


_EXIT_CODES = {"VALID": 0, "OK": 0, "PASS": 0, "INVALID": 1, "BELOW_TARGET": 1, "NOT_RUN": 2}


def _output_error_report(command, message, json_out=None):
    report = {
        "tool": TOOL,
        "schema": SCHEMA,
        "command": command,
        "status": "INVALID",
        "valid": False,
        "ok": False,
        "passed": False,
        "errors": [message],
        "reasons": [],
        "limitations": list(LIMITATIONS),
    }
    if json_out is not None:
        report["json_out"] = str(json_out)
    return report


def _check_fresh_json_out(path):
    target = Path(path)
    if target.exists() or target.is_symlink():
        raise FileExistsError(
            f"--json-out target already exists; refusing to overwrite: {target}"
        )
    if not target.parent.is_dir():
        raise FileNotFoundError(
            f"--json-out parent directory does not exist: {target.parent}"
        )
    return target


def _write_fresh_json(path, text):
    target = _check_fresh_json_out(path)
    with target.open("x", encoding="utf-8") as handle:
        handle.write(text + "\n")


def main(argv=None):
    parser = _build_parser()
    args = parser.parse_args(argv)
    output_path = getattr(args, "json_out", None)
    if output_path:
        try:
            _check_fresh_json_out(output_path)
        except OSError as exc:
            report = _output_error_report(args.command, str(exc), output_path)
            print(json.dumps(report, indent=2, ensure_ascii=True, allow_nan=False))
            return _EXIT_CODES["INVALID"]
    if args.command == "validate":
        report = validate_paths(args.profiles)
    elif args.command == "summarize":
        report = summarize_paths(args.profiles)
    else:
        report = compare_paths(args.ordinary, args.regional_serial, args.regional_parallel)
    text = json.dumps(report, indent=2, ensure_ascii=True, allow_nan=False)
    if output_path:
        try:
            _write_fresh_json(output_path, text)
        except OSError as exc:
            report = _output_error_report(args.command, str(exc), output_path)
            text = json.dumps(report, indent=2, ensure_ascii=True, allow_nan=False)
            print(text)
            return _EXIT_CODES["INVALID"]
    print(text)
    return _EXIT_CODES[report["status"]]


if __name__ == "__main__":
    raise SystemExit(main())
