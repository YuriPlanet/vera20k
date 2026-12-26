#!/usr/bin/env python3
"""Deterministic LOCAL TEST model service, not commercial LLM inference."""
import argparse
from http.server import BaseHTTPRequestHandler, HTTPServer
import json
import os
from pathlib import Path
import time
from r25_external_probe import marker

MAX_REQUEST=65536
class Handler(BaseHTTPRequestHandler):
    def log_message(self,*args): pass
    def send(self,code,obj,raw=None,headers=None):
        data=raw if raw is not None else json.dumps(obj,separators=(",",":")).encode()
        try:
            self.send_response(code)
            self.send_header("Content-Type","application/json")
            self.send_header("Content-Length",str(len(data)))
            for k,v in (headers or {}).items(): self.send_header(k,v)
            self.end_headers()
            self.wfile.write(data)
        except ConnectionError:
            # A timed-out Adapter may close before headers are flushed,
            # not just during the body write (Windows WSAECONNRESET).
            # This is a transport disconnect, not invalid model context.
            self.close_connection=True
    def do_POST(self):
        s=self.server
        if self.path!="/decision":
            self.send(404,{});return
        try:
            n=int(self.headers.get("Content-Length","0"))
            assert 0<n<=MAX_REQUEST
            assert self.headers.get("Authorization")=="Bearer local-test-only"
            request=json.loads(self.rfile.read(n))
            assert set(request)=={"schema","model","context","allowed_actions"}
            assert request["schema"]=="vera20k.decision.v1" and request["model"]=="deterministic-local-test"
            assert request["allowed_actions"]==["wait","move"]
            assert "local-test-only" not in json.dumps(request)
            c=request["context"]
            assert "session" not in c and "token" not in c and "extra" not in c
            assert all(row["ref"]!=str(s.hidden) for row in c["objects"])
            assert len(c["objects"])<=128 and len(c["receipts"])<=8
            assert c["eligible"] and all(a in [r["ref"] for r in c["objects"]] for a in c["eligible"])
            beacons=sorted(c["beacons"],key=lambda b:(-b["priority"],b["id"]))
            goal=next(b["target"] for b in beacons if b["target"]["kind"]=="cell")
            move={"action":"move","actor":c["eligible"][0],"x":goal["x"],"y":goal["y"]}
            s.count+=1;k=s.count
            marker(s.directory,f"request-{k}",json.dumps({"pid":os.getpid(),"n":k,"frame":c["frame"],
                "generation":c["grant_generation"],"receipts":c["receipts"],"target":[goal["x"],goal["y"]],
                "bytes":n,"hidden_absent":True,"auth_header_ok":True}))
            if s.mode=="positive" and k==2:
                assert c["receipts"] and c["receipts"][-1]["status"]==4
                move["x"]+=1
            if s.mode=="stale" and k==1:
                # Host changes grant while request is in flight, then
                # releases exact old response. Never refetch the world.
                deadline=time.monotonic()+12
                while not (s.directory/"release").exists():
                    assert time.monotonic()<deadline
                    time.sleep(.005)
            if s.mode=="stale" and k==2:
                assert c["receipts"] and c["receipts"][-1]["status"]==5
                assert goal["x"]==12
            if s.mode=="faults":
                if k==1: self.send(200,{},raw=b'{"action":"wait","action":"move"}');return
                if k==2: self.send(200,dict(move,grant_generation=999));return
                if k==3: self.send(200,dict(move,actor=str(s.hidden)));return
                if k==4: self.send(503,{});return
                if k==5: self.send(200,{},raw=b"x"*8193);return
                if k==6: self.send(302,{},headers={"Location":"/wrong"});return
                if k==7: self.send(200,dict(move,x=True));return
                raise AssertionError("unexpected extra model request")
            if s.mode=="timeout":
                # Respond late with a valid decision, which must never act.
                time.sleep(2)
            self.send(200,move)
        except Exception:
            marker(s.directory,"service-error","invalid test model context or protocol")
            self.send(500,{})

def main():
    p=argparse.ArgumentParser()
    p.add_argument("--directory",type=Path,required=True)
    p.add_argument("--mode",choices=["positive","stale","faults","timeout"],required=True)
    p.add_argument("--hidden",type=int,required=True)
    a=p.parse_args()
    with HTTPServer(("127.0.0.1",0),Handler) as server:
        server.directory=a.directory;server.mode=a.mode;server.hidden=a.hidden;server.count=0
        marker(a.directory,"port",str(server.server_address[1]))
        server.serve_forever()
if __name__=="__main__": main()
