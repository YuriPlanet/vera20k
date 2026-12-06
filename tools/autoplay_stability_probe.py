"""Short native TechLevel/stock probes, separate from frozen Dev120.

Run from the repository: python -m tools.autoplay_stability_probe --help
A normal defeat is allowed. Pass means a bounded native run with expected
settings and the observed construction/research invariants, NOT victory,
complete tactical correctness, or proof that every requested unit spawned.
"""
from __future__ import annotations

import argparse
from collections import Counter
from pathlib import Path
import json
import os
import re
import subprocess
import time
from concurrent.futures import ThreadPoolExecutor
from tools import autoplay_benchmark as bench

POWER = {"GAPOWR", "NAPOWR", "YAPOWR", "NAAPWR"}
REFINERY = {"GAREFN", "NAREFN", "YAREFN"}
BARRACKS = {"GAPILE", "NAHAND", "YABRCK"}
FACTORY = {"GAWEAP", "NAWEAP", "YAWEAP"}
BUILD = re.compile(r"auto play: build (\S+) at tick (\d+) credits=(\d+)")
PLACED = re.compile(r"^\[INFO\] Placing building (\S+) at ", re.M)
START = re.compile(r"^autoplay-match: launch .*? options=SkirmishLaunchOptions \{[^\n]*?\btech_level: (-?\d+),", re.M)
FRONTIER = re.compile(r"ap020r5b_tech_frontier tick=(\d+) level=(Some\(-?\d+\)|None)")
HOUSE_TECH = re.compile(r"ap020r5e_house_tech tick=(\d+) level=(Some\(-?\d+\)|None)")
RESEARCH = re.compile(r"ap020r5b_research_purchase tick=(\d+) type=(\S+) level=(Some\(-?\d+\)|None) required=(-?\d+) proposed=true")
REVISION = re.compile(r"ap020_revision .*?batch=(\S+) uca=(\S+) sbe=(\S+) barracks_first=(\S+)")
QUOTE = re.compile(r"stable_u4_purchase_quote tick=(\d+) type=(\S+) category=(\S+)")
FATAL = re.compile(r"(?im)^\[ERROR\]|panicked at|stack overflow|assertion failed")
POLICY = dict(AUTOPLAY_UCA="1", AUTOPLAY_SBE="1", AUTOPLAY_BARRACKS_FIRST="0",
              AUTOPLAY_U13_CACHE="1", AUTOPLAY_HONEST="1")


def inspect(text: str, case: dict, config: dict, level: int, exit_code: int | None,
            timed_out: bool = False, batch: str = "R5f") -> dict:
    result = bench.classify(text, case, config, exit_code, timed_out)
    failures = []
    review = []
    if (exit_code != 0 or result["outcome"] not in ("won", "lost", "timeout")
        or not result["opening_matches"]):
        failures.append("native terminal/exit/opening protocol")
    if FATAL.search(text):
        failures.append("error or panic in native log")
    if START.findall(text) != [str(level)]:
        failures.append("missing or different native starting TechLevel")
    revisions = set(REVISION.findall(text))
    if revisions != {(batch, "true", "true", "false")}:
        failures.append("unexpected/missing runtime batch or experimental opening")
    frontier = FRONTIER.findall(text)
    house_levels = frontier + HOUSE_TECH.findall(text)
    if not house_levels or any(v != f"Some({level})" for _, v in house_levels):
        failures.append("missing or different observed House TechLevel")
    research = RESEARCH.findall(text)
    if any(v != f"Some({level})" or not 0 <= int(req) <= level
           for _, _, v, req in research):
        failures.append("optional research exceeds observed TechLevel")
    builds = [(int(t), ty) for ty, t, _ in BUILD.findall(text)]
    opening = [ty for _, ty in builds[:4]]
    placed = PLACED.findall(text)
    if level == 10:
        if len(opening) == 4:
            if not all(ty in group for ty, group in zip(opening, (POWER, REFINERY, BARRACKS, FACTORY))):
                failures.append("stock opening sequence changed")
            if any(ty not in placed for ty in opening[:2]):
                failures.append("stock generator/refinery placement evidence missing")
        elif result["outcome"] != "lost":
            failures.append("stock opening incomplete")
        else:
            review.append("defeat before four opening proposals")
    mobile = [(int(t), ty, cat) for t, ty, cat in QUOTE.findall(text)
              if cat in ("Infantry", "Vehicle", "Aircraft", "Ship")]
    # A restricted scenario can legitimately permit no mobile purchases.
    # Lack of proposals merits review, but does not manufacture a failure.
    if not mobile:
        review.append("no mobile production proposal; inspect legal roster")
    return dict(status="fail" if failures else "review" if review else "pass",
                failures=failures, review=review, tech_level=level,
                frontier_samples=len(frontier), house_tech_samples=len(house_levels),
                research_proposals=len(research),
                opening_proposals=opening, mobile_proposals=len(mobile),
                last_mobile_proposal=mobile[-1] if mobile else None,
                income_yields=sum(text.count(tag) for tag in
                    ("ap020r5f_income_yield ", "ap020r5e_income_yield ", "ap020r5c_income_yield ")),
                alternate_income_samples=text.count("ap020r5f_alternate_income "),
                site_pages=text.count("ap020r5f_site_page "),
                strike_stalls=text.count("ap020r5f_strike_stall "),
                strike_clears=text.count("ap020r5f_strike_clear "),
                grid_expiry_zero=text.count("output=0 expired=true"),
                native_spent_delta=result.get("native_spent_delta"),
                outcome=result["outcome"], tick=result["tick"],
                exit_code=exit_code, wall_cap_hit=timed_out,
                header_valid=result["header_valid"], opening_matches=result["opening_matches"])


def run_one(binary: Path, ra2: Path, directory: Path, case: dict,
            config: dict, level: int, batch: str) -> dict:
    tag = f"{case['seed']}-tech{level}"
    log = directory / "logs" / (tag + ".log")
    command = bench.command(binary, ra2, case, config) + ["--tech", str(level)]
    env = {**os.environ, "RUST_LOG": "info"}
    env.pop("VERA20K_TRACE", None)
    # New probes always use the stock Assist policy, not local experiments.
    for key in list(env):
        if key.startswith("AUTOPLAY_") or key == "VERA20K_BRAIN":
            env.pop(key)
    env.update(POLICY)
    started = time.monotonic()
    code, capped, error = None, False, None
    with log.open("xb") as handle:
        try:
            completed = subprocess.run(command, cwd=bench.ROOT, env=env,
                                       stdout=handle, stderr=subprocess.STDOUT,
                                       timeout=config["wall_seconds"])
            code = completed.returncode
        except subprocess.TimeoutExpired:
            capped = True
        except OSError as exc:
            error = str(exc)
    row = inspect(log.read_text(encoding="utf-8", errors="replace"),
                  case, config, level, code, capped, batch)
    if error:
        row["status"] = "fail"
        row["failures"].append(error)
    row.update(case=case, command=command, seconds=round(time.monotonic()-started, 3),
               log=str(log.relative_to(directory)), log_sha256=bench.sha(log))
    bench.atomic_json(directory / "results" / (tag + ".json"), row)
    return row


def main(argv=None) -> int:
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("--binary", required=True, type=Path)
    p.add_argument("--ra2-dir", required=True, type=Path)
    p.add_argument("--out", required=True, type=Path, help="new directory; never resume")
    p.add_argument("--manifest", type=Path, default=bench.DEFAULT_MANIFEST)
    p.add_argument("--seed", type=int, action="append")
    p.add_argument("--tech", type=int, action="append")
    p.add_argument("--ticks", type=int, default=18000)
    p.add_argument("--wall-seconds", type=int, default=900)
    p.add_argument("--jobs", type=int, default=3)
    p.add_argument("--batch", default="R5f")
    args = p.parse_args(argv)
    binary, ra2, directory = args.binary.resolve(), args.ra2_dir.resolve(), args.out.resolve()
    levels = args.tech or [3, 5, 10]
    seeds = args.seed or [20759, 20866, 20988]
    if not binary.is_file() or not ra2.is_dir():
        p.error("existing match binary and retail directory required")
    if (len(set(levels)) != len(levels) or len(set(seeds)) != len(seeds)
        or any(not 0 <= n <= 10 for n in levels) or args.ticks < 4000
        or args.jobs < 1 or args.wall_seconds < 1):
        p.error("unique tech levels 0..10/seeds, >=4000 ticks, positive jobs/wall limit required")
    _, cases = bench.load_manifest(args.manifest, "all")
    by_seed = {c["seed"]: c for c in cases}
    if not set(seeds) <= by_seed.keys():
        p.error("seed absent from manifest")
    config = dict(bench.CONFIG, ticks=args.ticks, progress=600, wall_seconds=args.wall_seconds)
    tasks = [(by_seed[s], level) for s in seeds for level in levels]
    directory.mkdir(parents=True, exist_ok=False)
    (directory / "logs").mkdir()
    identity = dict(schema=1, kind="stability-probe-not-dev120", batch=args.batch,
                    manifest_sha256=bench.sha(args.manifest), binary=str(binary),
                    binary_sha256=bench.sha(binary), ra2_dir=str(ra2),
                    retail_inputs=bench.input_fingerprint(ra2),
                    config=config, seeds=seeds, levels=levels, jobs=args.jobs,
                    policy_environment=POLICY,
                    performance_environment={k:os.environ.get(k) for k in
                        ("RAYON_NUM_THREADS","VERA20K_IDLE_SLEEP")},
                    runner_sha256=bench.sha(Path(__file__)),
                    benchmark_parser_sha256=bench.sha(Path(bench.__file__)),
                    **bench.source_provenance(bench.ROOT))
    bench.atomic_json(directory / "run.json", identity)
    with ThreadPoolExecutor(max_workers=args.jobs) as pool:
        futures = [pool.submit(run_one, binary, ra2, directory, case, config, level, args.batch)
                   for case, level in tasks]
        rows = [f.result() for f in futures]
    summary = dict(counts=dict(Counter(r["status"] for r in rows)),
                   outcomes=dict(Counter(r["outcome"] for r in rows)),
                   results=rows)
    bench.atomic_json(directory / "summary.json", summary)
    print(json.dumps({k:v for k,v in summary.items() if k!="results"}, indent=2))
    # "Review" is distinct from a program failure but must not silently
    # become a green acceptance gate.
    return 2 if any(r["status"]=="fail" for r in rows) else 1 if any(
        r["status"]=="review" for r in rows) else 0


if __name__ == "__main__":
    raise SystemExit(main())
