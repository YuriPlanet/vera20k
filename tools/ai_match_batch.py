#!/usr/bin/env python3
"""Run headless AI-vs-AI matches and compare two contestants.

Each match writes a full report directory through ``sim-bench --ai-report-dir``:
``meta.json``, ``samples.jsonl``, ``events.jsonl``, ``summary.json``,
``digest.json`` and ``digest.md``. This runner schedules seeds and seat swaps,
then writes one aggregate experiment file for quick comparison of win rates,
economy, army size and AI reason-code frequency.

Example config (JSON; paths in seat_args are relative to the config file)::

    {
      "engine": "target/fast/sim-bench.exe",
      "ra2_dir": "H:/Red-Alert-2-Yuris-Revenge",
      "out": "ai-match-runs/commander-ab",
      "map": "GoldSt.mmx",
      "computers": 2,
      "ticks": 9000,
      "seeds": [1, 2, 3],
      "sample_every": 15,
      "swap_seats": true,
      "jobs": 1,
      "base_args": ["--watchers", "1", "--difficulty", "vera,vera"],
      "contestants": {
        "baseline": [],
        "candidate": ["--seat-vera-ai-ini", "{seat}:candidate.ini"]
      }
    }

For ``computers: 4`` the first half of the seats play the first contestant and
the second half the second contestant; ``swap_seats`` runs the mirror match so
seat bias cancels. ``seat_args`` are expanded once per assigned seat, with
``{seat}`` replaced by the actual computer seat number (counted from 1, the
same numbering as ``--original-ai`` and ``--seat-vera-ai-ini``).
"""

from __future__ import annotations

import argparse
import concurrent.futures
import json
import os
import shlex
import subprocess
import sys
from pathlib import Path
from typing import Any

SCHEMA_VERSION = 1


def load_config(path: Path, args: argparse.Namespace) -> dict[str, Any]:
    try:
        config = json.loads(path.read_text(encoding="utf-8"))
    except (OSError, json.JSONDecodeError) as error:
        raise SystemExit(f"read config {path}: {error}")
    if not isinstance(config, dict):
        raise SystemExit(f"config {path} must be a JSON object")
    if args.engine:
        config["engine"] = args.engine
    if args.out:
        config["out"] = args.out
    if args.seeds:
        try:
            config["seeds"] = [int(part, 0) for part in args.seeds.split(",") if part.strip()]
        except ValueError:
            raise SystemExit("--seeds needs comma-separated integers")
    if args.jobs is not None:
        config["jobs"] = args.jobs
    return config


def resolve_engine(config: dict[str, Any], config_dir: Path, cli_engine: str | None) -> Path:
    raw = config.get("engine")
    if not raw:
        raise SystemExit("config needs \"engine\" (path to sim-bench) or --engine")
    path = Path(str(raw))
    if path.is_absolute():
        engine = path
    elif cli_engine:
        engine = path.resolve()
    elif (config_dir / path).exists():
        engine = (config_dir / path).resolve()
    else:
        engine = path.resolve()
    if not engine.exists():
        raise SystemExit(
            f"sim-bench engine not found: {engine}\n"
            "Build it with: python -m tools.cargo_run -- build --locked --profile fast "
            "-p vera20k-core --bin sim-bench"
        )
    return engine


def iter_arg_groups(template: list[str]) -> list[tuple[str, str | None]]:
    """Split argv-like tokens into flags with an optional following value.

    A token after a flag is a value only when it does not start with `--`;
    boolean flags (`--fix-original-bugs`, `--verify-recording`, ...) therefore
    stay standalone and do not consume the next flag.
    """
    groups: list[tuple[str, str | None]] = []
    index = 0
    while index < len(template):
        flag = str(template[index])
        if (
            flag.startswith("--")
            and index + 1 < len(template)
            and not str(template[index + 1]).startswith("--")
        ):
            groups.append((flag, str(template[index + 1])))
            index += 2
        else:
            groups.append((flag, None))
            index += 1
    return groups


def resolve_value_arg(flag: str, value: str, config_dir: Path) -> str:
    if flag == "--seat-vera-ai-ini" and ":" in value:
        seat_part, file_part = value.split(":", 1)
        path = Path(file_part)
        if not path.is_absolute():
            path = (config_dir / path).resolve()
        return f"{seat_part}:{path}"
    if flag == "--vera-ai-ini":
        path = Path(value)
        if not path.is_absolute():
            path = (config_dir / path).resolve()
        return str(path)
    return value


def expand_value(flag: str, value: str, seat: int, config_dir: Path) -> str:
    return resolve_value_arg(flag, value.replace("{seat}", str(seat)), config_dir)


def expand_args(template: list[str], seats: list[int], config_dir: Path) -> list[str]:
    """Expand `{seat}` in seat-specific flag groups, once per assigned seat.

    Flag groups without `{seat}` (such as a boolean switch) are passed once.
    """
    if not template:
        return []
    out: list[str] = []
    default_seat = seats[0] if seats else 0
    for flag, value in iter_arg_groups(template):
        has_seat = "{seat}" in flag or (value is not None and "{seat}" in value)
        targets = seats if has_seat else [default_seat]
        for seat in targets:
            out.append(flag.replace("{seat}", str(seat)))
            if value is not None:
                out.append(expand_value(flag, value, seat, config_dir))
    return out


def resolve_relative_file_args(args_list: list[str], config_dir: Path) -> list[str]:
    """Resolve relative INI paths in base/extra args beside the config file."""
    out: list[str] = []
    for flag, value in iter_arg_groups(args_list):
        out.append(flag)
        if value is not None:
            out.append(resolve_value_arg(flag, value, config_dir))
    return out


def build_match_plan(config: dict[str, Any], config_dir: Path) -> list[dict[str, Any]]:
    try:
        contestants = list(config["contestants"].items())
    except (KeyError, AttributeError):
        raise SystemExit("config needs a \"contestants\" object with two entries")
    if len(contestants) != 2:
        raise SystemExit("contestants must name exactly two entries (A and B)")
    for name, value in contestants:
        if not isinstance(value, list):
            raise SystemExit(f"contestant {name!r} args must be a list")
    names = [name for name, _ in contestants]
    computers = int(config.get("computers", 2))
    if computers < 2 or computers % 2 != 0:
        raise SystemExit("computers must be an even number >= 2 so each contestant owns half the seats")
    half = computers // 2
    seeds = config.get("seeds", [1])
    if not isinstance(seeds, list) or not seeds:
        raise SystemExit("\"seeds\" must be a non-empty list")
    swap = bool(config.get("swap_seats", True))
    orders = [(names[0], names[1])]
    if swap:
        orders.append((names[1], names[0]))
    map_name = str(config.get("map", "Death.mmx"))
    ticks = int(config.get("ticks", 9000))
    base_args = resolve_relative_file_args(
        [str(part) for part in config.get("base_args", ["--watchers", "1"])],
        config_dir,
    )
    extra_args = resolve_relative_file_args(
        [str(part) for part in config.get("extra_args", [])],
        config_dir,
    )
    sample_every = config.get("sample_every")
    plan: list[dict[str, Any]] = []
    seen_ids: set[str] = set()
    for seed in seeds:
        for first, second in orders:
            # Recompute assignment from the order so swapped matches flip seats.
            normal_seats = {
                names[0]: list(range(1, half + 1)),
                names[1]: list(range(half + 1, computers + 1)),
            }
            if (first, second) == (names[0], names[1]):
                assignments = normal_seats
            else:
                assignments = {
                    names[0]: normal_seats[names[1]],
                    names[1]: normal_seats[names[0]],
                }
            order_tag = f"{first}-first"
            match_id = f"seed-{seed}-{order_tag}"
            if match_id in seen_ids:
                raise SystemExit(f"duplicate match id {match_id!r}; seeds must be unique")
            seen_ids.add(match_id)
            plan.append(
                {
                    "id": match_id,
                    "seed": int(seed),
                    "order": [first, second],
                    "assignments": assignments,
                    "map": map_name,
                    "computers": computers,
                    "ticks": ticks,
                    "base_args": base_args,
                    "extra_args": extra_args,
                    "sample_every": sample_every,
                    "contestant_args": {name: list(value) for name, value in contestants},
                }
            )
    return plan


def build_command(
    item: dict[str, Any],
    engine: Path,
    config: dict[str, Any],
    config_dir: Path,
    report_dir: Path,
) -> list[str]:
    cmd = [
        str(engine),
        "--scenario",
        "skirmish",
        "--map",
        item["map"],
        "--computers",
        str(item["computers"]),
        "--ticks",
        str(item["ticks"]),
        "--seed",
        str(item["seed"]),
        "--ai-report-dir",
        str(report_dir),
    ]
    if item.get("sample_every") is not None:
        cmd.extend(["--ai-sample-every", str(int(item["sample_every"]))])
    ra2_dir = config.get("ra2_dir")
    if ra2_dir:
        path = Path(str(ra2_dir))
        if not path.is_absolute():
            path = (config_dir / path).resolve()
        cmd.extend(["--ra2-dir", str(path)])
    cmd.extend(item["base_args"])
    for name, seats in item["assignments"].items():
        template = item["contestant_args"].get(name, [])
        cmd.extend(expand_args(template, seats, config_dir))
    cmd.extend(item["extra_args"])
    return cmd


def run_match(
    item: dict[str, Any],
    engine: Path,
    config: dict[str, Any],
    config_dir: Path,
    out_dir: Path,
    dry_run: bool,
) -> dict[str, Any]:
    report_dir = out_dir / "matches" / item["id"]
    cmd = build_command(item, engine, config, config_dir, report_dir)
    entry: dict[str, Any] = {
        "id": item["id"],
        "seed": item["seed"],
        "order": item["order"],
        "assignments": item["assignments"],
        "command": cmd,
        "report_dir": str(report_dir),
        "returncode": None,
        "status": "dry-run" if dry_run else "error",
        "error": None,
    }
    if dry_run:
        return entry
    report_dir.mkdir(parents=True, exist_ok=True)
    log_path = report_dir / "sim-bench.log"
    env = os.environ.copy()
    ra2_dir = config.get("ra2_dir")
    if ra2_dir and not env.get("RA2_DIR"):
        path = Path(str(ra2_dir))
        if not path.is_absolute():
            path = (config_dir / path).resolve()
        env["RA2_DIR"] = str(path)
    with log_path.open("w", encoding="utf-8") as log:
        log.write(shlex.join(cmd) + "\n\n")
        log.flush()
        try:
            result = subprocess.run(cmd, stdout=log, stderr=subprocess.STDOUT, env=env)
        except OSError as error:
            entry["error"] = f"launch failed: {error}"
            return entry
    entry["returncode"] = result.returncode
    if result.returncode != 0:
        entry["error"] = f"sim-bench exited {result.returncode}; see {log_path}"
        return entry
    summary_path = report_dir / "summary.json"
    try:
        summary = json.loads(summary_path.read_text(encoding="utf-8"))
    except (OSError, json.JSONDecodeError) as error:
        entry["error"] = f"read {summary_path}: {error}"
        return entry
    entry["summary"] = summary
    entry["status"] = "completed" if summary.get("completed", True) else "failed"
    if summary.get("error"):
        entry["error"] = summary["error"]
    return entry


def house_metric(house: dict[str, Any], key: str, default: float = 0) -> float:
    final = house.get("final_sample") or {}
    if key == "peak_units":
        return float(house.get("peak_units", default))
    if key == "peak_structures":
        return float(house.get("peak_structures", default))
    if key == "peak_infantry":
        return float(house.get("peak_infantry", default))
    if key == "squads":
        return float(len(final.get("squads", [])))
    counts = final.get("counts", {})
    count_key = {"structures": "structure", "units": "unit"}.get(key, key)
    if key in ("structures", "units", "infantry", "aircraft"):
        return float(counts.get(count_key, default))
    return float(final.get(key, default))


def outcome_for_match(entry: dict[str, Any]) -> dict[str, Any]:
    summary = entry.get("summary") or {}
    assignments = entry["assignments"]
    names = list(assignments.keys())
    seat_to_name = {seat: name for name, seats in assignments.items() for seat in seats}
    winner_seats = summary.get("winner_seats") or []
    winners: list[str] = []
    if winner_seats:
        winners = sorted({seat_to_name.get(seat, f"seat-{seat}") for seat in winner_seats})
    elif summary.get("decided"):
        house_by_name = {house.get("name"): house for house in summary.get("houses", [])}
        for winner_name in summary.get("winners", []):
            house = house_by_name.get(winner_name, {})
            seat = house.get("seat")
            winners.append(seat_to_name.get(seat, winner_name))
        winners = sorted(set(winners))
    decided = bool(summary.get("decided"))
    if entry.get("status") != "completed":
        result = "error"
        winner = None
    elif not summary:
        result = "error"
        winner = None
    elif len(winners) == 1 and winners[0] in names:
        winner = winners[0]
        result = "decided"
    elif decided and winners:
        winner = "draw"
        result = "draw"
    elif decided:
        winner = "draw"
        result = "draw"
    else:
        winner = None
        result = "timeout"
    per_contestant: dict[str, dict[str, Any]] = {}
    for name in names:
        houses = [
            house
            for house in summary.get("houses", [])
            if house.get("seat") in assignments[name]
        ]
        reason_events: dict[str, int] = {}
        for house in houses:
            for code, count in (house.get("reason_events") or {}).items():
                reason_events[code] = reason_events.get(code, 0) + int(count)
        if houses:
            metrics = {
                "credits": sum(house_metric(h, "credits") for h in houses) / len(houses),
                "structures": sum(house_metric(h, "structures") for h in houses) / len(houses),
                "units": sum(house_metric(h, "units") for h in houses) / len(houses),
                "peak_units": sum(house_metric(h, "peak_units") for h in houses) / len(houses),
                "spent": sum(house_metric(h, "spent") for h in houses) / len(houses),
                "built": sum(house_metric(h, "built") for h in houses) / len(houses),
                "units_lost": sum(house_metric(h, "units_lost") for h in houses) / len(houses),
                "buildings_lost": sum(house_metric(h, "buildings_lost") for h in houses) / len(houses),
            }
        else:
            metrics = {
                key: 0.0
                for key in (
                    "credits",
                    "structures",
                    "units",
                    "peak_units",
                    "spent",
                    "built",
                    "units_lost",
                    "buildings_lost",
                )
            }
        per_contestant[name] = {
            "seats": assignments[name],
            "houses_defeated": sum(1 for house in houses if house.get("defeated")),
            "houses": len(houses),
            "metrics": metrics,
            "reason_events": reason_events,
        }
    return {
        "status": entry["status"],
        "decided": decided,
        "result": result,
        "winner": winner,
        "winners": winners,
        "duration_s": summary.get("duration_s"),
        "ticks_completed": summary.get("ticks_completed"),
        "error": entry.get("error"),
        "per_contestant": per_contestant,
    }


def aggregate(
    config: dict[str, Any],
    plan: list[dict[str, Any]],
    entries: list[dict[str, Any]],
    config_path: Path,
    out_dir: Path,
) -> dict[str, Any]:
    names = list(plan[0]["contestant_args"].keys()) if plan else []
    matches: list[dict[str, Any]] = []
    totals: dict[str, dict[str, Any]] = {
        name: {
            "matches": 0,
            "wins": 0,
            "losses": 0,
            "draws": 0,
            "timeouts": 0,
            "errors": 0,
            "duration_s": 0.0,
            "metric_sums": {
                key: 0.0
                for key in (
                    "credits",
                    "structures",
                    "units",
                    "peak_units",
                    "spent",
                    "built",
                    "units_lost",
                    "buildings_lost",
                )
            },
            "reason_events": {},
        }
        for name in names
    }
    for entry in entries:
        outcome = outcome_for_match(entry) if entry.get("summary") else {
            "status": entry["status"],
            "decided": False,
            "result": "error" if entry["status"] != "dry-run" else "dry-run",
            "winner": None,
            "winners": [],
            "duration_s": None,
            "ticks_completed": None,
            "error": entry.get("error"),
            "per_contestant": {},
        }
        if entry["status"] == "dry-run":
            matches.append(
                {
                    "id": entry["id"],
                    "seed": entry["seed"],
                    "order": entry["order"],
                    "assignments": entry["assignments"],
                    "command": entry["command"],
                    "report_dir": entry["report_dir"],
                    "outcome": outcome,
                }
            )
            continue
        match_record = {
            "id": entry["id"],
            "seed": entry["seed"],
            "order": entry["order"],
            "assignments": entry["assignments"],
            "report_dir": entry["report_dir"],
            "returncode": entry.get("returncode"),
            "outcome": outcome,
        }
        matches.append(match_record)
        result = outcome["result"]
        for name in names:
            bucket = totals[name]
            bucket["matches"] += 1
            if result == "decided":
                if outcome["winner"] == name:
                    bucket["wins"] += 1
                elif outcome["winner"] in names:
                    bucket["losses"] += 1
                else:
                    bucket["draws"] += 1
            elif result == "timeout":
                bucket["timeouts"] += 1
                bucket["draws"] += 1
            elif result == "draw":
                bucket["draws"] += 1
            else:
                bucket["errors"] += 1
            if outcome.get("duration_s") is not None:
                bucket["duration_s"] += float(outcome["duration_s"])
            contestant = outcome.get("per_contestant", {}).get(name, {})
            for key, value in (contestant.get("metrics") or {}).items():
                bucket["metric_sums"][key] = bucket["metric_sums"].get(key, 0.0) + float(value)
            for code, count in (contestant.get("reason_events") or {}).items():
                bucket["reason_events"][code] = bucket["reason_events"].get(code, 0) + int(count)
    contestants_summary: dict[str, Any] = {}
    for name, bucket in totals.items():
        count = bucket["matches"]
        averages = {
            key: (value / count if count else 0.0)
            for key, value in bucket["metric_sums"].items()
        }
        contestants_summary[name] = {
            "matches": count,
            "wins": bucket["wins"],
            "losses": bucket["losses"],
            "draws": bucket["draws"],
            "timeouts": bucket["timeouts"],
            "errors": bucket["errors"],
            "win_rate": (bucket["wins"] / count) if count else 0.0,
            "average_duration_s": (bucket["duration_s"] / count if count else 0.0),
            "average_metrics": averages,
            "reason_events": dict(sorted(bucket["reason_events"].items())),
        }
    return {
        "schema_version": SCHEMA_VERSION,
        "config": config,
        "config_path": str(config_path),
        "out_dir": str(out_dir),
        "contestants": contestants_summary,
        "matches": matches,
    }


def fmt_num(value: Any, digits: int = 1) -> str:
    try:
        return f"{float(value):.{digits}f}"
    except (TypeError, ValueError):
        return str(value)


def render_report(batch: dict[str, Any]) -> str:
    names = list(batch["contestants"].keys())
    lines = [
        "# Headless AI comparison",
        "",
        f"- Config: `{batch['config_path']}`",
        f"- Output: `{batch['out_dir']}`",
        f"- Map: `{batch['config'].get('map', 'Death.mmx')}`  "
        f"Computers: `{batch['config'].get('computers', 2)}`  "
        f"Ticks: `{batch['config'].get('ticks', 9000)}`",
        "",
        "## Contestants",
        "",
        "| Contestant | Matches | Wins | Losses | Draws | Timeouts | Errors | Win rate | Avg duration (s) | Avg structures | Avg units | Avg peak units | Avg spent | Avg credits |",
        "|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|",
    ]
    for name in names:
        c = batch["contestants"][name]
        m = c["average_metrics"]
        lines.append(
            "| "
            + " | ".join(
                [
                    str(name),
                    str(c["matches"]),
                    str(c["wins"]),
                    str(c["losses"]),
                    str(c["draws"]),
                    str(c["timeouts"]),
                    str(c["errors"]),
                    fmt_num(c["win_rate"], 2),
                    fmt_num(c["average_duration_s"], 1),
                    fmt_num(m.get("structures")),
                    fmt_num(m.get("units")),
                    fmt_num(m.get("peak_units")),
                    fmt_num(m.get("spent")),
                    fmt_num(m.get("credits")),
                ]
            )
            + " |"
        )
    lines.extend(
        [
            "",
            "## Matches",
            "",
            "| Match | Seed | Order | Result | Winner | Duration (s) | Report |",
            "|---|---:|---|---|---|---:|---|",
        ]
    )
    for match in batch.get("matches", []):
        outcome = match["outcome"]
        winner = outcome.get("winner") or "-"
        duration = outcome.get("duration_s")
        report_dir = Path(match["report_dir"])
        link = f"`{report_dir.name}/digest.md`"
        lines.append(
            f"| {match['id']} | {match['seed']} | {', '.join(match['order'])} | "
            f"{outcome.get('result', outcome.get('status'))} | {winner} | "
            f"{fmt_num(duration, 1) if duration is not None else '-'} | {link} |"
        )
    lines.extend(["", "## Reason codes by contestant", ""])
    all_codes = sorted(
        {
            code
            for name in names
            for code in batch["contestants"][name].get("reason_events", {})
        }
    )
    if all_codes:
        lines.append("| Code | " + " | ".join(names) + " |")
        lines.append("|---|" + "---:|" * len(names))
        for code in all_codes:
            counts = [
                str(batch["contestants"][name]["reason_events"].get(code, 0)) for name in names
            ]
            lines.append(f"| `{code}` | " + " | ".join(counts) + " |")
    else:
        lines.append("No reason events were recorded.")
    lines.extend(
        [
            "",
            "Full per-match detail is under `matches/<id>/` "
            "(`digest.json`, `digest.md`, `samples.jsonl`, `events.jsonl`, `summary.json`, `meta.json`).",
            "",
        ]
    )
    return "\n".join(lines)


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--config", help="experiment JSON config")
    parser.add_argument("--engine", help="override path to sim-bench executable")
    parser.add_argument("--out", help="override output directory")
    parser.add_argument("--seeds", help="override config seeds, comma-separated")
    parser.add_argument("--jobs", type=int, help="override concurrent matches")
    parser.add_argument("--dry-run", action="store_true", help="print/record planned match commands only")
    parser.add_argument("--print-example", action="store_true", help="print an example config and exit")
    args = parser.parse_args(argv)
    if args.print_example:
        print(
            json.dumps(
                {
                    "engine": "target/fast/sim-bench.exe",
                    "ra2_dir": "H:/Red-Alert-2-Yuris-Revenge",
                    "out": "ai-match-runs/experiment",
                    "map": "GoldSt.mmx",
                    "computers": 2,
                    "ticks": 9000,
                    "seeds": [1, 2, 3],
                    "sample_every": 15,
                    "swap_seats": True,
                    "jobs": 1,
                    "base_args": ["--watchers", "1", "--difficulty", "vera,vera"],
                    "contestants": {
                        "baseline": [],
                        "candidate": ["--seat-vera-ai-ini", "{seat}:candidate.ini"],
                    },
                },
                indent=2,
            )
        )
        return 0
    if not args.config:
        parser.error("--config is required (use --print-example for an example)")
    config_path = Path(args.config).resolve()
    config = load_config(config_path, args)
    config_dir = config_path.parent
    engine = resolve_engine(config, config_dir, args.engine)
    out_raw = config.get("out")
    if not out_raw:
        raise SystemExit("config needs \"out\" or pass --out")
    out_dir = Path(str(out_raw))
    if not out_dir.is_absolute():
        if args.out:
            out_dir = out_dir.resolve()
        else:
            out_dir = (config_dir / out_dir).resolve()
    jobs = max(1, int(config.get("jobs", 1)))
    plan = build_match_plan(config, config_dir)
    out_dir.mkdir(parents=True, exist_ok=True)
    (out_dir / "config.json").write_text(json.dumps(config, indent=2) + "\n", encoding="utf-8")
    print(f"Running {len(plan)} match(es) with {jobs} worker(s) into {out_dir}", flush=True)
    entries: list[dict[str, Any] | None] = [None] * len(plan)
    if jobs == 1 or args.dry_run:
        for index, item in enumerate(plan):
            entries[index] = run_match(item, engine, config, config_dir, out_dir, args.dry_run)
            label = "planned" if args.dry_run else entries[index]["status"]
            print(f"[{index + 1}/{len(plan)}] {item['id']}: {label}", flush=True)
    else:
        with concurrent.futures.ThreadPoolExecutor(max_workers=jobs) as pool:
            future_to_index = {
                pool.submit(run_match, item, engine, config, config_dir, out_dir, args.dry_run): index
                for index, item in enumerate(plan)
            }
            for future in concurrent.futures.as_completed(future_to_index):
                index = future_to_index[future]
                entries[index] = future.result()
                print(
                    f"[{sum(entry is not None for entry in entries)}/{len(plan)}] "
                    f"{plan[index]['id']}: {entries[index]['status']}",
                    flush=True,
                )
    final_entries = [entry for entry in entries if entry is not None]
    batch = aggregate(config, plan, final_entries, config_path, out_dir)
    (out_dir / "batch_summary.json").write_text(
        json.dumps(batch, indent=2) + "\n", encoding="utf-8"
    )
    (out_dir / "batch_report.md").write_text(render_report(batch), encoding="utf-8")
    print(f"Wrote {out_dir / 'batch_summary.json'}")
    print(f"Wrote {out_dir / 'batch_report.md'}")
    if any(entry["status"] == "error" for entry in final_entries):
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())