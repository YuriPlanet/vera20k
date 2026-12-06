"""Read admitted replay commands without claiming native state reconstruction.

JSON / gzip JSON are accepted. Counts are command occurrences (not
successful operations, deaths, completed movement or control transfers).
"""
import argparse
import collections
import gzip
import json
from pathlib import Path

MAX_BYTES=128*1024*1024


def read_replay(path):
    opener=gzip.open if path.suffix.lower()==".gz" else open
    with opener(path,"rb") as handle:
        raw=handle.read(MAX_BYTES+1)
    if len(raw)>MAX_BYTES:
        raise ValueError("replay exceeds 128 MiB decoded analysis limit")
    return json.loads(raw)


def summarize(data):
    header=data["header"]
    ticks=data["ticks"]
    by_type=collections.Counter()
    by_owner=collections.Counter()
    move=collections.defaultdict(list)
    capture=collections.defaultdict(list)
    deploy=collections.defaultdict(list)
    hashes=0
    prior=None
    terminal_hash_repeat=False
    for index,frame in enumerate(ticks):
        tick=frame["tick"]
        if type(tick) is not int or tick<0 or (prior is not None and tick<prior):
            raise ValueError("decreasing replay tick")
        if prior==tick:
            if index!=len(ticks)-1 or frame["commands"] or "state_hash" not in frame:
                raise ValueError("non-increasing replay tick")
            terminal_hash_repeat=True
        prior=tick
        hashes+=int("state_hash" in frame)
        for cmd in frame["commands"]:
            owner=cmd["owner"]
            by_owner[owner]+=1
            payload=cmd["payload"]
            if len(payload)!=1:
                raise ValueError("ambiguous replay command")
            kind,body=next(iter(payload.items()))
            by_type[kind]+=1
            if kind=="Move":
                move[(owner,body["entity_id"],body["target_rx"],body["target_ry"])].append(tick)
            elif kind=="CaptureBuilding":
                capture[(owner,body["engineer_id"],body["target_building_id"])].append(tick)
            elif kind=="DeployMcv":
                deploy[(owner,body["entity_id"])].append(tick)
    def groups(table,fields,limit=20):
        ranked=sorted(table.items(),key=lambda row:(-len(row[1]),row[0]))
        return [dict(zip(fields,key),count=len(frames),first_tick=frames[0],
                     last_tick=frames[-1],ticks=frames[:64],
                     ticks_omitted=max(0,len(frames)-64))
                for key,frames in ranked[:limit]]
    return dict(schema=1,map=header["map_name"],rules_hash=header["rules_hash"],
                seed=header["seed"],tick_hz=header["tick_hz"],recorded_rows=len(ticks),
                first_tick=ticks[0]["tick"] if ticks else None,last_tick=prior,
                distinct_tick_rows=len(ticks)-int(terminal_hash_repeat),
                terminal_hash_repeat=terminal_hash_repeat,state_hash_rows=hashes,startup_present="startup" in data,
                terminal_present="ending" in data,command_count=sum(by_type.values()),
                command_counts=dict(sorted(by_type.items())),
                owner_counts={str(k):v for k,v in sorted(by_owner.items())},
                repeated_move=groups(move,("owner","actor","rx","ry")),
                repeated_capture=groups(capture,("owner","actor","target")),
                deploy_requests=groups(deploy,("owner","actor")),
                evidence_scope="recorded_command_stream_only")


def main(argv=None):
    p=argparse.ArgumentParser(description=__doc__)
    p.add_argument("replays",nargs="+",type=Path)
    p.add_argument("--out",required=True,type=Path)
    a=p.parse_args(argv)
    rows=[dict(file=f.name,**summarize(read_replay(f))) for f in a.replays]
    with a.out.open("x",encoding="utf-8") as handle:
        json.dump({"replays":rows},handle,indent=2,ensure_ascii=False)
        handle.write("\n")
    return 0


if __name__=="__main__":
    raise SystemExit(main())
