"""Local provider interface for the Copilot decision protocol.

An embedding program supplies a Provider and calls run(config, Client(), provider).
Only the adapter can exchange messages with the game. The provider receives a
bounded JSON request and returns one JSON decision as bytes. See the local
test provider for an example.
"""
from collections import deque
from dataclasses import dataclass
import json
import queue
import re
import struct
import sys
import threading
import time

from r25_external_probe import Bridge, marker, keep_alive

MAX_REQUEST = 65536
MAX_RESPONSE = 8192
MAX_ROWS = 32768
MAX_INTENTS = 32 + 64 * 32 + MAX_ROWS * 8
MAX_PIPE_LINE = 2 * (84 + MAX_ROWS * 140 + MAX_INTENTS) + 256
MAX_CONTEXT_ROWS = 128
MAX_HISTORY = 8
HOUSE_FIELDS = ("money","power_output","power_drain","low_power","defeated")
OBJECT_FIELDS = ("owner","type","cell","on_map","visible","relation","health_percent",
                 "mission","storage","kills","visible_bomb_attachment")

class Rejected(ValueError):
    """Bounded, fixed diagnostic codes only."""

def compact(obj):
    return json.dumps(obj,ensure_ascii=True,separators=(",",":"),allow_nan=False).encode("ascii")

def strict_json(raw):
    def pairs(items):
        out={}
        for k,v in items:
            if k in out: raise Rejected("duplicate_key")
            out[k]=v
        return out
    def bad(_): raise Rejected("nonfinite")
    try:
        return json.loads(raw.decode("utf-8","strict"),object_pairs_hook=pairs,parse_constant=bad)
    except (UnicodeError,ValueError,RecursionError) as e:
        if isinstance(e,Rejected): raise
        raise Rejected("invalid_json") from None

@dataclass(frozen=True)
class Config:
    model: str
    timeout: float = 8.0
    interval: float = 1.0

    def __post_init__(self):
        if not self.model or len(self.model) > 128 or not self.model.isprintable():
            raise Rejected("invalid_model")
        if not .1 <= self.timeout <= 20 or not .05 <= self.interval <= 60:
            raise Rejected("invalid_limits")


class Provider:
    """Implement decide(request_bytes)->bounded response bytes."""
    def decide(self,payload):
        raise NotImplementedError

class Client(Bridge):
    @staticmethod
    def exchange(line):
        print(line,flush=True)
        response=sys.stdin.buffer.readline(MAX_PIPE_LINE+1)
        if not response: raise EOFError("host closed")
        if len(response)>MAX_PIPE_LINE or not response.endswith(b"\n"):
            raise Rejected("bridge_response_budget")
        return response.decode("ascii","strict").split()
    def poll_observation(self):
        fields=self.retry("OBS")
        if fields==["WAIT"]: return None
        if len(fields)!=6 or fields[0]!="OBS": raise Rejected("bridge_observation")
        token,frame,generation=map(int,fields[1:4])
        snap,intents=map(bytes.fromhex,fields[4:])
        return decode_observation(token,frame,generation,snap,intents)

def values(raw,offset,names):
    result={}
    for i,name in enumerate(names):
        value,status=struct.unpack_from("<qi",raw,offset+12*i)
        if status not in range(5) or (status!=0 and value!=0):
            raise Rejected("snapshot_status")
        # Large IDs are strings, exact in all JSON implementations.
        result[name]={"value":str(value) if status==0 else None,"status":status}
    return result

def decode_observation(token,frame,generation,snap,intents):
    if len(snap)<84 or len(intents)<32: raise Rejected("image_header")
    v,sf,seat,rows,reserved=struct.unpack_from("<IIqII",snap)
    iv,iframe,igen,active,count,actors,ir=struct.unpack_from("<IIQIIII",intents)
    if (v,sf,reserved)!=(1,frame,0) or (iv,iframe,igen,ir)!=(1,frame,generation,0):
        raise Rejected("image_identity")
    if not token or not generation or active&~15 or rows>MAX_ROWS or count>64 or actors>rows:
        raise Rejected("image_bounds")
    if len(snap)!=84+rows*140 or len(intents)!=32+count*32+actors*8:
        raise Rejected("image_length")
    refs=[struct.unpack_from("<q",snap,84+i*140)[0] for i in range(rows)]
    if refs!=sorted(set(refs)): raise Rejected("image_order")
    eligible=list(struct.unpack_from(f"<{actors}Q",intents,32+count*32))
    if eligible!=sorted(set(eligible)) or not set(eligible)<=set(refs):
        raise Rejected("image_scope")
    eligible_set=set(eligible)
    # Own eligible units first; budget excludes excess rows, rather than
    # revealing any hidden-world count. Only exported actors can be used.
    selected=sorted(range(rows),key=lambda i:(refs[i] not in eligible_set,refs[i]))[:MAX_CONTEXT_ROWS]
    objects=[{"ref":str(refs[i]),"fields":values(snap,84+i*140+8,OBJECT_FIELDS)} for i in selected]
    actor_ids=[str(refs[i]) for i in selected if refs[i] in eligible_set]
    beacons=[];last=0
    for i in range(count):
        bid,kind,priority,target,reserved,payload=struct.unpack_from("<QIIIIQ",intents,32+i*32)
        if bid<=last or kind not in (1,2,3) or priority>100 or reserved or target not in (0,1,2,3) or (not target and payload):
            raise Rejected("beacon_format")
        last=bid
        if target==0: goal={"kind":"unavailable"}
        elif target==1: goal={"kind":"entity","ref":str(payload)}
        elif target==2: goal={"kind":"cell","x":(payload>>16)&65535,"y":payload&65535}
        else: goal={"kind":"region","x":payload&65535,"y":(payload>>16)&65535,
                   "width":(payload>>32)&65535,"height":(payload>>48)&65535}
        beacons.append({"id":str(bid),"kind":kind,"priority":priority,"target":goal})
    return {"token":token,"frame":frame,"generation":generation,"seat":str(seat),
            "active":active,"eligible":actor_ids,"house":values(snap,24,HOUSE_FIELDS),
            "objects":objects,"beacons":beacons,"visible_rows_omitted":len(selected)<rows}

def request_context(obs,history,model,stop):
    context={"frame":obs["frame"],"grant_generation":str(obs["generation"]),
        "seat":obs["seat"],"house":obs["house"],"active":obs["active"],
        "eligible":list(obs["eligible"]),"objects":list(obs["objects"]),
        "beacons":obs["beacons"],"visible_rows_omitted":obs["visible_rows_omitted"],
        "receipts":list(history)}
    # No session token, no endpoint, no credentials in model context.
    request={"schema":"vera20k.decision.v1","model":model,
        "allowed_actions":["wait","move"]+(["stop"] if stop else []),"context":context}
    while True:
        raw=compact(request)
        if len(raw)<=MAX_REQUEST: return raw,context["eligible"]
        if not context["objects"]: raise Rejected("context_budget")
        removed=context["objects"].pop()["ref"]
        if removed in context["eligible"]: context["eligible"].remove(removed)
        context["visible_rows_omitted"]=True

def validate(raw,eligible,stop):
    if not isinstance(raw, bytes): raise Rejected("response_type")
    if len(raw)>MAX_RESPONSE: raise Rejected("response_budget")
    obj=strict_json(raw)
    if type(obj) is not dict: raise Rejected("decision_shape")
    action=obj.get("action")
    expected={"wait":{"action"},"move":{"action","actor","x","y"},"stop":{"action","actor"}}
    if type(action) is not str or action not in expected or set(obj)!=expected[action]:
        raise Rejected("decision_schema")
    if action=="wait": return obj
    if action=="stop" and not stop: raise Rejected("command_denied")
    if type(obj["actor"]) is not str or not re.fullmatch(r"[1-9][0-9]{0,18}",obj["actor"]) or obj["actor"] not in eligible:
        raise Rejected("actor_not_eligible")
    if action=="move" and any(type(obj[k]) is not int or not 0<=obj[k]<=65535 for k in ("x","y")):
        raise Rejected("cell_range")
    return obj

def decision_with_deadline(provider,payload,client,timeout):
    """One in-flight request; timeout retires adapter, never starts a
    second concurrent provider call. Daemon cannot submit game commands."""
    replies=queue.Queue(maxsize=1)
    def run():
        try: replies.put((True,provider.decide(payload)))
        except Exception:
            replies.put((False, "provider_failure"))
    started=time.monotonic()
    threading.Thread(target=run,daemon=True,name="llm-provider").start()
    while True:
        remain=timeout-(time.monotonic()-started)
        if remain<=0: raise Rejected("decision_timeout")
        try:
            ok,response=replies.get(timeout=min(.1,remain))
        except queue.Empty:
            if client.retry("PING")!=["PONG"]: raise Rejected("bridge_retired")
            continue
        if time.monotonic()-started>=timeout: raise Rejected("decision_timeout")
        if not ok: raise Rejected(response)
        return response

def run(config,client,provider,attempts=None,directory=None):
    p=client.retry("PROFILE")
    if len(p)!=4 or p[0]!="PROFILE" or p[1] not in ("0","1") or p[2] not in ("0","1") or p[3]!="0":
        raise Rejected("profile")
    stop=p[2]=="1"
    # R26 LLM adapter deliberately never requests or sends CHEAT_VIEW,
    # even if separately granted to the trusted external controller.
    history=deque(maxlen=MAX_HISTORY)
    finished=0
    last=0.;heartbeat=0.
    while attempts is None or finished<attempts:
        if time.monotonic()-heartbeat>=1:
            if client.retry("PING")!=["PONG"]: raise Rejected("bridge_retired")
            heartbeat=time.monotonic()
        if time.monotonic()-last<config.interval:
            time.sleep(.02);continue
        obs=client.poll_observation()
        if obs is None:
            time.sleep(.03);continue
        if not obs["eligible"] or not obs["active"]&4:
            time.sleep(.05);continue
        last=time.monotonic()
        record={"frame":obs["frame"],"generation":obs["generation"]}
        retire=False
        try:
            payload,eligible=request_context(obs,history,config.model,stop)
            raw=decision_with_deadline(provider,payload,client,config.timeout)
            action=validate(raw,eligible,stop)
            record["action"]=action["action"]
            if action["action"]=="wait": record["result"]="wait"
            else:
                seq=client.sequence
                if action["action"]=="move":
                    record["target"]=[action["x"],action["y"]]
                    reply=client.move(obs,action["actor"],action["x"],action["y"])
                else: reply=client.retry("STOP",obs["token"],seq,action["actor"])
                if reply in (["QUEUED",str(seq)],["DUPLICATE",str(seq)]):
                    # Exactly one outstanding native command. Do not acquire
                    # a newer token or retry with a different decision.
                    status=client.terminal(seq)
                    record.update(sequence=str(seq),status=status,result="native_receipt")
                    history.append({"sequence":str(seq),"status":status,"frame":obs["frame"],
                                    "action":action["action"]})
                elif len(reply)==2 and reply[0]=="ERR":
                    record["result"]="ingress_rejected";record["reason"]=reply[1]
                else: raise Rejected("bridge_reply")
        except Rejected as e:
            record["result"]="rejected";record["reason"]=str(e)
            # Retire when the provider outlives its absolute deadline.
            retire=str(e)=="decision_timeout"
        finished+=1
        # Fixed bounded diagnostics; no provider body, URL, token or prompt.
        print("R26 adapter "+compact(record).decode("ascii"),file=sys.stderr,flush=True)
        if directory: marker(directory,f"decision-{finished}",compact(record).decode("ascii"))
        if retire: return
    if directory:
        marker(directory,"done",str(finished))
        keep_alive(client)
