"""Fail-closed AP-010 native build gate; stdlib only, no retail files required.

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
PLAN = ROOT / "autoplay/docs/ap010-tests.json"
FOCUSED = ["cargo", "test", "--locked", "-p", "vera20k-core", "--lib",
           "--features", "test-focus,tests-sim-c-g,tests-sim-p-s", "ap0"]
RELEASE = ["cargo", "build", "--release", "--locked", "--no-default-features",
           "-p", "vera20k", "-p", "vera20k-core", "--bin", "vera20k", "--bin", "autoplay-match"]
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
             require_clean: bool) -> int:
    out.mkdir(parents=True, exist_ok=False)
    receipt = {"schema": 1, "candidate": plan.get("candidate"),
               "status": "failed", "steps": [], "gameplay_verified": False,
               "performance_verified": False, "binaries": {}}
    try:
        expected = expected_tests(plan)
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
        if release:
            # Cargo's release output can be redirected by local config.
            # Set a known target directory for this explicit native build;
            # do not accidentally hash an older binary from another checkout.
            target = out / "native-target"
            run_step(root, out, receipt, "release-build", RELEASE + ["--target-dir", str(target.resolve())])
            suffix = ".exe" if os.name == "nt" else ""
            for name in ("vera20k", "autoplay-match"):
                binary = target / "release" / (name + suffix)
                if not binary.is_file():
                    raise RuntimeError(f"release build did not produce {binary}")
                receipt["binaries"][name] = {"path": binary.relative_to(out).as_posix(),
                                                "sha256": file_sha(binary), "bytes": binary.stat().st_size}
        after = source_snapshot(root)
        receipt["source_after"] = after
        if before != after:
            raise RuntimeError("source changed during validation; discard this result")
        receipt["status"] = "passed_build_and_focused_tests" if release else "passed_core_and_focused_tests"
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
    p.add_argument("--build-release", action="store_true", help="also build native GUI and match runner")
    p.add_argument("--require-clean", action="store_true", help="require a committed source snapshot")
    p.add_argument("--out", type=Path, help="new report directory (must not exist)")
    args = p.parse_args()
    stamp = datetime.now(timezone.utc).strftime("%Y%m%dT%H%M%S%fZ")
    out = (args.out or ROOT / "target/autoplay-validation" / stamp).resolve()
    plan = json.loads(PLAN.read_text(encoding="utf-8"))
    return validate(ROOT, out, plan, release=args.build_release, require_clean=args.require_clean)


if __name__ == "__main__":
    raise SystemExit(main())
