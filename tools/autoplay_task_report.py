"""Analyze AP020 task receipts. Samples and terminal observations, not a replay."""
from __future__ import annotations

import argparse
from collections import Counter, defaultdict
import json
from pathlib import Path
import sys

MARKER = "auto play: ap020_task_receipt "
ACTIVITY = ("native_target", "native_destination", "no_goal_parked_intent",
            "no_goal_other_intent", "no_goal_held", "no_goal_unclaimed")
FIELDS = ("eligible", *ACTIVITY, "front_assigned", "front_no_goal")
KINDS = frozenset(("Crate", "Engineer", "Bridge", "Disarm", "Spy", "Garrison",
                   "Bunker", "Counter", "Yard", "Recycle"))
PHASES = frozenset(("Traveling", "AwaitingResult", "Interrupted"))
REASONS = frozenset(("EffectObserved", "ActorUnavailable", "ScopeReleased",
                     "TargetChanged", "Unconfirmed", "NoProgress",
                     "RefusalsExhausted", "SafetyBlocked"))
ROLES = frozenset(("Defend", "Scout", "Harass", "Attack"))
STATES = frozenset(("Muster", "Ready"))


def uint(value, name):
    if type(value) is not int or value < 0:
        raise ValueError(f"{name} must be a nonnegative integer")
    return value


def optional_uint(value, name):
    if value is not None:
        uint(value, name)


def choice(value, options, name):
    if not isinstance(value, str) or value not in options:
        raise ValueError(f"invalid {name}: {value!r}")


def counts(row):
    if not isinstance(row, dict):
        raise ValueError("activity must be an object")
    for field in FIELDS:
        uint(row[field], field)
    idle = sum(row[k] for k in ACTIVITY[2:])
    if sum(row[k] for k in ACTIVITY) != row["eligible"]:
        raise ValueError("activity partition does not equal eligible")
    if not (row["front_no_goal"] <= min(idle, row["front_assigned"])
            and row["front_assigned"] <= row["eligible"]
            and row["front_assigned"] - row["front_no_goal"] <= row["eligible"] - idle):
        raise ValueError("front counts inconsistent with activity")


def grouped(row, allowed, total, label):
    if not isinstance(row, dict):
        raise ValueError(f"{label} must be an object")
    for key, n in row.items():
        choice(key, allowed, label)
        uint(n, label)
    if sum(row.values()) != total:
        raise ValueError(f"{label} total mismatch")


def validate(row):
    if not isinstance(row, dict) or type(row.get("schema")) is not int or row["schema"] != 1:
        raise ValueError("unsupported task receipt schema")
    uint(row["house_id"], "house_id")
    uint(row["tick"], "tick")
    if row["event"] == "sample":
        if type(row["forces_enabled"]) is not bool:
            raise ValueError("forces_enabled must be boolean")
        counts(row["main"])
        counts(row["no_squad"])
        jobs = uint(row["jobs"], "jobs")
        grouped(row["jobs_by_kind"], KINDS, jobs, "job kind")
        grouped(row["jobs_by_phase"], PHASES, jobs, "job phase")
        main = row["main"]
        multi = uint(row["multiple_squad_memberships"], "multiple memberships")
        if multi > main["eligible"] - row["no_squad"]["eligible"]:
            raise ValueError("multiple memberships exceed assigned eligible units")
        squads = row["squads"]
        if not isinstance(squads, list):
            raise ValueError("squads must be a list")
        seen = set()
        totals = Counter({k: row["no_squad"][k] for k in FIELDS})
        for squad in squads:
            role = squad["role"]
            choice(role, ROLES, "role")
            if role in seen:
                raise ValueError("duplicate squad role")
            seen.add(role)
            choice(squad["state"], STATES, "squad state")
            uint(squad["want"], "want")
            optional_uint(squad["target"], "target")
            members = uint(squad["members"], "members")
            activity = squad["activity"]
            counts(activity)
            if activity["eligible"] > members:
                raise ValueError("eligible squad units exceed roster")
            if any(activity[k] > main[k] for k in FIELDS):
                raise ValueError("squad activity exceeds main activity")
            totals.update({k: activity[k] for k in FIELDS})
        if any(row["no_squad"][k] > main[k] or totals[k] < main[k] for k in FIELDS):
            raise ValueError("incomplete membership projection")
        if not multi and any(totals[k] != main[k] for k in FIELDS):
            raise ValueError("disjoint membership projection mismatch")
        if multi and not multi <= totals["eligible"] - main["eligible"] <= multi * max(1, len(squads) - 1):
            raise ValueError("overlapping membership projection mismatch")
    elif row["event"] == "end":
        for k in ("actor", "assigned_at", "last_progress", "last_requested", "refusals"):
            uint(row[k], k)
        for k in ("assigned_at", "last_progress", "last_requested"):
            if row[k] > row["tick"]:
                raise ValueError(f"{k} occurs after end")
        choice(row["kind"], KINDS, "job kind")
        choice(row["phase"], PHASES, "job phase")
        choice(row["reason"], REASONS, "end reason")
        optional_uint(row["target"], "target")
        cell = row["cell"]
        if cell is not None:
            if not isinstance(cell, list) or len(cell) != 2:
                raise ValueError("invalid cell")
            for coordinate in cell:
                if uint(coordinate, "cell coordinate") > 65535:
                    raise ValueError("cell coordinate out of range")
    else:
        raise ValueError("unknown task receipt event")


def parse(lines):
    houses = defaultdict(lambda: {"samples": [], "ends": []})
    sample_keys = set()
    for lineno, line in enumerate(lines, 1):
        if MARKER not in line:
            continue
        try:
            row = json.loads(line.split(MARKER, 1)[1])
            validate(row)
            house = houses[row["house_id"]]
            if row["event"] == "sample":
                key = (row["house_id"], row["tick"])
                if key in sample_keys:
                    raise ValueError("duplicate sample for house and tick; use one match per log")
                sample_keys.add(key)
                house["samples"].append(row)
            else:
                # Multiple terminal observations at the same tick are legitimate.
                # Do not deduplicate by actor, goal or textual equality.
                house["ends"].append(row)
        except (ValueError, KeyError, TypeError) as exc:
            raise ValueError(f"task receipt line {lineno}: {exc}") from exc
    return houses


def aggregate(rows):
    totals = {k: sum(r[k] for r in rows) for k in FIELDS}
    n = totals["eligible"]
    return {"sample_sums": totals, "samples": len(rows),
            "no_goal_unclaimed_fraction": totals["no_goal_unclaimed"] / n if n else None,
            "no_goal_other_intent_fraction": totals["no_goal_other_intent"] / n if n else None,
            "front_no_goal_fraction_of_assigned": totals["front_no_goal"] / totals["front_assigned"]
                if totals["front_assigned"] else None}


def summarize(houses):
    result = {"schema": 1, "observed": bool(houses), "houses": {},
              "notes": [
                  "One match per log; house IDs are native interned IDs, not cross-run identities.",
                  "Samples are observations after the existing reconciliation and regroup boundary, not elapsed-time utilization.",
                  "Main eligibility is Census.main_available, not all owned combat units.",
                  "Target presence is not fire readiness. No-goal and parked states are not proof of a defect.",
                  "Squad memberships can overlap; report overlap explicitly rather than treating their sum as unique units.",
                  "Terminal observations cover finish_specialist_job only; direct releases and unobserved effects are not a complete lifecycle.",
                  "EffectObserved is not proof that the actor caused the effect. Missing events are not zero failures.",
              ]}
    for house_id, data in sorted(houses.items()):
        samples = sorted(data["samples"], key=lambda r: r["tick"])
        ends = data["ends"]
        enabled = [r for r in samples if r["forces_enabled"]]
        roles = defaultdict(list)
        for sample in enabled:
            for squad in sample["squads"]:
                roles[squad["role"]].append(squad)
        kind_reasons = defaultdict(Counter)
        for end in ends:
            kind_reasons[end["kind"]][end["reason"]] += 1
        result["houses"][str(house_id)] = {
            "sample_count": len(samples), "forces_enabled_samples": len(enabled),
            "sample_ticks": [r["tick"] for r in samples],
            "main_forces_enabled": aggregate([r["main"] for r in enabled]) if enabled else None,
            "no_squad_forces_enabled": aggregate([r["no_squad"] for r in enabled]) if enabled else None,
            "overlap_samples": sum(r["multiple_squad_memberships"] > 0 for r in enabled),
            "squads_forces_enabled": {
                role: {**aggregate([r["activity"] for r in rows]),
                       "muster_samples": sum(r["state"] == "Muster" for r in rows),
                       "member_deficit_sample_sum": sum(max(0, r["want"] - r["members"]) for r in rows),
                       "eligible_deficit_sample_sum": sum(max(0, r["want"] - r["activity"]["eligible"]) for r in rows)}
                for role, rows in sorted(roles.items())},
            "end_events": len(ends),
            "end_reasons": dict(sorted(Counter(r["reason"] for r in ends).items())),
            "end_reasons_by_kind": {kind: dict(sorted(reasons.items()))
                                    for kind, reasons in sorted(kind_reasons.items())},
            "samples": samples, "ends": ends,
        }
    return result


def main(argv=None):
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("log", type=Path)
    p.add_argument("--out", type=Path, required=True)
    args = p.parse_args(argv)
    try:
        with args.log.open(encoding="utf-8", errors="replace") as f:
            report = summarize(parse(f))
        with args.out.open("x", encoding="utf-8") as f:
            json.dump(report, f, ensure_ascii=False, indent=2)
            f.write("\n")
        print(f"task report: {len(report['houses'])} houses; observed={report['observed']}; {args.out}")
        return 0
    except (OSError, ValueError, KeyError, TypeError) as exc:
        print(f"task report: {exc}", file=sys.stderr)
        return 2


if __name__ == "__main__":
    raise SystemExit(main())
