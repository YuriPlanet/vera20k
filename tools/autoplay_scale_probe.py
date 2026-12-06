"""Run native offline scale cases with explicit maps and actual roster receipts.

Preflight loads the real scenario but advances no frames. Full runs are
sequential, capped by a wall limit, and retain every log and failure.
No synthetic or mocked launch counts are accepted as native results.
"""
import argparse
import hashlib
import json
import os
import platform
import io
import re
import subprocess
import time
from pathlib import Path

from tools import autoplay_benchmark as bench
from tools import autoplay_profile_probe as probe
from tools import autoplay_resource_monitor as resource

TIERS = (1, 7, 29, 119)
START = "autoplay-match: scale_start "
SAMPLE = "autoplay-match: scale_sample "
PREFLIGHT = "autoplay-match: scale_preflight_ok"
END = re.compile(r"^autoplay-match: (won|lost|timeout) at tick (\d+)\r?$", re.M)
HASH = re.compile(r"[0-9a-f]{64}")
RULE_HASH = re.compile(r"[0-9a-f]{16}")
STAGES=("host","advance","combined")
TIMING=tuple(stage+suffix for stage in STAGES for suffix in ("_ns","_max_ns"))
LATENCY_BOUNDS_NS=(250000,500000,1000000,2000000,4000000,8000000,
    16666667,25000000,33333333,50000000,66666667,100000000,200000000,
    500000000,1000000000,2000000000,5000000000,10000000000)
BUDGETS_NS=(16666667,33333333,66666667)
MAX_LINE_BYTES=256*1024
MAX_WINDOWS=2048
MAX_CASES=128
FLAGS = (
    "AUTOPLAY_P2_KNOWN_ENEMY_RANGE", "AUTOPLAY_P2_TASK_TARGET_INDEX",
    "AUTOPLAY_P2_SQUAD_SELECTION", "AUTOPLAY_P2_FRONT_DISTANCE",
)


def require(condition, message):
    if not condition:
        raise ValueError(message)


def nat(value):
    return type(value) is int and value >= 0


def json_record(line,marker):
    require(line.startswith(marker),"malformed native scale marker")
    row=json.loads(line[len(marker):])
    require(isinstance(row,dict),"native scale record is not an object")
    return row


def bounded_lines(handle):
    """Bound even one pathological line; decode only a single line at a time."""
    while True:
        data=handle.readline(MAX_LINE_BYTES+1)
        if not data:
            break
        require(len(data)<=MAX_LINE_BYTES,"native log line exceeds parser budget")
        yield data.decode("utf-8",errors="replace")


def validate_histograms(row,prev,tick):
    hist=row.get("latency_hist")
    require(isinstance(hist,dict) and set(hist)==set(STAGES),"missing latency distributions")
    prior_tick=prev["tick"]
    for stage in STAGES:
        bins=hist[stage]
        old=prev["latency_hist"][stage]
        require(isinstance(bins,list) and len(bins)==len(LATENCY_BOUNDS_NS)+1
                and all(nat(v) and v>=p for v,p in zip(bins,old))
                and sum(bins)==tick,"invalid cumulative latency histogram")
        delta=[v-p for v,p in zip(bins,old)]
        require(sum(delta)==tick-prior_tick,"latency window frame count mismatch")
        total=row[stage+"_ns"]-prev[stage+"_ns"]
        maximum=row[stage+"_max_ns"]
        # The sum must be possible given the inclusive bins and observed max.
        lower=[0]+[b+1 for b in LATENCY_BOUNDS_NS]
        upper=list(LATENCY_BOUNDS_NS)+[maximum]
        require(all(not count or lo<=maximum for lo,count in zip(lower,bins)),
                "latency histogram exceeds reported maximum")
        require(sum(lo*n for lo,n in zip(lower,delta))<=total
                <=sum(min(hi,maximum)*n for hi,n in zip(upper,delta)),
                "latency histogram and cumulative timer disagree")
        if tick:
            maxbin=sum(b<maximum for b in LATENCY_BOUNDS_NS)
            require(bins[maxbin]>0,"latency maximum has no supporting bin")
            if maximum>prev[stage+"_max_ns"]:
                require(delta[maxbin]>0 and total>=maximum,"new maximum missing from window")
    require(row["combined_ns"]==row["host_ns"]+row["advance_ns"]
            and max(row["host_max_ns"],row["advance_max_ns"])<=row["combined_max_ns"]
            <=row["host_max_ns"]+row["advance_max_ns"],"combined stage timing mismatch")


def latency_summary(row):
    frames=row["tick"]
    out={}
    for stage in STAGES:
        bins=row["latency_hist"][stage]
        maximum=row[stage+"_max_ns"]
        def quantile(percent):
            rank=(frames*percent+99)//100
            count=0
            for i,n in enumerate(bins):
                count+=n
                if count>=rank:
                    low=0 if i==0 else LATENCY_BOUNDS_NS[i-1]+1
                    high=min(maximum,LATENCY_BOUNDS_NS[i]) if i<len(LATENCY_BOUNDS_NS) else maximum
                    return {"lower_ns":low,"upper_ns":high}
            raise ValueError("invalid percentile distribution")
        out[stage]={"frames":frames,"mean_ms":row[stage+"_ns"]/frames/1e6,
                    "max_ms":maximum/1e6,
                    "p50":quantile(50),"p95":quantile(95),"p99":quantile(99),
                    "over_budget":[{"budget_ns":budget,"frames":sum(bins[LATENCY_BOUNDS_NS.index(budget)+1:]),
                        "fraction":sum(bins[LATENCY_BOUNDS_NS.index(budget)+1:])/frames}
                        for budget in BUDGETS_NS],
                    "histogram":bins}
    return out


def scenario_arg(value):
    try:
        count, map_name = value.split("=",1)
        count = int(count)
    except ValueError as exc:
        raise argparse.ArgumentTypeError("scenario must be COUNT=MAP") from exc
    if count not in TIERS or not map_name.strip():
        raise argparse.ArgumentTypeError("COUNT must be 1, 7, 29 or 119; map required")
    path = Path(map_name)
    # A real loose map can be hashed independently. Otherwise the runner
    # resolves the logical map through its own retail asset stack.
    return count, str(path.resolve()) if path.is_file() else map_name


def map_input_identity(name,ra2):
    path = Path(name)
    if not path.is_file() and not path.is_absolute():
        path = ra2/path
    if path.is_file():
        return {"path":str(path.resolve()),"bytes":path.stat().st_size,
                "sha256":bench.sha(path)}
    return None


def parse_houses(rows, count, profile, difficulty, opening=False):
    require(isinstance(rows,list) and len(rows)==count+1, "native roster length mismatch")
    names = set()
    for i,row in enumerate(rows):
        require(isinstance(row,dict), "invalid native house")
        name = row.get("house")
        require(isinstance(name,str) and name and name.casefold() not in names,
                "missing or duplicate native house")
        names.add(name.casefold())
        require(row.get("human") is (i==0), "expected exactly one local human house")
        require(row.get("profile") in ("Original","Vera"), "unknown native AI profile")
        require(isinstance(row.get("country"),str) and bool(row["country"]),
                "native country missing")
        require(type(row.get("tech")) is int and type(row.get("credits")) is int
                and nat(row.get("objects")) and type(row.get("defeated")) is bool,
                "invalid native house counters")
        if i:
            require(row["profile"]==profile and row.get("difficulty")==difficulty,
                    "actual opponent profile or difficulty mismatch")
        if opening:
            require(row["objects"]>0 and not row["defeated"],
                    "empty or already defeated opening house")
    return [(r["house"],r["human"],r["country"],r["profile"],r["difficulty"]) for r in rows]


def validate_start(s,case,result):
    n=case["opponents"]
    for key,expected in {
        "schema":2,"requested":n,"actual":n,"active_houses":n+1,
        "seed":case["seed"],"ticks":case["ticks"],"progress":case["progress"],
        "per_frame":case["per_frame"],"topology":case["topology"],
    }.items():
        require(type(s.get(key)) is type(expected) and s[key]==expected,
                f"native {key} mismatch")
    require(s.get("preflight") is case["preflight"],"wrong native run mode")
    expected_edges=n*(n-1) if case["topology"]=="allied" else 0
    require(type(s.get("local_edges")) is int and s["local_edges"]==0
            and type(s.get("enemy_edges")) is int and s["enemy_edges"]==expected_edges,
            "native directed alliance topology mismatch")
    require(nat(s.get("map_bytes")) and s["map_bytes"]>0
            and isinstance(s.get("map_sha256"),str) and HASH.fullmatch(s["map_sha256"])
            and isinstance(s.get("rules_hash"),str) and RULE_HASH.fullmatch(s["rules_hash"]),
            "missing consumed map or rules identity")
    require(isinstance(s.get("map"),str) and bool(s["map"]),"native map name missing")
    expected_map=case.get("map_input")
    if expected_map:
        require((s["map_bytes"],s["map_sha256"])==(expected_map["bytes"],expected_map["sha256"]),
                "native consumed map differs from explicit loose map")
    else:
        # Retail maps can be stored in MIX archives. Their hash is the
        # engine's receipt; do not pretend to verify unknown archive bytes.
        require(Path(s["map"].replace("\\","/")).name.casefold()
                ==Path(case["map"].replace("\\","/")).name.casefold(),
                "native logical map differs from requested map")
    require(all(nat(s.get(k)) for k in ("map_capacity","authored_starts","distinct_authored_starts"))
            and 0<s["map_capacity"]<=120
            and s["distinct_authored_starts"]<=s["authored_starts"]<=120,
            "invalid authored start metadata")
    # Large offline games can gather fallback starts. Record authored
    # capacity, do not mislabel it as actual final spawn placement.
    result["authored_capacity_sufficient"]=(s["map_capacity"]>=n+1
                        and s["distinct_authored_starts"]>=n+1)
    if case["require_authored"]:
        require(result["authored_capacity_sufficient"],
                "map lacks sufficient distinct authored starts")
    options=s.get("game_options")
    require(isinstance(options,dict),"missing native room options")
    for key,expected in (("starting_credits",case["credits"]),
                         ("unit_count",case["units"]),("tech_level",case["tech"])):
        require(type(options.get(key)) is int and options[key]==expected,
                f"native room option {key} mismatch")
    require(nat(options.get("game_speed")),"native game speed missing")
    identity=parse_houses(s.get("houses"),n,case["profile"],case["difficulty"].title(),True)
    require(s.get("latency_bounds_ns")==list(LATENCY_BOUNDS_NS),
            "native latency histogram boundaries mismatch")
    return identity,expected_edges


def inspect_lines(lines,case,exit_code,timed_out,seconds):
    result=dict(case=case,status="fail",errors=[],exit_code=exit_code,
                timed_out=timed_out,process_seconds=seconds)
    try:
        require(not timed_out,"wall limit exceeded")
        require(exit_code==0,"runner returned nonzero or did not start")
        n=case["opponents"]
        s=None
        identity=None
        expected_edges=None
        last=None
        prev=dict(tick=0,**dict.fromkeys(TIMING,0),
                  latency_hist={stage:[0]*(len(LATENCY_BOUNDS_NS)+1) for stage in STAGES})
        samples=[]
        endpoint=None
        preflight_ok=False
        for raw in lines:
            line=raw.rstrip("\r\n")
            require(len(line)<=MAX_LINE_BYTES,"native log line exceeds parser budget")
            require(not probe.FATAL.search(line),"native fatal diagnostic")
            if START in line:
                require(s is None and not preflight_ok and endpoint is None,"duplicate/out-of-order launch")
                s=json_record(line,START)
                result["launch"]=s
                identity,expected_edges=validate_start(s,case,result)
            elif SAMPLE in line:
                require(s is not None and not case["preflight"] and endpoint is None,
                        "unexpected scale sample")
                require(len(samples)<MAX_WINDOWS+1,"too many native samples")
                row=json_record(line,SAMPLE)
                tick=row.get("tick")
                require(nat(tick) and type(row.get("frames")) is int and row["frames"]==tick
                        and tick<=case["ticks"],"scale sample frame mismatch")
                if last is None:
                    require(tick==0,"missing frame-zero sample")
                else:
                    require(last["tick"]%case["progress"]==0 and
                        last["tick"]<tick<=last["tick"]+case["progress"],
                        "missing or extra scale samples")
                require(type(row.get("local_edges")) is int and row["local_edges"]==0
                        and type(row.get("enemy_edges")) is int and row["enemy_edges"]==expected_edges,
                        "sampled alliance topology drift")
                require(parse_houses(row.get("houses"),n,case["profile"],case["difficulty"].title(),tick==0)
                        ==identity,"native roster identity drift")
                require(all(nat(row.get(k)) and row[k]>=prev[k] for k in TIMING),
                        "invalid cumulative timer")
                for stage in STAGES:
                    require(row[stage+"_max_ns"]<=row[stage+"_ns"]
                            and (tick!=0 or row[stage+"_ns"]==0),
                            "invalid stage maximum or frame-zero timing")
                validate_histograms(row,prev,tick)
                if tick==0:
                    require(row["houses"]==s["houses"],"opening sample differs from launch")
                # Keep only a compact timeline. Full per-house rows and all
                # cumulative histograms remain in the bounded raw log.
                samples.append(dict(tick=tick,objects=sum(h["objects"] for h in row["houses"]),
                    enemy_objects=sum(h["objects"] for h in row["houses"][1:]),
                    enemy_alive=sum(not h["defeated"] for h in row["houses"][1:]),
                    **{k:row[k] for k in TIMING}))
                prev=last=row
            elif line==PREFLIGHT:
                require(s is not None and case["preflight"] and not preflight_ok and endpoint is None,
                        "unexpected preflight completion")
                preflight_ok=True
            else:
                match=END.fullmatch(line)
                if match:
                    require(s is not None and not case["preflight"] and endpoint is None,
                            "duplicate/out-of-order native endpoint")
                    endpoint=(match[1],int(match[2]))
        require(s is not None,"missing native launch receipt")
        if case["preflight"]:
            require(preflight_ok and last is None and endpoint is None,
                    "preflight must load without advancing frames")
            result.update(status="pass",outcome="preflight",tick=0,
                          acceptance_scope="native_launch_only",samples=[])
            return result
        require(endpoint is not None and last is not None,"missing native endpoint or samples")
        outcome,terminal=endpoint
        require(0<terminal<=case["ticks"] and last["tick"]==terminal
                and (outcome!="timeout" or terminal==case["ticks"]),
                "invalid endpoint or missing final scale sample")
        expected_ticks=list(range(0,terminal+1,case["progress"]))
        if expected_ticks[-1]!=terminal:
            expected_ticks.append(terminal)
        require([r["tick"] for r in samples]==expected_ticks,"missing or extra scale samples")
        local_defeated=last["houses"][0]["defeated"]
        enemy_defeated=all(h["defeated"] for h in last["houses"][1:])
        require(outcome==("lost" if local_defeated else "won" if enemy_defeated else "timeout"),
                "endpoint contradicts native defeat status")
        latency=latency_summary(last)
        result.update(status="pass",outcome=outcome,tick=terminal,
            acceptance_scope="native_scale_smoke_not_victory_gate",samples=samples,
            reached_tick_limit=terminal==case["ticks"],latency=latency,
            peak_sampled_objects=max(r["objects"] for r in samples),
            peak_sampled_enemy_objects=max(r["enemy_objects"] for r in samples),
            process_tick_per_second=terminal/seconds if seconds>0 else None,
            **{stage+"_"+key:latency[stage][key] for stage in STAGES for key in ("mean_ms","max_ms")})
    except (ValueError,KeyError,TypeError,OverflowError,OSError,RecursionError) as exc:
        result["errors"].append(str(exc))
    return result


def inspect(text,case,exit_code,timed_out,seconds):
    # Compatibility entry for small synthetic unit-test transcripts.
    return inspect_lines(io.StringIO(text),case,exit_code,timed_out,seconds)


def command(binary,ra2,case):
    cmd=[str(binary),"--ra2-dir",str(ra2),"--map",case["map"],
         "--seed",str(case["seed"]),"--opponents",str(case["opponents"]),
         "--country",case["local"],"--opponent",case["opponent"],
         "--difficulty",case["difficulty"],"--credits",str(case["credits"]),
         "--units",str(case["units"]),"--tech",str(case["tech"]),
         "--ticks",str(case["ticks"]),"--progress",str(case["progress"]),
         "--per-frame",str(case["per_frame"]),
         "--scale-preflight" if case["preflight"] else "--scale-receipt"]
    if case["topology"]=="allied":
        cmd+=["--team","3"]
    if case["profile"]=="Original":
        cmd+=["--original-ai",",".join(str(i) for i in range(1,case["opponents"]+1))]
    return cmd


def run_one(binary,ra2,out,case,env,wall_seconds):
    log=out/"logs"/(case["id"]+".log")
    cmd=command(binary,ra2,case)
    captured=resource.capture(cmd,bench.ROOT,env,log,wall_seconds,
        log_bytes=case.get("log_bytes",resource.DEFAULT_LOG_BYTES),
        rss_bytes=case.get("rss_limit_bytes"),memory_interval=case.get("memory_interval",.25))
    with log.open("rb") as handle:
        row=inspect_lines(bounded_lines(handle),case,captured["exit_code"],
                          captured["timed_out"],captured["seconds"])
    if captured["stop_reason"] or captured["error"]:
        row["status"]="fail"
        row["errors"].append(captured["stop_reason"] or "capture_error")
        if captured["error"]:
            row["errors"].append(captured["error"])
    if case.get("require_memory") and not captured["memory"]["samples"]:
        row["status"]="fail"
        row["errors"].append("required process memory observation unavailable")
    row.update(command=cmd,log=str(log.relative_to(out)),log_sha256=bench.sha(log),
               resource=captured)
    return row


def make_cases(args,ra2):
    topologies=("ffa","allied") if args.topology=="both" else (args.topology,)
    profiles=("Original","Vera") if args.profile=="both" else (args.profile.title(),)
    for n,map_name in sorted(args.scenario):
        for seed in args.seed:
            for topology in topologies:
                for profile in profiles:
                    # With one computer, both topology arms have identical
                    # alliance topology; avoid a redundant allied test.
                    if n==1 and args.topology=="both" and topology=="allied":
                        continue
                    yield dict(id=f"1v{n}-{seed}-{topology}-{profile.lower()}",
                               opponents=n,map=map_name,map_input=map_input_identity(map_name,ra2),
                               seed=seed,topology=topology,profile=profile,
                               local=args.local,opponent=args.opponent,difficulty=args.difficulty,
                               credits=args.credits,units=args.units,tech=args.tech,
                               ticks=args.ticks,progress=args.progress,per_frame=args.per_frame,
                               preflight=args.preflight_only,require_authored=not args.allow_generated_starts,
                               log_bytes=args.max_log_mib*resource.MIB,
                               rss_limit_bytes=(args.max_rss_mib*resource.MIB if args.max_rss_mib else None),
                               memory_interval=args.memory_interval,require_memory=args.require_memory)


def main(argv=None):
    ap=argparse.ArgumentParser(description=__doc__)
    ap.add_argument("--binary",type=Path,required=True)
    ap.add_argument("--ra2-dir",type=Path,required=True)
    ap.add_argument("--source-dir",type=Path,default=bench.ROOT)
    ap.add_argument("--out",type=Path,required=True)
    ap.add_argument("--scenario",type=scenario_arg,action="append",required=True,
                    help="explicit COUNT=MAP for each scale tier")
    ap.add_argument("--seed",type=int,action="append")
    ap.add_argument("--topology",choices=("ffa","allied","both"),default="both")
    ap.add_argument("--profile",choices=("original","vera","both"),default="vera")
    ap.add_argument("--preflight-only",action="store_true")
    ap.add_argument("--allow-generated-starts",action="store_true",
                    help="allow native gathered fallback starts; recorded separately")
    ap.add_argument("--ticks",type=int,default=1800)
    ap.add_argument("--progress",type=int,default=600)
    ap.add_argument("--wall-seconds",type=int,default=900)
    ap.add_argument("--max-log-mib",type=int,default=64,help="strict raw log byte cap per case; stop if exceeded")
    ap.add_argument("--max-rss-mib",type=int,help="sampled direct-process RSS/working-set stop condition")
    ap.add_argument("--memory-interval",type=float,default=.25,help="memory polling seconds")
    ap.add_argument("--require-memory",action="store_true",help="fail when no process memory observation is available")
    ap.add_argument("--per-frame",type=int,default=512)
    ap.add_argument("--credits",type=int,default=10000)
    ap.add_argument("--units",type=int,default=10)
    ap.add_argument("--tech",type=int,default=10)
    ap.add_argument("--difficulty",choices=("easy","normal","hard"),default="normal")
    countries=("america","russia","yuri","korea","iraq","france","germany","cuba","libya","britain")
    ap.add_argument("--local",choices=countries,default="america")
    ap.add_argument("--opponent",choices=countries,default="russia")
    ap.add_argument("--p2",choices=("off","on"),default="off",
                    help="request all four P2 switches; not proof of exercise or equivalence")
    args=ap.parse_args(argv)
    args.seed=args.seed or [20866]
    if (len({n for n,_ in args.scenario})!=len(args.scenario)
            or len(set(args.seed))!=len(args.seed)
            or any(not 0<=s<=2**32-1 for s in args.seed)
            or not 1<=args.ticks<=10_000_000 or not 1<=args.progress<=args.ticks
            or (args.ticks+args.progress-1)//args.progress>MAX_WINDOWS
            or not 1<=args.max_log_mib<=1024
            or (args.max_rss_mib is not None and not 1<=args.max_rss_mib<=1048576)
            or not .05<=args.memory_interval<=60
            or not 1<=args.wall_seconds<=86400 or not 1<=args.per_frame<=65536
            or not 0<=args.credits<=2**31-1 or not 0<=args.units<=10000
            or not 0<=args.tech<=10):
        ap.error("invalid or duplicate scale case, seed, sampling or resource bounds")
    binary,ra2,out=args.binary.resolve(),args.ra2_dir.resolve(),args.out.resolve()
    if not binary.is_file() or not ra2.is_dir() or out.exists():
        ap.error("binary and retail directory must exist; output must be new")
    env={k:v for k,v in os.environ.items()
         if not k.startswith("AUTOPLAY_") and k not in ("VERA20K_BRAIN","VERA20K_TRACE")}
    env.update(probe.PINNED,RUST_LOG="info",AUTOPLAY_U13_CACHE="1",AUTOPLAY_U13_PROFILE="0")
    env.update({flag:"1" for flag in FLAGS} if args.p2=="on" else {})
    # At most four tiers and two topologies/profiles; cap the total matrix
    # before retaining per-case summaries. Split larger matrices into runs.
    if len(args.seed)>MAX_CASES:
        ap.error("too many seeds; split the scale matrix")
    cases=list(make_cases(args,ra2))
    if len(cases)>MAX_CASES:
        ap.error("at most 128 cases per scale invocation; split the matrix")
    # Source provenance is descriptive; the binary identity is authoritative.
    receipt=dict(schema=2,source=probe.source_receipt(args.source_dir.resolve()),
                 binary=str(binary),binary_sha256=bench.sha(binary),
                 retail_inputs=bench.input_fingerprint(ra2),
                 policy_environment={k:v for k,v in env.items() if k.startswith("AUTOPLAY_")},
                 platform=platform.platform(),python=platform.python_version(),
                 cases=cases,wall_seconds=args.wall_seconds,p2=args.p2)
    out.mkdir(parents=True,exist_ok=False)
    (out/"logs").mkdir()
    bench.atomic_json(out/"manifest.json",receipt)
    rows=[]
    for case in cases:
        row=run_one(binary,ra2,out,case,env,args.wall_seconds)
        detail=out/(case["id"]+".json")
        bench.atomic_json(detail,row)
        # Do not keep the per-case sample and memory traces in RAM across cases.
        compact={k:v for k,v in row.items() if k not in ("samples","launch","resource")}
        if "launch" in row:
            compact["launch"]={k:v for k,v in row["launch"].items() if k!="houses"}
        if "resource" in row:
            captured=row["resource"]
            compact["resource"]={k:v for k,v in captured.items() if k!="memory"}
            compact["resource"]["memory"]={k:v for k,v in captured["memory"].items() if k!="trace"}
        compact.update(detail=detail.name,detail_sha256=bench.sha(detail))
        rows.append(compact)
        print(f'{case["id"]}: {row["status"]} {row.get("outcome","")} {row.get("tick","")}',flush=True)
    try:
        unchanged=(bench.sha(binary)==receipt["binary_sha256"]
                   and bench.input_fingerprint(ra2)==receipt["retail_inputs"]
                   and all(map_input_identity(c["map"],ra2)==c["map_input"] for c in cases))
    except (OSError,ValueError):
        unchanged=False
    # Do not compute cross-map or unequal-horizon speedup ratios.
    summary=dict(schema=2,inputs_unchanged=unchanged,results=rows,
                 requested_tiers=sorted({c["opponents"] for c in cases}),
                 preflight_only=args.preflight_only,
                 all_reached_tick_limit=(None if args.preflight_only else unchanged and
                    all(r["status"]=="pass" and r.get("reached_tick_limit") for r in rows)),
                 all_cases_pass=unchanged and all(r["status"]=="pass" for r in rows))
    bench.atomic_json(out/"summary.json",summary)
    return 0 if summary["all_cases_pass"] else 2


if __name__=="__main__":
    raise SystemExit(main())
