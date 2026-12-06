"""Bounded opponent-profile / AutoPlay timing probe. Not a Dev120 acceptance run.

Reuses the native match runner, frozen manifest and existing U13/U19 meters.
All diagnostics are outside the brain. No new policy or in-game rule override.
"""
from __future__ import annotations

import argparse
from collections import Counter
import json
import os
from pathlib import Path
import re
import subprocess
import time

from tools import autoplay_benchmark as bench

SEEDS = (20866, 20988, 20150, 20487)
PHASES = ("observation", "strategy", "production", "specialists",
          "tactical", "fronts", "final_review")
MEMOS = ("native_fire", "can_hurt", "fire_estimate", "weapon_ranges",
         "weapon_match", "can_build", "producer", "cost", "operational", "naval_site")
BUCKETS = (100, 250, 500, 1000, 2000, 4000, 8000, 16000, 32000, 64000)
RULE = re.compile(r"^autoplay-match: profile_rules rules_hash=([0-9a-f]{16}) vera_enabled=(true|false) game_speed=(\d+)$", re.M)
HOUSE = re.compile(r"^autoplay-match: ai_profile house=(.+?) human=(true|false) profile=(Original|Vera) difficulty=(\w+) tech=(-?\d+) team_delay=(-?\d+) team_cap=(-?\d+) extra_factory_credits=(None|Some\(-?\d+\)) war_factory_counts=(None|Some\(-?\d+\))$", re.M)
PROFILE = re.compile(r"auto play: stable_u13_profile tick=(\d+) samples=(\d+) own=(\d+) known=(\d+) mean_us=(\d+) peak_us=(\d+) orders=(\d+) intents=(\d+) phase_mean_us ([^\r\n]+)")
LATENCY = re.compile(r"auto play: stable_u19_latency tick=(\d+) samples=(\d+) p95_upper_us=(\d+|over64000) buckets=(\[[^\r\n]+\])")
CACHE = re.compile(r"auto play: stable_u13_cache tick=(\d+) hit/miss/capacity_bypass ([^\r\n]+)")
SHOT = re.compile(r"auto play: p1_shot_projection tick=(\d+) samples=(\d+) enabled=(true|false) full_queries=(\d+) target_queries=(\d+) projection_passes=(\d+) projected_rows=(\d+) index_builds=(\d+) indexed_rows=(\d+)")
PERIMETER = re.compile(r"auto play: p1_perimeter_projection tick=(\d+) samples=(\d+) enabled=(true|false) queries=(\d+) hits=(\d+) scans=(\d+) bypasses=(\d+) offsets=(\d+) emitted_rows=(\d+) stores=(\d+) stored_rows=(\d+)")
PERIMETER_FIELDS = ("queries", "hits", "scans", "bypasses", "offsets",
                    "emitted_rows", "stores", "stored_rows")
SPATIAL_FIELDS = ("queries", "column_queries", "range_seeks", "bucket_entries",
                  "selected_buckets", "candidate_rows")
SPATIAL = re.compile(r"auto play: p1_spatial_range tick=(\d+) samples=(\d+) enabled=(true|false) "
                     + " ".join(rf"{field}=(\d+)" for field in SPATIAL_FIELDS) + r"\r?$", re.M)
ROUTE_FIELDS = ("searches", "queries", "evaluations", "hits", "allocations", "allocated_cells")
ROUTE = re.compile(r"auto play: p1_route_memo tick=(\d+) samples=(\d+) enabled=(true|false) "
                   + " ".join(rf"{field}=(\d+)" for field in ROUTE_FIELDS) + r"\r?$", re.M)
SHOT_FIELDS = ("full_queries", "target_queries", "projection_passes",
               "projected_rows", "index_builds", "indexed_rows")
REVISION = re.compile(r"auto play: ap020_revision tick=\d+ revision=AP-020 parent=AP-019 batch=(\S+) uca=(\S+) sbe=(\S+) barracks_first=(\S+)")
SUPPLY_MODE = re.compile(r"auto play: ap020_supply_credit_mode tick=(\d+) enabled=(true|false) evaluations=(\d+)\r?$", re.M)
RESUME_FIELDS = ("queries", "empty", "dense", "sparse", "fallback", "checks",
                 "candidates", "proposed", "continuity_wait", "continuity_replan", "breach_wait")
RESUME_MARKER = "auto play: ap020_resume_audit "
RESUME = re.compile(RESUME_MARKER + r"tick=(\d+) index=(on|off|unset) continuity=(on|off|unset) "
                    + " ".join(rf"{field}=(\d+)" for field in RESUME_FIELDS) + r"\r?$", re.M)
DETERMINISM_MARKER = "autoplay-match: determinism_receipt "
DETERMINISM = re.compile(r"^" + DETERMINISM_MARKER +
                         r"frame=(\d+) commands=(\d+) command_hash=([0-9a-f]{16}) state_hash=([0-9a-f]{16})\r?$", re.M)
KNOWN_RANGE_FIELDS = ("queries","indexed","scanned","dense_fallback","builds",
                      "built_rows","candidate_checks","matches")
KNOWN_RANGE_MARKER = "auto play: ap020_known_enemy_range "
KNOWN_RANGE = re.compile(KNOWN_RANGE_MARKER + r"tick=(\d+) enabled=(true|false) "
                         + " ".join(rf"{field}=(\d+)" for field in KNOWN_RANGE_FIELDS) + r"\r?$", re.M)
TASK_INDEX_FIELDS = ("pending_queries","reserved_queries","indexed","scanned",
                     "scan_rows","index_reads","actor_reads","pending_sum","reserved_true",
                     "adds","removes","cap_drops","cap_rearms")
TASK_INDEX_MARKER = "auto play: ap020_task_target_index "
TASK_INDEX = re.compile(TASK_INDEX_MARKER + r"tick=(\d+) enabled=(true|false) "
    + " ".join(rf"{field}=(\d+)" for field in TASK_INDEX_FIELDS)
    + r" live_jobs=(\d+) live_keys=(\d+) projection=(true|false)\r?$", re.M)
SQUAD_FIELDS = ("regroups","defend_lists","harass_lists","partial_lists","full_lists",
                "candidate_rows","rank_evals","prefix_sorted","tail_sorted","tail_fallbacks","member_rows")
SQUAD_MARKER = "auto play: ap020_squad_selection "
SQUAD_SELECTION = re.compile(SQUAD_MARKER + r"tick=(\d+) enabled=(true|false) "
    + " ".join(rf"{field}=(\d+)" for field in SQUAD_FIELDS)
    + r" membership_digest=([0-9a-f]{16})\r?$", re.M)
FRONT_DISTANCE_FIELDS = ("plans","pool_rows","option_rows","queries","tree_queries",
    "scan_queries","builds","build_rows","build_row_visits","nodes","bounds",
    "distance_checks","full_scan_checks","assignments","fronts")
FRONT_DISTANCE_MARKER = "auto play: ap020_front_distance "
FRONT_DISTANCE = re.compile(FRONT_DISTANCE_MARKER + r"tick=(\d+) enabled=(true|false) "
    + " ".join(rf"{field}=(\d+)" for field in FRONT_DISTANCE_FIELDS)
    + r" plan_digest=([0-9a-f]{16})\r?$", re.M)
FATAL = re.compile(r"(?im)^\[ERROR\]|panicked at|stack overflow|assertion failed")
PINNED = dict(AUTOPLAY_UCA="1", AUTOPLAY_SBE="1", AUTOPLAY_HONEST="1",
              AUTOPLAY_BARRACKS_FIRST="0", AUTOPLAY_INTELLIGENCE_SHADOW="0")


def percentile95(hist):
    total = sum(hist)
    if not total:
        return None
    rank = (total * 95 + 99) // 100
    count = 0
    for index, value in enumerate(hist):
        count += value
        if count >= rank:
            return BUCKETS[index] if index < len(BUCKETS) else "over64000"
    raise AssertionError("invalid histogram")


def unique_rows(pattern, text):
    rows = {}
    for row in pattern.findall(text):
        tick = int(row[0])
        if tick in rows:
            raise ValueError(f"duplicate telemetry at tick {tick}")
        rows[tick] = row[1:]
    return rows


def parse_fields(text, names, width):
    result = {}
    for token in text.split():
        key, sep, val = token.partition("=")
        if not sep or key not in names or key in result:
            raise ValueError("unexpected or duplicate telemetry field: " + token)
        nums = val.split("/")
        if len(nums) != width or any(not n.isdecimal() for n in nums):
            raise ValueError("invalid telemetry value: " + token)
        result[key] = tuple(map(int, nums))
    if set(result) != set(names):
        raise ValueError("missing telemetry fields")
    return result


def timing(text):
    perf = unique_rows(PROFILE, text)
    latency = unique_rows(LATENCY, text)
    cache = unique_rows(CACHE, text)
    if not perf or set(perf) != set(latency) or set(perf) != set(cache):
        raise ValueError("missing or mismatched U13/U19 windows")
    samples = 0
    total = 0
    peak = 0
    hist = [0] * 11
    phase = dict.fromkeys(PHASES, 0)
    memos = {key: [0, 0, 0] for key in MEMOS}
    windows = []
    prior_tick = None
    for tick in sorted(perf):
        n, own, known, mean, high, orders, intents = map(int, perf[tick][:7])
        # The native meter emits only complete 600-think windows.
        if n != 600 or (prior_tick is not None and tick - prior_tick < n):
            raise ValueError("overlapping or incomplete timing window")
        prior_tick = tick
        fields = parse_fields(perf[tick][7], PHASES, 1)
        ln, reported_p95, raw_hist = latency[tick]
        bins = json.loads(raw_hist)
        if (int(ln) != n or not isinstance(bins, list) or len(bins) != 11
                or any(type(x) is not int or x < 0 for x in bins) or sum(bins) != n
                or str(percentile95(bins)) != reported_p95 or high < mean):
            raise ValueError("invalid U19 latency histogram")
        counts = parse_fields(cache[tick][0], MEMOS, 3)
        if any(v[2] > v[1] for v in counts.values()):
            raise ValueError("memo bypass exceeds misses")
        samples += n
        total += n * mean
        peak = max(peak, high)
        hist = [a + b for a, b in zip(hist, bins)]
        for key, (value,) in fields.items():
            phase[key] += n * value
        for key, values in counts.items():
            memos[key] = [a + b for a, b in zip(memos[key], values)]
        windows.append(dict(tick=tick, samples=n, own=own, known=known,
                            mean_us=mean, peak_us=high, orders=orders, intents=intents,
                            phase_mean_us={k: v[0] for k, v in fields.items()}))
    return dict(samples=samples, first_tick=windows[0]["tick"], last_tick=windows[-1]["tick"],
                # Native per-window means are truncated to integer microseconds.
                mean_us_approx=total / samples, peak_us=peak,
                p95_upper_us=percentile95(hist), latency_buckets=hist,
                phase_mean_us_approx={k: v / samples for k, v in phase.items()},
                memo={k: dict(hits=v[0], misses=v[1], capacity_bypass=v[2],
                             hit_rate=v[0] / (v[0] + v[1]) if v[0] + v[1] else None)
                      for k, v in memos.items()}, windows=windows)


def shot_timing(text, report, requested):
    windows = unique_rows(SHOT, text)
    if not windows and requested is None and "p1_shot_projection" not in text:
        return None  # Older P0 binaries are still readable when no mode is requested.
    expected = {w["tick"]: w["samples"] for w in report["windows"]}
    if set(windows) != set(expected):
        raise ValueError("missing or mismatched shot projection windows")
    totals = dict.fromkeys(SHOT_FIELDS, 0)
    modes = set()
    for tick, row in sorted(windows.items()):
        n, enabled = int(row[0]), row[1] == "true"
        modes.add(enabled)
        values = dict(zip(SHOT_FIELDS, map(int, row[2:])))
        full, target, passes, projected, builds, indexed = (
            values[key] for key in SHOT_FIELDS)
        queries = full + target
        if n != expected[tick] or passes > queries or (queries > 0 and passes == 0):
            raise ValueError("invalid shot projection sample/query counts")
        if enabled:
            if passes > n or builds > min(passes, target) or indexed > projected:
                raise ValueError("shot cache violated per-borrow work bound")
        elif passes != queries or builds or indexed:
            raise ValueError("disabled shot cache unexpectedly reused a projection/index")
        for key, value in values.items():
            totals[key] += value
    if len(modes) != 1 or (requested is not None and modes != {requested == "on"}):
        raise ValueError("actual shot cache mode differs from the request")
    return dict(enabled=next(iter(modes)), samples=report["samples"], **totals)


def perimeter_timing(text, report, requested):
    windows = unique_rows(PERIMETER, text)
    marker_count = text.count("auto play: p1_perimeter_projection ")
    if not windows and requested is None and not marker_count:
        return None
    expected = {w["tick"]: w["samples"] for w in report["windows"]}
    if set(windows) != set(expected) or marker_count != len(windows):
        raise ValueError("missing or malformed perimeter projection windows")
    totals = dict.fromkeys(PERIMETER_FIELDS, 0)
    modes = set()
    for tick, row in sorted(windows.items()):
        n, enabled = int(row[0]), row[1] == "true"
        modes.add(enabled)
        values = dict(zip(PERIMETER_FIELDS, map(int, row[2:])))
        q, hits, scans, bypass, offsets, emitted, stores, stored = (
            values[k] for k in PERIMETER_FIELDS)
        if (n != expected[tick] or q != hits + scans or emitted > offsets
                or stored > emitted or stores > scans or (not stores and stored)):
            raise ValueError("invalid perimeter query/row counts")
        if enabled:
            if (stores + bypass != scans or stores > n * 512
                    or stored > n * 16384 or (hits and not stores)):
                raise ValueError("perimeter cache violated bounded store/scan protocol")
        elif hits or bypass or stores or stored or q != scans:
            raise ValueError("disabled perimeter cache unexpectedly reused rows")
        for key, value in values.items():
            totals[key] += value
    if len(modes) != 1 or (requested is not None and modes != {requested == "on"}):
        raise ValueError("actual perimeter cache mode differs from request")
    return dict(enabled=next(iter(modes)), samples=report["samples"], **totals)


def spatial_timing(text, report, requested):
    """Indexed-query work, not internal B-tree node visits or elapsed time."""
    windows = unique_rows(SPATIAL, text)
    markers = text.count("auto play: p1_spatial_range ")
    if not windows and requested is None and not markers:
        return None
    expected = {w["tick"]: w["samples"] for w in report["windows"]}
    if set(windows) != set(expected) or markers != len(windows):
        raise ValueError("missing or malformed spatial range windows")
    totals = dict.fromkeys(SPATIAL_FIELDS, 0)
    modes = set()
    for tick, row in sorted(windows.items()):
        n, enabled = int(row[0]), row[1] == "true"
        modes.add(enabled)
        values = dict(zip(SPATIAL_FIELDS, map(int, row[2:])))
        q, columns, seeks, entries, selected, candidates = (
            values[key] for key in SPATIAL_FIELDS)
        if (n != expected[tick] or columns > q
                or not q <= seeks <= q + 31 * columns
                or selected > entries or candidates < selected
                or (not q and any(values.values()))
                or (not enabled and columns)):
            raise ValueError("invalid spatial range work counts")
        for key, value in values.items():
            totals[key] += value
    if len(modes) != 1 or (requested is not None and modes != {requested == "on"}):
        raise ValueError("actual spatial range mode differs from request")
    return dict(enabled=next(iter(modes)), samples=report["samples"], **totals)


def route_timing(text, report, requested):
    windows = unique_rows(ROUTE, text)
    markers = text.count("auto play: p1_route_memo ")
    if not windows and requested is None and not markers:
        return None
    expected = {w["tick"]: w["samples"] for w in report["windows"]}
    if set(windows) != set(expected) or markers != len(windows):
        raise ValueError("missing or malformed route memo windows")
    totals = dict.fromkeys(ROUTE_FIELDS, 0)
    modes = set()
    for tick, row in sorted(windows.items()):
        n, enabled = int(row[0]), row[1] == "true"
        modes.add(enabled)
        values = dict(zip(ROUTE_FIELDS, map(int, row[2:])))
        searches, queries, evaluations, hits, allocations, cells = (
            values[k] for k in ROUTE_FIELDS)
        if (n != expected[tick] or queries != evaluations + hits
                or allocations > searches or allocations > evaluations
                or not allocations <= cells <= allocations * 65536
                or (not searches and any(values.values()))
                or (enabled and (evaluations > cells or bool(queries) != bool(allocations)))
                or (not enabled and (hits or allocations or cells))):
            raise ValueError("invalid route memo work counts")
        for key, value in values.items():
            totals[key] += value
    if len(modes) != 1 or (requested is not None and modes != {requested == "on"}):
        raise ValueError("actual route memo mode differs from request")
    return dict(enabled=next(iter(modes)), samples=report["samples"], **totals)


def supply_mode_receipt(text, requested, endpoint):
    """Verify actual mode and observed cumulative scorer evaluations."""
    marker = "auto play: ap020_supply_credit_mode "
    if requested is None:
        if marker in text:
            raise ValueError("unexpected explicit supply-credit mode")
        return None
    rows = unique_rows(SUPPLY_MODE, text)
    if not rows or len(rows) != text.count(marker):
        raise ValueError("missing or malformed supply-credit mode receipt")
    if requested not in ("on", "off"):
        raise ValueError("invalid supply-credit mode")
    expected = "true" if requested == "on" else "false"
    previous = 0
    for tick, (enabled, count) in sorted(rows.items()):
        count = int(count)
        if (tick % 600 or endpoint is None or tick > endpoint
                or enabled != expected or count < previous
                or (requested == "off" and count != 0)):
            raise ValueError("invalid supply-credit mode or evaluation counter")
        previous = count
    return dict(enabled=requested == "on", last_tick=max(rows),
                evaluations_observed=previous, samples=len(rows))


def front_distance_receipt(text,requested,endpoint):
    """Validate the spatial scoring path and cumulative planning receipt."""
    if requested is None:
        if FRONT_DISTANCE_MARKER in text:
            raise ValueError("unexpected front distance audit")
        return None
    if requested not in ("on","off"):
        raise ValueError("invalid requested front distance mode")
    rows=unique_rows(FRONT_DISTANCE,text)
    if not rows or len(rows)!=text.count(FRONT_DISTANCE_MARKER):
        raise ValueError("missing or malformed front distance audit")
    previous=dict.fromkeys(FRONT_DISTANCE_FIELDS,0)
    digest="cbf29ce484222325"
    checkpoints=[]
    for tick,(enabled,*values) in sorted(rows.items()):
        counters=dict(zip(FRONT_DISTANCE_FIELDS,map(int,values[:-1])))
        current=values[-1]
        if (tick%600 or endpoint is None or tick>endpoint
                or enabled!=("true" if requested=="on" else "false")
                or any(counters[k]<previous[k] for k in FRONT_DISTANCE_FIELDS)):
            raise ValueError("invalid front distance mode, window or cumulative counter")
        c=counters
        if (c["queries"]!=c["tree_queries"]+c["scan_queries"]
                or c["queries"]>c["option_rows"]
                or c["builds"]>c["plans"]
                or not 128*c["builds"]<=c["build_rows"]<=65536*c["builds"]
                or c["build_rows"]>c["pool_rows"]
                or not c["build_rows"]<=c["build_row_visits"]<=13*c["build_rows"]
                or not c["builds"]<=c["nodes"]<=8191*c["builds"]
                or c["bounds"]<c["tree_queries"]
                or c["tree_queries"]<32*c["builds"]
                or (c["tree_queries"]>0 and c["builds"]==0)
                or not c["queries"]<=c["distance_checks"]<=c["full_scan_checks"]
                or (c["plans"]==previous["plans"] and (current!=digest or c!=previous))
                or (requested=="off" and (any(c[k] for k in (
                    "tree_queries","builds","build_rows","build_row_visits","nodes","bounds"))
                    or c["distance_checks"]!=c["full_scan_checks"]))):
            raise ValueError("inconsistent front distance audit")
        previous=c
        digest=current
        checkpoints.append([tick,digest])
    return dict(enabled=requested=="on",last_tick=max(rows),samples=len(rows),
                plan_digest=digest,digest_checkpoints=checkpoints,**previous)


def squad_selection_receipt(text,requested,endpoint):
    """Validate actual regroup work and cumulative membership receipts."""
    if requested is None:
        if SQUAD_MARKER in text:
            raise ValueError("unexpected squad selection audit")
        return None
    if requested not in ("on","off"):
        raise ValueError("invalid requested squad selection mode")
    rows=unique_rows(SQUAD_SELECTION,text)
    if not rows or len(rows)!=text.count(SQUAD_MARKER):
        raise ValueError("missing or malformed squad selection audit")
    previous=dict.fromkeys(SQUAD_FIELDS,0)
    digest="cbf29ce484222325"
    checkpoints=[]
    for tick,(enabled,*values) in sorted(rows.items()):
        counters=dict(zip(SQUAD_FIELDS,map(int,values[:-1])))
        current=values[-1]
        if (tick%600 or endpoint is None or tick>endpoint
                or enabled!=("true" if requested=="on" else "false")
                or any(counters[k]<previous[k] for k in SQUAD_FIELDS)):
            raise ValueError("invalid squad selection mode, window or cumulative counter")
        if (counters["defend_lists"]+counters["harass_lists"]!=counters["partial_lists"]+counters["full_lists"]
                or max(counters["defend_lists"],counters["harass_lists"])>counters["regroups"]
                or counters["tail_fallbacks"]>counters["partial_lists"]
                or counters["prefix_sorted"]+counters["tail_sorted"]>counters["candidate_rows"]
                or (counters["regroups"]==previous["regroups"]
                    and (current!=digest or counters!=previous))
                or (requested=="off" and (counters["partial_lists"] or counters["tail_sorted"]
                    or counters["tail_fallbacks"] or counters["prefix_sorted"]!=counters["candidate_rows"]))):
            raise ValueError("inconsistent squad selection audit")
        previous=counters
        digest=current
        checkpoints.append([tick,digest])
    return dict(enabled=requested=="on",last_tick=max(rows),samples=len(rows),
                membership_digest=digest,digest_checkpoints=checkpoints,
                sorted_rows=previous["prefix_sorted"]+previous["tail_sorted"],**previous)


def task_index_receipt(text, requested, endpoint):
    """Validate actual mode, cumulative query counts and the bounded projection."""
    if requested is None:
        if TASK_INDEX_MARKER in text:
            raise ValueError("unexpected task target index audit")
        return None
    if requested not in ("on","off"):
        raise ValueError("invalid requested task target index mode")
    rows=unique_rows(TASK_INDEX,text)
    if not rows or len(rows)!=text.count(TASK_INDEX_MARKER):
        raise ValueError("missing or malformed task target index audit")
    previous=dict.fromkeys(TASK_INDEX_FIELDS,0)
    for tick,(enabled,*values) in sorted(rows.items()):
        counters=dict(zip(TASK_INDEX_FIELDS,map(int,values[:-3])))
        live_jobs,live_keys=map(int,values[-3:-1])
        projection=values[-1]=="true"
        if (tick%600 or endpoint is None or tick>endpoint
                or enabled!=("true" if requested=="on" else "false")
                or any(counters[k]<previous[k] for k in TASK_INDEX_FIELDS)):
            raise ValueError("invalid task index mode, window or cumulative counter")
        if (counters["pending_queries"]+counters["reserved_queries"]!=counters["indexed"]+counters["scanned"]
                or counters["index_reads"]!=counters["indexed"]
                or counters["actor_reads"]>min(counters["indexed"],counters["reserved_queries"])
                or counters["reserved_true"]>counters["reserved_queries"]
                or not 0<=counters["cap_drops"]-counters["cap_rearms"]<=1
                or live_keys>live_jobs
                or (projection and live_jobs>65536)
                or (not projection and live_keys)
                or projection!=(requested=="on" and counters["cap_drops"]==counters["cap_rearms"])
                or (requested=="off" and any(counters[k] for k in
                    ("indexed","index_reads","actor_reads","adds","removes","cap_drops","cap_rearms")))):
            raise ValueError("inconsistent task target index audit")
        previous=counters
    return dict(enabled=requested=="on",last_tick=max(rows),samples=len(rows),
                live_jobs=live_jobs,live_keys=live_keys,projection=projection,**previous)


def known_range_receipt(text, requested, endpoint):
    """Explicit native setting and cumulative work counts, not timing."""
    if requested is None:
        if KNOWN_RANGE_MARKER in text:
            raise ValueError("unexpected known enemy range audit")
        return None
    if requested not in ("on","off"):
        raise ValueError("invalid requested known range mode")
    rows = unique_rows(KNOWN_RANGE,text)
    if not rows or len(rows)!=text.count(KNOWN_RANGE_MARKER):
        raise ValueError("missing or malformed known enemy range audit")
    previous = dict.fromkeys(KNOWN_RANGE_FIELDS,0)
    for tick,(enabled,*values) in sorted(rows.items()):
        counters=dict(zip(KNOWN_RANGE_FIELDS,map(int,values)))
        if (tick%600 or endpoint is None or tick>endpoint
                or enabled!=("true" if requested=="on" else "false")
                or any(counters[k]<previous[k] for k in KNOWN_RANGE_FIELDS)):
            raise ValueError("invalid known range mode, window or cumulative counter")
        if (counters["queries"]!=counters["indexed"]+counters["scanned"]
                or counters["dense_fallback"]>counters["scanned"]
                or counters["builds"]>counters["indexed"]+counters["dense_fallback"]
                or not 128*counters["builds"]<=counters["built_rows"]<=65536*counters["builds"]
                or counters["matches"]>counters["candidate_checks"]
                or (requested=="off" and any(counters[k] for k in
                    ("indexed","dense_fallback","builds","built_rows")))):
            raise ValueError("inconsistent known enemy range audit")
        previous=counters
    return dict(enabled=requested=="on",last_tick=max(rows),samples=len(rows),**previous)


def resume_receipt(text, index, continuity, endpoint):
    """Require real runtime modes and a coherent cumulative audit."""
    if index is None and continuity is None:
        if RESUME_MARKER in text:
            raise ValueError("unexpected resume audit")
        return None
    if index not in (None, "on", "off") or continuity not in (None, "on", "off"):
        raise ValueError("invalid requested recovery mode")
    rows = unique_rows(RESUME, text)
    if not rows or len(rows) != text.count(RESUME_MARKER):
        raise ValueError("missing or malformed resume audit")
    previous = dict.fromkeys(RESUME_FIELDS, 0)
    for tick, (i, c, *values) in sorted(rows.items()):
        counters = dict(zip(RESUME_FIELDS, map(int, values)))
        if (tick % 600 or endpoint is None or tick > endpoint
                or i != (index or "unset") or c != (continuity or "unset")
                or any(counters[k] < previous[k] for k in RESUME_FIELDS)):
            raise ValueError("invalid resume mode, window or cumulative counter")
        if (counters["queries"] != sum(counters[k] for k in ("empty","dense","sparse","fallback"))
                or counters["candidates"] > counters["checks"]
                or counters["proposed"] > min(counters["candidates"], 2*counters["queries"])
                or counters["continuity_wait"] + counters["continuity_replan"] > counters["candidates"]
                or (i != "on" and counters["sparse"] + counters["fallback"])
                or (c != "on" and any(counters[k] for k in ("continuity_wait","continuity_replan","breach_wait")))):
            raise ValueError("inconsistent resume audit")
        previous = counters
    return dict(index=index, continuity=continuity, last_tick=max(rows),
                samples=len(rows), **previous)


def determinism_receipt(text, enabled, endpoint):
    """All expected checkpoints, including frame zero and actual endpoint."""
    if not enabled:
        if DETERMINISM_MARKER in text:
            raise ValueError("unexpected determinism receipt outside equivalence mode")
        return None
    if type(endpoint) is not int or endpoint <= 0:
        raise ValueError("invalid equivalence endpoint")
    rows = unique_rows(DETERMINISM, text)
    expected = set(range(0, endpoint+1, 600)) | {endpoint}
    if set(rows) != expected or len(rows) != text.count(DETERMINISM_MARKER):
        raise ValueError("missing, malformed or extra determinism checkpoints")
    checkpoints = []
    previous = 0
    for frame, (count, command_hash, state_hash) in sorted(rows.items()):
        count = int(count)
        if count < previous or (frame == 0 and (count != 0 or command_hash != "cbf29ce484222325")):
            raise ValueError("invalid determinism command counter or initial digest")
        checkpoints.append(dict(frame=frame, commands=count, command_hash=command_hash, state_hash=state_hash))
        previous = count
    return checkpoints


def inspect(text, case, config, requested, batch, mode, code, capped, shot_cache=None,
            perimeter_cache=None, spatial_range=None, route_memo=None, supply_credit=None,
            resume_index=None, mission_continuity=None, known_enemy_range=None, task_target_index=None, squad_selection=None, front_distance=None):
    native = bench.classify(text, case, config, code, capped)
    errors = []
    if native["outcome"] not in ("won", "lost", "timeout") or not native["opening_matches"]:
        errors.append("native terminal/opening protocol not satisfied")
    if FATAL.search(text):
        errors.append("native log contains an error or panic")
    rules = RULE.findall(text)
    houses = [dict(zip(("house", "human", "profile", "difficulty", "tech",
                        "team_delay", "team_cap", "extra_factory_credits", "war_factory_counts"), row))
              for row in HOUSE.findall(text)]
    local = [h for h in houses if h["human"] == "true"]
    enemy = [h for h in houses if h["human"] == "false"]
    if (len(rules) != 1 or len(local) != 1 or len(enemy) != 1
            or len({h["house"] for h in houses}) != len(houses)
            or not all(h["tech"] == "10" for h in houses)
            or (local and local[0]["profile"] != "Original")
            or (enemy and (enemy[0]["profile"] != requested or enemy[0]["difficulty"] != "Hard"))):
        errors.append("actual native profile/roster/difficulty/TechLevel mismatch")
    if set(REVISION.findall(text)) != {(batch, "true", "true", "false")}:
        errors.append("unexpected or missing runtime revision/policy")
    report = None
    if mode == "profile":
        try:
            report = timing(text)
            report["shot_projection"] = shot_timing(text, report, shot_cache)
            report["perimeter_projection"] = perimeter_timing(text, report, perimeter_cache)
            report["spatial_range"] = spatial_timing(text, report, spatial_range)
            report["route_memo"] = route_timing(text, report, route_memo)
            if native["tick"] is not None and report["last_tick"] > native["tick"]:
                errors.append("timing window beyond native endpoint")
        except (ValueError, TypeError) as exc:
            errors.append(str(exc))
    elif (PROFILE.search(text) or LATENCY.search(text) or CACHE.search(text)
          or SHOT.search(text) or PERIMETER.search(text)
          or "auto play: p1_spatial_range " in text
          or "auto play: p1_route_memo " in text):
        errors.append("profiling unexpectedly enabled in throughput mode")
    supply = None
    try:
        supply = supply_mode_receipt(text, supply_credit, native["tick"])
    except ValueError as exc:
        errors.append(str(exc))
    resume = determinism = known_range = task_index = squad_rank = front_score = None
    try:
        front_score = front_distance_receipt(text,front_distance,native["tick"])
        squad_rank = squad_selection_receipt(text,squad_selection,native["tick"])
        task_index = task_index_receipt(text,task_target_index,native["tick"])
        known_range = known_range_receipt(text,known_enemy_range,native["tick"])
        resume = resume_receipt(text, resume_index, mission_continuity, native["tick"])
        determinism = determinism_receipt(text, mode == "equivalence", native["tick"])
    except ValueError as exc:
        errors.append(str(exc))
    samples = [list(map(int, row)) for row in bench.CENSUS.findall(text)]
    return dict(status="fail" if errors else "pass", errors=errors,
                resume_index=resume_index, mission_continuity=mission_continuity,
                known_enemy_range=known_enemy_range, known_range_receipt=known_range,
                task_target_index=task_target_index, task_index_receipt=task_index,
                squad_selection=squad_selection, squad_selection_receipt=squad_rank,
                front_distance=front_distance, front_distance_receipt=front_score,
                resume_receipt=resume, determinism_receipt=determinism,
                supply_credit=supply_credit, supply_receipt=supply,
                requested_profile=requested, batch=batch, mode=mode,
                rules_hash=rules[0][0] if len(rules) == 1 else None,
                vera_enabled=rules[0][1] if len(rules) == 1 else None,
                game_speed=int(rules[0][2]) if len(rules) == 1 else None,
                houses=houses, outcome=native["outcome"], tick=native["tick"],
                timing=report, census=samples, exit_code=code, wall_cap_hit=capped,
                native=native)


def source_receipt(root):
    receipt = bench.source_provenance(root)
    if receipt["source_head"] is None:
        raise ValueError(f"source Git identity unavailable: {root}")
    # The old tracked-diff receipt omits new R5f files.
    raw = subprocess.check_output(["git", "ls-files", "--others", "--exclude-standard", "-z"], cwd=root)
    paths = [os.fsdecode(p) for p in raw.split(b"\0") if p]
    receipt["untracked_sha256"] = {p: bench.sha(root / p) for p in sorted(paths)}
    return receipt


def run_one(binary, ra2, out, case, config, profile, batch, mode, cache_on, label, env,
            shot_cache=None, perimeter_cache=None, spatial_range=None, route_memo=None):
    tag = f"{label}-{case['seed']}-{profile.lower()}"
    log = out / "logs" / (tag + ".log")
    command = bench.command(binary, ra2, case, config) + ["--tech", "10", "--profile-receipt"]
    if profile == "Original":
        command += ["--original-ai", "1"]
    if mode == "equivalence":
        command += ["--determinism-receipt"]
    started = time.monotonic()
    code, capped, launch_error = None, False, None
    with log.open("xb") as handle:
        try:
            completed = subprocess.run(command, cwd=bench.ROOT, env=env,
                                       stdout=handle, stderr=subprocess.STDOUT,
                                       timeout=config["wall_seconds"])
            code = completed.returncode
        except subprocess.TimeoutExpired:
            capped = True
        except OSError as exc:
            launch_error = str(exc)
    seconds = time.monotonic() - started
    modes = {"1": "on", "0": "off"}
    supply = modes.get(env.get("AUTOPLAY_P1_SUPPLY_CREDIT"))
    resume_index = modes.get(env.get("AUTOPLAY_P1_RESUME_INDEX"))
    continuity = modes.get(env.get("AUTOPLAY_P1_MISSION_CONTINUITY"))
    known_range = modes.get(env.get("AUTOPLAY_P2_KNOWN_ENEMY_RANGE"))
    task_index = modes.get(env.get("AUTOPLAY_P2_TASK_TARGET_INDEX"))
    squad_rank = modes.get(env.get("AUTOPLAY_P2_SQUAD_SELECTION"))
    front_score = modes.get(env.get("AUTOPLAY_P2_FRONT_DISTANCE"))
    row = inspect(log.read_text(encoding="utf-8", errors="replace"),
                   case, config, profile, batch, mode, code, capped,
                   shot_cache, perimeter_cache, spatial_range, route_memo, supply, resume_index, continuity, known_range, task_index, squad_rank, front_score)
    if launch_error:
        row["status"] = "fail"
        row["errors"].append(launch_error)
    row.update(label=label, seed=case["seed"], case=case, command=command,
               cache_on=cache_on, shot_cache=shot_cache, perimeter_cache=perimeter_cache,
                spatial_range=spatial_range, route_memo=route_memo,
               policy_environment={k:v for k,v in env.items() if k.startswith("AUTOPLAY_")},
               seconds=round(seconds, 6),
               process_tick_per_second=(row["tick"] / seconds
                   if mode != "equivalence" and row["status"] == "pass" and seconds > 0 else None),
               log=log.relative_to(out).as_posix(), log_sha256=bench.sha(log))
    bench.atomic_json(out / "results" / (tag + ".json"), row)
    return row


def pair_results(rows):
    groups = {}
    for row in rows:
        groups.setdefault(row["seed"], []).append(row)
    pairs = []
    for seed, group in sorted(groups.items()):
        hashes = {r["rules_hash"] for r in group}
        speeds = {r["game_speed"] for r in group}
        valid = (all(r["status"] == "pass" for r in group) and None not in hashes
                 and len(hashes) == 1 and None not in speeds and len(speeds) == 1)
        # Compare common census ticks only. Do not invent data past early defeat.
        maps = [{r[0]: r for r in row["census"]} for row in group]
        common = sorted(set.intersection(*(set(m) for m in maps))) if maps else []
        pairs.append(dict(seed=seed, valid=valid, rules_hashes=sorted(str(h) for h in hashes),
                          game_speeds=sorted(str(speed) for speed in speeds),
                          common_samples=[dict(tick=tick, conditions={
                              f"{row['label']}-{row['requested_profile']}":
                                  dict(own=m[tick][4], enemy=m[tick][5], credits=m[tick][1])
                              for row, m in zip(group, maps)}) for tick in common]))
    return pairs


def shot_ab_results(rows):
    """Compare only identical seed/opponent/profile pairs, not Original vs Vera."""
    groups = {}
    for row in rows:
        groups.setdefault((row["seed"], row["requested_profile"]), []).append(row)
    pairs = []
    for (seed, profile), group in sorted(groups.items()):
        by_mode = {r["shot_cache"]: r for r in group}
        if len(group) != 2 or set(by_mode) != {"on", "off"}:
            pairs.append(dict(seed=seed, profile=profile, valid=False, reason="missing AB condition"))
            continue
        on, off = by_mode["on"], by_mode["off"]
        same_census = bool(on["census"]) and on["census"] == off["census"]
        same_terminal = (on["outcome"], on["tick"]) == (off["outcome"], off["tick"])
        valid = (on["status"] == off["status"] == "pass" and same_census and same_terminal
                 and on["rules_hash"] == off["rules_hash"]
                 and on["game_speed"] == off["game_speed"]
                 and on.get("spatial_range") == off.get("spatial_range")
                 and on.get("route_memo") == off.get("route_memo"))
        result = dict(seed=seed, profile=profile, valid=valid,
                      same_sampled_census=same_census, same_terminal=same_terminal,
                      process_tick_per_second={k: r["process_tick_per_second"]
                                               for k, r in by_mode.items()})
        if on["timing"] and off["timing"]:
            a, b = on["timing"], off["timing"]
            x, y = a.get("shot_projection"), b.get("shot_projection")
            aligned = [(w["tick"], w["samples"]) for w in a["windows"]] == [
                (w["tick"], w["samples"]) for w in b["windows"]]
            result["same_timing_windows"] = aligned
            if aligned and x and y:
                same_queries = all(x[k] == y[k] for k in ("full_queries", "target_queries"))
                result.update(same_query_counts=same_queries, shot_projection={"on": x, "off": y},
                              projected_rows_saved=y["projected_rows"] - x["projected_rows"],
                              projection_passes_saved=y["projection_passes"] - x["projection_passes"],
                              think_mean_us_approx={"on": a["mean_us_approx"], "off": b["mean_us_approx"]},
                              think_p95_upper_us={"on": a["p95_upper_us"], "off": b["p95_upper_us"]})
                result["valid"] = valid and same_queries
            else:
                result["valid"] = False
        pairs.append(result)
    return pairs


def perimeter_ab_results(rows):
    """Same binary, seed, opponent and other cache switches; one varying factor."""
    groups = {}
    for row in rows:
        groups.setdefault((row["seed"], row["requested_profile"]), []).append(row)
    pairs = []
    for (seed, profile), group in sorted(groups.items()):
        by_mode = {r["perimeter_cache"]: r for r in group}
        if len(group) != 2 or set(by_mode) != {"on", "off"}:
            pairs.append(dict(seed=seed, profile=profile, valid=False, reason="missing AB condition"))
            continue
        on, off = by_mode["on"], by_mode["off"]
        same_census = bool(on["census"]) and on["census"] == off["census"]
        same_terminal = (on["outcome"], on["tick"]) == (off["outcome"], off["tick"])
        same_context = (on["rules_hash"] == off["rules_hash"]
                        and on["game_speed"] == off["game_speed"]
                        and on["shot_cache"] == off["shot_cache"]
                        and on.get("spatial_range") == off.get("spatial_range")
                        and on.get("route_memo") == off.get("route_memo")
                        and on["cache_on"] == off["cache_on"]
                        and on["batch"] == off["batch"]
                        and on["mode"] == off["mode"])
        valid = on["status"] == off["status"] == "pass" and same_census and same_terminal and same_context
        result = dict(seed=seed, profile=profile, valid=valid,
                      same_sampled_census=same_census, same_terminal=same_terminal,
                      same_context=same_context, actual_mode_verified=False,
                      process_tick_per_second={k: r["process_tick_per_second"]
                                               for k, r in by_mode.items()})
        if on["mode"] == "profile":
            a, b = on["timing"], off["timing"]
            if not a or not b:
                result["valid"] = False
                pairs.append(result)
                continue
            x, y = a.get("perimeter_projection"), b.get("perimeter_projection")
            aligned = [(w["tick"], w["samples"]) for w in a["windows"]] == [
                (w["tick"], w["samples"]) for w in b["windows"]]
            result["same_timing_windows"] = aligned
            actual_modes = bool(x and y and x["enabled"] and not y["enabled"])
            result["actual_mode_verified"] = actual_modes
            if aligned and actual_modes:
                same_queries = x["queries"] == y["queries"]
                result.update(same_query_counts=same_queries,
                              exercised=x["queries"] > 0,
                              perimeter_projection={"on": x, "off": y},
                              scans_saved=y["scans"] - x["scans"],
                              offsets_saved=y["offsets"] - x["offsets"],
                              emitted_rows_saved=y["emitted_rows"] - x["emitted_rows"],
                              think_mean_us_approx={"on": a["mean_us_approx"], "off": b["mean_us_approx"]},
                              think_p95_upper_us={"on": a["p95_upper_us"], "off": b["p95_upper_us"]})
                result["valid"] = valid and same_queries
            else:
                result["valid"] = False
        elif on["mode"] == "throughput":
            # A timing-free run cannot prove the internal switch receipt.
            # Reuse a profile-verified binary before interpreting this pair.
            result["verification_scope"] = "sampled_behavior_and_process_throughput_only"
        else:
            result["valid"] = False
        pairs.append(result)
    return pairs


def spatial_ab_results(rows):
    """A/B keeps one binary, seed, opponent and all other cache modes fixed."""
    groups = {}
    for row in rows:
        groups.setdefault((row["seed"], row["requested_profile"]), []).append(row)
    pairs = []
    for (seed, profile), group in sorted(groups.items()):
        by_mode = {r["spatial_range"]: r for r in group}
        if len(group) != 2 or set(by_mode) != {"on", "off"}:
            pairs.append(dict(seed=seed, profile=profile, valid=False,
                              reason="missing AB condition"))
            continue
        on, off = by_mode["on"], by_mode["off"]
        same_census = bool(on["census"]) and on["census"] == off["census"]
        same_terminal = (on["outcome"], on["tick"]) == (off["outcome"], off["tick"])
        same_context = all(on[k] == off[k] for k in (
            "rules_hash", "game_speed", "shot_cache", "perimeter_cache",
            "cache_on", "batch", "mode")) and on.get("route_memo") == off.get("route_memo")
        valid = (on["status"] == off["status"] == "pass"
                 and same_census and same_terminal and same_context)
        result = dict(seed=seed, profile=profile, valid=valid,
                      same_sampled_census=same_census, same_terminal=same_terminal,
                      same_context=same_context, actual_mode_verified=False,
                      process_tick_per_second={k: r["process_tick_per_second"]
                                               for k, r in by_mode.items()})
        if on["mode"] == "profile":
            a, b = on["timing"], off["timing"]
            x, y = (a or {}).get("spatial_range"), (b or {}).get("spatial_range")
            aligned = bool(a and b and [(w["tick"], w["samples"]) for w in a["windows"]]
                           == [(w["tick"], w["samples"]) for w in b["windows"]])
            actual_modes = bool(x and y and x["enabled"] and not y["enabled"])
            result.update(same_timing_windows=aligned, actual_mode_verified=actual_modes)
            if aligned and actual_modes:
                same_work = all(x[k] == y[k] for k in (
                    "queries", "selected_buckets", "candidate_rows"))
                entries_saved = y["bucket_entries"] - x["bucket_entries"]
                result.update(same_query_candidate_counts=same_work,
                              exercised=x["column_queries"] > 0,
                              spatial_range={"on": x, "off": y},
                              bucket_entries_saved=entries_saved,
                              additional_range_seeks=x["range_seeks"] - y["range_seeks"],
                              think_mean_us_approx={"on": a["mean_us_approx"],
                                                    "off": b["mean_us_approx"]},
                              think_p95_upper_us={"on": a["p95_upper_us"],
                                                  "off": b["p95_upper_us"]})
                result["valid"] = valid and same_work and entries_saved >= 0
            else:
                result["valid"] = False
        elif on["mode"] == "throughput":
            result["verification_scope"] = "sampled_behavior_and_process_throughput_only"
        else:
            result["valid"] = False
        pairs.append(result)
    return pairs


def route_ab_results(rows):
    """A/B keeps one binary, seed, opponent and all other cache modes fixed."""
    groups = {}
    for row in rows:
        groups.setdefault((row["seed"], row["requested_profile"]), []).append(row)
    pairs = []
    for (seed, profile), group in sorted(groups.items()):
        by_mode = {r["route_memo"]: r for r in group}
        if len(group) != 2 or set(by_mode) != {"on", "off"}:
            pairs.append(dict(seed=seed, profile=profile, valid=False,
                              reason="missing AB condition"))
            continue
        on, off = by_mode["on"], by_mode["off"]
        same_census = bool(on["census"]) and on["census"] == off["census"]
        same_terminal = (on["outcome"], on["tick"]) == (off["outcome"], off["tick"])
        same_context = all(on[k] == off[k] for k in (
            "rules_hash", "game_speed", "shot_cache", "perimeter_cache",
            "cache_on", "batch", "mode")) and on.get("spatial_range") == off.get("spatial_range")
        valid = (on["status"] == off["status"] == "pass"
                 and same_census and same_terminal and same_context)
        result = dict(seed=seed, profile=profile, valid=valid,
                      same_sampled_census=same_census, same_terminal=same_terminal,
                      same_context=same_context, actual_mode_verified=False,
                      process_tick_per_second={k: r["process_tick_per_second"]
                                               for k, r in by_mode.items()})
        if on["mode"] == "profile":
            a, b = on["timing"], off["timing"]
            x, y = (a or {}).get("route_memo"), (b or {}).get("route_memo")
            aligned = bool(a and b and [(w["tick"], w["samples"]) for w in a["windows"]]
                           == [(w["tick"], w["samples"]) for w in b["windows"]])
            actual_modes = bool(x and y and x["enabled"] and not y["enabled"])
            result.update(same_timing_windows=aligned, actual_mode_verified=actual_modes)
            if aligned and actual_modes:
                same_work = all(x[k] == y[k] for k in (
                    "searches", "queries"))
                evaluations_saved = y["evaluations"] - x["evaluations"]
                result.update(same_search_query_counts=same_work,
                              exercised=x["hits"] > 0,
                              route_memo={"on": x, "off": y},
                              evaluations_saved=evaluations_saved,
                              memo_payload_bytes=x["allocated_cells"],
                              think_mean_us_approx={"on": a["mean_us_approx"],
                                                    "off": b["mean_us_approx"]},
                              think_p95_upper_us={"on": a["p95_upper_us"],
                                                  "off": b["p95_upper_us"]})
                result["valid"] = valid and same_work and evaluations_saved == x["hits"]
            else:
                result["valid"] = False
        elif on["mode"] == "throughput":
            result["verification_scope"] = "sampled_behavior_and_process_throughput_only"
        else:
            result["valid"] = False
        pairs.append(result)
    return pairs


def supply_ab_results(rows):
    """Same native context, deliberately NOT an equivalence requirement."""
    groups = {}
    for row in rows:
        groups.setdefault((row["seed"], row["requested_profile"]), []).append(row)
    pairs = []
    for (seed, profile), group in sorted(groups.items()):
        by_mode = {r.get("supply_credit"): r for r in group}
        if len(group) != 2 or set(by_mode) != {"on", "off"}:
            pairs.append(dict(seed=seed, profile=profile, valid=False,
                              reason="missing supply AB condition"))
            continue
        on, off = by_mode["on"], by_mode["off"]
        same_context = (on.get("rules_hash") is not None and on.get("game_speed") is not None
                        and all(on.get(k) == off.get(k) for k in (
                            "rules_hash", "game_speed", "cache_on", "batch", "mode",
                            "shot_cache", "perimeter_cache", "spatial_range", "route_memo",
                            "case", "command", "houses", "resume_index", "mission_continuity", "known_enemy_range", "task_target_index", "squad_selection", "front_distance")))
        a, b = on.get("supply_receipt"), off.get("supply_receipt")
        verified = bool(a and b and a["enabled"] is True and b["enabled"] is False
                        and b["evaluations_observed"] == 0)
        valid = on["status"] == off["status"] == "pass" and same_context and verified
        pairs.append(dict(seed=seed, profile=profile, valid=valid,
                          same_context=same_context, actual_mode_verified=verified,
                          evaluation_exercised_observed=bool(verified and a["evaluations_observed"] > 0),
                          observed_scoring_evaluations=a["evaluations_observed"] if verified else None,
                          outcomes={k: {"outcome": r["outcome"], "tick": r["tick"]} for k, r in by_mode.items()},
                          same_sampled_census=bool(on["census"]) and on["census"] == off["census"],
                          process_tick_per_second={k: r["process_tick_per_second"] for k,r in by_mode.items()},
                          verification_scope="policy_comparison_not_behavior_equivalence_or_cpu_speedup"))
    return pairs


def recovery_ab_results(rows, factor):
    """One-factor comparison; traversal and strategy have different contracts."""
    if factor not in ("resume_index", "mission_continuity"):
        raise ValueError("unknown recovery comparison")
    variable = {"resume_index": "AUTOPLAY_P1_RESUME_INDEX",
                "mission_continuity": "AUTOPLAY_P1_MISSION_CONTINUITY"}[factor]
    other = "mission_continuity" if factor == "resume_index" else "resume_index"
    field = "index" if factor == "resume_index" else "continuity"
    groups = {}
    for row in rows:
        groups.setdefault((row["seed"],row["requested_profile"]),[]).append(row)
    pairs = []
    for (seed,profile), group in sorted(groups.items()):
        modes = {r.get(factor):r for r in group}
        if len(group) != 2 or set(modes) != {"on","off"}:
            pairs.append(dict(seed=seed,profile=profile,valid=False,reason="missing recovery AB condition"))
            continue
        on,off = modes["on"],modes["off"]
        env_on,env_off = on.get("policy_environment"),off.get("policy_environment")
        env_ok = (isinstance(env_on,dict) and isinstance(env_off,dict)
                  and env_on.get(variable)=="1" and env_off.get(variable)=="0"
                  and {k:v for k,v in env_on.items() if k!=variable}
                  == {k:v for k,v in env_off.items() if k!=variable})
        same_context = (env_ok and on.get("rules_hash") is not None and on.get("game_speed") is not None
                        and all(on.get(k)==off.get(k) for k in (
                            "rules_hash","game_speed","cache_on","batch","mode","case","command","houses",
                            "shot_cache","perimeter_cache","spatial_range","route_memo","supply_credit",other)))
        a,b = on.get("resume_receipt"),off.get("resume_receipt")
        mode_ok = bool(a and b and a.get(field)=="on" and b.get(field)=="off"
                       and a.get("continuity" if field=="index" else "index")
                       == b.get("continuity" if field=="index" else "index"))
        # A performance sample is not proof of replay equality.
        same_census = bool(on["census"]) and on["census"]==off["census"]
        same_endpoint = (on["tick"],on["outcome"])==(off["tick"],off["outcome"])
        equivalence = on.get("mode")=="equivalence"
        command_match = state_match = first_command_difference = first_state_difference = None
        if equivalence:
            x,y = on.get("determinism_receipt"),off.get("determinism_receipt")
            def first_difference(fields):
                if not x or not y:
                    return None
                xm = {c["frame"]:tuple(c[k] for k in fields) for c in x}
                ym = {c["frame"]:tuple(c[k] for k in fields) for c in y}
                return next((t for t in sorted(xm.keys() | ym.keys()) if xm.get(t)!=ym.get(t)),None)
            first_command_difference = first_difference(("commands","command_hash"))
            first_state_difference = first_difference(("state_hash",))
            command_match = bool(x and y) and first_command_difference is None
            state_match = bool(x and y) and first_state_difference is None
        same_candidate_counts = (bool(a and b) and all(a.get(k)==b.get(k) for k in
                                 ("last_tick","samples","queries","empty","candidates","proposed")))
        valid = on["status"]==off["status"]=="pass" and same_context and mode_ok
        if factor=="resume_index":
            valid = valid and same_census and same_endpoint and same_candidate_counts
            if equivalence:
                valid = valid and command_match and state_match
        elif equivalence:
            valid = False
        exercised = (a["sparse"] > 0 if field=="index" else
                     a["continuity_wait"]+a["continuity_replan"]+a["breach_wait"]>0) if mode_ok else False
        pairs.append(dict(seed=seed,profile=profile,valid=bool(valid),
                          same_context=bool(same_context),actual_mode_verified=mode_ok,
                          path_exercised_observed=exercised,
                          same_sampled_census=same_census,same_endpoint=same_endpoint,
                          same_observed_candidate_counts=same_candidate_counts,
                          admitted_command_digest_equal=command_match,
                          sampled_native_state_hash_equal=state_match,
                          first_command_difference_frame=first_command_difference,
                          first_state_difference_frame=first_state_difference,
                          observed_counters={"on":a,"off":b},
                          outcomes={k:{"outcome":v["outcome"],"tick":v["tick"]} for k,v in modes.items()},
                          process_tick_per_second={k:v["process_tick_per_second"] for k,v in modes.items()},
                          verification_scope=("same_binary_command_digest_and_sampled_native_state"
                              if equivalence else "sampled_behavior_screen_not_replay_proof"
                              if factor=="resume_index" else "strategy_comparison_not_equivalence")))
    return pairs


def known_range_ab_results(rows):
    return query_index_ab_results(rows,"known_enemy_range")


def task_index_ab_results(rows):
    return query_index_ab_results(rows,"task_target_index")


def squad_selection_ab_results(rows):
    return query_index_ab_results(rows,"squad_selection")


def front_distance_ab_results(rows):
    return query_index_ab_results(rows,"front_distance")


def query_index_ab_results(rows,factor):
    """Same-binary P2 calculation comparisons, with distinct query contracts."""
    specs={
        "known_enemy_range":("AUTOPLAY_P2_KNOWN_ENEMY_RANGE","known_range_receipt",
            ("last_tick","samples","queries","matches"),"candidate_checks"),
        "task_target_index":("AUTOPLAY_P2_TASK_TARGET_INDEX","task_index_receipt",
            ("last_tick","samples","pending_queries","reserved_queries","pending_sum",
             "reserved_true","live_jobs"),"scan_rows"),
        "squad_selection":("AUTOPLAY_P2_SQUAD_SELECTION","squad_selection_receipt",
            ("last_tick","samples","regroups","defend_lists","harass_lists",
             "candidate_rows","member_rows","membership_digest","digest_checkpoints"),"sorted_rows"),
        "front_distance":("AUTOPLAY_P2_FRONT_DISTANCE","front_distance_receipt",
            ("last_tick","samples","plans","pool_rows","option_rows","queries","full_scan_checks",
             "assignments","fronts","plan_digest","digest_checkpoints"),"distance_checks"),
    }
    variable,receipt_key,invariants,work_key=specs[factor]
    others=tuple(key for key in specs if key!=factor)
    reduction_key={"known_enemy_range":"candidate_check_reduction",
                   "task_target_index":"scan_row_reduction",
                   "squad_selection":"sorted_row_reduction",
                   "front_distance":"distance_check_reduction"}[factor]
    exercised_key={"squad_selection":"partial_lists","front_distance":"tree_queries"}.get(factor,"indexed")
    groups={}
    for row in rows:
        groups.setdefault((row["seed"],row["requested_profile"]),[]).append(row)
    pairs=[]
    for (seed,profile),group in sorted(groups.items()):
        modes={row.get(factor):row for row in group}
        if len(group)!=2 or set(modes)!={"on","off"}:
            pairs.append(dict(seed=seed,profile=profile,valid=False,reason=f"missing {factor} AB condition"))
            continue
        on,off=modes["on"],modes["off"]
        eo,ef=on.get("policy_environment"),off.get("policy_environment")
        env_ok=(isinstance(eo,dict) and isinstance(ef,dict)
                and eo.get(variable)=="1" and ef.get(variable)=="0"
                and {k:v for k,v in eo.items() if k!=variable}
                == {k:v for k,v in ef.items() if k!=variable})
        context=bool(env_ok and on.get("rules_hash") is not None
            and on.get("game_speed") is not None and all(on.get(k)==off.get(k) for k in (
                "rules_hash","game_speed","cache_on","batch","mode","case","command","houses",
                "shot_cache","perimeter_cache","spatial_range","route_memo","supply_credit",
                "resume_index","mission_continuity",*others)))
        a,b=on.get(receipt_key),off.get(receipt_key)
        modes_ok=bool(a and b and a["enabled"] is True and b["enabled"] is False)
        counts_ok=bool(modes_ok and all(a[k]==b[k] for k in invariants)
                       and a[work_key]<=b[work_key])
        same_census=bool(on["census"]) and on["census"]==off["census"]
        same_endpoint=(on["outcome"],on["tick"])==(off["outcome"],off["tick"])
        equivalence=on.get("mode")=="equivalence"
        command_match=state_match=first_command_difference=first_state_difference=None
        if equivalence:
            x,y=on.get("determinism_receipt"),off.get("determinism_receipt")
            def first_difference(fields):
                if not x or not y: return None
                xm={c["frame"]:tuple(c[k] for k in fields) for c in x}
                ym={c["frame"]:tuple(c[k] for k in fields) for c in y}
                return next((t for t in sorted(xm.keys() | ym.keys()) if xm.get(t)!=ym.get(t)),None)
            first_command_difference=first_difference(("commands","command_hash"))
            first_state_difference=first_difference(("state_hash",))
            command_match=bool(x and y) and first_command_difference is None
            state_match=bool(x and y) and first_state_difference is None
        valid=on["status"]==off["status"]=="pass" and context and counts_ok and same_census and same_endpoint
        if equivalence: valid=valid and command_match and state_match
        pairs.append(dict(seed=seed,profile=profile,valid=bool(valid),same_context=context,
            actual_mode_verified=modes_ok,same_observed_queries_matches=counts_ok,
            path_exercised_observed=bool(modes_ok and a[exercised_key]>0),
            same_sampled_census=same_census,same_endpoint=same_endpoint,
            admitted_command_digest_equal=command_match,sampled_native_state_hash_equal=state_match,
            first_command_difference_frame=first_command_difference,first_state_difference_frame=first_state_difference,
            observed_counters={"on":a,"off":b},
            **{reduction_key:(1-a[work_key]/b[work_key] if counts_ok and b[work_key] else None)},
            **({"same_membership_digest":bool(modes_ok and a["digest_checkpoints"]==b["digest_checkpoints"]),
                "rank_evaluation_reduction":(1-a["rank_evals"]/b["rank_evals"]
                    if counts_ok and b["rank_evals"] else None)} if factor=="squad_selection" else {}),
            **({"same_plan_digest":bool(modes_ok and a["digest_checkpoints"]==b["digest_checkpoints"])}
                if factor=="front_distance" else {}),
            process_tick_per_second={k:r["process_tick_per_second"] for k,r in modes.items()},
            verification_scope=("same_binary_command_digest_and_sampled_native_state" if equivalence
                                else "sampled_behavior_screen_not_replay_proof")))
    return pairs


def main(argv=None):
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("--binary", type=Path, required=True)
    p.add_argument("--source-dir", type=Path, default=bench.ROOT)
    p.add_argument("--batch", default="R5f")
    p.add_argument("--baseline-binary", type=Path)
    p.add_argument("--baseline-source", type=Path)
    p.add_argument("--baseline-batch", default="R5d")
    p.add_argument("--ra2-dir", type=Path, required=True)
    p.add_argument("--out", type=Path, required=True, help="new directory; no overwrite")
    p.add_argument("--manifest", type=Path, default=bench.DEFAULT_MANIFEST)
    p.add_argument("--seed", type=int, action="append")
    p.add_argument("--mode", choices=("profile", "throughput", "equivalence"), default="profile")
    p.add_argument("--cache", choices=("on", "off"), default="on")
    p.add_argument("--shot-cache", choices=("on", "off", "ab"),
                   help="independent P1 shot snapshot switch; ab pairs the same binary")
    p.add_argument("--perimeter-cache", choices=("on", "off", "ab"),
                   help="opt-in footprint perimeter sharing; ab pairs the same binary")
    p.add_argument("--spatial-range", choices=("on", "off", "ab"),
                   help="adaptive two-dimensional bucket traversal; ab pairs the same binary")
    p.add_argument("--route-memo", choices=("on", "off", "ab"),
                   help="single-search predicate memo; ab pairs the same binary")
    p.add_argument("--supply-credit", choices=("on", "off", "ab"),
                   help="experimental production strategy; ab compares, not requires equal behavior")
    p.add_argument("--resume-index", choices=("on","off","ab"),
                   help="sparse resume traversal experiment; equivalence mode checks native digests")
    p.add_argument("--mission-continuity", choices=("on","off","ab"),
                   help="recovery behavior experiment, not an equivalence claim")
    p.add_argument("--known-enemy-range", choices=("on","off","ab"),
                   help="lazy spatial projection of the existing known enemy roster")
    p.add_argument("--task-target-index",choices=("on","off","ab"),
                   help="bounded specialist task reservation count projection")
    p.add_argument("--squad-selection",choices=("on","off","ab"),
                   help="cached rank and bounded partial squad selection")
    p.add_argument("--front-distance",choices=("on","off","ab"),
                   help="exact per-plan spatial nearest-distance projection")
    p.add_argument("--ticks", type=int, default=7200)
    p.add_argument("--wall-seconds", type=int, default=900)
    args = p.parse_args(argv)
    ab_count = sum(mode == "ab" for mode in
                   (args.shot_cache, args.perimeter_cache, args.spatial_range,
                    args.route_memo, args.supply_credit, args.resume_index, args.mission_continuity, args.known_enemy_range, args.task_target_index, args.squad_selection, args.front_distance))
    if ab_count > 1 or (ab_count and args.baseline_binary):
        p.error("AB isolates one factor and one binary; omit other AB or baseline")
    if args.mode == "equivalence" and (
            (args.resume_index != "ab" and args.known_enemy_range != "ab" and args.task_target_index != "ab" and args.squad_selection != "ab" and args.front_distance != "ab")
            or args.mission_continuity == "on"):
        p.error("equivalence mode requires a traversal AB with continuity disabled")
    seeds = args.seed or list(SEEDS)
    if (len(set(seeds)) != len(seeds) or args.ticks < 600 or args.wall_seconds < 1
            or bool(args.baseline_binary) != bool(args.baseline_source)):
        p.error("unique seeds, >=600 ticks, positive wall limit; baseline needs source and binary")
    ra2, out = args.ra2_dir.resolve(), args.out.resolve()
    if not ra2.is_dir() or out.exists():
        p.error("retail directory must exist; output directory must be new")
    _, cases = bench.load_manifest(args.manifest, "all")
    by_seed = {c["seed"]: c for c in cases}
    if not set(seeds) <= by_seed.keys():
        p.error("seed absent from frozen manifest")
    variants = [("candidate", args.binary.resolve(), args.source_dir.resolve(), args.batch)]
    if args.baseline_binary:
        variants.append(("baseline", args.baseline_binary.resolve(), args.baseline_source.resolve(), args.baseline_batch))
    if any(not binary.is_file() for _, binary, _, _ in variants):
        p.error("match binary missing")
    env = {k: v for k, v in os.environ.items()
           if not k.startswith("AUTOPLAY_") and k not in ("VERA20K_BRAIN", "VERA20K_TRACE")}
    env.update(PINNED, RUST_LOG="info", AUTOPLAY_U13_CACHE="1" if args.cache == "on" else "0",
               AUTOPLAY_U13_PROFILE="1" if args.mode == "profile" else "0")
    config = dict(bench.CONFIG, ticks=args.ticks, progress=600, wall_seconds=args.wall_seconds)
    # Capture source identity before creating the output tree.
    variant_receipts = [dict(label=label, binary=str(binary), binary_sha256=bench.sha(binary),
                             batch=batch, **source_receipt(root))
                        for label, binary, root, batch in variants]
    if len(variants) == 2 and variant_receipts[0]["binary_sha256"] == variant_receipts[1]["binary_sha256"]:
        p.error("baseline and candidate are the same binary")
    receipt = dict(schema=1, kind="short-profile-diagnostic-not-dev120", config=config,
                   seeds=seeds, mode=args.mode, cache=args.cache, shot_cache=args.shot_cache,
                    perimeter_cache=args.perimeter_cache, spatial_range=args.spatial_range,
                    route_memo=args.route_memo, supply_credit=args.supply_credit,
                    resume_index=args.resume_index, mission_continuity=args.mission_continuity,
                   known_enemy_range=args.known_enemy_range, task_target_index=args.task_target_index,
                   squad_selection=args.squad_selection, front_distance=args.front_distance, jobs=1,
                   variants=variant_receipts, retail_inputs=bench.input_fingerprint(ra2),
                   manifest_sha256=bench.sha(args.manifest), runner_sha256=bench.sha(Path(__file__)),
                   benchmark_parser_sha256=bench.sha(Path(bench.__file__)),
                   python=os.sys.version, platform=os.sys.platform, cpu_count=os.cpu_count(),
                   policy_environment={k: v for k, v in env.items() if k.startswith("AUTOPLAY_")},
                   performance_environment={k: env.get(k) for k in
                       ("RAYON_NUM_THREADS", "VERA20K_IDLE_SLEEP", "RUST_LOG")})
    out.mkdir(parents=True, exist_ok=False)
    (out / "logs").mkdir()
    bench.atomic_json(out / "run.json", receipt)
    rows = []
    for index, seed in enumerate(seeds):
        # Alternate execution order to reduce systematic warmup/order bias.
        shot_modes = ("on", "off") if args.shot_cache == "ab" else (args.shot_cache,)
        perimeter_modes = ("on", "off") if args.perimeter_cache == "ab" else (args.perimeter_cache,)
        spatial_modes = ("on", "off") if args.spatial_range == "ab" else (args.spatial_range,)
        route_modes = ("on", "off") if args.route_memo == "ab" else (args.route_memo,)
        supply_modes = ("on", "off") if args.supply_credit == "ab" else (args.supply_credit,)
        index_modes = ("on","off") if args.resume_index == "ab" else (args.resume_index,)
        continuity_modes = ("on","off") if args.mission_continuity == "ab" else (args.mission_continuity,)
        known_modes=("on","off") if args.known_enemy_range=="ab" else (args.known_enemy_range,)
        task_modes=("on","off") if args.task_target_index=="ab" else (args.task_target_index,)
        squad_modes=("on","off") if args.squad_selection=="ab" else (args.squad_selection,)
        front_modes=("on","off") if args.front_distance=="ab" else (args.front_distance,)
        conditions = [(v, profile, shot, perimeter, spatial, route_mode, supply, idx, continuity, known, task_index, squad_rank, front_score)
                      for v in variants for profile in ("Original", "Vera") for shot in shot_modes
                      for perimeter in perimeter_modes for spatial in spatial_modes
                      for route_mode in route_modes for supply in supply_modes
                      for idx in index_modes for continuity in continuity_modes for known in known_modes
                      for task_index in task_modes for squad_rank in squad_modes for front_score in front_modes]
        if index % 2:
            conditions.reverse()
        for (label, binary, _, batch), profile, shot, perimeter, spatial, route_mode, supply, idx, continuity, known, task_index, squad_rank, front_score in conditions:
            trial_env = dict(env)
            if shot is not None:
                trial_env["AUTOPLAY_P1_SHOT_CACHE"] = "1" if shot == "on" else "0"
            if perimeter is not None:
                trial_env["AUTOPLAY_P1_PERIMETER_CACHE"] = "1" if perimeter == "on" else "0"
            if spatial is not None:
                trial_env["AUTOPLAY_P1_SPATIAL_RANGE"] = "1" if spatial == "on" else "0"
            if route_mode is not None:
                trial_env["AUTOPLAY_P1_ROUTE_MEMO"] = "1" if route_mode == "on" else "0"
            if supply is not None:
                trial_env["AUTOPLAY_P1_SUPPLY_CREDIT"] = "1" if supply == "on" else "0"
            if idx is not None:
                trial_env["AUTOPLAY_P1_RESUME_INDEX"] = "1" if idx=="on" else "0"
            if continuity is not None:
                trial_env["AUTOPLAY_P1_MISSION_CONTINUITY"] = "1" if continuity=="on" else "0"
            if known is not None:
                trial_env["AUTOPLAY_P2_KNOWN_ENEMY_RANGE"]="1" if known=="on" else "0"
            if task_index is not None:
                trial_env["AUTOPLAY_P2_TASK_TARGET_INDEX"]="1" if task_index=="on" else "0"
            if squad_rank is not None:
                trial_env["AUTOPLAY_P2_SQUAD_SELECTION"]="1" if squad_rank=="on" else "0"
            if front_score is not None:
                trial_env["AUTOPLAY_P2_FRONT_DISTANCE"]="1" if front_score=="on" else "0"
            trial_label = f"{label}-shot-{shot}" if args.shot_cache == "ab" else label
            if args.perimeter_cache == "ab":
                trial_label = f"{label}-perimeter-{perimeter}"
            if args.spatial_range == "ab":
                trial_label = f"{label}-spatial-{spatial}"
            if args.route_memo == "ab":
                trial_label = f"{label}-route-{route_mode}"
            if args.supply_credit == "ab":
                trial_label = f"{label}-supply-{supply}"
            if args.resume_index == "ab":
                trial_label = f"{label}-resume-{idx}"
            if args.mission_continuity == "ab":
                trial_label = f"{label}-continuity-{continuity}"
            if args.known_enemy_range=="ab":
                trial_label=f"{label}-known-{known}"
            if args.task_target_index=="ab":
                trial_label=f"{label}-task-target-{task_index}"
            if args.squad_selection=="ab":
                trial_label=f"{label}-squad-selection-{squad_rank}"
            if args.front_distance=="ab":
                trial_label=f"{label}-front-distance-{front_score}"
            row = run_one(binary, ra2, out, by_seed[seed], config, profile, batch,
                          args.mode, args.cache == "on", trial_label, trial_env,
                          shot, perimeter, spatial, route_mode)
            rows.append(row)
            print(f"{trial_label} {seed} {profile}: {row['status']} {row['outcome']} at {row['tick']}", flush=True)
    pairs = pair_results(rows)
    unchanged = all(bench.sha(v[1]) == r["binary_sha256"]
                    for v, r in zip(variants, variant_receipts))
    unchanged = unchanged and bench.input_fingerprint(ra2) == receipt["retail_inputs"]
    shot_pairs = shot_ab_results(rows) if args.shot_cache == "ab" else []
    perimeter_pairs = perimeter_ab_results(rows) if args.perimeter_cache == "ab" else []
    spatial_pairs = spatial_ab_results(rows) if args.spatial_range == "ab" else []
    route_pairs = route_ab_results(rows) if args.route_memo == "ab" else []
    supply_pairs = supply_ab_results(rows) if args.supply_credit == "ab" else []
    resume_pairs = recovery_ab_results(rows,"resume_index") if args.resume_index=="ab" else []
    continuity_pairs = recovery_ab_results(rows,"mission_continuity") if args.mission_continuity=="ab" else []
    known_pairs=known_range_ab_results(rows) if args.known_enemy_range=="ab" else []
    task_pairs=task_index_ab_results(rows) if args.task_target_index=="ab" else []
    squad_pairs=squad_selection_ab_results(rows) if args.squad_selection=="ab" else []
    front_pairs=front_distance_ab_results(rows) if args.front_distance=="ab" else []
    summary = dict(counts=dict(Counter(r["status"] for r in rows)),
                   binary_and_retail_inputs_unchanged=unchanged, pairs=pairs,
                   shot_ab=shot_pairs, perimeter_ab=perimeter_pairs,
                   spatial_ab=spatial_pairs, route_ab=route_pairs, supply_ab=supply_pairs,
                   resume_ab=resume_pairs, continuity_ab=continuity_pairs, known_range_ab=known_pairs, task_index_ab=task_pairs, squad_selection_ab=squad_pairs, front_distance_ab=front_pairs, results=rows)
    bench.atomic_json(out / "summary.json", summary)
    return 0 if unchanged and all(p["valid"] for p in
                                  pairs + shot_pairs + perimeter_pairs + spatial_pairs + route_pairs + supply_pairs
                                  + resume_pairs + continuity_pairs + known_pairs + task_pairs + squad_pairs + front_pairs) else 2


if __name__ == "__main__":
    raise SystemExit(main())
