#!/usr/bin/env python3
"""Read and compare completed VERA20k Switch frame-profile scores."""

import argparse
import json
import re
from pathlib import Path
from statistics import median


SCORE = re.compile(
    r"Match score run=(\d+) final=true ticks=(\d+) wall_ms=([\d.]+) "
    r"presents=(\d+) fps=([\d.]+) tps=([\d.]+) "
    r"p50_ms=(\S+) p95_ms=(\S+) p99_ms=(\S+)"
)
SPANS = re.compile(r"Match spans run=(\d+) final=true count/mean_ms (.*)")
MEMORY = re.compile(r"top_free=([\d.]+) MiB.*malloc_fallbacks=(\d+)")
ALLOCATION_FAILURE = re.compile(
    r"not enough space|out of memory|no frame hand-off thread|rasterizing it here",
    re.IGNORECASE,
)


def read_scores(paths):
    results = []
    for path in paths:
        start = None
        memory = []
        failures = []
        with path.open(encoding="utf-8", errors="replace") as log:
            for line in log:
                if "Match profile run=" in line:
                    start = None
                    memory = []
                    failures = []
                if sample := MEMORY.search(line):
                    memory.append((float(sample[1]), int(sample[2])))
                if ALLOCATION_FAILURE.search(line):
                    failures.append(line.strip())
                if row := SCORE.search(line):
                    start = row
                if not start or not (spans := SPANS.search(line)) or spans[1] != start[1]:
                    continue
                run, ticks, wall_ms, presents, fps, tps, p50, p95, p99 = start.groups()
                if int(ticks) == 8000 and int(presents):
                    timings = {}
                    for field in spans[2].split():
                        name, value = field.split("=", 1)
                        count, mean = value.split("/", 1)
                        timings[name] = {"count": int(count), "mean_ms": float(mean)}
                    results.append({
                        "log": str(path), "run": int(run), "ticks": int(ticks),
                        "wall_ms": float(wall_ms), "presents": int(presents),
                        "fps": float(fps), "tps": float(tps),
                        "p50_ms": p50, "p95_ms": p95, "p99_ms": p99,
                        "top_free_mib": min((value for value, _ in memory), default=None),
                        "nvk_fallbacks": max((count for _, count in memory), default=None),
                        "allocation_failures": failures.copy(),
                        "spans": timings,
                    })
                start = None
    return results


def summarize(runs):
    if len(runs) != 3:
        raise ValueError(f"expected three completed runs, got {len(runs)}")
    numeric = ("fps", "tps", "p50_ms", "p95_ms", "p99_ms", "top_free_mib")
    try:
        summary = {key: median(float(run[key]) for run in runs) for key in numeric}
    except (TypeError, ValueError) as exc:
        raise ValueError("missing memory or frame-time samples, or percentile exceeds 249 ms") from exc
    summary["top_free_min_mib"] = min(run["top_free_mib"] for run in runs)
    summary["allocation_ok"] = all(
        run["nvk_fallbacks"] == 0 and not run["allocation_failures"] for run in runs
    )
    return summary


def compare(baseline, candidate, campaign):
    base, trial = summarize(baseline), summarize(candidate)
    thresholds = {
        "fps_percent": -3.0 if campaign else 10.0,
        "tps_percent": -3.0,
        "p95_ms_percent": 3.0,
        "p99_ms_percent": 3.0,
        "top_free_min_mib": -64.0,
    }
    deltas = {
        f"{key}_percent": 100 * (trial[key] / base[key] - 1)
        for key in ("fps", "tps", "p95_ms", "p99_ms")
    }
    deltas["top_free_min_mib"] = trial["top_free_min_mib"] - base["top_free_min_mib"]
    gates = {
        key: (
            deltas[key] <= limit + 1e-6 if key.startswith(("p95", "p99"))
            else deltas[key] >= limit - 1e-6
        ) for key, limit in thresholds.items()
    }
    gates["allocations"] = trial["allocation_ok"]
    return {
        "baseline": base, "candidate": trial, "deltas": deltas, "gates": gates,
        "passed": all(gates.values()),
    }


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("logs", nargs="+", type=Path, help="baseline logs or logs to inspect")
    parser.add_argument("--candidate", nargs="+", type=Path)
    parser.add_argument("--campaign", action="store_true")
    args = parser.parse_args()
    baseline = read_scores(args.logs)
    if not args.candidate:
        if not baseline:
            parser.error("no completed match profiles")
        print(json.dumps(baseline, indent=2))
        return 0
    candidate = read_scores(args.candidate)
    try:
        result = compare(baseline, candidate, args.campaign)
    except ValueError as exc:
        parser.error(str(exc))
    result.update(baseline_runs=baseline, candidate_runs=candidate)
    print(json.dumps(result, indent=2))
    return 0 if result["passed"] else 1


if __name__ == "__main__":
    raise SystemExit(main())

