"""Compare two explicit replay files from a shadow-off/on run.

Compares header, ordered tick coverage, all command payloads and state hashes.
Does not start games or prove equal behavior outside the observed horizon.
"""
from __future__ import annotations
import argparse
import gzip
import json
from pathlib import Path
import sys


def load(path: Path) -> dict:
    opener = gzip.open if path.suffix.lower() == ".gz" else open
    with opener(path, "rt", encoding="utf-8") as f:
        return json.load(f)


def validate(replay: dict) -> tuple[int, int]:
    if not isinstance(replay, dict):
        raise ValueError("not a replay object")
    header = replay.get("header")
    if not isinstance(header, dict) or not {"version", "seed", "map_name", "rules_hash", "tick_hz"} <= header.keys():
        raise ValueError("missing replay identity")
    ticks = replay.get("ticks")
    if not isinstance(ticks, list) or not ticks:
        raise ValueError("no tick records")
    previous = None
    hashes = commands = 0
    for index, row in enumerate(ticks):
        if not isinstance(row, dict) or type(row.get("tick")) is not int or row["tick"] < 0:
            raise ValueError("invalid tick")
        # The native recorder may append a final command/hash row at the
        # same tick as the last ordinary record. Preserve it verbatim.
        terminal_record = (index == len(ticks) - 1 and row["tick"] == previous
                           and "state_hash" in row)
        if previous is not None and row["tick"] != previous + 1 and not terminal_record:
            raise ValueError("nonconsecutive or nonterminal duplicate tick")
        previous = row["tick"]
        if not isinstance(row.get("commands"), list):
            raise ValueError("missing command list")
        commands += len(row["commands"])
        if "state_hash" in row:
            if type(row["state_hash"]) is not int or row["state_hash"] < 0:
                raise ValueError("invalid state hash")
            hashes += 1
    return commands, hashes


def compare(off: dict, on: dict) -> dict:
    n, h = validate(off)
    n2, h2 = validate(on)
    result = {"off_ticks": len(off["ticks"]), "on_ticks": len(on["ticks"]),
              "off_commands": n, "on_commands": n2, "off_hashes": h, "on_hashes": h2}
    if off["header"] != on["header"]:
        return {**result, "status": "identity_mismatch"}
    for a, b in zip(off["ticks"], on["ticks"]):
        if a["tick"] != b["tick"]:
            return {**result, "status": "tick_mismatch", "off_tick": a["tick"], "on_tick": b["tick"]}
        if a["commands"] != b["commands"]:
            return {**result, "status": "command_mismatch", "tick": a["tick"]}
        if ("state_hash" in a) != ("state_hash" in b) or a.get("state_hash") != b.get("state_hash"):
            return {**result, "status": "state_hash_mismatch", "tick": a["tick"]}
    if len(off["ticks"]) != len(on["ticks"]):
        return {**result, "status": "different_horizon"}
    if not h or not n:
        return {**result, "status": "insufficient_evidence"}
    return {**result, "status": "observed_streams_equal", "last_tick": off["ticks"][-1]["tick"]}


def main() -> int:
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("off", type=Path)
    p.add_argument("on", type=Path)
    args = p.parse_args()
    try:
        result = compare(load(args.off), load(args.on))
    except (OSError, ValueError, TypeError) as e:
        result = {"status": "invalid_input", "reason": str(e)}
    print(json.dumps(result, indent=2, ensure_ascii=False))
    return 0 if result["status"] == "observed_streams_equal" else 1


if __name__ == "__main__":
    sys.exit(main())
