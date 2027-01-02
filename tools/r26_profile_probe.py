#!/usr/bin/env python3
import argparse
import struct
import os
from pathlib import Path
from r25_external_probe import Bridge, marker, keep_alive

def main():
    p=argparse.ArgumentParser()
    p.add_argument("--directory",type=Path,required=True)
    p.add_argument("--hidden",type=int,required=True)
    p.add_argument("--observation",type=int,choices=[0,1],required=True)
    p.add_argument("--stop",type=int,choices=[0,1],required=True)
    a=p.parse_args()
    b=Bridge()
    o=b.observation()
    assert a.hidden not in o["refs"]
    assert b.retry("PROFILE")==["PROFILE",str(a.observation),str(a.stop),"0"]
    extra=b.retry("CHEAT_VIEW",o["token"])
    if a.observation:
        assert extra[:2]==["EXTRA",str(o["token"])]
        raw=bytes.fromhex(extra[2]);v,n=struct.unpack_from("<II",raw)
        assert v==1 and n<=4096 and len(raw)==8+n*12
        rows=[struct.unpack_from("<QHH",raw,8+i*12) for i in range(n)]
        assert [r[0] for r in rows]==sorted(set(r[0] for r in rows))
        assert a.hidden in [r[0] for r in rows]
    else: assert extra==["ERR","DENIED"]
    assert b.retry("PROFILE","observation=hidden_positions")==["ERR","UNSUPPORTED"]
    assert b.retry("RESOURCE",10000)==["ERR","UNSUPPORTED"]
    assert b.retry("CHEAT_VIEW",o["token"]+1)==(["ERR","INVALID"] if a.observation else ["ERR","DENIED"])
    actor=o["eligible"][0]
    reply=b.retry("STOP",o["token"],0,actor)
    if a.stop:
        assert reply==["QUEUED","0"]
        assert b.terminal(0,4)==4
    else: assert reply==["ERR","DENIED"]
    marker(a.directory,"done",f"pid={os.getpid()} observation={a.observation} stop={a.stop} resource=0 hidden_standard_absent=1 no_escalation=1")
    keep_alive(b)
if __name__=="__main__": main()
