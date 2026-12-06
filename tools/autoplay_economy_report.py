"""Read the optional native headless economy receipt; sample-based diagnostics only."""
import argparse
import json
import re
from collections import Counter
from pathlib import Path

CATEGORIES = ("Building", "Defense", "Infantry", "Vehicle", "Aircraft", "Ship")
HEADER = "autoplay-match: economy_receipt "
SAMPLE = "autoplay-match: economy_sample "
TERMINAL = re.compile(r"^autoplay-match: (won|lost|timeout) at tick (\d+)\s*$", re.M)
STATES = ("absent", "empty", "queued_without_product", "complete_pending",
          "suspended", "funds_hold", "running", "stopped")
TRACE_MARKER = "auto play: ap020_production_trace "
BOARD_STAGES = ("proposed", "scope_yield", "cooldown", "deferred",
                "gate_refused", "board_budget_wait", "queued",
                "queue_capacity_wait", "queue_refused")
NATIVE_STAGES = ("returned_ok", "returned_err")
LEDGER_MARKER = "auto play: ap020_budget_ledger "
LEDGER_FIELDS = ("tick", "cash", "committed", "initial_free", "effective_free",
                 "pre_lines_proposed", "line_input_free", "line_input_committed",
                 "remaining_free", "remaining_committed", "after_lines_proposed",
                 "yard_reserve", "quality_reserve")
I32_MIN, I32_MAX = -(1 << 31), (1 << 31) - 1
U64_MAX = (1 << 64) - 1

def integer(value, name, lo=0, hi=U64_MAX):
    if type(value) is not int or not lo <= value <= hi:
        raise ValueError(f"invalid {name}")
    return value

def keys(value, expected, name):
    if not isinstance(value, dict) or set(value) != set(expected.split()):
        raise ValueError(f"invalid {name} fields")

def unique_json(text):
    def pairs(items):
        result = {}
        for k,v in items:
            if k in result:
                raise ValueError(f"duplicate JSON key: {k}")
            result[k]=v
        return result
    return json.loads(text, object_pairs_hook=pairs)

def signed32(value):
    return ((value + (1 << 31)) % (1 << 32)) - (1 << 31)

def classify(line):
    holder = line["holder"]
    if holder is None: return "absent"
    if holder["product"] is None:
        return "queued_without_product" if holder["queued"] else "empty"
    if holder["complete"]: return "complete_pending"
    if holder["suspended"]: return "suspended"
    if holder["on_hold"]: return "funds_hold"
    if holder["running"]: return "running"
    return "stopped"

def validate_sample(row):
    keys(row, "tick credits spent earned power_output power_drain power_balance lines", "sample")
    integer(row["tick"], "tick")
    for k in ("credits", "spent", "earned", "power_output", "power_drain", "power_balance"):
        integer(row[k], k, I32_MIN, I32_MAX)
    if row["earned"] != signed32(row["credits"] + row["spent"]):
        raise ValueError("earned counter differs from native wrapping accounting")
    if not isinstance(row["lines"], list) or len(row["lines"]) != len(CATEGORIES):
        raise ValueError("expected six factory categories")
    for category,line in zip(CATEGORIES,row["lines"]):
        keys(line, "category focus_candidates holder", "line")
        if line["category"] != category:
            raise ValueError("missing, duplicate, or reordered category")
        integer(line["focus_candidates"], "focus_candidates")
        h=line["holder"]
        if h is None: continue
        keys(h, "product progress balance queued on_hold suspended running complete", "holder")
        integer(h["progress"], "progress", 0, 54)
        integer(h["balance"], "balance", I32_MIN, I32_MAX)
        integer(h["queued"], "queued")
        for k in ("on_hold","suspended","running","complete"):
            if type(h[k]) is not bool:
                raise ValueError(f"invalid flag {k}")
        if h["running"] and h["suspended"]:
            raise ValueError("running and suspended flags conflict")
        product=h["product"]
        if product is not None:
            keys(product, "type entity", "product")
            if not isinstance(product["type"],str) or not product["type"]:
                raise ValueError("invalid product type")
            if product["entity"] is not None:
                integer(product["entity"], "entity")
        if h["complete"] != (product is not None and h["progress"] == 54):
            raise ValueError("completion flag inconsistent with native held object")
    if row["lines"][0]["focus_candidates"] != row["lines"][1]["focus_candidates"]:
        raise ValueError("building/defense focus counts must match")

def parse_receipt(text):
    headers, rows, terminals = [], [], []
    terminal_seen = False
    for line in text.splitlines():
        if line.startswith(HEADER):
            if headers or rows or terminal_seen:
                raise ValueError("duplicate or misplaced economy header")
            headers.append(unique_json(line[len(HEADER):]))
        elif line.startswith(SAMPLE):
            if not headers or terminal_seen:
                raise ValueError("economy sample outside receipt")
            row=unique_json(line[len(SAMPLE):])
            validate_sample(row)
            rows.append(row)
        elif match := TERMINAL.fullmatch(line):
            terminal_seen=True
            terminals.append((match.group(1), int(match.group(2))))
        elif line.startswith("autoplay-match: economy_"):
            raise ValueError("malformed economy receipt line")
    if len(headers)!=1 or len(terminals)!=1 or not rows:
        raise ValueError("expected one complete match economy receipt")
    header=headers[0]
    keys(header,"schema house progress requested_ticks","header")
    integer(header["schema"],"schema",1,1)
    if not isinstance(header["house"],str) or not header["house"]:
        raise ValueError("invalid house")
    progress=integer(header["progress"],"progress",1)
    requested=integer(header["requested_ticks"],"requested_ticks")
    outcome,end=terminals[0]
    integer(end,"terminal tick",0,requested)
    if outcome=="timeout" and end!=requested:
        raise ValueError("timeout does not reach requested ticks")
    # Validate expected cadence without materializing potentially huge ranges.
    regular=end//progress
    expected_count=regular+1+int(end%progress!=0)
    if len(rows)!=expected_count:
        raise ValueError("missing or extra economy samples")
    for index,row in enumerate(rows):
        expected_tick=min(index*progress,end)
        if row["tick"]!=expected_tick:
            raise ValueError("duplicate, out-of-order or missing economy sample")
    return header,rows,{"outcome":outcome,"tick":end}

def product_key(holder):
    if holder is None or holder["product"] is None: return None
    p=holder["product"]
    if p["entity"] is None: return None
    return p["type"],p["entity"]

def sat32(value):
    return min(I32_MAX,max(I32_MIN,value))

def budget_ledger(text):
    """Optional actual think-phase receipts. Do not join their tick clock
    implicitly to the headless runner's after-frame samples."""
    rows=[]
    for line in text.splitlines():
        if LEDGER_MARKER not in line:
            continue
        fields=line.split(LEDGER_MARKER,1)[1].split()
        if len(fields)!=len(LEDGER_FIELDS):
            raise ValueError("malformed budget ledger")
        row={}
        for expected,token in zip(LEDGER_FIELDS,fields):
            key,sep,val=token.partition("=")
            if key!=expected or sep!="=" or not re.fullmatch(r"-?\d+",val):
                raise ValueError("malformed budget ledger field")
            row[key]=integer(int(val),key,0 if key=="tick" else I32_MIN,
                             U64_MAX if key=="tick" else I32_MAX)
        if rows and row["tick"]<=rows[-1]["tick"]:
            raise ValueError("duplicate or unordered budget ledger")
        for key in ("committed","pre_lines_proposed","line_input_committed",
                    "remaining_committed","after_lines_proposed"):
            if row[key]<0:
                raise ValueError("negative obligation in budget ledger")
        unreserved=sat32(row["cash"]-row["committed"])
        if (not row["initial_free"]<=row["effective_free"]<=unreserved
            or row["line_input_free"]!=sat32(row["effective_free"]-row["pre_lines_proposed"])
            or row["line_input_committed"]!=sat32(row["committed"]+row["pre_lines_proposed"])
            or row["remaining_free"]>row["line_input_free"]
            or row["remaining_committed"]<row["line_input_committed"]):
            raise ValueError("budget phase boundary mismatch")
        row["unreserved_free"]=unreserved
        row["initial_reserve_effective"]=unreserved-row["initial_free"]
        row["released_reserve_effective"]=row["effective_free"]-row["initial_free"]
        rows.append(row)
    return rows

def nullable_string(value, name):
    if value is not None and (not isinstance(value, str) or not value):
        raise ValueError(f"invalid {name}")

def validate_trace_holder(h):
    if h is None: return
    keys(h, "product progress queued balance suspended on_hold complete", "trace holder")
    integer(h["progress"], "trace progress", 0, 65535)
    integer(h["queued"], "trace queued")
    integer(h["balance"], "trace balance", I32_MIN, I32_MAX)
    for flag in ("suspended", "on_hold", "complete"):
        if type(h[flag]) is not bool:
            raise ValueError(f"invalid trace {flag}")
    p=h["product"]
    if p is not None:
        keys(p, "type_id type entity", "trace product")
        integer(p["type_id"], "trace type id", 0, (1<<32)-1)
        nullable_string(p["type"], "trace type")
        if p["entity"] is not None:
            integer(p["entity"], "trace entity")
    if h["complete"] != (p is not None and h["progress"] == 54):
        raise ValueError("inconsistent trace completion")

def production_trace(text, house):
    """Receiver calls are not a command-ID join. Includes all origins for
    the selected house, including native force/reissue and automatic take."""
    local=[]
    other=unknown=0
    for line in text.splitlines():
        if TRACE_MARKER not in line:
            continue
        row=unique_json(line.split(TRACE_MARKER,1)[1])
        if not isinstance(row,dict):
            raise ValueError("invalid production trace row")
        source=row.get("source")
        if source=="board":
            keys(row, "schema source house tick action stage requested_type_id category", "board trace")
            if row["stage"] not in BOARD_STAGES:
                raise ValueError("invalid board stage")
            tid=row["requested_type_id"]
            if tid is not None:
                integer(tid, "requested type id", 0, (1<<32)-1)
            if (tid is None)==(row["category"] is None) or (
                row["action"]=="begin" and tid is None):
                raise ValueError("invalid board selector")
        elif source=="native":
            keys(row, "schema source house tick action stage requested_type category force refusal before after",
                 "native trace")
            nullable_string(row["requested_type"], "requested type")
            if row["stage"] not in NATIVE_STAGES or type(row["force"]) is not bool:
                raise ValueError("invalid native result")
            if row["force"] and row["action"]!="begin":
                raise ValueError("invalid forced placement")
            nullable_string(row["refusal"], "native refusal")
            if (row["stage"]=="returned_ok") != (row["refusal"] is None):
                raise ValueError("inconsistent native refusal")
            for side in ("before","after"):
                validate_trace_holder(row[side])
                if row["category"] is None and row[side] is not None:
                    raise ValueError("trace holder without category")
        else:
            raise ValueError("invalid production trace source")
        integer(row["schema"], "trace schema", 1, 1)
        integer(row["tick"], "trace tick")
        nullable_string(row["house"], "trace house")
        if row["action"] not in ("begin","place"):
            raise ValueError("invalid production trace action")
        if row["category"] is not None and row["category"] not in CATEGORIES:
            raise ValueError("invalid production trace category")
        if row["house"] is None:
            unknown+=1
        elif row["house"]!=house:
            other+=1
        else:
            local.append(row)
    counts={}
    for action in ("begin","place"):
        board=Counter()
        receiver=Counter()
        refusals=Counter()
        for row in local:
            if row["action"]!=action: continue
            if row["source"]=="board":
                board[row["stage"]]+=1
            else:
                receiver["forced" if row["force"] else "ordinary",row["stage"]]+=1
                if row["refusal"] is not None:
                    refusals[row["refusal"]]+=1
        counts[action]=dict(
            board={stage:board[stage] for stage in BOARD_STAGES},
            receiver={origin:{stage:receiver[origin,stage] for stage in NATIVE_STAGES}
                      for origin in ("ordinary","forced")},
            native_refusals=dict(refusals))
    return dict(
        scope="independent_boundary_event_counts_not_command_correlation",
        observed=bool(local),local_events=len(local),
        other_house_events=other,unknown_house_events=unknown,
        counts=counts,events=local)

def summarize(text,cash_threshold=12000):
    integer(cash_threshold,"cash threshold",0,I32_MAX)
    header, rows, terminal=parse_receipt(text)
    result=dict(schema=1,scope="sample_counts_not_frame_durations",
                header=header,terminal=terminal,sample_count=len(rows),
                cash_threshold=cash_threshold,
                wallet=dict(initial=rows[0]["credits"],final=rows[-1]["credits"],
                            min=min(r["credits"] for r in rows),
                            max=max(r["credits"] for r in rows)),
                sampled_negative_power=sum(r["power_balance"]<0 for r in rows),
                counters=dict(initial_spent=rows[0]["spent"],final_spent=rows[-1]["spent"],
                              initial_earned=rows[0]["earned"],final_earned=rows[-1]["earned"]),
                lines={},intervals=[],samples=rows,
                decision_budget_ledger=budget_ledger(text),
                production_trace=production_trace(text,header["house"]),
                holder_balance_samples=[])
    for i,category in enumerate(CATEGORIES):
        counts=Counter()
        flags=Counter()
        focus_max=rich_empty=rich_no_product=0
        present=focus_present=same_unfinished=unchanged=0
        max_balance=max_queue=0
        stale_samples=max_stale_balance=0
        last=None
        for row in rows:
            line=row["lines"][i]
            state=classify(line)
            counts[state]+=1
            focus=line["focus_candidates"]
            focus_max=max(focus_max,focus)
            focus_present+=int(focus>0)
            h=line["holder"]
            if focus>0 and row["credits"]>=cash_threshold:
                rich_empty+=int(state in ("absent","empty"))
                rich_no_product+=int(state in ("absent","empty","queued_without_product"))
            if h is not None:
                present+=1
                for flag in ("on_hold","suspended","running","complete"):
                    flags[flag]+=int(h[flag])
                max_queue=max(max_queue,h["queued"])
                if h["product"] is not None:
                    max_balance=max(max_balance,h["balance"])
                elif h["balance"]>0:
                    stale_samples+=1
                    max_stale_balance=max(max_stale_balance,h["balance"])
                if (last is not None and product_key(h) is not None
                    and product_key(h)==product_key(last)
                    and not h["complete"] and not last["complete"]):
                    same_unfinished+=1
                    unchanged+=int(h["progress"]==last["progress"])
            last=h
        result["lines"][category]=dict(
            state_samples={state:counts[state] for state in STATES},
            raw_flag_samples={k:flags[k] for k in ("on_hold","suspended","running","complete")},
            holder_present_samples=present,focus_present_samples=focus_present,
            focus_candidates_max=focus_max,rich_empty_or_absent_samples=rich_empty,
            rich_no_held_product_samples=rich_no_product,
            max_queued=max_queue,max_active_unpaid_balance=max_balance,
            empty_holder_positive_balance_samples=stale_samples,
            max_empty_holder_positive_balance=max_stale_balance,
            adjacent_same_unfinished_product_pairs=same_unfinished,
            adjacent_same_unfinished_progress_unchanged=unchanged)
    # Compare only the held-balance component. Queued type prices and repair
    # debts are not available from these samples; no fabricated total budget.
    for row in rows:
        active=stale=0
        for line in row["lines"]:
            h=line["holder"]
            if h is None: continue
            if h["product"] is None:
                stale+=max(0,h["balance"])
            else:
                active+=max(0,h["balance"])
        result["holder_balance_samples"].append(dict(
            tick=row["tick"],active_balance=active,empty_holder_balance=stale,
            legacy_held_balance_saturating=sat32(active+stale),
            corrected_held_balance_saturating=sat32(active)))
    for a,b in zip(rows,rows[1:]):
        spent_delta=signed32(b["spent"]-a["spent"])
        earned_delta=signed32(b["earned"]-a["earned"])
        result["intervals"].append(dict(
            from_tick=a["tick"],to_tick=b["tick"],frames=b["tick"]-a["tick"],
            wallet_change=b["credits"]-a["credits"],
            spent_counter_signed_modular_change=spent_delta,
            earned_counter_signed_modular_change=earned_delta,
            spent_counter_negative_change=spent_delta<0))
    return result

def main(argv=None):
    p=argparse.ArgumentParser(description=__doc__)
    p.add_argument("log",type=Path)
    p.add_argument("--out",type=Path,required=True,help="new JSON report; refuses overwrite")
    p.add_argument("--cash-threshold",type=int,default=12000)
    args=p.parse_args(argv)
    try:
        result=summarize(args.log.read_text(encoding="utf-8",errors="strict"),args.cash_threshold)
        args.out.parent.mkdir(parents=True,exist_ok=True)
        with args.out.open("x",encoding="utf-8") as f:
            json.dump(result,f,ensure_ascii=False,indent=2)
            f.write("\n")
    except (OSError,ValueError) as exc:
        p.exit(2,f"economy report: {exc}\n")
    print(f"economy report: {result['sample_count']} samples; {args.out}")
    return 0

if __name__=="__main__":
    raise SystemExit(main())
