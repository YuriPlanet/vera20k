"""Tiny synthetic inputs for mocked profile CLI tests, not benchmark evidence."""
import json
from pathlib import Path
from tools import autoplay_benchmark as bench


def write_profile_manifest(root: Path) -> Path:
    path = root / "synthetic-profile-cases.json"
    case = {"seed": 20866, "map": "Fixture.mmx", "local": "america", "opponent": "russia"}
    path.write_text(json.dumps({"schema": 1, "config": bench.CONFIG,
                                "cases": [case], "suites": {"all": [case["seed"]]}}),
                    encoding="utf-8")
    return path
