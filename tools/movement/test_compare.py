"""Small deterministic traces exercise the metric definitions without game data."""
import unittest

from .compare import axis, group, measure


def vehicle(points, slot):
    return [["test", x*256+128, y*256+128, angle, False, slot, None, [], "", False, 0]
            for x, y, angle in points]


class MeasurementTest(unittest.TestCase):
    def test_idle_time_includes_the_start_but_excludes_parking(self):
        points = [(x,0,0) for x in [0,0,0,1,1,1,1,2,3,3,3]]
        stats, _, stops, _, _ = measure(vehicle(points,[3,0]), 1, axis("+x=1"))
        self.assertEqual(stops, [4])
        self.assertEqual((stats["cleared"],stats["first_wait"], stats["stopped_ticks"]), (7,2,5))
        self.assertEqual(stats["finish"],8)
        self.assertEqual(stats["cells"],3)

    def test_incomplete_group_never_gets_a_clearance_time(self):
        waiting = vehicle([(6,5,0)]*8,[0,5])
        moving = vehicle([(max(0,6-t),6,0) for t in range(8)],[0,6])
        result, rows = group({"1":waiting,"2":moving},1,axis("-x=4"))
        self.assertIsNone(result["summary"]["last"])
        self.assertEqual(rows[0]["stopped_ticks"],7)
        self.assertEqual(result["summary"]["crossed"],1)
        self.assertEqual(rows[1]["cleared"],3)

    def test_count_only_first_passage_and_wrap_hull_angle(self):
        points = [(2,0,65000),(2,1,100),(3,2,100),(2,1,100),(2,2,100)]
        stats, cross, _, _, _ = measure(vehicle(points,[2,6]),1,axis("+y=1"))
        self.assertEqual(cross[1],(2,3,2,6))
        self.assertEqual(stats["reversals"],2)
        self.assertEqual(stats["zigzags"],1)
        self.assertAlmostEqual(stats["heading_degrees"],3.49,places=2)

    def test_rows_use_assigned_columns_and_report_partial_progress(self):
        paths = {str(x):vehicle([(x,y,0) for y in range(22)], [x+1,21]) for x in [1,2,3]}
        result, _ = group(paths,1,axis("+y=2"))
        self.assertEqual(result["spread"][-1],dict(distance=13,row=21,count=3,width=3,
                                                     aligned=0,error=3,first=15,last=15))
