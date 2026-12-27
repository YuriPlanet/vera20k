"""A deterministic local decision provider for the adapter integration tests."""
import argparse
import json
import os
from pathlib import Path
import time

from r25_external_probe import marker
from r26_llm_adapter import Client, Config, MAX_REQUEST, MAX_RESPONSE, Provider, compact, run


class TestProvider(Provider):
    def __init__(self, directory, mode, hidden):
        self.directory = directory
        self.mode = mode
        self.hidden = hidden
        self.count = 0

    def decide(self, payload):
        try:
            assert 0 < len(payload) <= MAX_REQUEST
            request = json.loads(payload)
            assert set(request) == {"schema", "model", "context", "allowed_actions"}
            assert request["schema"] == "vera20k.decision.v1"
            assert request["model"] == "deterministic-local-test"
            assert request["allowed_actions"] == ["wait", "move"]
            context = request["context"]
            assert not {"session", "token", "extra"}.intersection(context)
            visible = {row["ref"] for row in context["objects"]}
            assert str(self.hidden) not in visible
            assert len(context["objects"]) <= 128 and len(context["receipts"]) <= 8
            assert context["eligible"] and set(context["eligible"]) <= visible
            beacons = sorted(context["beacons"], key=lambda b: (-b["priority"], b["id"]))
            goal = next(b["target"] for b in beacons if b["target"]["kind"] == "cell")
            move = {"action": "move", "actor": context["eligible"][0],
                    "x": goal["x"], "y": goal["y"]}
            self.count += 1
            n = self.count
            marker(self.directory, f"request-{n}", json.dumps({
                "pid": os.getpid(), "n": n, "frame": context["frame"],
                "generation": context["grant_generation"], "receipts": context["receipts"],
                "target": [goal["x"], goal["y"]], "bytes": len(payload), "hidden_absent": True,
            }))
            if self.mode == "positive" and n == 2:
                assert context["receipts"][-1]["status"] == 4
                move["x"] += 1
            if self.mode == "stale" and n == 1:
                # Reply to the original observation after the grant changes.
                deadline = time.monotonic() + 12
                while not (self.directory / "release").exists():
                    assert time.monotonic() < deadline
                    time.sleep(.005)
            if self.mode == "stale" and n == 2:
                assert context["receipts"][-1]["status"] == 5
                assert goal["x"] == 12
            if self.mode == "faults":
                return (
                    b'{"action":"wait","action":"move"}',
                    compact(dict(move, grant_generation=999)),
                    compact(dict(move, actor=str(self.hidden))),
                    b"[]",
                    b"x" * (MAX_RESPONSE + 1),
                    compact({"action": "stop", "actor": move["actor"]}),
                    compact(dict(move, x=True)),
                )[n - 1]
            if self.mode == "timeout":
                time.sleep(2)
            return compact(move)
        except Exception:
            marker(self.directory, "service-error", "invalid test model context or protocol")
            raise


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--directory", type=Path, required=True)
    parser.add_argument("--mode", choices=["positive", "stale", "faults", "timeout"], required=True)
    parser.add_argument("--hidden", type=int, required=True)
    parser.add_argument("--attempts", type=int, required=True)
    parser.add_argument("--timeout", type=float, required=True)
    args = parser.parse_args()
    config = Config("deterministic-local-test", args.timeout, .1)
    provider = TestProvider(args.directory, args.mode, args.hidden)
    try:
        run(config, Client(), provider, args.attempts, args.directory)
    except EOFError:
        return


if __name__ == "__main__":
    main()
