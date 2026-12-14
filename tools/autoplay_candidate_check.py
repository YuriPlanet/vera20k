"""Fail-closed native build and architecture gate; stdlib only, no retail files required.

Run from any directory: python -m tools.autoplay_candidate_check [--build-release]
This is NOT a gameplay acceptance test. Reports live under target/ by default.
"""
from __future__ import annotations

import argparse
from datetime import datetime, timezone
import hashlib
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys

ROOT = Path(__file__).resolve().parents[1]
PLAN = ROOT / "tools/autoplay_test_plan.json"
# Upstream split the former vera20k-core test groups into independent crates.
# rules keeps its own tests; the sim tree is now compiled by vera20k-sim-runtime
# (via #[path = "../mod.rs"]), whose test features carry the ap0 suite.
FOCUSED = ["cargo", "test", "--locked", "-p", "vera20k-rules", "-p", "vera20k-sim-runtime", "--lib",
           "--features",
           "vera20k-rules/test-focus,vera20k-rules/tests-rules-a-n,vera20k-rules/tests-rules-o-z,"
           "vera20k-sim-runtime/test-focus,vera20k-sim-runtime/tests-sim-a-b,"
           "vera20k-sim-runtime/tests-sim-c-g,vera20k-sim-runtime/tests-sim-p-s", "ap0"]
# The Entry layer owns the session and presentation owns the strip. A
# core-only pass cannot detect a missing client hook after an app split.
CLIENT_FOCUSED = [sys.executable, "-m", "tools.cargo_run", "--", "test", "--locked",
                  "-p", "vera20k", "-p", "vera20k-app-presentation", "--lib", "--features",
                  "vera20k/test-focus,vera20k/tests-app-match-host,"
                  "vera20k-app-presentation/test-focus,vera20k-app-presentation/tests-app-presentation-chrome",
                  "autoplay_v4_"]
REQUIRED_CLIENT = frozenset(['autoplay_v4_borrowed_cameo_ids_match_saved_order', 'autoplay_v4_deferred_press_retries_once_after_retention', 'autoplay_v4_first_strip_retains_pending_factory_link', 'autoplay_v4_mobile_placement_has_no_cameo_of_its_own', 'autoplay_v4_only_new_offline_frames_issue', 'autoplay_v4_order_that_shows_nothing_writes_no_cameo', 'autoplay_v4_paused_session_is_read_only_for_world', 'autoplay_v4_pending_presses_do_not_cross_owner_or_load', 'autoplay_v4_produce_order_arms_the_cameo_that_builds_it', 'autoplay_v4_session_queues_on_resume_from_pause'])
# Upstream moved the pinned architecture guards into their own crate.
ARCHITECTURE = ["cargo", "test", "--locked", "-p", "vera20k-arch-guards", "--lib",
                "--features", "test-focus,tests-architecture-guards"]
REQUIRED_ARCHITECTURE = frozenset(['production_dependency_edges_match_frozen_ledger_inventory', 'production_scenario_mode_reads_stay_behind_admission', 'engine_platform_and_process_reads_have_pinned_files', 'engine_per_client_reads_have_pinned_callers', 'sim_names_no_upper_layer_root_even_in_tests', 'sim_ai_layers_depend_one_way'])
# Explicit, reviewed inputs only: never serialize the entire process environment.
POLICY_ENV = ("VERA20K_BRAIN", "AUTOPLAY_UCA", "AUTOPLAY_SBE", "AUTOPLAY_HONEST",
              "AUTOPLAY_U13_CACHE", "AUTOPLAY_U13_PROFILE", "AUTOPLAY_P1_SHOT_CACHE",
              "AUTOPLAY_P1_PERIMETER_CACHE", "AUTOPLAY_P1_SPATIAL_RANGE",
              "AUTOPLAY_P1_ROUTE_MEMO", "AUTOPLAY_P1_PRODUCTION_TRACE",
              "AUTOPLAY_P1_TASK_RECEIPT", "AUTOPLAY_P1_ORDER_INDEX",
              "AUTOPLAY_P1_CAPABILITY_RECEIPT", "AUTOPLAY_P1_SUPPLY_CREDIT",
    "AUTOPLAY_P1_RESUME_INDEX", "AUTOPLAY_P1_MISSION_CONTINUITY",
              "AUTOPLAY_P2_KNOWN_ENEMY_RANGE", "AUTOPLAY_P2_TASK_TARGET_INDEX", "AUTOPLAY_P2_SQUAD_SELECTION", "AUTOPLAY_P2_FRONT_DISTANCE",
              "AUTOPLAY_INTELLIGENCE_SHADOW", "AUTOPLAY_BARRACKS_FIRST",
              "AUTOPLAY_P3_STANDOFF", "AUTOPLAY_P3_CONTINUITY", "AUTOPLAY_P3_CORE", "AUTOPLAY_P3_ASSET", "AUTOPLAY_P3_ENDGAME", "AUTOPLAY_P3_TRANSPORT", "AUTOPLAY_P3_ECONOMY", "AUTOPLAY_P3_FRONT_RETRY", "AUTOPLAY_P3_COUNTER_ROUTE", "AUTOPLAY_TRACE", "AUTOPLAY_TRACE_BUILD", "AUTOPLAY_TRACE_COMPOSITION",
              "AUTOPLAY_TRACE_ORE", "AUTOPLAY_TRACE_PUSH", "AUTOPLAY_TRACE_REFUSE",
              "AUTOPLAY_TRACE_SKIP", "AUTOPLAY_TRACE_SITE", "AUTOPLAY_V56_TRACE",
              "VERA20K_TRACE", "RAYON_NUM_THREADS", "VERA20K_IDLE_SLEEP",
              "RUST_LOG", "RUSTFLAGS", "CARGO_ENCODED_RUSTFLAGS")
RELEASE = ["cargo", "build", "--release", "--locked", "--no-default-features",
           "-p", "vera20k", "-p", "vera20k-core", "--bin", "vera20k", "--bin", "autoplay-match"]
FAST = RELEASE[:2] + ["--profile", "fast"] + RELEASE[3:]
TEST_LIST = re.compile(r"^([\w:]+): test\s*$", re.MULTILINE)
TEST_RESULT = re.compile(r"^test ([\w:]+) \.\.\. (ok|FAILED|ignored)(?:\s|$)", re.MULTILINE)
SKIP = re.compile(r"\bSKIPPED\b|\[SKIP\]", re.I)


def digest(data: bytes) -> str:
    return hashlib.sha256(data).hexdigest()


def file_sha(path: Path) -> str:
    h = hashlib.sha256()
    with path.open("rb") as f:
        for block in iter(lambda: f.read(1024 * 1024), b""):
            h.update(block)
    return h.hexdigest()


def git(root: Path, *args: str) -> bytes:
    return subprocess.check_output(["git", *args], cwd=root)


def source_snapshot(root: Path) -> dict:
    head = git(root, "rev-parse", "HEAD").decode().strip()
    status = git(root, "status", "--porcelain=v1", "-z", "--untracked-files=all")
    delta = git(root, "diff", "--binary", "--no-ext-diff", "HEAD", "--")
    untracked = {}
    for name in git(root, "ls-files", "--others", "--exclude-standard", "-z").split(b"\0"):
        if not name:
            continue
        rel = os.fsdecode(name)
        path = root / rel
        if path.is_symlink():
            sha = digest(os.fsencode(os.readlink(path)))
        elif path.is_file():
            sha = file_sha(path)
        else:
            raise RuntimeError(f"untracked source disappeared or is not a file: {rel}")
        untracked[rel] = sha
    return {"head": head, "clean": not status, "status_sha256": digest(status),
            "diff_sha256": digest(delta), "untracked_sha256": untracked}


def expected_tests(plan: dict) -> set[str]:
    names = plan["expected_test_names"]
    if not names or len(names) != len(set(names)) or not all(
        re.fullmatch(r"ap0\d\d_[A-Za-z0-9_]+", name) for name in names
    ):
        raise ValueError("empty, duplicate, or invalid candidate test plan")
    return set(names)


def client_tests(plan: dict) -> set[str]:
    names = plan.get("required_client_tests", [])
    if not isinstance(names, list) or not all(isinstance(n, str) and
            re.fullmatch(r"autoplay_v4_[a-z0-9_]+", n) for n in names):
        raise ValueError("invalid client integration test plan")
    if len(names) != len(set(names)):
        raise ValueError("duplicate client integration tests")
    candidate = re.fullmatch(r"AP-(\d+)", str(plan.get("candidate", "")))
    if candidate and int(candidate.group(1)) >= 20 and not REQUIRED_CLIENT <= set(names):
        raise ValueError("AP-020 and later require the pinned AutoPlay client integration tests")
    return set(names)


def architecture_tests(plan: dict) -> set[str]:
    names = plan.get("required_architecture_tests", [])
    if not isinstance(names, list) or not all(isinstance(n, str) and re.fullmatch(r"[a-z][a-z0-9_]*", n) for n in names):
        raise ValueError("invalid architecture test plan")
    if len(names) != len(set(names)):
        raise ValueError("duplicate architecture tests")
    candidate = re.fullmatch(r"AP-(\d+)", str(plan.get("candidate", "")))
    if candidate and int(candidate.group(1)) >= 19 and not REQUIRED_ARCHITECTURE <= set(names):
        raise ValueError("AP-019 and later require the pinned architecture guard set")
    return {"architecture_guards::" + n for n in names}


def discover_architecture(list_output: str, expected: set[str]) -> set[str]:
    tests = TEST_LIST.findall(list_output)
    bad = {n for n in expected if tests.count(n) != 1}
    if bad:
        raise RuntimeError(f"missing or duplicate architecture guards: {sorted(bad)}")
    return expected


def policy_environment() -> dict:
    # Record effective explicit process inputs without exporting arbitrary env
    # or the developer's file paths. Hints are identified by content if present.
    result = {k: os.environ.get(k) for k in POLICY_ENV}
    raw = os.environ.get("AUTOPLAY_MOD_KNOWLEDGE")
    if raw:
        path = Path(raw)
        result["mod_knowledge"] = {"present": True, "sha256": file_sha(path) if path.is_file() else None}
    else:
        result["mod_knowledge"] = {"present": False, "sha256": None}
    return result


def discover(list_output: str, expected: set[str]) -> set[str]:
    tests = TEST_LIST.findall(list_output)
    suffix = [name.rsplit("::", 1)[-1] for name in tests]
    missing = expected - set(suffix)
    duplicates = {n for n in expected if suffix.count(n) > 1}
    if missing or duplicates:
        raise RuntimeError(f"candidate discovery mismatch: missing={sorted(missing)}, duplicate={sorted(duplicates)}")
    return {name for name in tests if name.rsplit("::", 1)[-1] in expected}


def check_results(output: str, discovered: set[str]) -> None:
    rows = TEST_RESULT.findall(output)
    for name in sorted(discovered):
        outcomes = [result for actual, result in rows if actual == name]
        if outcomes != ["ok"]:
            raise RuntimeError(f"required test {name}: expected exactly one ok, got {outcomes}")
    if SKIP.search(output):
        raise RuntimeError("test output reports a skip; cannot certify focused gate")
    if any(outcome != "ok" for _, outcome in rows):
        raise RuntimeError("focused suite contains an ignored or failing test")


def run_step(root: Path, out: Path, receipt: dict, name: str, argv: list[str]) -> str:
    log_path = out / (name + ".log")
    step = {"name": name, "argv": argv, "log": log_path.name, "status": "running"}
    receipt["steps"].append(step)
    print("+", subprocess.list2cmdline(argv), flush=True)
    env = dict(os.environ, CARGO_TERM_COLOR="never", PYTHONUNBUFFERED="1")
    with log_path.open("w", encoding="utf-8", newline="\n") as log:
        with subprocess.Popen(argv, cwd=root, env=env, stdout=subprocess.PIPE,
                              stderr=subprocess.STDOUT, text=True, encoding="utf-8",
                              errors="replace", bufsize=1) as child:
            assert child.stdout is not None
            for line in child.stdout:
                log.write(line)
                print(line, end="", flush=True)
            code = child.wait()
    step.update(returncode=code, status="passed" if code == 0 else "failed",
                sha256=file_sha(log_path))
    if code:
        raise RuntimeError(f"{name} failed (exit {code}); see {log_path}")
    return log_path.read_text(encoding="utf-8")


def validate(root: Path, out: Path, plan: dict, *, release: bool,
             require_clean: bool, fast: bool = False) -> int:
    out.mkdir(parents=True, exist_ok=False)
    receipt = {"schema": 1, "candidate": plan.get("candidate"),
               "status": "failed", "steps": [], "gameplay_verified": False,
               "performance_verified": False, "architecture_verified": False,
               "client_integration_verified": False, "binaries": {}}
    try:
        if release and fast:
            raise ValueError("choose one native build profile")
        profile = "release" if release else "fast" if fast else None
        receipt["build_profile"] = profile
        expected = expected_tests(plan)
        arch_expected = architecture_tests(plan)
        client_expected = client_tests(plan)
        receipt["policy_environment"] = policy_environment()
        before = source_snapshot(root)
        receipt["source_before"] = before
        receipt["expected_tests"] = sorted(expected)
        if require_clean and not before["clean"]:
            raise RuntimeError("--require-clean: commit the candidate before validation")
        for executable in ("cargo", "rustc"):
            if not shutil.which(executable):
                raise RuntimeError(f"required native toolchain executable not on PATH: {executable}")
        run_step(root, out, receipt, "cargo-version", ["cargo", "--version"])
        run_step(root, out, receipt, "rustc-version", ["rustc", "--version", "--verbose"])
        run_step(root, out, receipt, "core-check", ["cargo", "check", "--locked", "-p", "vera20k-core", "--lib"])
        listed = run_step(root, out, receipt, "focused-list", FOCUSED + ["--", "--list"])
        discovered = discover(listed, expected)
        receipt["discovered_tests"] = sorted(discovered)
        results = run_step(root, out, receipt, "focused-tests", FOCUSED + ["--", "--test-threads=1", "--show-output"])
        check_results(results, discovered)
        receipt["passed_required_tests"] = len(discovered)
        if client_expected:
            listed = run_step(root, out, receipt, "client-list", CLIENT_FOCUSED + ["--", "--list"])
            client_discovered = discover(listed, client_expected)
            receipt["required_client_tests"] = sorted(client_discovered)
            results = run_step(root, out, receipt, "client-tests", CLIENT_FOCUSED + ["--", "--test-threads=1", "--show-output"])
            check_results(results, client_discovered)
            receipt["passed_client_tests"] = len(client_discovered)
            receipt["client_integration_verified"] = True
        if arch_expected:
            arch_list = run_step(root, out, receipt, "architecture-list", ARCHITECTURE + ["--", "--list"])
            arch_discovered = discover_architecture(arch_list, arch_expected)
            receipt["required_architecture_tests"] = sorted(arch_discovered)
            # Run exact named guards in the same compiled client test target.
            # Separate invocations avoid ambiguous substring or multi-filter
            # behavior across libtest versions. Fail closed at the first error.
            passed_arch = []
            for i, name in enumerate(sorted(arch_discovered), 1):
                result = run_step(root, out, receipt, f"architecture-{i:02d}",
                                  ARCHITECTURE + [name, "--", "--exact", "--test-threads=1", "--show-output"])
                check_results(result, {name})
                passed_arch.append(name)
                receipt["passed_architecture_tests"] = list(passed_arch)
            receipt["architecture_verified"] = True
        if profile:
            # Cargo's build output can be redirected by local config.
            # Set a known target directory for this explicit native build;
            # do not accidentally hash an older binary from another checkout.
            target = out / "native-target"
            run_step(root, out, receipt, profile + "-build",
                     (FAST if fast else RELEASE) + ["--target-dir", str(target.resolve())])
            suffix = ".exe" if os.name == "nt" else ""
            for name in ("vera20k", "autoplay-match"):
                binary = target / profile / (name + suffix)
                if not binary.is_file():
                    raise RuntimeError(f"{profile} build did not produce {binary}")
                receipt["binaries"][name] = {"path": binary.relative_to(out).as_posix(),
                                                "sha256": file_sha(binary), "bytes": binary.stat().st_size}
        after = source_snapshot(root)
        receipt["source_after"] = after
        if before != after:
            raise RuntimeError("source changed during validation; discard this result")
        receipt["policy_environment_after"] = policy_environment()
        if receipt["policy_environment"] != receipt["policy_environment_after"]:
            raise RuntimeError("policy inputs changed during validation; discard this result")
        receipt["status"] = "passed_build_and_focused_tests" if profile else "passed_core_and_focused_tests"
        return 0
    except (OSError, RuntimeError, ValueError, KeyError, subprocess.CalledProcessError) as exc:
        receipt["error"] = str(exc)
        print("VALIDATION FAILED:", exc, file=sys.stderr)
        return 1
    finally:
        (out / "receipt.json").write_text(json.dumps(receipt, ensure_ascii=True, indent=2) + "\n", encoding="utf-8")
        print("Receipt:", out / "receipt.json", flush=True)


def main() -> int:
    p = argparse.ArgumentParser(description=__doc__)
    builds = p.add_mutually_exclusive_group()
    builds.add_argument("--build-release", action="store_true", help="also build release GUI and match runner")
    builds.add_argument("--build-fast", action="store_true", help="also build fast-profile GUI and match runner")
    p.add_argument("--require-clean", action="store_true", help="require a committed source snapshot")
    p.add_argument("--out", type=Path, help="new report directory (must not exist)")
    args = p.parse_args()
    stamp = datetime.now(timezone.utc).strftime("%Y%m%dT%H%M%S%fZ")
    out = (args.out or ROOT / "target/autoplay-validation" / stamp).resolve()
    plan = json.loads(PLAN.read_text(encoding="utf-8"))
    return validate(ROOT, out, plan, release=args.build_release, fast=args.build_fast,
                    require_clean=args.require_clean)


if __name__ == "__main__":
    raise SystemExit(main())
