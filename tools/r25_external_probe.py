#!/usr/bin/env python3
"""R25 private stdio Bridge client. stdout is protocol ONLY; logs on stderr.

Run by the trusted game host, not as a standalone network service.
The default demo moves one eligible unit toward a player-created cell
beacon, once per changed target, and waits for the native receiver receipt.
Test modes are invoked by Rust integration tests with real simulation.
"""
import argparse
import os
from pathlib import Path
import struct
import sys
import time

class Bridge:
    def __init__(self):
        hello=self.exchange("HELLO 1")
        assert len(hello)==3 and hello[:2]==["HELLO","1"],hello
        self.session=int(hello[2])
        self.sequence=0

    @staticmethod
    def exchange(line):
        print(line,flush=True)
        response=sys.stdin.readline()
        if not response:
            raise EOFError("host closed private bridge")
        return response.split()

    def call(self,verb,*args):
        return self.exchange(" ".join(map(str,(verb,self.session,*args))))

    def retry(self,verb,*args):
        deadline=time.monotonic()+10
        while True:
            reply=self.call(verb,*args)
            if reply!=["ERR","BUSY"]:
                return reply
            assert time.monotonic()<deadline,"bridge busy"
            time.sleep(.003)

    def observation(self):
        deadline=time.monotonic()+10
        while True:
            fields=self.retry("OBS")
            if fields!=["WAIT"]:
                assert fields[0]=="OBS" and len(fields)==6,fields
                token,frame,generation=map(int,fields[1:4])
                snapshot,intents=map(bytes.fromhex,fields[4:])
                version,sframe,seat,rows,reserved=struct.unpack_from("<IIqII",snapshot)
                assert version==1 and sframe==frame and reserved==0
                assert rows<=32768 and len(snapshot)==84+140*rows
                refs=[struct.unpack_from("<q",snapshot,84+140*i)[0] for i in range(rows)]
                visible=set(refs)
                assert refs==sorted(visible)
                iv,iframe,igen,active,count,actors,reserved=struct.unpack_from("<IIQIIII",intents)
                assert (iv,iframe,igen,reserved)==(1,frame,generation,0)
                assert count<=64 and actors<=rows and len(intents)==32+32*count+8*actors
                eligible=list(struct.unpack_from(f"<{actors}Q",intents,32+32*count))
                assert eligible==sorted(set(eligible)) and all(a in visible for a in eligible)
                beacons=[]
                for i in range(count):
                    bid,kind,priority,target,reserved,payload=struct.unpack_from("<QIIIIQ",intents,32+32*i)
                    assert reserved==0 and 1<=kind<=3 and 0<=priority<=100
                    if target==0:
                        assert payload==0
                    beacons.append((bid,kind,priority,target,payload))
                return dict(token=token,frame=frame,generation=generation,seat=seat,
                            refs=refs,active=active,eligible=eligible,beacons=beacons)
            assert time.monotonic()<deadline,"no observation"
            time.sleep(.005)

    def move(self,obs,actor,x,y,seq=None):
        return self.retry("MOVE",obs["token"],self.sequence if seq is None else seq,actor,x,y)

    def terminal(self,sequence,expected=None):
        deadline=time.monotonic()+10
        while True:
            reply=self.retry("RECEIPT",sequence)
            assert reply[:2]==["RECEIPT",str(sequence)],reply
            status=int(reply[2])
            if status>=4:
                assert status in (4,5,6,7)
                if expected is not None:
                    assert status==expected,(reply,expected)
                ack=self.retry("ACK",sequence)
                assert ack==["ACK",str(sequence),str(status)],ack
                self.sequence=max(self.sequence,sequence+1)
                return status
            assert time.monotonic()<deadline,"native receipt not settled"
            time.sleep(.005)

def target(obs):
    if obs["active"]&4 and obs["eligible"]:
        for bid,kind,priority,t,p in sorted(obs["beacons"],key=lambda b:(-b[2],b[0])):
            if t==2:
                return (bid,obs["eligible"][0],(p>>16)&65535,p&65535)
    return None

def marker(directory,name,text):
    path=directory/name
    pending=directory/(name+".tmp")
    pending.write_text(text,encoding="utf-8")
    os.replace(pending,path)

def keep_alive(bridge):
    while True:
        assert bridge.retry("PING")==["PONG"]
        time.sleep(.05)

def test_positive(bridge,args):
    o=bridge.observation()
    assert args.hidden not in o["refs"],"hidden foreign object leaked"
    assert len(o["eligible"])==1 and target(o) is not None
    _,actor,x,y=target(o)
    assert bridge.move(o,actor,x,y)==["QUEUED","0"]
    assert bridge.move(o,actor,x,y)==["DUPLICATE","0"]
    assert bridge.move(o,actor,x+1,y)==["ERR","CONFLICT"]
    assert bridge.move(o,actor,x,y,1)==["ERR","BACKPRESSURE"]
    assert bridge.move(o,actor,x,y,2)==["ERR","SEQUENCE_GAP"]
    assert bridge.exchange(f"PING {bridge.session+1}")==["ERR","SESSION"]
    assert bridge.retry("ATTACK",actor)==["ERR","UNSUPPORTED"]
    assert bridge.retry("ACK",0)==["ERR","NOT_TERMINAL"]
    marker(args.directory,"submitted",f"session={bridge.session} actor={actor} target={x},{y} hidden_absent=1")
    assert bridge.terminal(0,4)==4
    assert bridge.move(o,actor,x,y,0)==["ERR","RETIRED"]
    # Deliberately submit foreign ID; only common owner admission may decide.
    # The child cannot set a sender, house or grant generation.
    assert bridge.move(o,args.hidden,x,y)==["QUEUED","1"]
    assert bridge.terminal(1,5)==5
    marker(args.directory,"done",f"pid={os.getpid()} session={bridge.session} ticket0=Applied ticket1=Refused duplicate=1 conflict=1 capacity=1 retired=1")
    keep_alive(bridge)

def test_stale(bridge,args):
    old=bridge.observation()
    _,actor,x,y=target(old)
    marker(args.directory,"observed",str(old["generation"]))
    deadline=time.monotonic()+10
    while not (args.directory/"release").exists():
        assert time.monotonic()<deadline
        time.sleep(.005)
    assert bridge.move(old,actor,x,y)==["QUEUED","0"]
    assert bridge.terminal(0,5)==5
    new=bridge.observation()
    assert new["generation"]>old["generation"]
    _,actor,nx,ny=target(new)
    assert nx!=x
    assert bridge.move(old,actor,x,y)==["ERR","INVALID"],"superseded observation token"
    assert bridge.move(new,actor,nx,ny)==["QUEUED","1"]
    assert bridge.terminal(1,4)==4
    marker(args.directory,"done",f"pid={os.getpid()} old={old['generation']} new={new['generation']} old_target={x},{y} new_target={nx},{ny} ticket0=Refused ticket1=Applied")
    keep_alive(bridge)

def demo(bridge):
    previous=None
    while True:
        o=bridge.observation()
        t=target(o)
        if t is None or t==previous:
            time.sleep(.05)
            continue
        _,actor,x,y=t
        reply=bridge.move(o,actor,x,y)
        if reply==["QUEUED",str(bridge.sequence)]:
            status=bridge.terminal(bridge.sequence)
            print(f"R25 demo native result={status} target={x},{y}",file=sys.stderr,flush=True)
            if status==4:
                previous=t
        else:
            time.sleep(.05)

def main():
    parser=argparse.ArgumentParser()
    parser.add_argument("--mode",choices=["demo","positive","stale","idle","disconnect","oversize"],default="demo")
    parser.add_argument("--directory",type=Path)
    parser.add_argument("--hidden",type=int,default=0)
    parser.add_argument("--old-session",type=int,default=0)
    args=parser.parse_args()
    bridge=Bridge()
    try:
        if args.mode=="positive":test_positive(bridge,args)
        elif args.mode=="stale":test_stale(bridge,args)
        elif args.mode=="idle":
            marker(args.directory,"idle",str(bridge.session))
            time.sleep(60)
            raise AssertionError("host failed to retire idle child")
        elif args.mode=="disconnect":
            assert bridge.session!=args.old_session
            assert bridge.exchange(f"PING {args.old_session}")==["ERR","SESSION"]
            marker(args.directory,"disconnected",str(bridge.session))
            return
        elif args.mode=="oversize":
            marker(args.directory,"oversize",str(bridge.session))
            print("X"*513,flush=True)
            time.sleep(60)
        else:demo(bridge)
    except EOFError:
        return

if __name__=="__main__":
    main()
