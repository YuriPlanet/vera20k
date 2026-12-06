"""Reference-model checks for the opt-in board-side lookup indexes.

These tests exercise a Python translation of the original and candidate
lookup algorithms, not the Rust board or game simulation.
"""
import random
import unittest

COOLDOWN = 15


def scan(history, tick, actor, goal):
    for old_actor, old_goal, at in reversed(history):
        if actor == old_actor:
            return goal == old_goal and max(0, tick - at) < COOLDOWN
    return False


def index(history, tick):
    result = {}
    for actor, goal, at in history:
        if max(0, tick - at) < COOLDOWN:
            result[actor] = goal
        else:
            result.pop(actor, None)
    return result


class OrderIndexModelTests(unittest.TestCase):
    def test_latest_expired_record_cannot_revive_older_attempt(self):
        history = [(1, "A", 100), (1, "B", 80)]
        self.assertFalse(scan(history, 105, 1, "A"))
        self.assertNotIn(1, index(history, 105))

    def test_cooldown_boundary_and_new_target(self):
        history = [(1, "A", 100)]
        self.assertEqual(index(history, 114), {1: "A"})
        self.assertEqual(index(history, 115), {})
        self.assertFalse(scan(history, 114, 1, "B"))

    def test_random_frozen_history_equivalence(self):
        rng = random.Random(20261205)
        for _ in range(300):
            history = [(rng.randrange(48), rng.randrange(6), rng.randrange(90, 121))
                       for _ in range(rng.randrange(0, 400))]
            tick = rng.randrange(90, 141)
            lookup = index(history, tick)
            for actor in range(52):
                for goal in range(6):
                    self.assertEqual(scan(history, tick, actor, goal),
                                     lookup.get(actor) == goal)

    def test_managed_index_tracks_only_remembered_attempts(self):
        rng = random.Random(202012)
        for _ in range(80):
            tick = rng.randrange(100, 200)
            history = [(rng.randrange(20), rng.randrange(5), tick-rng.randrange(30))
                       for _ in range(100)]
            lookup = index(history, tick)
            for _ in range(100):
                actor, goal = rng.randrange(24), rng.randrange(5)
                self.assertEqual(scan(history, tick, actor, goal),
                                 lookup.get(actor) == goal)
                receipt = rng.choice(("Queued", "Standing", "Refused",
                                      "Deferred", "Waiting"))
                if receipt in ("Queued", "Standing", "Refused"):
                    history.append((actor, goal, tick))
                    lookup[actor] = goal
                self.assertEqual(index(history, tick), lookup)

    def test_issued_actor_membership_ignores_house_commands_and_targets(self):
        # Abstract outputs of the existing actor_of projection.
        issued_actors = [7, None, 9, 7, None]
        projected = {actor for actor in issued_actors if actor is not None}
        for actor in range(20):
            self.assertEqual(any(a == actor for a in issued_actors), actor in projected)
        issued_actors.append(13)
        self.assertNotIn(13, projected)
        self.assertIn(13, {a for a in issued_actors if a is not None})

    def test_large_missing_actor_model_visit_count(self):
        # Count linear history-entry visits only, not elapsed time or BTree work.
        history = [(actor, 0, 100) for actor in range(4096)]
        queries = range(4096, 4352)
        visits = 0
        for actor in queries:
            for old_actor, _, _ in reversed(history):
                visits += 1
                if old_actor == actor:
                    break
        lookup = index(history, 100)
        self.assertTrue(all(actor not in lookup for actor in queries))
        self.assertEqual(visits, 1048576)
        self.assertEqual(len(history), 4096)


if __name__ == "__main__":
    unittest.main()
