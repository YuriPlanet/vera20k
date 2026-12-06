"""Analyze AP020 capability coverage and production evidence, one match per log."""
from __future__ import annotations

import argparse
from collections import Counter, defaultdict
import json
from pathlib import Path
import sys

MARKER = "auto play: ap020_capability_receipt "
ROLES = ("AntiInfantry", "AntiVehicle", "AntiAir", "AntiStructure",
         "Artillery", "Scout", "Support")
CATEGORIES = frozenset(("Infantry", "Vehicle", "Aircraft", "Ship"))
SQUADS = frozenset(("Scout", "Defend", "Harass", "Attack"))
POTENTIAL = frozenset(("static_profile", "not_combat", "dynamic_gunner",
                       "no_profile", "unknown_type"))


def number(value, name):
    if type(value) is not int or value < 0:
        raise ValueError(f"{name} must be a nonnegative integer")
    return value


def optional_number(value, name):
    if value is not None:
        number(value, name)


def boolean(value, name):
    if type(value) is not bool:
        raise ValueError(f"{name} must be boolean")


def vector(value, name):
    if not isinstance(value, list) or len(value) != len(ROLES):
        raise ValueError(f"{name} must have seven role counts")
    return [number(x, name) for x in value]


def gap(threat, supply):
    # Same i32 saturation boundary as Census.shortfall.
    cap = 2**31 - 1
    return [max(0, min(t, cap) - min(a, cap)) for t, a in zip(threat, supply)]


def choice(value, allowed, name):
    if not isinstance(value, str) or value not in allowed:
        raise ValueError(f"invalid {name}: {value!r}")


def potential(row):
    if not isinstance(row, dict):
        raise ValueError("potential must be an object")
    choice(row["status"], POTENTIAL, "potential status")
    mask = row["mask"]
    if row["status"] == "static_profile":
        if number(mask, "mask") >= 1 << len(ROLES):
            raise ValueError("mask outside role vocabulary")
    elif mask is not None:
        raise ValueError("unknown/noncombat potential cannot carry a role mask")


def validate(row):
    if not isinstance(row, dict) or type(row.get("schema")) is not int or row["schema"] != 1:
        raise ValueError("unsupported capability schema")
    number(row["tick"], "tick")
    number(row["house_id"], "house_id")
    if row["event"] == "proposal":
        number(row["type_id"], "type_id")
        if not isinstance(row["type"], str) or not row["type"]:
            raise ValueError("missing type name")
        choice(row["category"], CATEGORIES, "category")
        if type(row["quote"]) is not int:
            raise ValueError("quote must be an integer")
        potential(row["potential"])
        vector(row["policy_shortfall"], "policy_shortfall")
        return
    if row["event"] != "sample":
        raise ValueError("unknown capability event")
    for key in ("honest", "forces_enabled", "production_enabled"):
        boolean(row[key], key)
    for key in ("threat", "able", "policy_shortfall", "sampled_able",
                "available_coverage", "main_coverage"):
        vector(row[key], key)
    n = number(row["coverage_records"], "coverage_records")
    if number(row["missing_actors"], "missing_actors") != 0:
        raise ValueError("census contribution refers to missing actor")
    if row["sampled_able"] != row["able"] or any(a > n for a in row["able"]):
        raise ValueError("coverage contribution does not reproduce Census.able")
    if row["policy_shortfall"] != gap(row["threat"], row["able"]):
        raise ValueError("policy shortfall mismatch")
    if any(not 0 <= m <= a <= b for m, a, b in
           zip(row["main_coverage"], row["available_coverage"], row["able"])):
        raise ValueError("availability projection is not a subset of census supply")
    squads = row["squads"]
    if not isinstance(squads, list):
        raise ValueError("squads must be a list")
    seen = set()
    for team in squads:
        choice(team["role"], SQUADS, "squad")
        if team["role"] in seen:
            raise ValueError("duplicate squad")
        seen.add(team["role"])
        choice(team["state"], ("Ready", "Muster"), "squad state")
        number(team["want"], "want")
        members = number(team["members"], "members")
        eligible = number(team["eligible_members"], "eligible_members")
        counts = vector(team["coverage"], "squad coverage")
        bound = (row["main_coverage"] if team["role"] in ("Attack", "Harass")
                 else row["available_coverage"])
        if eligible > members or eligible > n or any(c > min(eligible, b)
                                                     for c, b in zip(counts, bound)):
            raise ValueError("invalid squad coverage")
    lines = row["lines"]
    if not isinstance(lines, list):
        raise ValueError("lines must be a list")
    seen = set()
    for line in lines:
        category = line["category"]
        choice(category, CATEGORIES, "line category")
        if category in seen:
            raise ValueError("duplicate production line")
        seen.add(category)
        boolean(line["present"], "present")
        if not line["present"]:
            continue
        for key in ("product_type_id", "product_entity", "ready_type_id"):
            optional_number(line[key], key)
        number(line["queued"], "queued")
        boolean(line["suspended"], "suspended")
        boolean(line["product_in_coverage_sample"], "product_in_coverage_sample")
        if line["product_in_coverage_sample"] and line["product_entity"] is None:
            raise ValueError("overlap without product identity")
        if line["product_type_id"] is None:
            if any(line[k] is not None for k in ("product_entity", "ready_type_id", "potential")):
                raise ValueError("no product with nonempty product fields")
        else:
            potential(line["potential"])
            if line["ready_type_id"] is not None and line["ready_type_id"] != line["product_type_id"]:
                raise ValueError("ready type does not match held product")
    if seen != CATEGORIES:
        raise ValueError("missing mobile production line")


def parse(lines):
    houses = defaultdict(lambda: {"samples": [], "proposals": []})
    samples = set()
    for lineno, line in enumerate(lines, 1):
        if MARKER not in line:
            continue
        try:
            row = json.loads(line.split(MARKER, 1)[1])
            validate(row)
            h = houses[row["house_id"]]
            if row["event"] == "sample":
                key = (row["house_id"], row["tick"])
                if key in samples:
                    raise ValueError("duplicate sample; use one match per log")
                samples.add(key)
                h["samples"].append(row)
            else:
                h["proposals"].append(row)
        except (ValueError, KeyError, TypeError, AttributeError) as exc:
            raise ValueError(f"capability receipt line {lineno}: {exc}") from exc
    return houses


def by_role(values):
    return dict(zip(ROLES, values))


def summarize(houses):
    result = {"schema": 1, "observed": bool(houses), "houses": {},
              "notes": [
                  "One match per log. House and type IDs are native run-local identities.",
                  "Census.able is the existing policy supply; availability is a projection, not a new production policy.",
                  "Role coverage can overlap within the same actor and does not measure ready firepower.",
                  "Threat is the policy knowledge vector; honest=false must be separated in interpretation.",
                  "Available/main shortfalls use the global threat vector for screening, not a squad-specific demand or purchase count.",
                  "Squad eligibility uses existing role predicates on current roster; spatial recruitment gates are not repeated.",
                  "A held product, queue length or final proposal is not admission, delivery or reinforcement.",
                  "Static profiles do not predict active gunner weapons. Unknown profiles remain unknown.",
                  "Sample sums count role-observations, not unique actors or elapsed time.",
              ]}
    for house, data in sorted(houses.items()):
        samples = sorted(data["samples"], key=lambda r: r["tick"])
        proposals = data["proposals"]
        enabled = [r for r in samples if r["forces_enabled"]]
        supply = []
        for i, role in enumerate(ROLES):
            supply.append({"role": role,
                           "policy_gap_sample_sum": sum(r["policy_shortfall"][i] for r in enabled),
                           "available_gap_sample_sum": sum(gap(r["threat"], r["available_coverage"])[i] for r in enabled),
                           "main_gap_sample_sum": sum(gap(r["threat"], r["main_coverage"])[i] for r in enabled),
                           "able_but_not_available_sample_sum": sum(r["able"][i] - r["available_coverage"][i] for r in enabled)})
        squad_rows = defaultdict(list)
        for sample in enabled:
            for team in sample["squads"]:
                squad_rows[team["role"]].append(team)
        held = Counter()
        overlap = 0
        for sample in samples:
            for line in sample["lines"]:
                if line["present"] and line["product_type_id"] is not None:
                    held[line["potential"]["status"]] += 1
                    overlap += int(line["product_in_coverage_sample"])
        proposal_status = Counter(r["potential"]["status"] for r in proposals)
        overlap_roles = Counter()
        for row in proposals:
            mask = row["potential"]["mask"]
            if mask is not None:
                for i, role in enumerate(ROLES):
                    if mask & (1 << i) and row["policy_shortfall"][i] > 0:
                        overlap_roles[role] += 1
        result["houses"][str(house)] = {
            "sample_count": len(samples),
            "forces_enabled_samples": len(enabled),
            "honest_modes": sorted({r["honest"] for r in samples}),
            "role_gap_screen": supply if enabled else None,
            "squad_screen": {role: {
                "samples": len(rows),
                "roster_deficit_sample_sum": sum(max(0, r["want"]-r["members"]) for r in rows),
                "eligible_deficit_sample_sum": sum(max(0, r["want"]-r["eligible_members"]) for r in rows),
                "coverage_sample_sums": by_role([sum(r["coverage"][i] for r in rows) for i in range(len(ROLES))]),
            } for role, rows in sorted(squad_rows.items())},
            "held_product_observations_by_potential": dict(sorted(held.items())) if samples else None,
            "held_product_coverage_overlap_observations": overlap if samples else None,
            "proposal_events": len(proposals),
            "proposal_potential_status": dict(sorted(proposal_status.items())),
            "static_proposals_overlapping_policy_gap_by_role": by_role([overlap_roles[r] for r in ROLES]),
            "samples": samples, "proposals": proposals,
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
        print(f"capability report: {len(report['houses'])} houses; observed={report['observed']}")
        return 0
    except (OSError, ValueError, KeyError, TypeError) as exc:
        print(f"capability report: {exc}", file=sys.stderr)
        return 2


if __name__ == "__main__":
    raise SystemExit(main())
