"""Reference models for AP020 resume traversal and bounded settlement.

These are Python model tests. They do not execute the Rust brain or simulate
the native game's command admission.
"""
import random
import unittest


def pending(now, state):
    paused, primary, held_until, temporary_until = state
    return paused and primary and now >= held_until and now >= temporary_until


def dense(units, states, now):
    return [a for a in units if a in states and pending(now, states[a])]


def sparse(units, index, states, now, enabled=True):
    paused = [a for a in sorted(states) if states[a][0]]
    if not paused:
        return []
    if not enabled or len(paused) > len(units)//8 or len(index) != len(units):
        return dense(units, states, now)
    candidates = []
    for actor in paused:
        if not pending(now, states[actor]):
            continue
        i = index.get(actor)
        if i is None or not 0 <= i < len(units) or units[i] != actor:
            return dense(units, states, now)
        candidates.append((i, actor))
    return [a for _, a in sorted(candidates)]


def rotate_and_cap(rows, now):
    if not rows:
        return []
    k = now % len(rows)
    return (rows[k:] + rows[:k])[:2]


def respect_native_activity(recovery, now, paused_at, object_destination, cell_fire):
    if recovery != "Resume" or (object_destination is None and cell_fire is None):
        return recovery
    return "Replan" if max(0, now-paused_at) > 240 else "Wait"


def breach_cell_in_flight(now, kind, at, paused_cell, cell_fire):
    return (kind == "Breach" and max(0, now-at) < 240
            and cell_fire is not None and cell_fire == paused_cell)


class ResumeTraversalTests(unittest.TestCase):
    def test_no_pause_empty(self):
        units = list(range(20000))
        self.assertEqual(sparse(units, {}, {}, 100), [])

    def test_preserves_nonmonotonic_census_order_and_rotation(self):
        units = list(range(48, 0, -1))
        index = {a:i for i,a in enumerate(units)}
        states = {44:(True, True, 0, 0), 12:(True, True, 0, 0),
                  38:(True, True, 300, 0), 21:(True, True, 0, 0)}
        expected = [44,21,12]
        self.assertEqual(dense(units,states,200),expected)
        self.assertEqual(sparse(units,index,states,200),expected)
        for t in range(200,208):
            self.assertEqual(rotate_and_cap(sparse(units,index,states,t),t),
                             rotate_and_cap(dense(units,states,t),t))

    def test_partial_or_wrong_index_falls_back(self):
        units = list(range(30))
        states = {8:(True,True,0,0)}
        index = {a:i for i,a in enumerate(units)}
        index[8] = 9
        self.assertEqual(sparse(units,index,states,100),[8])
        del index[8]
        self.assertEqual(sparse(units,index,states,100),[8])

    def test_missing_actor_or_dense_set(self):
        units = list(range(64))
        index = {a:i for i,a in enumerate(units)}
        states = {999:(True,True,0,0),6:(True,True,0,0)}
        self.assertEqual(sparse(units,index,states,100),[6])
        states = {a:(True,True,0,0) for a in range(32)}
        self.assertEqual(sparse(units,index,states,100),dense(units,states,100))

    def test_randomized_order_and_eligibility(self):
        rng = random.Random(20261205)
        for _ in range(1200):
            n = rng.randrange(0,360)
            units = list(range(n))
            rng.shuffle(units)
            index = {a:i for i,a in enumerate(units)}
            p = rng.randrange(0,n+2)
            if rng.randrange(2):
                p = min(p,n//8)
            actors = rng.sample(list(range(n+3)),p)
            now = rng.randrange(300)
            states = {a:(bool(rng.randrange(4)),bool(rng.randrange(4)),
                         rng.randrange(0,200),rng.randrange(0,200)) for a in actors}
            if index and rng.randrange(5)==0:
                index.pop(rng.choice(units))
            expected = dense(units,states,now)
            self.assertEqual(sparse(units,index,states,now),expected)
            self.assertEqual(sparse(units,index,states,now,False),expected)
            self.assertEqual(rotate_and_cap(sparse(units,index,states,now),now),
                             rotate_and_cap(expected,now))


class NativeActivityTests(unittest.TestCase):
    def test_object_destination_and_force_cell_wait(self):
        self.assertEqual(respect_native_activity("Resume",130,100,0,None),"Wait")
        self.assertEqual(respect_native_activity("Resume",130,100,None,(0,0)),"Wait")
        self.assertEqual(respect_native_activity("Resume",130,100,None,None),"Resume")

    def test_bounded_replan_not_unbounded_wait(self):
        for obj,cell in [(77,None),(None,(14,10)),(77,(14,10))]:
            self.assertEqual(respect_native_activity("Resume",340,100,obj,cell),"Wait")
            self.assertEqual(respect_native_activity("Resume",341,100,obj,cell),"Replan")

    def test_existing_nonreplay_decisions_untouched(self):
        for result in ("Wait","Replan","AlreadyRunning"):
            self.assertEqual(respect_native_activity(result,1000,100,77,(1,2)),result)

    def test_exact_breach_target_and_original_expiry(self):
        self.assertTrue(breach_cell_in_flight(339,"Breach",100,(14,10),(14,10)))
        self.assertFalse(breach_cell_in_flight(340,"Breach",100,(14,10),(14,10)))
        self.assertFalse(breach_cell_in_flight(130,"Breach",100,(14,10),(15,10)))
        self.assertFalse(breach_cell_in_flight(130,"Breach",100,None,None))
        self.assertFalse(breach_cell_in_flight(130,"Dodge",100,(14,10),(14,10)))


if __name__ == "__main__":
    unittest.main()
