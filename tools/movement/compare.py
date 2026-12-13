"""Compare complete group moves from two verified movement-trace recordings.

The exit is the last constrained cell on the travel axis. For example, +y=89
means that y=90 is the first free row. Only use like-for-like recordings with
one group order per vehicle and a common exit. No game assets are embedded.
"""
import argparse
import collections
import csv
import gzip
import json
import math
import statistics
from pathlib import Path


def load(path):
    tracks = collections.defaultdict(list)
    opener = gzip.open if path.suffix == ".gz" else open
    with opener(path, "rt", encoding="utf-8") as reader:
        info = json.loads(next(reader))
        if not all(info.get(field) for field in ("map_sha256", "inputs", "tick_hz")):
            raise ValueError(f"Regenerate {path} with movement-trace to check the map and inputs")
        frame = 0
        for line in reader:
            data = json.loads(line)
            if "final_hash" in data:
                if frame != info["ticks"] + 1 or not data["verified"]:
                    raise ValueError(f"{path} lacks complete frame checks")
                return info, tracks, data
            if data["tick"] != frame:
                raise ValueError(f"Missing tick {frame} from {path}")
            for key, sample in data["units"].items():
                tracks[key].append(sample)
            frame += 1
    raise ValueError(f"{path} has no final verification")


def axis(value):
    direction, cell = value.split("=")
    if direction not in ("+x", "-x", "+y", "-y"):
        raise ValueError("Expected +x, -x, +y or -y")
    return int(direction[-1] == "y"), int(cell), (-1 if direction[0] == "-" else 1)


def stops(values):
    """Count a new pause once, including short ones. Exclude initial and terminal rest."""
    return [t for t in range(1, len(values)) if values[t-1] and not values[t]]


def measure(samples, start, exit_plane):
    a, wall, sign = exit_plane
    b = 1 - a
    cell = [(v[1] // 256, v[2] // 256) for v in samples]
    slot = next((v[5] for v in samples[start:] if v[5] is not None), None)
    if slot is None:
        raise ValueError("No navigation slot recorded for a vehicle")
    n = len(samples)
    distance = [sign * (p[a] - wall) for p in cell]
    speed = [0.] + [math.hypot(u[1]-v[1], u[2]-v[2]) for u, v in zip(samples, samples[1:])]
    first = next((i for i in range(start, n) if speed[i]), n)
    err = max(abs(x-y) for x, y in zip(cell[-1], slot))
    last = max((i for i in range(start, n) if speed[i]), default=start-1)
    if err > 2:
        last = n-1
    moving = speed[start:last+1]
    pauses = [i + start for i in stops(moving)]
    lost = [i for i in range(start, last+1) if not speed[i]]
    turns = sum(abs((v[3] - u[3] + 32768) % 65536 - 32768)
                for u, v in zip(samples[start-1:last], samples[start:last+1]))
    steps = [(v[0]-u[0], v[1]-u[1]) for u, v in zip(cell[start-1:], cell[start:]) if u != v]
    side = [p[b] for p in steps if p[b]]
    # Use six-tick blocks to avoid mistaking discrete track points for braking.
    blocks = [sum(moving[t:t+6])/6 for t in range(0, len(moving)-5, 6)]
    brakes = sum(u >= 6 and v < .6*u for u, v in zip(blocks, blocks[1:]))
    far = [i for i in range(start, n) if distance[i] > 0]
    clear = far[0] if far else None
    goal_dist = sign * (slot[a]-wall)
    cross = {}
    for d in (1, 5, 9, 13, 17, 25, 33):
        if goal_dist < d+3:
            continue
        t = next((i for i in far if distance[i] >= d), None)
        if t is not None:
            cross[d] = (t, cell[t][b], slot[b], slot[a])
    row = dict(unit=samples[0][0], slot_x=slot[0], slot_y=slot[1], first_wait=first-start,
               stopped_ticks=len(lost), stops=len(pauses), brakes=brakes,
               deck_wait=sum(samples[t][4] for t in lost),
               exit_stops=sum(t > clear for t in pauses) if clear else None, cleared=clear,
               finish=last, heading_degrees=round(turns*360/65536, 2), cells=round(sum(moving)/256, 3),
               reversals=sum(x*u + y*v < 0 for (x,y),(u,v) in zip(steps, steps[1:])),
               zigzags=sum(u*v < 0 for u,v in zip(side, side[1:])), exact=int(err == 0),
               within_two=int(err <= 2), final_error=err)
    return row, cross, pauses, distance, [i for i in lost if i > first]


def pack(samples):
    # Store only changes. The viewer holds each sample until the next recorded tick.
    poses, plans = [], []
    for t, p in enumerate(samples):
        xy = p[1:5]
        if not poses or xy != poses[-1][1:]:
            poses.append([t, *xy])
        goal, head, directions, wait, blocked, timer = p[5:]
        state = [goal, head, directions, wait, blocked, timer > 0]
        if not plans or state != plans[-1][1:]:
            plans.append([t, *state])
    return dict(p=poses, q=plans)


def group(samples, start, plane):
    rows, crossing, positions, units = [], collections.defaultdict(list), [], {}
    paused = collections.Counter()
    for key, log in samples.items():
        stats, cross, events, dist, idle = measure(log, start, plane)
        rows.append(dict(id=key, **stats))
        for d, val in cross.items():
            crossing[d].append(val)
        positions.append(dist)
        paused.update(idle)
        units[key] = dict(**pack(log), stats=stats, events=events)
    clear = sorted(r["cleared"] for r in rows if r["cleared"] is not None)
    spread = []
    for d, hits in sorted(crossing.items()):
        by_row = collections.defaultdict(list)
        for t, y, target, row in hits:
            by_row[row].append((t, y, target))
        for row, batch in sorted(by_row.items()):
            times, actual, assigned = zip(*batch)
            spread.append(dict(distance=d, row=row, count=len(batch), width=len(set(actual)),
                aligned=sum(u == v for u,v in zip(actual, assigned)),
                error=sum(abs(u-v) for u,v in zip(actual,assigned)), first=min(times), last=max(times)))
    summary = dict(vehicles=len(rows), crossed=len(clear), last=clear[-1] if len(clear)==len(rows) else None,
                   peak_stretch=max(max(q)-min(q) for q in zip(*positions)),
                   peak_paused_after_start=max(paused.values(), default=0),
                   longest_gap=max((v-u for u,v in zip(clear,clear[1:])),default=0))
    for d, events in crossing.items():
        aligned = sum(actual == target for _, actual, target, _ in events)
        summary[f"aligned_at_{d}"] = [aligned, len(events)]
    for k in ("first_wait","stopped_ticks","stops","brakes","heading_degrees","cells","finish"):
        summary[k] = round(statistics.mean(r[k] for r in rows), 2)
    for k in ("deck_wait","reversals","zigzags","exact","within_two"):
        summary[k] = sum(r[k] for r in rows)
    return dict(summary=summary, spread=spread, units=units), rows


def write_csv(path, rows, fields=None):
    with path.open("w", newline="", encoding="utf-8") as writer:
        csv_out = csv.DictWriter(writer, fields or rows[0])
        csv_out.writeheader()
        csv_out.writerows(rows)


def compare(before, after, out, order, plane):
    runs = []
    report = []
    for name, f in zip(("Baseline", "Candidate"), (before, after)):
        info, tracks, checks = load(f)
        if not 1 <= order <= info["ticks"]:
            raise ValueError("The order must fall within the recording")
        if not tracks or any(len(p) != info["ticks"]+1 for p in tracks.values()):
            raise ValueError("Use a complete movement recording with a fixed set of human vehicles")
        initial = {k:v[0][:5] for k,v in tracks.items()}
        if runs and (header != info or initial != reference):
            raise ValueError("Map, starting vehicles, rules, seed, inputs or duration differ")
        reference, header = initial, info
        run, rows = group(tracks, order, plane)
        report.extend(dict(build=name, **r) for r in rows)
        runs.append(dict(name=name, checks=checks, **run))
        print(name, run["summary"])
        del tracks
    payload = dict(map=header["map"], terrain=header["terrain"], ticks=header["ticks"],
                   plane=plane, start=order, runs=runs)
    data = json.dumps(payload, separators=(",", ":"), allow_nan=False).replace("<", "\\u003c")
    html = Path(__file__).with_name("viewer.html").read_text(encoding="utf-8")
    if out.suffix.lower() != ".html":
        raise ValueError("Choose an HTML output file")
    out.write_text(html.replace("/* RECORDING */", data), encoding="utf-8")
    write_csv(out.with_suffix(".units.csv"), report)
    # Even a completely blocked move must replace a previous export at this path.
    spread = [dict(build=r["name"], **w) for r in runs for w in r["spread"]]
    write_csv(out.with_suffix(".rows.csv"), spread,
              ("build", "distance", "row", "count", "width", "aligned", "error", "first", "last"))


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("before", type=Path)
    parser.add_argument("after", type=Path)
    parser.add_argument("out", type=Path)
    parser.add_argument("--order", type=int, required=True, help="Tick of the group order")
    parser.add_argument("--exit", type=axis, required=True, help="Last constrained cell, e.g. +y=89")
    args = parser.parse_args()
    compare(args.before, args.after, args.out, args.order, args.exit)
