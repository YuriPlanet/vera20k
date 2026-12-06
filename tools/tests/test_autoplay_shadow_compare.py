import copy
import unittest
from tools.autoplay_shadow_compare import compare


def stream():
    return {"header": {"version": 6, "seed": 1, "map_name": "TEST", "rules_hash": 2, "tick_hz": 45},
            "ticks": [{"tick": 1, "commands": [{"owner": 0, "payload": {"Attack": {"target": 2}}}]},
                      {"tick": 2, "commands": [], "state_hash": 42}]}


class ShadowCompareTest(unittest.TestCase):
    def test_equal(self):
        a = stream()
        self.assertEqual(compare(a, copy.deepcopy(a))["status"], "observed_streams_equal")

    def test_command_and_hash(self):
        a = stream()
        b = copy.deepcopy(a)
        b["ticks"][0]["commands"][0]["owner"] = 1
        self.assertEqual(compare(a, b)["status"], "command_mismatch")
        b = copy.deepcopy(a)
        b["ticks"][1]["state_hash"] = 0
        self.assertEqual(compare(a, b)["status"], "state_hash_mismatch")

    def test_identity_and_horizon(self):
        a = stream()
        b = copy.deepcopy(a)
        b["header"]["rules_hash"] = 3
        self.assertEqual(compare(a, b)["status"], "identity_mismatch")
        b = copy.deepcopy(a)
        b["ticks"].pop()
        self.assertEqual(compare(a, b)["status"], "different_horizon")

    def test_no_evidence_is_not_success(self):
        a = stream()
        a["ticks"][0]["commands"] = []
        self.assertEqual(compare(a, a)["status"], "insufficient_evidence")

    def test_native_terminal_same_tick_is_compared_not_discarded(self):
        a = stream()
        a["ticks"].append({"tick":2,"commands":[{"owner":0}],"state_hash":43})
        b = copy.deepcopy(a)
        self.assertEqual(compare(a,b)["status"],"observed_streams_equal")
        b["ticks"][-1]["commands"] = []
        self.assertEqual(compare(a,b)["status"],"command_mismatch")

    def test_invalid_ticks(self):
        a = stream()
        a["ticks"][1]["tick"] = 1
        a["ticks"].append({"tick":2,"commands":[]})
        with self.assertRaises(ValueError):
            compare(a, a)


if __name__ == "__main__":
    unittest.main()
